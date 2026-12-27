pub const LEVELS: &str = concat!(
    include_str!("slopes.wgsl"),
    include_str!("normal_mips.wgsl")
);

pub fn shader(shadows: bool) -> String {
    let group = if shadows { 3 } else { 2 };
    let visibility = if shadows {
        include_str!("shadows.wgsl")
    } else {
        include_str!("plain.wgsl")
    };
    let mesh = concat!(
        include_str!("tonemap.wgsl"),
        include_str!("mesh.wgsl"),
        include_str!("slopes.wgsl"),
        include_str!("normal.wgsl")
    );
    format!(
        "{mesh}{visibility}
@group({group}) @binding(0) var normal_tex: texture_2d<f32>;
@group({group}) @binding(1) var normal_samp: sampler;"
    )
}
