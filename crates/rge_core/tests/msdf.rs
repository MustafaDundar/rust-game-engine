//! MSDF fonts: how good the generated distance fields are, and every text
//! path drawing with them.

use rge_core::prelude::*;
use rge_core::{DrawItem, DrawShape, MSDF_PIXEL_RANGE, MSDF_SIZE, StyleBox, TextureId, Theme};

const FONT: &[u8] = include_bytes!("../assets/fonts/FiraSans-Regular.ttf");
const ATLAS: f32 = 1024.0;

/// Latin, Turkish, Greek and Cyrillic letters, digits and punctuation.
const TEXT: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz\
    ĞŞİIÖÜÇğşıiöüç0123456789.,:;!?'\"()[]{}<>+-*/=#%&@€\
    ΑΒΓΔΕΖΗΘΛΞΠΣΦΨΩαβγδεζηθλμξπρσφψω\
    АБВГДЕЖЗИЙКЛМНПФЦЧШЩЪЫЬЭЮЯабвгдежзийклмптфцчшщъыьэюя";

/// The atlas texture the renderer would get, sampled like the GPU does.
struct Atlas(Vec<u8>);

impl Atlas {
    /// Red, green, blue and the plain distance at `uv`.
    fn sample(&self, uv: Vec2) -> [f32; 4] {
        let p = uv * ATLAS - 0.5;
        let (x0, y0) = (p.x.floor(), p.y.floor());
        let (fx, fy) = (p.x - x0, p.y - y0);
        let mut out = [0.0; 4];
        for (dx, dy, w) in [
            (0, 0, (1.0 - fx) * (1.0 - fy)),
            (1, 0, fx * (1.0 - fy)),
            (0, 1, (1.0 - fx) * fy),
            (1, 1, fx * fy),
        ] {
            let i = ((y0 as usize + dy) * ATLAS as usize + x0 as usize + dx) * 4;
            for (c, v) in out.iter_mut().enumerate() {
                *v += f32::from(self.0[i + c]) / 255.0 * w;
            }
        }
        out
    }
}

/// A tree with an MSDF font, and its atlas filled with `TEXT`.
fn fields() -> (SceneTree, FontId, Atlas) {
    let mut tree = SceneTree::new();
    let font = tree.fonts.msdf(FontId::DEFAULT);
    let root = tree.root();
    tree.add_child(
        root,
        Node::label("All", TEXT, 20.0, Color::WHITE).with_font(font),
    );
    let list = tree.draw_list();
    let texture = list.items[0].texture;
    let upload = tree
        .textures
        .take_pending()
        .into_iter()
        .find(|u| u.id == texture)
        .expect("the atlas is uploaded");
    assert!(upload.linear, "distances are not sRGB colors");
    assert!(!upload.pixelated, "and need filtering");
    assert_eq!(upload.width, ATLAS as u32);
    (tree, font, Atlas(upload.rgba))
}

/// How a glyph looks at `size` pixels: fontdue's coverage of each pixel, and
/// what the shader makes of the field there (with the median, and with the
/// plain distance).
struct Compared {
    width: usize,
    height: usize,
    want: Vec<f32>,
    msdf: Vec<f32>,
    plain: Vec<f32>,
}

fn compare(
    tree: &mut SceneTree,
    font: FontId,
    atlas: &Atlas,
    reference: &fontdue::Font,
    ch: char,
    size: f32,
) -> Compared {
    let placed = tree.fonts.layout(font, &ch.to_string(), size, HAlign::Left);
    let g = placed[0];
    let baseline = tree.fonts.ascent(font, size);
    let (m, coverage) = reference.rasterize(ch, size);
    let range = (MSDF_PIXEL_RANGE * size / MSDF_SIZE).max(1.0);
    let mut out = Compared {
        width: m.width,
        height: m.height,
        want: coverage.iter().map(|c| f32::from(*c) / 255.0).collect(),
        msdf: Vec::new(),
        plain: Vec::new(),
    };
    for y in 0..m.height {
        for x in 0..m.width {
            let pixel = Vec2::new(
                m.xmin as f32 + x as f32 + 0.5,
                baseline - (m.ymin as f32 + m.height as f32) + y as f32 + 0.5,
            );
            let t = (pixel - g.position) / g.size;
            let uv = vec2(g.uv[0], g.uv[1]) + t * vec2(g.uv[2] - g.uv[0], g.uv[3] - g.uv[1]);
            let [r, green, b, a] = atlas.sample(uv);
            let median = r.min(green).max(r.max(green).min(b));
            let cover = |d: f32| (range * (d - 0.5) + 0.5).clamp(0.0, 1.0);
            out.msdf.push(cover(median));
            out.plain.push(cover(a));
        }
    }
    out
}

/// fontdue cuts curves for the size it is told; the default is too coarse to
/// compare with at large sizes.
fn reference() -> fontdue::Font {
    let settings = fontdue::FontSettings {
        scale: 600.0,
        ..Default::default()
    };
    fontdue::Font::from_bytes(FONT, settings).unwrap()
}

#[test]
fn fields_give_the_same_pixels_as_rasterized_glyphs() {
    let (mut tree, font, atlas) = fields();
    let reference = reference();
    // Mean difference over all pixels, and the largest for one pixel.
    for (size, mean, worst) in [
        (12.0, 0.03, 0.45),
        (16.0, 0.02, 0.45),
        (24.0, 0.012, 0.45),
        (48.0, 0.006, 0.45),
        (96.0, 0.004, 0.6),
        (8.0 * MSDF_SIZE, 0.0025, 1.0),
    ] {
        let (mut sum, mut count) = (0.0, 0);
        for ch in TEXT.chars() {
            let c = compare(&mut tree, font, &atlas, &reference, ch, size);
            let mut far = 0;
            for (i, (want, got)) in c.want.iter().zip(&c.msdf).enumerate() {
                let off = (want - got).abs();
                assert!(off <= worst, "'{ch}' at {size}: {got} instead of {want}");
                sum += off;
                count += 1;
                if off < 0.5 {
                    continue;
                }
                // Enlarged, a pixel on the outline may be on its other side,
                // but only within a texel of the field.
                far += 1;
                let reach = (size / MSDF_SIZE).ceil() as i32;
                let (x, y) = ((i % c.width) as i32, (i / c.width) as i32);
                let near = (-reach..=reach).any(|dy| {
                    (-reach..=reach).any(|dx| {
                        let (x, y) = (x + dx, y + dy);
                        let inside = x >= 0 && y >= 0 && x < c.width as i32 && y < c.height as i32;
                        let want = if inside {
                            c.want[y as usize * c.width + x as usize]
                        } else {
                            0.0
                        };
                        (want - got).abs() < 0.5
                    })
                });
                assert!(near, "'{ch}' at {size}: a speck at {x}, {y}");
            }
            assert!(
                far as f32 <= 0.001 * c.want.len() as f32 + 1.0,
                "'{ch}' at {size}: {far} pixels are off"
            );
        }
        let got = sum / count as f32;
        println!("size {size}: mean difference {got:.4}");
        assert!(got < mean, "size {size}: mean difference {got}");
    }
}

#[test]
fn corners_stay_sharp() {
    let (mut tree, font, atlas) = fields();
    let reference = reference();
    for ch in ['L', 'E', 'H', 'T', 'İ', 'Γ', 'Ш', '4'] {
        let c = compare(&mut tree, font, &atlas, &reference, ch, 8.0 * MSDF_SIZE);
        // Pixels on the wrong side of the outline: with one channel, every
        // corner is rounded off by about a texel, 8 pixels here.
        let wrong = |got: &[f32]| {
            c.want
                .iter()
                .zip(got)
                .filter(|(w, g)| (*w - *g).abs() > 0.5)
                .count()
        };
        let (msdf, plain) = (wrong(&c.msdf), wrong(&c.plain));
        assert!(plain > 40, "'{ch}': {plain}");
        assert!(msdf * 10 <= plain, "'{ch}': {msdf} and {plain}");
    }
    // The bottom left corner of L is filled right to the tip.
    let c = compare(&mut tree, font, &atlas, &reference, 'L', 8.0 * MSDF_SIZE);
    let corner = (c.height - 2) * c.width + 1;
    let (msdf, plain) = (c.msdf[corner], c.plain[corner]);
    assert!(msdf > 0.9 && plain < 0.1, "{msdf} {plain}");
}

#[test]
fn variants_are_cached() {
    let mut tree = SceneTree::new();
    let msdf = tree.fonts.msdf(FontId::DEFAULT);
    assert_ne!(msdf, FontId::DEFAULT);
    assert_eq!(tree.fonts.msdf(FontId::DEFAULT), msdf);
    assert_eq!(tree.fonts.msdf(msdf), msdf, "it is its own variant");
    assert!(tree.fonts.is_msdf(msdf) && !tree.fonts.is_msdf(FontId::DEFAULT));
    let other = tree.fonts.load_bytes(FONT).unwrap();
    let other_msdf = tree.fonts.msdf(other);
    assert!(![msdf, other, FontId::DEFAULT].contains(&other_msdf));
    assert!(!tree.fonts.is_msdf(FontId(999)));

    // One field serves every size, zoom and use of a glyph.
    let root = tree.root();
    let label = tree.add_child(
        root,
        Node::label("L", "Abc", 20.0, Color::WHITE).with_font(msdf),
    );
    let first = tree.draw_list();
    let uploads = tree.textures.take_pending();
    assert!(uploads.iter().any(|u| u.linear));
    tree.set_content_scale(Default::default());
    if let NodeKind::Label { font_size, .. } = &mut tree.node_mut(label).unwrap().kind {
        *font_size = 173.5;
    }
    let second = tree.draw_list();
    assert!(tree.textures.take_pending().is_empty(), "nothing new");
    for (a, b) in first.items.iter().zip(&second.items) {
        assert_eq!((a.texture, a.uv), (b.texture, b.uv));
    }
}

#[test]
fn measures_like_the_normal_font() {
    let mut tree = SceneTree::new();
    let normal = FontId::DEFAULT;
    let msdf = tree.fonts.msdf(normal);
    for size in [11.0, 16.0, 24.0, 60.0] {
        for text in ["Hello", "AVATAR To. We, Ty", "İğdır\nşöyle", "", " a "] {
            let a = tree.measure_text(normal, text, size);
            let b = tree.measure_text(msdf, text, size);
            assert!((a - b).abs().max_element() < 0.01, "{text}: {a} {b}");

            // The layout ends where measuring says, kerning included.
            let n = tree.fonts.layout(normal, text, size, HAlign::Center);
            let m = tree.fonts.layout(msdf, text, size, HAlign::Center);
            assert_eq!(n.len(), m.len());
            for (n, m) in n.iter().zip(&m) {
                let (a, b) = (n.position + n.size * 0.5, m.position + m.size * 0.5);
                assert!((a - b).abs().max_element() < 1.6, "{text}: {a} {b}");
            }
        }
        for (a, b) in [('A', 'V'), ('T', 'o'), ('x', 'x')] {
            let want = tree.fonts.kerning(normal, a, b, size);
            assert!((want - tree.fonts.kerning(msdf, a, b, size)).abs() < 1e-3);
            let word = tree.measure_text(msdf, &format!("{a}{b}"), size).x;
            let each: f32 = [a, b]
                .iter()
                .map(|c| tree.fonts.char_glyph(msdf, *c, size, 1.0).0)
                .sum();
            assert!((word - each - want).abs() < 1e-3);
        }
    }
    // Neither the window's scale nor whole pixels matter to distance fields.
    let one = tree.fonts.layout(msdf, "Ag", 20.0, HAlign::Left);
    let three = tree
        .fonts
        .layout_scaled(msdf, "Ag", 20.0, HAlign::Left, 3.0);
    assert_eq!(one, three);
    let near = tree.fonts.layout(msdf, "Ag", 20.4, HAlign::Left);
    assert!(near[1].position.x > one[1].position.x);
    assert!(one.iter().any(|g| g.position.x.fract() != 0.0));
}

fn msdf_items(tree: &mut SceneTree) -> Vec<DrawItem> {
    let items = tree.draw_list().items;
    items
        .into_iter()
        .filter(|i| i.shape == DrawShape::Msdf)
        .collect()
}

#[test]
fn every_text_path_draws_with_fields() {
    let mut tree = SceneTree::new();
    let msdf = tree.fonts.msdf(FontId::DEFAULT);
    let root = tree.root();

    // A label in the world next to one with the normal font.
    tree.add_child(root, Node::label("A", "Hi!", 20.0, Color::WHITE));
    let world = tree.add_child(
        root,
        Node::label("B", "Hi!", 20.0, Color::WHITE).with_font(msdf),
    );
    let list = tree.draw_list();
    let shapes: Vec<DrawShape> = list.items.iter().map(|i| i.shape).collect();
    assert_eq!(
        shapes,
        [[DrawShape::Rect; 3], [DrawShape::Msdf; 3]].concat()
    );
    assert_ne!(list.items[0].texture, list.items[3].texture);
    assert_ne!(list.items[3].texture, TextureId::WHITE);
    tree.queue_free(world);
    tree.process_step(1.0 / 60.0);

    // Rich text: effects, a bold copy, an outline, a lean.
    let text = "[wave]a[/wave][b]b[/b][outline_size=2]c[/outline_size][i]d[/i] [u]e[/u]";
    let label = Node::rich_text("R", text, vec2(300.0, 60.0)).with_font(msdf);
    let id = tree.add_child(root, label);
    let items = msdf_items(&mut tree);
    assert_eq!(items.len(), 1 + 2 + 1 + 1 + 1);
    assert!(items.iter().any(|i| i.transform.matrix2.y_axis.x < -1.0));
    let content = tree.rich_text(id).unwrap().content_height();
    let line = tree.fonts.line_height(FontId::DEFAULT, 16.0);
    assert!((content - line).abs() < 0.01);
    tree.queue_free(id);

    // Widgets.
    let size = vec2(100.0, 40.0);
    let button = tree.add_child(root, Node::button("P", "Play", size).with_font(msdf));
    let edit = tree.add_child(root, Node::line_edit("E", "edit", size).with_font(msdf));
    tree.process_step(1.0 / 60.0);
    assert_eq!(msdf_items(&mut tree).len(), 8);
    tree.queue_free(button);
    tree.queue_free(edit);

    // A text edit (in part outside its box) and a tree with a title.
    let notes = Node::text_edit("N", "", vec2(60.0, 40.0)).with_font(msdf);
    let notes = tree.add_child(root, notes);
    tree.set_text_edit_text(notes, "a\tb wide line");
    let items = Node::tree("I", vec2(100.0, 80.0)).with_font(msdf);
    let items = tree.add_child(
        root,
        items.with_tree(|t| {
            t.column_titles_visible = true;
            t.set_column_title(0, "xyz");
            t.add_item(None, ["item"]);
        }),
    );
    tree.process_step(1.0 / 60.0);
    let drawn = msdf_items(&mut tree);
    // "abwideline" is cut at the edge of the box; the tree draws 7 letters.
    assert!(drawn.len() > 9 && drawn.len() < 17, "{}", drawn.len());
    assert!(drawn.iter().all(|i| i.texture != TextureId::WHITE));
    tree.queue_free(notes);
    tree.queue_free(items);

    // A theme's font, and sizes that follow it.
    let mut theme = Theme::new();
    theme.set_default_font(Some(msdf));
    theme.set_stylebox("normal", "Button", StyleBox::flat(Color::BLACK));
    let theme = tree.themes.add(theme);
    tree.add_child(
        root,
        Node::vbox("V")
            .with_theme(theme)
            .with_child(Node::button("T", "Theme", vec2(10.0, 10.0))),
    );
    tree.process_step(1.0 / 60.0);
    assert_eq!(msdf_items(&mut tree).len(), 5);
}

#[test]
fn many_glyphs_use_several_atlases() {
    let mut tree = SceneTree::new();
    // Every font has its own fields: enough of them fill the first atlas.
    let mut places = std::collections::HashMap::new();
    let start = std::time::Instant::now();
    for i in 0..4 {
        let font = tree.fonts.load_bytes(FONT).unwrap();
        let font = tree.fonts.msdf(font);
        for g in tree.fonts.layout(font, TEXT, 20.0, HAlign::Left) {
            assert!(g.atlas > 0);
            // (Letters that look the same share a glyph.)
            let owner = places.entry((g.atlas, g.uv.map(f32::to_bits))).or_insert(i);
            assert_eq!(*owner, i, "two fonts in one place");
        }
    }
    println!("{} fields in {:?}", places.len(), start.elapsed());
    assert!(places.len() > 600);
    assert!(places.keys().any(|(atlas, _)| *atlas == 2));
}

/// The first frame with 80 new glyphs: not a check of the machine's speed,
/// only that nothing became much slower. Run with `--nocapture` to see it.
#[test]
fn eighty_glyphs_do_not_stall() {
    let mut tree = SceneTree::new();
    let font = tree.fonts.msdf(FontId::DEFAULT);
    let text: String = TEXT.chars().take(80).collect();
    tree.fonts.measure(font, &text, 20.0);
    let start = std::time::Instant::now();
    tree.fonts.layout(font, &text, 20.0, HAlign::Left);
    let took = start.elapsed();
    println!("80 distance fields in {took:?}");
    assert!(took.as_secs_f32() < 3.0, "{took:?}");
}

#[cfg(feature = "scene")]
#[test]
fn scene_files_can_ask_for_msdf() {
    use rge_core::PackedScene;

    let dir = std::env::temp_dir().join(format!("rge-test-msdf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("f.ttf"), FONT).unwrap();
    let nodes = [
        r#"(name: "A", type: "Label", text: "x", msdf: true)"#,
        r#"(name: "B", type: "Label", text: "x", font: "f.ttf", msdf: true)"#,
        r#"(name: "C", type: "Label", text: "x", font: "f.ttf")"#,
        r#"(name: "D", type: "Button", text: "x", msdf: true)"#,
        r#"(name: "E", type: "LineEdit", text: "x", msdf: true)"#,
        r#"(name: "F", type: "RichTextLabel", text: "x", msdf: true)"#,
        r#"(name: "G", type: "OptionButton", items: ["x"], msdf: true)"#,
        r#"(name: "H", type: "ItemList", items: ["x"], font: "f.ttf", msdf: true)"#,
        r#"(name: "I", type: "ProgressBar", msdf: true)"#,
        r#"(name: "J", type: "TouchScreenButton", text: "x", shape: Circle(radius: 9), msdf: true)"#,
        r#"(name: "K", type: "TextEdit", text: "x", msdf: true)"#,
        r#"(name: "L", type: "Tree", msdf: true)"#,
        // Only the column titles.
        r#"(name: "M", type: "Tree", title_msdf: true)"#,
    ];
    let source = format!("(name: \"Root\", children: [{}])", nodes.join(", "));
    let msdf_of = |tree: &SceneTree, root: NodeId, name: &str| {
        let id = tree.get_node_from(root, name).unwrap();
        let font = match &tree.node(id).unwrap().kind {
            NodeKind::Label { font, .. } => *font,
            NodeKind::Button(b) => b.font,
            NodeKind::LineEdit(e) => e.font,
            NodeKind::TextEdit(e) => e.font,
            NodeKind::Tree(t) if name == "M" => {
                assert!(!tree.fonts.is_msdf(t.font));
                t.title_font
            }
            NodeKind::Tree(t) => {
                assert!(!tree.fonts.is_msdf(t.title_font));
                t.font
            }
            NodeKind::RichTextLabel(l) => l.font,
            NodeKind::OptionButton(o) => o.font,
            NodeKind::ItemList(l) => l.font,
            NodeKind::ProgressBar(p) => p.font,
            NodeKind::TouchScreenButton(b) => b.font,
            _ => panic!("{name}"),
        };
        (tree.fonts.is_msdf(font), tree.fonts.path_of(font).is_some())
    };

    let mut tree = SceneTree::new();
    let scene = PackedScene::parse(&source, &dir).unwrap();
    let mut root = tree.instantiate_scene(tree.root(), &scene).unwrap();
    // As written, then packed, saved as text and loaded again.
    for _ in 0..2 {
        for name in ["A", "D", "E", "F", "G", "I", "J", "K", "L", "M"] {
            assert_eq!(msdf_of(&tree, root, name), (true, false), "{name}");
        }
        for name in ["B", "H"] {
            assert_eq!(msdf_of(&tree, root, name), (true, true), "{name}");
        }
        assert_eq!(msdf_of(&tree, root, "C"), (false, true));
        let text = PackedScene::pack(&tree, root, &dir)
            .unwrap()
            .to_ron()
            .unwrap();
        assert_eq!(text.matches("msdf: true").count(), 12, "{text}");
        let again = PackedScene::parse(&text, &dir).unwrap();
        tree = SceneTree::new();
        root = tree.instantiate_scene(tree.root(), &again).unwrap();
    }

    // A theme file: without a font of its own, the built-in one.
    std::fs::write(dir.join("a.ron"), "(msdf: true, default_font_size: 20)").unwrap();
    std::fs::write(dir.join("b.ron"), r#"(msdf: true, default_font: "f.ttf")"#).unwrap();
    for (file, own_font) in [("a.ron", false), ("b.ron", true)] {
        let theme = tree.load_theme(dir.join(file)).unwrap();
        let font = tree.themes.get(theme).unwrap().default_font().unwrap();
        assert!(tree.fonts.is_msdf(font));
        assert_eq!(tree.fonts.path_of(font).is_some(), own_font);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where the first MSDF glyph is drawn.
fn glyph_top(tree: &mut SceneTree) -> f32 {
    msdf_items(tree)[0].transform.translation.y
}

#[test]
fn centered_text_is_not_snapped() {
    let mut tree = SceneTree::new();
    let msdf = tree.fonts.msdf(FontId::DEFAULT);
    let root = tree.root();
    let size = vec2(100.0, 40.0);
    let id = tree.add_child(root, Node::button("B", "x", size).with_font(msdf));
    let mut last: Option<f32> = None;
    for step in 0..40 {
        if let NodeKind::Button(b) = &mut tree.node_mut(id).unwrap().kind {
            b.font_size = 16.0 + step as f32 * 0.1;
        }
        let top = glyph_top(&mut tree);
        if let Some(last) = last {
            assert!((top - last).abs() < 0.1, "a jump: {last} {top}");
        }
        last = Some(top);
    }
    // The normal font's glyphs still sit on whole pixels.
    if let NodeKind::Button(b) = &mut tree.node_mut(id).unwrap().kind {
        b.font = FontId::DEFAULT;
    }
    let y = tree.draw_list().items.last().unwrap().transform.translation;
    assert_eq!(y, y.round());
}

#[test]
fn outlines_are_drawn_once_from_the_field() {
    let mut tree = SceneTree::new();
    let msdf = tree.fonts.msdf(FontId::DEFAULT);
    let root = tree.root();
    for (outline, wide) in [(0.5, false), (2.0, true), (8.0, true), (99.0, true)] {
        let text = format!("[outline_size={outline}][outline_color=#ff000080]i.[/outline_color]");
        let label = Node::rich_text("R", &text, vec2(300.0, 60.0)).with_font(msdf);
        let id = tree.add_child(root, label);
        let items = tree.draw_list().items;
        // One quad per glyph, so a translucent color stays translucent.
        assert_eq!(items.len(), 4, "outline {outline}");
        for (o, g) in items[..2].iter().zip(&items[2..]) {
            let DrawShape::MsdfOutline { range, grow } = o.shape else {
                panic!("{:?}", o.shape);
            };
            assert_eq!(g.shape, DrawShape::Msdf);
            assert_eq!(f32::from(range) > MSDF_PIXEL_RANGE, wide);
            // It fits into the distances the field has.
            assert!(f32::from(grow) / 100.0 <= f32::from(range) * 0.5 - 1.0);
            // The quad has room for the outline all around the glyph (whose
            // own quad has half its range around it).
            let margin = MSDF_PIXEL_RANGE * 0.5 * 16.0 / MSDF_SIZE;
            let (a, b) = (o.transform.translation, g.transform.translation + margin);
            let room = (b - a).min_element();
            assert!(room >= f32::min(outline, 8.0) - 0.01, "{room} {outline}");
        }
        tree.queue_free(id);
        tree.process_step(1.0 / 60.0);
    }
}

#[test]
fn tab_titles_use_the_container_font() {
    let mut tree = SceneTree::new();
    let msdf = tree.fonts.msdf(FontId::DEFAULT);
    let root = tree.root();
    let tabs =
        |name: &str| Node::tab_container(name, vec2(200.0, 90.0)).with_child(Node::vbox("Page"));
    let own = tree.add_child(root, tabs("Own").with_font(msdf));
    tree.process_step(1.0 / 60.0);
    assert_eq!(msdf_items(&mut tree).len(), 4);
    tree.queue_free(own);

    let mut theme = Theme::new();
    theme.set_font("font", "TabContainer", msdf);
    let theme = tree.themes.add(theme);
    let themed = tree.add_child(root, tabs("Themed").with_theme(theme));
    tree.process_step(1.0 / 60.0);
    assert_eq!(msdf_items(&mut tree).len(), 4);
    // Without the theme, the built-in font is back.
    tree.set_theme(themed, None);
    tree.process_step(1.0 / 60.0);
    assert_eq!(msdf_items(&mut tree).len(), 0);
}

/// Themes don't leak into saved scenes, and nothing of the node's own is lost.
#[cfg(feature = "scene")]
#[test]
fn themed_nodes_are_saved_as_they_were() {
    use rge_core::PackedScene;

    let dir = std::env::temp_dir().join(format!("rge-test-msdf-theme-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("f.ttf"), FONT).unwrap();
    std::fs::write(
        dir.join("t.ron"),
        r#"(default_font: "f.ttf", default_font_size: 30)"#,
    )
    .unwrap();
    let source = r#"(name: "V", type: "VBoxContainer", theme: "t.ron", children: [
        (name: "A", type: "Label", text: "x", msdf: true),
        (name: "B", type: "TouchScreenButton", shape: Circle(radius: 9), msdf: true),
        (name: "C", type: "TabContainer", msdf: true),
    ])"#;
    let mut tree = SceneTree::new();
    let scene = PackedScene::parse(source, &dir).unwrap();
    let id = tree.instantiate_scene(tree.root(), &scene).unwrap();
    tree.process_step(1.0 / 60.0);
    let label = tree.get_node_from(id, "A").unwrap();
    let themed = |tree: &SceneTree| match &tree.node(label).unwrap().kind {
        NodeKind::Label {
            font, font_size, ..
        } => (tree.fonts.path_of(*font).is_some(), *font_size),
        _ => unreachable!(),
    };
    assert_eq!(themed(&tree), (true, 30.0));
    let text = PackedScene::pack(&tree, id, &dir)
        .unwrap()
        .to_ron()
        .unwrap();
    assert_eq!(text.matches("msdf: true").count(), 3, "{text}");
    assert!(!text.contains("f.ttf") && !text.contains("30"), "{text}");
    assert!(text.contains("t.ron"), "{text}");
    assert_eq!(themed(&tree), (true, 30.0), "packing changes nothing");
    let _ = std::fs::remove_dir_all(&dir);
}
