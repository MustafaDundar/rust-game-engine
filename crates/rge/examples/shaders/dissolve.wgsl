// Dissolve: pixels burn away in a noise pattern, with a glowing edge.
uniform progress: f32 = 0.0;
uniform edge_color: vec4<f32> = vec4(1.0, 0.45, 0.1, 1.0);

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

// Value noise: smooth random bumps.
fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash(i);
    let b = hash(i + vec2(1.0, 0.0));
    let c = hash(i + vec2(0.0, 1.0));
    let d = hash(i + vec2(1.0, 1.0));
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

fn fragment(f: Fragment) -> vec4<f32> {
    let n = noise(f.uv * 8.0);
    if n < u.progress {
        return vec4(0.0);
    }
    let edge = 1.0 - smoothstep(0.0, 0.08, n - u.progress);
    let rgb = mix(f.color.rgb, u.edge_color.rgb, edge * step(0.001, u.progress));
    return vec4(rgb, f.color.a);
}
