//! `rge_editor [scene.ron]` opens the scene editor.
//! `rge_editor --preview scene.ron` shows a scene as a game does, without its
//! scripts.

use std::path::{Path, PathBuf};

use rge::{AppConfig, PackedScene, SceneTree, Vec2};
use rge_editor::editor::{Options, setup};
use rge_editor::settings::GAME_SIZE;

const HELP: &str = "\
Usage: rge_editor [SCENE]
       rge_editor --preview SCENE [--size WIDTHxHEIGHT]

Opens a scene file (.ron) in the editor, or shows it without its scripts.";

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Start {
    Edit(Option<PathBuf>),
    Preview(PathBuf, Vec2),
    Help,
}

fn arguments(args: impl IntoIterator<Item = String>) -> Result<Start, String> {
    let mut scene = None;
    let mut preview = false;
    let mut size = GAME_SIZE;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match &*arg {
            "-h" | "--help" => return Ok(Start::Help),
            "--preview" => preview = true,
            "--size" => {
                let text = args.next().unwrap_or_default();
                let parts = text.split_once('x');
                let numbers = parts.and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                size = numbers
                    .map(|(w, h)| Vec2::new(w, h))
                    .filter(|s: &Vec2| s.min_element() >= 1.0 && s.max_element() <= 16384.0)
                    .ok_or(format!("--size needs a size like 1280x720, not \"{text}\""))?;
            }
            _ if arg.starts_with("--") => return Err(format!("unknown option {arg}")),
            _ if scene.is_some() => return Err("only one scene can be opened".to_owned()),
            _ => scene = Some(PathBuf::from(arg)),
        }
    }
    match (preview, scene) {
        (true, Some(scene)) => Ok(Start::Preview(scene, size)),
        (true, None) => Err("--preview needs a scene".to_owned()),
        (false, scene) => Ok(Start::Edit(scene)),
    }
}

fn main() -> std::process::ExitCode {
    let start = arguments(std::env::args().skip(1)).unwrap_or_else(|e| {
        eprintln!("{e}\n\n{HELP}");
        std::process::exit(2);
    });
    let result = match start {
        Start::Help => {
            println!("{HELP}");
            return std::process::ExitCode::SUCCESS;
        }
        Start::Edit(scene) => {
            let config = AppConfig {
                title: "RGE Editor".to_owned(),
                width: 1440,
                height: 900,
                min_size: Some((640, 480)),
                // Its Quit would not ask about unsaved changes.
                macos_menu: false,
                ..Default::default()
            };
            let options = Options {
                scene,
                ..Options::default()
            };
            rge::run(config, |tree| {
                setup(tree, options);
            })
        }
        Start::Preview(scene, size) => preview(&scene, size),
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Shows a scene: everything in it runs but its scripts, which are in the
/// game's own program.
fn preview(path: &Path, size: Vec2) -> Result<(), rge::RunError> {
    let scene = PackedScene::load(path).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let name = path.file_name().unwrap_or(path.as_os_str());
    let name = name.to_string_lossy().into_owned();
    let mut scripts = Vec::new();
    find_scripts(&scene.root, &mut scripts);
    let title = match scripts.is_empty() {
        true => name,
        false => format!("{name} - without scripts"),
    };
    if !scripts.is_empty() {
        println!("Shown without these scripts: {}", scripts.join(", "));
        println!("Setup in the editor says how to run the game that has them.");
    }
    let config = AppConfig {
        title,
        width: size.x as u32,
        height: size.y as u32,
        ..Default::default()
    };
    rge::run(config, move |tree| show(tree, &scene))
}

fn show(tree: &mut SceneTree, scene: &PackedScene) {
    let (node, problems) = scene.instantiate_lenient(tree);
    for problem in problems {
        // These were named already.
        if !matches!(problem.error, rge::SceneError::UnknownScript { .. }) {
            eprintln!("{}", problem.error);
        }
    }
    let root = tree.root();
    tree.add_child(root, node);
}

fn find_scripts(node: &rge::rge_core::scene_file::NodeDesc, found: &mut Vec<String>) {
    if let Some(script) = node.script.as_ref().filter(|s| !found.contains(s)) {
        found.push(script.clone());
    }
    node.children.iter().for_each(|c| find_scripts(c, found));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line() {
        let read = |text: &str| arguments(text.split_whitespace().map(str::to_owned));
        assert_eq!(read(""), Ok(Start::Edit(None)));
        assert_eq!(read("a.ron"), Ok(Start::Edit(Some("a.ron".into()))));
        let preview = Start::Preview("a.ron".into(), Vec2::new(320.0, 180.0));
        assert_eq!(read("--preview a.ron --size 320x180"), Ok(preview));
        assert_eq!(read("--help"), Ok(Start::Help));
        for bad in ["--preview", "a.ron b.ron", "--fast", "a.ron --size 3"] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
