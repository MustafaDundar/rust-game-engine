//! The editor as a script in a scene tree of its own.
//!
//! Everything the user does becomes a [`Command`] or an edit of the
//! [`Document`]. What changed then goes one way: the document, the stage, the
//! picture and the panels.

use std::ops::Range;
use std::path::{Path, PathBuf};

use rge::rge_core::scene_file::is_model;
use rge::rge_core::{FileWatcher, TextEvent, fs};
use rge::{Ctx, Key, Node, NodeId, Rect2, SceneTree, Script, Variant, Vec2};

use crate::canvas::Canvas;
use crate::dialogs::{Dialog, Kind, Purpose, Typed};
use crate::document::{Document, Edit, EditError, MergeKey, Note};
use crate::file::{self, OnDisk, OpenError, Recovery, SaveError};
use crate::icons::Icons;
use crate::inspector::Inspector;
use crate::layout::{self, HEADER, Rects, Splits, Splitter};
use crate::literal::quote;
use crate::refs::{Instances, dangling};
use crate::resources::split_line;
use crate::run::{Runner, Start};
use crate::scene_panel::{ScenePanel, shown_name};
use crate::settings::{Project, Settings, project_folder};
use crate::stage::{Stage, Sync};
use crate::text::NodeUid;
use crate::ui::{self, FIELD, button, label, place, set_disabled, set_text, show};
use crate::view::{keep_place, topmost};

/// How the editor starts.
#[derive(Clone, Debug)]
pub struct Options {
    /// The scene to open.
    pub scene: Option<PathBuf>,
    /// Where settings and recovery copies are kept: a folder like `user://`.
    pub prefix: String,
    /// The program that shows a scene when it is called with `--preview`.
    pub preview: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            scene: None,
            prefix: "user://".to_owned(),
            preview: std::env::current_exe().ok(),
        }
    }
}

/// Something to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    New,
    /// Asks which file to open.
    Open,
    OpenFile(PathBuf),
    /// Opens the scene file of the selected instance.
    OpenInstance,
    Save,
    SaveAs,
    Reload,
    Quit,

    Undo,
    Redo,
    Cut,
    Copy,
    /// Adds nodes in the text of the clipboard.
    Paste(String),
    Duplicate,
    Delete,
    Rename,
    /// Asks what to add.
    Add,
    /// Adds a node of a type.
    AddNode(String),
    /// Asks for a scene file to add.
    AddScene,
    /// Adds the scene in a file.
    Instance(PathBuf),
    /// Moves the selected nodes among their siblings.
    MoveBy(i32),
    /// Moves the selected nodes on the canvas.
    Nudge(Vec2),
    Deselect,

    FrameSelection,
    FrameAll,
    Zoom100,
    ToggleSnap,
    ToggleLights,
    ToggleShapes,

    Run,
    Stop,
    /// Asks how the project is run.
    Setup,
    ShowProblems,
    HideOutput,
}

impl Command {
    /// Whether the open scene goes away.
    fn leaves_scene(&self) -> bool {
        matches!(
            self,
            Command::New
                | Command::Open
                | Command::OpenFile(_)
                | Command::OpenInstance
                | Command::Quit
        )
    }

    /// Whether it only changes what is seen, also in the middle of a drag.
    fn is_for_the_view(&self) -> bool {
        matches!(
            self,
            Command::FrameSelection
                | Command::FrameAll
                | Command::Zoom100
                | Command::ToggleSnap
                | Command::ToggleLights
                | Command::ToggleShapes
                | Command::HideOutput
                | Command::Stop
        )
    }
}

/// A button at the top.
struct Tool {
    text: &'static str,
    hint: &'static str,
    command: Command,
    group: Group,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    File,
    Undo,
    /// Buttons that stay pressed.
    View,
    /// At the right.
    Run,
}

impl Tool {
    /// Its style in the theme.
    fn style(&self) -> &'static str {
        match self.command {
            Command::Run => "PrimaryButton",
            _ if self.group == Group::View => "FlatButton",
            _ => "",
        }
    }
}

const fn tool(text: &'static str, hint: &'static str, command: Command, group: Group) -> Tool {
    Tool {
        text,
        hint,
        command,
        group,
    }
}

/// `Ctrl+` or what it is on a Mac.
macro_rules! ctrl {
    ($text:literal, $keys:literal) => {
        if cfg!(target_os = "macos") {
            concat!($text, " (Cmd+", $keys, ")")
        } else {
            concat!($text, " (Ctrl+", $keys, ")")
        }
    };
}

const TOOLS: &[Tool] = &[
    tool("New", ctrl!("A new scene", "N"), Command::New, Group::File),
    tool(
        "Open",
        ctrl!("Open a scene", "O"),
        Command::Open,
        Group::File,
    ),
    tool(
        "Save",
        ctrl!("Save the scene", "S"),
        Command::Save,
        Group::File,
    ),
    tool("Undo", ctrl!("Undo", "Z"), Command::Undo, Group::Undo),
    tool("Redo", ctrl!("Redo", "Shift+Z"), Command::Redo, Group::Undo),
    tool(
        "Snap",
        "Snap to the grid (G); its step is in Setup",
        Command::ToggleSnap,
        Group::View,
    ),
    tool(
        "Lights",
        "Show the scene with its lights and shadows",
        Command::ToggleLights,
        Group::View,
    ),
    tool(
        "Shapes",
        "Show the shapes of bodies and areas",
        Command::ToggleShapes,
        Group::View,
    ),
    tool(
        "Run",
        "Save and run the scene (F5)",
        Command::Run,
        Group::Run,
    ),
    tool("Stop", "Stop the scene (F8)", Command::Stop, Group::Run),
    tool(
        "Setup",
        "How this project is run, its window size and grid",
        Command::Setup,
        Group::Run,
    ),
];

/// A signal, kept until all of a frame can be handled in the right order.
#[derive(Clone, Debug)]
pub(crate) struct Event {
    pub method: String,
    pub args: Vec<Variant>,
}

/// The nodes of the window that are always there.
pub(crate) struct Nodes {
    pub me: NodeId,
    toolbar: NodeId,
    tree_back: NodeId,
    inspector_back: NodeId,
    status_back: NodeId,
    output_back: NodeId,
    tools: Vec<NodeId>,
    add: NodeId,
    delete: NodeId,
    scene_title: NodeId,
    status: NodeId,
    problems: NodeId,
    position: NodeId,
    zoom: NodeId,
    output_title: NodeId,
    output_hide: NodeId,
    output: NodeId,
    empty: NodeId,
    recent: NodeId,
    pub dialogs: NodeId,
}

/// The editor's state.
pub struct Editor {
    options: Options,
    pub(crate) document: Option<Document>,
    pub(crate) stage: Stage,
    pub(crate) canvas: Canvas,
    pub(crate) panel: ScenePanel,
    pub(crate) inspector: Inspector,
    pub(crate) dialog: Option<Dialog>,
    /// How many dialogs there were.
    pub(crate) dialog_count: u32,
    pub(crate) icons: Icons,
    pub(crate) nodes: Nodes,
    pub(crate) settings: Settings,
    pub(crate) project: Project,
    pub(crate) project_folder: PathBuf,
    pub(crate) rects: Rects,
    /// Size and scale of the window the rectangles are for.
    window: (Vec2, f32),
    splits: Splits,
    splitter: Option<Splitter>,
    recovery: Recovery,
    recovery_failed: bool,
    runner: Runner,
    output_open: bool,
    /// The lines of output in the window, counted from the first one ever.
    output_shown: Range<usize>,
    watcher: FileWatcher,
    events: Vec<Event>,
    status: String,
    status_is_error: bool,
    /// When it was said.
    status_at: f64,
    /// When the last error was.
    failed_at: f64,
    /// The panels show something old.
    pub(crate) stale: bool,
    /// What is wrong with the scene.
    pub(crate) problems: Vec<(NodeUid, String)>,
    /// What the GPU could not draw of the scene, and all that was said of it.
    drawing: Vec<String>,
    told: Vec<String>,
    /// The time in seconds.
    pub(crate) now: f64,
    title: String,
    /// Copies of an editor that did not come to its end, not yet offered.
    pub(crate) recovered: Vec<file::Recovered>,
}

/// Builds the editor in a tree. Returns the node with the [`Editor`] script.
pub fn setup(tree: &mut SceneTree, options: Options) -> NodeId {
    tree.debug.hotkeys = false;
    tree.set_auto_accept_quit(false);
    // A press counts where it was made, however far the mouse is by now.
    tree.input.use_accumulated_input = false;
    tree.clear_color = crate::ui::BAR;
    // The letters that also move by default are for shortcuts here.
    for (action, key) in [
        ("ui_left", Key::Left),
        ("ui_right", Key::Right),
        ("ui_up", Key::Up),
        ("ui_down", Key::Down),
    ] {
        tree.input.erase_action(action);
        tree.input.add_action(action, [key]);
    }
    const THEME: &str = "rge_editor://theme.ron";
    fs::embed(THEME, include_bytes!("theme.ron"));
    match tree.load_theme(THEME) {
        Ok(theme) => tree.set_default_theme(Some(theme)),
        Err(e) => rge::log::error!("the editor's theme: {e}"),
    }
    let icons = Icons::new(tree);
    let root = tree.root();
    let me = tree.add_child(root, Node::node("Editor"));
    let canvas = Canvas::new(tree, me);
    let nodes = build(tree, me);
    let panel = ScenePanel::new(tree, me);
    let inspector = Inspector::new(tree, me);
    // Dialogs are above everything.
    let settings = Settings::load(&options.prefix);
    let recovery = Recovery::new(&options.prefix);
    let editor = Editor {
        document: None,
        stage: Stage::new(crate::settings::GAME_SIZE),
        canvas,
        panel,
        inspector,
        dialog: None,
        dialog_count: 0,
        icons,
        nodes,
        splits: settings.splits(),
        settings,
        project: Project::default(),
        project_folder: PathBuf::new(),
        rects: Rects::default(),
        window: (Vec2::ZERO, 0.0),
        splitter: None,
        recovered: recovery.found(),
        recovery,
        recovery_failed: false,
        runner: Runner::default(),
        output_open: false,
        output_shown: 0..0,
        watcher: FileWatcher::new(Vec::<PathBuf>::new()),
        events: Vec::new(),
        status: String::new(),
        status_is_error: false,
        status_at: 0.0,
        failed_at: 0.0,
        stale: true,
        problems: Vec::new(),
        drawing: Vec::new(),
        told: Vec::new(),
        now: 0.0,
        title: String::new(),
        options,
    };
    tree.set_script(me, editor);
    me
}

fn build(tree: &mut SceneTree, me: NodeId) -> Nodes {
    let mut add = |node: Node| tree.add_child(me, node);
    let back = |name: &str, color| Node::rect(name, Vec2::ONE, color);
    let empty = add(label("Empty", "", "DimLabel").with_align(rge::HAlign::Center));
    let recent = add(Node::item_list("Recent", [""; 0], Vec2::ONE));
    let tree_back = add(back("TreeBack", ui::PANEL));
    let inspector_back = add(back("InspectorBack", ui::PANEL));
    let output_back = add(back("OutputBack", ui::PANEL));
    let toolbar = add(back("ToolbarBack", ui::BAR));
    let status_back = add(back("StatusBack", ui::BAR));
    let mut tools = Vec::new();
    for t in TOOLS {
        let on = t.command == Command::ToggleLights;
        tools.push(add(button(t.text, t.text, t.style())
            .with_toggle_mode(t.group == Group::View)
            .with_button_pressed(on)));
    }
    let nodes = Nodes {
        me,
        toolbar,
        tree_back,
        inspector_back,
        status_back,
        output_back,
        tools,
        scene_title: add(label("SceneTitle", "Scene", "SectionLabel")),
        add: add(button("Add", "+ Add", "")),
        delete: add(button("Delete", "Delete", "")),
        status: add(label("Status", "", "")),
        problems: add(button("Problems", "", "FlatButton")),
        position: add(label("Position", "", "DimLabel").with_align(rge::HAlign::Right)),
        zoom: add(button("Zoom", "", "FlatButton")),
        output_title: add(label("OutputTitle", "Output", "SectionLabel")),
        output_hide: add(button("OutputHide", "Hide", "FlatButton")),
        output: add(Node::text_edit("Output", "", Vec2::ONE)
            .with_theme_type_variation("OutputText")
            .with_text_edit(|e| e.editable = false)),
        empty,
        recent,
        dialogs: add(Node::canvas_layer("Dialogs", 1)),
    };
    let mut connect = |id: NodeId, method: &str| tree.connect(id, "pressed", me, method);
    for (i, &id) in nodes.tools.iter().enumerate() {
        connect(id, &format!("tool/{i}"));
    }
    connect(nodes.add, "add");
    connect(nodes.delete, "delete");
    connect(nodes.problems, "problems");
    connect(nodes.zoom, "zoom");
    connect(nodes.output_hide, "hide_output");
    tree.connect(nodes.recent, "item_clicked", me, "recent");
    nodes
}

impl Script for Editor {
    fn ready(&mut self, ctx: &mut Ctx) {
        if let Some(scene) = self.options.scene.take() {
            self.open_file(ctx, &scene);
        }
        self.offer_recovered(ctx);
    }

    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        self.now = ctx.time();
        self.arrange(ctx);
        self.poll_runner(ctx);
        let events = std::mem::take(&mut self.events);
        // A field that is not edited any more comes before what ended it.
        self.poll_fields(ctx);
        if ctx.tree.take_close_request() {
            self.request_close(ctx);
        } else if self.dialog.is_some() {
            self.dialog_input(ctx, &events);
        } else {
            self.shortcuts(ctx);
            for event in &events {
                self.handle(ctx, event);
            }
            self.panel_input(ctx, &events);
            self.drag_splitter(ctx);
            self.canvas_input(ctx, delta);
        }
        self.take_render_errors(ctx);
        self.watch_files(ctx, delta);
        self.update_recovery();
        if self.stale {
            self.show_all(ctx);
        }
        self.draw_canvas(ctx);
        self.show_status(ctx);
        self.show_output(ctx);
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        let mut args = args.to_vec();
        if method == "tree/item_edited" {
            // The tree knows this only now.
            args = self.panel.edited(ctx.tree);
        }
        self.events.push(Event {
            method: method.to_owned(),
            args,
        });
    }

    fn exit_tree(&mut self, _ctx: &mut Ctx) {
        self.runner.end();
    }
}

// ---------------------------------------------------------------------------
// What the user does
// ---------------------------------------------------------------------------

impl Editor {
    /// The open scene.
    pub fn document(&self) -> Option<&Document> {
        self.document.as_ref()
    }

    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }

    pub fn panel(&self) -> &ScenePanel {
        &self.panel
    }

    pub fn rects(&self) -> &Rects {
        &self.rects
    }

    /// The message at the bottom, and whether it is an error.
    pub fn status(&self) -> (&str, bool) {
        (&self.status, self.status_is_error)
    }

    /// The title of the dialog that is open.
    pub fn dialog_title(&self) -> Option<&str> {
        self.dialog.as_ref().map(|d| &*d.title)
    }

    pub fn is_running(&self) -> bool {
        self.runner.is_running()
    }

    /// The output of the last program that was run.
    pub fn output(&self) -> impl Iterator<Item = &str> {
        self.runner.lines()
    }

    /// Says something at the bottom until the next command. An empty text
    /// clears it, but not an error that nobody has seen yet.
    pub(crate) fn say(&mut self, text: impl Into<String>) {
        let text = text.into();
        if text.is_empty() && self.status_is_error && self.failed_at == self.now {
            return;
        }
        self.status = text;
        self.status_is_error = false;
        self.status_at = self.now;
    }

    pub(crate) fn fail(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.status_is_error = true;
        self.failed_at = self.now;
    }

    fn say_notes(&mut self, notes: &[Note]) {
        if !notes.is_empty() {
            let texts: Vec<&str> = notes.iter().map(|n| &*n.text).collect();
            self.say(texts.join(" · "));
        }
    }

    /// Does something, after what is still being typed was taken over. Asks
    /// first if unsaved changes would be lost.
    pub fn run(&mut self, ctx: &mut Ctx, command: Command) {
        if !command.is_for_the_view() {
            self.finish_drag(ctx);
        }
        let pending = self.commit_pending(ctx);
        self.say("");
        if !command.leaves_scene() {
            self.execute(ctx, command);
        } else if let Some((what, why)) = self.unfinished(ctx.tree) {
            self.open_dialog(ctx, Kind::Typed(command, what, why));
            return;
        } else {
            self.leave(ctx, command);
        }
        if let Err(text) = pending
            && !self.status_is_error
        {
            self.fail(text);
        }
    }

    /// Leaves the scene, or asks if that would lose changes.
    pub(crate) fn leave(&mut self, ctx: &mut Ctx, command: Command) {
        match self.document.as_ref().is_some_and(Document::is_modified) {
            true => self.open_dialog(ctx, Kind::Unsaved(command)),
            false => self.execute(ctx, command),
        }
    }

    /// Something typed that cannot be used, and why.
    pub(crate) fn unfinished(&self, tree: &SceneTree) -> Option<(Typed, String)> {
        let scene = self.document.as_ref()?.scene();
        let (typed, why) = self
            .panel
            .unfinished(tree)
            .or_else(|| self.inspector.unfinished(tree, scene))?;
        let name = scene.node(typed.node()).map(|n| shown_name(n));
        Some((typed, format!("{}: {why}", name.unwrap_or_default())))
    }

    /// Goes on with something typed that cannot be used.
    pub(crate) fn type_again(&mut self, ctx: &mut Ctx, typed: &Typed) {
        self.panel.unfold_to(self.document.as_ref(), typed.node());
        self.select(vec![typed.node()]);
        match typed {
            Typed::Name(_, name) => self.rename_with(ctx, Some(name)),
            Typed::Field(_, field) => self.edit_field(ctx, field),
        }
    }

    /// Does something without asking.
    pub(crate) fn execute(&mut self, ctx: &mut Ctx, command: Command) {
        match command {
            Command::New => {
                self.set_document(ctx, Document::new("Node2D"));
                self.say("A new scene. Save it to give it a file");
            }
            Command::Open => self.open_dialog(ctx, Kind::Files(Purpose::Open)),
            Command::OpenFile(path) => {
                self.open_file(ctx, &path);
            }
            Command::OpenInstance => self.open_instance(ctx),
            Command::Save => {
                self.save(ctx, None);
            }
            Command::SaveAs => {
                if self.document.is_some() {
                    self.open_dialog(ctx, Kind::Files(Purpose::SaveAs(None)));
                }
            }
            Command::Reload => self.reload(ctx),
            Command::Quit => self.quit(ctx),
            Command::Undo | Command::Redo => self.go(ctx, command == Command::Redo),
            Command::Copy => {
                self.copy(ctx);
            }
            Command::Cut => {
                if self.copy(ctx) {
                    self.delete(ctx, "Cut");
                }
            }
            Command::Paste(text) => self.paste(ctx, &text),
            Command::Duplicate => self.duplicate(ctx),
            Command::Delete => self.delete(ctx, "Delete"),
            Command::Rename => self.rename_selected(ctx),
            Command::Add => {
                if self.document.is_none() {
                    self.execute(ctx, Command::New);
                }
                self.open_dialog(ctx, Kind::Add);
            }
            Command::AddNode(name) => self.add_node(ctx, &name),
            Command::AddScene => self.open_dialog(ctx, Kind::Files(Purpose::Instance)),
            Command::Instance(path) => self.add_instance(ctx, &path),
            Command::MoveBy(by) => self.move_by(ctx, by),
            Command::Nudge(by) => self.nudge(ctx, by),
            Command::Deselect => self.select(Vec::new()),
            Command::FrameSelection => self.frame_nodes(false),
            Command::FrameAll => self.frame_nodes(true),
            Command::Zoom100 => self.zoom_to(1.0),
            Command::ToggleSnap => {
                self.canvas.snap = !self.canvas.snap;
                self.say(match self.canvas.snap {
                    true => format!("Snapping to {}", self.project.grid),
                    false => "Not snapping".to_owned(),
                });
                self.stale = true;
            }
            Command::ToggleLights => {
                self.stage.lights = !self.stage.lights;
                self.stale = true;
            }
            Command::ToggleShapes => {
                self.stage.shapes = !self.stage.shapes;
                self.stale = true;
            }
            Command::Run => self.run_scene(ctx),
            Command::Stop => self.runner.stop(),
            Command::Setup => self.open_dialog(ctx, Kind::Setup),
            Command::ShowProblems => {
                if !self.problems.is_empty() {
                    self.open_dialog(ctx, Kind::Problems);
                }
            }
            Command::HideOutput => {
                self.output_open = false;
                self.window.1 = 0.0;
            }
        }
    }

    fn handle(&mut self, ctx: &mut Ctx, event: &Event) {
        let command = match event.method.split_once('/') {
            Some(("tool", i)) => {
                let tool = i.parse().ok().and_then(|i: usize| TOOLS.get(i));
                tool.map(|t| t.command.clone())
            }
            Some(("field", rest)) => {
                self.field_event(ctx, rest, &event.args);
                None
            }
            _ => match &*event.method {
                "add" => Some(Command::Add),
                "delete" => Some(Command::Delete),
                "problems" => Some(Command::ShowProblems),
                "zoom" => Some(Command::Zoom100),
                "hide_output" => Some(Command::HideOutput),
                "recent" => {
                    let index = event.args.first().and_then(Variant::as_int);
                    let path = index.and_then(|i| self.recent_files().get(i as usize).cloned());
                    path.map(Command::OpenFile)
                }
                _ => None,
            },
        };
        let Some(command) = command else {
            return;
        };
        self.run(ctx, command);
        // Space and Enter are not for the button from here on.
        if self.dialog.is_none() && !ctx.tree.is_editing_text() {
            ctx.tree.release_focus();
        }
    }

    fn shortcuts(&mut self, ctx: &mut Ctx) {
        // The keys go to a text field, or to the output.
        let input = ctx.input();
        let typing = input.is_keyboard_captured() || ctx.tree.is_editing_text();
        let reading = ctx.tree.focused() == Some(self.nodes.output);
        let shift = ui::held(input, ui::SHIFT);
        let mut commands = Vec::new();
        for event in ctx.input().text_events().to_vec() {
            let everywhere = match event {
                TextEvent::Shortcut { key: 's', shift } => Some(match shift {
                    true => Command::SaveAs,
                    false => Command::Save,
                }),
                TextEvent::Shortcut { key: 'n', .. } => Some(Command::New),
                TextEvent::Shortcut { key: 'o', .. } => Some(Command::Open),
                _ => None,
            };
            if everywhere.is_some() {
                commands.extend(everywhere);
                continue;
            }
            // On other keyboards these arrive as letters.
            let undo = match event {
                TextEvent::Undo
                | TextEvent::Shortcut {
                    key: 'z',
                    shift: false,
                } => Some(true),
                TextEvent::Redo | TextEvent::Shortcut { key: 'z' | 'y', .. } => Some(false),
                _ => None,
            };
            if let Some(undo) = undo {
                if typing && !self.undo_in_field(ctx, undo) {
                    continue;
                }
                commands.push(if undo { Command::Undo } else { Command::Redo });
                continue;
            }
            if typing || reading {
                continue;
            }
            commands.extend(match event {
                TextEvent::Cut | TextEvent::Shortcut { key: 'x', .. } => Some(Command::Cut),
                TextEvent::Copy | TextEvent::Shortcut { key: 'c', .. } => Some(Command::Copy),
                TextEvent::Paste(text) => Some(Command::Paste(text)),
                TextEvent::Shortcut { key: 'v', .. } => {
                    Some(Command::Paste(ctx.tree.clipboard_get().to_owned()))
                }
                TextEvent::Shortcut { key: 'd', .. } => Some(Command::Duplicate),
                TextEvent::SelectAll | TextEvent::Shortcut { key: 'a', .. } if shift => {
                    Some(Command::Add)
                }
                TextEvent::Shortcut { key: '0', .. } => Some(Command::Zoom100),
                TextEvent::Text(text) if letter_pressed(ctx) => match &*text {
                    "f" => Some(Command::FrameSelection),
                    "F" => Some(Command::FrameAll),
                    "g" | "G" => Some(Command::ToggleSnap),
                    _ => None,
                },
                _ => None,
            });
        }
        let input = ctx.input();
        let pressed = |key| input.is_key_just_pressed(key);
        if pressed(Key::F5) {
            commands.push(Command::Run);
        }
        if pressed(Key::F8) {
            commands.push(Command::Stop);
        }
        if !typing && !reading {
            let alt = ui::held(input, ui::ALT);
            let erase = cfg!(target_os = "macos") && pressed(Key::Backspace);
            if pressed(Key::Delete) || erase {
                commands.push(Command::Delete);
            }
            if pressed(Key::F2) {
                commands.push(Command::Rename);
            }
            if alt && pressed(Key::Up) {
                commands.push(Command::MoveBy(-1));
            }
            if alt && pressed(Key::Down) {
                commands.push(Command::MoveBy(1));
            }
            // Ends a drag first.
            if pressed(Key::Escape) && !self.inspector.escaped && !self.cancel_drags() {
                commands.push(Command::Deselect);
            }
        }
        for command in commands {
            if self.dialog.is_some() {
                break;
            }
            self.run(ctx, command);
        }
    }

    /// Ends what is being dragged. `false` if there is nothing.
    pub(crate) fn cancel_drags(&mut self) -> bool {
        let row = self.panel.cancel_drag();
        if row {
            // What it said is over.
            self.say("");
        }
        self.cancel_gesture() || row
    }

    fn drag_splitter(&mut self, ctx: &mut Ctx) {
        let input = ctx.input();
        let mouse = input.mouse_position();
        if input.is_mouse_button_just_pressed(rge::MouseButton::Left) {
            self.splitter = self.rects.splitter_at(mouse);
        }
        let Some(splitter) = self.splitter else {
            return;
        };
        if input.is_mouse_button_pressed(rge::MouseButton::Left) {
            self.splits = layout::dragged(&self.splits, splitter, mouse, self.window.0);
            self.window.1 = 0.0;
        } else {
            self.splitter = None;
            self.settings.set_splits(&self.splits);
            self.save_settings();
        }
    }

    pub(crate) fn is_dragging_splitter(&self) -> bool {
        self.splitter.is_some()
    }

    pub(crate) fn save_settings(&mut self) {
        if let Err(e) = self.settings.save() {
            self.fail(format!("The settings cannot be saved: {e}"));
        }
    }
}

/// Whether a letter key went down just now: held keys repeat their text.
fn letter_pressed(ctx: &Ctx) -> bool {
    use Key::*;
    let letters = [
        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    ];
    letters.iter().any(|&k| ctx.input().is_key_just_pressed(k))
}

// ---------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------

impl Editor {
    /// Shows another scene.
    pub(crate) fn set_document(&mut self, ctx: &mut Ctx, document: Document) {
        self.cancel_drags();
        self.canvas.forget(&ctx.tree.input);
        self.inspector.forget();
        let folder = match document.path() {
            Some(path) => {
                self.settings.add_recent(path);
                project_folder(path)
            }
            None => std::env::current_dir().unwrap_or_default(),
        };
        if document.path().is_some() {
            self.save_settings();
        }
        self.use_project(folder);
        self.panel.forget();
        let mut stage = Stage::new(self.project.size);
        (stage.lights, stage.shapes) = (self.stage.lights, self.stage.shapes);
        self.stage = stage;
        self.drawing.clear();
        self.told.clear();
        self.document = Some(document);
        self.changed(ctx);
        self.arrange(ctx);
        self.frame_scene();
    }

    fn use_project(&mut self, folder: PathBuf) {
        self.project = self.settings.project(&folder);
        self.project_folder = folder;
        self.stage.set_window(self.project.size);
        self.stale = true;
    }

    /// Other settings for the project.
    pub(crate) fn set_project(&mut self, project: &Project) {
        self.settings.set_project(&self.project_folder, project);
        self.save_settings();
        self.use_project(self.project_folder.clone());
    }

    /// Opens a scene, or says why not. The one that is open stays then.
    pub(crate) fn open_file(&mut self, ctx: &mut Ctx, path: &Path) -> bool {
        match file::open(path) {
            Ok(document) => {
                let name = file_name(path);
                self.set_document(ctx, document);
                self.say(format!("Opened {name}"));
                true
            }
            Err(OpenError::Failed { path, message }) => {
                if !path.exists() {
                    self.settings.forget_recent(&path);
                    self.save_settings();
                }
                let title = format!("{} cannot be opened", file_name(&path));
                self.fail(format!("{title}: {message}"));
                let text = format!("{}\n\n{message}", path.display());
                self.open_dialog(ctx, Kind::Message(title, text));
                false
            }
            Err(OpenError::Layout {
                path,
                message,
                copy,
            }) => {
                self.open_dialog(ctx, Kind::Copy(path, message, copy));
                false
            }
        }
    }

    fn open_instance(&mut self, ctx: &mut Ctx) {
        let path = self.document.as_ref().and_then(|d| {
            let node = d.scene().node(*d.selection().last()?)?;
            Some(d.base_dir().join(node.desc().instance.as_ref()?))
        });
        if let Some(path) = path {
            if is_model(&path) {
                let name = file_name(&path);
                self.fail(format!(
                    "{name} is a 3D model: change it in the program it is from"
                ));
                return;
            }
            self.open_file(ctx, &fs::normalize(path));
        }
    }

    /// Saves the scene and then does `then`. If that is not possible right
    /// away, a dialog does both.
    pub(crate) fn save(&mut self, ctx: &mut Ctx, then: Option<Command>) -> bool {
        let Some(document) = &mut self.document else {
            return false;
        };
        let result = document.save();
        self.after_save(ctx, result, then)
    }

    pub(crate) fn after_save(
        &mut self,
        ctx: &mut Ctx,
        result: Result<(), SaveError>,
        then: Option<Command>,
    ) -> bool {
        self.stale = true;
        match result {
            Ok(()) => {
                let path = self.document.as_ref().and_then(|d| d.path());
                let path = path.map(Path::to_path_buf).unwrap_or_default();
                self.settings.add_recent(&path);
                self.update_recovery();
                self.say(format!("Saved {}", file_name(&path)));
                self.save_settings();
                if let Some(then) = then {
                    self.execute(ctx, then);
                }
                true
            }
            Err(SaveError::NoPath) => {
                self.open_dialog(ctx, Kind::Files(Purpose::SaveAs(then)));
                false
            }
            Err(SaveError::Changed) => {
                self.open_dialog(ctx, Kind::Changed(Some(then)));
                false
            }
            Err(SaveError::Text(message)) => {
                self.open_dialog(ctx, Kind::Plain(message, then));
                false
            }
            Err(SaveError::Failed(message)) => {
                self.fail(format!("The scene is not saved: {message}"));
                let text =
                    format!("{message}\n\nThe file is as it was, and your changes are still here.");
                self.open_dialog(
                    ctx,
                    Kind::Message("The scene is not saved".to_owned(), text),
                );
                false
            }
        }
    }

    pub(crate) fn save_as(&mut self, ctx: &mut Ctx, path: &Path, then: Option<Command>) -> bool {
        let Some(document) = &mut self.document else {
            return false;
        };
        let (result, notes) = match document.save_as(path) {
            Ok(notes) => (Ok(()), notes),
            Err(e) => (Err(e), Vec::new()),
        };
        if result.is_ok() {
            let folder = project_folder(path);
            if folder != self.project_folder {
                self.use_project(folder);
            }
            // The paths in it start elsewhere.
            self.changed(ctx);
        }
        let saved = self.after_save(ctx, result, then);
        if saved {
            self.say_notes(&notes);
        }
        saved
    }

    pub(crate) fn reload(&mut self, ctx: &mut Ctx) {
        let Some(document) = &mut self.document else {
            return;
        };
        match document.reload() {
            Ok(()) => {
                self.stage.files_changed();
                self.changed(ctx);
                self.say("Reloaded the scene. Undo brings the old one back");
            }
            Err(e) => {
                let message = e.to_string();
                self.fail(&*message);
                let title = "The scene cannot be reloaded".to_owned();
                self.open_dialog(ctx, Kind::Message(title, message));
            }
        }
    }

    fn request_close(&mut self, ctx: &mut Ctx) {
        // The question is already there, or another dialog gives way to it.
        let asking = |d: &Dialog| matches!(d.kind, Kind::Unsaved(Command::Quit));
        if !self.dialog.as_ref().is_some_and(asking) {
            self.close_dialog(ctx);
            self.run(ctx, Command::Quit);
        }
    }

    fn quit(&mut self, ctx: &mut Ctx) {
        self.runner.end();
        self.settings.set_splits(&self.splits);
        self.settings.save().ok();
        if let Err(e) = self.recovery.clear() {
            rge::log::warn!("the recovery copy: {e}");
        }
        self.document = None;
        ctx.tree.quit();
    }

    /// Asks about work that an editor before this one could not save.
    pub(crate) fn offer_recovered(&mut self, ctx: &mut Ctx) {
        if self.dialog.is_none() && !self.recovered.is_empty() {
            self.open_dialog(ctx, Kind::Recovered);
        }
    }

    /// Whether the last changes are in a copy.
    pub(crate) fn recovery_is_written(&self) -> bool {
        !self.recovery_failed
    }

    fn update_recovery(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        match self.recovery.update(document, self.now) {
            Ok(()) => self.recovery_failed = false,
            Err(e) if !self.recovery_failed => {
                self.recovery_failed = true;
                self.fail(format!("No recovery copy can be written: {e}"));
            }
            Err(_) => {}
        }
    }

    fn take_render_errors(&mut self, ctx: &mut Ctx) {
        for error in ctx.tree.take_render_errors() {
            if !self.told.contains(&error) {
                self.fail(error.clone());
                self.told.push(error.clone());
            }
            if !self.drawing.contains(&error) {
                self.drawing.push(error);
                self.stale = true;
            }
        }
    }

    fn watch_files(&mut self, ctx: &mut Ctx, delta: f32) {
        let changed = self.watcher.poll(delta);
        let Some(document) = self.document.as_mut().filter(|_| !changed.is_empty()) else {
            return;
        };
        let found = document.check_file();
        // A file that is gone or back makes a difference to the title.
        self.stale = true;
        let own = document.path().map(fs::normalize);
        if changed.iter().any(|p| Some(fs::normalize(p)) != own) {
            self.stage.files_changed();
            self.changed(ctx);
        }
        match found {
            OnDisk::Changed if self.dialog.is_some() => {
                // Saving asks as well.
            }
            OnDisk::Changed => {
                // What is just being typed or dragged is a change as well.
                self.finish_drag(ctx);
                self.commit_pending(ctx).ok();
                let modified = self.document.as_ref().is_some_and(Document::is_modified);
                if modified || self.unfinished(ctx.tree).is_some() {
                    self.open_dialog(ctx, Kind::Changed(None));
                } else {
                    self.reload(ctx);
                }
            }
            OnDisk::Gone => {
                let own = self.document.as_ref().and_then(|d| d.path());
                let name = own.map(file_name).unwrap_or_default();
                self.fail(format!(
                    "{name} was deleted. Save the scene to write it again"
                ));
            }
            OnDisk::Same => {}
        }
    }
}

/// The last part of a path.
pub(crate) fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

// ---------------------------------------------------------------------------
// Edits
// ---------------------------------------------------------------------------

impl Editor {
    /// Changes the scene, or says why not.
    pub(crate) fn apply(&mut self, ctx: &mut Ctx, edit: Edit, label: &str) -> bool {
        self.apply_merged(ctx, edit, label, None)
    }

    pub(crate) fn apply_merged(
        &mut self,
        ctx: &mut Ctx,
        edit: Edit,
        label: &str,
        merge: Option<MergeKey>,
    ) -> bool {
        match self.try_apply(ctx, edit, label, merge) {
            Ok(()) => true,
            Err(e) => {
                self.fail(e.to_string());
                false
            }
        }
    }

    pub(crate) fn try_apply(
        &mut self,
        ctx: &mut Ctx,
        edit: Edit,
        label: &str,
        merge: Option<MergeKey>,
    ) -> Result<(), EditError> {
        let document = self.document.as_mut().ok_or("there is no scene")?;
        let notes = document.apply(edit, label, merge, self.now)?;
        self.say("");
        self.say_notes(&notes);
        self.changed(ctx);
        Ok(())
    }

    /// Shows a document that changed. The copy for bad times is written first:
    /// showing the scene is what could go wrong.
    pub(crate) fn changed(&mut self, _ctx: &mut Ctx) {
        self.update_recovery();
        let Some(document) = &self.document else {
            return;
        };
        let how = self.stage.sync(document.scene(), document.base_dir());
        if !self.drawing.is_empty() && !matches!(how, Sync::Same | Sync::Patch) {
            // They come again if they are still true: with new files, the GPU
            // gets everything again.
            self.drawing.clear();
            self.stage.files_changed();
            self.stage.sync(document.scene(), document.base_dir());
        }
        let mut files = rge::PackedScene {
            root: document.scene().desc(),
            base_dir: document.base_dir().to_path_buf(),
        }
        .dependencies();
        files.extend(document.path().map(Path::to_path_buf));
        if !self.watcher.paths().eq(files.iter().map(|p| &**p)) {
            self.watcher.set_paths(files);
        }
        self.stale = true;
    }

    fn go(&mut self, ctx: &mut Ctx, forward: bool) {
        let Some(document) = &mut self.document else {
            return;
        };
        let label = match forward {
            true => document.redo_label(),
            false => document.undo_label(),
        };
        let label = label.map(str::to_owned);
        let moved = if forward {
            document.redo()
        } else {
            document.undo()
        };
        if moved {
            let done = if forward { "Redone" } else { "Undone" };
            self.say(format!("{done}: {}", label.unwrap_or_default()));
            self.changed(ctx);
        } else {
            self.say(if forward {
                "Nothing to redo"
            } else {
                "Nothing to undo"
            });
        }
    }

    /// Selects nodes. The last one is the one whose properties are shown.
    pub(crate) fn select(&mut self, nodes: Vec<NodeUid>) {
        if let Some(document) = &mut self.document
            && document.selection() != nodes
        {
            document.select(nodes);
            self.stale = true;
        }
    }

    pub(crate) fn selected(&self) -> Option<NodeUid> {
        self.document.as_ref()?.selection().last().copied()
    }

    /// The selected nodes without those inside of others, in the order of the
    /// scene.
    fn selected_in_order(&self) -> Vec<NodeUid> {
        let Some(document) = &self.document else {
            return Vec::new();
        };
        let mut nodes = topmost(document);
        nodes.sort_by_key(|&n| document.scene().path(n));
        nodes
    }

    fn copy(&mut self, ctx: &mut Ctx) -> bool {
        let nodes = self.selected_in_order();
        let copied = self.document.as_ref().and_then(|d| d.copy(&nodes));
        match copied.filter(|_| !nodes.is_empty()) {
            Some(text) => {
                ctx.tree.clipboard_set(&text);
                self.say(match nodes.len() {
                    1 => "Copied a node".to_owned(),
                    n => format!("Copied {n} nodes"),
                });
                true
            }
            None => false,
        }
    }

    /// Where new nodes go: to the end of the selected node, or of the root.
    pub(crate) fn place_for_new(&self) -> Option<(NodeUid, usize)> {
        let scene = self.document.as_ref()?.scene();
        let selected = self.selected().and_then(|n| scene.node(n));
        let parent = selected.unwrap_or(scene.root());
        Some((parent.uid(), parent.child_count()))
    }

    fn paste(&mut self, ctx: &mut Ctx, text: &str) {
        let Some((parent, index)) = self.place_for_new() else {
            return;
        };
        let nodes = self.document.as_ref().map(|d| d.pasted(text.trim()));
        let (text, notes) = match nodes {
            Some(Ok((text, notes))) if split_line(&text).1.starts_with(['(', '[']) => (text, notes),
            Some(Err(e)) => return self.fail(format!("The nodes cannot be pasted: {e}")),
            _ => return self.fail("The clipboard has no nodes in it"),
        };
        let edit = Edit::Add {
            parent,
            index,
            text,
        };
        if self.apply(ctx, edit, "Paste") {
            self.say_notes(&notes);
        }
    }

    fn duplicate(&mut self, ctx: &mut Ctx) {
        let nodes = self.selected_in_order();
        // Copies next to each other when they are children of the same node.
        let mut groups: Vec<(NodeUid, usize, Vec<NodeUid>)> = Vec::new();
        let Some(document) = &self.document else {
            return;
        };
        for node in nodes {
            let Some((parent, index)) = document.scene().parent(node) else {
                self.fail("The root of the scene cannot be duplicated");
                return;
            };
            match groups.iter_mut().find(|g| g.0 == parent.uid()) {
                Some(group) => {
                    group.1 = index + 1;
                    group.2.push(node);
                }
                None => groups.push((parent.uid(), index + 1, vec![node])),
            }
        }
        let merge = MergeKey {
            what: format!("duplicate {}", self.now),
            nodes: Vec::new(),
        };
        let mut added = Vec::new();
        for (parent, index, nodes) in groups {
            let text = self.document.as_ref().and_then(|d| d.scene().copy(&nodes));
            let edit = Edit::Add {
                parent,
                index,
                text: text.unwrap_or_default(),
            };
            if !self.apply_merged(ctx, edit, "Duplicate", Some(merge.clone())) {
                return;
            }
            added.extend(self.document.iter().flat_map(|d| d.selection()));
        }
        if !added.is_empty() {
            self.select(added);
        }
    }

    fn delete(&mut self, ctx: &mut Ctx, label: &str) {
        let nodes = self.selected_in_order();
        if !nodes.is_empty() {
            self.apply(ctx, Edit::Remove(nodes), label);
        }
    }

    fn add_node(&mut self, ctx: &mut Ctx, name: &str) {
        let template = rge::rge_core::node_type(name).map_or("", |t| t.template);
        let mut text = format!("(type: {}", quote(name));
        for more in [self.place_in_view(name), template.to_owned()] {
            if !more.is_empty() {
                text += ", ";
                text += &more;
            }
        }
        self.add_text(ctx, text + ")", &format!("Add {name}"));
    }

    fn add_instance(&mut self, ctx: &mut Ctx, path: &Path) {
        let Some(document) = &self.document else {
            return;
        };
        if document.path().map(fs::normalize) == Some(fs::normalize(path)) {
            self.fail("A scene cannot be inside itself");
            return;
        }
        if document.path().is_some_and(|own| file::contains(path, own)) {
            let name = file_name(path);
            self.fail(format!("{name} has this scene inside it already"));
            return;
        }
        let file = self.relative(path);
        // Where it goes depends on the root of the scene.
        let root = Instances::new(document.base_dir()).root_type(Path::new(&file));
        let place = root.map_or(String::new(), |name| self.place_in_view(&name));
        let file = quote(&file);
        let mut text = format!("(instance: {file}");
        if !place.is_empty() {
            text += ", ";
            text += &place;
        }
        self.add_text(ctx, text + ")", "Instance a scene");
    }

    fn add_text(&mut self, ctx: &mut Ctx, text: String, label: &str) {
        let Some((parent, index)) = self.place_for_new() else {
            return;
        };
        let edit = Edit::Add {
            parent,
            index,
            text,
        };
        if self.apply(ctx, edit, label)
            && let Some(node) = self.selected()
        {
            self.panel.unfold_to(self.document.as_ref(), node);
        }
    }

    /// A path as scenes have it: from the scene's folder, if there is a way.
    pub(crate) fn relative(&self, path: &Path) -> String {
        let folder = self.document.as_ref().map(|d| d.base_dir());
        let folder = folder.filter(|f| f.is_absolute());
        let relative = folder.and_then(|f| file::relative(f, &fs::normalize(path)));
        relative.unwrap_or_else(|| path.to_string_lossy().replace('\\', "/"))
    }

    fn move_by(&mut self, ctx: &mut Ctx, by: i32) {
        let nodes = self.selected_in_order();
        let Some(document) = &self.document else {
            return;
        };
        let places: Vec<_> = nodes
            .iter()
            .filter_map(|&n| document.scene().parent(n).map(|(p, i)| (p.uid(), i)))
            .collect();
        let (Some(&(parent, first)), Some(&(_, last))) = (places.first(), places.last()) else {
            return;
        };
        if places.iter().any(|p| p.0 != parent) {
            self.fail("Only children of the same node can be moved together");
            return;
        }
        let index = match by < 0 {
            true => first.saturating_sub(1),
            false => last + 2,
        };
        let edit = Edit::Move {
            nodes,
            parent,
            index,
            changes: Vec::new(),
        };
        self.apply(ctx, edit, "Move in the tree");
    }

    /// Moves nodes in the tree, where they are seen staying the same.
    pub(crate) fn move_nodes(
        &mut self,
        ctx: &mut Ctx,
        nodes: Vec<NodeUid>,
        parent: NodeUid,
        index: usize,
        keep_numbers: bool,
    ) {
        let Some(document) = &self.document else {
            return;
        };
        let (changes, note) = match keep_numbers {
            true => (Vec::new(), None),
            false => keep_place(document, &mut self.stage, &nodes, parent),
        };
        let edit = Edit::Move {
            nodes,
            parent,
            index,
            changes,
        };
        if self.apply(ctx, edit, "Move in the tree")
            && let Some(note) = note
        {
            self.say(note);
        }
    }
}

// ---------------------------------------------------------------------------
// Running
// ---------------------------------------------------------------------------

impl Editor {
    fn run_scene(&mut self, ctx: &mut Ctx) {
        if self.document.is_none() {
            self.fail("There is no scene to run");
            return;
        }
        let unsaved = |d: &Document| d.is_modified() || d.path().is_none();
        let saved = self.document.as_ref().is_some_and(unsaved);
        if saved && !self.save(ctx, None) {
            // The dialog goes on from here.
            if let Some(Dialog {
                kind:
                    Kind::Files(Purpose::SaveAs(then))
                    | Kind::Changed(Some(then))
                    | Kind::Plain(_, then),
                ..
            }) = &mut self.dialog
            {
                *then = Some(Command::Run);
            }
            return;
        }
        let Some(scene) = self.document.as_ref().and_then(|d| d.path()) else {
            return;
        };
        let scene = scene.to_path_buf();
        let command = self.project.command.trim();
        let start = if command.is_empty() {
            let preview = self.options.preview.as_ref();
            let program = preview.ok_or("the editor's own program is not known");
            let size = self.project.size;
            program.map_err(str::to_owned).map(|program| Start {
                program: program.to_string_lossy().into_owned(),
                args: vec![
                    "--preview".to_owned(),
                    scene.to_string_lossy().into_owned(),
                    "--size".to_owned(),
                    format!("{}x{}", size.x, size.y),
                ],
                folder: &self.project_folder,
                scene: &scene,
            })
        } else {
            Start::command(command, &self.project_folder, &scene)
        };
        self.output_open = true;
        self.window.1 = 0.0;
        match start.and_then(|s| self.runner.start(&s)) {
            Ok(()) => {
                let saved = if saved {
                    "Saved and started"
                } else {
                    "Started"
                };
                let how = match command.is_empty() {
                    true => " without scripts. Setup says how to run your game",
                    false => "",
                };
                self.say(format!("{saved} {}{how}", file_name(&scene)));
            }
            Err(e) => self.fail(format!("The scene does not run: {e}")),
        }
        self.stale = true;
    }

    fn poll_runner(&mut self, _ctx: &mut Ctx) {
        match self.runner.poll() {
            Some(Ok(())) => {
                self.say("The scene has ended");
                self.stale = true;
            }
            Some(Err(how)) => {
                self.fail(format!("The scene failed: {how}. See the output"));
                self.stale = true;
            }
            None => {}
        }
    }

    /// Shows new lines of output and takes out those that are not kept. The
    /// view stays where somebody reads or selects something, and otherwise
    /// follows at the end.
    fn show_output(&mut self, ctx: &mut Ctx) {
        let shown = self.output_shown.clone();
        let count = self.runner.count();
        let now = count - self.runner.lines().count()..count;
        if !self.output_open || shown == now {
            return;
        }
        self.output_shown = now.clone();
        let Some(output) = ctx.tree.text_edit_mut(self.nodes.output) else {
            return;
        };
        let mut lines = self.runner.lines();
        if now.start >= shown.end {
            // Nothing of it is left.
            let text = lines.collect::<Vec<_>>().join("\n");
            output.set_text(&text);
            output.set_caret(output.line_count() - 1, 0);
            output.adjust_viewport_to_caret();
            return;
        }
        let row = output.scroll_vertical();
        let end = output.total_row_count() as f32 - output.visible_line_count() as f32;
        let follow = row + 1.0 >= end && !output.has_selection();
        let old = now.start - shown.start;
        if old > 0 {
            output.remove_text(0, 0, old, 0);
        }
        let new: String = lines
            .by_ref()
            .skip(shown.end - now.start)
            .flat_map(|line| ["\n", line])
            .collect();
        output.insert_text(&new, usize::MAX, usize::MAX);
        if follow {
            output.set_caret(output.line_count() - 1, 0);
            output.adjust_viewport_to_caret();
        } else {
            output.set_scroll_vertical(row - old as f32);
        }
    }
}

// ---------------------------------------------------------------------------
// The window
// ---------------------------------------------------------------------------

impl Editor {
    /// Puts everything where it belongs if the window or a panel changed.
    pub(crate) fn arrange(&mut self, ctx: &mut Ctx) {
        let tree = &mut *ctx.tree;
        let size = tree.viewport_size();
        let stretch = tree.stretch();
        let scale = stretch.screen_size.x / stretch.viewport.x.max(1.0);
        if self.window == (size, scale) {
            return;
        }
        self.window = (size, scale);
        self.rects = layout::rects(size, scale, &self.splits, self.output_open);
        let r = self.rects;
        let n = &self.nodes;
        // Up to the view: its lines go on below the panels, not between them.
        let to = |rect: Rect2, x: f32, y: f32| {
            let from = rect.position.min(Vec2::new(x, y));
            Rect2::new(from, rect.end().max(Vec2::new(x, y)) - from)
        };
        let view = r.view;
        for (id, rect) in [
            (n.toolbar, r.toolbar),
            (n.tree_back, to(r.tree, view.position.x, r.tree.end().y)),
            (
                n.inspector_back,
                to(r.inspector, view.end().x, r.inspector.end().y),
            ),
            (n.output_back, to(r.output, r.output.end().x, view.end().y)),
            (n.status_back, r.status),
        ] {
            place(tree, id, rect);
        }

        // The tools: those for the view go first if there is no room.
        let gap = 6.0;
        let room = size.x - 2.0 * gap;
        let mut widths: Vec<f32> = TOOLS
            .iter()
            .map(|t| ui::text_width(tree, t.text).ceil() + 24.0)
            .collect();
        let needed = |widths: &[f32]| {
            let shown = widths.iter().filter(|w| **w > 0.0);
            shown.map(|w| w + gap).sum::<f32>() + 3.0 * gap
        };
        if needed(&widths) > room {
            widths.iter_mut().for_each(|w| *w -= 12.0);
        }
        if needed(&widths) > room {
            for (w, t) in widths.iter_mut().zip(TOOLS) {
                *w *= f32::from(t.group != Group::View);
            }
        }
        let height = 28.0;
        let top = ((r.toolbar.size.y - height) * 0.5).round();
        let run: f32 = TOOLS
            .iter()
            .zip(&widths)
            .filter(|(t, _)| t.group == Group::Run)
            .map(|(_, w)| w + gap)
            .sum();
        let mut x = gap;
        let mut last = Group::File;
        for ((tool, &id), &width) in TOOLS.iter().zip(&n.tools).zip(&widths) {
            if tool.group != last {
                x += gap * 1.5;
                last = tool.group;
                if tool.group == Group::Run {
                    x = x.max(size.x - run);
                }
            }
            show(tree, id, width > 0.0);
            if width > 0.0 {
                place(
                    tree,
                    id,
                    Rect2::new(Vec2::new(x, top), Vec2::new(width, height)),
                );
                x += width + gap;
            }
        }

        // The scene tree, below its buttons.
        let row = |right: f32, width: f32, back: Rect2| {
            let at = Vec2::new(right - width, back.position.y + (HEADER - FIELD) * 0.5);
            Rect2::new(at.floor(), Vec2::new(width, FIELD))
        };
        let right = r.tree.end().x - 6.0;
        place(tree, n.delete, row(right, 58.0, r.tree));
        place(tree, n.add, row(right - 64.0, 58.0, r.tree));
        show(tree, n.scene_title, r.tree.size.x > 190.0);
        place(
            tree,
            n.scene_title,
            Rect2::new(
                r.tree.position + Vec2::new(10.0, 0.0),
                Vec2::new(60.0, HEADER),
            ),
        );
        let below = |rect: Rect2, by: f32| {
            let size = Vec2::new(rect.size.x, (rect.size.y - by).max(0.0));
            Rect2::new(rect.position + Vec2::new(0.0, by), size)
        };
        self.panel.place(tree, below(r.tree, HEADER));

        for id in [n.output_title, n.output_hide, n.output, n.output_back] {
            show(tree, id, self.output_open);
        }
        if self.output_open {
            place(
                tree,
                n.output_hide,
                row(r.output.end().x - 6.0, 52.0, r.output),
            );
            place(
                tree,
                n.output_title,
                Rect2::new(
                    r.output.position + Vec2::new(10.0, 0.0),
                    Vec2::new(60.0, HEADER),
                ),
            );
            place(tree, n.output, below(r.output, HEADER));
        }

        let status = |right: f32, width: f32| {
            let at = Vec2::new(size.x - right - width, r.status.position.y);
            Rect2::new(at, Vec2::new(width, r.status.size.y))
        };
        place(tree, n.zoom, status(4.0, 56.0));
        place(tree, n.position, status(70.0, 120.0));
        place(tree, n.problems, status(200.0, 100.0));

        self.canvas.place(tree, r.view, scale);
        self.stale = true;
    }

    /// The recent files that are offered while there is no scene.
    fn recent_files(&self) -> Vec<PathBuf> {
        self.settings.recent()
    }

    fn show_all(&mut self, ctx: &mut Ctx) {
        self.stale = false;
        self.canvas.redraw();
        self.problems = self.stage.problems().to_vec();
        if let Some(document) = &self.document {
            self.problems
                .extend(dangling(document.scene(), document.base_dir()));
            let root = document.scene().root().uid();
            let drawing = self.drawing.iter().map(|e| (root, e.clone()));
            self.problems.extend(drawing);
        }
        self.show_panel(ctx);
        self.show_inspector(ctx);

        let tree = &mut *ctx.tree;
        let document = self.document.as_ref();
        for (tool, &id) in TOOLS.iter().zip(&self.nodes.tools) {
            let disabled = match tool.command {
                Command::Save => document.is_none(),
                Command::Undo => document.is_none_or(|d| d.undo_label().is_none()),
                Command::Redo => document.is_none_or(|d| d.redo_label().is_none()),
                Command::Run => document.is_none(),
                Command::Stop => !self.runner.is_running(),
                _ => false,
            };
            let on = match tool.command {
                Command::ToggleSnap => self.canvas.snap,
                Command::ToggleLights => self.stage.lights,
                Command::ToggleShapes => self.stage.shapes,
                _ => {
                    set_disabled(tree, id, disabled, tool.style());
                    continue;
                }
            };
            ui::set_style(tree, id, if on { "OnButton" } else { tool.style() });
            if tree.button_pressed(id) != on {
                // The signal of this only makes it equal again.
                tree.set_button_pressed(id, on);
            }
        }
        let root = document.map(|d| d.scene().root().uid());
        let deletable = self.selected().is_some() && self.selected() != root;
        set_disabled(tree, self.nodes.delete, !deletable, "");

        let title = match document {
            Some(d) => {
                let name = d.path().map_or("Untitled".to_owned(), file_name);
                let mark = if d.is_modified() { " *" } else { "" };
                format!("{name}{mark} - RGE Editor")
            }
            None => "RGE Editor".to_owned(),
        };
        if self.title != title {
            tree.set_window_title(&*title);
            self.title = title;
        }

        // What there is instead of a scene.
        let recent = self.recent_files();
        let view = self.rects.view;
        let empty = match (document, self.stage.error()) {
            (None, _) => {
                let ctrl = if cfg!(target_os = "macos") {
                    "Cmd"
                } else {
                    "Ctrl"
                };
                format!("Open a scene ({ctrl}+O) or start a new one ({ctrl}+N)")
            }
            (Some(_), Some(error)) => format!(
                "This scene cannot be shown: {error}\n\nIt can still be changed, undone and saved."
            ),
            _ => String::new(),
        };
        let empty = ui::wrap(tree, &empty, (view.size.x - 40.0).max(60.0));
        set_text(tree, self.nodes.empty, &empty);
        let list = document.is_none() && !recent.is_empty();
        show(tree, self.nodes.recent, list);
        let size = Vec2::new(
            (view.size.x - 40.0).clamp(0.0, 560.0),
            (recent.len() as f32 * 26.0 + 8.0).min((view.size.y - 120.0).max(0.0)),
        );
        let top = view.center() - Vec2::new(0.0, size.y * 0.5 * f32::from(list) + 40.0);
        place(
            tree,
            self.nodes.empty,
            Rect2::new(top - Vec2::new(0.0, 20.0), Vec2::new(0.0, 40.0)),
        );
        if list {
            let at = Vec2::new(view.center().x - size.x * 0.5, top.y + 34.0);
            place(
                tree,
                self.nodes.recent,
                Rect2::new(at.floor(), size.floor()),
            );
            let names: Vec<String> = recent
                .iter()
                .map(|p| ui::fit_end(tree, &p.to_string_lossy(), 13.0, size.x - 30.0))
                .collect();
            if let Some(list) = tree.item_list_mut(self.nodes.recent) {
                list.clear();
                for name in names {
                    list.add_item(name);
                }
            }
        }
    }

    /// The row at the bottom.
    fn show_status(&mut self, ctx: &mut Ctx) {
        let tree = &mut *ctx.tree;
        // What the button under the mouse does.
        let hovered = |id: NodeId| match tree.node(id).map(|n| &n.kind) {
            Some(rge::NodeKind::Button(b)) => b.is_hovered(),
            _ => false,
        };
        let mut tools = TOOLS.iter().zip(&self.nodes.tools);
        let mut hint = tools.find(|(_, id)| hovered(**id)).map(|(t, _)| t.hint);
        if hovered(self.nodes.add) {
            hint = Some(ctrl!("Add a node to the selected one", "Shift+A"));
        } else if hovered(self.nodes.delete) {
            hint = Some("Delete the selected nodes (Delete)");
        } else if hovered(self.nodes.zoom) {
            hint = Some(ctrl!("Show the scene in its own size", "0"));
        }
        let name = match hint {
            None if self.dialog.is_none() => self.panel.cut_name(tree),
            _ => None,
        };
        let hint = hint.or(name.as_deref());
        // What was just done comes before it, for as long as it takes to read.
        let news = !self.status.is_empty() && self.now < self.status_at + 4.0;
        let (text, style) = match hint {
            _ if self.status_is_error => (&*self.status, "ErrorLabel"),
            Some(hint) if !news => (hint, ""),
            _ => (&*self.status, ""),
        };
        let problems = match self.problems.len() {
            0 => String::new(),
            1 => "1 problem".to_owned(),
            n => format!("{n} problems"),
        };
        let r = self.rects.status;
        let right = if problems.is_empty() { 200.0 } else { 306.0 };
        let width = (r.size.x - right - 12.0).max(0.0);
        let text = ui::fit(tree, &text.replace('\n', " "), ui::FONT_SIZE, width);
        set_text(tree, self.nodes.status, &text);
        ui::set_style(tree, self.nodes.status, style);
        place(
            tree,
            self.nodes.status,
            Rect2::new(
                r.position + Vec2::new(10.0, 0.0),
                Vec2::new(width, r.size.y),
            ),
        );
        show(tree, self.nodes.problems, !problems.is_empty());
        set_text(tree, self.nodes.problems, &problems);
        let zoom = format!("{}%", (self.canvas.view.zoom * 100.0).round());
        set_text(tree, self.nodes.zoom, &zoom);
        let position = match self.canvas.mouse {
            Some(at) if self.document.is_some() => {
                format!("{}, {}", at.x.round() + 0.0, at.y.round() + 0.0)
            }
            _ => String::new(),
        };
        set_text(tree, self.nodes.position, &position);
        let at = Rect2::new(
            Vec2::new(r.size.x - 190.0, r.position.y),
            Vec2::new(120.0, r.size.y),
        );
        place(tree, self.nodes.position, at);
    }
}
