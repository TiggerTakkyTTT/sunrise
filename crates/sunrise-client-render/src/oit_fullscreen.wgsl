// Full-screen passes for Improved Transparency (depth-bounds cull, composite,
// and 26.4 cloud color/depth composition), appended after `oit.wgsl`.
// Kept out of `terrain.wgsl` and `entity.wgsl` so pipeline compilation does not
// re-lower the large world shaders for full-screen passes.
@vertex fn vs_oit_fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i & 1u) << 2u) - 1.0;
    let y = f32((i & 2u) << 1u) - 1.0;
    return vec4(x, y, 0.0, 1.0);
}

struct OitFragment {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

struct OitTransmittanceFragment {
    @location(0) first: vec4<f32>,
    @location(1) second: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

// After the bounds stage: a fully opaque fragment hides what is behind it, so
// the far bound stops there and its depth goes into the depth buffer.
@fragment fn fs_oit_cull(@builtin(position) pos: vec4<f32>) -> OitFragment {
    let b = textureLoad(oit_bounds, vec2<i32>(pos.xy), 0);
    let opaque = oit_linear_depth(b.a);
    // The later stages test GreaterEqual against this depth, so the opaque fragment itself must still
    // pass: Metal's `position.z` can differ from the rasterizer's depth by an ulp, which dropped
    // random pixels of an opaque body. A few ulps farther (a positive float's bits minus one is
    // the next smaller value) keeps it, and culls anything behind it by a visible distance.
    let culled_depth = select(0.0, bitcast<f32>(bitcast<u32>(b.a) - 4u), b.a > 0.0);
    return OitFragment(vec4(b.r, min(b.g, opaque), b.b, b.a), culled_depth);
}

// The sum over the world, renormalized to the coverage the depth bins give.
@fragment fn fs_oit_composite(@builtin(position) pos: vec4<f32>) -> OitFragment {
    let p = vec2<i32>(pos.xy);
    let accumulated = textureLoad(oit_accumulated, p, 0);
    let seen = oit_sample_transmittance(p, 100000.0, 1.0);
    let coverage = 1.0 - select(seen, 0.0, seen < OIT_FULLY_OPAQUE_TRANSMITTANCE);
    // Additive surfaces add light but no coverage.
    if coverage < 0.00001 && dot(accumulated.rgb, vec3(1.0)) < 0.00001 { discard; }
    let scale = select(1.0, coverage / accumulated.a, accumulated.a > 0.00001);
    return OitFragment(vec4(accumulated.rgb * scale, coverage), textureLoad(oit_bounds, p, 0).b);
}

// Vanilla 26.4 `core/blit_clouds.fsh`: reads the offscreen cloud color/depth
// target (rendered with the classic cloud shader, including custom resource
// packs' `clouds.fsh`/`clouds.vsh`) and feeds each OIT stage at `cloud_depth`.
@group(0) @binding(0) var clouds_color: texture_2d<f32>;
@group(0) @binding(1) var clouds_depth: texture_depth_2d;

@fragment fn fs_oit_blit_clouds_bounds(@builtin(position) pos: vec4<f32>) -> OitFragment {
    let p = vec2<i32>(pos.xy);
    let color = textureLoad(clouds_color, p, 0);
    if color.a <= 0.0 { discard; }
    let d = textureLoad(clouds_depth, p, 0);
    return OitFragment(oit_bounds_fragment(color.a, vec4(pos.xy, d, 1.0)), d);
}

@fragment fn fs_oit_blit_clouds_transmittance(@builtin(position) pos: vec4<f32>) -> OitTransmittanceFragment {
    let p = vec2<i32>(pos.xy);
    let color = textureLoad(clouds_color, p, 0);
    if color.a <= 0.0 { discard; }
    let d = textureLoad(clouds_depth, p, 0);
    let c = oit_add_transmittance(1.0 - color.a, d, pos.xy);
    return OitTransmittanceFragment(c.first, c.second, d);
}

@fragment fn fs_oit_blit_clouds_accumulate(@builtin(position) pos: vec4<f32>) -> OitFragment {
    let p = vec2<i32>(pos.xy);
    var color = textureLoad(clouds_color, p, 0);
    if color.a <= 0.0 { discard; }
    color = vec4(color.rgb / color.a, color.a);
    let d = textureLoad(clouds_depth, p, 0);
    return OitFragment(oit_accumulate_fragment(color, vec4(pos.xy, d, 1.0)), d);
}
