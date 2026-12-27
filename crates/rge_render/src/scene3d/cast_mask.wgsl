struct Mask {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
    @location(2) depth: f32,
};

fn mask(clip: vec4<f32>, uv: vec2<f32>, color: vec4<f32>) -> Mask {
    return Mask(clip, uv * material.uv_scale_offset.xy + material.uv_scale_offset.zw,
        select(1.0, color.a, (material.flags.x & 2u) != 0u), clip.z);
}

@vertex
fn vs_mask(v: Vertex, @location(2) uv: vec2<f32>, @location(3) color: vec4<f32>) -> Mask {
    return mask(cast_position(v), uv, color);
}

@vertex
fn vs_mask_crossing(v: Vertex, @location(2) uv: vec2<f32>, @location(3) color: vec4<f32>) -> Mask {
    var out = mask(project(v), uv, color);
    out.clip.z = 0.0;
    return out;
}

fn cut(in: Mask) {
    let alpha = textureSample(albedo_tex, albedo_samp, in.uv).a * material.albedo.a;
    scissor(alpha * in.alpha);
}

@fragment
fn fs_mask(in: Mask) {
    cut(in);
}

@fragment
fn fs_mask_crossing(in: Mask) -> @builtin(frag_depth) f32 {
    cut(in);
    return saturate(in.depth);
}
