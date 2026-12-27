pub const LEVELS: &str = concat!(
    include_str!("slopes.wgsl"),
    include_str!("normal_mips.wgsl")
);

pub fn shader(shadows: bool, normals: bool, maps: bool, scissor: bool) -> String {
    let group = if shadows { 3 } else { 2 };
    let mut source = concat!(
        include_str!("tonemap.wgsl"),
        include_str!("material.wgsl"),
        include_str!("mesh.wgsl")
    )
    .to_owned();
    source.push_str(if shadows {
        include_str!("shadows.wgsl")
    } else {
        include_str!("plain.wgsl")
    });
    source.push_str(if normals {
        concat!(include_str!("slopes.wgsl"), include_str!("normal.wgsl"))
    } else {
        include_str!("flat.wgsl")
    });
    source.push_str(if scissor {
        include_str!("scissor.wgsl")
    } else {
        include_str!("solid.wgsl")
    });
    source.push_str(if maps {
        include_str!("maps.wgsl")
    } else {
        include_str!("factors.wgsl")
    });
    if normals || maps {
        source.push_str(&format!(
            "
@group({group}) @binding(0) var normal_tex: texture_2d<f32>;
@group({group}) @binding(1) var normal_samp: sampler;"
        ));
    }
    if maps {
        source.push_str(&format!(
            "
@group({group}) @binding(2) var metal_tex: texture_2d<f32>;
@group({group}) @binding(3) var rough_tex: texture_2d<f32>;
@group({group}) @binding(4) var emission_tex: texture_2d<f32>;"
        ));
    }
    source
}
