// The light that `mesh.wgsl` drew into a float target becomes colors, before
// whatever is 2D is drawn over it.

struct Frame {
    // What only `mesh.wgsl` reads.
    for_meshes: array<vec4<f32>, 14>,
    tonemap: vec4<f32>,
    tonemap_params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var light: texture_2d<f32>;

// One triangle that covers everything.
@vertex
fn vs_tonemap(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2(f32(i & 1u), f32(i >> 1u));
    return vec4(corner * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_tonemap(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    // Both are of the same size.
    let seen = textureLoad(light, vec2<i32>(position.xy), 0);
    // Nothing was drawn there, and the picture has the color of the background.
    if seen.a == 0.0 {
        discard;
    }
    return vec4(tonemap(seen.rgb, frame.tonemap.x, frame.tonemap_params), 1.0);
}
