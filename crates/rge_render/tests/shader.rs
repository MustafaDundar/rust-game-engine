//! Validates the WGSL shader at test time instead of at first launch.

#[test]
fn sprite_shader_is_valid() {
    let source = include_str!("../src/sprite.wgsl");
    let module = naga::front::wgsl::parse_str(source).expect("WGSL parses");
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    )
    .validate(&module)
    .expect("WGSL validates");
}
