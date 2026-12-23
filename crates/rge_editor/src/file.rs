//! Opening and saving scenes without losing anything, and copies of unsaved
//! work for the next start.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use rge::PackedScene;
use rge::rge_core::fs;
use rge::rge_core::scene_file::NodeDesc;

use crate::document::{Document, Note, State, same};
use crate::literal::{quote, unquote};
use crate::text::{Key, NodeText, NodeUid, SceneText, each_value, read_scene, replace_ranges};

/// Why a file was not opened.
pub enum OpenError {
    /// It cannot be read, or the engine does not take it for a scene.
    Failed { path: PathBuf, message: String },
    /// The engine can read it, but the editor cannot keep its comments and
    /// layout. `copy` is the scene without them, in no file.
    Layout {
        path: PathBuf,
        message: String,
        copy: Box<Document>,
    },
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::Failed { path, message } | Self::Layout { path, message, .. }) = self;
        write!(f, "{}: {message}", path.display())
    }
}

impl std::fmt::Debug for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "OpenError({self})")
    }
}

/// Why a scene was not saved. The file is as it was.
#[derive(Clone, Debug, PartialEq)]
pub enum SaveError {
    /// It has no file yet: use [`Document::save_as`].
    NoPath,
    /// Somebody else changed the file. Ask, then [`Document::save_over`] it or
    /// [`Document::reload`] it.
    Changed,
    /// The text would not give this scene again. [`Document::save_plain`] can
    /// still save it.
    Text(String),
    Failed(String),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoPath => f.write_str("the scene has no file yet"),
            Self::Changed => f.write_str("another program changed the file"),
            Self::Text(m) => write!(f, "the scene cannot be saved with its comments: {m}"),
            Self::Failed(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for SaveError {}

/// What happened to the file of a document since it was read or written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OnDisk {
    Same,
    Changed,
    Gone,
}

/// Opens a scene file.
pub fn open(path: impl AsRef<Path>) -> Result<Document, OpenError> {
    let path = std::path::absolute(&path).unwrap_or(path.as_ref().to_path_buf());
    let failed = |message: String| OpenError::Failed {
        path: path.clone(),
        message,
    };
    let text = std::fs::read_to_string(&path).map_err(|e| failed(e.to_string()))?;
    let engine = read_scene(&text).map_err(failed)?;
    match keep_layout(&text, &engine) {
        Ok(scene) => {
            let mut document = Document::with_scene(scene);
            document.mark_saved();
            document.path = Some(path);
            document.on_disk = Some(text);
            Ok(document)
        }
        Err(message) => {
            let scene = without_layout(&engine).map_err(failed)?;
            Err(OpenError::Layout {
                copy: Box::new(Document::with_scene(scene)),
                path,
                message,
            })
        }
    }
}

/// The scene in a text, in no file but not modified either.
pub fn from_text(text: &str) -> Result<Document, String> {
    let engine = read_scene(text)?;
    let mut document = Document::with_scene(keep_layout(text, &engine)?);
    document.mark_saved();
    Ok(document)
}

/// Takes the text apart and checks that nothing of it gets lost.
fn keep_layout(text: &str, engine: &NodeDesc) -> Result<SceneText, String> {
    let scene = SceneText::parse(text)?;
    if scene.print() != text {
        return Err("its text cannot be kept".to_owned());
    }
    if !same(&scene.desc(), engine) {
        return Err("it is written in a way the editor does not know".to_owned());
    }
    Ok(scene)
}

/// The engine's own text for a scene, checked.
fn plain_text(scene: &NodeDesc) -> Result<String, String> {
    let scene = PackedScene {
        root: scene.clone(),
        base_dir: PathBuf::new(),
    };
    let text = scene.to_ron().map_err(|e| e.to_string())? + "\n";
    if !same(&read_scene(&text)?, &scene.root) {
        return Err("the scene cannot be written so that it stays the same".to_owned());
    }
    Ok(text)
}

fn without_layout(scene: &NodeDesc) -> Result<SceneText, String> {
    keep_layout(&plain_text(scene)?, scene)
}

impl Document {
    /// Saves the scene to its file. A scene without changes is not written.
    pub fn save(&mut self) -> Result<(), SaveError> {
        let path = self.path.clone().ok_or(SaveError::NoPath)?;
        match self.on_disk() {
            OnDisk::Changed => return Err(SaveError::Changed),
            OnDisk::Same if !self.is_modified() => return Ok(()),
            _ => {}
        }
        self.write(&path)
    }

    /// Saves the scene to its file, whatever is in there now.
    pub fn save_over(&mut self) -> Result<(), SaveError> {
        let path = self.path.clone().ok_or(SaveError::NoPath)?;
        self.write(&path)
    }

    /// Saves the scene to another file, which is its file from then on. Paths
    /// in the scene, also in the steps to undo, are changed to lead to the same
    /// files from there.
    pub fn save_as(&mut self, path: impl AsRef<Path>) -> Result<Vec<Note>, SaveError> {
        let failed = |e: io::Error| SaveError::Failed(e.to_string());
        let path = std::path::absolute(&path).map_err(failed)?;
        let to = path.parent().unwrap_or(Path::new("")).to_path_buf();
        // Paths in a scene without a file start at the working folder.
        let from = match self.path() {
            Some(_) => self.base_dir().to_path_buf(),
            None => std::env::current_dir().map_err(failed)?,
        };
        let mut notes = Vec::new();
        let mut moved = None;
        if real(&from) != real(&to) || self.path.is_none() {
            let mut rebase = Rebase {
                from: &from,
                to: &to,
                first: self.path.is_none(),
                notes: Vec::new(),
                done: HashMap::new(),
            };
            let now = rebase.scene(&self.now.scene).map_err(SaveError::Failed)?;
            notes = std::mem::take(&mut rebase.notes);
            let before = files(&self.now.scene, &from);
            if before != files(&now, &to) {
                let message = "paths in the scene would lead to other files from there";
                return Err(SaveError::Failed(message.to_owned()));
            }
            let mut old = self.states_mut();
            let mut scenes = Vec::new();
            for state in &old {
                scenes.push(rebase.scene(&state.scene).map_err(SaveError::Failed)?);
            }
            // Only now nothing can go wrong any more but the writing.
            check(&now)?;
            write(&path, &now.print())?;
            for (state, scene) in old.iter_mut().zip(scenes) {
                state.scene = scene;
            }
            moved = Some(now.print());
        }
        match moved {
            Some(text) => {
                self.on_disk = Some(text);
                self.mark_saved();
            }
            None => self.write(&path)?,
        }
        self.path = Some(path);
        Ok(notes)
    }

    /// Saves the scene without its comments and layout, for when they stand in
    /// the way ([`SaveError::Text`]). The old file is kept beside it: returns
    /// its new place.
    pub fn save_plain(&mut self) -> Result<Option<PathBuf>, SaveError> {
        let path = self.path.clone().ok_or(SaveError::NoPath)?;
        let text = plain_text(&self.now.scene.desc()).map_err(SaveError::Failed)?;
        let mut backup = None;
        match std::fs::read(&path) {
            Ok(old) => {
                let file = backup_path(&path);
                fs::write_atomic(&file, old).map_err(|e| failed(&file, &e))?;
                backup = Some(file);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(failed(&path, &e)),
        }
        write(&path, &text)?;
        self.on_disk = Some(text);
        self.mark_saved();
        Ok(backup)
    }

    fn write(&mut self, path: &Path) -> Result<(), SaveError> {
        check(&self.now.scene)?;
        let text = self.now.scene.print();
        write(path, &text)?;
        self.on_disk = Some(text);
        self.mark_saved();
        Ok(())
    }

    /// Compares the file with what was read or written last.
    pub fn on_disk(&self) -> OnDisk {
        let Some(path) = &self.path else {
            return OnDisk::Same;
        };
        match std::fs::read(path) {
            Ok(bytes) if Some(&*bytes) == self.on_disk.as_ref().map(|t| t.as_bytes()) => {
                OnDisk::Same
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => OnDisk::Gone,
            _ => OnDisk::Changed,
        }
    }

    /// Reads the file again. This is a step that can be undone. Nodes with the
    /// same path stay selected.
    pub fn reload(&mut self) -> Result<(), OpenError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let new = open(path)?;
        let selected: Vec<Vec<String>> = self
            .selection()
            .iter()
            .filter_map(|&n| node_path(&self.now.scene, n))
            .collect();
        let selection = selected
            .iter()
            .filter_map(|path| find_path(&new.now.scene, path))
            .collect();
        self.on_disk = new.on_disk;
        self.replace(
            State {
                scene: new.now.scene,
                selection,
            },
            "Reload",
        );
        self.mark_saved();
        Ok(())
    }

    /// Goes on with this scene although the file changed. The next save writes
    /// over it without asking.
    pub fn keep_mine(&mut self) {
        let text = self.path().and_then(|p| std::fs::read_to_string(p).ok());
        self.on_disk = text;
        self.saved = None;
    }
}

/// The names from the root to a node.
fn node_path(scene: &SceneText, node: NodeUid) -> Option<Vec<String>> {
    let way = scene.path(node)?;
    let nodes = (1..=way.len()).map(|i| scene.at(&way[..i]));
    nodes.map(|n| Some(n?.desc().name.clone())).collect()
}

fn find_path(scene: &SceneText, path: &[String]) -> Option<NodeUid> {
    let mut at = scene.root();
    for name in path {
        at = at.children().find(|c| c.desc().name == *name)?;
    }
    Some(at.uid())
}

/// Checks that the text of a scene gives the scene.
fn check(scene: &SceneText) -> Result<(), SaveError> {
    let read = read_scene(&scene.print()).map_err(SaveError::Text)?;
    if !same(&read, &scene.desc()) {
        let message = "reading it gives another scene".to_owned();
        return Err(SaveError::Text(message));
    }
    Ok(())
}

fn write(path: &Path, text: &str) -> Result<(), SaveError> {
    fs::write_atomic(path, text).map_err(|e| failed(path, &e))
}

fn failed(path: &Path, e: &io::Error) -> SaveError {
    SaveError::Failed(format!("{}: {e}", path.display()))
}

/// `level.ron.bak`, or with a number if there is one already.
fn backup_path(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let names = std::iter::once(String::new()).chain((2..).map(|i: u32| i.to_string()));
    names
        .map(|i| path.with_file_name(format!("{name}.bak{i}")))
        .find(|p| !p.exists())
        .expect("a free name exists")
}

// ---------------------------------------------------------------------------
// Files that a scene uses
// ---------------------------------------------------------------------------

/// The paths of files in a field: where they are in its value.
fn file_paths(node: &NodeText, field: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut out = Vec::new();
    let text = node.field(field).unwrap_or_default();
    // The engine has read it, so there are no errors.
    let _ = each_value(text, &mut |way, range| {
        let is_file = match field {
            "texture" | "normal_map" | "font" | "title_font" | "stream" | "instance" | "theme" => {
                way.is_empty()
            }
            "material" => way == [Key::Field("shader")],
            "tile_set" => way == [Key::Field("texture")],
            "tree_items" | "tree_root_item" => way.ends_with(&[Key::Field("icon")]),
            _ => false,
        };
        if is_file
            && let Some(path) = unquote(&text[range.clone()])
            && !path.is_empty()
            && !path.starts_with(fs::USER_PREFIX)
        {
            out.push((range, path));
        }
    });
    out
}

/// Every file a scene needs, as the engine finds them.
fn files(scene: &SceneText, base: &Path) -> HashSet<PathBuf> {
    let scene = PackedScene {
        root: scene.desc(),
        base_dir: base.to_path_buf(),
    };
    let user = |p: &PathBuf| !p.to_string_lossy().contains(fs::USER_PREFIX);
    let files = scene.dependencies();
    files.iter().filter(|p| user(p)).map(|p| real(p)).collect()
}

/// The place of a file with links followed, as far as there is something.
fn real(path: &Path) -> PathBuf {
    if let Ok(path) = path.canonicalize() {
        return path;
    }
    let Some(parent) = path.parent() else {
        return path.to_path_buf();
    };
    let mut out = real(parent);
    match path.components().next_back() {
        Some(Component::Normal(name)) => out.push(name),
        Some(Component::ParentDir) => drop(out.pop()),
        _ => {}
    }
    out
}

/// The way from a folder to a file, with `/`. `None` on another drive.
pub(crate) fn relative(folder: &Path, file: &Path) -> Option<String> {
    let (folder, file) = (real(folder), real(file));
    let (a, b): (Vec<_>, Vec<_>) = (folder.components().collect(), file.components().collect());
    let common = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return None;
    }
    let up = std::iter::repeat_n("..".to_owned(), a.len() - common);
    let down = b[common..].iter().map(|c| c.as_os_str().to_str());
    let down: Option<Vec<String>> = down.map(|c| c.map(str::to_owned)).collect();
    Some(up.chain(down?).collect::<Vec<_>>().join("/"))
}

/// Changes the paths of scenes that go to another folder.
struct Rebase<'a> {
    from: &'a Path,
    to: &'a Path,
    /// The scene had no file yet, so its absolute paths are only for now.
    first: bool,
    notes: Vec<Note>,
    /// Scenes that are the same stay the same.
    done: HashMap<*const NodeText, SceneText>,
}

impl Rebase<'_> {
    fn scene(&mut self, scene: &SceneText) -> Result<SceneText, String> {
        let key = Rc::as_ptr(scene.root());
        if let Some(done) = self.done.get(&key) {
            return Ok(done.clone());
        }
        let mut new = scene.clone();
        for node in scene.nodes() {
            for field in node.field_names() {
                let mut changes = Vec::new();
                for (range, old) in file_paths(node, field) {
                    if let Some(path) = self.path(node.uid(), &old) {
                        changes.push((range, quote(&path)));
                    }
                }
                if !changes.is_empty() {
                    let value = node.field(field).unwrap_or_default();
                    let value = replace_ranges(value, &changes);
                    new.set_field(node.uid(), field, Some(&value))?;
                }
            }
        }
        self.done.insert(key, new.clone());
        Ok(new)
    }

    /// The new path, if it has to change.
    fn path(&mut self, node: NodeUid, old: &str) -> Option<String> {
        if Path::new(old).is_absolute() && !self.first {
            return None;
        }
        let file = self.from.join(old);
        if real(&self.to.join(old)) == real(&file) && !Path::new(old).is_absolute() {
            return None;
        }
        relative(self.to, &file).or_else(|| {
            let path = fs::normalize(&file).to_string_lossy().replace('\\', "/");
            self.notes.push(Note {
                node: Some(node),
                text: format!("no relative path leads to {path}"),
            });
            Some(path)
        })
    }
}

// ---------------------------------------------------------------------------
// Recovery
// ---------------------------------------------------------------------------

const RECOVERY_NOTE: &str = "// Unsaved changes of ";

/// Keeps a copy of unsaved work in `user://`, for the case that the editor does
/// not come to its end.
pub struct Recovery {
    folder: String,
    /// The copy, and the scene in it.
    written: Option<(String, Rc<NodeText>)>,
    /// The file that the copy is for.
    original: Option<PathBuf>,
    at: f64,
}

impl Recovery {
    /// `prefix` is a folder like `user://`.
    pub fn new(prefix: &str) -> Self {
        Self {
            folder: format!("{prefix}recovery/"),
            written: None,
            original: None,
            at: f64::NEG_INFINITY,
        }
    }

    /// Writes the copy if there is something new, at most once a second. Call
    /// it after each edit, before anything else sees the scene, and in every
    /// frame. `now` is the time in seconds.
    pub fn update(&mut self, document: &Document, now: f64) -> io::Result<()> {
        if !document.is_modified() {
            return self.clear();
        }
        let root = document.scene().root();
        let same = self
            .written
            .as_ref()
            .is_some_and(|w| Rc::ptr_eq(&w.1, root));
        // Another document does not wait.
        let other = self.original.as_deref() != document.path();
        if same || (!other && (0.0..1.0).contains(&(now - self.at))) {
            return Ok(());
        }
        if other {
            self.clear()?;
            self.original = document.path().map(Path::to_path_buf);
        }
        self.at = now;
        let original = document.path().map(|p| p.to_string_lossy().into_owned());
        let file = match &self.written {
            Some((file, _)) => file.clone(),
            None => self.new_file(&original),
        };
        let original = quote(&original.unwrap_or_default());
        let text = format!("{RECOVERY_NOTE}{original}\n{}", document.scene().print());
        fs::write(&file, text)?;
        self.written = Some((file, root.clone()));
        Ok(())
    }

    /// A name for a copy. Those that were left behind stay as they are.
    fn new_file(&self, original: &Option<String>) -> String {
        let mut hash = DefaultHasher::new();
        (original, std::process::id()).hash(&mut hash);
        let name = |n: u64| format!("{}{:016x}.ron", self.folder, hash.finish().wrapping_add(n));
        let mut free = (0..).map(name).filter(|f| !fs::exists(f));
        free.next().unwrap_or_default()
    }

    /// Deletes the copy: the work is saved, or the user does not want it.
    pub fn clear(&mut self) -> io::Result<()> {
        self.at = f64::NEG_INFINITY;
        match self.written.take() {
            Some((file, _)) => fs::remove(file),
            None => Ok(()),
        }
    }

    /// Copies that were left behind.
    pub fn found(&self) -> Vec<Recovered> {
        let mut out = Vec::new();
        for file in fs::list_user_files() {
            if !file.starts_with(&self.folder) || self.written.as_ref().is_some_and(|w| w.0 == file)
            {
                continue;
            }
            let Ok(text) = fs::read_to_string(&file) else {
                continue;
            };
            let Some((note, text)) = text.split_once('\n') else {
                continue;
            };
            let Some(original) = note.strip_prefix(RECOVERY_NOTE).and_then(unquote) else {
                continue;
            };
            out.push(Recovered {
                original: (!original.is_empty()).then(|| original.into()),
                text: text.to_owned(),
                file,
            });
        }
        out
    }
}

/// Unsaved work of an editor that did not come to its end.
#[derive(Clone, Debug)]
pub struct Recovered {
    file: String,
    text: String,
    /// The file it belongs to. `None`: it had none yet.
    pub original: Option<PathBuf>,
}

impl Recovered {
    /// Opens the work as unsaved changes of its file. The copy stays until
    /// [`Self::discard`]: call it when the document has its own.
    pub fn open(&self) -> Result<Document, String> {
        let mut document = from_text(&self.text)?;
        document.saved = None;
        document.path = self.original.clone();
        let disk = document.path().map(std::fs::read_to_string);
        document.on_disk = disk.and_then(Result::ok);
        Ok(document)
    }

    pub fn discard(self) -> io::Result<()> {
        fs::remove(self.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_without_its_layout() {
        let text = "// gone\n(name: \"A\", children: [(name: \"B\", z_index: 3)])";
        let engine = read_scene(text).expect("a scene");
        let scene = without_layout(&engine).expect("works");
        assert_eq!(scene.desc(), engine);
        assert!(!scene.print().contains("gone"));
    }

    #[test]
    fn what_reads_differently_is_noticed() {
        let engine = read_scene("(name: \"A\")").expect("a scene");
        assert!(keep_layout("(name: \"B\")", &engine).is_err());
        assert!(keep_layout("(name: \"A\")", &engine).is_ok());
    }

    #[test]
    fn relative_paths() {
        for (folder, file, path) in [
            ("/no/a", "/no/a/x.png", "x.png"),
            ("/no/a", "/no/b/x.png", "../b/x.png"),
            ("/no/a/b", "/no/a/../c/x.png", "../../c/x.png"),
        ] {
            let found = relative(Path::new(folder), Path::new(file));
            assert_eq!(found.as_deref(), Some(path));
        }
    }
}
