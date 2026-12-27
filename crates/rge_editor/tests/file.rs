//! Opening and saving: nothing is lost, whatever happens.

use std::path::{Path, PathBuf};

use rge::rge_core::fs as rge_fs;
use rge::{PackedScene, SceneTree};
use rge_editor::document::{Document, Edit, FieldChange};
use rge_editor::file::{OnDisk, OpenError, Recovery, SaveError, open};
use rge_editor::text::{NodeUid, read_scene};

/// A folder that goes away with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("rge_editor_{name}_{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("a folder");
        Self(dir)
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        std::fs::write(&path, text).expect("writable");
        path
    }

    /// The names of everything in the folder.
    fn names(&self) -> Vec<String> {
        let entries = std::fs::read_dir(&self.0).expect("a folder");
        let name = |e: std::io::Result<std::fs::DirEntry>| e.expect("an entry").file_name();
        let mut out: Vec<String> = entries
            .map(|e| name(e).to_string_lossy().into_owned())
            .collect();
        out.sort();
        out
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).expect("readable")
}

fn find(d: &Document, name: &str) -> NodeUid {
    let found = d.scene().nodes().find(|n| n.desc().name == name);
    found.unwrap_or_else(|| panic!("no node {name}")).uid()
}

fn set(d: &mut Document, node: &str, field: &str, value: &str) {
    let edit = Edit::Set(vec![FieldChange::new(find(d, node), field, value)]);
    d.apply(edit, "Set", None, 0.0).expect("a good value");
}

fn scenes() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../rge/examples/scenes")
}

#[test]
fn moving_one_node_changes_its_line_only() {
    let folder = Folder::new("one_line");
    let before = read(&scenes().join("level.ron"));
    let path = folder.write("level.ron", &before);
    let mut d = open(&path).expect("opens");
    assert!(!d.is_modified());
    set(&mut d, "Fountain", "position", "(710, 556)");
    assert!(d.is_modified());
    d.save().expect("saves");
    assert!(!d.is_modified());
    let after = read(&path);
    let changed: Vec<(&str, &str)> = before
        .lines()
        .zip(after.lines())
        .filter(|(a, b)| a != b)
        .collect();
    assert_eq!(before.lines().count(), after.lines().count());
    assert_eq!(changed.len(), 1);
    assert_eq!(
        changed[0].0.replace("(700, 556)", "(710, 556)"),
        changed[0].1
    );
    // Undo goes back over the save.
    d.undo();
    assert!(d.is_modified());
    d.save().expect("saves");
    assert_eq!(read(&path), before);
    assert_eq!(folder.names(), ["level.ron"]);
}

#[test]
fn what_the_editor_does_not_know_stays() {
    let text = r##"// Only the game knows the script.
(
    name: "Odd", // the root
    type: "TeleporterFromAGame",
    script: "NobodyRegisteredThis",
    meta: {"speed": 3.5, "tag": "a", "place": (1, 2)},
    children: [
        (name: "Gone", instance: "missing/coin.ron", position: (1, 2), scale: (2, 2),
         theme_overrides: {"font_color": "#ff0000"},
         connections: [(from: "Inner/Button", signal: "pressed", method: "go")]),
        (name: "Picture", type: "Sprite2D", texture: "no/such/picture.png"),
        (name: "Noise", type: "AudioStreamPlayer", stream: "nothing.ogg", autoplay: true),
    ],
)
"##;
    let folder = Folder::new("odd");
    let path = folder.write("odd.ron", text);
    let mut d = open(&path).expect("opens");
    set(&mut d, "Picture", "position", "(5, 6)");
    set(&mut d, "Gone", "position", "(3, 4)");
    d.save().expect("saves");
    let expected = text
        .replace("(1, 2), scale", "(3, 4), scale")
        .replace("picture.png\")", "picture.png\", position: (5, 6))");
    assert_eq!(read(&path), expected);
}

#[test]
fn a_saved_scene_loads_in_a_game() {
    let folder = Folder::new("game");
    for name in ["level.ron", "coin.ron", "torch.ron"] {
        folder.write(name, read(&scenes().join(name)));
    }
    let path = folder.0.join("level.ron");
    let mut d = open(&path).expect("opens");
    let edit = Edit::Add {
        parent: find(&d, "Level"),
        index: 99,
        text: "(name: \"Coin1\", instance: \"coin.ron\", position: (1, 2))".into(),
    };
    d.apply(edit, "Add", None, 0.0).expect("works");
    d.save().expect("saves");
    let scene = PackedScene::load(&path).expect("loads");
    let mut tree = SceneTree::new();
    let (node, problems) = scene.instantiate_lenient(&mut tree);
    let root = tree.root();
    let id = tree.add_child(root, node);
    // Only its scripts are missing.
    let unknown = |p: &rge::rge_core::SceneProblem| {
        matches!(p.error, rge::rge_core::SceneError::UnknownScript { .. })
    };
    assert!(problems.iter().all(unknown), "{problems:?}");
    assert!(tree.get_node_from(id, "Coin6/Shine").is_some());
}

#[test]
fn files_that_are_no_scenes() {
    let folder = Folder::new("no_scenes");
    for (name, bytes, expected) in [
        ("latin.ron", &b"(name: \"\xe9\")"[..], "UTF-8"),
        (
            "broken.ron",
            b"(\n    name: \"A\",\n    position: (1,\n)",
            "4:",
        ),
        (
            "theme.ron",
            b"(\n    default_font_size: 3,\n)",
            "default_font_size",
        ),
        ("empty.ron", b"", ""),
    ] {
        let path = folder.write(name, bytes);
        let Err(error) = open(&path) else {
            panic!("{name} was opened");
        };
        assert!(matches!(error, OpenError::Failed { .. }));
        let message = error.to_string();
        assert!(
            message.contains(name) && message.contains(expected),
            "{message}"
        );
        assert_eq!(std::fs::read(&path).expect("readable"), bytes);
    }
    assert!(open(folder.0.join("none.ron")).is_err());
    assert!(open(&folder.0).is_err());
}

#[test]
fn a_scene_without_changes_is_not_written() {
    let folder = Folder::new("unchanged");
    let path = folder.write("a.ron", "(name: \"A\")");
    let time = |p: &Path| p.metadata().and_then(|m| m.modified()).expect("a time");
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1000);
    let file = std::fs::File::options().write(true).open(&path);
    file.and_then(|f| f.set_modified(old)).expect("works");
    let mut d = open(&path).expect("opens");
    d.save().expect("nothing to do");
    assert_eq!(time(&path), old);
    // But it comes back when the file is gone.
    std::fs::remove_file(&path).expect("deletes");
    assert_eq!(d.on_disk(), OnDisk::Gone);
    d.save().expect("saves");
    assert_eq!(read(&path), "(name: \"A\")");
}

#[test]
fn a_failed_save_leaves_the_old_file() {
    let folder = Folder::new("failed");
    let path = folder.write("a.ron", "(name: \"A\")");
    let mut d = open(&path).expect("opens");
    set(&mut d, "A", "z_index", "1");
    // The target is a folder, or there is no folder.
    let taken = folder.0.join("folder");
    std::fs::create_dir(&taken).expect("a folder");
    for bad in [taken.clone(), folder.0.join("missing/a.ron")] {
        assert!(matches!(d.save_as(&bad), Err(SaveError::Failed(_))));
        assert_eq!(d.path(), Some(&*path));
        assert!(d.is_modified());
    }
    assert_eq!(read(&path), "(name: \"A\")");
    assert_eq!(folder.names(), ["a.ron", "folder"]);
    assert!(
        std::fs::read_dir(&taken)
            .expect("a folder")
            .next()
            .is_none()
    );
    d.save().expect("the right file still works");
    assert_eq!(read(&path), "(name: \"A\", z_index: 1)");

    let mut new = Document::new("Node2D");
    assert_eq!(new.save(), Err(SaveError::NoPath));
}

#[cfg(unix)]
#[test]
fn links_stay_links() {
    let folder = Folder::new("links");
    let path = folder.write("real/a.ron", "(name: \"A\")");
    let link = folder.0.join("a.ron");
    std::os::unix::fs::symlink("real/a.ron", &link).expect("a link");
    let mut d = open(&link).expect("opens");
    set(&mut d, "A", "z_index", "1");
    d.save().expect("saves");
    assert!(link.symlink_metadata().expect("exists").is_symlink());
    assert_eq!(read(&path), "(name: \"A\", z_index: 1)");
}

#[test]
fn a_file_that_somebody_else_changed() {
    let folder = Folder::new("changed");
    let path = folder.write("a.ron", "(name: \"A\", children: [(name: \"B\")])");
    let mut d = open(&path).expect("opens");
    assert_eq!(d.on_disk(), OnDisk::Same);
    d.select([find(&d, "B")]);
    let other = "(name: \"A\", children: [(name: \"C\"), (name: \"B\")])";
    folder.write("a.ron", other);
    assert_eq!(d.on_disk(), OnDisk::Changed);
    // Without changes of our own too: it would be the old scene.
    assert_eq!(d.save(), Err(SaveError::Changed));
    set(&mut d, "B", "z_index", "1");
    assert_eq!(d.save(), Err(SaveError::Changed));
    assert_eq!(read(&path), other);

    // Reload: the selection stays, and undo brings the lost edits back.
    d.reload().expect("opens");
    assert!(!d.is_modified());
    assert_eq!(d.scene().print(), other);
    assert_eq!(d.selection(), [find(&d, "B")]);
    assert!(d.undo());
    assert!(d.scene().print().contains("z_index: 1") && d.is_modified());
    assert!(d.redo());
    assert!(!d.is_modified());

    // Keep mine, then save without another question.
    folder.write("a.ron", "(name: \"X\")");
    d.keep_mine();
    assert!(d.is_modified());
    d.save().expect("saves");
    assert_eq!(read(&path), other);

    // Overwrite.
    set(&mut d, "B", "z_index", "2");
    folder.write("a.ron", b"\xff");
    assert_eq!(d.save(), Err(SaveError::Changed));
    d.save_over().expect("saves");
    assert_eq!(read(&path), d.scene().print());

    // A file that is broken now cannot be loaded: the scene stays.
    folder.write("a.ron", "(name: ");
    assert!(d.reload().is_err());
    assert!(d.scene().print().contains("z_index: 2"));
}

#[test]
fn saving_without_comments_keeps_the_old_file() {
    let folder = Folder::new("plain");
    let text = "// About it.\n(name: \"A\", z_index: 4)";
    let path = folder.write("a.ron", text);
    let mut d = open(&path).expect("opens");
    assert!(d.save_plain().is_ok());
    assert_eq!(read(&folder.0.join("a.ron.bak")), text);
    assert_eq!(read_scene(&read(&path)), Ok(d.scene().desc()));
    assert!(!read(&path).contains("About"));
    assert!(!d.is_modified());
    // A second copy does not replace the first.
    let second = d.save_plain().expect("saves");
    assert_eq!(second, Some(folder.0.join("a.ron.bak2")));
    assert_eq!(read(&folder.0.join("a.ron.bak")), text);
}

const FILES: &str = r##"(
    name: "Files",
    children: [
        (name: "A", type: "Sprite2D", texture: "../art/a.png", normal_map: "../art/a_n.png",
         material: (blend_mode: Add, /* glow */ shader: "../art/glow.wgsl")),
        (name: "B", type: "Label", text: "../art/a.png", font: "font.ttf", theme: "../theme.ron"),
        (name: "C", type: "AudioStreamPlayer", stream: "sound.ogg"),
        (name: "D", instance: "coin.ron"),
        (name: "E", type: "TileMapLayer", tile_set: (texture: "../art/tiles.png", tile_size: (16, 16))),
        (name: "F", type: "Tree", tree_root_item: (cells: {0: (mode: String, icon: "../art/a.png")}, children: [
            (cells: {1: (icon: "b.png")}),
        ])),
        (name: "G", type: "Sprite2D", texture: "/somewhere/else.png"),
    ],
)
"##;

#[test]
fn saving_in_another_folder_keeps_the_files() {
    let folder = Folder::new("save_as");
    let path = folder.write("game/scenes/a.ron", FILES);
    folder.write(
        "game/scenes/coin.ron",
        "(name: \"Coin\", type: \"Sprite2D\", texture: \"c.png\")",
    );
    let mut d = open(&path).expect("opens");
    set(&mut d, "C", "stream", "\"other.ogg\"");
    let target = folder.write("game/more/levels/b.ron", "old");
    let notes = d.save_as(&target).expect("saves");
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(d.path(), Some(&*target));
    assert!(!d.is_modified());
    let text = read(&target);
    let expected = FILES
        .replace("e: \"../art/a.png\"", "e: \"../../art/a.png\"")
        .replace("icon: \"../art/a.png\"", "icon: \"../../art/a.png\"")
        .replace("\"../art/a_n", "\"../../art/a_n")
        .replace("\"../art/glow", "\"../../art/glow")
        .replace("\"../art/tiles", "\"../../art/tiles")
        .replace("\"../theme", "\"../../theme")
        .replace("\"font.ttf", "\"../../scenes/font.ttf")
        .replace("\"sound.ogg", "\"../../scenes/other.ogg")
        .replace("\"coin.ron", "\"../../scenes/coin.ron")
        .replace("\"b.png", "\"../../scenes/b.png");
    assert_eq!(text, expected);
    assert_eq!(read(&path), FILES, "the first file stays");
    let normal = |p: &Path| -> Vec<PathBuf> {
        let files = PackedScene::load(p).expect("loads").dependencies();
        let mut files: Vec<_> = files.iter().map(rge_fs::normalize).collect();
        files.sort();
        files
    };
    let mut before = normal(&path);
    let after = normal(&target);
    for f in &mut before {
        if f.ends_with("sound.ogg") {
            f.set_file_name("other.ogg");
        }
    }
    before.sort();
    assert_eq!(before, after);

    // Steps from before the move lead to the right files too.
    d.undo();
    assert!(d.scene().print().contains("\"../../scenes/sound.ogg\""));
    d.redo();
    assert!(!d.is_modified());

    // In the same folder nothing changes.
    let beside = folder.0.join("game/more/levels/c.ron");
    d.save_as(&beside).expect("saves");
    assert_eq!(read(&beside), expected);
}

#[test]
fn the_first_save_makes_paths_relative() {
    let folder = Folder::new("first");
    let picture = folder.write("art/a.png", "");
    let mut d = Document::new("Sprite2D");
    let absolute = picture.to_string_lossy().replace('\\', "/");
    set(&mut d, "Scene", "texture", &format!("\"{absolute}\""));
    let path = folder.0.join("scenes");
    std::fs::create_dir(&path).expect("a folder");
    let path = path.join("new.ron");
    d.save_as(&path).expect("saves");
    assert!(read(&path).contains("texture: \"../art/a.png\""));
    assert_eq!(d.on_disk(), OnDisk::Same);
}

#[test]
fn recovery_copies() {
    let folder = Folder::new("recovery");
    let path = folder.write("a.ron", "// Mine.\n(name: \"A\")");
    let mut d = open(&path).expect("opens");
    let mut recovery = Recovery::new("user://test_recovery/");
    let user = |r: &Recovery| r.found().len();
    recovery.update(&d, 0.0).expect("writes");
    let files = rge_fs::list_user_files();
    let own = files.iter().filter(|f| f.contains("test_recovery"));
    assert_eq!(own.count(), 0, "nothing to lose");

    set(&mut d, "A", "z_index", "1");
    recovery.update(&d, 1.0).expect("writes");
    set(&mut d, "A", "z_index", "2");
    recovery.update(&d, 1.5).expect("writes");
    // The next start of the editor.
    let next = Recovery::new("user://test_recovery/");
    assert_eq!(user(&recovery), 0, "its own copy is no news");
    let found = next.found();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].original.as_deref(), Some(&*path));
    let copy = found[0].open().expect("opens");
    assert!(
        copy.scene().print().contains("z_index: 1"),
        "not twice a second"
    );
    // When the edits stop, the last one is written too.
    recovery.update(&d, 2.1).expect("writes");
    let mut copy = next.found()[0].open().expect("opens");
    assert_eq!(copy.scene().print(), "// Mine.\n(name: \"A\", z_index: 2)");
    assert!(copy.is_modified());
    assert_eq!(copy.path(), Some(&*path));
    copy.save().expect("saves");
    assert_eq!(read(&path), "// Mine.\n(name: \"A\", z_index: 2)");

    // Saved work needs no copy.
    folder.write("a.ron", "// Mine.\n(name: \"A\")");
    d.save().expect("saves");
    recovery.update(&d, 9.0).expect("deletes");
    assert_eq!(user(&next), 0);

    // A scene without a file, and one that is not wanted.
    let mut new = Document::new("Node2D");
    set(&mut new, "Scene", "z_index", "1");
    recovery.update(&new, 20.0).expect("writes");
    let found = next.found().remove(0);
    assert_eq!(found.original, None);
    assert!(found.open().expect("opens").path().is_none());
    found.discard().expect("deletes");
    assert_eq!(user(&next), 0);
}

/// Unsaved work as it is left behind when an editor crashes.
fn crash(d: &mut Document, prefix: &str) -> Recovery {
    set(d, "A", "z_index", "3");
    let mut recovery = Recovery::new(prefix);
    recovery.update(d, 0.0).expect("writes");
    Recovery::new(prefix)
}

#[test]
fn recovered_work_does_not_replace_newer_files() {
    let folder = Folder::new("recovery_newer");
    let path = folder.write("a.ron", "(name: \"A\")");
    let next = crash(&mut open(&path).expect("opens"), "user://test_newer/");
    let newer = "(name: \"A\", children: [(name: \"FromSomebody\")])";
    folder.write("a.ron", newer);
    let mut copy = next.found()[0].open().expect("opens");
    assert_eq!(copy.on_disk(), OnDisk::Changed);
    assert_eq!(copy.save(), Err(SaveError::Changed));
    assert_eq!(read(&path), newer);
    copy.save_over().expect("saves after a question");
    assert_eq!(read(&path), "(name: \"A\", z_index: 3)");
    // A file that is gone is written again without one.
    std::fs::remove_file(&path).expect("deletes");
    let mut copy = next.found()[0].open().expect("opens");
    assert_eq!(copy.on_disk(), OnDisk::Gone);
    copy.save().expect("saves");
    next.found().remove(0).discard().expect("deletes");
}

/// Not a test: another editor, for the next one.
#[test]
#[ignore = "started by another test"]
fn waits_for_its_input_to_end() {
    std::io::stdin().read_line(&mut String::new()).ok();
}

#[test]
fn copies_of_running_editors_are_left_alone() {
    let folder = Folder::new("recovery_running");
    let path = folder.write("a.ron", "(name: \"A\")");
    let prefix = "user://test_running/";
    let next = crash(&mut open(&path).expect("opens"), prefix);
    assert_eq!(next.found().len(), 1);
    let mut other = std::process::Command::new(std::env::current_exe().expect("a program"))
        .args(["waits_for_its_input_to_end", "--exact", "--ignored"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("starts");
    // As if the other one had written it.
    let mut files = rge_fs::list_user_files();
    files.retain(|f| f.starts_with(prefix));
    let text = rge_fs::read_to_string(&files[0]).expect("readable");
    let (own, id) = (std::process::id(), other.id());
    let text = text.replacen(&format!(",{own},"), &format!(",{id},"), 1);
    assert!(text.contains(&format!(",{id},")), "{text}");
    rge_fs::write(&files[0], text).expect("writable");
    assert_eq!(next.found().len(), 0);
    drop(other.stdin.take());
    other.wait().expect("ends");
    let mut found = next.found();
    assert_eq!(found.len(), 1);
    found.remove(0).discard().expect("deletes");
}

#[test]
fn a_protected_file_stays() {
    let folder = Folder::new("protected");
    let path = folder.write("a.ron", "(name: \"A\")");
    let writable = path.metadata().expect("exists").permissions();
    let mut locked = writable.clone();
    locked.set_readonly(true);
    std::fs::set_permissions(&path, locked).expect("works");
    let mut d = open(&path).expect("opens");
    set(&mut d, "A", "z_index", "1");
    let Err(SaveError::Failed(message)) = d.save() else {
        panic!("saved");
    };
    assert!(message.contains("write-protected"), "{message}");
    assert!(d.is_modified());
    assert_eq!(read(&path), "(name: \"A\")");
    std::fs::set_permissions(&path, writable).expect("works");
    d.save().expect("saves");
}

#[test]
fn a_file_that_is_gone_leaves_unsaved_work() {
    let folder = Folder::new("gone");
    let path = folder.write("a.ron", "(name: \"A\")");
    let mut d = open(&path).expect("opens");
    std::fs::remove_file(&path).expect("deletes");
    assert_eq!(d.check_file(), OnDisk::Gone);
    assert!(d.is_modified());
    // It came back, from another branch for example.
    folder.write("a.ron", "(name: \"A\")");
    assert_eq!(d.check_file(), OnDisk::Same);
    assert!(!d.is_modified());
    std::fs::remove_file(&path).expect("deletes");
    d.check_file();
    d.save().expect("saves");
    assert!(!d.is_modified());
    assert_eq!(read(&path), "(name: \"A\")");
}

#[test]
fn a_scene_is_not_saved_over_one_that_it_needs() {
    let folder = Folder::new("save_over");
    let gold = folder.write("gold.ron", "(name: \"Gold\")");
    let coin = folder.write("sub/coin.ron", "(children: [(instance: \"../gold.ron\")])");
    let text = "(name: \"A\", children: [(instance: \"sub/coin.ron\")])";
    let path = folder.write("a.ron", text);
    let mut d = open(&path).expect("opens");
    for bad in [&gold, &coin, &folder.0.join("sub/../sub/coin.ron")] {
        let old = read(bad);
        assert!(matches!(d.save_as(bad), Err(SaveError::Failed(_))));
        assert_eq!(read(bad), old);
        assert_eq!(d.path(), Some(&*path));
    }
    d.save_as(&path).expect("its own file");
    d.save_as(folder.0.join("sub/b.ron")).expect("another one");
    assert!(d.scene().print().contains("\"coin.ron\""));
}

#[test]
fn copied_nodes_keep_their_files() {
    let folder = Folder::new("copied");
    folder.write("a/enemy.ron", "(name: \"Enemy\")");
    folder.write("b/enemy.ron", "(name: \"Other\")");
    let a = folder.write(
        "a/a.ron",
        r#"(name: "A", children: [
    // Two of them.
    (name: "S", type: "Node2D", children: [(name: "E", instance: "enemy.ron")]),
    (name: "T", type: "Label", text: "enemy.ron"),
])"#,
    );
    let a = open(a).expect("opens");
    let b = open(folder.write("b/b.ron", "(name: \"B\")")).expect("opens");
    let copy = a.copy(&[find(&a, "S"), find(&a, "T")]).expect("a text");
    let (text, notes) = b.pasted(&copy).expect("works");
    assert!(notes.is_empty());
    assert!(text.contains("instance: \"../a/enemy.ron\""), "{text}");
    assert!(text.contains("text: \"enemy.ron\""), "{text}");
    // At home nothing changes, and without files there is nothing to say.
    let nodes = [find(&a, "S"), find(&a, "T")];
    let same = a.pasted(&copy).expect("works").0;
    assert_eq!(Some(same), a.scene().copy(&nodes));
    let label = a.copy(&nodes[1..]).expect("a text");
    assert!(label.starts_with('('), "{label}");
    assert_eq!(b.pasted(&label).expect("works").0, label);
    // Windows changes the line breaks of the clipboard.
    let text = b.pasted(&copy.replace('\n', "\r\n")).expect("works").0;
    assert!(text.contains("\"../a/enemy.ron\""), "{text}");
}

const ROOM: &str = r##"(
    format: 3,
    name: "Room",
    type: "Node3D",
    resources: {
        "wood": {"type": "StandardMaterial3D", "albedo_texture": "wood.png"}, // oak
        "crate": {"type": "BoxMesh", "material": "#wood"},
    },
    children: [
        (name: "A", type: "MeshInstance3D", properties: {"mesh": "#crate"}),
        (name: "B", type: "MeshInstance3D", properties: {
            "mesh": {"type": "BoxMesh", "material": {
                "type": "StandardMaterial3D", "albedo_texture": "wood.png", // red
            }},
            "material_override": {"type": "StandardMaterial3D", "albedo_texture": "wood.png"},
        }),
        (name: "Wood", type: "Label", text: "wood.png"),
    ],
)
"##;

/// Textures of materials, in the nodes and in the `resources`.
#[test]
fn materials_keep_their_files() {
    let folder = Folder::new("materials");
    let path = folder.write("a/room.ron", ROOM);
    let mut a = open(&path).expect("opens");
    let b = folder.write("b/b.ron", "(name: \"B\", type: \"Node3D\")");
    let mut b = open(b).expect("opens");
    for name in ["A", "B"] {
        let copy = a.copy(&[find(&a, name)]).expect("a text");
        // Windows changes the line breaks of the clipboard.
        for copy in [copy.replace('\n', "\r\n"), copy] {
            let (text, notes) = b.pasted(&copy).expect("works");
            assert!(notes.is_empty());
            assert!(!text.contains("\"wood.png") && !text.contains("\\\"wood.png"));
            assert!(text.contains("../a/wood.png"), "{text}");
            let edit = Edit::Add {
                parent: b.scene().root().uid(),
                index: 0,
                text,
            };
            b.apply(edit, "Paste", None, 0.0).expect("fits");
            let scene = PackedScene::parse(&b.scene().print(), b.base_dir()).expect("loads");
            let files = scene.dependencies();
            assert!(!files.is_empty());
            for file in files {
                assert_eq!(rge_fs::normalize(&file), folder.0.join("a/wood.png"));
            }
        }
    }
    assert_eq!(b.scene().print().matches("\"crate\":").count(), 1);

    let target = folder.0.join("c.ron");
    let notes = a.save_as(&target).expect("saves");
    assert!(notes.is_empty(), "{notes:?}");
    let expected = ROOM.replace("texture\": \"wood.png", "texture\": \"a/wood.png");
    assert_eq!(read(&target), expected);
}

const NORMAL_ROOM: &str = r##"(
    format: 6,
    name: "Room",
    type: "Node3D",
    resources: {
        "wood": {
            "type": "StandardMaterial3D",
            "albedo_texture": "wood.png",
            "normal_enabled": true,
            "normal_texture": "bump.png",
        },
        "same": {
            "type": "StandardMaterial3D",
            "albedo_texture": "wood.png",
            "normal_enabled": true,
            "normal_texture": "wood.png",
        },
        "crate": {"type": "BoxMesh", "material": "#wood"},
    },
    children: [
        (name: "A", type: "MeshInstance3D", properties: {"mesh": "#crate"}),
        (name: "B", type: "MeshInstance3D", properties: {"material_override": "#same"}),
        (name: "C", type: "MeshInstance3D", properties: {
            "material_override": {
                "type": "StandardMaterial3D",
                "albedo_texture": "wood.png",
                "normal_enabled": true,
                "normal_texture": "wood.png",
            },
        }),
    ],
)
"##;

/// Materials with both albedo_texture and normal_texture (distinct or the same
/// file) keep and rebase both paths on paste and save_as.
#[test]
fn materials_keep_both_albedo_and_normal_textures() {
    let folder = Folder::new("normal_materials");
    let path = folder.write("a/room.ron", NORMAL_ROOM);
    let mut a = open(&path).expect("opens");
    let b = folder.write("b/b.ron", "(name: \"B\", type: \"Node3D\")");
    let mut b = open(b).expect("opens");
    for name in ["A", "B", "C"] {
        let copy = a.copy(&[find(&a, name)]).expect("a text");
        let (text, notes) = b.pasted(&copy).expect("works");
        assert!(notes.is_empty(), "{notes:?}");
        assert!(!text.contains("\"wood.png") && !text.contains("\\\"wood.png"));
        assert!(!text.contains("\"bump.png") && !text.contains("\\\"bump.png"));
        let edit = Edit::Add {
            parent: b.scene().root().uid(),
            index: 0,
            text,
        };
        b.apply(edit, "Paste", None, 0.0).expect("fits");
    }
    let scene = PackedScene::parse(&b.scene().print(), b.base_dir()).expect("loads");
    let mut files: Vec<_> = scene
        .dependencies()
        .into_iter()
        .map(|p| rge_fs::normalize(&p))
        .collect();
    files.sort();
    assert_eq!(
        files,
        [folder.0.join("a/bump.png"), folder.0.join("a/wood.png")]
    );

    let target = folder.0.join("c.ron");
    let notes = a.save_as(&target).expect("saves");
    assert!(notes.is_empty(), "{notes:?}");
    let expected = NORMAL_ROOM
        .replace("\"wood.png\"", "\"a/wood.png\"")
        .replace("\"bump.png\"", "\"a/bump.png\"");
    assert_eq!(read(&target), expected);
}
