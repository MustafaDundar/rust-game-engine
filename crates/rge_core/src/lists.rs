//! Lists of the nodes that some system looks for, so that it does not have to
//! walk the whole tree.

use std::collections::HashMap;
use std::rc::Rc;

use crate::order::Order;
use crate::touched::LISTS;
use crate::{NodeId, NodeKind, SceneTree};

/// Makes `Tag`, a `NodeKind` without its data. It does not compile when a kind
/// is missing.
macro_rules! tags {
    ($($name:ident)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Tag { $($name),* }

        impl NodeKind {
            pub(crate) fn tag(&self) -> Tag {
                match self { $(NodeKind::$name { .. } => Tag::$name),* }
            }
        }
    };
}

tags! {
    Node Node2D Node3D Camera3D MeshInstance3D DirectionalLight3D OmniLight3D SpotLight3D StaticBody3D RigidBody3D
    CharacterBody3D WorldEnvironment Sprite2D ColorRect Circle2D Camera2D Area2D StaticBody2D CharacterBody2D
    RigidBody2D RayCast2D AnimationPlayer AnimationTree NavigationRegion2D NavigationAgent2D
    NavigationObstacle2D Timer Label CanvasLayer AnimatedSprite2D Button TileMapLayer
    CpuParticles2D TouchScreenButton TouchJoystick Container Slider LineEdit TextEdit
    OptionButton ItemList Tree RichTextLabel Polygon2D CanvasModulate PointLight2D
    DirectionalLight2D LightOccluder2D Joint2D Path2D PathFollow2D Line2D CollisionPolygon2D
    ProgressBar AudioStreamPlayer AudioListener2D
}

/// What a list holds: nodes of some kinds, or nodes with scripts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Kinds(u128);

impl Kinds {
    /// Nodes that were given a script, whatever their kind.
    pub const SCRIPTED: Kinds = Kinds(1 << 127);

    fn meets(self, other: Kinds) -> bool {
        self.0 & other.0 != 0
    }
}

impl From<Tag> for Kinds {
    fn from(tag: Tag) -> Self {
        Kinds(1 << tag as u32)
    }
}

impl<const N: usize> From<[Tag; N]> for Kinds {
    fn from(tags: [Tag; N]) -> Self {
        Kinds(tags.iter().fold(0, |all, &t| all | 1 << t as u32))
    }
}

/// The lists. They catch up when one is asked for.
#[derive(Default)]
pub(crate) struct Lists {
    /// One for each question that was ever asked.
    kinds: Vec<(Kinds, List)>,
    /// One for each group with nodes in it.
    groups: HashMap<Rc<str>, List>,
    /// By slot: which lists a node is in.
    listed: Vec<Listed>,
    /// Slots of nodes that are new or may have changed since.
    touched: Vec<u32>,
    /// Answers with every node, to find walks that forgot a kind.
    #[cfg(test)]
    everything: bool,
}

#[derive(Default)]
struct Listed {
    tag: Option<Tag>,
    scripted: bool,
    groups: Box<[Rc<str>]>,
}

impl Listed {
    fn kinds(&self) -> Kinds {
        let scripted = if self.scripted { Kinds::SCRIPTED.0 } else { 0 };
        Kinds(self.tag.map_or(0, |t| Kinds::from(t).0) | scripted)
    }
}

/// Nodes in tree order, once `tidy`.
#[derive(Default)]
struct List {
    /// Shared with the walks over it, which go on over the list they began with.
    ids: Rc<Vec<NodeId>>,
    /// How many of `ids` are out of date: freed, changed, or moved and added again.
    stale: usize,
    unsorted: bool,
    /// The last node added, unless one left since.
    newest: Option<NodeId>,
}

impl List {
    fn add(&mut self, order: &Order, id: NodeId) {
        // One of those that are out of date may be this node, in its old place.
        self.unsorted |= self.stale > 0
            || self
                .ids
                .last()
                .is_some_and(|last| order.key(last.index) >= order.key(id.index));
        Rc::make_mut(&mut self.ids).push(id);
        self.newest = Some(id);
    }

    /// One of the nodes is no longer a member, or not in its old place.
    fn drop_one(&mut self) {
        self.stale += 1;
        self.newest = None;
        if self.stale == self.ids.len() {
            *self = List::default();
        }
    }

    /// Returns how many nodes it looked at.
    fn tidy(&mut self, order: &Order, is_member: impl Fn(NodeId) -> bool) -> usize {
        if self.stale == 0 && !self.unsorted {
            return 0;
        }
        let looked = self.ids.len();
        let ids = Rc::make_mut(&mut self.ids);
        ids.retain(|&id| is_member(id));
        if self.unsorted {
            // Mostly sorted already, which this sort makes use of.
            ids.sort_by_key(|id| order.key(id.index));
            ids.dedup();
        }
        if ids.len() < ids.capacity() / 4 {
            ids.shrink_to(2 * ids.len());
        }
        (self.stale, self.unsorted) = (0, false);
        looked
    }

    /// Whether so much is out of date that it is time to tidy up, even if no
    /// one asks for the list.
    fn is_wasteful(&self) -> bool {
        self.stale > 32 && self.stale > self.ids.len() / 2
    }
}

impl Lists {
    /// The node in this slot is new, or may change in a way that matters here.
    /// It is not in `touched` yet.
    pub fn touch(&mut self, slot: u32) {
        let i = slot as usize;
        if self.listed.len() <= i {
            self.listed.resize_with(i + 1, Listed::default);
        }
        self.touched.push(slot);
    }

    /// Takes a node out: it is about to be freed, or to move, after which it
    /// must be touched.
    pub fn forget(&mut self, slot: u32) {
        let Some(node) = self.listed.get_mut(slot as usize) else {
            return;
        };
        let kinds = node.kinds();
        (node.tag, node.scripted) = (None, false);
        for (_, list) in self.kinds.iter_mut().filter(|(k, _)| k.meets(kinds)) {
            list.drop_one();
        }
        let groups = std::mem::take(&mut node.groups);
        self.leave(&groups);
    }

    fn leave(&mut self, groups: &[Rc<str>]) {
        for g in groups {
            if let Some(list) = self.groups.get_mut(g) {
                list.drop_one();
                if list.ids.is_empty() {
                    self.groups.remove(g);
                }
            }
        }
    }

    /// Looks again at every node that was touched.
    fn catch_up(&mut self, tree: &SceneTree) {
        if self.touched.is_empty() {
            return;
        }
        tree.totals.add_nodes(self.touched.len());
        for slot in std::mem::take(&mut self.touched) {
            tree.touched.remove(slot, LISTS);
            let node = &mut self.listed[slot as usize];
            let Some((id, data)) = tree.node_at(slot) else {
                continue;
            };
            if !tree.order.is_in_tree(slot) {
                continue;
            }
            let old = node.kinds();
            node.tag = Some(data.kind.tag());
            node.scripted = tree.was_given_script(id);
            let new = node.kinds();
            if old != new {
                for i in 0..self.kinds.len() {
                    let (kinds, list) = &mut self.kinds[i];
                    match (kinds.meets(old), kinds.meets(new)) {
                        (true, false) => list.drop_one(),
                        (false, true) => {
                            list.add(&tree.order, id);
                            if list.is_wasteful() {
                                self.tidy(tree, i);
                            }
                        }
                        _ => {}
                    }
                }
            }
            self.catch_up_groups(tree, id, &data.groups);
        }
    }

    fn catch_up_groups(&mut self, tree: &SceneTree, id: NodeId, groups: &[String]) {
        let node = &mut self.listed[id.index as usize];
        if node.groups.iter().map(|g| &**g).eq(groups) {
            return;
        }
        let old = std::mem::take(&mut node.groups);
        self.leave(&old);
        let mut new: Vec<Rc<str>> = Vec::with_capacity(groups.len());
        for group in groups {
            let name = match self.groups.get_key_value(group.as_str()) {
                Some((name, _)) => name.clone(),
                None => Rc::from(group.as_str()),
            };
            let list = self.groups.entry(name.clone()).or_default();
            // It has left its old groups, so this one was mentioned before.
            if list.newest == Some(id) {
                continue;
            }
            list.add(&tree.order, id);
            new.push(name);
        }
        self.listed[id.index as usize].groups = new.into();
        for group in groups {
            if self.groups[group.as_str()].is_wasteful() {
                self.tidy_group(tree, group);
            }
        }
    }

    fn tidy(&mut self, tree: &SceneTree, i: usize) {
        let (kinds, list) = &mut self.kinds[i];
        let is_member =
            |id: NodeId| tree.is_alive(id) && self.listed[id.index as usize].kinds().meets(*kinds);
        tree.totals.add_nodes(list.tidy(&tree.order, is_member));
    }

    fn tidy_group(&mut self, tree: &SceneTree, group: &str) {
        let Some(list) = self.groups.get_mut(group) else {
            return;
        };
        let is_member = |id: NodeId| {
            let groups = &self.listed[id.index as usize].groups;
            tree.is_alive(id) && groups.iter().any(|g| &**g == group)
        };
        tree.totals.add_nodes(list.tidy(&tree.order, is_member));
    }

    /// The nodes of some kinds, in tree order.
    pub fn of(&mut self, tree: &SceneTree, kinds: Kinds) -> Rc<Vec<NodeId>> {
        #[cfg(test)]
        if self.everything && kinds != Kinds::SCRIPTED {
            return Rc::new(tree.tree_order());
        }
        self.catch_up(tree);
        let i = match self.kinds.iter().position(|(k, _)| *k == kinds) {
            Some(i) => i,
            None => {
                let mut ids = tree.tree_order();
                ids.retain(|id| self.listed[id.index as usize].kinds().meets(kinds));
                // The list is kept, so it must not keep room for the whole tree.
                ids.shrink_to_fit();
                let list = List {
                    ids: Rc::new(ids),
                    ..Default::default()
                };
                self.kinds.push((kinds, list));
                self.kinds.len() - 1
            }
        };
        self.tidy(tree, i);
        self.kinds[i].1.ids.clone()
    }

    /// The nodes in a group, in tree order.
    pub fn in_group(&mut self, tree: &SceneTree, group: &str) -> Rc<Vec<NodeId>> {
        self.catch_up(tree);
        self.tidy_group(tree, group);
        let list = self.groups.get(group);
        list.map(|l| l.ids.clone()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Ctx, Node, Script, Shape2D, Vec2};

    struct Random(u64);

    impl Random {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 33) as usize % n
        }
    }

    fn random_node(random: &mut Random) -> Node {
        let shape = Shape2D::Circle { radius: 4.0 };
        let mut node = match random.below(6) {
            0 => Node::timer("Timer", 1.0, false, true),
            1 => Node::static_body("Body", shape),
            2 => Node::button("Button", "", Vec2::ONE),
            3 => Node::area("Area", shape),
            _ => Node::node2d("Node"),
        };
        if random.below(3) == 0 {
            node = node.with_script(Leaves);
        }
        if random.below(3) == 0 {
            node = node.with_group(["a", "b"][random.below(2)]);
        }
        node
    }

    /// Leaves a node behind that is in no tree.
    struct Leaves;

    impl Script for Leaves {
        fn exit_tree(&mut self, ctx: &mut Ctx) {
            ctx.add_child(Node::timer("Late", 1.0, false, true).with_group("a"));
        }
    }

    fn alive(tree: &SceneTree) -> Vec<NodeId> {
        let slots = tree.lists.borrow().listed.len() as u32;
        let nodes = (0..slots).filter_map(|i| tree.node_at(i));
        nodes.map(|(id, _)| id).collect()
    }

    /// Compares every list with a walk over all children.
    fn check(tree: &SceneTree) {
        let mut all = Vec::new();
        let mut stack = vec![tree.root()];
        while let Some(id) = stack.pop() {
            all.push(id);
            stack.extend(tree.node(id).unwrap().children().iter().rev());
        }
        assert_eq!(tree.tree_order(), all);
        let node = |id: NodeId| tree.node(id).unwrap();
        let with = |f: &dyn Fn(NodeId) -> bool| -> Vec<NodeId> {
            all.iter().copied().filter(|&id| f(id)).collect()
        };
        assert_eq!(
            *tree.nodes_of(Tag::Timer),
            with(&|id| matches!(node(id).kind, NodeKind::Timer { .. }))
        );
        assert_eq!(
            *tree.nodes_of([Tag::StaticBody2D, Tag::Area2D, Tag::Timer]),
            with(&|id| matches!(
                node(id).kind,
                NodeKind::StaticBody2D { .. } | NodeKind::Area2D { .. } | NodeKind::Timer { .. }
            ))
        );
        assert_eq!(
            *tree.nodes_of(Kinds::SCRIPTED),
            with(&|id| tree.script(id).is_some())
        );
        for group in ["a", "b"] {
            assert_eq!(
                *tree.lists.borrow_mut().in_group(tree, group),
                with(&|id| node(id).is_in_group(group))
            );
        }
        let lists = tree.lists.borrow();
        for (_, list) in &lists.kinds {
            assert!(list.ids.capacity() < 1000 && !list.is_wasteful());
        }
    }

    #[test]
    fn lists_match_a_walk_after_every_edit() {
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        let mut tree = SceneTree::new();
        // Alive, but not always in the tree.
        let mut outside: Vec<NodeId> = Vec::new();
        for step in 0..6000 {
            let all = tree.tree_order();
            let id = all[random.below(all.len())];
            let other = all[random.below(all.len())];
            match random.below(10) {
                0..4 if all.len() < 150 => {
                    let children: Vec<Node> = (0..random.below(4))
                        .map(|_| random_node(&mut random))
                        .collect();
                    tree.add_child(id, random_node(&mut random).with_children(children));
                }
                4 => tree.reparent(id, other),
                5 if id != tree.root() => {
                    // Changed back and forth before anyone looks.
                    for _ in 0..random.below(4) {
                        let mut node = random_node(&mut random);
                        let data = tree.node_mut(id).unwrap();
                        std::mem::swap(&mut data.kind, &mut node.kind);
                        data.groups = node.groups;
                    }
                }
                6 => {
                    let groups = &mut tree.node_mut(id).unwrap().groups;
                    match random.below(3) {
                        0 => groups.clear(),
                        _ => groups.extend(["a", "a", "b"].map(String::from)),
                    }
                }
                7 => tree.set_script(id, Leaves),
                8 => {
                    let before = alive(&tree);
                    tree.queue_free(id);
                    tree.flush_free();
                    outside.retain(|&id| tree.is_alive(id));
                    let mut new = alive(&tree);
                    new.retain(|id| !before.contains(id));
                    outside.extend(new);
                }
                _ => {
                    // A node outside the tree comes back, or gets a child.
                    if let Some(&id) = outside.last() {
                        tree.add_child(id, random_node(&mut random));
                        if random.below(2) == 0 {
                            tree.reparent(id, other);
                            outside.pop();
                        }
                    }
                }
            }
            // Sometimes many edits come between two looks.
            if step % 7 < 4 {
                check(&tree);
            }
        }
    }

    /// Whoever asks for some kinds of nodes must not have forgotten one that
    /// it can handle: nothing may change when it gets all nodes instead.
    #[test]
    fn no_walk_misses_a_kind() {
        use crate::random_scenes::{Purpose, bodies, play};
        let scenes = (1000..1024).map(|seed| (seed, false));
        for (seed, of_bodies) in scenes.chain((1000..1012).map(|seed| (seed, true))) {
            let [with_lists, with_everything] = [false, true].map(|everything| {
                let tree = SceneTree::new();
                tree.lists.borrow_mut().everything = everything;
                let purpose = Purpose {
                    every_kind: true,
                    all_details: true,
                };
                match of_bodies {
                    true => bodies::play(tree, seed, purpose),
                    false => play(tree, seed, purpose),
                }
            });
            for frame in 0..with_lists.len() {
                let lines = with_lists[frame]
                    .lines()
                    .zip(with_everything[frame].lines());
                for (a, b) in lines {
                    assert_eq!(a, b, "scene {seed}, frame {frame}");
                }
            }
            assert!(with_lists == with_everything);
        }
    }

    #[test]
    fn a_walk_goes_on_over_the_list_it_began_with() {
        let mut tree = SceneTree::new();
        let root = tree.root();
        let timer = || Node::timer("Timer", 1.0, false, false);
        let first = tree.add_child(root, timer());
        let walk = tree.nodes_of(Tag::Timer);
        let second = tree.add_child(root, timer());
        tree.queue_free(first);
        tree.flush_free();
        assert_eq!(*tree.nodes_of(Tag::Timer), [second]);
        assert_eq!(*walk, [first]);
    }

    #[test]
    fn lists_no_one_asks_for_do_not_grow() {
        let mut tree = SceneTree::new();
        let root = tree.root();
        tree.nodes_of(Tag::Timer);
        for i in 0..2000 {
            let timer = Node::timer("Timer", 1.0, false, false);
            let id = tree.add_child(root, timer.with_group("t").with_group(format!("{i}")));
            // Only this list is used.
            tree.nodes_of(Tag::Button);
            tree.queue_free(id);
            tree.flush_free();
        }
        let lists = tree.lists.borrow();
        assert!(lists.groups.is_empty());
        for (_, list) in &lists.kinds {
            assert!(list.ids.is_empty());
        }
        assert_eq!(lists.listed.len(), 2);
    }

    #[test]
    fn lists_take_no_room_for_other_nodes() {
        let mut tree = SceneTree::new();
        let root = tree.root();
        for _ in 0..1000 {
            tree.add_child(root, Node::node2d("N"));
        }
        let timers = [0; 500].map(|_| tree.add_child(root, Node::timer("T", 1.0, false, false)));
        let capacity = |tree: &SceneTree| {
            tree.nodes_of(Tag::Timer);
            tree.nodes_of(Tag::Button);
            let lists = tree.lists.borrow();
            [0, 1].map(|i| lists.kinds[i].1.ids.capacity())
        };
        assert_eq!(capacity(&tree), [500, 0]);
        for &id in &timers[10..] {
            tree.queue_free(id);
        }
        tree.flush_free();
        assert!(capacity(&tree)[0] <= 40);
    }
}
