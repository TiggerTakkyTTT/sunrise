// Improved transparency (the options screen's order-independent transparency),
// appended to terrain.wgsl. The 26.4 renderer first records each pixel's
// translucent depth bounds. It then adds per-fragment absorbance into eight
// cumulative depth bins (two RGBA16F targets), and weights each surface color
// by the transmittance accumulated in front of it.
struct OitParams {
    // x, y: the projection's [2][2] and [3][2], which turn a device depth into
    // a distance along the view axis: y / (depth + x).
    projection: vec4<f32>,
}
@group(2) @binding(0) var<uniform> oit: OitParams;
@group(2) @binding(1) var oit_bounds: texture_2d<f32>;
@group(2) @binding(2) var oit_coeff0: texture_2d<f32>;
@group(2) @binding(3) var oit_coeff1: texture_2d<f32>;
@group(2) @binding(4) var oit_accumulated: texture_2d<f32>;

const OIT_FULLY_OPAQUE_ALPHA: f32 = 0.99;
const OIT_FULLY_OPAQUE_TRANSMITTANCE: f32 = 0.02;
const OIT_BINS: i32 = 8;
const OIT_LOW_PRECISION_BINS: f32 = 2.0;
const OIT_HIGH_PRECISION_RANGE: f32 = 10.0;
const OIT_ALPHA_CUTOUT: f32 = 0.1;

fn oit_linear_depth(device_depth: f32) -> f32 {
    return oit.projection.y / (device_depth + oit.projection.x);
}
fn oit_absorbance(transmittance: f32) -> f32 {
    return clamp(-log(max(transmittance, 0.0001)), 0.0, 4.0);
}
fn oit_transmittance(absorbance: f32) -> f32 {
    return clamp(exp(-absorbance), 0.0001, 1.0);
}

// Where a fragment sits in its pixel's depth range, 0 to 1. The last
// OIT_LOW_PRECISION_BINS bins stretch over whatever is past the first ten
// blocks, so a thin pane near the eye keeps its resolution in a deep range.
fn oit_normalize_depth(device_depth: f32, pixel: vec2<f32>) -> f32 {
    let bounds = textureLoad(oit_bounds, vec2<i32>(pixel), 0);
    let nearest = -bounds.r;
    let furthest = bounds.g;
    let linear = oit_linear_depth(device_depth);
    let range = max(furthest - nearest, 0.0001);
    let within = clamp(linear - nearest, 0.0, range);
    let fine_share = (f32(OIT_BINS) - OIT_LOW_PRECISION_BINS) / f32(OIT_BINS);
    let fine_range = fine_share * range;
    if fine_range <= OIT_HIGH_PRECISION_RANGE {
        return within / range;
    }
    if within <= OIT_HIGH_PRECISION_RANGE {
        return within / OIT_HIGH_PRECISION_RANGE * fine_share;
    }
    return fine_share + (within - OIT_HIGH_PRECISION_RANGE)
        / (range - OIT_HIGH_PRECISION_RANGE) * (1.0 - fine_share);
}

struct OitCoefficients {
    @location(0) first: vec4<f32>,
    @location(1) second: vec4<f32>,
}
// The fragment contributes a fraction to its own bin and its full
// absorbance to every bin behind it.
fn oit_add_transmittance(transmittance: f32, frag_depth: f32, pixel: vec2<f32>) -> OitCoefficients {
    var bins: array<f32, 8>;
    let absorbance = oit_absorbance(transmittance);
    let depth = oit_normalize_depth(frag_depth, pixel) * f32(OIT_BINS - 1);
    let index = i32(floor(depth));
    for (var i = 0; i < OIT_BINS; i++) {
        if i > index {
            bins[i] = absorbance;
        } else if i == index {
            bins[i] = absorbance * (1.0 - fract(depth));
        }
    }
    return OitCoefficients(vec4(bins[0], bins[1], bins[2], bins[3]),
        vec4(bins[4], bins[5], bins[6], bins[7]));
}

fn oit_sample_absorbance(bins: array<f32, 8>, original: f32, current: f32) -> f32 {
    if bins[OIT_BINS - 1] == 0.0 {
        return 0.0;
    }
    let depth = original * f32(OIT_BINS - 1);
    let within = fract(depth);
    let index = clamp(i32(floor(depth)), 0, OIT_BINS - 1);
    let before = select(0.0, bins[max(index - 1, 0)], index >= 1);
    let here = bins[index] - current * (1.0 - within);
    return mix(before, here, select(within, 1.0, depth >= f32(OIT_BINS)));
}
fn oit_sample_transmittance(pixel: vec2<i32>, depth: f32, current: f32) -> f32 {
    let a = textureLoad(oit_coeff0, pixel, 0);
    let b = textureLoad(oit_coeff1, pixel, 0);
    let c = array<f32, 8>(a.x, a.y, a.z, a.w, b.x, b.y, b.z, b.w);
    return oit_transmittance(oit_sample_absorbance(c, depth, oit_absorbance(current)));
}

// The three stages' ends for a pipeline whose fragment colour is computed as
// it is without improved transparency (vanilla's `executeAlphaOnlyPhase` and
// `sampleColorForAccumulation`). `color` is the classic result, fogged:
// weighting a fogged colour equals fogging the weighted one, since the fog
// is a mix and vanilla premultiplies the fog colour by the same alpha.
fn oit_bounds_fragment(alpha: f32, clip: vec4<f32>) -> vec4<f32> {
    if alpha < 0.01 { discard; }
    let linear = oit_linear_depth(clip.z);
    let opaque = select(0.0, clip.z, alpha > OIT_FULLY_OPAQUE_ALPHA);
    return vec4(-linear, linear, clip.z, opaque);
}
fn oit_transmittance_fragment(alpha: f32, clip: vec4<f32>) -> OitCoefficients {
    return oit_add_transmittance(1.0 - alpha, clip.z, clip.xy);
}
fn oit_accumulate_fragment(color: vec4<f32>, clip: vec4<f32>) -> vec4<f32> {
    let seen = oit_sample_transmittance(vec2<i32>(clip.xy),
        oit_normalize_depth(clip.z, clip.xy), 1.0 - color.a);
    return vec4(color.rgb * color.a, color.a) * seen;
}
// `OIT_ADDITIVE`: no coverage and nothing in the transmittance. The colour
// is not fogged yet: the fog colour is premultiplied by the alpha, which is
// zero, so the fog fades it out instead of tinting it.
fn oit_accumulate_additive(color: vec4<f32>, fog: f32, clip: vec4<f32>) -> vec4<f32> {
    let seen = oit_sample_transmittance(vec2<i32>(clip.xy),
        oit_normalize_depth(clip.z, clip.xy), 1.0);
    return vec4(color.rgb * color.a * (1.0 - fog), 0.0) * seen;
}
