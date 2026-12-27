struct Material {
    albedo: vec4<f32>,
    // uv1_scale (xy) and uv1_offset (zw).
    uv_scale_offset: vec4<f32>,
    // x: bit 0: unshaded; bit 1: vertex colors count; bit 2: alpha counts;
    // bit 3: crisp pixels; bits 4, 5: metal and roughness maps; bit 6: shared;
    // bits 7, 8: emission map and multiply. y, z: channels. w: alpha threshold.
    flags: vec4<u32>,
    // Metallic, reflectance of a non-metal seen head on, roughness, normal scale.
    surface: vec4<f32>,
    // Light including energy (rgb), energy alone (w).
    emission: vec4<f32>,
};

@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var albedo_tex: texture_2d<f32>;
@group(1) @binding(2) var albedo_samp: sampler;
