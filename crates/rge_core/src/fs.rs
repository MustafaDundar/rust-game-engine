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
//!
//! # `user://`: save data
//!
//! Like Godot, paths starting with `user://` point to a writable folder that
//! belongs to the game: on desktops a folder in the user's data directory, on
//! Android the app's private storage, in browsers the page's `localStorage`.
//! [`read`], [`write`](fn@write), [`remove`] and [`exists`] accept them, and so does every
//! loader (`PackedScene::save("user://level.ron")` works too). The app sets the
//! storage up at startup; headless code (tests, tools) gets an in-memory one.
//!
//! ```
//! rge_core::fs::write("user://saves/slot1.txt", b"level 3").unwrap();
//! assert_eq!(&*rge_core::fs::read("user://saves/slot1.txt").unwrap(), b"level 3");
//! ```

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, RwLock};

static EMBEDDED: LazyLock<RwLock<HashMap<PathBuf, &'static [u8]>>> =
    LazyLock::new(Default::default);

/// Prefix of paths inside the game's save folder.
pub const USER_PREFIX: &str = "user://";

/// Where `user://` files live. The platform layer installs one with
/// [`set_user_storage`]; implement it to store saves somewhere else (a cloud
/// save service, an encrypted file…).
pub trait UserStorage: Send + Sync {
    /// Reads a file; `name` is the part after `user://`, using `/` separators.
    fn read(&self, name: &str) -> io::Result<Vec<u8>>;
    /// Creates or replaces a file (creating folders as needed).
    fn write(&self, name: &str, data: &[u8]) -> io::Result<()>;
    fn remove(&self, name: &str) -> io::Result<()>;
    /// Names of all stored files, sorted.
    fn list(&self) -> Vec<String>;
    /// A real directory backing the storage, if any (shown to players or logged).
    fn root(&self) -> Option<PathBuf> {
        None
    }
}

/// Keeps `user://` files in memory (the default when no platform storage is set).
#[derive(Default)]
pub struct MemoryStorage(RwLock<std::collections::BTreeMap<String, Vec<u8>>>);

impl UserStorage for MemoryStorage {
    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        self.0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("user://{name}")))
    }
    fn write(&self, name: &str, data: &[u8]) -> io::Result<()> {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.to_owned(), data.to_vec());
        Ok(())
    }
    fn remove(&self, name: &str) -> io::Result<()> {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(name)
            .map(|_| ())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("user://{name}")))
    }
    fn list(&self) -> Vec<String> {
        self.0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect()
    }
}

/// Stores `user://` files in a directory. Writes go to a temporary file that
/// is then renamed, so a crash while saving never leaves a half-written save.
pub struct DirStorage {
    root: PathBuf,
}

impl DirStorage {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl UserStorage for DirStorage {
    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        std::fs::read(self.path(name))
    }
    fn write(&self, name: &str, data: &[u8]) -> io::Result<()> {
        let path = self.path(name);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut tmp = path.clone().into_os_string();
        tmp.push(".tmp");
        std::fs::write(&tmp, data)?;
        std::fs::rename(&tmp, &path)
    }
    fn remove(&self, name: &str) -> io::Result<()> {
        std::fs::remove_file(self.path(name))
    }
    fn list(&self) -> Vec<String> {
        fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let rel = format!("{prefix}{name}");
                if e.path().is_dir() {
                    walk(&e.path(), &format!("{rel}/"), out);
                } else if !name.ends_with(".tmp") {
                    out.push(rel);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root, "", &mut out);
        out.sort();
        out
    }
    fn root(&self) -> Option<PathBuf> {
        Some(self.root.clone())
    }
}

static STORAGE: LazyLock<RwLock<Box<dyn UserStorage>>> =
    LazyLock::new(|| RwLock::new(Box::new(MemoryStorage::default())));

/// Installs the storage behind `user://` (done by the app at startup).
pub fn set_user_storage(storage: Box<dyn UserStorage>) {
    *STORAGE.write().unwrap_or_else(|e| e.into_inner()) = storage;
}

/// The folder behind `user://`, if it is a real directory.
pub fn user_dir() -> Option<PathBuf> {
    STORAGE.read().unwrap_or_else(|e| e.into_inner()).root()
}

/// Every file in `user://`, as `user://…` paths.
pub fn list_user_files() -> Vec<String> {
    STORAGE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .list()
        .into_iter()
        .map(|n| format!("{USER_PREFIX}{n}"))
        .collect()
}

/// The standard per-user data folder for a game called `app_name`, like
/// Godot's custom user dir: `~/.local/share/<app>` (Linux, or
/// `$XDG_DATA_HOME/<app>`), `~/Library/Application Support/<app>` (macOS, and
/// the app sandbox on iOS) and
/// `%APPDATA%\<app>` (Windows).
pub fn default_user_dir(app_name: &str) -> Option<PathBuf> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        env("APPDATA")
    } else if cfg!(any(target_os = "macos", target_os = "ios")) {
        env("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local/share")))
    }?;
    Some(base.join(app_name))
}

/// Splits `user://name` into `name`, rejecting `..` so saves cannot escape the folder.
fn user_name(path: &Path) -> Option<io::Result<String>> {
    let s = path.to_str()?;
    let rest = s.strip_prefix(USER_PREFIX)?;
    let rest = rest.replace('\\', "/");
    let mut parts = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                return Some(Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("{s}: `..` is not allowed in user:// paths"),
                )));
            }
            p => parts.push(p),
        }
    }
    if parts.is_empty() {
        return Some(Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{s}: missing file name"),
        )));
    }
    Some(Ok(parts.join("/")))
}

fn storage() -> std::sync::RwLockReadGuard<'static, Box<dyn UserStorage>> {
    STORAGE.read().unwrap_or_else(|e| e.into_inner())
}

/// Writes a file (`user://` paths go to the save storage).
pub fn write(path: impl AsRef<Path>, data: impl AsRef<[u8]>) -> io::Result<()> {
    let path = path.as_ref();
    match user_name(path) {
        Some(name) => storage().write(&name?, data.as_ref()),
        None => std::fs::write(path, data),
    }
}

/// Deletes a file.
pub fn remove(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    match user_name(path) {
        Some(name) => storage().remove(&name?),
        None => std::fs::remove_file(path),
    }
}

/// Whether a file exists (embedded, in `user://` or on disk).
pub fn exists(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    match user_name(path) {
        Some(Ok(name)) => storage().read(&name).is_ok(),
        Some(Err(_)) => false,
        None => is_embedded(path) || path.is_file(),
    }
}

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

/// Reads a file: `user://` from the save storage, otherwise embedded data
/// first, then the filesystem.
pub fn read(path: impl AsRef<Path>) -> io::Result<Cow<'static, [u8]>> {
    let path = path.as_ref();
    if let Some(name) = user_name(path) {
        return storage().read(&name?).map(Cow::Owned);
    }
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

/// Saves any `serde` value as pretty RON (`user://` paths work), e.g. a save game:
///
/// ```
/// #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
/// struct Save { level: u32, coins: Vec<u32> }
/// let save = Save { level: 3, coins: vec![1, 4] };
/// rge_core::fs::save_ron("user://doc_slot.ron", &save).unwrap();
/// assert_eq!(rge_core::fs::load_ron::<Save>("user://doc_slot.ron").unwrap(), save);
/// ```
#[cfg(feature = "scene")]
pub fn save_ron<T: serde::Serialize>(path: impl AsRef<Path>, value: &T) -> io::Result<()> {
    let text = ron::ser::to_string_pretty(value, ron::ser::PrettyConfig::new())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write(path, text + "\n")
}

/// Loads a value saved with [`save_ron`].
#[cfg(feature = "scene")]
pub fn load_ron<T: serde::de::DeserializeOwned>(path: impl AsRef<Path>) -> io::Result<T> {
    let text = read_to_string(path)?;
    ron::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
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
    fn user_paths_use_the_storage_and_stay_inside_it() {
        write("user://fs_test/a.txt", "one").unwrap();
        assert!(exists("user://fs_test/./a.txt"));
        assert_eq!(read_to_string("user://fs_test/a.txt").unwrap(), "one");
        assert!(list_user_files().contains(&"user://fs_test/a.txt".to_string()));
        assert!(write("user://../escape.txt", "x").is_err());
        assert!(write("user://", "x").is_err());
        remove("user://fs_test/a.txt").unwrap();
        assert!(!exists("user://fs_test/a.txt"));
        assert!(read("user://fs_test/a.txt").is_err());
    }

    #[test]
    fn dir_storage_writes_atomically_and_lists_nested_files() {
        let root = std::env::temp_dir().join("rge_dir_storage_test");
        let _ = std::fs::remove_dir_all(&root);
        let s = DirStorage::new(&root);
        s.write("saves/slot1.ron", b"(level: 2)").unwrap();
        s.write("settings.cfg", b"[audio]").unwrap();
        s.write("saves/slot1.ron", b"(level: 3)").unwrap();
        assert_eq!(s.read("saves/slot1.ron").unwrap(), b"(level: 3)");
        assert_eq!(s.list(), ["saves/slot1.ron", "settings.cfg"]);
        assert!(!root.join("saves/slot1.ron.tmp").exists());
        s.remove("settings.cfg").unwrap();
        assert_eq!(s.list(), ["saves/slot1.ron"]);
        assert_eq!(s.root(), Some(root));
    }

    #[test]
    fn default_user_dir_ends_with_the_app_name() {
        if let Some(dir) = default_user_dir("My Game") {
            assert!(dir.ends_with("My Game"));
        }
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
