//! RichTextLabel: BBCode, wrapping, visible characters, effects and links.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{DrawShape, TextureId};

type Log = Rc<RefCell<Vec<String>>>;

struct Recorder(Log);

impl Script for Recorder {
    fn on_signal(&mut self, _ctx: &mut Ctx, method: &str, args: &[Variant]) {
        let arg = args.first().and_then(Variant::as_str).unwrap_or("");
        self.0.borrow_mut().push(format!("{method}({arg})"));
    }
}

fn frame(tree: &mut SceneTree) {
    tree.process_step(1.0 / 60.0);
    tree.input.end_frame();
}

/// A label in a canvas layer at (10, 10); returns the tree, the label and a signal log.
fn label(bbcode: &str, size: Vec2) -> (SceneTree, NodeId, Log) {
    let log: Log = Rc::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let ui = tree.add_child(
        root,
        Node::canvas_layer("UI", 1)
            .with_script(Recorder(log.clone()))
            .with_child(Node::rich_text("Text", bbcode, size).with_position(vec2(10.0, 10.0))),
    );
    tree.flush_ready();
    let text = tree.get_node_from(ui, "Text").unwrap();
    for s in ["meta_clicked", "meta_hover_started", "meta_hover_ended"] {
        tree.connect(text, s, ui, s);
    }
    frame(&mut tree);
    (tree, text, log)
}

/// Glyph quads drawn (from the font atlas, not white rects).
fn glyphs(tree: &mut SceneTree) -> usize {
    tree.draw_list()
        .items
        .iter()
        .filter(|i| i.texture != TextureId::WHITE && i.shape == DrawShape::Rect)
        .count()
}

#[test]
fn bbcode_text_counts_and_typewriter() {
    let (mut tree, text, _) = label("[b]Hi[/b] [color=red]there[/color]", vec2(300.0, 60.0));
    let l = tree.rich_text(text).unwrap();
    assert_eq!(l.parsed_text(), "Hi there");
    assert_eq!(l.total_character_count(), 8);
    // Bold glyphs are drawn twice: 2 * 2 + 5.
    assert_eq!(glyphs(&mut tree), 9);

    // A typewriter: tween visible_ratio from 0 to 1.
    tree.rich_text_mut(text).unwrap().set_visible_ratio(0.0);
    assert_eq!(glyphs(&mut tree), 0);
    tree.create_tween(text)
        .tween_property(text, "visible_ratio", 1.0f32, 1.0);
    for _ in 0..30 {
        frame(&mut tree);
    }
    let l = tree.rich_text(text).unwrap();
    assert_eq!(l.visible_characters(), 4, "half way: 'Hi t'");
    assert_eq!(glyphs(&mut tree), 2 * 2 + 1, "space has no glyph");
    for _ in 0..40 {
        frame(&mut tree);
    }
    assert!(tree.rich_text(text).unwrap().is_fully_visible());
}

#[test]
fn wraps_words_and_fits_content() {
    let words = "one two three four five six seven eight nine ten";
    let (mut tree, text, _) = label(words, vec2(90.0, 30.0));
    tree.rich_text_mut(text).unwrap().fit_content = true;
    frame(&mut tree);
    tree.draw_list();
    let one_line = tree.fonts.line_height(rge_core::FontId::DEFAULT, 16.0);
    let height = tree.rich_text(text).unwrap().content_height();
    assert!(
        height >= one_line * 4.0,
        "wrapped into several lines: {height}"
    );
    // Every glyph stays inside the 90 px width.
    let list = tree.draw_list();
    for g in list.items.iter().filter(|i| i.texture != TextureId::WHITE) {
        let right = g.transform.translation.x + g.transform.matrix2.x_axis.x;
        assert!(right <= 10.0 + 90.0 + 0.5, "glyph ends at {right}");
    }
}

#[test]
fn outlines_lines_and_effects_draw() {
    let (mut tree, _, _) = label("[outline_size=2]A[/outline_size]", vec2(200.0, 40.0));
    assert_eq!(glyphs(&mut tree), 9, "8 outline copies and the glyph");

    let (mut tree, _, _) = label("[u]ab[/u]", vec2(200.0, 40.0));
    let white = |tree: &mut SceneTree| {
        tree.draw_list()
            .items
            .iter()
            .filter(|i| i.texture == TextureId::WHITE)
            .count()
    };
    assert_eq!(white(&mut tree), 2, "an underline under each character");

    // A wave moves glyphs over time.
    let (mut tree, _, _) = label("[wave amp=40 freq=10]wave[/wave]", vec2(200.0, 40.0));
    let ys = |tree: &mut SceneTree| -> Vec<f32> {
        tree.draw_list()
            .items
            .iter()
            .map(|i| i.transform.translation.y)
            .collect()
    };
    let before = ys(&mut tree);
    for _ in 0..5 {
        frame(&mut tree);
    }
    assert_ne!(before, ys(&mut tree));
}

#[test]
fn url_links_hover_and_click() {
    let (mut tree, text, log) = label("Visit [url=shop]the shop[/url]!", vec2(300.0, 40.0));
    tree.draw_list();
    let links = tree.rich_text(text).unwrap().links().to_vec();
    assert_eq!(links.len(), 8, "one area per character of 'the shop'");
    let (a, b, _) = links[0].clone();
    let at = vec2(10.0, 10.0) + (a + b) * 0.5;
    tree.input.set_mouse_position(at);
    frame(&mut tree);
    tree.input.press(MouseButton::Left);
    frame(&mut tree);
    tree.input.release(MouseButton::Left);
    tree.input.set_mouse_position(vec2(5.0, 300.0));
    frame(&mut tree);
    assert_eq!(
        *log.borrow(),
        [
            "meta_hover_started(shop)",
            "meta_clicked(shop)",
            "meta_hover_ended(shop)"
        ]
    );
}

#[cfg(feature = "scene")]
#[test]
fn rich_text_in_scene_files() {
    use rge_core::PackedScene;
    let text = r#"(
        name: "Box", type: "RichTextLabel", size: (240, 80), bbcode_enabled: true,
        text: "[center]Hello [wave]world[/wave][/center]", font_size: 20, fit_content: true,
        visible_characters: 3,
    )"#;
    let scene = PackedScene::parse(text, ".").unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let id = tree.add_child(root, node);
    let l = tree.rich_text(id).unwrap();
    assert_eq!(l.parsed_text(), "Hello world");
    assert_eq!(
        (l.font_size, l.fit_content, l.visible_characters()),
        (20.0, true, 3)
    );
    let saved = PackedScene::pack(&tree, id, ".").unwrap().to_ron().unwrap();
    for needle in [
        "type: \"RichTextLabel\"",
        "bbcode_enabled: true",
        "visible_characters: 3",
        "[wave]world",
    ] {
        assert!(saved.contains(needle), "missing {needle} in {saved}");
    }
    // Without bbcode_enabled (Godot's default) tags stay as text.
    let scene = PackedScene::parse(
        r#"(name: "T", type: "RichTextLabel", text: "[b]x[/b]")"#,
        ".",
    )
    .unwrap();
    let node = scene.instantiate(&mut tree).unwrap();
    let id = tree.add_child(root, node);
    assert_eq!(tree.rich_text(id).unwrap().parsed_text(), "[b]x[/b]");
}
