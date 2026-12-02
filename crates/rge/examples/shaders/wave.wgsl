// A wavy distortion, like a flag or a reflection in water.
uniform amplitude: f32 = 0.06;
uniform frequency: f32 = 12.0;
uniform speed: f32 = 4.0;

fn fragment(f: Fragment) -> vec4<f32> {
    let offset = sin(f.uv.y * u.frequency + f.time * u.speed) * u.amplitude;
    return textureSample(tex, samp, f.uv + vec2(offset, 0.0)) * f.modulate;
}
