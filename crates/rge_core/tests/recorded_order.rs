//! Plays random scenes whose scripts edit the tree from inside their callbacks,
//! and compares everything that happens (callbacks, signals, drawing, focus,
//! the current camera and listener) with a recording.
//!
//! The recording was made before the tree order was cached (commit 57ce86c),
//! so it holds the engine to the order it had then. Each number in it is the
//! hash of one frame's log. After an intended change of behaviour:
//!
//! ```text
//! RGE_UPDATE_RECORDING=1 cargo test -p rge_core --test recorded_order
//! ```
//!
//! `RGE_ORDER_LOG=some/file` writes the logs themselves, to compare two versions.

use std::cell::{Cell, RefCell};
use std::fmt::Write;
use std::rc::Rc;

use rge_core::prelude::*;

const DT: f32 = 1.0 / 60.0;
const SEEDS: u64 = 40;
const FRAMES: usize = 40;

/// What the scripts of one scene share.
struct World {
    log: RefCell<String>,
    random: Cell<u64>,
    /// Every node ever added, most of them freed by now.
    ids: RefCell<Vec<NodeId>>,
    /// Inside a step that a script runs itself.
    nested: Cell<bool>,
    next_color: Cell<u32>,
    /// Where `Node` builders are turned into kinds.
    workshop: RefCell<SceneTree>,
}

type Shared = Rc<World>;

impl World {
    /// A random number below `n`.
    fn below(&self, n: usize) -> usize {
        let mut x = self.random.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.random.set(x);
        (x >> 33) as usize % n
    }

    fn one_in(&self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn pick<'a, T: ?Sized>(&self, from: &[&'a T]) -> &'a T {
        from[self.below(from.len())]
    }

    fn write(&self, line: String) {
        self.log.borrow_mut().push_str(&line);
        self.log.borrow_mut().push('\n');
    }

    /// A node in the tree, or now and then one that was freed long ago.
    fn node(&self, tree: &SceneTree) -> NodeId {
        let ids = self.ids.borrow();
        if !ids.is_empty() && self.one_in(12) {
            return ids[self.below(ids.len())];
        }
        let order = tree.tree_order();
        order[self.below(order.len())]
    }
}

fn short(id: NodeId) -> String {
    let text = format!("{id:?}");
    let numbers = text.split(|c: char| !c.is_ascii_digit());
    numbers
        .filter(|n| !n.is_empty())
        .collect::<Vec<_>>()
        .join(".")
}

fn list(ids: &[NodeId]) -> String {
    ids.iter().map(|&i| short(i)).collect::<Vec<_>>().join(" ")
}

const NAMES: [&str; 8] = ["Coin", "Coin2", "Coin3", "A", "B", "Enemy", "Enemy1", "A2"];
const GROUPS: [&str; 4] = ["coins", "enemies", "saved", "ui"];
const SIGNALS: [&str; 8] = [
    "hit",
    "timeout",
    "pressed",
    "mouse_entered",
    "area_entered",
    "body_entered",
    "finished",
    "value_changed",
];

fn random_kind(w: &World) -> NodeKind {
    // Every shape gets its own color, which tells them apart in the draw list.
    w.next_color.set(w.next_color.get() + 1);
    let color = Color::hex(w.next_color.get() * 0x10_0f % 0xff_ffff);
    let size = vec2(30.0, 20.0);
    let shape = Shape2D::Rect { size };
    let name = "";
    let node = match w.below(30) {
        0 => Node::node(name),
        1..4 => Node::node2d(name),
        4..8 => Node::rect(name, size, color),
        8 => Node::circle(name, 8.0, color),
        9 => Node::area(name, shape),
        10 => Node::static_body(name, shape),
        11 => Node::character_body(name, shape),
        12 | 13 => Node::timer(name, 0.03, w.one_in(3), true),
        14 => Node::camera(name),
        15 => Node::canvas_layer(name, w.below(3) as i32),
        16 | 17 => Node::button(name, "Ok", vec2(60.0, 30.0)),
        18 => Node::hslider(name, 0.0, 10.0, 5.0, 80.0),
        19 => Node::line_edit(name, "", vec2(80.0, 24.0)),
        20 => Node::vbox(name),
        21 => Node::audio_listener(name),
        22 => Node::path(name, Curve2D::from_points([Vec2::ZERO, vec2(64.0, 0.0)])),
        23 => Node::path_follow(name),
        24 => Node::option_button(name, ["a", "b"], vec2(60.0, 24.0)),
        25 => Node::item_list(name, ["a", "b"], vec2(60.0, 60.0)),
        26 => Node::raycast(name, vec2(0.0, 50.0)),
        27 => Node::check_box(name, "Box", vec2(60.0, 24.0)).with_button_group("radio"),
        28 => Node::scroll_container(name, vec2(60.0, 40.0)),
        _ => Node::tab_container(name, vec2(80.0, 60.0)),
    };
    let mut tree = w.workshop.borrow_mut();
    let root = tree.root();
    let id = tree.add_child(root, node);
    let kind = tree.node(id).unwrap().kind.clone();
    tree.queue_free(id);
    tree.physics_step(DT);
    kind
}

fn random_node(w: &Shared, depth: usize) -> Node {
    let mut node = Node::new(w.pick(&NAMES), random_kind(w))
        .with_position(vec2(w.below(200) as f32, w.below(150) as f32))
        .with_visible(!w.one_in(10))
        .with_z_index([0, 0, 0, 1, -1][w.below(5)]);
    if w.one_in(2) {
        node = node.with_script(Actor(w.clone()));
    }
    if w.one_in(3) {
        node = node.with_group(w.pick(&GROUPS));
    }
    if w.one_in(4) {
        node = node.with_connection(".", w.pick(&SIGNALS), "own");
    }
    if depth > 0 {
        for _ in 0..w.below(4) {
            node = node.with_child(random_node(w, depth - 1));
        }
    }
    node
}

struct Actor(Shared);

impl Actor {
    fn log(&self, ctx: &Ctx, what: &str) {
        self.0
            .write(format!("{what} {} {}", short(ctx.id), ctx.name()));
    }

    fn maybe_edit(&self, ctx: &mut Ctx, one_in: usize) {
        if self.0.one_in(one_in) {
            edit(&self.0, ctx.tree);
        }
    }
}

impl Script for Actor {
    fn ready(&mut self, ctx: &mut Ctx) {
        self.log(ctx, "ready");
        self.maybe_edit(ctx, 8);
    }

    fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
        self.log(ctx, "process");
        self.maybe_edit(ctx, 6);
        if !self.0.nested.get() && self.0.one_in(300) {
            self.0.nested.set(true);
            self.0.write("nested step".into());
            match self.0.below(3) {
                0 => ctx.tree.flush_ready(),
                1 => ctx.tree.process_step(DT),
                _ => ctx.tree.physics_step(DT),
            }
            self.0.nested.set(false);
        }
    }

    fn physics_process(&mut self, ctx: &mut Ctx, _delta: f32) {
        self.log(ctx, "physics");
        self.maybe_edit(ctx, 6);
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        self.log(ctx, method);
        if let Some(Variant::Node(id)) = args.first() {
            self.0.write(format!("  from {}", short(*id)));
        }
        self.maybe_edit(ctx, 10);
    }

    fn exit_tree(&mut self, ctx: &mut Ctx) {
        self.log(ctx, "exit");
        self.maybe_edit(ctx, 6);
    }
}

/// One random edit or question.
fn edit(w: &Shared, tree: &mut SceneTree) {
    let id = w.node(tree);
    let other = w.node(tree);
    // The root keeps its kind and stays visible, or little would happen.
    let is_root = id == tree.root();
    let mut what = w.below(26);
    // Neither grow forever nor run empty.
    match tree.node_count() {
        n if n > 130 && what < 5 => what = 5,
        n if n < 40 && what == 5 => what = 0,
        _ => {}
    }
    w.write(format!("edit {what} {} {}", short(id), short(other)));
    match what {
        0..5 if tree.is_alive(id) => {
            let added = tree.add_child(id, random_node(w, 2));
            let mut new = vec![added];
            while let Some(n) = new.pop() {
                w.ids.borrow_mut().push(n);
                new.extend(tree.node(n).unwrap().children());
            }
            w.write(format!("added {}", tree.path_of(added)));
        }
        5 => tree.queue_free(id),
        6 | 7 => tree.reparent(id, other),
        8 => {
            if let Some(n) = tree.node_mut(id) {
                n.name = w.pick(&NAMES).to_owned();
            }
        }
        9 => {
            let kind = random_kind(w);
            if let Some(n) = tree.node_mut(id).filter(|_| !is_root) {
                n.kind = kind;
            }
        }
        10 | 11 => tree.set_script(id, Actor(w.clone())),
        12 => {
            if let Some(n) = tree.node_mut(id) {
                match w.below(3) {
                    0 => n.groups.clear(),
                    1 => n.groups = vec![w.pick(&GROUPS).to_owned()],
                    _ => n.groups.push(w.pick(&GROUPS).to_owned()),
                }
            }
        }
        13 => {
            if let Some(n) = tree.node_mut(id).filter(|_| !is_root) {
                n.visible = !n.visible;
            }
        }
        14 | 15 => {
            if let Some(n) = tree.node_mut(id) {
                n.processing = !n.processing;
            }
        }
        16 => tree.connect(id, w.pick(&SIGNALS), other, "heard"),
        17 => {
            let signal = w.pick(&SIGNALS);
            w.write(format!("{}", tree.is_connected(id, signal, other, "heard")));
            tree.disconnect(id, signal, other, "heard");
        }
        18 => {
            let signal = w.pick(&SIGNALS);
            w.write(signal.to_owned());
            tree.emit_signal(id, signal, [Variant::Node(other)]);
        }
        19 => {
            if let Some(n) = tree.node_mut(id) {
                n.transform.position = vec2(w.below(200) as f32, w.below(150) as f32);
                n.z_index = w.below(3) as i32 - 1;
            }
        }
        20 => tree.make_audio_listener_current(id),
        21 => {
            tree.grab_focus(id);
            tree.move_focus(vec2(1.0, 0.0));
            w.write(format!("focus {:?}", tree.focused().map(short)));
        }
        22 => tree.call_deferred(id, "called", vec![Variant::Node(other)]),
        23 => {
            if let Some(n) = tree.node(id) {
                let parent = n.parent().map(short);
                let children = n.children().iter().copied();
                let alive: Vec<NodeId> = children.filter(|&c| tree.is_alive(c)).collect();
                w.write(format!("parent {parent:?} children {}", list(&alive)));
            }
            for (signal, target, method) in tree.connections_from(id) {
                w.write(format!("  {signal} {} {method}", short(target)));
            }
        }
        24 => {
            let name = w.pick(&NAMES);
            let found = tree.get_node_from(id, name).map(short);
            w.write(format!("{name} {found:?} {}", tree.path_of(id)));
            w.write(format!("bodies {}", list(&tree.get_overlapping_bodies(id))));
            w.write(format!("areas {}", list(&tree.get_overlapping_areas(id))));
        }
        _ => questions(w, tree),
    }
}

/// Everything the tree can be asked for that depends on its order.
fn questions(w: &World, tree: &SceneTree) {
    w.write(format!("order {}", list(&tree.tree_order())));
    for group in GROUPS {
        w.write(format!("{group} {}", list(&tree.get_nodes_in_group(group))));
    }
    let camera = tree.current_camera().map(short);
    let (at, _, _, found) = tree.audio_listener_2d();
    w.write(format!("camera {camera:?} listener {at} {found}"));
    let hit = tree.intersect_ray(&RayQuery::new(vec2(0.0, 40.0), vec2(200.0, 40.0)));
    w.write(format!("ray {:?}", hit.map(|h| short(h.collider))));
    let at = tree.intersect_point(vec2(100.0, 70.0), u32::MAX);
    w.write(format!("point {}", list(&at)));
}

/// The colors and layers of the draw list, in order.
fn drawn(w: &World, tree: &mut SceneTree) {
    let mut out = String::from("draw");
    for i in tree.draw_list().items {
        let c = [i.color.r, i.color.g, i.color.b].map(|c| (c * 255.0).round() as u32);
        write!(out, " {:x}.{:x}.{:x}.{}.{}", c[0], c[1], c[2], i.layer, i.z).unwrap();
    }
    w.write(out);
}

fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

/// Plays one scene; the log of each frame.
fn play(seed: u64) -> Vec<String> {
    let w: Shared = Rc::new(World {
        log: RefCell::default(),
        random: Cell::new(0x9e37_79b9_7f4a_7c15 ^ (seed + 1).wrapping_mul(0xd134_2543_de82_ef95)),
        ids: RefCell::default(),
        nested: Cell::new(false),
        next_color: Cell::new(0),
        workshop: RefCell::default(),
    });
    let mut tree = SceneTree::new();
    tree.set_viewport_size(vec2(260.0, 200.0));
    for _ in 0..15 {
        edit(&w, &mut tree);
        let root = tree.root();
        let id = tree.add_child(root, random_node(&w, 2));
        w.ids.borrow_mut().push(id);
    }
    (0..FRAMES)
        .map(|_| {
            for _ in 0..w.below(4) {
                edit(&w, &mut tree);
            }
            let mouse = vec2(w.below(260) as f32, w.below(200) as f32);
            tree.input.set_mouse_position(mouse);
            match w.below(4) {
                0 => tree.input.press(MouseButton::Left),
                1 => tree.input.press(Key::Down),
                2 => tree.input.scroll_wheel(vec2(0.0, -1.0)),
                _ => tree.input.release_all(),
            }
            tree.physics_step(DT);
            w.write("--".into());
            tree.process_step(DT);
            questions(&w, &tree);
            w.write(format!("focus {:?}", tree.focused().map(short)));
            w.write(format!("count {}", tree.node_count()));
            drawn(&w, &mut tree);
            tree.input.end_frame();
            w.log.take()
        })
        .collect()
}

#[test]
fn everything_happens_in_the_recorded_order() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/recorded/order.txt");
    let logs: Vec<Vec<String>> = (0..SEEDS).map(play).collect();
    let lines: Vec<String> = logs
        .iter()
        .map(|frames| {
            let hashes: Vec<String> = frames
                .iter()
                .map(|f| format!("{:08x}", hash(f) as u32))
                .collect();
            hashes.join(" ")
        })
        .collect();
    if let Ok(path) = std::env::var("RGE_ORDER_LOG") {
        let mut out = String::new();
        for (seed, frames) in logs.iter().enumerate() {
            for (i, f) in frames.iter().enumerate() {
                write!(out, "== scene {seed}, frame {i}\n{f}").unwrap();
            }
        }
        std::fs::write(path, out).unwrap();
    }
    if std::env::var_os("RGE_UPDATE_RECORDING").is_some() {
        std::fs::write(file, lines.join("\n") + "\n").unwrap();
        return;
    }
    let recorded = std::fs::read_to_string(file).unwrap();
    let recorded: Vec<&str> = recorded.lines().collect();
    assert_eq!(recorded.len(), lines.len(), "number of scenes");
    for (seed, (old, new)) in recorded.iter().zip(&lines).enumerate() {
        let same = old.split(' ').zip(new.split(' '));
        let frame = same.take_while(|(a, b)| a == b).count();
        assert!(
            *old == new,
            "scene {seed} differs from frame {frame} on:\n{}",
            logs[seed][frame.min(FRAMES - 1)]
        );
    }
}
