// Hit flash: blends the sprite toward a color (white by default).
uniform flash: f32 = 0.0;
uniform flash_color: vec4<f32> = vec4(1.0, 1.0, 1.0, 1.0);

fn fragment(f: Fragment) -> vec4<f32> {
    return vec4(mix(f.color.rgb, u.flash_color.rgb, u.flash), f.color.a);
}
