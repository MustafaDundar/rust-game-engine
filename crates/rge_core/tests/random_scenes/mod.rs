//! Random scenes whose scripts edit the tree from inside their callbacks, and
//! a log of everything that happens. The unit tests use them too (see `lib.rs`).

pub mod bodies;
pub mod reference;

use std::cell::{Cell, RefCell};
use std::fmt::Write;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{
    NavigationAgent, NavigationObstacle, Particles, Spatial2D, StyleBox, Theme, ThemeId,
    TileCollision, TileMapLayer, TileSet,
};

use reference::{check_current, check_stored};

const DT: f32 = 1.0 / 60.0;
pub const FRAMES: usize = 40;

/// What a scene is made for.
pub struct Purpose {
    /// Nodes of all kinds. Else none whose results depend on how a system
    /// rounds sines, such as rigid bodies, so that a recording holds on all.
    pub every_kind: bool,
    /// Logs all there is to know about each node and each drawn item.
    pub all_details: bool,
}

/// What the scripts of one scene share.
struct World {
    log: RefCell<String>,
    random: Cell<u64>,
    /// Every node ever added, most of them freed by now.
    ids: RefCell<Vec<NodeId>>,
    /// Those of the crowd in `bodies`, which are not among `ids`.
    crowd: RefCell<Vec<NodeId>>,
    purpose: Purpose,
    /// Inside a step that a script runs itself.
    nested: Cell<bool>,
    next_color: Cell<u32>,
    themes: RefCell<Vec<ThemeId>>,
    /// Where `Node` builders are turned into kinds.
    workshop: RefCell<SceneTree>,
}

type Shared = Rc<World>;

impl World {
    fn new(seed: u64, purpose: Purpose) -> Self {
        let random = 0x9e37_79b9_7f4a_7c15 ^ (seed + 1).wrapping_mul(0xd134_2543_de82_ef95);
        Self {
            log: RefCell::default(),
            random: Cell::new(random),
            ids: RefCell::default(),
            crowd: RefCell::default(),
            purpose,
            nested: Cell::new(false),
            next_color: Cell::new(0),
            themes: RefCell::default(),
            workshop: RefCell::default(),
        }
    }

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

    /// A random node of the tree for which `f` returns true.
    fn node_with(&self, tree: &SceneTree, f: impl Fn(&NodeKind) -> bool) -> Option<NodeId> {
        let mut ids = tree.tree_order();
        ids.retain(|&id| f(&tree.node(id).unwrap().kind));
        (!ids.is_empty()).then(|| ids[self.below(ids.len())])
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

/// A node of a random kind.
fn random_kind(w: &World) -> NodeKind {
    // Every shape gets its own color, which tells them apart in the draw list.
    w.next_color.set(w.next_color.get() + 1);
    let color = Color::hex(w.next_color.get() * 0x10_0f % 0xff_ffff);
    let size = vec2(30.0, 20.0);
    let shape = Shape2D::Rect { size };
    let square = [
        Vec2::ZERO,
        vec2(30.0, 0.0),
        vec2(30.0, 25.0),
        vec2(0.0, 25.0),
    ];
    let name = "";
    let kinds = if w.purpose.every_kind { 60 } else { 48 };
    // More of those that place their children in another way.
    let kind = match w.one_in(8) {
        true => 100 + w.below(5),
        false => w.below(kinds),
    };
    let node = match kind {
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
        19 => Node::line_edit(name, "", vec2(80.0, 24.0)).with_text("text"),
        20 => Node::vbox(name),
        21 => Node::audio_listener(name),
        22 => Node::path(name, Curve2D::from_points([Vec2::ZERO, vec2(64.0, 0.0)])),
        23 => Node::path_follow(name),
        24 => Node::option_button(name, ["a", "b"], vec2(60.0, 24.0)),
        25 => Node::item_list(name, ["a", "b"], vec2(60.0, 60.0)),
        26 => Node::raycast(name, vec2(0.0, 50.0)),
        27 => Node::check_box(name, "Box", vec2(60.0, 24.0)).with_button_group("radio"),
        28 | 29 => Node::scroll_container(name, vec2(60.0, 40.0)),
        30 => Node::tab_container(name, vec2(80.0, 60.0)),
        31 | 32 => Node::tree(name, vec2(80.0, 60.0)).with_tree(|t| {
            let top = t.create_item(None, None);
            let item = t.create_item(Some(top), None);
            t.set_text(item, 0, "cell");
            t.set_editable(item, 0, true);
            t.set_selected(item, 0);
        }),
        33 | 34 => Node::text_edit(name, "", vec2(70.0, 50.0)).with_text("ab\ncd ef"),
        35 => Node::rich_text(name, "a [b]b[/b] [url]c[/url]", vec2(80.0, 40.0)),
        36 => Node::label(name, "Label", 12.0, color),
        37 => Node::progress_bar(name, 0.0, 10.0, 3.0, vec2(60.0, 12.0)),
        38 => Node::polygon(name, square.to_vec(), color),
        39 => Node::line(name, square.to_vec(), 3.0, color),
        40 => Node::collision_polygon(name, square.to_vec()),
        41 => Node::tilemap(name, a_map()),
        42 => Node::canvas_modulate(name, color),
        43 => Node::light_occluder(name, square.to_vec()),
        44 => Node::touch_button(name, vec2(40.0, 40.0), "jump"),
        45 => Node::touch_joystick(name, 30.0),
        46 | 47 => {
            let player = AnimationPlayer::new().with_animation("a", an_animation());
            Node::animation_player(name, player.with_autoplay("a"))
        }
        48 | 49 => Node::rigid_body(name, shape),
        50 => Node::pin_joint(name, "../Coin", "../A"),
        51 => Node::point_light(name, 60.0, color).with_light(|l| l.shadow_enabled = true),
        52 => Node::directional_light(name, color, 0.5),
        53 => {
            let corners = [(0.0, 0.0), (200.0, 0.0), (200.0, 200.0), (0.0, 200.0)];
            Node::navigation_region_baked(name, corners.map(Vec2::from).to_vec(), 4.0)
        }
        54 => {
            let mut agent = NavigationAgent::new();
            agent.avoidance_enabled = true;
            agent.set_target_position(vec2(150.0, 100.0));
            agent.set_velocity(vec2(30.0, 0.0));
            Node::navigation_agent(name, agent)
        }
        55 => {
            let radius = 12.0;
            let obstacle = NavigationObstacle {
                radius,
                ..Default::default()
            };
            Node::navigation_obstacle(name, obstacle)
        }
        56 => Node::particles(name, Particles::default()),
        57 => {
            let state = AnimationNode::animation("a");
            let tree = AnimationTree::new(state).with_animation("a", an_animation());
            Node::animation_tree(name, tree)
        }
        100 | 101 => Node::canvas_layer(name, 0).with_follow_safe_area(true),
        102 => Node::canvas_layer(name, 0),
        103 => Node::audio_player(name, SoundId(0)),
        104 => Node::audio_player_2d(name, SoundId(0)),
        _ => Node::animated_sprite(name, TextureId::WHITE, size, 4, 1).with_animation(
            "a",
            [0, 1, 2],
            30.0,
            false,
        ),
    };
    kind_of(w, node)
}

fn kind_of(w: &World, node: Node) -> NodeKind {
    let mut tree = w.workshop.borrow_mut();
    let root = tree.root();
    let id = tree.add_child(root, node);
    let kind = tree.node(id).unwrap().kind.clone();
    tree.queue_free(id);
    tree.physics_step(DT);
    kind
}

fn an_animation() -> Animation {
    Animation::new(0.2)
        .with_loop(LoopMode::Linear)
        .value_track("..:position", [(0.0, Vec2::ZERO), (0.1, vec2(20.0, 9.0))])
        .method_track(".", [(0.05, "animated")])
}

fn a_map() -> TileMapLayer {
    let tiles = TileSet::new(TextureId::WHITE, (16, 16), (8, 5));
    let mut map = TileMapLayer::new(tiles.with_terrain("g", (0, 0), TileCollision::Solid));
    map.set_cells_terrain(&[(0, 0), (1, 0), (2, 0)], 0);
    map
}

/// Fields in a container that is dragged to scroll, but not by them.
fn a_form() -> Node {
    let fields = [
        Node::hslider("Slider", 0.0, 10.0, 5.0, 80.0),
        Node::line_edit("Line", "", vec2(80.0, 24.0)),
        Node::text_edit("Text", "", vec2(80.0, 40.0)),
        Node::rect("More", vec2(80.0, 90.0), Color::WHITE),
    ];
    Node::scroll_container("Form", vec2(90.0, 60.0))
        .with_child(Node::vbox("Fields").with_children(fields))
}

/// Exact on every machine, like all numbers here.
fn random_scale(w: &World) -> Vec2 {
    let one = || [0.5, 1.0, 2.0, -1.0][w.below(4)];
    vec2(one(), one())
}

fn random_anchor(w: &World) -> Vec2 {
    let one = || [0.0, 0.5, 1.0][w.below(3)];
    vec2(one(), one())
}

fn random_node(w: &Shared, depth: usize) -> Node {
    if w.purpose.every_kind && w.one_in(12) {
        let at = vec2(w.below(200) as f32, w.below(150) as f32);
        return a_form().with_position(at);
    }
    let mut node = Node::new(w.pick(&NAMES), random_kind(w))
        .with_position(vec2(w.below(200) as f32, w.below(150) as f32))
        .with_visible(!w.one_in(10))
        .with_z_index([0, 0, 0, 1, -1][w.below(5)]);
    if w.purpose.every_kind && w.one_in(6) {
        node = node.with_rotation(0.4);
    }
    if w.one_in(5) {
        node = node.with_scale(random_scale(w));
    }
    if w.one_in(4) {
        node = node.with_anchor(random_anchor(w));
    }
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
                1 => {
                    ctx.tree.process_step(DT);
                    check_stored(ctx.tree);
                }
                _ => ctx.tree.physics_step(DT),
            }
            self.0.nested.set(false);
        }
    }

    fn physics_process(&mut self, ctx: &mut Ctx, _delta: f32) {
        self.log(ctx, "physics");
        let kind = ctx.tree.node(ctx.id).map(|n| &n.kind);
        let is_character = matches!(kind, Some(NodeKind::CharacterBody2D(_)));
        if is_character && self.0.purpose.every_kind {
            ctx.body().velocity = vec2(60.0, 90.0);
            let hit = ctx.move_and_slide(DT);
            self.0.write(format!("slide {hit}"));
        }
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
    let mut what = w.below(45);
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
        25 => {
            let trees = tree.tree_order();
            let mut trees = trees.into_iter().filter(|&t| tree.tree_view(t).is_some());
            if let Some(t) = trees.next() {
                let edits = tree.edit_tree_selected(t, true);
                w.write(format!("cell of {} {edits}", short(t)));
            }
        }
        26 => {
            let theme = w.themes.borrow()[w.below(2)];
            match w.below(3) {
                0 => tree.set_default_theme(Some(theme)),
                1 => tree.set_theme(id, Some(theme)),
                _ => tree.set_theme(id, None),
            }
        }
        27 => tree.debug.show_collision = !tree.debug.show_collision,
        28 => {
            tree.set_button_pressed(id, true);
            tree.set_current_tab(id, 1);
        }
        29 | 30 => {
            if let Some(n) = tree.node_mut(id) {
                n.anchor = (!w.one_in(3)).then(|| random_anchor(w));
            }
        }
        31 => {
            if let Some(n) = tree.node_mut(id) {
                n.transform.scale = random_scale(w);
                if w.purpose.every_kind {
                    n.transform.rotation = w.below(4) as f32 * 0.3;
                }
            }
        }
        32 | 33 => drop(random_window(w, tree)),
        34 | 35 => toggle(tree, w.node_with(tree, has_switch)),
        36 => {
            tree.update_transforms();
            check_stored(tree);
        }
        37 => {
            tree.force_raycast_update(id);
            check_stored(tree);
        }
        38 => tree.move_child(id, w.below(4) as i32 - 1),
        39..43 => change_and_back(w, tree, id, other),
        _ => questions(w, tree),
    }
    for id in [id, other].into_iter().chain([0; 4].map(|_| w.node(tree))) {
        look(w, tree, id);
    }
}

/// Checks and logs both places of a node: where the last update left it, and
/// where it is with all changes since.
fn look(w: &World, tree: &SceneTree, id: NodeId) {
    check_current(tree, id);
    let stored = tree.node(id).map(|n| n.global_position().to_string());
    let current = tree.global_transform(id);
    let stored = stored.unwrap_or_default();
    w.write(format!("at {} {stored} {current}", short(id)));
}

/// Changes the window, the content scale or the safe area. Returns how to
/// change it back.
fn random_window(w: &World, tree: &mut SceneTree) -> Box<dyn FnOnce(&mut SceneTree)> {
    match w.below(3) {
        0 => {
            // Nothing else here has a scale factor other than 1.
            let old = tree.stretch().window;
            let size = [vec2(260.0, 200.0), vec2(320.0, 200.0), vec2(240.0, 256.0)];
            tree.set_window_size(size[w.below(3)], 1.0);
            Box::new(move |tree| tree.set_window_size(old, 1.0))
        }
        1 => {
            let old = tree.content_scale();
            let new = match w.below(3) {
                0 => ContentScale::canvas_items(256.0, 128.0),
                1 => ContentScale::default().with_factor(2.0),
                _ => ContentScale::default(),
            };
            tree.set_content_scale(new);
            Box::new(move |tree| tree.set_content_scale(old))
        }
        _ => {
            let old = tree.display_safe_area();
            let new = Rect2::new(vec2(w.below(3) as f32 * 8.0, 4.0), vec2(180.0, 128.0));
            tree.set_window_safe_area((!w.one_in(4)).then_some(new));
            Box::new(move |tree| tree.set_window_safe_area(Some(old)))
        }
    }
}

/// Whether `toggle` does something to a node of this kind.
fn has_switch(kind: &NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::CanvasLayer { .. } | NodeKind::AudioStreamPlayer { .. }
    )
}

/// Switches whether a layer follows the safe area, or a sound has a place.
fn toggle(tree: &mut SceneTree, id: Option<NodeId>) {
    match id.and_then(|id| tree.node_mut(id)).map(|n| &mut n.kind) {
        Some(NodeKind::CanvasLayer {
            follow_safe_area, ..
        }) => *follow_safe_area = !*follow_safe_area,
        Some(NodeKind::AudioStreamPlayer { spatial, .. }) => {
            *spatial = match spatial {
                Some(_) => None,
                None => Some(Box::new(Spatial2D::default())),
            }
        }
        _ => {}
    }
}

/// Changes something that places nodes, then places one, and changes it back:
/// at the next update nothing looks changed.
fn change_and_back(w: &Shared, tree: &mut SceneTree, id: NodeId, other: NodeId) {
    let is_layer = |kind: &NodeKind| matches!(kind, NodeKind::CanvasLayer { .. });
    let layer = w.node_with(tree, is_layer);
    // Mostly somewhere below a layer.
    let mut parent = layer.filter(|_| !w.one_in(4)).unwrap_or(id);
    while let Some(&child) = tree.node(parent).and_then(|n| n.children().last())
        && w.one_in(2)
    {
        parent = child;
    }
    let back = if w.one_in(3) {
        toggle(tree, layer);
        Box::new(move |tree: &mut SceneTree| toggle(tree, layer))
    } else {
        random_window(w, tree)
    };
    let character = |kind: &NodeKind| matches!(kind, NodeKind::CharacterBody2D(_));
    let placed = match w.below(3) {
        0 if tree.is_alive(parent) && tree.node_count() < 130 => {
            let node = Node::rect("Placed", vec2(4.0, 4.0), Color::WHITE)
                .with_anchor(random_anchor(w))
                .with_child(Node::rect("Below", vec2(2.0, 2.0), Color::WHITE));
            let added = tree.add_child(parent, node);
            let below = tree.node(added).unwrap().children()[0];
            w.ids.borrow_mut().extend([added, below]);
            Some(added)
        }
        1 if w.purpose.every_kind => {
            let body = w.node_with(tree, character);
            if let Some(body) = body {
                tree.body_mut(body).unwrap().velocity = vec2(90.0, 60.0);
                tree.move_and_slide(body, DT);
            }
            body
        }
        _ => {
            tree.reparent(other, parent);
            Some(other)
        }
    };
    let Some(placed) = placed else {
        return back(tree);
    };
    look(w, tree, placed);
    back(tree);
    look(w, tree, placed);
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
    let ray = RayQuery::new(vec2(0.0, 40.0), vec2(200.0, 40.0));
    for ray in [ray.clone(), ray.with_areas(true)] {
        let hit = tree.intersect_ray(&ray);
        w.write(format!("ray {:?}", hit.map(|h| short(h.collider))));
    }
    let at = tree.intersect_point(vec2(100.0, 70.0), u32::MAX);
    w.write(format!("point {}", list(&at)));
}

/// The colors and layers of the draw list, in order.
fn drawn(w: &World, tree: &mut SceneTree) {
    let mut out = String::from("draw");
    let drawn = tree.draw_list();
    for i in &drawn.items {
        let c = [i.color.r, i.color.g, i.color.b].map(|c| (c * 255.0).round() as u32);
        write!(out, " {:x}.{:x}.{:x}.{}.{}", c[0], c[1], c[2], i.layer, i.z).unwrap();
        if i.texture != TextureId::WHITE {
            out.push('t');
        }
    }
    w.write(out);
    if w.purpose.all_details {
        for i in &drawn.items {
            w.write(format!("{i:?}"));
        }
        w.write(format!("{:?}", drawn.lighting));
        for id in tree.tree_order() {
            let n = tree.node(id).unwrap();
            let global = tree.global_transform(id);
            w.write(format!("{} {global} {:?}", short(id), n.transform));
            w.write(format!(
                "  bodies {}",
                list(&tree.get_overlapping_bodies(id))
            ));
            w.write(format!("  areas {}", list(&tree.get_overlapping_areas(id))));
            // Tile maps keep their tiles in no order.
            if !matches!(n.kind, NodeKind::TileMapLayer(_)) {
                w.write(format!("  {:?}", n.kind));
            }
        }
        w.write(format!("{:?}", tree.audio_listener_2d()));
    }
}

/// Plays one scene; the log of each frame.
pub fn play(mut tree: SceneTree, seed: u64, purpose: Purpose) -> Vec<String> {
    let w: Shared = Rc::new(World::new(seed, purpose));
    for color in [0x11_2233, 0x99_8877] {
        let color = Color::hex(color);
        let mut theme = Theme::new();
        theme.set_color("font_color", "Label", color);
        theme.set_stylebox("normal", "Button", StyleBox::flat(color));
        w.themes.borrow_mut().push(tree.themes.add(theme));
    }
    tree.set_viewport_size(vec2(260.0, 200.0));
    if w.purpose.every_kind && w.one_in(3) {
        // A root that has a place, and slides like any other body.
        let shape = Shape2D::Circle { radius: 8.0 };
        let root = tree.root();
        tree.node_mut(root).unwrap().kind = kind_of(&w, Node::character_body("", shape));
    }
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
            // Mostly on something.
            let on = tree.global_transform(w.node(&tree)).translation;
            let mouse = on + vec2(w.below(40) as f32, w.below(20) as f32);
            tree.input.set_mouse_position(mouse);
            match w.below(7) {
                0 | 1 => tree.input.press(MouseButton::Left),
                2 => tree
                    .input
                    .press([Key::Down, Key::Tab, Key::Enter][w.below(3)]),
                3 => tree.input.scroll_wheel(vec2(0.0, -1.0)),
                4 => tree.input.touch_start(1, mouse),
                5 => tree.input.type_text("q"),
                _ => tree.input.release_all(),
            }
            tree.physics_step(DT);
            w.write("--".into());
            tree.process_step(DT);
            check_stored(&tree);
            questions(&w, &tree);
            w.write(format!("focus {:?}", tree.focused().map(short)));
            w.write(format!("count {}", tree.node_count()));
            drawn(&w, &mut tree);
            tree.input.end_frame();
            w.log.take()
        })
        .collect()
}
