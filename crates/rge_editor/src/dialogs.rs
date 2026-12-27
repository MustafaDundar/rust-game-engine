//! Questions, messages and lists in front of the rest of the window.

use std::path::{Path, PathBuf};

use rge::rge_core::{TextEvent, Tree, TreeItemId, TreeSelectMode, fs, node_types};
use rge::{Color, Ctx, Key, Node, NodeId, NodeKind, Rect2, SceneTree, Variant, Vec2};

use crate::document::Document;
use crate::editor::{Command, Editor, Event, file_name};
use crate::file::OnDisk;
use crate::icons::group_color;
use crate::resources::field_value;
use crate::scene_panel::shown_name;
use crate::settings::Project;
use crate::text::NodeUid;
use crate::ui::{self, FIELD, button, label, place, set_text, show};

/// What a dialog is about.
pub(crate) enum Kind {
    /// Changes would be lost by a command.
    Unsaved(Command),
    /// Something was typed that cannot be used, and why. A command would lose
    /// it.
    Typed(Command, Typed, String),
    /// A title and a text.
    Message(String, String),
    /// Chooses a file.
    Files(Purpose),
    /// The file to save in exists already.
    Replace(PathBuf, Option<Command>),
    /// The file can only be read without its layout.
    Copy(PathBuf, String, Box<Document>),
    /// The scene can only be saved without its comments.
    Plain(String, Option<Command>),
    /// The file is not what it was. With `Some` this was noticed when saving.
    Changed(Option<Option<Command>>),
    Add,
    Setup,
    Problems,
    /// Unsaved work of an editor before this one.
    Recovered,
}

/// Where something was typed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Typed {
    /// A name in the scene tree.
    Name(NodeUid, String),
    /// The field of a property.
    Field(NodeUid, String),
}

impl Typed {
    pub(crate) fn node(&self) -> NodeUid {
        match self {
            Typed::Name(node, _) | Typed::Field(node, _) => *node,
        }
    }
}

/// What a file is chosen for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Purpose {
    Open,
    /// Saves, and then does something.
    SaveAs(Option<Command>),
    Instance,
    Property {
        node: NodeUid,
        field: String,
        extensions: &'static [&'static str],
    },
}

/// A dialog that is open.
pub struct Dialog {
    pub(crate) title: String,
    pub(crate) kind: Kind,
    /// Dims the window and has everything in it.
    back: NodeId,
    panel: NodeId,
    content: NodeId,
    heading: NodeId,
    text: NodeId,
    /// The text before it is divided into lines.
    words: String,
    fields: Vec<(NodeId, NodeId)>,
    /// A list and how high it would like to be.
    list: Option<(NodeId, f32)>,
    message: NodeId,
    /// What the message says, before it is divided into lines.
    said: String,
    buttons: Vec<NodeId>,
    width: f32,
    error: bool,
    /// Which dialog of all it is: signals of older ones mean nothing.
    generation: u32,
    /// The folder in a file dialog, and what is listed of it.
    folder: PathBuf,
    entries: Vec<(PathBuf, bool)>,
    /// The types in the list of new nodes.
    types: Vec<(TreeItemId, &'static str)>,
    /// What is looked for there.
    search: String,
}

/// The files that a node can instance.
pub(crate) const SCENES: &[&str] = &["ron", "glb", "gltf"];

/// What a dialog consists of.
struct Plan {
    title: String,
    text: String,
    width: f32,
    /// Names and texts of its fields.
    fields: Vec<(&'static str, String)>,
    list: Option<(Node, f32)>,
    /// The first one is for Enter, the last one for Escape.
    buttons: Vec<&'static str>,
}

impl Plan {
    fn new(title: impl Into<String>, text: impl Into<String>, buttons: &[&'static str]) -> Self {
        Self {
            title: title.into(),
            text: text.into(),
            width: 460.0,
            fields: Vec::new(),
            list: None,
            buttons: buttons.to_vec(),
        }
    }
}

impl Purpose {
    fn extensions(&self) -> &'static [&'static str] {
        match self {
            Purpose::Property { extensions, .. } => extensions,
            Purpose::Instance => SCENES,
            _ => &["ron"],
        }
    }
}

/// So many lines of a text.
fn first_lines(text: String, most: usize) -> String {
    match text.lines().count() > most {
        true => text.lines().take(most).collect::<Vec<_>>().join("\n") + "…",
        false => text,
    }
}

impl Dialog {
    /// The control to type in or to choose from, for tests.
    pub fn field(&self, index: usize) -> Option<NodeId> {
        self.fields.get(index).map(|f| f.1)
    }

    pub fn list(&self) -> Option<NodeId> {
        self.list.map(|l| l.0)
    }

    pub fn button(&self, index: usize) -> Option<NodeId> {
        self.buttons.get(index).copied()
    }

    /// The line above the buttons.
    pub fn message(&self) -> &str {
        &self.said
    }

    fn typed(&self, tree: &SceneTree, index: usize) -> String {
        let id = self.field(index);
        let text = id.and_then(|id| tree.line_edit_text(id));
        text.unwrap_or_default().trim().to_owned()
    }

    fn say(&mut self, tree: &mut SceneTree, text: &str, error: bool) {
        self.error = error;
        text.clone_into(&mut self.said);
        ui::set_style(
            tree,
            self.message,
            if error { "ErrorLabel" } else { "DimLabel" },
        );
    }

    /// Puts everything into the middle of the window.
    fn arrange(&self, tree: &mut SceneTree) {
        let window = tree.viewport_size();
        place(tree, self.back, Rect2::new(Vec2::ZERO, window));
        let width = self.width.min(window.x - 60.0).max(120.0);
        let line = |y: f32, h: f32| Rect2::new(Vec2::new(0.0, y), Vec2::new(width, h));
        let mut y = 0.0;
        // What was said has room for a line, and for more if it is the point.
        let least = if matches!(self.kind, Kind::Problems) {
            64.0
        } else {
            22.0
        };
        let said = ui::wrap(tree, &self.said, width);
        let said = first_lines(said, 6);
        set_text(tree, self.message, &said);
        let height = ui::text_height(tree, &said).max(22.0);
        let said = height.max(least);
        // Everything that is below the text and always there, with the margins.
        let list = f32::from(self.list.is_some()) * 68.0;
        let below = self.fields.len() as f32 * (FIELD + 9.0) + list + said + 38.0 + 36.0;
        place(tree, self.heading, line(y, 24.0));
        y += 34.0;
        if !self.words.is_empty() {
            let text = ui::wrap(tree, &self.words, width);
            let most = (window.y - y - below - 14.0) / ui::text_height(tree, "X").max(1.0);
            let text = first_lines(text, most.max(1.0) as usize);
            set_text(tree, self.text, &text);
            let height = ui::text_height(tree, &text);
            place(tree, self.text, line(y, height));
            y += height + 14.0;
        }
        show(tree, self.text, !self.words.is_empty());
        let wide = self.fields.len() == 1;
        for &(name, field) in &self.fields {
            let left = if wide { 0.0 } else { 150.0 };
            place(
                tree,
                name,
                Rect2::new(Vec2::new(0.0, y), Vec2::new(left, FIELD + 2.0)),
            );
            show(tree, name, !wide);
            let size = Vec2::new(width - left, FIELD + 2.0);
            place(tree, field, Rect2::new(Vec2::new(left, y), size));
            y += FIELD + 9.0;
        }
        if let Some((list, height)) = self.list {
            // What is below it has to fit as well.
            let room = window.y - y - said - 38.0 - 36.0 - 8.0 - 20.0;
            let height = height.min(room).max(60.0);
            place(tree, list, line(y, height));
            y += height + 8.0;
        }
        place(tree, self.message, line(y, height));
        y += said + 8.0;
        let mut x = width;
        for &id in &self.buttons {
            let text = match tree.node(id).map(|n| &n.kind) {
                Some(NodeKind::Button(b)) => b.text.clone(),
                _ => String::new(),
            };
            let w = (ui::text_width(tree, &text).ceil() + 28.0).max(80.0);
            x -= w;
            place(tree, id, Rect2::new(Vec2::new(x, y), Vec2::new(w, 30.0)));
            x -= 8.0;
        }
        y += 30.0;
        let size = Vec2::new(width, y);
        place(tree, self.content, Rect2::new(Vec2::ZERO, size));
        // The margins of its style, see the theme.
        let all = size + Vec2::new(40.0, 36.0);
        let at = ((window - all) * 0.5).max(Vec2::ZERO).floor();
        if let Some(panel) = tree.node_mut(self.panel) {
            panel.transform.position = at;
        }
    }

    /// Lists a folder.
    fn go_to(&mut self, tree: &mut SceneTree, folder: PathBuf) {
        let Kind::Files(purpose) = &self.kind else {
            return;
        };
        let extensions = purpose.extensions();
        let read = match std::fs::read_dir(&folder) {
            Ok(read) => read,
            Err(e) => {
                let text = format!("{} cannot be read: {e}", folder.display());
                return self.say(tree, &text, true);
            }
        };
        let mut found: Vec<(PathBuf, bool)> = Vec::new();
        for entry in read.flatten() {
            let path = entry.path();
            let is_folder = path.is_dir();
            let hidden = entry.file_name().to_string_lossy().starts_with('.');
            let fits = path
                .extension()
                .is_some_and(|e| extensions.iter().any(|x| e.eq_ignore_ascii_case(x)));
            if !hidden && (is_folder || fits) {
                found.push((path, is_folder));
            }
        }
        found.sort_by_key(|(p, is_folder)| (!is_folder, file_name(p).to_lowercase()));
        if let Some(above) = folder.parent() {
            found.insert(0, (above.to_path_buf(), true));
        }
        let above = folder.parent().map(Path::to_path_buf);
        let list = self.list.and_then(|(id, _)| tree.item_list_mut(id));
        if let Some(list) = list {
            list.clear();
            for (path, is_folder) in &found {
                let name = file_name(path);
                list.add_item(match is_folder {
                    true if Some(path) == above.as_ref() => "../".to_owned(),
                    true => format!("{name}/"),
                    false => name,
                });
            }
        }
        self.words = folder.display().to_string();
        self.folder = folder;
        self.entries = found;
        let kinds: Vec<String> = extensions.iter().map(|e| format!("*.{e}")).collect();
        self.say(tree, &format!("Files: {}", kinds.join(", ")), false);
    }

    /// Lists the types whose name or description has what is typed.
    fn list_types(&mut self, tree: &mut SceneTree, icons: &crate::icons::Icons) {
        self.search = self.typed(tree, 0);
        let search = self.search.to_lowercase();
        let named = |name: &str| name.to_lowercase().contains(&search);
        self.types.clear();
        let Some(list) = self.list.and_then(|(id, _)| tree.tree_view_mut(id)) else {
            return;
        };
        list.clear();
        let root = list.create_item(None, None);
        let mut group = ("", root);
        let mut best = None;
        for info in node_types() {
            if !named(info.name) && !named(info.description) && !named(info.group) {
                continue;
            }
            if group.0 != info.group {
                let item = list.add_item(Some(root), [info.group]);
                for column in 0..2 {
                    list.set_selectable(item, column, false);
                }
                list.set_custom_color(item, 0, Some(group_color(info.group)));
                list.set_disable_folding(item, true);
                group = (info.group, item);
            }
            let item = list.add_item(Some(group.1), [info.name, info.description]);
            list.set_icon(item, 0, Some(icons.get(info.name)));
            list.set_icon_max_width(item, 0, 16.0);
            list.set_custom_color(item, 1, Some(Color::hex(0x8c94a8)));
            self.types.push((item, info.name));
            // The name that starts with it, or at least has it.
            let name = info.name.to_lowercase();
            let rank = match () {
                _ if name == search => 0,
                _ if name.starts_with(&search) => 1,
                _ if name.contains(&search) => 2,
                _ => 3,
            };
            if best.is_none_or(|(r, _)| rank < r) {
                best = Some((rank, item));
            }
        }
        if let Some((_, item)) = best {
            list.set_selected(item, 0);
            // With the name of its group.
            if let Some(group) = list.parent(item) {
                list.scroll_to_item(group, false);
            }
            list.scroll_to_item(item, false);
        }
        let text = match best {
            Some(_) => "",
            None => "No type of node has this in its name or description",
        };
        self.say(tree, text, false);
    }

    /// The type that is selected in the list of new nodes.
    fn chosen_type(&self, tree: &SceneTree) -> Option<&'static str> {
        let item = tree.tree_view(self.list()?)?.selected()?;
        self.types.iter().find(|t| t.0 == item).map(|t| t.1)
    }

    /// The arrow keys choose from the list while something is typed.
    fn step(&self, tree: &mut SceneTree, by: i32) {
        let Some(list) = self.list.and_then(|(id, _)| tree.tree_view_mut(id)) else {
            return;
        };
        let now = list.selected();
        let i = self.types.iter().position(|t| Some(t.0) == now);
        let last = self.types.len() as i32 - 1;
        let next = i.map_or(0, |i| i as i32 + by).clamp(0, last.max(0));
        if let Some((item, _)) = self.types.get(next as usize) {
            list.set_selected(*item, 0);
            list.scroll_to_item(*item, false);
        }
    }
}

impl Editor {
    /// The dialog that is open.
    pub fn dialog(&self) -> Option<&Dialog> {
        self.dialog.as_ref()
    }

    pub(crate) fn open_dialog(&mut self, ctx: &mut Ctx, kind: Kind) {
        let generation = self.dialog_count;
        self.close_dialog(ctx);
        self.dialog_count = generation + 1;
        self.cancel_drags();
        let plan = self.plan(&kind);
        let tree = &mut *ctx.tree;
        let me = self.nodes.me;
        let dim = Color::rgba(0.03, 0.04, 0.06, 0.55);
        let back = tree.add_child(self.nodes.dialogs, Node::rect("Dim", Vec2::ONE, dim));
        let panel = tree.add_child(
            back,
            Node::panel("Dialog").with_theme_type_variation("Dialog"),
        );
        let content = Node::rect("Content", Vec2::ONE, ui::NOTHING);
        let content = tree.add_child(panel, content);
        let mut add = |node: Node| tree.add_child(content, node);
        let heading = add(label("Title", &plan.title, "TitleLabel"));
        let text = add(label("Text", "", ""));
        let mut fields = Vec::new();
        for (name, value) in &plan.fields {
            let field = Node::line_edit("Field", *name, Vec2::ONE);
            fields.push((add(label("Name", name, "DimLabel")), add(field), value));
        }
        let list = plan.list.map(|(list, height)| (add(list), height));
        let message = add(label("Message", "", "DimLabel"));
        let mut buttons = Vec::new();
        for (i, name) in plan.buttons.iter().enumerate() {
            let style = if i == 0 { "PrimaryButton" } else { "" };
            buttons.push(add(button("Button", name, style)));
        }
        for (i, &id) in buttons.iter().enumerate() {
            let method = format!("dialog/{}/{i}", self.dialog_count);
            tree.connect(id, "pressed", me, &method);
        }
        if let Some((list, _)) = list {
            let signals: &[&str] = match tree.item_list(list) {
                Some(_) => &["item_selected", "item_activated"],
                None => &["item_activated"],
            };
            for signal in signals {
                let method = format!("dialog/{}/{signal}", self.dialog_count);
                tree.connect(list, signal, me, &method);
            }
        }
        for (_, field, value) in &fields {
            tree.set_line_edit_text(*field, value);
        }
        tree.set_modal(Some(back));
        let mut dialog = Dialog {
            title: plan.title,
            kind,
            back,
            panel,
            content,
            heading,
            text,
            words: plan.text,
            fields: fields.into_iter().map(|(name, id, _)| (name, id)).collect(),
            list,
            message,
            said: String::new(),
            buttons,
            width: plan.width,
            error: false,
            generation: self.dialog_count,
            folder: PathBuf::new(),
            entries: Vec::new(),
            types: Vec::new(),
            search: String::new(),
        };
        // Typing starts in the first field.
        if let Some(field) = dialog.field(0) {
            tree.edit_line(field);
            if let Some(edit) = tree.line_edit_mut(field) {
                edit.select_all();
            }
        } else {
            tree.release_focus();
        }
        // Lists scroll to what is chosen, so they have their size first.
        dialog.arrange(tree);
        match dialog.kind {
            Kind::Files(_) => {
                let folder = self.start_folder(&dialog.kind);
                dialog.go_to(tree, folder);
            }
            Kind::Add => dialog.list_types(tree, &self.icons),
            _ => {}
        }
        dialog.arrange(tree);
        self.dialog = Some(dialog);
    }

    pub(crate) fn close_dialog(&mut self, ctx: &mut Ctx) -> Option<Dialog> {
        let dialog = self.dialog.take()?;
        ctx.tree.release_focus();
        ctx.tree.set_modal(None);
        ctx.tree.queue_free(dialog.back);
        Some(dialog)
    }

    fn name(&self) -> String {
        let path = self.document.as_ref().and_then(|d| d.path());
        path.map_or("the new scene".to_owned(), file_name)
    }

    fn start_folder(&self, kind: &Kind) -> PathBuf {
        let document = self.document.as_ref();
        let own = document.and_then(|d| d.path()).and_then(Path::parent);
        let mut folder = own.map(Path::to_path_buf);
        if let (Kind::Files(Purpose::Property { node, field, .. }), Some(document)) =
            (kind, document)
        {
            // Where the file is that it has now.
            let value = field_value(document.scene(), *node, field);
            let path = value.and_then(|v| crate::literal::unquote(&v));
            let path = path.map(|p| fs::normalize(document.base_dir().join(p)));
            let above = path.and_then(|p| Some(p.parent()?.to_path_buf()));
            folder = above.filter(|p| p.is_dir()).or(folder);
        }
        let recent = || Some(self.settings.recent().first()?.parent()?.to_path_buf());
        folder
            .or_else(recent)
            .filter(|f| f.is_dir())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
    }

    fn plan(&self, kind: &Kind) -> Plan {
        let name = self.name();
        match kind {
            Kind::Unsaved(_) => Plan::new(
                "Save the changes?",
                format!("There are changes in {name} that are not saved."),
                &["Save", "Don't save", "Cancel"],
            ),
            Kind::Typed(_, _, why) => Plan::new(
                "Go on without what was typed?",
                format!("It cannot be used as it is, and would be lost.\n\n{why}"),
                &["Keep typing", "Go on without it"],
            ),
            Kind::Message(title, text) => Plan::new(title, text, &["OK"]),
            Kind::Files(purpose) => {
                let (title, action) = match purpose {
                    Purpose::Open => ("Open a scene", "Open"),
                    Purpose::SaveAs(_) => ("Save the scene as", "Save"),
                    Purpose::Instance => ("Add a scene or 3D model as a node", "Add"),
                    Purpose::Property { .. } => ("Choose a file", "Choose"),
                };
                let mut plan = Plan::new(title, "", &[action, "Cancel"]);
                let start = match purpose {
                    Purpose::SaveAs(_) => match self.document.as_ref().and_then(|d| d.path()) {
                        Some(path) => file_name(path),
                        None => "scene.ron".to_owned(),
                    },
                    _ => String::new(),
                };
                plan.width = 640.0;
                plan.fields = vec![("File name or path", start)];
                let list = Node::item_list("Files", [""; 0], Vec2::ONE);
                plan.list = Some((list.with_item_list(|l| l.font_size = 14.0), 360.0));
                plan
            }
            Kind::Replace(path, _) => Plan::new(
                "Replace the file?",
                format!(
                    "{} exists already. Its content will be lost.",
                    path.display()
                ),
                &["Replace", "Cancel"],
            ),
            Kind::Copy(path, message, _) => Plan::new(
                "Open a copy?",
                format!(
                    "{} can be read, but not changed without losing its comments and layout: \
                     {message}.\n\nYou can open it as a new scene that is not saved yet. \
                     The file stays as it is.",
                    path.display()
                ),
                &["Open a copy", "Cancel"],
            ),
            Kind::Plain(message, _) => Plan::new(
                "Save without comments?",
                format!(
                    "The scene is not saved, because reading it again would give something \
                     else: {message}.\n\nIt can be saved without its comments and layout. \
                     The old file is kept beside it as {name}.bak."
                ),
                &["Save without comments", "Cancel"],
            ),
            Kind::Changed(Some(_)) => Plan::new(
                "The file has changed",
                format!(
                    "Another program has changed {name} since it was opened. Overwrite \
                     that, or read the file again? Undo brings your changes back after that."
                ),
                &["Overwrite", "Reload", "Cancel"],
            ),
            Kind::Changed(None) => Plan::new(
                "The file has changed",
                format!(
                    "Another program has changed {name}, and there are changes here that are \
                     not saved. Undo brings them back after reading the file again."
                ),
                &["Keep mine", "Reload", "Decide later"],
            ),
            Kind::Add => {
                let scene = self.document.as_ref().map(|d| d.scene());
                let parent = self.place_for_new().and_then(|(p, _)| scene?.node(p));
                let parent = parent.map(|p| shown_name(p)).unwrap_or_default();
                let mut plan = Plan::new(
                    format!("Add a node to {parent}"),
                    "",
                    &["Add", "Instance a scene...", "Cancel"],
                );
                plan.width = 640.0;
                plan.fields = vec![("Search", String::new())];
                let mut tree = Tree::new(Vec2::ONE);
                tree.set_columns(2);
                tree.select_mode = TreeSelectMode::Row;
                tree.hide_root = true;
                tree.set_column_expand(0, false);
                tree.set_column_custom_minimum_width(0, 230.0);
                for column in 0..2 {
                    tree.set_column_clip_content(column, true);
                }
                let node = Node::new("Types", NodeKind::Tree(Box::new(tree)));
                plan.list = Some((node, 440.0));
                plan
            }
            Kind::Setup => {
                let project = &self.project;
                let mut plan = Plan::new(
                    "Project setup",
                    format!(
                        "For all scenes in {}.\n\nThe run command starts your game, whose \
                         program has the scripts. {{scene}} in it stands for the path of the \
                         scene, which is also in the variable RGE_SCENE. Without a command the \
                         editor shows the scene itself, without scripts.\nExample: cargo run -- \
                         {{scene}}",
                        self.project_folder.display()
                    ),
                    &["OK", "Cancel"],
                );
                plan.width = 600.0;
                plan.fields = vec![
                    ("Run command", project.command.clone()),
                    ("Window width", project.size.x.to_string()),
                    ("Window height", project.size.y.to_string()),
                    ("Grid step", project.grid.to_string()),
                ];
                plan
            }
            Kind::Problems => {
                let scene = self.document.as_ref().map(|d| d.scene());
                let mut plan = Plan::new("Problems", "", &["Show", "Close"]);
                // What is wrong is at the end: the folder is in the text below.
                let folder = self.document.as_ref().map(|d| d.base_dir());
                let folder = folder.map(|f| f.join("").display().to_string());
                let folder = folder.filter(|f| !f.is_empty()).unwrap_or("\n".to_owned());
                let lines = self.problems.iter().map(|(node, text)| {
                    let node = scene.and_then(|s| s.node(*node));
                    let name = node.map(|n| shown_name(n)).unwrap_or_default();
                    let text = text.replace(&folder, "").replace('\n', " ");
                    format!("{name}: {text}")
                });
                let lines: Vec<String> = lines.collect();
                plan.width = 760.0;
                let height = lines.len() as f32 * 26.0 + 10.0;
                let list = Node::item_list("Problems", lines, Vec2::ONE);
                let list = list.with_item_list(|l| {
                    l.font_size = 14.0;
                    l.select(0, true);
                });
                plan.list = Some((list, height.min(420.0)));
                plan
            }
            Kind::Recovered => {
                let copy = self.recovered.first().and_then(|r| r.original.as_ref());
                let what = copy.map_or("a scene without a file".to_owned(), |p| {
                    p.display().to_string()
                });
                Plan::new(
                    "Unsaved work was found",
                    format!(
                        "The editor did not come to its end the last time. There is a copy of \
                         the changes that were not saved in {what}."
                    ),
                    &["Open it", "Delete the copy", "Decide later"],
                )
            }
        }
    }

    /// Keys, buttons and lists of the dialog that is open.
    pub(crate) fn dialog_input(&mut self, ctx: &mut Ctx, events: &[Event]) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let tree = &mut *ctx.tree;
        dialog.arrange(tree);
        let input = &tree.input;
        let texts = input.text_events();
        let enter = input.is_key_just_pressed(Key::Enter) || texts.contains(&TextEvent::Enter);
        let escape = input.is_key_just_pressed(Key::Escape) || texts.contains(&TextEvent::Escape);
        let tab = input.is_key_just_pressed(Key::Tab);
        let steps = [
            (Key::Up, TextEvent::Up, -1),
            (Key::Down, TextEvent::Down, 1),
        ];
        // Text events come again while a key is held.
        let step: i32 = steps
            .iter()
            .map(|(key, event, by)| {
                let times = texts.iter().filter(|t| *t == event).count() as i32;
                by * times.max(i32::from(input.is_key_just_pressed(*key)))
            })
            .sum();
        let last = dialog.buttons.len() - 1;
        let mut answer = None;
        let mut chosen = None;
        for event in events {
            let Some(rest) = event.method.strip_prefix("dialog/") else {
                continue;
            };
            let Some((generation, what)) = rest.split_once('/') else {
                continue;
            };
            if generation.parse() != Ok(dialog.generation) {
                continue;
            }
            let index = event.args.first().and_then(Variant::as_int);
            match what {
                "item_selected" => chosen = index.map(|i| i as usize),
                "item_activated" => {
                    chosen = index.map(|i| i as usize);
                    answer = Some(0);
                }
                _ => answer = what.parse::<usize>().ok(),
            }
        }
        if enter && answer.is_none() {
            // A button that was reached with the keys is the one that is meant.
            let focused = tree.focused();
            let button = dialog.buttons.iter().position(|&b| Some(b) == focused);
            answer = Some(button.unwrap_or(0));
        }
        if escape {
            answer = Some(match dialog.kind {
                Kind::Typed(..) => 0,
                _ => last,
            });
        }
        if tab && dialog.fields.len() > 1 {
            let now = dialog
                .fields
                .iter()
                .position(|f| Some(f.1) == tree.focused());
            let count = dialog.fields.len();
            let back = ui::held(&tree.input, ui::SHIFT);
            let next = now.map_or(0, |i| (i + if back { count - 1 } else { 1 }) % count);
            tree.release_focus();
            if let Some(now) = now {
                tree.unedit_line(dialog.fields[now].1);
            }
            let next = dialog.fields[next].1;
            tree.edit_line(next);
            if let Some(edit) = tree.line_edit_mut(next) {
                edit.select_all();
            }
        }
        if tab && dialog.fields.is_empty() {
            let focused = tree.focused();
            let now = dialog.buttons.iter().position(|&b| Some(b) == focused);
            let count = dialog.buttons.len();
            let back = ui::held(&tree.input, ui::SHIFT);
            let next = now.map_or(0, |i| (i + if back { count - 1 } else { 1 }) % count);
            tree.grab_focus(dialog.buttons[next]);
        }
        match &dialog.kind {
            Kind::Files(_) => {
                if let Some((path, is_folder)) = chosen.and_then(|i| dialog.entries.get(i)).cloned()
                {
                    if !is_folder {
                        let name = file_name(&path);
                        tree.set_line_edit_text(dialog.fields[0].1, &name);
                    } else if answer == Some(0) {
                        dialog.go_to(tree, path);
                        tree.edit_line(dialog.fields[0].1);
                        return;
                    }
                }
            }
            Kind::Add => {
                if step != 0 && tree.focused() != dialog.list() {
                    dialog.step(tree, step);
                }
                if dialog.typed(tree, 0) != dialog.search {
                    dialog.list_types(tree, &self.icons);
                }
                if let Some(info) = dialog
                    .chosen_type(tree)
                    .and_then(rge::rge_core::node_type)
                    .filter(|_| tree.viewport_size().x < 700.0)
                {
                    // There is no room for it in the list.
                    dialog.say(tree, info.description, false);
                }
            }
            Kind::Problems => {
                let list = dialog.list().and_then(|id| tree.item_list(id));
                let i = list.map_or(0, |l| l.current().max(0)) as usize;
                let text = self.problems.get(i).map_or("", |p| &*p.1);
                if dialog.said != text {
                    dialog.say(tree, text, false);
                }
            }
            _ => {}
        }
        if let Some(answer) = answer {
            // Typing goes on if the dialog stays open: Enter has ended it.
            let field = dialog.field(0).filter(|_| dialog.fields.len() == 1);
            let generation = dialog.generation;
            self.answer(ctx, answer, answer == last);
            let same = self.dialog.as_ref().map(|d| d.generation) == Some(generation);
            if let Some(field) = field.filter(|_| same) {
                ctx.tree.edit_line(field);
            }
        }
    }

    /// A button of the dialog was used.
    fn answer(&mut self, ctx: &mut Ctx, button: usize, cancel: bool) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let tree = &mut *ctx.tree;
        // Dialogs that stay open if something is wrong with what is typed.
        if button == 0 {
            match &dialog.kind {
                Kind::Files(purpose) => {
                    let typed = dialog.typed(tree, 0);
                    let list = dialog.list.and_then(|(id, _)| tree.item_list(id));
                    let current = list.map_or(-1, |l| l.current());
                    let entry = usize::try_from(current).ok();
                    let entry = entry.and_then(|i| dialog.entries.get(i));
                    let mut path = match (typed.is_empty(), entry) {
                        (true, Some((path, _))) => path.clone(),
                        (true, None) => {
                            return dialog.say(tree, "Choose a file or type its name", true);
                        }
                        _ => fs::normalize(dialog.folder.join(&typed)),
                    };
                    if path.is_dir() {
                        tree.set_line_edit_text(dialog.fields[0].1, "");
                        return dialog.go_to(tree, path);
                    }
                    if !matches!(purpose, Purpose::SaveAs(_)) {
                        if !path.is_file() {
                            let text = format!("There is no file {}", file_name(&path));
                            return dialog.say(tree, &text, true);
                        }
                    } else if path.extension().is_none() {
                        path.set_extension("ron");
                    }
                    let purpose = purpose.clone();
                    self.close_dialog(ctx);
                    return self.use_file(ctx, purpose, path);
                }
                Kind::Setup => {
                    let mut numbers = [0.0; 3];
                    let limits = [(16.0, 16384.0), (16.0, 16384.0), (0.5, 4096.0)];
                    for (i, (least, most)) in limits.into_iter().enumerate() {
                        let typed = dialog.typed(tree, i + 1).replace(',', ".");
                        match typed.parse::<f32>() {
                            Ok(n) if (least..=most).contains(&n) => numbers[i] = n,
                            _ => {
                                let text =
                                    format!("\"{typed}\" is no number between {least} and {most}");
                                return dialog.say(tree, &text, true);
                            }
                        }
                    }
                    let command = dialog.typed(tree, 0);
                    if let Err(e) = crate::run::words(&command) {
                        return dialog.say(tree, &format!("The command: {e}"), true);
                    }
                    let project = Project {
                        command,
                        size: Vec2::new(numbers[0], numbers[1]),
                        grid: numbers[2],
                    };
                    self.close_dialog(ctx);
                    self.set_project(&project);
                    self.changed(ctx);
                    return self.say("The setup is saved");
                }
                Kind::Add => {
                    let chosen = dialog.chosen_type(tree);
                    if let Some(name) = chosen {
                        self.close_dialog(ctx);
                        self.run(ctx, Command::AddNode(name.to_owned()));
                    }
                    return;
                }
                Kind::Problems => {
                    let list = dialog.list.and_then(|(id, _)| tree.item_list(id));
                    let i = list.map_or(0, |l| l.current().max(0)) as usize;
                    let node = self.problems.get(i).map(|p| p.0);
                    self.close_dialog(ctx);
                    if let Some(node) = node {
                        self.panel.unfold_to(self.document.as_ref(), node);
                        self.select(vec![node]);
                    }
                    return;
                }
                _ => {}
            }
        }
        let Some(dialog) = self.close_dialog(ctx) else {
            return;
        };
        match (dialog.kind, button) {
            (Kind::Unsaved(then), 0) => drop(self.save(ctx, Some(then))),
            (Kind::Unsaved(then), 1) => self.execute(ctx, then),
            (Kind::Typed(_, typed, _), 0) => self.type_again(ctx, &typed),
            (Kind::Typed(then, ..), _) => {
                self.inspector.drop_typed(ctx.tree);
                self.stale = true;
                self.leave(ctx, then);
            }
            (Kind::Replace(path, then), 0) => drop(self.save_as(ctx, &path, then)),
            (Kind::Replace(_, then), _) => {
                self.open_dialog(ctx, Kind::Files(Purpose::SaveAs(then)));
            }
            (Kind::Copy(path, _, copy), 0) => {
                self.set_document(ctx, *copy);
                let name = file_name(&path);
                self.say(format!("A copy of {name} that is not saved yet"));
            }
            (Kind::Plain(_, then), 0) => {
                let result = self.document.as_mut().map(Document::save_plain);
                let (result, backup) = match result {
                    Some(Ok(backup)) => (Ok(()), backup),
                    Some(Err(e)) => (Err(e), None),
                    None => return,
                };
                if self.after_save(ctx, result, then)
                    && let Some(backup) = backup
                {
                    let backup = file_name(&backup);
                    self.say(format!("Saved. The old file is kept as {backup}"));
                }
            }
            (Kind::Changed(Some(then)), 0) => {
                if let Some(result) = self.document.as_mut().map(Document::save_over) {
                    self.after_save(ctx, result, then);
                }
            }
            (Kind::Changed(None), 0) => {
                if let Some(document) = &mut self.document {
                    document.keep_mine();
                    self.stale = true;
                }
            }
            (Kind::Changed(_), 1) => self.reload(ctx),
            (Kind::Add, 1) => self.run(ctx, Command::AddScene),
            (Kind::Recovered, 0) => {
                let copy = self.recovered.remove(0);
                match copy.open() {
                    Ok(document) => {
                        let found = document.on_disk();
                        self.set_document(ctx, document);
                        if self.recovery_is_written() {
                            copy.discard().ok();
                        }
                        self.say(match found {
                            OnDisk::Changed => {
                                "These changes are not saved yet, and the file is not the \
                                 one they were made to. Saving asks first"
                            }
                            OnDisk::Gone => {
                                "These changes are not saved yet. Their file is gone: \
                                 saving writes it again"
                            }
                            OnDisk::Same => "These changes are not saved yet",
                        });
                    }
                    Err(e) => {
                        let title = "The copy cannot be opened".to_owned();
                        self.open_dialog(ctx, Kind::Message(title, e));
                    }
                }
            }
            (Kind::Recovered, 1) => {
                self.recovered.remove(0).discard().ok();
                self.offer_recovered(ctx);
            }
            (Kind::Unsaved(_) | Kind::Files(Purpose::SaveAs(_)) | Kind::Changed(Some(_)), _)
                if cancel =>
            {
                self.say("Not saved");
            }
            _ => {}
        }
    }

    /// A file was chosen.
    fn use_file(&mut self, ctx: &mut Ctx, purpose: Purpose, path: PathBuf) {
        match purpose {
            Purpose::Open => self.execute(ctx, Command::OpenFile(path)),
            Purpose::SaveAs(then) => {
                let own = self.document.as_ref().and_then(|d| d.path());
                let own = own.map(fs::normalize);
                if path.exists() && own.as_ref() != Some(&path) {
                    self.open_dialog(ctx, Kind::Replace(path, then));
                } else if own.as_ref() == Some(&path) {
                    self.save(ctx, then);
                } else {
                    self.save_as(ctx, &path, then);
                }
            }
            Purpose::Instance => self.run(ctx, Command::Instance(path)),
            Purpose::Property { node, field, .. } => {
                let path = self.relative(&path);
                self.set_file(ctx, node, &field, &path);
            }
        }
    }
}
