//! Random trees of 2D and 3D nodes in each other. Scripts move, add, free,
//! rearrange and change them from inside their callbacks, and look after each
//! one where everything is: `SceneTree::global_transform_3d` must be right at
//! every moment, and what an update stores must be what was read before it.
//! Draw lists must show what the tree has at that moment, whatever was drawn
//! before.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use glam::Affine3A;
use rge_core::prelude::*;
use rge_core::{Batches3D, MAX_LIGHTS_3D, RenderScene3D, Transparency};

use super::reference::{check_current, check_stored};

const DT: f32 = 1.0 / 60.0;
const FRAMES: usize = 25;

/// The global transform of a node computed anew, from what any game can read:
/// only parents that are 3D count.
pub fn current_3d(tree: &SceneTree, id: NodeId) -> Affine3A {
    let mut locals = Vec::new();
    let mut at = Some(id);
    while let Some(t) = at.and_then(|id| tree.transform_3d(id)) {
        locals.push(Affine3A::from(t.to_affine()));
        at = at.and_then(|id| tree.node(id)?.parent());
    }
    let above = locals.into_iter().rev();
    above.reduce(|a, b| a * b).unwrap_or(Affine3A::IDENTITY)
}

/// Compares bits, so 0 is not -0; NaN is NaN.
pub fn check_current_3d(tree: &SceneTree, id: NodeId) {
    let bits = |a: Affine3A| {
        a.to_cols_array()
            .map(|x| if x.is_nan() { u32::MAX } else { x.to_bits() })
    };
    let (is, expected) = (tree.global_transform_3d(id).into(), current_3d(tree, id));
    let path = || tree.path_of(id);
    assert!(
        bits(is) == bits(expected),
        "{}: {is}, not {expected}",
        path()
    );
}

/// All nodes of the tree are where they should be in 3D, and each place is
/// stored: right after an update.
pub fn check_stored_3d(tree: &SceneTree) {
    let before = tree.counters();
    for id in tree.tree_order() {
        check_current_3d(tree, id);
    }
    let walked = tree.counters().since(before).transforms_walked;
    assert_eq!(walked, 0, "all is stored after an update");
}

struct World {
    random: Cell<u64>,
    /// Every node ever added: some are freed, some alive outside the tree.
    ids: RefCell<Vec<NodeId>>,
    nested: Cell<bool>,
    /// Some nodes may be queued for free, which cannot be asked.
    freeing: Cell<bool>,
    /// The last one that was drawn, and a copy of its world.
    drawn: RefCell<Option<(RenderScene3D, rge_core::RenderWorld3D)>>,
    batches: RefCell<Batches3D>,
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

    /// From -4 to 4, in quarters.
    fn number(&self) -> f32 {
        self.below(33) as f32 / 4.0 - 4.0
    }

    fn vec3(&self) -> Vec3 {
        vec3(self.number(), self.number(), self.number())
    }

    fn vec2(&self) -> Vec2 {
        vec2(self.number(), self.number())
    }

    fn transform(&self) -> Transform3D {
        let mut t = Transform3D::from_position(self.vec3());
        if !self.one_in(3) {
            t = Transform3D::from_euler(t.position, self.vec3());
        }
        if self.one_in(3) {
            t.scale = self.scale();
        }
        t
    }

    fn scale(&self) -> Vec3 {
        let one = || [1.0, 1.0, 0.5, 2.0, -1.0, 1.5][self.below(6)];
        // Now and then flat, which nothing brings back.
        let flat = if self.one_in(20) { 0.0 } else { 1.0 };
        vec3(one(), one(), one() * flat)
    }

    fn kind(&self) -> NodeKind {
        match self.below(15) {
            0..4 => NodeKind::Node3D,
            4 | 5 => self.mesh_kind(),
            6 => NodeKind::Camera3D(Camera3D::default()),
            7 | 8 => NodeKind::Node2D,
            9 => NodeKind::CanvasLayer {
                layer: 1,
                follow_safe_area: self.one_in(2),
            },
            10 => self.mesh_kind(),
            11 => NodeKind::OmniLight3D(OmniLight3D {
                omni_range: self.number().abs() * 4.0 + 1.0,
                light_energy: self.number().abs(),
                ..Default::default()
            }),
            12 => NodeKind::SpotLight3D(SpotLight3D {
                spot_range: self.number().abs() * 4.0 + 1.0,
                spot_angle: self.number().abs() * 30.0 + 10.0,
                light_energy: self.number().abs(),
                ..Default::default()
            }),
            13 => NodeKind::DirectionalLight3D(DirectionalLight3D::default()),
            _ => NodeKind::Node,
        }
    }

    /// Of what a scene has, had or never had.
    fn mesh(&self) -> MeshId {
        MeshId(self.below(6) as u32)
    }

    fn material(&self) -> Material3DId {
        Material3DId(self.below(6) as u32)
    }

    fn mesh_kind(&self) -> NodeKind {
        NodeKind::MeshInstance3D(MeshInstance3D {
            mesh: self.mesh(),
            material_override: self.material(),
            ..Default::default()
        })
    }

    /// Adds, changes or removes a mesh or a material.
    fn change_resource(&self, tree: &mut SceneTree) {
        let (mesh, id) = (self.mesh(), self.material());
        match self.below(9) {
            0..2 => {
                tree.meshes.add(BoxMesh {
                    material: id,
                    ..Default::default()
                });
            }
            2..4 => {
                if let Some(Mesh::Box(m)) = tree.meshes.get_mut(mesh) {
                    m.size = self.vec3();
                    m.material = id;
                }
            }
            4..6 => {
                tree.materials_3d.add(StandardMaterial3D::default());
            }
            6..8 => {
                if let Some(m) = tree.materials_3d.get_mut(id) {
                    m.albedo_color.r = self.number();
                    m.metallic = self.number().abs() / 4.0;
                    m.roughness = self.number().abs() / 4.0;
                    m.emission_enabled = self.one_in(3);
                    m.emission = if self.one_in(2) {
                        Color::RED
                    } else {
                        Color::BLACK
                    };
                    m.normal_enabled = self.one_in(3);
                    m.normal_scale = self.number() * 4.0;
                    m.normal_texture = TextureId(self.below(4) as u32);
                    m.transparency = match self.one_in(2) {
                        true => Transparency::Alpha,
                        false => Transparency::Disabled,
                    };
                }
            }
            _ if self.one_in(4) => {
                tree.meshes.remove(mesh);
                tree.materials_3d.remove(id);
            }
            _ => {}
        }
    }

    /// Draws, without an update, and compares with what any game can read.
    fn draw(&self, tree: &mut SceneTree) {
        let mut expected = Vec::new();
        let mut stack = vec![tree.root()];
        while let Some(id) = stack.pop() {
            let n = tree.node(id).expect("it is a child");
            if !n.visible {
                continue;
            }
            let transform: Affine3A = tree.global_transform_3d(id).into();
            if let Some(m) = tree.mesh_instance_3d(id)
                && m.mesh != MeshId::NONE
                && transform.is_finite()
            {
                expected.push((transform, m.mesh, m.material_override));
            }
            let children = n.children().iter().rev();
            stack.extend(children.filter(|&&c| tree.is_alive(c)));
        }
        let Some(scene) = tree.draw_list().scene_3d else {
            assert_eq!(tree.current_camera_3d(), None);
            return;
        };
        assert!(scene.lights.len() <= MAX_LIGHTS_3D);
        for l in &scene.lights {
            assert!(
                l.position.is_finite()
                    && l.light.is_finite()
                    && l.light != Vec3::ZERO
                    && l.specular.is_finite()
                    && l.specular >= 0.0
                    && l.range.is_finite()
                    && l.range > 0.0
                    && l.attenuation.is_finite()
            );
            if let Some(cone) = l.cone {
                assert!(
                    cone.direction.is_normalized()
                        && cone.angle_cos.is_finite()
                        && cone.angle_cos < 1.0
                        && cone.attenuation.is_finite()
                        && cone.attenuation > 0.0
                );
            }
        }
        let world = &scene.world;
        let instances = world.instances.iter();
        let instances: Vec<_> = instances
            .map(|i| {
                assert_eq!(i.mirrored, i.transform.matrix3.determinant() < 0.0);
                (i.transform, i.mesh, i.material_override)
            })
            .collect();
        match self.freeing.get() {
            true => expected = instances,
            false => assert_eq!(instances, expected),
        }
        // What is there is there as it is now, and nothing is missing.
        for (id, mesh) in &world.meshes {
            let now = rge_core::MeshData::build(tree.meshes.get(*id).expect("not removed"));
            assert_eq!(*mesh.data, now);
        }
        for (id, (_, material)) in &world.materials {
            assert_eq!(tree.materials_3d.get(*id), Some(material));
        }
        for (_, mesh, material) in &expected {
            let known = world.meshes.contains_key(mesh);
            assert_eq!(known, tree.meshes.get(*mesh).is_some());
            let known = world.materials.contains_key(material);
            assert_eq!(known, tree.materials_3d.get(*material).is_some());
        }
        // An order that was kept is the same as a new one.
        let mut kept = self.batches.borrow_mut();
        let mut new = Batches3D::default();
        world.batches(&scene.camera.frustum(), &mut kept);
        world.batches(&scene.camera.frustum(), &mut new);
        assert_eq!(kept.instances, new.instances);
        assert_eq!(kept.opaque, new.opaque);
        assert_eq!(kept.transparent, new.transparent);
        // Both numbers change when they must, and only then.
        if let Some((last, copy)) = self.drawn.take() {
            let versions = |w: &rge_core::RenderWorld3D| {
                let mut meshes: Vec<_> = w.meshes.iter().map(|(id, m)| (*id, m.version)).collect();
                let materials = w.materials.iter().map(|(id, (version, _))| (*id, *version));
                let mut materials: Vec<_> = materials.collect();
                meshes.sort_unstable();
                materials.sort_unstable();
                (meshes, materials)
            };
            let what = |w: &rge_core::RenderWorld3D| -> Vec<_> {
                let all = w.instances.iter();
                all.map(|i| (i.mesh, i.material_override, i.mirrored))
                    .collect()
            };
            assert_eq!(last.world.instances, copy.instances, "it was kept");
            assert_eq!(versions(&last.world), versions(&copy), "it was kept");
            // Of a material only what the order and the light go by.
            let is_emissive = |m: &StandardMaterial3D| {
                let c = m.emission;
                let bright = [c.r, c.g, c.b].iter().any(|&v| v.is_finite() && v > 0.0);
                m.emission_enabled
                    && bright
                    && m.emission_energy_multiplier.is_finite()
                    && m.emission_energy_multiplier > 0.0
            };
            let kinds = |w: &rge_core::RenderWorld3D| {
                let all = w.materials.iter();
                let kind = |m: &StandardMaterial3D| {
                    (m.transparency, m.cull_mode, m.shading_mode, is_emissive(m))
                };
                let mut kinds: Vec<_> = all.map(|(id, (_, m))| (*id, kind(m))).collect();
                kinds.sort_unstable_by_key(|(id, _)| *id);
                kinds
            };
            let same_layout = what(&copy) == what(world)
                && versions(&copy).0 == versions(world).0
                && kinds(&copy) == kinds(world);
            let same = same_layout
                && versions(&copy).1 == versions(world).1
                && copy.instances == world.instances;
            assert_eq!(copy.revision == world.revision, same);
            assert_eq!(copy.layout == world.layout, same_layout);
        }
        let copy = rge_core::RenderWorld3D::clone(world);
        if !self.one_in(3) {
            self.drawn.replace(Some((scene, copy)));
        }
    }

    /// Any node that was added, or the root.
    fn node(&self, tree: &SceneTree) -> NodeId {
        let ids = self.ids.borrow();
        if ids.is_empty() || self.one_in(15) {
            return tree.root();
        }
        // Mostly one that is alive.
        let picks = [0; 4].map(|_| ids[self.below(ids.len())]);
        let alive = picks.into_iter().find(|&id| tree.is_alive(id));
        alive.unwrap_or(picks[0])
    }

    fn check(&self, tree: &SceneTree) {
        for &id in self.ids.borrow().iter() {
            check_current_3d(tree, id);
            check_current(tree, id);
        }
    }

    /// Reads all places, updates and compares.
    fn update(&self, tree: &mut SceneTree) {
        self.check(tree);
        let all = tree.tree_order();
        let read = |t: &SceneTree| -> Vec<String> {
            let numbers = |id: &NodeId| t.global_transform_3d(*id).to_cols_array();
            all.iter()
                .map(|id| format!("{:?}", numbers(id).map(f32::to_bits)))
                .collect()
        };
        let before = read(tree);
        tree.update_transforms();
        assert_eq!(before, read(tree));
        check_stored(tree);
        check_stored_3d(tree);
        self.check(tree);
    }
}

fn random_node(w: &Shared, depth: usize) -> Node {
    let kind = w.kind();
    let mut node = match kind.is_3d() {
        true if w.one_in(4) => Node::new("N", kind),
        true => Node::new("N", kind).with_transform_3d(w.transform()),
        false => Node::new("N", kind).with_position(w.vec2()),
    };
    if w.one_in(2) {
        node = node.with_script(Actor(w.clone()));
    }
    for _ in 0..if depth > 0 { w.below(4) } else { 0 } {
        node = node.with_child(random_node(w, depth - 1));
    }
    node
}

fn add(w: &Shared, tree: &mut SceneTree, parent: NodeId) {
    let added = tree.add_child(parent, random_node(w, 2));
    let mut new = vec![added];
    while let Some(id) = new.pop() {
        w.ids.borrow_mut().push(id);
        new.extend(tree.node(id).unwrap().children());
    }
}

fn set_kind(tree: &mut SceneTree, id: NodeId, kind: NodeKind) {
    if let Some(n) = tree.node_mut(id) {
        n.kind = kind;
    }
}

fn edit(w: &Shared, tree: &mut SceneTree) {
    let (id, other) = (w.node(tree), w.node(tree));
    let mut what = w.below(30);
    // Neither grow forever nor run empty.
    match tree.node_count() {
        n if n > 60 && what < 4 => what = 4,
        n if n < 20 && what == 4 => what = 0,
        _ => {}
    }
    match what {
        0..4 if tree.is_alive(id) => add(w, tree, id),
        4 => {
            w.freeing.set(true);
            tree.queue_free(id);
        }
        5..8 => tree.reparent(id, other),
        8 | 9 => set_kind(tree, id, w.kind()),
        // Something looks at the node, or at one near it, while it is of another
        // kind, but no update does.
        10 => {
            if let Some(old) = tree.node(id).map(|n| n.kind.clone()) {
                set_kind(tree, id, w.kind());
                w.check(tree);
                if w.one_in(2) {
                    tree.reparent(other, id);
                }
                set_kind(tree, id, old);
            }
        }
        11 => {
            if let Some(n) = tree.node_mut(id) {
                n.transform.position = w.vec2();
            }
        }
        // Places are out of date for a moment, or for longer.
        12 => {
            let sizes = [vec2(300.0, 200.0), vec2(200.0, 300.0)];
            tree.set_viewport_size(sizes[w.below(2)]);
        }
        13 => {
            let safe = Rect2::new(vec2(10.0, 10.0), vec2(150.0, 150.0));
            tree.set_window_safe_area(w.one_in(2).then_some(safe));
        }
        14 => w.update(tree),
        15 => tree.move_child(id, 0),
        24..26 => w.draw(tree),
        26 | 27 => w.change_resource(tree),
        28 => {
            if let Some(m) = tree.mesh_instance_3d_mut(id) {
                (m.mesh, m.material_override) = (w.mesh(), w.material());
            }
        }
        29 => {
            if let Some(n) = tree.node_mut(id) {
                n.visible = !n.visible || !w.one_in(3);
            }
        }
        _ => change(w, tree, id),
    }
}

/// Changes a 3D transform in one of the ways that there are.
fn change(w: &World, tree: &mut SceneTree, id: NodeId) {
    if tree.transform_3d(id).is_none() {
        return;
    }
    match w.below(9) {
        0 => tree.transform_3d_mut(id).unwrap().position = w.vec3(),
        1 => tree.transform_3d_mut(id).unwrap().scale = w.scale(),
        2 => {
            let same = tree.transform_3d(id).unwrap();
            tree.set_transform_3d(id, same);
        }
        3 => tree.set_transform_3d(id, w.transform()),
        4 => {
            let degrees = w.vec3() * 90.0;
            tree.set_rotation_degrees_3d(id, degrees);
            assert_eq!(tree.rotation_degrees_3d(id), degrees);
        }
        5 => {
            let global = w.transform().to_affine();
            changes_if(tree, id, |t| t.set_global_transform_3d(id, global));
        }
        6 => {
            let position = w.vec3();
            changes_if(tree, id, |t| t.set_global_position_3d(id, position));
        }
        7 => {
            let global = tree.global_transform_3d(w.node(tree));
            changes_if(tree, id, |t| t.set_global_transform_3d(id, global));
        }
        _ => {
            let (target, up) = (w.vec3(), w.vec3());
            changes_if(tree, id, |t| t.look_at_3d(id, target, up));
        }
    }
}

/// What returns false changes nothing.
fn changes_if(tree: &mut SceneTree, id: NodeId, f: impl FnOnce(&mut SceneTree) -> bool) {
    let before = tree.transform_3d(id);
    if !f(tree) {
        assert_eq!(tree.transform_3d(id), before);
    }
}

struct Actor(Shared);

impl Actor {
    fn act(&self, ctx: &mut Ctx, one_in: usize) {
        if self.0.one_in(one_in) {
            edit(&self.0, ctx.tree);
            self.0.check(ctx.tree);
        }
    }
}

impl Script for Actor {
    fn ready(&mut self, ctx: &mut Ctx) {
        self.act(ctx, 6);
    }

    fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
        self.act(ctx, 4);
        let w = &self.0;
        if !w.nested.get() && w.one_in(60) {
            w.nested.set(true);
            match w.below(3) {
                0 => ctx.tree.flush_ready(),
                1 => {
                    ctx.tree.process_step(DT);
                    check_stored_3d(ctx.tree);
                }
                _ => ctx.tree.physics_step(DT),
            }
            w.check(ctx.tree);
            w.nested.set(false);
        }
    }

    fn physics_process(&mut self, ctx: &mut Ctx, _delta: f32) {
        self.act(ctx, 4);
    }

    fn exit_tree(&mut self, ctx: &mut Ctx) {
        // What it adds below itself stays behind, outside the tree.
        if self.0.one_in(4) {
            add(&self.0, ctx.tree, ctx.id);
        }
        self.act(ctx, 3);
    }
}

/// Plays one scene and checks it at every moment.
pub fn play(seed: u64) {
    let w: Shared = Rc::new(World {
        random: Cell::new(0x9e37_79b9_7f4a_7c15 ^ (seed + 1).wrapping_mul(0xd134_2543_de82_ef95)),
        ids: RefCell::default(),
        nested: Cell::new(false),
        freeing: Cell::new(false),
        drawn: RefCell::default(),
        batches: RefCell::default(),
    });
    let mut tree = SceneTree::new();
    for _ in 0..12 {
        w.change_resource(&mut tree);
    }
    let root = tree.root();
    if w.one_in(3) {
        // A root that has a place itself.
        set_kind(&mut tree, root, NodeKind::Node3D);
        tree.set_transform_3d(root, w.transform());
    }
    for _ in 0..6 {
        add(&w, &mut tree, root);
        w.check(&tree);
    }
    for _ in 0..FRAMES {
        for _ in 0..w.below(4) {
            edit(&w, &mut tree);
            w.check(&tree);
        }
        tree.physics_step(DT);
        w.check(&tree);
        if w.one_in(2) {
            w.update(&mut tree);
        }
        tree.process_step(DT);
        check_stored(&tree);
        check_stored_3d(&tree);
        w.check(&tree);
        w.freeing.set(false);
        if !w.one_in(3) {
            w.draw(&mut tree);
        }
    }
}
