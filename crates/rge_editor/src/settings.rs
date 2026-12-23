//! What the editor remembers: panel sizes, recent files and, for each project,
//! how to run it.

use std::path::{Path, PathBuf};

use rge::{ConfigFile, Variant, Vec2};

use crate::layout::Splits;

const MAX_RECENT: usize = 10;
/// The game's window if a project does not say.
pub const GAME_SIZE: Vec2 = Vec2::new(1280.0, 720.0);

/// How the scenes of a project are edited and run.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    /// What runs a scene, such as `cargo run -- {scene}`. Empty: the editor
    /// shows it without scripts.
    pub command: String,
    /// The size of the game's window.
    pub size: Vec2,
    /// The distance of the lines that things snap to.
    pub grid: f32,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            command: String::new(),
            size: GAME_SIZE,
            grid: 8.0,
        }
    }
}

/// The settings, kept in a file in `user://`.
pub struct Settings {
    file: String,
    config: ConfigFile,
}

impl Settings {
    /// `prefix` is a folder like `user://`.
    pub fn load(prefix: &str) -> Self {
        let file = format!("{prefix}editor.cfg");
        // Without the file, or with a broken one, everything starts anew.
        let config = ConfigFile::load(&file).unwrap_or_default();
        Self { file, config }
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.config.save(&self.file)
    }

    pub fn splits(&self) -> Splits {
        let all = Splits::default();
        let get = |key: &str, default: f32| {
            let value = self.config.get_f32("window", key, default);
            if value.is_finite() { value } else { default }
        };
        Splits {
            tree: get("tree", all.tree),
            inspector: get("inspector", all.inspector),
            output: get("output", all.output),
        }
    }

    pub fn set_splits(&mut self, splits: &Splits) {
        let mut set = |key: &str, value: f32| self.config.set_value("window", key, value);
        set("tree", splits.tree);
        set("inspector", splits.inspector);
        set("output", splits.output);
    }

    /// The files opened last, the newest first.
    pub fn recent(&self) -> Vec<PathBuf> {
        match self.config.get_value("files", "recent") {
            Some(Variant::Array(paths)) => {
                let paths = paths.iter().filter_map(Variant::as_str);
                paths.map(PathBuf::from).collect()
            }
            _ => Vec::new(),
        }
    }

    pub fn add_recent(&mut self, path: &Path) {
        let mut recent = self.recent();
        recent.retain(|p| p != path);
        recent.insert(0, path.to_path_buf());
        recent.truncate(MAX_RECENT);
        self.set_recent(&recent);
    }

    pub fn forget_recent(&mut self, path: &Path) {
        let mut recent = self.recent();
        recent.retain(|p| p != path);
        self.set_recent(&recent);
    }

    fn set_recent(&mut self, recent: &[PathBuf]) {
        let paths = recent.iter().map(|p| p.to_string_lossy().into_owned());
        let paths: Vec<Variant> = paths.map(Variant::Str).collect();
        self.config
            .set_value("files", "recent", Variant::Array(paths));
    }

    /// The settings of the project in `folder`.
    pub fn project(&self, folder: &Path) -> Project {
        let section = section(folder);
        let all = Project::default();
        let number = |key: &str, default: f32, least: f32, most: f32| {
            let value = self.config.get_f32(&section, key, default);
            if value.is_finite() {
                value.clamp(least, most)
            } else {
                default
            }
        };
        Project {
            command: self.config.get_string(&section, "command", ""),
            size: Vec2::new(
                number("width", all.size.x, 16.0, 16384.0),
                number("height", all.size.y, 16.0, 16384.0),
            ),
            grid: number("grid", all.grid, 0.5, 4096.0),
        }
    }

    pub fn set_project(&mut self, folder: &Path, project: &Project) {
        let section = section(folder);
        self.config
            .set_value(&section, "command", &*project.command);
        self.config.set_value(&section, "width", project.size.x);
        self.config.set_value(&section, "height", project.size.y);
        self.config.set_value(&section, "grid", project.grid);
    }
}

/// The section of a project. Names of sections cannot have brackets in them.
fn section(folder: &Path) -> String {
    let path = folder.to_string_lossy();
    let path = path.replace('%', "%25").replace('[', "%5b");
    format!("project {}", path.replace(']', "%5d"))
}

/// The folder of the project that a scene belongs to: the nearest one above it
/// with a `Cargo.toml`, else its own.
pub fn project_folder(scene: &Path) -> PathBuf {
    let own = scene.parent().unwrap_or(Path::new(""));
    let mut above = own.ancestors();
    let found = above.find(|p| p.join("Cargo.toml").is_file());
    found.unwrap_or(own).to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_come_back() {
        let mut settings = Settings::load("user://settings_test/");
        assert_eq!(settings.splits(), Splits::default());
        let folder = Path::new("/games/[a] 100%\\b");
        assert_eq!(settings.project(folder), Project::default());
        let project = Project {
            command: "cargo run -- \"{scene}\" [x]=1".to_owned(),
            size: Vec2::new(320.0, 180.0),
            grid: 16.0,
        };
        settings.set_project(folder, &project);
        let splits = Splits {
            tree: 200.0,
            ..Splits::default()
        };
        settings.set_splits(&splits);
        for i in 0..12 {
            settings.add_recent(Path::new(&format!("/s/{i}.ron")));
        }
        settings.add_recent(Path::new("/s/5.ron"));
        settings.save().expect("memory is always there");

        let settings = Settings::load("user://settings_test/");
        assert_eq!(settings.project(folder), project);
        assert_eq!(settings.splits(), splits);
        let recent = settings.recent();
        assert_eq!(recent.len(), MAX_RECENT);
        assert_eq!(recent[0], Path::new("/s/5.ron"));
        assert_eq!(recent[1], Path::new("/s/11.ron"));
    }
}
