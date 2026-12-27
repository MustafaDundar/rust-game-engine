// From light to the colors of a screen: the tonemapping of Godot 4 (its
// `tonemap_inc.glsl`). Only functions: they stand in front of `mesh.wgsl` and of
// `tonemap_pass.wgsl`, so that a scene looks the same whoever calls them.
//
// Light and colors are linear. Light has its exposure and is 0 to 4096; colors
// above 1 are cut off by what is drawn into. The numbers of a curve that are the
// same for all pixels are in `p`, from `RenderTonemap::new`.

fn reinhard_curve(x: vec3<f32>, white_squared: f32) -> vec3<f32> {
    return x * (1.0 + x / white_squared) / (1.0 + x);
}

fn filmic_curve(x: vec3<f32>) -> vec3<f32> {
    let above = x * (0.88 * x + 0.06) + 0.002;
    let below = x * (0.88 * x + 0.6) + 0.06;
    return above / below - 0.01 / 0.3;
}

fn aces_curve(x: vec3<f32>) -> vec3<f32> {
    let above = x * (x + 0.0245786) - 0.000090537;
    let below = x * (0.983729 * x + 0.432951) + 0.238081;
    return above / below;
}

fn aces(light: vec3<f32>, white: f32) -> vec3<f32> {
    // Into the colors that the curve is for, and back.
    let seen = aces_curve(1.8 * vec3(
        dot(light, vec3(0.59719, 0.35458, 0.04823)),
        dot(light, vec3(0.07600, 0.90834, 0.01566)),
        dot(light, vec3(0.02840, 0.13383, 0.83777)),
    ));
    return vec3(
        dot(seen, vec3(1.60475, -0.53108, -0.07367)),
        dot(seen, vec3(-0.10208, 1.10813, -0.00605)),
        dot(seen, vec3(-0.00327, -0.07276, 1.07602)),
    ) / white;
}

// Two curves that meet in middle grey, which stays as it is. `p`: contrast, toe,
// slope and shoulder.
fn agx_curve(x: vec3<f32>, p: vec4<f32>) -> vec3<f32> {
    let dark = pow(min(x, vec3(0.18)), vec3(p.x));
    let s = max(x - 0.18, vec3(0.0));
    let bright = p.z * s * (1.0 + s / p.w) / (1.0 + p.z * s / 0.82) + 0.18;
    return select(bright, dark / (dark + p.y), x < vec3(0.18));
}

fn agx(light: vec3<f32>, p: vec4<f32>) -> vec3<f32> {
    let seen = light.r * vec3(0.544814746, 0.140416948, 0.088810420)
        + light.g * vec3(0.373787398, 0.754137555, 0.178871756)
        + light.b * vec3(0.081397855, 0.105445497, 0.732317824);
    let shown = min(agx_curve(seen, p), vec3(1.0));
    return shown.r * vec3(1.964887412, -0.299313365, -0.164352743)
        + shown.g * vec3(-0.855988496, 1.326397965, -0.238183969)
        + shown.b * vec3(-0.108898916, -0.027084600, 1.402536712);
}

// `mode` is the number of the `ToneMapper`.
fn tonemap(light: vec3<f32>, mode: f32, p: vec4<f32>) -> vec3<f32> {
    if mode < 0.5 {
        return light;
    } else if mode < 1.5 {
        return reinhard_curve(light, p.x);
    } else if mode < 2.5 {
        return filmic_curve(light) / p.x;
    } else if mode < 3.5 {
        return aces(light, p.x);
    }
    return agx(light, p);
}
