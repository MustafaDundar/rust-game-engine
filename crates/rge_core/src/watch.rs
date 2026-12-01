//! Polling file watcher for hot reloading scenes and assets.
//!
//! Polling a handful of files a couple of times per second costs next to
//! nothing, needs no extra dependency or background thread, and behaves the
//! same on every platform.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Watches files for changes by comparing their modification times.
///
/// ```no_run
/// # use rge_core::FileWatcher;
/// let mut watcher = FileWatcher::new(["level.ron", "coin.ron"]);
/// // every frame:
/// # let delta = 0.016;
/// if !watcher.poll(delta).is_empty() {
///     // reload the level
/// }
/// ```
#[derive(Clone, Debug)]
pub struct FileWatcher {
    files: Vec<(PathBuf, Option<SystemTime>)>,
    /// Seconds between checks.
    pub interval: f32,
    elapsed: f32,
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl FileWatcher {
    pub fn new<P: Into<PathBuf>>(paths: impl IntoIterator<Item = P>) -> Self {
        let mut w = Self {
            files: Vec::new(),
            interval: 0.5,
            elapsed: 0.0,
        };
        w.set_paths(paths);
        w
    }

    /// Replaces the watched files and records their current state.
    pub fn set_paths<P: Into<PathBuf>>(&mut self, paths: impl IntoIterator<Item = P>) {
        self.files = paths
            .into_iter()
            .map(|p| {
                let p = p.into();
                let t = modified(&p);
                (p, t)
            })
            .collect();
    }

    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.files.iter().map(|(p, _)| p.as_path())
    }

    /// Checks at most every `interval` seconds; returns the files that changed.
    pub fn poll(&mut self, delta: f32) -> Vec<PathBuf> {
        self.elapsed += delta;
        if self.elapsed < self.interval {
            return Vec::new();
        }
        self.elapsed = 0.0;
        self.check_now()
    }

    /// Checks immediately; returns the files that changed (or appeared/disappeared).
    pub fn check_now(&mut self) -> Vec<PathBuf> {
        let mut changed = Vec::new();
        for (path, last) in &mut self.files {
            let now = modified(path);
            if now != *last {
                *last = now;
                changed.push(path.clone());
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn detects_modifications() {
        let dir = std::env::temp_dir().join(format!("rge-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.ron");
        std::fs::write(&file, "1").unwrap();
        let mut w = FileWatcher::new([&file]);
        assert!(w.check_now().is_empty());

        // Push the modification time forward explicitly: filesystems differ in precision.
        let later = SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert!(w.poll(0.1).is_empty(), "waits for the interval");
        assert_eq!(w.poll(0.5), vec![file.clone()]);
        assert!(w.check_now().is_empty(), "reported once");

        std::fs::remove_file(&file).unwrap();
        assert_eq!(w.check_now(), vec![file], "deletion counts as a change");
    }
}
