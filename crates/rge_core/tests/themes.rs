//! Themes: inheritance, variations, overrides, restoring, style boxes and files.

use rge_core::prelude::*;
use rge_core::{DrawShape, StyleBox, Theme, ThemeDataType};

fn button(tree: &SceneTree, id: NodeId) -> rge_core::Button {
    match &tree.node(id).unwrap().kind {
        NodeKind::Button(b) => (**b).clone(),
        other => panic!("not a button: {other:?}"),
    }
}

fn label_color(tree: &SceneTree, id: NodeId) -> Color {
    match &tree.node(id).unwrap().kind {
        NodeKind::Label { color, .. } => *color,
        _ => panic!(),
    }
}

fn ocean() -> Theme {
    let mut t = Theme::new();
    t.set_color("font_color", "Button", Color::hex(0xe9c46a));
    t.set_stylebox(
        "normal",
        "Button",
        StyleBox::flat(Color::hex(0x264653)).with_corner_radius(8.0),
    );
    t.set_stylebox("hover", "Button", StyleBox::flat(Color::hex(0x2a9d8f)));
    t.set_color("font_color", "Label", Color::hex(0xa8dadc));
    t.set_default_font_size(21.0);
    t
}

#[test]
fn closest_theme_wins_then_default_theme() {
    let mut tree = SceneTree::new();
    let blue = tree.themes.add(ocean());
    let mut red = Theme::new();
    red.set_color("font_color", "Button", Color::hex(0xff0000));
    let red = tree.themes.add(red);
    let mut plain = Theme::new();
    plain.set_color("font_color", "Label", Color::hex(0x00ff00));
    let plain = tree.themes.add(plain);
    tree.set_default_theme(Some(plain));
    let root = tree.root();
    let menu = tree.add_child(
        root,
        Node::vbox("Menu").with_theme(blue).with_children([
            Node::button("A", "A", vec2(100.0, 30.0)),
            Node::label("Note", "hi", 16.0, Color::WHITE),
            Node::vbox("Inner").with_theme(red).with_child(Node::button(
                "B",
                "B",
                vec2(100.0, 30.0),
            )),
        ]),
    );
    let outside = tree.add_child(root, Node::label("Outside", "x", 16.0, Color::WHITE));
    tree.update_themes();
    let a = tree.get_node_from(menu, "A").unwrap();
    let b = tree.get_node_from(menu, "Inner/B").unwrap();
    let note = tree.get_node_from(menu, "Note").unwrap();
    assert_eq!(button(&tree, a).text_color, Color::hex(0xe9c46a));
    assert_eq!(button(&tree, a).color, Color::hex(0x264653));
    assert_eq!(button(&tree, a).hover_color, Color::hex(0x2a9d8f));
    assert_eq!(button(&tree, a).font_size, 21.0);
    // The inner theme's color, the outer theme's items it lacks.
    assert_eq!(button(&tree, b).text_color, Color::hex(0xff0000));
    assert_eq!(button(&tree, b).color, Color::hex(0x264653));
    assert_eq!(label_color(&tree, note), Color::hex(0xa8dadc));
    // No owner above: the default (project) theme.
    assert_eq!(label_color(&tree, outside), Color::hex(0x00ff00));
}

#[test]
fn variations_overrides_and_base_types() {
    let mut tree = SceneTree::new();
    let mut theme = ocean();
    theme.set_type_variation("Danger", "Button");
    theme.set_stylebox("normal", "Danger", StyleBox::flat(Color::hex(0xe63946)));
    let id = tree.themes.add(theme);
    let root = tree.root();
    let menu = tree.add_child(
        root,
        Node::vbox("Menu").with_theme(id).with_children([
            Node::button("Quit", "Quit", vec2(100.0, 30.0)).with_theme_type_variation("Danger"),
            Node::button("Odd", "Odd", vec2(100.0, 30.0))
                .with_theme_override("font_color", Color::hex(0x123456))
                .with_theme_font_size_override("font_size", 30.0),
            Node::check_box("Check", "Check", vec2(100.0, 30.0)),
        ]),
    );
    tree.update_themes();
    let quit = tree.get_node_from(menu, "Quit").unwrap();
    let odd = tree.get_node_from(menu, "Odd").unwrap();
    let check = tree.get_node_from(menu, "Check").unwrap();
    assert_eq!(button(&tree, quit).color, Color::hex(0xe63946));
    // The variation falls back to Button for what it lacks.
    assert_eq!(button(&tree, quit).text_color, Color::hex(0xe9c46a));
    assert_eq!(button(&tree, odd).text_color, Color::hex(0x123456));
    assert_eq!(button(&tree, odd).font_size, 30.0);
    // A CheckBox uses Button items.
    assert_eq!(button(&tree, check).text_color, Color::hex(0xe9c46a));

    // Removing the override gives the theme's value back.
    tree.remove_theme_override(odd, "font_color", ThemeDataType::Color);
    tree.update_themes();
    assert_eq!(button(&tree, odd).text_color, Color::hex(0xe9c46a));
}

#[test]
fn editing_and_removing_themes() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let id = tree.themes.add(ocean());
    let menu = tree.add_child(root, Node::vbox("Menu").with_theme(id));
    let before = Node::button("A", "A", vec2(100.0, 30.0));
    let a = tree.add_child(menu, before);
    let original = button(&tree, a);
    tree.process_step(0.0);
    assert_eq!(button(&tree, a).color, Color::hex(0x264653));

    // Editing the theme updates its users at the next frame.
    tree.themes
        .get_mut(id)
        .unwrap()
        .set_color("font_color", "Button", Color::hex(0xffffff));
    tree.process_step(0.0);
    assert_eq!(button(&tree, a).text_color, Color::hex(0xffffff));

    // A node added later is themed too.
    let late = tree.add_child(menu, Node::button("Late", "Late", vec2(100.0, 30.0)));
    tree.process_step(0.0);
    assert_eq!(button(&tree, late).color, Color::hex(0x264653));

    // Without the theme, the button looks as it did.
    tree.set_theme(menu, None);
    tree.process_step(0.0);
    let restored = button(&tree, a);
    assert_eq!(restored.color, original.color);
    assert_eq!(restored.text_color, original.text_color);
    assert_eq!(restored.font_size, original.font_size);
    assert!(restored.stylebox.is_plain());
}

#[test]
fn panels_take_margins_and_constants() {
    let mut tree = SceneTree::new();
    let mut theme = Theme::new();
    theme.set_stylebox(
        "panel",
        "PanelContainer",
        StyleBox::flat(Color::hex(0x1d3557))
            .with_corner_radius(12.0)
            .with_border(2.0, Color::WHITE)
            .with_content_margins(10.0, 12.0, 14.0, 16.0),
    );
    theme.set_constant("separation", "VBoxContainer", 20.0);
    let id = tree.themes.add(theme);
    let root = tree.root();
    let panel = tree.add_child(
        root,
        Node::panel("Panel")
            .with_theme(id)
            .with_child(Node::vbox("List").with_children([
                Node::button("A", "A", vec2(100.0, 30.0)),
                Node::button("B", "B", vec2(100.0, 30.0)),
            ])),
    );
    tree.process_step(0.0);
    let NodeKind::Container(c) = &tree.node(panel).unwrap().kind else {
        panic!()
    };
    assert_eq!(c.margins, [10.0, 12.0, 14.0, 16.0]);
    assert_eq!(c.color, Some(Color::hex(0x1d3557)));
    let list = tree.get_node_from(panel, "List").unwrap();
    let NodeKind::Container(l) = &tree.node(list).unwrap().kind else {
        panic!()
    };
    assert_eq!(l.separation, 20.0);
    // Rounded and bordered: drawn as a rounded fill and a ring.
    let draw = tree.draw_list();
    let shapes: Vec<DrawShape> = draw.items.iter().map(|i| i.shape).collect();
    assert!(shapes.contains(&DrawShape::RoundRect), "{shapes:?}");
    assert!(shapes.contains(&DrawShape::RoundRing), "{shapes:?}");
}

#[cfg(feature = "scene")]
#[test]
fn theme_files_and_scene_overrides() {
    use rge_core::{PackedScene, ThemeValue};
    let dir = std::env::temp_dir().join(format!("rge-theme-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("theme.ron"),
        r##"(
    default_font_size: 19,
    variations: {"Header": "Label"},
    types: {
        "Button": (
            colors: {"font_color": "#e9c46a"},
            styleboxes: {"normal": (bg_color: "#264653", corner_radius: 9, shadow_size: 4, shadow_offset: (0, 2))},
        ),
        "Header": (colors: {"font_color": "#ffd166"}, font_sizes: {"font_size": 30}),
    },
)"##,
    )
    .unwrap();
    let scene = PackedScene::parse(
        r##"(
    name: "Menu",
    type: "VBoxContainer",
    theme: "theme.ron",
    children: [
        (name: "Title", type: "Label", text: "Hi", theme_type_variation: "Header"),
        (name: "Play", type: "Button", text: "Play", size: (120, 40)),
        (name: "Quit", type: "Button", text: "Quit", size: (120, 40),
         theme_overrides: {"font_color": "#ff0000", "font_size": 24, "normal": (bg_color: "#e63946", corner_radius: 4)}),
    ],
)"##,
        &dir,
    )
    .unwrap();
    assert!(scene.dependencies().contains(&dir.join("theme.ron")));
    let mut tree = SceneTree::new();
    let root = tree.root();
    let menu = tree.instantiate_scene(root, &scene).unwrap();
    tree.update_themes();
    let title = tree.get_node_from(menu, "Title").unwrap();
    let play = tree.get_node_from(menu, "Play").unwrap();
    let quit = tree.get_node_from(menu, "Quit").unwrap();
    assert_eq!(label_color(&tree, title), Color::hex(0xffd166));
    let NodeKind::Label { font_size, .. } = &tree.node(title).unwrap().kind else {
        panic!()
    };
    assert_eq!(*font_size, 30.0);
    let p = button(&tree, play);
    assert_eq!(p.font_size, 19.0);
    assert_eq!(p.stylebox.corner_radius, 9.0);
    assert_eq!(p.stylebox.shadow_size, 4.0);
    let q = button(&tree, quit);
    assert_eq!(q.text_color, Color::hex(0xff0000));
    assert_eq!(q.font_size, 24.0);
    assert_eq!(q.color, Color::hex(0xe63946));
    // Saved back with the theme file and the overrides.
    let saved = PackedScene::pack(&tree, menu, &dir).unwrap();
    assert_eq!(saved.root.theme.as_deref(), Some("theme.ron"));
    let again = PackedScene::parse(&saved.to_ron().unwrap(), &dir).unwrap();
    assert_eq!(again.root.children[2].theme_overrides.len(), 3);
    assert_eq!(
        again.root.children[0].theme_type_variation.as_deref(),
        Some("Header")
    );
    // Loading the file again updates the theme in place.
    let id = tree.load_theme(dir.join("theme.ron")).unwrap();
    assert_eq!(tree.themes.len(), 1);
    assert!(matches!(
        tree.themes.get(id).unwrap().get_item(ThemeDataType::FontSize, "font_size", "Header"),
        Some(ThemeValue::FontSize(s)) if *s == 30.0
    ));
    let _ = std::fs::remove_dir_all(&dir);
}
