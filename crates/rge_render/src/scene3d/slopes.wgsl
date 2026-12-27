// Neither of the middle bytes can say exactly zero.
fn slopes(rg: vec2<f32>) -> vec2<f32> {
    let xy = 2.0 * rg - 1.0;
    return select(xy, vec2(0.0), abs(xy) <= vec2(1.001 / 255.0));
}
