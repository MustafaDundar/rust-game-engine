//! Random scenes full of things that collide. Scripts move, change, add, free
//! and rearrange them from inside their callbacks, and ask what is where right
//! after that.

use std::fmt::Write;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{CollisionPolygon, TileCollision, TileMapLayer, TileSet};

use super::{Purpose, Shared, World, kind_of, list, random_window, short};

const DT: f32 = 1.0 / 60.0;
/// Enough for bodies to fall asleep.
const FRAMES: usize = 70;
/// Layers that are used.
const LAYERS: usize = 3;
const SIGNALS: [&str; 4] = ["area_entered", "area_exited", "body_entered", "body_exited"];

/// Bodies that lie where they are, areas and rays that watch them, and tiles.
struct Actor(Shared);

impl Actor {
    fn maybe_edit(&self, ctx: &mut Ctx, one_in: usize) {
        if self.0.one_in(one_in) {
            edit(&self.0, ctx.tree);
        }
    }
}

impl Script for Actor {
    fn ready(&mut self, ctx: &mut Ctx) {
        self.0.write(format!("ready {}", short(ctx.id)));
        self.maybe_edit(ctx, 8);
    }

    fn physics_process(&mut self, ctx: &mut Ctx, _delta: f32) {
        let w = &self.0;
        match ctx.tree.node(ctx.id).map(|n| &n.kind) {
            Some(NodeKind::CharacterBody2D(_)) => {
                let body = ctx.body();
                body.velocity.y += 16.0;
                if w.one_in(10) {
                    body.velocity = velocity(w);
                }
                let at = ctx.position();
                if at.is_nan() || at.length() > 700.0 || w.one_in(60) {
                    // It fell out of the scene.
                    ctx.body().velocity = Vec2::ZERO;
                    ctx.set_position(place(w));
                }
                slide(w, ctx.tree, ctx.id);
            }
            // A platform, or something that carries others.
            Some(NodeKind::StaticBody2D { .. } | NodeKind::Node2D) => {
                let step = [vec2(1.0, 0.0), vec2(-1.5, 0.0), vec2(0.0, -2.0)];
                ctx.translate(step[ctx.name().len() % 3]);
                if w.one_in(6) {
                    ask(w, ctx.tree, ctx.id);
                }
            }
            _ => {}
        }
        self.maybe_edit(ctx, 15);
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        if let Some(Variant::Node(other)) = args.first() {
            let line = format!("{method} {} {}", short(ctx.id), short(*other));
            self.0.write(line);
        }
        self.maybe_edit(ctx, 15);
    }

    fn exit_tree(&mut self, ctx: &mut Ctx) {
        self.0.write(format!("exit {}", short(ctx.id)));
        self.maybe_edit(ctx, 4);
    }
}

fn place(w: &World) -> Vec2 {
    vec2(w.below(400) as f32, w.below(300) as f32)
}

fn velocity(w: &World) -> Vec2 {
    let one = |w: &World| w.below(300) as f32 * 2.0 - 300.0;
    let v = vec2(one(w), one(w));
    match w.below(60) {
        0 if w.purpose.every_kind && w.one_in(4) => vec2(f32::NAN, 10.0),
        1 if w.purpose.every_kind && w.one_in(4) => vec2(0.0, f32::INFINITY),
        2..5 => v * 100.0,
        _ => v,
    }
}

fn shape(w: &World) -> Shape2D {
    let rect = |x, y| Shape2D::Rect { size: vec2(x, y) };
    let convex = |points: &[(f32, f32)]| {
        let points: Vec<Vec2> = points.iter().map(|&p| p.into()).collect();
        Shape2D::convex(&points).expect("convex")
    };
    let is_odd = w.purpose.every_kind && w.one_in(12);
    match w.below(if is_odd { 20 } else { 13 }) {
        0..3 => Shape2D::Circle { radius: 8.0 },
        3 => Shape2D::Circle { radius: 14.0 },
        4..7 => rect(20.0, 14.0),
        7 | 8 => rect(90.0, 10.0),
        9 => rect(8.0, 60.0),
        10 => convex(&[(-12.0, 8.0), (0.0, -10.0), (12.0, 8.0)]),
        11 => convex(&[(-9.0, -9.0), (9.0, -9.0), (14.0, 2.0), (0.0, 12.0)]),
        12 => Shape2D::EMPTY,
        13 => rect(300.0, 0.02),
        14 => rect(1e5, 3e4),
        15 => rect(-20.0, 12.0),
        16 => Shape2D::Circle { radius: 0.0 },
        17 => Shape2D::Circle { radius: -6.0 },
        18 => Shape2D::Circle { radius: 0.01 },
        _ => convex(&[(-60.0, 0.0), (0.0, -0.01), (60.0, 0.0), (0.0, 0.02)]),
    }
}

fn outline(w: &World) -> Vec<Vec2> {
    let points: &[(f32, f32)] = match w.below(4) {
        0 => &[(0.0, 0.0), (30.0, 0.0), (30.0, 25.0), (0.0, 25.0)],
        1 => &[(-40.0, 0.0), (0.0, -12.0), (40.0, 0.0)],
        // An L and a U, which fall into pieces.
        2 => &[
            (0.0, 0.0),
            (12.0, 0.0),
            (12.0, 40.0),
            (50.0, 40.0),
            (50.0, 52.0),
            (0.0, 52.0),
        ],
        _ => &[
            (-30.0, -20.0),
            (-22.0, -20.0),
            (-22.0, 10.0),
            (22.0, 10.0),
            (22.0, -20.0),
            (30.0, -20.0),
            (30.0, 20.0),
            (-30.0, 20.0),
        ],
    };
    points.iter().map(|&p| p.into()).collect()
}

fn a_map(w: &World) -> TileMapLayer {
    let tiles = TileSet::new(TextureId::WHITE, (16, 16), (8, 8))
        .with_collision((0, 0), TileCollision::Solid)
        .with_collision((1, 0), TileCollision::OneWay);
    let mut map = TileMapLayer::new(tiles);
    // Now and then far from the node.
    let (x0, y0) = match w.below(4) {
        0 if w.purpose.every_kind => (200_000, -100_000),
        _ => (0, 0),
    };
    for _ in 0..2 + w.below(5) {
        let (x, y, long) = (w.below(16) as i32, w.below(8) as i32, w.below(9) as i32);
        let tile = (w.below(3) as u32 / 2, 0);
        for i in 0..long {
            map.set_cell((x0 + x + i, y0 + y), tile);
        }
    }
    map
}

fn layers(w: &World) -> u32 {
    match w.below(4) {
        0 => 1 << w.below(LAYERS),
        1 => 3,
        _ => 1,
    }
}

const PATHS: [&str; 6] = ["..", "../A", "../Bo", "../Cha", "../A2", ""];

fn random_joint(w: &World) -> Node {
    let (a, b) = (w.pick(&PATHS), w.pick(&PATHS));
    // The others round exponents or angles.
    let node = match w.below(if w.purpose.every_kind { 4 } else { 2 }) {
        0 => Node::pin_joint("", a, b),
        1 => Node::groove_joint("", a, b, 30.0, 10.0),
        2 => Node::spring_joint("", a, b, 25.0),
        _ => Node::pin_joint("", a, b).with_joint(|j| {
            j.kind = rge_core::JointKind::Pin {
                softness: 0.1,
                angular_limit_enabled: true,
                angular_limit_lower: -0.3,
                angular_limit_upper: 0.3,
                motor_enabled: true,
                motor_target_velocity: 2.0,
            }
        }),
    };
    let collide = w.one_in(2);
    node.with_joint(|j| j.disable_collision = !collide)
}

/// Only things that collide or carry others.
fn random_kind(w: &World) -> NodeKind {
    let node = match w.below(30) {
        0..4 => Node::area("", shape(w)),
        4..8 => Node::static_body("", shape(w)),
        8 => Node::one_way_platform("", shape(w)),
        9..12 => Node::character_body("", shape(w)),
        12..19 => {
            let (sleeps, monitors, frozen) = (w.one_in(3), w.one_in(3), w.one_in(12));
            let (bounce, heavy) = (w.below(3) as f32 * 0.25, w.one_in(4));
            let every_kind = w.purpose.every_kind;
            Node::rigid_body("", shape(w)).with_rigid(|b| {
                (b.sleeping, b.contact_monitor, b.freeze) = (sleeps, monitors, frozen);
                b.lock_rotation = !every_kind;
                b.bounce = bounce;
                b.mass = if heavy { 5.0 } else { 1.0 };
            })
        }
        19..22 => Node::collision_polygon("", outline(w)),
        22 | 23 => Node::tilemap("", a_map(w)),
        24 => random_joint(w),
        25 | 26 => {
            let (areas, inside) = (w.one_in(2), w.one_in(3));
            Node::raycast("", vec2(w.below(120) as f32 - 60.0, 80.0)).with_raycast(|r| {
                (r.collide_with_areas, r.hit_from_inside) = (areas, inside);
            })
        }
        27 => Node::canvas_layer("", 0).with_follow_safe_area(!w.one_in(4)),
        28 => Node::node(""),
        _ => Node::node2d(""),
    };
    let mut kind = kind_of(w, node);
    set_layers(w, &mut kind);
    kind
}

fn set_layers(w: &World, kind: &mut NodeKind) {
    let (layer, mask) = (layers(w), layers(w) | 1);
    match kind {
        NodeKind::Area2D {
            collision_layer,
            collision_mask,
            ..
        } => (*collision_layer, *collision_mask) = (layer, mask),
        NodeKind::StaticBody2D {
            collision_layer, ..
        } => *collision_layer = layer,
        NodeKind::CharacterBody2D(b) => (b.collision_layer, b.collision_mask) = (layer, mask),
        NodeKind::RigidBody2D(b) => (b.collision_layer, b.collision_mask) = (layer, mask),
        NodeKind::TileMapLayer(t) => t.collision_layer = layer,
        NodeKind::RayCast2D(r) => r.collision_mask = mask,
        _ => {}
    }
}

fn scale(w: &World) -> Vec2 {
    // Mirroring turns bodies by half a circle, whose sine is not exactly 0.
    let numbers: &[f32] = match w.below(if w.purpose.every_kind { 8 } else { 1 }) {
        0..5 => &[0.5, 1.0, 1.0, 2.0],
        5 | 6 => &[1.0, -1.0, -0.5],
        _ => &[1.0, 0.0, 1e-3, 40.0, 1e20],
    };
    vec2(
        numbers[w.below(numbers.len())],
        numbers[w.below(numbers.len())],
    )
}

fn turn(w: &World) -> f32 {
    [0.3, -0.7, std::f32::consts::FRAC_PI_2, 1.0, 3.0, 1e-6][w.below(6)]
}

fn random_node(w: &Shared, depth: usize) -> Node {
    let kind = random_kind(w);
    let takes_outlines = matches!(
        kind,
        NodeKind::StaticBody2D { .. } | NodeKind::Area2D { .. }
    );
    let moves = matches!(kind, NodeKind::Node2D | NodeKind::StaticBody2D { .. });
    let is_character = matches!(kind, NodeKind::CharacterBody2D(_));
    let at = if depth == 2 {
        place(w)
    } else {
        place(w) * 0.25
    };
    let names = ["A", "Bo", "Cha", "A2"];
    let mut node = Node::new(w.pick(&names), kind).with_position(at);
    if w.one_in(6) {
        node = node.with_scale(scale(w));
    }
    if w.purpose.every_kind && w.one_in(3) {
        node = node.with_rotation(turn(w));
    }
    if w.one_in(12) {
        node = node.with_anchor(vec2(0.5, 1.0));
    }
    if is_character || w.one_in(if moves { 3 } else { 2 }) {
        node = node.with_script(Actor(w.clone()));
        for signal in SIGNALS {
            node = node.with_connection(".", signal, signal);
        }
    }
    if takes_outlines && w.one_in(3) {
        for _ in 0..1 + w.below(3) {
            let polygon = Node::collision_polygon("Piece", outline(w));
            node = node.with_child(polygon.with_position(place(w) * 0.125));
        }
    }
    if depth > 0 {
        for _ in 0..w.below(3) {
            node = node.with_child(random_node(w, depth - 1));
        }
    }
    node
}

/// Adds a random branch, and remembers its nodes.
fn add(w: &Shared, tree: &mut SceneTree, parent: NodeId, node: Node) -> NodeId {
    let added = tree.add_child(parent, node);
    let mut new = vec![added];
    while let Some(n) = new.pop() {
        w.ids.borrow_mut().push(n);
        new.extend(tree.node(n).unwrap().children());
    }
    added
}

/// An old handle whose slot another node has now, and that node.
fn reused(w: &World, tree: &SceneTree) -> Option<(NodeId, NodeId)> {
    let slot = |id: NodeId| short(id).split('.').next().map(str::to_owned);
    let ids = w.ids.borrow();
    let mut old: Vec<NodeId> = ids.iter().copied().collect();
    old.retain(|&id| !tree.is_alive(id));
    let nodes = tree.tree_order();
    let start = w.below(old.len().max(1));
    let turned = old.iter().cycle().skip(start).take(old.len().min(20));
    turned
        .filter_map(|&o| {
            let now = nodes.iter().find(|&&n| slot(n) == slot(o));
            now.map(|&n| (o, n))
        })
        .max_by_key(|&(_, n)| tree.node(n).map_or(0, |n| n.children().len().min(1)))
}

fn slide(w: &World, tree: &mut SceneTree, id: NodeId) {
    let hit = tree.move_and_slide(id, DT);
    let at = tree.global_transform(id).translation;
    w.write(format!("slide {} {hit} {at}", short(id)));
}

fn move_to(tree: &mut SceneTree, id: NodeId, at: Vec2) {
    if let Some(n) = tree.node_mut(id) {
        n.transform.position = at;
    }
}

/// The nodes that are not of the crowd.
fn count(w: &World, tree: &SceneTree) -> usize {
    tree.node_count().saturating_sub(w.crowd.borrow().len())
}

/// One random edit, then questions about the nodes it was about.
fn edit(w: &Shared, tree: &mut SceneTree) {
    let mut id = w.node(tree);
    if tree.node(id).is_some_and(|n| n.name == "World") && !w.one_in(4) {
        // Seldom everything at once.
        id = w.node(tree);
    }
    let other = w.node(tree);
    let is_root = id == tree.root();
    let count = count(w, tree);
    let is_full = count > 110;
    let mut what = w.below(40);
    match count {
        _ if is_full && what < 4 => what = 4,
        n if n < 40 && what == 4 => what = 0,
        _ => {}
    }
    w.write(format!("edit {what} {} {}", short(id), short(other)));
    match what {
        0..4 if tree.is_alive(id) => {
            add(w, tree, id, random_node(w, 2));
        }
        4 => tree.queue_free(id),
        5 | 6 => tree.reparent(id, other),
        7 => tree.move_child(id, w.below(4) as i32 - 1),
        8..12 => move_to(tree, id, place(w)),
        12 | 13 => {
            if let Some(n) = tree.node_mut(id) {
                n.transform.scale = scale(w);
                if w.purpose.every_kind {
                    n.transform.rotation = turn(w);
                }
            }
        }
        14 | 15 => {
            let kind = random_kind(w);
            if let Some(n) = tree.node_mut(id).filter(|_| !is_root) {
                n.kind = kind;
            }
        }
        16..20 => {
            let can_switch = |k: &NodeKind| {
                !matches!(k, NodeKind::Node | NodeKind::Node2D | NodeKind::Joint2D(_))
            };
            if let Some(id) = w.node_with(tree, can_switch) {
                switch(w, &mut tree.node_mut(id).unwrap().kind);
                ask(w, tree, id);
            }
        }
        20 | 21 => {
            let map = w.node_with(tree, |k| matches!(k, NodeKind::TileMapLayer(_)));
            if let Some(map) = map {
                let cell = (w.below(18) as i32, w.below(10) as i32);
                let map = tree.tilemap_mut(map).unwrap();
                match w.below(4) {
                    0 => map.erase_cell(cell),
                    1 => map.set_cell(cell, (1, 0)),
                    _ => map.set_cell(cell, (0, 0)),
                }
            }
        }
        22 | 23 => {
            let rigid = w.node_with(tree, |k| matches!(k, NodeKind::RigidBody2D(_)));
            if let Some(id) = rigid {
                match w.below(4) {
                    0 => tree.rigid_body_mut(id).unwrap().freeze ^= true,
                    1 => tree.rigid_body_mut(id).unwrap().sleeping ^= true,
                    _ => tree.apply_central_impulse(id, velocity(w).clamp_length_max(400.0)),
                }
            }
        }
        24 => drop(random_window(w, tree)),
        25 => {
            let layer = w.node_with(tree, |k| matches!(k, NodeKind::CanvasLayer { .. }));
            super::toggle(tree, layer);
        }
        26 | 27 => {
            // The slot is noted through the old handle, before its node moves.
            if let Some((old, now)) = reused(w, tree) {
                tree.node_mut(old);
                if w.one_in(2) {
                    ask(w, tree, now);
                    tree.node_mut(old);
                }
                move_to(tree, now, place(w));
                ask_below(w, tree, now);
            }
        }
        28..31 => gets_children(w, tree, id, other),
        31..33 => {
            // Asked in between, so nothing looks changed at the next update.
            let Some(before) = tree.node(id).map(|n| n.transform.position) else {
                return;
            };
            move_to(tree, id, place(w));
            ask_below(w, tree, id);
            if w.one_in(3) {
                tree.update_transforms();
            }
            move_to(tree, id, before);
            ask_below(w, tree, id);
        }
        33 | 34 => {
            let character = w.node_with(tree, |k| matches!(k, NodeKind::CharacterBody2D(_)));
            if let Some(c) = character {
                tree.body_mut(c).unwrap().velocity = velocity(w);
                slide(w, tree, c);
            }
        }
        35 => {
            move_to(tree, id, place(w));
            tree.force_raycast_update(other);
        }
        36 => {
            let joint = w.node_with(tree, |k| matches!(k, NodeKind::Joint2D(_)));
            if let Some(j) = joint.and_then(|id| tree.joint_mut(id)) {
                match w.below(3) {
                    0 => j.reset(),
                    1 => j.disable_collision ^= true,
                    _ => j.node_b = w.pick(&PATHS).to_owned(),
                }
            }
        }
        37 => tree.update_transforms(),
        _ => {}
    }
    ask(w, tree, id);
    ask_below(w, tree, other);
}

/// A node without children moves, and gets one before or after someone asked
/// where things are.
fn gets_children(w: &Shared, tree: &mut SceneTree, id: NodeId, other: NodeId) {
    let mut nodes = tree.tree_order();
    nodes.retain(|&n| tree.node(n).unwrap().children().is_empty() && n != other);
    let Some(&leaf) = nodes.get(w.below(nodes.len().max(1))) else {
        return;
    };
    let before = tree.node(leaf).unwrap().transform.position;
    move_to(tree, leaf, place(w));
    if !w.one_in(3) {
        ask(w, tree, leaf);
    }
    let child = if w.one_in(2) && count(w, tree) < 110 {
        add(w, tree, leaf, random_node(w, 0))
    } else {
        tree.reparent(other, leaf);
        other
    };
    if w.one_in(2) {
        ask(w, tree, child);
    }
    if w.one_in(3) {
        tree.update_transforms();
    }
    let to = if w.one_in(2) { before } else { place(w) };
    move_to(tree, leaf, to);
    ask(w, tree, child);
    ask(w, tree, id);
}

/// Changes something that decides whether shapes meet.
fn switch(w: &World, kind: &mut NodeKind) {
    if w.one_in(3) {
        return set_layers(w, kind);
    }
    let new = shape(w);
    match kind {
        NodeKind::Area2D {
            shape, monitoring, ..
        } => match w.below(2) {
            0 => *monitoring = !*monitoring,
            _ => *shape = new,
        },
        NodeKind::StaticBody2D { shape, one_way, .. } => match w.below(2) {
            0 => *one_way = !*one_way,
            _ => *shape = new,
        },
        NodeKind::CharacterBody2D(b) => b.shape = new,
        NodeKind::RigidBody2D(b) => b.shape = new,
        NodeKind::TileMapLayer(t) => t.collision_enabled = !t.collision_enabled,
        NodeKind::CollisionPolygon2D(p) => match w.below(3) {
            0 => **p = CollisionPolygon::new(outline(w)),
            1 => p.set_polygon(outline(w)),
            _ => p.disabled = !p.disabled,
        },
        NodeKind::RayCast2D(r) => {
            r.enabled = !w.one_in(4);
            r.exclude_parent = !r.exclude_parent;
        }
        _ => {}
    }
}

/// Asks about a node below `id`.
fn ask_below(w: &World, tree: &SceneTree, id: NodeId) {
    let mut at = id;
    while let Some(children) = tree.node(at).map(|n| n.children())
        && !children.is_empty()
        && (at == id || w.one_in(2))
    {
        at = children[w.below(children.len())];
    }
    ask(w, tree, at);
}

/// What is around a node, where it is right now?
fn ask(w: &World, tree: &SceneTree, id: NodeId) {
    let at = tree.global_transform(id).translation;
    let mut out = format!("ask {} {at}", short(id));
    let far = vec2(w.below(200) as f32 - 100.0, w.below(200) as f32 - 100.0);
    let mut rays = vec![
        RayQuery::new(at - vec2(80.0, 0.0), at + vec2(80.0, 0.0)),
        RayQuery::new(at - far, at + vec2(far.y, far.x)).with_areas(true),
    ];
    if w.one_in(3) {
        let mask = 1 << w.below(LAYERS);
        let ray = RayQuery::new(place(w), place(w)).with_mask(mask);
        rays.push(ray.with_areas(true).with_bodies(w.one_in(2)));
        let inside = RayQuery::new(at, at + far).with_hit_from_inside(true);
        rays.push(inside.with_exclude([id]).with_areas(true));
    }
    if w.purpose.every_kind && w.one_in(20) {
        let end = [f32::INFINITY, f32::NAN, 1e30][w.below(3)];
        rays.push(RayQuery::new(at, vec2(at.x, end)));
    }
    for ray in &rays {
        match tree.intersect_ray(ray) {
            Some(h) => write!(out, " {} {} {}", short(h.collider), h.position, h.normal),
            None => write!(out, " -"),
        }
        .unwrap();
    }
    w.write(out);
    for point in [at, at + far * 0.125] {
        let bodies = tree.intersect_point(point, u32::MAX);
        w.write(format!("  at {point} {}", list(&bodies)));
    }
}

/// Where everything is, and what it touches.
fn look(w: &World, tree: &SceneTree) {
    for id in tree.tree_order() {
        let n = tree.node(id).unwrap();
        let mut out = format!("{} {}", short(id), tree.global_transform(id));
        let bodies = tree.get_overlapping_bodies(id);
        let areas = tree.get_overlapping_areas(id);
        write!(out, " {} / {}", list(&bodies), list(&areas)).unwrap();
        match &n.kind {
            // Tile maps keep their tiles in no order.
            NodeKind::TileMapLayer(_) => {}
            kind if w.purpose.all_details => write!(out, " {kind:?}").unwrap(),
            NodeKind::RigidBody2D(b) => {
                let touching = list(b.colliding_bodies());
                let (v, sleeps) = (b.linear_velocity, b.sleeping);
                write!(out, " {v} {sleeps} {touching}").unwrap();
            }
            NodeKind::CharacterBody2D(b) => {
                let on = (b.is_on_floor(), b.is_on_wall(), b.is_on_ceiling());
                write!(out, " {} {} {on:?}", b.velocity, b.real_velocity()).unwrap();
                write!(out, " {} {}", b.floor_normal(), b.platform_velocity()).unwrap();
                for c in b.slide_collisions() {
                    write!(out, " {} {}", short(c.collider), c.normal).unwrap();
                }
            }
            NodeKind::RayCast2D(r) => {
                let hit = r.hit();
                let hit = hit.map(|h| (short(h.collider), h.position, h.normal));
                write!(out, " {hit:?}").unwrap();
            }
            _ => {}
        }
        w.write(out);
    }
}

/// One of many small things that lie around, also outside of the walls.
fn one_of_crowd(w: &World) -> Node {
    let size = 4.0 + w.below(5) as f32;
    let shape = match w.below(4) {
        0 => Shape2D::Rect {
            size: vec2(size * 3.0, size),
        },
        _ => Shape2D::Circle { radius: size * 0.5 },
    };
    let node = match w.below(8) {
        0 | 1 => Node::area("Crowd", shape),
        2 => Node::character_body("Crowd", shape),
        3 => {
            let sleeps = !w.one_in(3);
            Node::rigid_body("Crowd", shape).with_rigid(|b| b.sleeping = sleeps)
        }
        _ => Node::static_body("Crowd", shape),
    };
    let mut kind = kind_of(w, node);
    set_layers(w, &mut kind);
    if let NodeKind::Area2D { monitoring, .. } = &mut kind {
        *monitoring = w.one_in(8);
    }
    Node::new("Crowd", kind).with_position(place(w) * 3.0 - vec2(400.0, 300.0))
}

/// So many that their boxes are packed. Then some of them leave their boxes,
/// change, or are freed and their slots used again.
fn stir_crowd(w: &World, tree: &mut SceneTree) {
    let len = w.crowd.borrow().len();
    for _ in 0..if len == 0 { 0 } else { 14 } {
        let i = w.below(len);
        let id = w.crowd.borrow()[i];
        let Some(at) = tree.node(id).map(|n| n.transform.position) else {
            let parent = tree.node(tree.root()).unwrap().children().first().copied();
            let node = one_of_crowd(w);
            w.crowd.borrow_mut()[i] = tree.add_child(parent.unwrap_or(tree.root()), node);
            continue;
        };
        match w.below(8) {
            0 | 1 => tree.queue_free(id),
            2 | 3 => move_to(tree, id, place(w) * 3.0 - vec2(400.0, 300.0)),
            4 => {
                let kind = kind_of(w, one_of_crowd(w));
                tree.node_mut(id).unwrap().kind = kind;
            }
            _ => move_to(tree, id, at + vec2(w.below(9) as f32 - 4.0, 2.0)),
        }
        if w.one_in(3) {
            ask(w, tree, id);
        }
    }
}

/// Plays one scene; the log of each frame. Without `every_kind`, nothing in it
/// depends on how a system rounds sines, so that a recording holds on all: no
/// shape is turned or mirrored, and rigid bodies keep their rotation.
pub fn play(mut tree: SceneTree, seed: u64, purpose: Purpose) -> Vec<String> {
    let w: Shared = Rc::new(World::new(seed, purpose));
    tree.set_viewport_size(vec2(400.0, 300.0));
    let root = tree.root();
    // Now and then far away, where numbers are coarse.
    let far = [vec2(1e5, -7e4), vec2(-9e5, 3e5), vec2(5.0, 4e6)];
    let origin = match w.below(8) {
        i if i < far.len() && w.purpose.every_kind => far[i],
        _ => Vec2::ZERO,
    };
    let world = add(&w, &mut tree, root, Node::node2d("World"));
    move_to(&mut tree, world, origin);
    let wall =
        |name: &str, size, at| Node::static_body(name, Shape2D::Rect { size }).with_position(at);
    let floor = || wall("Floor", vec2(500.0, 20.0), vec2(200.0, 290.0));
    let watched = Shape2D::Rect {
        size: vec2(150.0, 90.0),
    };
    let still = [
        floor(),
        wall("Left", vec2(20.0, 400.0), vec2(-40.0, 100.0)),
        wall("Right", vec2(20.0, 400.0), vec2(440.0, 100.0)),
        wall("Step", vec2(80.0, 12.0), vec2(60.0, 200.0)),
        Node::area("Watch", watched)
            .with_position(vec2(230.0, 240.0))
            .with_script(Actor(w.clone()))
            .with_connection(".", "body_entered", "body_entered")
            .with_connection(".", "body_exited", "body_exited"),
    ];
    for node in still {
        add(&w, &mut tree, world, node);
    }
    // A pile, on a second floor in the same place.
    for i in 0..12 {
        let at = vec2(120.0 + (i % 4) as f32 * 15.0, 272.0 - (i / 4) as f32 * 16.0);
        let size = Vec2::splat(15.0);
        let shape = match i % 3 {
            0 => Shape2D::Circle { radius: 7.5 },
            _ => Shape2D::Rect { size },
        };
        let (every_kind, sleeps) = (w.purpose.every_kind, seed.is_multiple_of(2));
        let body = Node::rigid_body("Bo", shape).with_rigid(|b| {
            (b.lock_rotation, b.sleeping) = (!every_kind, sleeps);
        });
        add(&w, &mut tree, world, body.with_position(at));
        if i == 3 {
            add(&w, &mut tree, world, floor());
        }
    }
    for _ in 0..12 {
        add(&w, &mut tree, world, random_node(&w, 2));
    }
    // Other scenes have too few shapes to pack their boxes.
    if w.purpose.every_kind && seed % 16 == 5 {
        for _ in 0..300 {
            let id = tree.add_child(world, one_of_crowd(&w));
            w.crowd.borrow_mut().push(id);
        }
    }
    (0..FRAMES)
        .map(|frame| {
            stir_crowd(&w, &mut tree);
            // Quiet for a while, so that some bodies fall asleep.
            if !(10..=45).contains(&frame) {
                for _ in 0..w.below(3) {
                    edit(&w, &mut tree);
                }
            }
            tree.physics_step(DT);
            w.write("--".into());
            if w.one_in(2) {
                tree.process_step(DT);
            }
            look(&w, &tree);
            tree.input.end_frame();
            w.log.take()
        })
        .collect()
}
