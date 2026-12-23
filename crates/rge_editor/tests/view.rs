//! Zooming, panning and moving nodes with the mouse.

use std::path::Path;

use rge::Vec2;
use rge_editor::document::{Document, Edit};
use rge_editor::file;
use rge_editor::literal::to_vec2;
use rge_editor::stage::Stage;
use rge_editor::text::NodeUid;
use rge_editor::view::{MAX_ZOOM, MIN_ZOOM, Moving, Step, View, keep_place, topmost};

fn open(text: &str) -> (Document, Stage) {
    let document = file::from_text(text).expect("a scene");
    let mut stage = Stage::new(Vec2::new(1280.0, 720.0));
    stage.sync(document.scene(), Path::new(""));
    assert_eq!(stage.error(), None);
    (document, stage)
}

fn find(document: &Document, name: &str) -> NodeUid {
    let mut nodes = document.scene().nodes();
    let node = nodes.find(|n| n.desc().name == name);
    node.unwrap_or_else(|| panic!("no {name}")).uid()
}

fn place(stage: &Stage, uid: NodeUid) -> Vec2 {
    stage.transform(uid).translation
}

/// Drags nodes and returns how far each went on the canvas.
fn drag(document: &mut Document, stage: &mut Stage, names: &[&str], by: Vec2) -> Vec<Vec2> {
    let nodes: Vec<NodeUid> = names.iter().map(|n| find(document, n)).collect();
    document.select(nodes.clone());
    let before: Vec<Vec2> = nodes.iter().map(|&n| place(stage, n)).collect();
    let mut moving = Moving::new(document, stage).expect("can be moved");
    // On the way it does not matter where it was.
    moving.to(stage, by * 0.3, Step::Fine);
    moving.to(stage, by, Step::Fine);
    let edit = Edit::Set(moving.changes());
    document.apply(edit, "Move", None, 0.0).expect("works");
    stage.sync(document.scene(), Path::new(""));
    let gone = nodes.iter().zip(before);
    gone.map(|(&n, old)| place(stage, n) - old).collect()
}

fn near(a: Vec2, b: Vec2) -> bool {
    (a - b).abs().max_element() < 0.05
}

#[test]
fn zooming_keeps_the_point_under_the_mouse() {
    let mut view = View {
        size: Vec2::new(800.0, 600.0),
        center: Vec2::new(-40.0, 25.0),
        ..View::default()
    };
    let mouse = Vec2::new(123.0, 456.0);
    let at = view.to_canvas(mouse);
    for zoom in [0.5, 3.0, 1000.0, 0.0, 1.0] {
        view.zoom_at(mouse, zoom);
        assert!((MIN_ZOOM..=MAX_ZOOM).contains(&view.zoom));
        assert!((view.to_canvas(mouse) - at).length() < 0.01, "{view:?}");
        assert!((view.to_picture(at) - mouse).length() < 0.05);
        // The picture and the mouse agree.
        let drawn = view.canvas_view().transform().transform_point2(at);
        assert!((drawn - mouse).length() < 0.05);
    }
    view.pan(Vec2::new(10.0, -20.0));
    assert!(near(view.to_picture(at), mouse + Vec2::new(10.0, -20.0)));
}

#[test]
fn nodes_follow_the_mouse_under_any_parent() {
    let (mut document, mut stage) = open(
        r#"(name: "Root", children: [
            (name: "Turned", position: (100, 50), rotation_degrees: 90, scale: (2, 0.5), children: [
                (name: "A", type: "ColorRect", position: (10, 10), size: (20, 20)),
                (name: "Flipped", scale: (-1, 3), children: [(name: "B", position: (1, 2))]),
            ]),
            (name: "Plain", type: "Node", children: [(name: "C", position: (5, 5))]),
            (name: "Hud", type: "CanvasLayer", children: [
                (name: "Button", type: "Button", anchor: (1, 1), position: (-130, -50)),
            ]),
        ])"#,
    );
    let by = Vec2::new(30.0, -14.0);
    for name in ["A", "B", "C", "Button"] {
        let gone = drag(&mut document, &mut stage, &[name], by);
        assert!(near(gone[0], by), "{name} went {gone:?}");
    }
    let button = document
        .scene()
        .node(find(&document, "Button"))
        .expect("there");
    assert_eq!(button.field("position"), Some("(-100, -64)"));
    assert_eq!(button.field("anchor"), Some("(1, 1)"));

    // A child of a node that moves goes with it, not twice as far.
    let gone = drag(&mut document, &mut stage, &["A", "Turned", "C"], by);
    assert!(gone.iter().all(|g| near(*g, by)), "{gone:?}");
    assert_eq!(topmost(&document).len(), 2);
}

#[test]
fn nodes_that_others_place_stay() {
    let (mut document, mut stage) = open(
        r#"(name: "Root", children: [
            (name: "Menu", type: "VBoxContainer", children: [(name: "Ok", type: "Button")]),
            (name: "Path", type: "Path2D", curve: [(0, 0), (100, 0)], children: [
                (name: "Follow", type: "PathFollow2D", progress: 50),
            ]),
            (name: "Clock", type: "Timer"),
        ])"#,
    );
    for (name, says) in [
        ("Ok", "Placed by VBoxContainer"),
        ("Follow", "Placed by PathFollow2D"),
        ("Clock", "A Timer has no position"),
    ] {
        document.select([find(&document, name)]);
        let error = Moving::new(&document, &mut stage).err();
        assert_eq!(error.as_deref(), Some(says));
    }
    // What can be moved moves.
    let gone = drag(&mut document, &mut stage, &["Menu", "Clock"], Vec2::X);
    assert!(near(gone[0], Vec2::X));
}

#[test]
fn positions_are_rounded_as_wanted() {
    let (mut document, mut stage) = open(
        r#"(name: "Root", children: [
            (name: "A", position: (10.4, 20)),
            (name: "B", position: (13, 20.25)),
        ])"#,
    );
    document.select([find(&document, "B"), find(&document, "A")]);
    let mut position = |by: Vec2, step| {
        let mut moving = Moving::new(&document, &mut stage).expect("can be moved");
        moving.to(&mut stage, by, step);
        let values: Vec<Vec2> = moving
            .changes()
            .iter()
            .map(|c| to_vec2(c.value.as_deref().expect("a value")).expect("numbers"))
            .collect();
        moving.to(&mut stage, Vec2::ZERO, step);
        assert!(moving.changes().is_empty());
        values
    };
    // A was selected last: it gets the round numbers, B keeps its distance.
    let moved = position(Vec2::new(5.3, 0.2), Step::Round(1.0));
    assert_eq!(moved, [Vec2::new(16.0, 20.0), Vec2::new(18.6, 20.25)]);
    let moved = position(Vec2::new(5.3, 0.0), Step::Grid(8.0));
    assert_eq!(moved, [Vec2::new(16.0, 20.0), Vec2::new(18.6, 20.25)]);
    let moved = position(Vec2::new(0.123, 0.0), Step::Round(0.01));
    assert_eq!(moved[0], Vec2::new(10.52, 20.0));
}

#[test]
fn another_parent_does_not_move_a_node() {
    let (mut document, mut stage) = open(
        r#"(name: "Root", children: [
            (name: "Turned", position: (100, 50), rotation_degrees: 90, scale: (2, 2)),
            (name: "Wide", scale: (3, 1), position: (7, 7)),
            (name: "Menu", type: "VBoxContainer"),
            (name: "A", type: "ColorRect", position: (10, 20), rotation_degrees: 30),
            (name: "Hanging", type: "Button", anchor: (1, 0)),
        ])"#,
    );
    let mut to = |name: &str, parent: &str| {
        let (node, parent) = (find(&document, name), find(&document, parent));
        let before = stage.transform(node);
        let (changes, note) = keep_place(&document, &mut stage, &[node], parent);
        let edit = Edit::Move {
            nodes: vec![node],
            parent,
            index: 0,
            changes: changes.clone(),
        };
        document.apply(edit, "Move", None, 0.0).expect("works");
        stage.sync(document.scene(), Path::new(""));
        let same = stage.transform(node).abs_diff_eq(before, 0.02);
        document.undo();
        stage.sync(document.scene(), Path::new(""));
        (changes.len(), same, note.is_some())
    };
    assert_eq!(to("A", "Turned"), (3, true, false));
    // The place cannot be written with these fields.
    assert_eq!(to("A", "Wide"), (0, false, true));
    assert_eq!(to("Hanging", "Turned"), (0, false, true));
    // Containers place it themselves.
    assert_eq!(to("A", "Menu").0, 0);
    assert_eq!(to("A", "Root"), (0, true, false));
}
