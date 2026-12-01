//! File access with embedded files.
//!
//! Browsers have no filesystem, so a game that loads scenes, textures or fonts
//! from paths can embed those files into its binary instead — similar to the
//! `.pck` file Godot exports next to a game. Every loader in the engine reads
//! through [`read`], which returns an embedded file when one is registered
//! under that path and falls back to the real filesystem otherwise. The same
//! code therefore runs unchanged natively (with hot reloading of real files)
//! and in the browser.
//!
//! ```
//! rge_core::fs::embed("assets/hello.txt", b"hi");
//! assert_eq!(&*rge_core::fs::read("assets/./hello.txt").unwrap(), b"hi");
//! ```
//!
//! [`embed_files!`](crate::embed_files) embeds files relative to the calling
//! crate's `Cargo.toml` under their absolute build-time path, which matches
//! paths built with `env!("CARGO_MANIFEST_DIR")`.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, RwLock};

static EMBEDDED: LazyLock<RwLock<HashMap<PathBuf, &'static [u8]>>> =
    LazyLock::new(Default::default);

/// Removes `.` and resolves `..` without touching the filesystem.
pub fn normalize(path: impl AsRef<Path>) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.as_ref().components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// Registers `bytes` as the contents of `path`.
pub fn embed(path: impl AsRef<Path>, bytes: &'static [u8]) {
    let path = normalize(path);
    EMBEDDED
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(path, bytes);
}

/// Whether `path` is served from embedded data.
pub fn is_embedded(path: impl AsRef<Path>) -> bool {
    EMBEDDED
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(&normalize(path))
}

/// Reads a file: embedded data first, then the filesystem.
pub fn read(path: impl AsRef<Path>) -> io::Result<Cow<'static, [u8]>> {
    let path = path.as_ref();
    if let Some(bytes) = EMBEDDED
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(&normalize(path))
    {
        return Ok(Cow::Borrowed(bytes));
    }
    std::fs::read(path).map(Cow::Owned)
}

/// Reads a UTF-8 text file: embedded data first, then the filesystem.
pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    let bytes = read(path)?;
    String::from_utf8(bytes.into_owned()).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Embeds files into the binary; paths are relative to the calling crate's
/// `Cargo.toml` and are registered under their absolute build-time path.
///
/// ```ignore
/// rge::embed_files!("examples/scenes/level.ron", "examples/assets/tileset.png");
/// let scene = PackedScene::load(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/scenes/level.ron"));
/// ```
#[macro_export]
macro_rules! embed_files {
    ($($file:literal),* $(,)?) => {{
        $(
            $crate::fs::embed(
                concat!(env!("CARGO_MANIFEST_DIR"), "/", $file),
                include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/", $file)),
            );
        )*
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_lexically() {
        assert_eq!(normalize("a/./b/../c"), PathBuf::from("a/c"));
        assert_eq!(normalize("../x"), PathBuf::from("../x"));
        assert_eq!(normalize("/a/b/../../.."), PathBuf::from("/"));
    }

    #[test]
    fn embedded_files_win_over_disk() {
        let dir = std::env::temp_dir().join("rge_fs_test");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("data.txt");
        std::fs::write(&file, "disk").unwrap();
        assert_eq!(read_to_string(&file).unwrap(), "disk");
        assert!(!is_embedded(&file));

        embed(dir.join("sub/../data.txt"), b"embedded");
        assert!(is_embedded(&file));
        assert_eq!(read_to_string(&file).unwrap(), "embedded");
        assert!(read(dir.join("missing.txt")).is_err());
    }
}
