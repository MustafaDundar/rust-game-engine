fn scissor(alpha: f32) {
    if alpha < bitcast<f32>(material.flags.w) {
        discard;
    }
}
