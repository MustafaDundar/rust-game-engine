//! Validates the WGSL shader at test time instead of at first launch.

#[test]
fn own_shaders_are_valid() {
    for source in [
        include_str!("../src/sprite.wgsl"),
        include_str!("../src/scene3d/mesh.wgsl"),
        include_str!("../src/scene3d/mips.wgsl"),
    ] {
        rge_render::validate_wgsl(source).unwrap_or_else(|e| panic!("{e}"));
    }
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
