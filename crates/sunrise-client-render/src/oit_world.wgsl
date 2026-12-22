// Improved transparency's terrain stages (oit.wgsl has the shared maths;
// oit_fullscreen.wgsl has cull, composite and blit_clouds), appended to
// terrain.wgsl after oit.wgsl.
// The terrain's translucent layer, once per stage.
fn oit_terrain_color(in: TerrainOut) -> vec4<f32> {
    let color = sprite(in.uv, in.layer & 0x7fffu) * in.color;
    if color.a < OIT_ALPHA_CUTOUT { discard; }
    return color;
}
// Stage 1: (-nearest, furthest, nearest device depth, nearest opaque device
// depth), combined by max blending.
@fragment fn fs_oit_bounds(wire: TerrainWire) -> @location(0) vec4<f32> {
    let in = from_wire(wire);
    let color = oit_terrain_color(in);
    let linear = oit_linear_depth(in.clip.z);
    let opaque = select(0.0, in.clip.z, color.a > OIT_FULLY_OPAQUE_ALPHA);
    return vec4(-linear, linear, in.clip.z, opaque);
}
// Stage 2.
@fragment fn fs_oit_transmittance(wire: TerrainWire) -> OitCoefficients {
    let in = from_wire(wire);
    let color = oit_terrain_color(in);
    return oit_add_transmittance(1.0 - color.a, in.clip.z, in.clip.xy);
}
// Stage 3: premultiplied colour, weighted by the transmittance in front.
@fragment fn fs_oit_accumulate(wire: TerrainWire) -> @location(0) vec4<f32> {
    let in = from_wire(wire);
    let color = oit_terrain_color(in);
    let fogged = apply_terrain_fog(color, in.spherical, in.cylindrical, in.visibility, in.clip);
    let seen = oit_sample_transmittance(vec2<i32>(in.clip.xy),
        oit_normalize_depth(in.clip.z, in.clip.xy), 1.0 - fogged.a);
    let weighted_a = fogged.a * seen;
    if HDR_WRITE_LIGHT && globals.hdr_light.w != 0.0 {
        // Convert the surface before weighting: the light behind it is never its own.
        return vec4(hdr_written(fogged.rgb, 1.0, globals.hdr_settings, globals.hdr_gains) * weighted_a, weighted_a);
    }
    return vec4(fogged.rgb * weighted_a, weighted_a);
}
