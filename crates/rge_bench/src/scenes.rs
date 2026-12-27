//! The benchmark scenes. Sizes are parameters, so that tests can use small
//! ones. `tools/godot_bench/scenes.gd` mirrors every number in here.

use rge_core::prelude::*;
use rge_core::{
    AmbientLightSource, RayQuery, TextureChannel, TileCollision, TileMapLayer, TileSet,
};

/// The window all scenes are drawn in.
pub const WINDOW: Vec2 = vec2(1280.0, 720.0);

const GRAVITY: f32 = 980.0;

fn empty() -> SceneTree {
    let mut tree = SceneTree::new();
    tree.set_window_size(WINDOW, 1.0);
    tree
}

/// Adds `count` nodes in groups of 100, because adding many children to one
/// parent is a benchmark of its own ([`crowd`]).
fn add_grouped(tree: &mut SceneTree, count: usize, node: impl Fn(usize) -> Node) {
    let root = tree.root();
    for (g, first) in (0..count).step_by(100).enumerate() {
        let children = (first..count.min(first + 100)).map(&node);
        tree.add_child(
            root,
            Node::node2d(format!("Group{g}")).with_children(children),
        );
    }
}

/// `count` nodes that do nothing.
pub fn idle_nodes(count: usize) -> SceneTree {
    let mut tree = empty();
    add_grouped(&mut tree, count, |i| {
        Node::node2d(format!("N{i}")).with_position(vec2((i % 100) as f32, (i / 100) as f32))
    });
    tree
}

/// Turns around its starting point.
struct Orbit {
    center: Vec2,
    angle: f32,
}

impl Script for Orbit {
    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        self.angle += delta;
        ctx.set_position(self.center + Vec2::from_angle(self.angle) * 10.0);
    }
}

/// `count` nodes, each moved by a script of its own every frame.
pub fn moving_nodes(count: usize) -> SceneTree {
    let mut tree = empty();
    add_grouped(&mut tree, count, |i| {
        let center = vec2((i % 100) as f32 * 12.0, (i / 100) as f32 * 7.0);
        Node::node2d(format!("N{i}"))
            .with_position(center)
            .with_script(Orbit {
                center,
                angle: i as f32,
            })
    });
    tree
}

/// The same as [`idle_nodes`] in 3D.
pub fn idle_nodes_3d(count: usize) -> SceneTree {
    let mut tree = empty();
    add_grouped_3d(&mut tree, count, |i| {
        let at = vec3((i % 100) as f32, 0.0, (i / 100) as f32);
        Node::new(format!("N{i}"), NodeKind::Node3D).with_position_3d(at)
    });
    tree
}

fn add_grouped_3d(tree: &mut SceneTree, count: usize, node: impl Fn(usize) -> Node) {
    let root = tree.root();
    for (g, first) in (0..count).step_by(100).enumerate() {
        let children = (first..count.min(first + 100)).map(&node);
        let group = Node::new(format!("Group{g}"), NodeKind::Node3D);
        tree.add_child(root, group.with_children(children));
    }
}

/// Turns around its starting point, on the ground.
struct Orbit3D {
    center: Vec3,
    angle: f32,
}

impl Script for Orbit3D {
    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        self.angle += delta;
        let (sin, cos) = self.angle.sin_cos();
        ctx.transform_3d_mut().position = self.center + vec3(cos, 0.0, sin) * 10.0;
    }
}

/// The same as [`moving_nodes`] in 3D.
pub fn moving_nodes_3d(count: usize) -> SceneTree {
    let mut tree = empty();
    add_grouped_3d(&mut tree, count, |i| {
        let center = vec3((i % 100) as f32 * 12.0, 0.0, (i / 100) as f32 * 7.0);
        let angle = i as f32;
        Node::new(format!("N{i}"), NodeKind::Node3D)
            .with_position_3d(center)
            .with_script(Orbit3D { center, angle })
    });
    tree
}

/// `count` 3D nodes that do nothing, below one that moves.
pub fn moving_parent_3d(count: usize) -> SceneTree {
    let mut tree = empty();
    let children = (0..count).map(|i| {
        let at = vec3((i % 100) as f32, 0.0, (i / 100) as f32);
        Node::new(format!("N{i}"), NodeKind::Node3D).with_position_3d(at)
    });
    let parent = Node::new("Parent", NodeKind::Node3D)
        .with_script(Orbit3D {
            center: Vec3::ZERO,
            angle: 0.0,
        })
        .with_children(children);
    let root = tree.root();
    tree.add_child(root, parent);
    tree
}

enum Maps {
    None,
    Normal,
    Material,
}

/// `count` boxes in rows of 100, 2 metres apart around the middle, with one mesh
/// and four materials, below a sun. `camera` looks at them.
fn meshes(
    count: usize,
    camera: Node,
    maps: Maps,
    node: impl Fn(usize, Vec3, Node) -> Node,
) -> SceneTree {
    let mut tree = empty();
    let root = tree.root();
    let environment = Environment {
        ambient_light_source: AmbientLightSource::Color,
        ambient_light_color: Color::rgb(0.3, 0.35, 0.4),
        ..Default::default()
    };
    let sun = Node::directional_light_3d("Sun", DirectionalLight3D::default());
    for node in [
        camera,
        sun.with_rotation_degrees_3d(vec3(-50.0, 30.0, 0.0)),
        Node::world_environment("World", environment),
    ] {
        tree.add_child(root, node);
    }
    let cube = tree.meshes.add(BoxMesh::default());
    let normals = !matches!(maps, Maps::None);
    let normal_texture = if normals {
        let a = [204, 128, 230, 255];
        let b = [51, 128, 230, 255];
        tree.textures.checkerboard(64, 8, a, b)
    } else {
        TextureId::WHITE
    };
    let mut surface = StandardMaterial3D {
        normal_enabled: normals,
        normal_texture,
        ..Default::default()
    };
    if matches!(maps, Maps::Material) {
        let numbers = tree
            .textures
            .checkerboard(64, 8, [0, 144, 205, 255], [0, 224, 40, 255]);
        surface.metallic = 0.9;
        surface.metallic_texture = numbers;
        surface.metallic_texture_channel = TextureChannel::Blue;
        surface.roughness_texture = numbers;
        surface.roughness_texture_channel = TextureChannel::Green;
        surface.emission_enabled = true;
        surface.emission_texture = tree.textures.checkerboard(64, 8, [42, 75, 95, 255], [0; 4]);
        surface.transparency = Transparency::AlphaScissor;
        surface.albedo_texture = tree
            .textures
            .checkerboard(64, 16, [255; 4], [255, 255, 255, 90]);
    }
    let materials = [0xd06050, 0x60b070, 0x5080d0, 0xd0b050].map(|color| {
        tree.materials_3d.add(StandardMaterial3D {
            albedo_color: Color::hex(color),
            ..surface.clone()
        })
    });
    let rows = count.div_ceil(100);
    add_grouped_3d(&mut tree, count, |i| {
        let place = vec3((i % 100) as f32, 0.0, (i / 100) as f32);
        let at = (place - vec3(99.0, 0.0, rows as f32 - 1.0) / 2.0) * 2.0;
        let mesh = Node::mesh_instance_3d(format!("M{i}"), cube)
            .with_material_override(materials[i % 4])
            .with_position_3d(at);
        node(i, at, mesh)
    });
    tree
}

/// Sees all of them, from above.
fn resting_camera() -> Node {
    Node::camera_3d("Camera", Camera3D::default())
        .with_position_3d(vec3(0.0, 150.0, 130.0))
        .with_rotation_degrees_3d(vec3(-55.0, 0.0, 0.0))
}

/// `count` boxes that do nothing, all seen.
pub fn meshes_3d(count: usize) -> SceneTree {
    meshes(count, resting_camera(), Maps::None, |_, _, node| node)
}

/// The boxes of [`meshes_3d`] with one normal map for all four materials.
pub fn normal_maps_3d(count: usize) -> SceneTree {
    meshes(count, resting_camera(), Maps::Normal, |_, _, node| node)
}

/// The same four materials with cutouts, emission and packed roughness and metal.
pub fn material_maps_3d(count: usize) -> SceneTree {
    meshes(count, resting_camera(), Maps::Material, |_, _, node| node)
}

/// Turns by one degree per frame.
struct Turn;

impl Script for Turn {
    fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
        let turn = Quat::from_rotation_y(1f32.to_radians());
        let rotation = &mut ctx.transform_3d_mut().rotation;
        *rotation = (turn * *rotation).normalize();
    }
}

/// The boxes of [`meshes_3d`], around a camera that turns.
pub fn meshes_3d_around(count: usize) -> SceneTree {
    let camera = Node::camera_3d("Camera", Camera3D::default())
        .with_position_3d(vec3(0.0, 5.0, 0.0))
        .with_script(Turn);
    meshes(count, camera, Maps::None, |_, _, node| node)
}

/// The boxes of [`meshes_3d`], each moved by a script of its own every frame.
pub fn moving_meshes_3d(count: usize) -> SceneTree {
    meshes(count, resting_camera(), Maps::None, |i, center, node| {
        let angle = i as f32;
        node.with_script(Orbit3D { center, angle })
    })
}

/// Moving boxes, so that the four parts of a sun or the seven views of two
/// lamps need drawing every frame.
pub fn shadows_3d(count: usize, lamps: bool) -> SceneTree {
    let mut tree = moving_meshes_3d(count);
    tree.directional_shadow_size = 2048;
    tree.positional_shadow_size = 2048;
    let sun = tree.get_node("Sun").unwrap();
    let light = tree.directional_light_3d_mut(sun).unwrap();
    light.shadow_enabled = !lamps;
    light.directional_shadow_max_distance = 300.0;
    if lamps {
        let root = tree.root();
        tree.node_mut(sun).unwrap().visible = false;
        let omni = OmniLight3D {
            shadow_enabled: true,
            omni_range: 120.0,
            omni_attenuation: 0.0,
            ..Default::default()
        };
        let spot = SpotLight3D {
            shadow_enabled: true,
            spot_range: 140.0,
            spot_attenuation: 0.0,
            ..Default::default()
        };
        tree.add_child(
            root,
            Node::omni_light_3d("Lamp", omni).with_position_3d(vec3(-20.0, 10.0, 0.0)),
        );
        tree.add_child(
            root,
            Node::spot_light_3d("Spot", spot)
                .with_position_3d(vec3(20.0, 80.0, 0.0))
                .with_rotation_degrees_3d(vec3(-90.0, 0.0, 0.0)),
        );
    }
    tree
}

/// An empty node that takes a crowd of children.
pub fn crowd() -> (SceneTree, NodeId) {
    let mut tree = empty();
    let root = tree.root();
    let parent = tree.add_child(root, Node::node2d("Crowd"));
    (tree, parent)
}

/// A child for [`crowd`]: with a name of its own, or named like all the others
/// (so that the engine has to find a free name).
pub fn crowd_member(i: usize, own_name: bool) -> Node {
    if own_name {
        Node::node2d(format!("N{i}"))
    } else {
        Node::node2d("Enemy")
    }
}

/// `count` circles and boxes that fall into a pit and pile up.
pub fn rigid_bodies(count: usize) -> SceneTree {
    let mut tree = empty();
    let root = tree.root();
    let wall =
        |name: &str, size, at| Node::static_body(name, Shape2D::Rect { size }).with_position(at);
    tree.add_child(root, wall("Floor", vec2(1280.0, 40.0), vec2(640.0, 700.0)));
    tree.add_child(root, wall("Left", vec2(40.0, 4000.0), vec2(20.0, -1300.0)));
    tree.add_child(
        root,
        wall("Right", vec2(40.0, 4000.0), vec2(1260.0, -1300.0)),
    );
    add_grouped(&mut tree, count, |i| {
        let shape = if i.is_multiple_of(2) {
            Shape2D::Circle { radius: 8.0 }
        } else {
            Shape2D::Rect {
                size: vec2(14.0, 14.0),
            }
        };
        // Rows of 50, every other one shifted so that they do not stack neatly.
        let (column, row) = ((i % 50) as f32, i / 50);
        let shift = if row.is_multiple_of(2) { 0.0 } else { 7.0 };
        let at = vec2(100.0 + column * 22.0 + shift, 660.0 - row as f32 * 22.0);
        Node::rigid_body(format!("B{i}"), shape).with_position(at)
    });
    tree
}

/// Boxes fall in ten-by-ten layers. Each layer lands on the one below.
pub fn rigid_bodies_3d(count: usize) -> SceneTree {
    let mut tree = empty();
    let root = tree.root();
    tree.add_child(
        root,
        Node::static_body_3d("Floor", Shape3D::world_boundary()),
    );
    add_grouped(&mut tree, count, |i| {
        let layer = i / 100;
        let at = vec3(
            (i % 10) as f32 * 1.5,
            1.0 + layer as f32 * 1.25,
            (i / 10 % 10) as f32 * 1.5,
        );
        Node::rigid_body_3d(format!("B{i}"), RigidBody3D::default()).with_position_3d(at)
    });
    tree
}

struct Walker3D;

impl Script for Walker3D {
    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        let at = ctx.tree.global_position_3d(ctx.id);
        let b = ctx.tree.character_body_3d_mut(ctx.id).unwrap();
        if at.x <= 1.0 {
            b.velocity.x = 3.0;
        }
        if at.x >= 19.0 {
            b.velocity.x = -3.0;
        }
        b.velocity.y -= 9.8 * delta;
        ctx.tree.move_and_slide_3d(ctx.id, delta);
    }
}

/// One walker per lane, crossing seams between ten floor tiles.
pub fn characters_3d(count: usize) -> SceneTree {
    let mut tree = empty();
    let lane = |i: usize| vec3(0.0, (i / 20) as f32 * 4.0, (i % 20) as f32 * 3.0);
    add_grouped(&mut tree, count * 10, |i| {
        let at = lane(i / 10) + vec3(1.0 + 2.0 * (i % 10) as f32, -0.5, 0.0);
        Node::static_body_3d(format!("Tile{i}"), Shape3D::new_box(vec3(2.0, 1.0, 2.0)))
            .with_position_3d(at)
    });
    add_grouped(&mut tree, count, |i| {
        let mut body = CharacterBody3D::default();
        body.velocity.x = 3.0;
        let at = lane(i) + vec3(1.0 + (i % 18) as f32, 1.0, 0.0);
        Node::character_body_3d(format!("Walker{i}"), body)
            .with_position_3d(at)
            .with_script(Walker3D)
    });
    tree
}

/// Walks, falls, and turns around at walls.
struct Walker {
    speed: f32,
}

impl Script for Walker {
    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        let body = ctx.body();
        body.velocity.x = self.speed;
        body.velocity.y += GRAVITY * delta;
        ctx.move_and_slide(delta);
        if ctx.body().is_on_wall() {
            self.speed = -self.speed;
        }
    }
}

fn walker(i: usize, at: Vec2) -> Node {
    let size = vec2(10.0, 16.0);
    // On layer 2, looking at layer 1: characters pass through each other.
    Node::character_body(format!("C{i}"), Shape2D::Rect { size })
        .with_position(at)
        .with_collision_layer(2)
        .with_collision_mask(1)
        .with_script(Walker {
            speed: if i.is_multiple_of(2) { 60.0 } else { -60.0 },
        })
}

/// `count` characters that walk on 100 platforms between walls.
pub fn characters(count: usize) -> SceneTree {
    let mut tree = empty();
    // Ten columns of ten floors, each with a wall at its end.
    add_grouped(&mut tree, 200, |i| {
        let (column, row) = ((i / 2 % 10) as f32, (i / 20) as f32);
        let corner = vec2(column * 200.0, row * 70.0 + 60.0);
        let (size, at) = if i.is_multiple_of(2) {
            (vec2(200.0, 10.0), corner + vec2(100.0, 5.0))
        } else {
            (vec2(10.0, 60.0), corner + vec2(5.0, -30.0))
        };
        Node::static_body(format!("S{i}"), Shape2D::Rect { size }).with_position(at)
    });
    let root = tree.root();
    let size = vec2(10.0, 700.0);
    let end = Node::static_body("End", Shape2D::Rect { size }).with_position(vec2(2005.0, 350.0));
    tree.add_child(root, end);
    add_grouped(&mut tree, count, |i| {
        let platform = i % 100;
        let (column, row) = ((platform % 10) as f32, (platform / 10) as f32);
        let along = 20.0 + (i / 100 % 10) as f32 * 17.0;
        walker(i, vec2(column * 200.0 + along, row * 70.0 + 50.0))
    });
    tree
}

/// Casts rays in all directions every physics step.
struct RayCaster {
    rays: usize,
    hits: usize,
    turn: f32,
}

impl Script for RayCaster {
    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        self.turn += delta;
        self.hits = 0;
        for i in 0..self.rays {
            let from = vec2((i % 100) as f32 * 12.8, (i / 100 % 100) as f32 * 7.2);
            let to = from + Vec2::from_angle(i as f32 + self.turn) * 200.0;
            if ctx.tree.intersect_ray(&RayQuery::new(from, to)).is_some() {
                self.hits += 1;
            }
        }
    }
}

/// `rays` rays of 200 pixels per physics step among `bodies` static circles.
pub fn ray_casts(rays: usize, bodies: usize) -> SceneTree {
    let mut tree = empty();
    add_grouped(&mut tree, bodies, |i| {
        let at = vec2((i % 40) as f32 * 32.0 + 16.0, (i / 40) as f32 * 28.0 + 14.0);
        Node::static_body(format!("S{i}"), Shape2D::Circle { radius: 6.0 }).with_position(at)
    });
    let caster = RayCaster {
        rays,
        hits: 0,
        turn: 0.0,
    };
    let root = tree.root();
    tree.add_child(root, Node::node2d("RayCaster").with_script(caster));
    tree
}

/// `count` sprites in moving groups of 100. Each group uses one of 4 textures.
pub fn sprites(count: usize) -> SceneTree {
    let mut tree = empty();
    let textures =
        [[255, 90, 90], [90, 255, 90], [90, 90, 255], [255, 255, 90]].map(|[r, g, b]| {
            tree.textures
                .checkerboard(16, 4, [r, g, b, 255], [40, 40, 40, 255])
        });
    let root = tree.root();
    for (g, first) in (0..count).step_by(100).enumerate() {
        let center = vec2((g % 20) as f32 * 60.0 + 20.0, (g / 20) as f32 * 70.0 + 20.0);
        let children = (first..count.min(first + 100)).map(|i| {
            let at = vec2((i % 10) as f32 * 6.0, (i / 10 % 10) as f32 * 7.0);
            Node::sprite(format!("S{i}"), textures[g % 4], vec2(16.0, 16.0)).with_position(at)
        });
        let group = Node::node2d(format!("Group{g}"))
            .with_position(center)
            .with_script(Orbit {
                center,
                angle: g as f32,
            })
            .with_children(children);
        tree.add_child(root, group);
    }
    tree
}

/// Moves the camera over the map.
struct Scroll;

impl Script for Scroll {
    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        ctx.translate(vec2(300.0, 200.0) * delta);
    }
}

/// A map of `side` x `side` filled cells of 16 pixels and a camera that scrolls
/// over it.
pub fn tile_map(side: i32) -> SceneTree {
    let mut tree = empty();
    let mut layer = new_layer(&mut tree, false);
    for y in 0..side {
        for x in 0..side {
            layer.set_cell((x, y), (((x * 7 + y * 3) % 4) as u32, 0));
        }
    }
    let root = tree.root();
    tree.add_child(root, Node::tilemap("Map", layer));
    let camera = Node::camera("Camera")
        .with_position(WINDOW)
        .with_script(Scroll);
    tree.add_child(root, camera);
    tree
}

/// A map with floors that have gaps, `side` x `side` cells, and `count`
/// characters that walk on them.
pub fn tile_map_characters(side: i32, count: usize) -> SceneTree {
    let mut tree = empty();
    let mut layer = new_layer(&mut tree, true);
    for y in (9..side).step_by(10) {
        for x in 0..side {
            // Floors of 18 cells, a step at each end, then a gap of 2.
            if x % 20 < 18 {
                layer.set_cell((x, y), (0, 0));
            }
            if x % 20 == 0 || x % 20 == 17 {
                layer.set_cell((x, y - 1), (0, 0));
            }
        }
    }
    let root = tree.root();
    tree.add_child(root, Node::tilemap("Map", layer));
    let columns = (side / 20).max(1) as usize;
    let rows = (side / 10).max(1) as usize;
    add_grouped(&mut tree, count, |i| {
        let (column, row) = (i % columns, i / columns % rows);
        let floor = vec2(column as f32 * 320.0, row as f32 * 160.0 + 144.0);
        walker(i, floor + vec2(144.0, -8.0))
    });
    tree
}

/// An empty layer with four tiles of 16 pixels.
fn new_layer(tree: &mut SceneTree, solid: bool) -> TileMapLayer {
    let (a, b) = ([90, 160, 90, 255], [70, 130, 70, 255]);
    let texture = tree.textures.checkerboard(64, 16, a, b);
    let mut tiles = TileSet::new(texture, (16, 16), (64, 64));
    if solid {
        for x in 0..4 {
            tiles = tiles.with_collision((x, 0), TileCollision::Solid);
        }
    }
    TileMapLayer::new(tiles)
}
