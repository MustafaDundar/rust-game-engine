//! Small helpers for controls that are placed by hand.

use rge::{Color, FontId, HAlign, Key, Node, NodeId, NodeKind, Rect2, SceneTree, Vec2};

/// The size of most texts. The theme says the same.
pub const FONT_SIZE: f32 = 14.0;
pub const FIELD: f32 = 25.0;

pub const PANEL: Color = Color::rgba(0.149, 0.165, 0.212, 1.0);
pub const BAR: Color = Color::rgba(0.122, 0.137, 0.176, 1.0);
pub const NOTHING: Color = Color::rgba(0.0, 0.0, 0.0, 0.0);
pub const ACCENT: Color = Color::rgba(0.5, 0.69, 1.0, 1.0);

/// A label with one of the styles of the theme.
pub fn label(name: &str, text: &str, style: &str) -> Node {
    let node = Node::label(name, text, FONT_SIZE, Color::WHITE);
    match style {
        "" => node,
        _ => node.with_theme_type_variation(style),
    }
}

pub fn button(name: &str, text: &str, style: &str) -> Node {
    let node = Node::button(name, text, Vec2::new(80.0, 28.0));
    match style {
        "" => node,
        _ => node.with_theme_type_variation(style),
    }
}

/// Puts a control somewhere. Texts are put into the middle of the height.
pub fn place(tree: &mut SceneTree, id: NodeId, rect: Rect2) {
    let mut at = rect.position;
    let size = rect.size.max(Vec2::ZERO);
    let text = match tree.node(id).map(|n| &n.kind) {
        Some(NodeKind::Label {
            text,
            font,
            font_size,
            align,
            ..
        }) => Some((text.clone(), *font, *font_size, *align)),
        _ => None,
    };
    if let Some((text, font, font_size, align)) = text {
        let measured = tree.measure_text(font, &text, font_size);
        at.y += ((size.y - measured.y) * 0.5).round();
        at.x += match align {
            HAlign::Left => 0.0,
            HAlign::Center => (size.x * 0.5).round(),
            HAlign::Right => size.x,
        };
    }
    let Some(node) = tree.node_mut(id) else {
        return;
    };
    node.transform.position = at;
    match &mut node.kind {
        NodeKind::ColorRect { size: s, .. } | NodeKind::Sprite2D { size: s, .. } => *s = size,
        NodeKind::Button(b) => b.size = size,
        NodeKind::LineEdit(e) => e.size = size,
        NodeKind::TextEdit(e) => e.size = size,
        NodeKind::OptionButton(o) => o.size = size,
        NodeKind::ItemList(l) => l.size = size,
        NodeKind::Tree(t) => t.size = size,
        NodeKind::Container(c) => c.min_size = size,
        _ => {}
    }
}

/// Lets a sprite start at its position instead of being around it.
pub fn from_corner(tree: &mut SceneTree, id: NodeId) {
    if let Some(NodeKind::Sprite2D { centered, .. }) = tree.node_mut(id).map(|n| &mut n.kind) {
        *centered = false;
    }
}

pub const SHIFT: [Key; 2] = [Key::LeftShift, Key::RightShift];
pub const ALT: [Key; 2] = [Key::LeftAlt, Key::RightAlt];
pub const CTRL: [Key; 2] = [Key::LeftCtrl, Key::RightCtrl];

/// Whether one of two keys is held, or was for a part of this frame: with few
/// frames a second a whole shortcut fits into one.
pub fn held(input: &rge::Input, keys: [Key; 2]) -> bool {
    keys.iter().any(|&k| {
        input.is_key_pressed(k) || input.is_key_just_pressed(k) || input.is_key_just_released(k)
    })
}

pub fn show(tree: &mut SceneTree, id: NodeId, visible: bool) {
    if let Some(node) = tree.node_mut(id) {
        node.visible = visible;
    }
}

/// Changes the text of a label or button.
pub fn set_text(tree: &mut SceneTree, id: NodeId, new: &str) {
    match tree.node_mut(id).map(|n| &mut n.kind) {
        Some(NodeKind::Label { text, .. }) if text != new => new.clone_into(text),
        Some(NodeKind::Button(b)) if b.text != new => new.clone_into(&mut b.text),
        _ => {}
    }
}

pub fn set_color(tree: &mut SceneTree, id: NodeId, new: Color) {
    if let Some(NodeKind::ColorRect { color, .. }) = tree.node_mut(id).map(|n| &mut n.kind) {
        *color = new;
    }
}

/// Another style of the theme for a control. `""` is the plain one.
pub fn set_style(tree: &mut SceneTree, id: NodeId, style: &str) {
    if tree.node_theme(id).map_or("", |t| &t.type_variation) != style {
        tree.set_theme_type_variation(id, style);
    }
}

/// Turns a button off, which dims it, or on again with its own style.
pub fn set_disabled(tree: &mut SceneTree, id: NodeId, disabled: bool, style: &str) {
    if let Some(NodeKind::Button(b)) = tree.node_mut(id).map(|n| &mut n.kind) {
        b.disabled = disabled;
    }
    set_style(tree, id, if disabled { "OffButton" } else { style });
}

pub fn text_width(tree: &mut SceneTree, text: &str) -> f32 {
    tree.measure_text(FontId::DEFAULT, text, FONT_SIZE).x
}

/// The start of a text that is as wide as there is room.
pub fn fit(tree: &mut SceneTree, text: &str, size: f32, width: f32) -> String {
    let mut wide = |t: &str| tree.measure_text(FontId::DEFAULT, t, size).x > width;
    if !wide(text) {
        return text.to_owned();
    }
    let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    // The longest start that fits.
    let n = ends.partition_point(|&end| !wide(&format!("{}…", &text[..end])));
    format!("{}…", text[..ends[n.saturating_sub(1)]].trim_end())
}

/// The same for paths, whose end says more.
pub fn fit_end(tree: &mut SceneTree, text: &str, size: f32, width: f32) -> String {
    let mut wide = |t: &str| tree.measure_text(FontId::DEFAULT, t, size).x > width;
    if !wide(text) {
        return text.to_owned();
    }
    let starts: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let n = starts.partition_point(|&start| wide(&format!("…{}", &text[start..])));
    format!("…{}", &text[starts.get(n).copied().unwrap_or(text.len())..])
}

/// Divides a text into lines that are as wide as there is room.
pub fn wrap(tree: &mut SceneTree, text: &str, width: f32) -> String {
    let mut out: Vec<String> = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split(' ') {
            let longer = match line.is_empty() {
                true => word.to_owned(),
                false => format!("{line} {word}"),
            };
            if text_width(tree, &longer) <= width {
                line = longer;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            // A word that is too long, such as a path.
            for c in word.chars() {
                line.push(c);
                if text_width(tree, &line) > width && line.chars().count() > 1 {
                    line.pop();
                    out.push(std::mem::replace(&mut line, c.to_string()));
                }
            }
        }
        out.push(line);
    }
    out.join("\n")
}

/// Height of the lines of a text.
pub fn text_height(tree: &mut SceneTree, text: &str) -> f32 {
    tree.measure_text(FontId::DEFAULT, text, FONT_SIZE).y.ceil()
}
