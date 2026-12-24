//! The still 3D scenes of the golden images, for a browser: the page's canvas
//! names one in `data-scene`. `tools/web_golden.mjs` starts it, and compares
//! what WebGL2 draws with the same PNGs as `tests/golden.rs`.
//!
//! On a desktop it shows the first scene, or the one named in the command line:
//! `cargo run -p rge --example web_golden -- bars_3d`

#[path = "../tests/golden/scenes_3d.rs"]
mod scenes;

fn main() -> Result<(), rge::RunError> {
    let name = name().unwrap_or_else(|| scenes::SCENES[0].name.into());
    let scene = scenes::SCENES.iter().find(|s| s.name == name);
    let scene = scene.unwrap_or_else(|| panic!("there is no scene {name:?}"));
    let (width, height) = scene.size;
    rge::run((scene.config)().with_size(width, height), scene.setup)
}

#[cfg(target_arch = "wasm32")]
fn name() -> Option<String> {
    let document = web_sys::window()?.document()?;
    document
        .get_element_by_id("rge")?
        .get_attribute("data-scene")
}

#[cfg(not(target_arch = "wasm32"))]
fn name() -> Option<String> {
    std::env::args().nth(1)
}
