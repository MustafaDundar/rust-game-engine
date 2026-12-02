// An outline around the sprite's shape: transparent pixels next to opaque
// ones get the outline color.
uniform width: f32 = 1.0;
uniform outline_color: vec4<f32> = vec4(1.0, 0.85, 0.2, 1.0);

fn fragment(f: Fragment) -> vec4<f32> {
    let d = f.texture_pixel_size * u.width;
    var around = 0.0;
    around = max(around, textureSample(tex, samp, f.uv + vec2(d.x, 0.0)).a);
    around = max(around, textureSample(tex, samp, f.uv - vec2(d.x, 0.0)).a);
    around = max(around, textureSample(tex, samp, f.uv + vec2(0.0, d.y)).a);
    around = max(around, textureSample(tex, samp, f.uv - vec2(0.0, d.y)).a);
    let outline = vec4(u.outline_color.rgb, u.outline_color.a * around);
    return mix(outline, f.color, f.color.a);
}
