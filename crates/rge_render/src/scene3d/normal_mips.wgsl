@group(0) @binding(0) var source: texture_2d<f32>;

@vertex
fn vs_level(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2(f32(i & 1u), f32(i >> 1u));
    return vec4(corner * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_linear(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(source, vec2<i32>(at.xy), 0);
}

@fragment
fn fs_srgb(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    // Undo the conversion on individual texels, before any filtering.
    let c = textureLoad(source, vec2<i32>(at.xy), 0);
    let rgb = select(1.055 * pow(c.rgb, vec3(1.0 / 2.4)) - 0.055, c.rgb * 12.92, c.rgb <= vec3(0.0031308));
    return vec4(rgb, c.a);
}

fn average(at: vec4<f32>, normals: bool) -> vec4<f32> {
    // Odd sizes share a row or column between two neighbors.
    let size = vec2<i32>(textureDimensions(source));
    let ratio = vec2<f32>(size) / vec2<f32>(max(size / 2, vec2(1)));
    let start = floor(at.xy) * ratio;
    let end = start + ratio;
    let first = vec2<i32>(start);
    let limit = min(vec2<i32>(ceil(end)), size);
    var sum = vec4(0.0);
    for (var y = first.y; y < limit.y; y++) {
        for (var x = first.x; x < limit.x; x++) {
            let pos = vec2<i32>(x, y);
            let corner = vec2<f32>(pos);
            let weight = min(corner + 1.0, end) - max(corner, start);
            var texel = textureLoad(source, pos, 0);
            if normals {
                let xy = slopes(texel.rg);
                let z = sqrt(max(0.0, 1.0 - dot(xy, xy)));
                texel = vec4(normalize(vec3(xy, z)), 0.0);
            }
            sum += texel * weight.x * weight.y;
        }
    }
    if !normals {
        return sum / (ratio.x * ratio.y);
    }
    let mean = sum.xy / max(length(sum.xyz), 1e-6);
    return vec4(mean * 0.5 + 0.5, 0.0, 1.0);
}

@fragment
fn fs_smaller(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return average(at, true);
}

@fragment
fn fs_numbers(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return average(at, false);
}
