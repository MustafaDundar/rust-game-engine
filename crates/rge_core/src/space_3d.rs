//! Finds the 3D bodies in a part of the world.

use std::cell::Ref;

use std::collections::HashMap;

use glam::{Affine3A, IVec3, Vec3};

use crate::lists::Tag;
use crate::shapes_3d::{Shape3D, WorldShape3D};
use crate::touched::SPACE_3D;
use crate::{NodeId, NodeKind, SceneTree};

/// What is kept to find bodies fast.
#[derive(Default)]
pub(crate) struct Space3D {
    active: bool,
    noted: Vec<u32>,
    bodies: HashMap<u32, Indexed>,
    grids: Vec<Grid>,
    endless: Vec<Leaf>,
    /// Where noted nodes with children last put them. `None`: does not move them.
    above: HashMap<u32, Option<Affine3A>>,
    // A character may have refreshed the index since the last rigid step.
    pub(crate) revision: u64,
    #[cfg(test)]
    pub is_checked: bool,
}

struct Indexed {
    solid: Solid3D,
    cell: Option<(usize, IVec3)>,
    offset: usize,
}

type Grid = HashMap<IVec3, Vec<Leaf>>;

#[derive(Clone, Copy)]
struct Leaf {
    slot: u32,
    min: Vec3,
    max: Vec3,
}

/// A body as others meet it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Solid3D {
    pub id: NodeId,
    pub shape: WorldShape3D,
    pub layer: u32,
    pub mask: u32,
    pub friction: f32,
    pub bounce: f32,
}

impl NodeKind {
    /// Shape, layer, mask, friction and bounce of a 3D body.
    fn body_3d(&self) -> Option<(&Shape3D, u32, u32, f32, f32)> {
        Some(match self {
            NodeKind::StaticBody3D(b) => (
                &b.shape,
                b.collision_layer,
                b.collision_mask,
                b.friction,
                b.bounce,
            ),
            NodeKind::RigidBody3D(b) => (
                &b.shape,
                b.collision_layer,
                b.collision_mask,
                b.friction,
                b.bounce,
            ),
            NodeKind::CharacterBody3D(b) => {
                (&b.shape, b.collision_layer, b.collision_mask, 1.0, 0.0)
            }
            _ => return None,
        })
    }
}

impl SceneTree {
    /// The body as it is now. `None` if it is none, has no size, or is not in
    /// the game yet or any more.
    pub(crate) fn solid_3d(&self, id: NodeId) -> Option<Solid3D> {
        let node = self.node(id)?;
        if !node.is_ready || node.queued_for_free {
            return None;
        }
        let (shape, layer, mask, friction, bounce) = node.kind.body_3d()?;
        Some(Solid3D {
            id,
            shape: WorldShape3D::new(shape, &self.global_transform_3d(id))?,
            layer,
            mask,
            friction,
            bounce,
        })
    }

    /// Until the first query there is no index to keep up to date.
    #[inline]
    pub(crate) fn note_space_3d(&mut self, id: NodeId) {
        let space = self.space_3d.get_mut();
        if space.active && self.touched.add(id.index, SPACE_3D) != 0 {
            space.noted.push(id.index);
        }
    }

    /// A read borrow keeps the index current for a whole batch of queries.
    /// Nothing can change through a shared reference to the tree.
    pub(crate) fn space_for_step(&self) -> Ref<'_, Space3D> {
        if let Ok(mut space) = self.space_3d.try_borrow_mut() {
            space.update(self);
        }
        self.space_3d.borrow()
    }

    /// All bodies whose box touches the one from `min` to `max`, in tree order.
    pub(crate) fn solids_near_3d(&self, min: Vec3, max: Vec3, mut found: impl FnMut(Solid3D)) {
        let space = self.space_for_step();
        let mut slots = Vec::new();
        space.near(self, min, max, &mut slots);
        slots.sort_unstable_by_key(|&slot| self.order.key(slot));
        #[cfg(test)]
        if space.is_checked {
            let before = self.counters();
            let mut expected = vec![];
            self.scan(min, max, |s| expected.push(s));
            let got: Vec<_> = slots.iter().map(|i| space.bodies[i].solid).collect();
            assert_eq!(got, expected);
            self.totals.set(before);
        }
        for slot in slots {
            found(space.bodies[&slot].solid);
        }
    }

    #[cfg(test)]
    fn scan(&self, min: Vec3, max: Vec3, mut found: impl FnMut(Solid3D)) {
        for id in self.tree_order() {
            let Some(solid) = self.solid_3d(id) else {
                continue;
            };
            let (a, b) = solid.shape.bounds();
            if a.cmple(max).all() && b.cmpge(min).all() {
                found(solid);
            }
        }
    }
}

impl Space3D {
    /// Candidates for integration, in the same order as the tree.
    pub(crate) fn movers<'a>(
        &'a self,
        tree: &'a SceneTree,
        ids: &'a [NodeId],
    ) -> impl Iterator<Item = Solid3D> + 'a {
        ids.iter().filter_map(|&id| {
            let b = tree.rigid_body_3d(id)?;
            if b.freeze
                || b.mass <= 0.0
                || !b.mass.is_finite()
                || b.shape.kind == crate::ShapeKind3D::WorldBoundary
            {
                return None;
            }
            Some(self.bodies.get(&id.index)?.solid)
        })
    }

    fn update(&mut self, tree: &SceneTree) {
        if !self.active {
            self.active = true;
            let kinds = [Tag::StaticBody3D, Tag::RigidBody3D, Tag::CharacterBody3D];
            for &id in tree.nodes_of(kinds).iter() {
                self.place(id.index, tree.solid_3d(id));
            }
            return;
        }

        // A changed ancestor can move a whole branch. Keep the bits set
        // until the end so overlapping branches visit each node only once.
        let mut at = 0;
        while at < self.noted.len() {
            let slot = self.noted[at];
            at += 1;
            let node = tree.node_at(slot).filter(|_| tree.order.is_in_tree(slot));
            if node.is_none_or(|(_, n)| n.children().is_empty()) {
                self.above.remove(&slot);
            }
            let solid = node.and_then(|(id, node)| {
                // Scripts look at their node all the time: only a node that is
                // elsewhere, or began or ceased to be 3D, moves its children.
                if !node.children().is_empty() {
                    let place = node.kind.is_3d().then(|| tree.global_3d(id));
                    if self.above.insert(slot, place) != Some(place) {
                        for &child in node.children() {
                            if !tree.touched.has(child.index, SPACE_3D) && tree.is_3d(child) {
                                tree.touched.put(child.index, SPACE_3D);
                                self.noted.push(child.index);
                            }
                        }
                    }
                }
                tree.solid_3d(id)
            });
            self.place(slot, solid);
        }
        tree.totals.add_nodes(at);
        for slot in self.noted.drain(..) {
            tree.touched.remove(slot, SPACE_3D);
        }
    }

    fn place(&mut self, slot: u32, solid: Option<Solid3D>) {
        let next = solid.map(|s| {
            let (min, max) = s.shape.bounds();
            (s, cell(min, max), Leaf { slot, min, max })
        });
        if let Some(old) = self.bodies.get_mut(&slot) {
            self.revision = self.revision.wrapping_add(1);
            let bucket = match old.cell {
                None => &mut self.endless,
                Some((level, key)) => self.grids[level].get_mut(&key).expect("occupied cell"),
            };
            if let Some((solid, cell, leaf)) = next
                && old.cell == cell
            {
                old.solid = solid;
                bucket[old.offset] = leaf;
                return;
            }
            let old = self.bodies.remove(&slot).expect("indexed body");
            bucket.swap_remove(old.offset);
            if let Some(other) = bucket.get(old.offset) {
                self.bodies
                    .get_mut(&other.slot)
                    .expect("indexed body")
                    .offset = old.offset;
            }
            if bucket.is_empty()
                && let Some((level, key)) = old.cell
            {
                self.grids[level].remove(&key);
            }
        }
        if let Some((solid, cell, leaf)) = next {
            self.revision = self.revision.wrapping_add(1);
            let bucket = match cell {
                None => &mut self.endless,
                Some((level, key)) => {
                    if self.grids.len() <= level {
                        self.grids.resize_with(level + 1, Grid::new);
                    }
                    self.grids[level].entry(key).or_default()
                }
            };
            self.bodies.insert(
                slot,
                Indexed {
                    solid,
                    cell,
                    offset: bucket.len(),
                },
            );
            bucket.push(leaf);
        }
    }

    fn near(&self, tree: &SceneTree, min: Vec3, max: Vec3, slots: &mut Vec<u32>) {
        let mut tested = 0;
        let mut check = |bucket: &[Leaf]| {
            tested += bucket.len();
            for leaf in bucket {
                if leaf.min.cmple(max).all() && leaf.max.cmpge(min).all() {
                    slots.push(leaf.slot);
                }
            }
        };
        check(&self.endless);
        for (level, grid) in self.grids.iter().enumerate() {
            if grid.is_empty() {
                continue;
            }
            let size = side(level);
            let lo = (min / size).floor().as_ivec3().saturating_sub(IVec3::ONE);
            let hi = (max / size).floor().as_ivec3();
            let count = (hi.as_i64vec3() - lo.as_i64vec3() + 1)
                .to_array()
                .into_iter()
                .fold(1i64, i64::saturating_mul);
            // A long sweep can span far more empty cells than occupied ones.
            if count > grid.len().max(32) as i64 || !min.cmple(max).all() {
                for (&key, bucket) in grid {
                    if key.cmpge(lo).all() && key.cmple(hi).all() {
                        check(bucket);
                    }
                }
            } else {
                for x in lo.x..=hi.x {
                    for y in lo.y..=hi.y {
                        for z in lo.z..=hi.z {
                            if let Some(bucket) = grid.get(&IVec3::new(x, y, z)) {
                                check(bucket);
                            }
                        }
                    }
                }
            }
        }
        tree.totals.add_boxes(tested);
    }
}

// Each grid doubles the cell size, starting at two metres.
fn side(level: usize) -> f32 {
    2.0f32.powi(level as i32 + 1)
}

// Store the lower corner once. The upper corner is at most one cell
// farther on each axis, so a query also checks the preceding cells.
fn cell(min: Vec3, max: Vec3) -> Option<(usize, IVec3)> {
    if min.is_finite() && max.is_finite() {
        for level in 0..127 {
            let size = side(level);
            let lo = (min / size).floor().as_ivec3();
            let hi = (max / size).floor().as_ivec3();
            if hi.cmple(lo.saturating_add(IVec3::ONE)).all() {
                return Some((level, lo));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CharacterBody3D, Node, RigidBody3D, vec3};

    #[test]
    fn queries_follow_live_edits_in_tree_order() {
        let mut tree = SceneTree::new();
        let root = tree.root();
        let parent = tree.add_child(root, Node::node3d("Group"));
        let mut ids = vec![];
        for i in 0..2048 {
            let node = match i % 3 {
                0 => Node::rigid_body_3d("Box", RigidBody3D::default()),
                1 => Node::character_body_3d("Walker", CharacterBody3D::default()),
                _ => Node::static_body_3d("Wall", Shape3D::default()),
            };
            ids.push(tree.add_child(
                if i % 2 == 0 { parent } else { root },
                node.with_position_3d(vec3((i % 64) as f32, 0.0, (i / 64) as f32)),
            ));
        }
        tree.add_child(
            root,
            Node::static_body_3d("Ground", Shape3D::world_boundary()),
        );
        tree.flush_ready();
        tree.update_transforms();
        let check = |tree: &SceneTree| {
            let mut expected = vec![];
            let mut got = vec![];
            let (lo, hi) = (Vec3::splat(-1.0), Vec3::splat(2.0));
            tree.scan(lo, hi, |s| expected.push(s));
            let before = tree.counters();
            tree.solids_near_3d(lo, hi, |s| got.push(s));
            assert!(tree.counters().since(before).boxes_tested < 180);
            assert_eq!(got, expected);
        };
        check(&tree);
        {
            let _batch = tree.space_for_step();
            let before = tree.counters();
            for (x, &id) in ids.iter().take(64).enumerate() {
                let p = Vec3::X * x as f32;
                let mut hit = false;
                tree.solids_near_3d(p, p, |s| hit |= s.id == id);
                assert!(hit);
            }
            assert_eq!(tree.counters().since(before).nodes_visited, 0);
        }
        for &id in ids.iter().skip(1).step_by(3).take(200) {
            tree.transform_3d_mut(id).unwrap().position.x += 0.125;
            let before = tree.counters();
            tree.solids_near_3d(Vec3::ZERO, Vec3::ONE, |_| {});
            assert_eq!(tree.counters().since(before).nodes_visited, 1);
        }
        tree.transform_3d_mut(ids[1]).unwrap().position.x = 30.0;
        check(&tree);
        tree.transform_3d_mut(parent).unwrap().position.x = -20.0;
        tree.rigid_body_3d_mut(ids[63]).unwrap().shape = Shape3D::sphere(70.0);
        tree.character_body_3d_mut(ids[1]).unwrap().collision_layer = 8;
        tree.static_body_3d_mut(ids[5]).unwrap().shape = Shape3D::new_box(Vec3::splat(12.0));
        check(&tree);
        tree.queue_free(ids[5]);
        check(&tree);
        tree.physics_step(1.0 / 60.0);
        check(&tree);
    }

    #[test]
    fn index_follows_edits_between_steps() {
        let mut tree = SceneTree::new();
        tree.space_3d.get_mut().is_checked = true;
        let root = tree.root();
        let group = tree.add_child(root, Node::node3d("Group"));
        let branch = tree.add_child(group, Node::node3d("Branch"));
        let parents = [group, branch, root];
        let mut ids = vec![];
        for i in 0..48 {
            let node = Node::static_body_3d(format!("Box{i}"), Shape3D::default());
            ids.push(tree.add_child(parents[i % 3], node));
        }
        let all =
            |tree: &SceneTree| tree.solids_near_3d(Vec3::NEG_INFINITY, Vec3::INFINITY, |_| {});
        all(&tree);
        tree.flush_ready();
        all(&tree);

        let mut seed = 314159u32;
        let mut roll = |n: usize| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as usize % n
        };
        for step in 0..500 {
            let i = roll(ids.len());
            let id = ids[i];
            let parent = parents[roll(parents.len())];
            let p = vec3(
                roll(64) as f32 - 32.0,
                roll(9) as f32 - 4.0,
                roll(64) as f32 - 32.0,
            );
            match roll(13) {
                0 => tree.reparent(id, parent),
                1 => tree.move_child(id, roll(8) as i32),
                2 => {
                    tree.queue_free(id);
                    if roll(2) == 0 {
                        all(&tree);
                    }
                    tree.flush_free();
                    let node =
                        Node::character_body_3d(format!("New{step}"), CharacterBody3D::default());
                    ids[i] = tree.add_child(parent, node.with_position_3d(p));
                    assert_eq!(ids[i].index, id.index);
                    assert_ne!(ids[i], id);
                    all(&tree);
                    tree.flush_ready();
                }
                3 => {
                    tree.node_mut(id).unwrap().kind = match roll(3) {
                        0 => NodeKind::RigidBody3D(Box::default()),
                        1 => NodeKind::StaticBody3D(Box::default()),
                        _ => NodeKind::CharacterBody3D(Box::default()),
                    }
                }
                4 => {
                    if let Some(b) = tree.static_body_3d_mut(id) {
                        b.shape = Shape3D::sphere(roll(12) as f32);
                        b.friction = 0.25;
                    } else if let Some(b) = tree.rigid_body_3d_mut(id) {
                        b.shape = Shape3D::capsule(0.5, 3.0);
                        b.collision_mask = step;
                    } else {
                        tree.character_body_3d_mut(id).unwrap().collision_layer = step;
                    }
                }
                5 => tree.transform_3d_mut(group).unwrap().position = p,
                6 => tree.transform_3d_mut(id).unwrap().position = p,
                7 => assert!(tree.set_property_3d(id, "shape_size", p.abs())),
                8 => assert!(tree.set_property_3d(group, "rotation_degrees", p)),
                9 => {
                    tree.node_mut(branch).unwrap().kind = if tree.is_3d(branch) {
                        NodeKind::Node
                    } else {
                        NodeKind::Node3D
                    };
                }
                10 => tree.transform_3d_mut(group).unwrap().scale = p * 0.1,
                11 => tree.update_transforms(),
                _ => tree.reparent(branch, if roll(2) == 0 { root } else { group }),
            }
            all(&tree);
            tree.solids_near_3d(p - 2.0, p + 2.0, |_| {});
            tree.solids_near_3d(Vec3::ZERO, Vec3::ZERO, |_| {});
        }
    }

    #[test]
    fn a_noted_parent_that_stays_does_not_place_its_bodies_again() {
        let mut tree = SceneTree::new();
        let level = tree.add_child(tree.root(), Node::node3d("Level"));
        for i in 0..100 {
            let at = Vec3::X * i as f32 * 3.0;
            let body = Node::static_body_3d("Box", Shape3D::default()).with_position_3d(at);
            tree.add_child(level, body);
        }
        tree.flush_ready();
        let first = |tree: &SceneTree| {
            let mut found = vec![];
            tree.solids_near_3d(Vec3::NEG_ONE, Vec3::ONE, |s| found.push(s.id));
            found.len()
        };
        assert_eq!(first(&tree), 1);
        tree.node_mut(level).unwrap().visible = true;
        first(&tree);
        let before = tree.counters();
        let revision = tree.space_3d.borrow().revision;
        tree.node_mut(level).unwrap().visible = true;
        assert_eq!(first(&tree), 1);
        assert!(tree.counters().since(before).nodes_visited < 5);
        assert_eq!(tree.space_3d.borrow().revision, revision);
        // It still takes them along when it does move.
        tree.transform_3d_mut(level).unwrap().position.x = -3.0;
        tree.space_3d.borrow_mut().is_checked = true;
        assert_eq!(first(&tree), 1);
        tree.transform_3d_mut(level).unwrap().position.x = 50.0;
        assert_eq!(first(&tree), 0);
    }

    #[test]
    fn animation_moves_the_indexed_children() {
        use crate::{Animation, AnimationPlayer};

        let mut tree = SceneTree::new();
        tree.space_3d.get_mut().is_checked = true;
        let group = tree.add_child(tree.root(), Node::node3d("Group"));
        let id = tree.add_child(group, Node::static_body_3d("Box", Shape3D::default()));
        let animation =
            Animation::new(1.0).value_track("Group:position:x", [(0.0, 0.0), (1.0, 20.0)]);
        let player = AnimationPlayer::new()
            .with_animation("a", animation)
            .with_autoplay("a");
        tree.add_child(tree.root(), Node::animation_player("Player", player));
        tree.process_step(0.0);
        tree.solids_near_3d(Vec3::ZERO, Vec3::ZERO, |_| {});
        tree.process_step(0.5);
        let p = Vec3::X * 10.0;
        let mut found = vec![];
        tree.solids_near_3d(p, p, |s| found.push(s.id));
        assert_eq!(found, [id]);
    }
}
