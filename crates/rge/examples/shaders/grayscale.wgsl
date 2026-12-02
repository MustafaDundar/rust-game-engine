// Grayscale, fading in and out over time (amount 0: full color).
fn fragment(f: Fragment) -> vec4<f32> {
    let amount = 0.5 + 0.5 * sin(f.time * 2.0);
    let gray = dot(f.color.rgb, vec3(0.299, 0.587, 0.114));
    return vec4(mix(f.color.rgb, vec3(gray), amount), f.color.a);
}
