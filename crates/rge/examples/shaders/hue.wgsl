// Rotates the hue over time: a rainbow power-up.
uniform speed: f32 = 1.0;

fn fragment(f: Fragment) -> vec4<f32> {
    let angle = f.time * u.speed * 6.2831853;
    // Rodrigues rotation around the gray axis.
    let k = vec3(0.57735);
    let c = f.color.rgb;
    let rotated = c * cos(angle) + cross(k, c) * sin(angle) + k * dot(k, c) * (1.0 - cos(angle));
    return vec4(rotated, f.color.a);
}
