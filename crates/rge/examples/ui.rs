//! UI — a game settings screen built from Godot-style controls: a
//! TabContainer whose "Settings" page is a ScrollContainer with a VBox of
//! sections (LineEdit, OptionButton, HSlider, ProgressBar, CheckBox,
//! CheckButton, a radio group and buttons) and whose "Saves" page is an
//! ItemList of save slots. Settings are saved to `user://settings.cfg`
//! (ConfigFile) and loaded on start. The Theme picker restyles everything
//! with Godot-style themes: two built in code, one loaded from
//! `examples/themes/paper.ron`.
//!
//! Run with: `cargo run --example ui`
//! Controls: mouse (wheel or drag to scroll), touch, or keyboard / gamepad
//! (arrows move the focus and the list follows it, Enter / Space presses;
//! on the row of tabs, left / right switch pages).

use rge::prelude::*;
use rge::rge_core::{ScrollMode, StyleBox, Theme, ThemeId};

const W: f32 = 960.0;
const H: f32 = 640.0;
const SAVE: &str = "user://settings.cfg";
const ROW: Vec2 = Vec2::new(420.0, 40.0);
/// Where the settings controls live.
const LIST: &str = "Ui/Tabs/Settings/List";
const SLOTS: [&str; 8] = [
    "Slot 1 · Forest · 2h 14m",
    "Slot 2 · Caves · 5h 02m",
    "Slot 3 · Castle · 9h 47m",
    "Slot 4 · (empty)",
    "Slot 5 · (empty)",
    "Slot 6 · Desert · 0h 31m",
    "Slot 7 · (empty)",
    "Slot 8 · Peak · 12h 05m",
];

// Labels use type variations, so a theme can color each kind on its own.
fn heading(name: &str, text: &str) -> Node {
    Node::label(name, text, 22.0, Color::hex(0xffd166)).with_theme_type_variation("HeaderLabel")
}

fn hint(name: &str, text: &str) -> Node {
    Node::label(name, text, 16.0, Color::hex(0x9aa5b1)).with_theme_type_variation("HintLabel")
}

const THEMES: [&str; 4] = ["Default", "Ocean", "Candy", "Paper"];

fn theme_file() -> String {
    format!("{}/examples/themes/paper.ron", env!("CARGO_MANIFEST_DIR"))
}

/// A rounded box.
fn boxed(color: u32, radius: f32) -> StyleBox {
    StyleBox::flat(Color::hex(color)).with_corner_radius(radius)
}

/// A dark theme built in code: `accent` for buttons and highlights.
fn dark_theme(bg: u32, panel: u32, accent: u32, hover: u32, header: u32, radius: f32) -> Theme {
    let mut t = Theme::new();
    for v in ["TitleLabel", "HeaderLabel", "HintLabel", "StatusLabel"] {
        t.set_type_variation(v, "Label");
    }
    t.set_type_variation("AccentButton", "Button");
    t.set_color("font_color", "HeaderLabel", Color::hex(header));
    t.set_color("font_color", "StatusLabel", Color::hex(header));
    let edge = Color::hex(hover);
    t.set_stylebox(
        "normal",
        "Button",
        boxed(panel, radius).with_border(1.0, edge),
    );
    t.set_stylebox("hover", "Button", boxed(hover, radius));
    t.set_stylebox("pressed", "Button", boxed(bg, radius));
    t.set_stylebox(
        "normal",
        "AccentButton",
        boxed(accent, radius).with_shadow(8.0, vec2(0.0, 3.0), Color::hex(accent).with_alpha(0.35)),
    );
    t.set_stylebox("hover", "AccentButton", boxed(accent, radius));
    for ty in ["CheckBox", "CheckButton"] {
        t.set_stylebox("normal", ty, StyleBox::flat(Color::TRANSPARENT));
        t.set_stylebox("hover", ty, StyleBox::flat(Color::WHITE.with_alpha(0.06)));
        t.set_stylebox("pressed", ty, StyleBox::flat(Color::TRANSPARENT));
    }
    t.set_stylebox(
        "normal",
        "LineEdit",
        boxed(bg, radius).with_border(1.0, edge),
    );
    t.set_color("caret_color", "LineEdit", Color::hex(accent));
    t.set_color(
        "selection_color",
        "LineEdit",
        Color::hex(accent).with_alpha(0.5),
    );
    t.set_stylebox(
        "normal",
        "OptionButton",
        boxed(panel, radius).with_border(1.0, edge),
    );
    t.set_stylebox("hover", "OptionButton", boxed(hover, radius));
    t.set_stylebox(
        "popup_panel",
        "OptionButton",
        StyleBox::flat(Color::hex(bg)),
    );
    t.set_stylebox(
        "popup_hover",
        "OptionButton",
        StyleBox::flat(Color::hex(accent)),
    );
    t.set_stylebox("slider", "HSlider", StyleBox::flat(Color::hex(panel)));
    t.set_stylebox(
        "grabber_area",
        "HSlider",
        StyleBox::flat(Color::hex(accent)),
    );
    t.set_stylebox("background", "ProgressBar", boxed(panel, 9.0));
    t.set_stylebox("fill", "ProgressBar", StyleBox::flat(Color::hex(accent)));
    t.set_stylebox(
        "panel",
        "ItemList",
        boxed(bg, radius).with_border(1.0, edge),
    );
    t.set_stylebox("selected", "ItemList", StyleBox::flat(Color::hex(accent)));
    t.set_stylebox(
        "panel",
        "TabContainer",
        boxed(bg, radius + 4.0).with_border(1.0, edge).with_shadow(
            16.0,
            vec2(0.0, 6.0),
            Color::BLACK.with_alpha(0.45),
        ),
    );
    t.set_stylebox(
        "tab_selected",
        "TabContainer",
        StyleBox::flat(Color::hex(accent)),
    );
    t.set_stylebox(
        "tab_unselected",
        "TabContainer",
        StyleBox::flat(Color::hex(panel)),
    );
    t.set_stylebox(
        "tab_hovered",
        "TabContainer",
        StyleBox::flat(Color::hex(hover)),
    );
    t
}

/// "Label: control" on one row.
fn row(name: &str, label: &str, control: Node) -> Node {
    Node::hbox(name).with_separation(12.0).with_children([
        Node::label("Label", label, 18.0, Color::hex(0xc9d6df)),
        control,
    ])
}

struct Settings {
    dirty: bool,
    /// One per entry of `THEMES` (`None`: the controls' own look).
    themes: Vec<Option<ThemeId>>,
}

impl Settings {
    fn status(&self, ctx: &mut Ctx, text: &str) {
        ctx.set_text("Ui/Status", text);
    }

    /// Puts theme `i` on the whole screen.
    fn set_theme(&mut self, ctx: &mut Ctx, i: usize) {
        let i = i.min(THEMES.len() - 1);
        if let Some(ui) = ctx.get_node("Ui") {
            ctx.tree
                .set_theme(ui, self.themes.get(i).copied().flatten());
        }
        ctx.tree.clear_color = Color::hex([0x141726, 0x0b1d2a, 0x2a1b3d, 0xece6da][i]);
    }

    fn load(&mut self, ctx: &mut Ctx) {
        let cfg = ConfigFile::load(SAVE).unwrap_or_default();
        let get = |ctx: &Ctx, path: &str| ctx.get_node(&format!("{LIST}/{path}"));
        if let Some(id) = get(ctx, "Name")
            && let Some(name) = cfg
                .get_value("player", "name")
                .and_then(|v| v.as_str().map(str::to_owned))
        {
            ctx.tree.set_line_edit_text(id, &name);
        }
        for (path, key) in [
            ("Class/Pick", "class"),
            ("Quality/Pick", "quality"),
            ("Theme/Pick", "theme"),
        ] {
            if let Some(id) = get(ctx, path) {
                ctx.tree
                    .select_option(id, cfg.get_i64("game", key, 0) as i32);
            }
        }
        self.set_theme(ctx, cfg.get_i64("game", "theme", 0).max(0) as usize);
        if let Some(id) = get(ctx, "Music/Slider") {
            ctx.tree
                .set_slider_value(id, cfg.get_f32("audio", "music", 0.7) as f64);
        }
        for (path, key, default) in [
            ("Sfx", "sfx", true),
            ("Shake", "shake", true),
            ("Fps", "fps", false),
            ("Subtitles", "subtitles", false),
        ] {
            if let Some(id) = get(ctx, path) {
                ctx.tree
                    .set_button_pressed(id, cfg.get_bool("game", key, default));
            }
        }
        let lang = cfg.get_i64("game", "language", 0);
        for (i, path) in ["Lang/En", "Lang/Tr", "Lang/De"].into_iter().enumerate() {
            if let Some(id) = get(ctx, path) {
                ctx.tree.set_button_pressed(id, i as i64 == lang);
            }
        }
        self.dirty = false;
    }

    fn save(&mut self, ctx: &mut Ctx) {
        let get = |ctx: &Ctx, path: &str| ctx.get_node(&format!("{LIST}/{path}"));
        let mut cfg = ConfigFile::default();
        if let Some(id) = get(ctx, "Name") {
            cfg.set_value(
                "player",
                "name",
                ctx.tree.line_edit_text(id).unwrap_or("").to_owned(),
            );
        }
        for (path, key) in [
            ("Class/Pick", "class"),
            ("Quality/Pick", "quality"),
            ("Theme/Pick", "theme"),
        ] {
            if let Some(o) = get(ctx, path).and_then(|id| ctx.tree.option_button(id)) {
                cfg.set_value("game", key, o.selected() as i64);
            }
        }
        if let Some(v) = get(ctx, "Music/Slider").and_then(|id| ctx.tree.slider_value(id)) {
            cfg.set_value("audio", "music", v);
        }
        for (path, key) in [
            ("Sfx", "sfx"),
            ("Shake", "shake"),
            ("Fps", "fps"),
            ("Subtitles", "subtitles"),
        ] {
            if let Some(id) = get(ctx, path) {
                cfg.set_value("game", key, ctx.tree.button_pressed(id));
            }
        }
        for (i, path) in ["Lang/En", "Lang/Tr", "Lang/De"].into_iter().enumerate() {
            if get(ctx, path).is_some_and(|id| ctx.tree.button_pressed(id)) {
                cfg.set_value("game", "language", i as i64);
            }
        }
        match cfg.save(SAVE) {
            Ok(()) => {
                self.dirty = false;
                self.status(ctx, "Saved to user://settings.cfg");
            }
            Err(e) => self.status(ctx, &format!("Could not save: {e}")),
        }
    }
}

impl Script for Settings {
    fn ready(&mut self, ctx: &mut Ctx) {
        let list = LIST;
        let wire = [
            ("Name", "text_changed", "changed"),
            ("Class/Pick", "item_selected", "class"),
            ("Quality/Pick", "item_selected", "changed"),
            ("Theme/Pick", "item_selected", "theme"),
            ("Music/Slider", "value_changed", "music"),
            ("Sfx", "toggled", "changed"),
            ("Shake", "toggled", "changed"),
            ("Fps", "toggled", "changed"),
            ("Subtitles", "toggled", "changed"),
            ("Lang/En", "toggled", "changed"),
            ("Lang/Tr", "toggled", "changed"),
            ("Lang/De", "toggled", "changed"),
            ("Buttons/Save", "pressed", "save"),
            ("Buttons/Reset", "pressed", "reset"),
        ];
        for (path, signal, method) in wire {
            let id = ctx
                .get_node(&format!("{list}/{path}"))
                .unwrap_or_else(|| panic!("{path} exists"));
            ctx.connect(id, signal, method);
        }
        if let Some(slots) = ctx.get_node("Ui/Tabs/Saves/Slots") {
            ctx.connect(slots, "item_selected", "slot");
            ctx.connect(slots, "item_activated", "load_slot");
        }
        if let Some(tabs) = ctx.get_node("Ui/Tabs") {
            ctx.connect(tabs, "tab_changed", "tab");
        }
        // Two themes made in code and one read from a file.
        let ocean = ctx.tree.themes.add(dark_theme(
            0x0b1d2a, 0x14334a, 0x00a6a6, 0x1f4e6b, 0x7fdbda, 6.0,
        ));
        let candy = ctx.tree.themes.add(dark_theme(
            0x2a1b3d, 0x44318d, 0xe98074, 0x5a3f9e, 0xffb3c6, 14.0,
        ));
        let paper = match ctx.tree.load_theme(theme_file()) {
            Ok(id) => Some(id),
            Err(e) => {
                log::warn!("paper theme: {e}");
                None
            }
        };
        self.themes = vec![None, Some(ocean), Some(candy), paper];
        self.load(ctx);
        if let Some(name) = ctx.get_node(&format!("{list}/Name")) {
            ctx.tree.grab_focus(name);
        }
        self.status(ctx, "Wheel, drag or arrow keys to scroll");
    }

    fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
        // The music bar mirrors the slider; Esc quits unless typing.
        if let Some(v) = ctx
            .get_node(&format!("{LIST}/Music/Slider"))
            .and_then(|id| ctx.tree.slider_value(id))
            && let Some(bar) = ctx.get_node(&format!("{LIST}/Meter"))
        {
            ctx.tree.set_progress_value(bar, v * 100.0);
        }
        if ctx.input().is_action_just_pressed("ui_cancel") && !ctx.tree.is_editing_text() {
            ctx.tree.quit();
        }
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        match method {
            "save" => self.save(ctx),
            "theme" => {
                let i = args.first().and_then(Variant::as_int).unwrap_or(0).max(0) as usize;
                self.set_theme(ctx, i);
                self.dirty = true;
                self.status(ctx, &format!("Theme: {}", THEMES[i.min(THEMES.len() - 1)]));
                return;
            }
            "tab" => {
                let page = args.first().and_then(Variant::as_int).unwrap_or(0);
                let text = if page == 1 {
                    "Double-click a slot (or Enter) to load it"
                } else {
                    "Wheel, drag or arrow keys to scroll"
                };
                self.status(ctx, text);
                return;
            }
            "slot" | "load_slot" => {
                let i = args.first().and_then(Variant::as_int).unwrap_or(0) as usize;
                let slot = SLOTS[i.min(SLOTS.len() - 1)];
                let text = if slot.contains("(empty)") {
                    format!("{} is empty", &slot[..6])
                } else if method == "slot" {
                    format!("Selected {slot}")
                } else {
                    format!("Loading {slot}…")
                };
                self.status(ctx, &text);
                return;
            }
            "reset" => {
                // Defaults: write an empty file and load it back.
                let _ = ConfigFile::default().save(SAVE);
                self.load(ctx);
                self.status(ctx, "Back to the defaults");
            }
            "class" => {
                let i = args.first().and_then(Variant::as_int).unwrap_or(0);
                let text = ["A sturdy knight.", "A clever mage.", "A quick rogue."]
                    [i.clamp(0, 2) as usize];
                ctx.set_text(&format!("{LIST}/ClassHint"), text);
                self.dirty = true;
            }
            _ => self.dirty = true,
        }
        if self.dirty && method != "save" {
            self.status(ctx, "Unsaved changes");
        }
    }
}

fn main() {
    #[cfg(target_arch = "wasm32")]
    rge::embed_files!("examples/themes/paper.ron");
    let config = AppConfig::new("RGE UI")
        .with_size(W as u32, H as u32)
        .with_stretch(ContentScale::canvas_items(W, H));
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x141726);
        let root = tree.root();
        let list = Node::vbox("List").with_separation(10.0).with_children([
            heading("PlayerHead", "Player"),
            Node::line_edit("Name", "Your name", ROW).with_max_length(20),
            row(
                "Class",
                "Class",
                Node::option_button("Pick", ["Knight", "Mage", "Rogue"], vec2(200.0, 36.0)),
            ),
            hint("ClassHint", "A sturdy knight."),
            heading("AudioHead", "Audio"),
            row(
                "Music",
                "Music",
                Node::hslider("Slider", 0.0, 1.0, 0.7, 240.0).with_step(0.05),
            ),
            Node::progress_bar("Meter", 0.0, 100.0, 70.0, vec2(ROW.x, 18.0)),
            Node::check_button("Sfx", "Sound effects", ROW).with_button_pressed(true),
            heading("VideoHead", "Video"),
            row(
                "Theme",
                "Theme",
                Node::option_button("Pick", THEMES, vec2(200.0, 36.0)),
            ),
            row(
                "Quality",
                "Quality",
                Node::option_button("Pick", ["Low", "Medium", "High", "Ultra"], vec2(200.0, 36.0)),
            ),
            Node::check_box("Shake", "Screen shake", ROW).with_button_pressed(true),
            Node::check_box("Fps", "Show FPS", ROW),
            Node::check_box("Subtitles", "Subtitles", ROW),
            heading("LangHead", "Language"),
            Node::hbox("Lang").with_separation(8.0).with_children([
                Node::check_box("En", "English", vec2(130.0, 36.0))
                    .with_button_group("lang")
                    .with_button_pressed(true),
                Node::check_box("Tr", "Türkçe", vec2(130.0, 36.0)).with_button_group("lang"),
                Node::check_box("De", "Deutsch", vec2(130.0, 36.0)).with_button_group("lang"),
            ]),
            hint("About", "Everything here is a node, as in Godot. The list\nscrolls with the wheel, by dragging, or follows\nthe keyboard focus."),
            Node::hbox("Buttons").with_separation(12.0).with_children([
                Node::button("Save", "Save", vec2(200.0, 44.0))
                    .with_button_colors(
                        Color::hex(0x2a9d8f),
                        Color::hex(0x38b2a3),
                        Color::hex(0x1f776c),
                    )
                    .with_theme_type_variation("AccentButton"),
                Node::button("Reset", "Defaults", vec2(200.0, 44.0)),
            ]),
        ]);
        tree.add_child(
            root,
            Node::node("Settings")
                .with_script(Settings {
                    dirty: false,
                    themes: Vec::new(),
                })
                .with_child(
                    Node::canvas_layer("Ui", 1).with_children([
                        Node::label("Title", "Settings", 40.0, Color::WHITE)
                            .with_theme_type_variation("TitleLabel")
                            .with_align(HAlign::Center)
                            .with_anchor(vec2(0.5, 0.0))
                            .with_position(vec2(0.0, 24.0)),
                        // Each child is a page; the tabs are titled with their names.
                        Node::tab_container("Tabs", vec2(476.0, 470.0))
                            .with_anchor(vec2(0.5, 0.5))
                            .with_pivot(vec2(0.5, 0.5))
                            .with_position(vec2(0.0, 24.0))
                            .with_children([
                                // A vertical list: no horizontal scrolling, so the
                                // content is fitted to the width.
                                Node::scroll_container("Settings", vec2(460.0, 400.0))
                                    .with_scroll_modes(ScrollMode::Disabled, ScrollMode::Auto)
                                    .with_follow_focus(true)
                                    .with_child(list),
                                Node::vbox("Saves").with_separation(10.0).with_children([
                                    heading("SavesHead", "Save slots"),
                                    Node::item_list("Slots", SLOTS, vec2(460.0, 230.0)),
                                    hint("SavesHint", "Click to select, double-click or Enter to load.\nThe wheel scrolls the list."),
                                ]),
                            ]),
                        Node::label("Status", "", 18.0, Color::hex(0x9cff9c))
                            .with_theme_type_variation("StatusLabel")
                            .with_align(HAlign::Center)
                            .with_anchor(vec2(0.5, 1.0))
                            .with_position(vec2(0.0, -40.0)),
                    ]),
                ),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
