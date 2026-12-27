// Makes the smaller copies of a texture, each from the one before it. The views
// make linear colors of sRGB ones, and back.

@group(0) @binding(0) var larger: texture_2d<f32>;

// One triangle that covers everything.
@vertex
fn vs_level(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2(f32(i & 1u), f32(i >> 1u));
    return vec4(corner * 4.0 - 1.0, 0.0, 1.0);
}

fn average(at: vec4<f32>, emission: bool) -> vec4<f32> {
    let last = vec2<i32>(textureDimensions(larger)) - 1;
    let first = vec2<i32>(at.xy) * 2;
    var sum = vec4(0.0);
    var weighted = vec3(0.0);
    for (var i = 0; i < 4; i++) {
        let texel = textureLoad(larger, min(first + vec2(i & 1, i >> 1u), last), 0);
        sum += texel;
        weighted += texel.rgb * texel.a;
    }
    if emission {
        return sum / 4.0;
    }
    // What nobody sees gives no color to its neighbors. Where nothing is seen,
    // the color still counts: for materials without transparency.
    let color = select(sum.rgb / 4.0, weighted / max(sum.a, 1e-6), sum.a > 0.0);
    return vec4(color, sum.a / 4.0);
}

@fragment
fn fs_level(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return average(at, false);
}

@fragment
fn fs_emission(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return average(at, true);
}
