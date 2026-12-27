// Channel numbers follow TextureChannel.
fn channel(texel: vec4<f32>, index: u32) -> f32 {
    if index == 4u {
        return dot(texel.rgb, vec3(1.0 / 3.0));
    }
    return texel[index];
}

fn factors(uv: vec2<f32>) -> vec2<f32> {
    var values = material.surface.xz;
    let flags = material.flags.x;
    var texel = vec4(1.0);
    if (flags & 16u) != 0u {
        texel = textureSample(metal_tex, normal_samp, uv);
        values.x *= channel(texel, material.flags.y);
    }
    if (flags & 32u) != 0u {
        // A glTF material usually has both numbers in one texel.
        if (flags & 64u) == 0u {
            texel = textureSample(rough_tex, normal_samp, uv);
        }
        values.y *= channel(texel, material.flags.z);
    }
    return values;
}

fn emission(uv: vec2<f32>) -> vec3<f32> {
    let light = material.emission;
    if (material.flags.x & 128u) == 0u {
        return light.rgb;
    }
    let color = textureSample(emission_tex, normal_samp, uv).rgb;
    if (material.flags.x & 256u) != 0u {
        return light.rgb * color;
    }
    return light.rgb + light.w * color;
}
