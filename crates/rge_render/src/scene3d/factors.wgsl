fn factors(uv: vec2<f32>) -> vec2<f32> {
    return material.surface.xz;
}

fn emission(uv: vec2<f32>) -> vec3<f32> {
    // A Multiply map may mask out all the light.
    if (material.flags.x & 384u) == 384u {
        return vec3(0.0);
    }
    return material.emission.rgb;
}
