//! Validates the WGSL shader at test time instead of at first launch.

/// As the renderer puts them together.
const MESH: &str = concat!(
    include_str!("../src/scene3d/tonemap.wgsl"),
    include_str!("../src/scene3d/material.wgsl"),
    include_str!("../src/scene3d/mesh.wgsl"),
    include_str!("../src/scene3d/factors.wgsl"),
    include_str!("../src/scene3d/solid.wgsl"),
    include_str!("../src/scene3d/flat.wgsl"),
    include_str!("../src/scene3d/shadows.wgsl")
);

#[test]
fn own_shaders_are_valid() {
    for source in [
        include_str!("../src/sprite.wgsl"),
        MESH,
        include_str!("../src/scene3d/cast.wgsl"),
        concat!(
            include_str!("../src/scene3d/tonemap.wgsl"),
            include_str!("../src/scene3d/material.wgsl"),
            include_str!("../src/scene3d/mesh.wgsl"),
            include_str!("../src/scene3d/factors.wgsl"),
            include_str!("../src/scene3d/solid.wgsl"),
            include_str!("../src/scene3d/flat.wgsl"),
            include_str!("../src/scene3d/plain.wgsl")
        ),
        concat!(
            include_str!("../src/scene3d/tonemap.wgsl"),
            include_str!("../src/scene3d/tonemap_pass.wgsl")
        ),
        include_str!("../src/scene3d/mips.wgsl"),
    ] {
        rge_render::validate_wgsl(source).unwrap_or_else(|e| panic!("{e}"));
    }
}

/// WebGL2 promises no more than 16 textures for each stage and 15 numbers between
/// them.
#[test]
fn the_mesh_shader_leaves_room() {
    let module = naga::front::wgsl::parse_str(MESH).expect("valid");
    let globals = module.global_variables.iter();
    let of = |(_, v): &(_, &naga::GlobalVariable)| {
        matches!(module.types[v.ty].inner, naga::TypeInner::Image { .. })
    };
    assert!((1..=16).contains(&globals.filter(of).count()));
    let out = module.types.iter().find_map(|(_, t)| match &t.inner {
        naga::TypeInner::Struct { members, .. } if t.name.as_deref() == Some("VsOut") => {
            Some(members.iter())
        }
        _ => None,
    });
    let is_location =
        |m: &&naga::StructMember| matches!(m.binding, Some(naga::Binding::Location { .. }));
    let locations = out.expect("it is there").filter(is_location).count();
    assert!((1..=15).contains(&locations), "{locations}");
}

#[test]
fn material_shaders_slot_into_the_sprite_shader() {
    let shader = rge_core::Shader::parse(
        "uniform flash: f32 = 0.0;\nuniform tint: vec4<f32> = vec4(1.0, 1.0, 1.0, 1.0);\n\
         fn fragment(f: Fragment) -> vec4<f32> {\n\
             let c = textureSample(tex, samp, f.uv) * f.modulate * u.tint;\n\
             let wave = sin(f.time + f.screen_uv.x * 10.0) * f.texture_pixel_size.x;\n\
             return vec4(mix(c.rgb, vec3(1.0), u.flash) + wave, c.a);\n\
         }\n",
    )
    .unwrap();
    let source = rge_render::material_wgsl(&shader);
    rge_render::validate_wgsl(&source).expect("material shader validates");

    // Mistakes are reported (with the line) instead of reaching the GPU.
    let bad = rge_core::Shader::parse("fn fragment(f: Fragment) -> vec4<f32> { return f.colour; }")
        .unwrap();
    let err = rge_render::validate_wgsl(&rge_render::material_wgsl(&bad)).unwrap_err();
    assert!(err.contains("colour"), "{err}");
}

#[test]
fn example_shaders_compile() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../rge/examples/shaders");
    let mut count = 0;
    for entry in std::fs::read_dir(&dir).expect("examples/shaders") {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "wgsl") {
            let source = std::fs::read_to_string(&path).unwrap();
            let shader = rge_core::Shader::parse(&source)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            rge_render::validate_wgsl(&rge_render::material_wgsl(&shader))
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            count += 1;
        }
    }
    assert!(count >= 6);
}

#[path = "../src/scene3d/normal_shader.rs"]
mod normal_shader;

#[test]
fn normal_maps_on_webgl2() {
    use naga::back::glsl;
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    let options = glsl::Options {
        version: glsl::Version::Embedded {
            version: 300,
            is_webgl: true,
        },
        ..Default::default()
    };
    for source in [
        normal_shader::LEVELS.to_owned(),
        concat!(
            include_str!("../src/scene3d/cast.wgsl"),
            include_str!("../src/scene3d/material.wgsl"),
            include_str!("../src/scene3d/scissor.wgsl"),
            include_str!("../src/scene3d/cast_mask.wgsl")
        )
        .to_owned(),
        normal_shader::shader(false, true, false, false),
        normal_shader::shader(true, true, false, false),
        normal_shader::shader(false, false, true, true),
        normal_shader::shader(true, true, true, true),
        normal_shader::shader(true, false, false, true),
    ] {
        rge_render::validate_wgsl(&source).unwrap_or_else(|e| panic!("{e}"));
        let module = naga::front::wgsl::parse_str(&source).unwrap();
        let resources = module
            .global_variables
            .iter()
            .filter(|(_, v)| {
                matches!(
                    module.types[v.ty].inner,
                    naga::TypeInner::Image { .. } | naga::TypeInner::Sampler { .. }
                )
            })
            .count();
        assert!(resources <= 16, "{resources}");
        let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap();
        for entry in &module.entry_points {
            let pipeline = glsl::PipelineOptions {
                shader_stage: entry.stage,
                entry_point: entry.name.clone(),
                multiview: None,
            };
            let mut code = String::new();
            glsl::Writer::new(
                &mut code,
                &module,
                &info,
                &options,
                &pipeline,
                Default::default(),
            )
            .unwrap()
            .write()
            .unwrap();
            assert!(code.starts_with("#version 300 es"));
        }
    }
}
