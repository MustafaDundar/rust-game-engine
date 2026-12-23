//! Long random sequences of edits, compared after each one with a simple copy
//! of the tree that is searched from one end to the other for every question.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use rge_core::prelude::*;

const DT: f32 = 1.0 / 60.0;
const NAMES: [&str; 11] = [
    "Coin",
    "Coin1",
    "Coin2",
    "Coin12",
    "Coin02",
    "A",
    "2",
    "",
    "É3",
    "Coin123456789",
    "Coin1234567890",
];
const GROUPS: [&str; 3] = ["a", "b", "c"];

struct Copy {
    name: String,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    groups: Vec<String>,
    /// Whether it is a `Camera2D` with `current`.
    camera: bool,
}

/// What the tree should look like.
struct Model {
    nodes: HashMap<NodeId, Copy>,
    root: NodeId,
    queued: Vec<NodeId>,
    random: Cell<u64>,
}

type Shared = Rc<RefCell<Model>>;

/// A node to add, with its children.
struct Plan {
    name: &'static str,
    group: Option<&'static str>,
    camera: bool,
    script: bool,
    children: Vec<Plan>,
}

impl Model {
    fn below(&self, n: usize) -> usize {
        let mut x = self.random.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.random.set(x);
        (x >> 33) as usize % n
    }

    fn order(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![self.root];
        while let Some(id) = stack.pop() {
            out.push(id);
            stack.extend(self.nodes[&id].children.iter().rev());
        }
        out
    }

    /// The first child of that name.
    fn child(&self, parent: NodeId, name: &str) -> Option<NodeId> {
        let children = self.nodes[&parent].children.iter().copied();
        children.into_iter().find(|c| self.nodes[c].name == name)
    }

    fn free_name(&self, parent: NodeId, name: &str) -> String {
        let children = &self.nodes[&parent].children;
        let taken: HashSet<&str> = children
            .iter()
            .map(|c| self.nodes[c].name.as_str())
            .collect();
        let numbered = (2..).map(|i| format!("{name}{i}"));
        std::iter::once(name.to_owned())
            .chain(numbered)
            .find(|n| !taken.contains(n.as_str()))
            .unwrap()
    }

    fn random_plan(&self, depth: usize) -> Plan {
        let children = if depth > 0 { self.below(4) } else { 0 };
        Plan {
            name: NAMES[self.below(NAMES.len())],
            group: (self.below(3) == 0).then(|| GROUPS[self.below(3)]),
            camera: self.below(8) == 0,
            script: self.below(3) == 0,
            children: (0..children).map(|_| self.random_plan(depth - 1)).collect(),
        }
    }

    /// Notes the nodes that `add_child` made from a plan.
    fn added(&mut self, tree: &SceneTree, parent: NodeId, id: NodeId, plan: &Plan) {
        let copy = Copy {
            name: self.free_name(parent, plan.name),
            parent: Some(parent),
            children: Vec::new(),
            groups: plan.group.into_iter().map(String::from).collect(),
            camera: plan.camera,
        };
        self.nodes.insert(id, copy);
        self.nodes.get_mut(&parent).unwrap().children.push(id);
        let children = tree.node(id).unwrap().children().to_vec();
        assert_eq!(children.len(), plan.children.len());
        for (child, plan) in children.into_iter().zip(&plan.children) {
            self.added(tree, id, child, plan);
        }
    }

    fn free_queued(&mut self) {
        for id in std::mem::take(&mut self.queued) {
            let Some(copy) = self.nodes.get(&id) else {
                continue;
            };
            let parent = copy.parent.unwrap();
            let siblings = &mut self.nodes.get_mut(&parent).unwrap().children;
            siblings.retain(|c| *c != id);
            let mut stack = vec![id];
            while let Some(id) = stack.pop() {
                stack.extend(self.nodes.remove(&id).unwrap().children);
            }
        }
    }

    fn is_queued(&self, id: NodeId) -> bool {
        self.queued.contains(&id)
            || self.nodes[&id]
                .parent
                .is_some_and(|parent| self.is_queued(parent))
    }

    /// Compares everything with the tree.
    fn check(&self, tree: &SceneTree) {
        let order = self.order();
        assert_eq!(tree.tree_order(), order);
        assert_eq!(tree.node_count(), order.len());
        for (&id, copy) in &self.nodes {
            let node = tree.node(id).expect("alive");
            assert_eq!(node.name, copy.name);
            assert_eq!(node.parent(), copy.parent);
            assert_eq!(node.children(), copy.children);
        }
        for group in GROUPS {
            let mut members = order.clone();
            members.retain(|id| self.nodes[id].groups.iter().any(|g| g == group));
            // Freed at the end of the step, but in no group from now on.
            // Nodes added below a queued one later are, so the tree is asked.
            let mut found = tree.get_nodes_in_group(group);
            found.retain(|id| !self.is_queued(*id));
            members.retain(|id| !self.is_queued(*id));
            assert_eq!(found, members, "group {group}");
        }
        let camera = order.iter().copied().find(|id| self.nodes[id].camera);
        assert_eq!(tree.current_camera(), camera);
        for _ in 0..8 {
            let id = order[self.below(order.len())];
            let name = NAMES[self.below(NAMES.len())];
            if !name.is_empty() {
                assert_eq!(tree.get_node_from(id, name), self.child(id, name));
            }
            let mut path = Some(self.root);
            for name in tree.path_of(id).split('/').skip(2) {
                path = match name {
                    "" => path,
                    name => path.and_then(|p| self.child(p, name)),
                };
            }
            assert_eq!(tree.get_node(&tree.path_of(id)), path);
        }
    }
}

fn node(shared: &Shared, plan: &Plan) -> Node {
    let mut node = if plan.camera {
        Node::camera(plan.name)
    } else {
        Node::node2d(plan.name)
    };
    if let Some(group) = plan.group {
        node = node.with_group(group);
    }
    if plan.script {
        node = node.with_script(Editor(shared.clone()));
    }
    node.with_children(plan.children.iter().map(|p| self::node(shared, p)))
}

/// Edits the tree while other scripts wait for their turn.
struct Editor(Shared);

impl Script for Editor {
    fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
        if self.0.borrow().below(12) == 0 {
            edit(&self.0, ctx.tree);
        }
    }

    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        self.process(ctx, delta);
    }
}

/// One random edit of the tree and of its copy.
fn edit(shared: &Shared, tree: &mut SceneTree) {
    let mut model = shared.borrow_mut();
    let order = model.order();
    let id = order[model.below(order.len())];
    // A few nodes get most of the children, so that there are crowds.
    let popular = order[model.below(order.len().min(6))];
    let other = [id, popular, popular][model.below(3)];
    let id = order[model.below(order.len())];
    match model.below(13) {
        0..3 if order.len() < 250 => {
            let plan = model.random_plan(2);
            let added = tree.add_child(other, node(shared, &plan));
            model.added(tree, other, added, &plan);
        }
        3 if order.len() < 250 => {
            // Many of one name.
            for _ in 0..model.below(40) {
                let plan = Plan {
                    name: "Coin",
                    group: None,
                    camera: false,
                    script: false,
                    children: Vec::new(),
                };
                let added = tree.add_child(other, node(shared, &plan));
                model.added(tree, other, added, &plan);
            }
        }
        4 | 5 => {
            for _ in 0..model.below(6) {
                let id = order[model.below(order.len())];
                if id != model.root {
                    tree.queue_free(id);
                    model.queued.push(id);
                }
            }
        }
        6 => {
            tree.reparent(id, other);
            let mut above = Some(other);
            while above.is_some_and(|a| a != id) {
                above = model.nodes[&above.unwrap()].parent;
            }
            if let (None, Some(old)) = (above, model.nodes[&id].parent) {
                let siblings = &mut model.nodes.get_mut(&old).unwrap().children;
                siblings.retain(|c| *c != id);
                model.nodes.get_mut(&other).unwrap().children.push(id);
                model.nodes.get_mut(&id).unwrap().parent = Some(other);
            }
        }
        11 if id != model.root => {
            let parent = model.nodes[&id].parent.unwrap();
            let count = model.nodes[&parent].children.len();
            // Also from the end, and past both ends, where nothing moves.
            let index = model.below(2 * count + 2) as i32 - count as i32 - 1;
            tree.move_child(id, index);
            let count = count as i32;
            let to = if index < 0 { index + count } else { index };
            if (0..count).contains(&to) {
                let siblings = &mut model.nodes.get_mut(&parent).unwrap().children;
                siblings.retain(|c| *c != id);
                siblings.insert(to as usize, id);
            }
        }
        7 | 8 if id != model.root => {
            let name = match model.below(3) {
                0 => format!("Coin{}", model.below(30)),
                _ => NAMES[model.below(NAMES.len())].to_owned(),
            };
            tree.node_mut(id).unwrap().name = name.clone();
            model.nodes.get_mut(&id).unwrap().name = name;
        }
        9 => {
            let groups: Vec<String> = (0..model.below(4))
                .map(|_| GROUPS[model.below(3)].to_owned())
                .collect();
            tree.node_mut(id).unwrap().groups = groups.clone();
            model.nodes.get_mut(&id).unwrap().groups = groups;
        }
        10 if id != model.root => {
            let camera = model.below(3) == 0;
            tree.node_mut(id).unwrap().kind = if camera {
                NodeKind::Camera2D(Box::default())
            } else {
                NodeKind::Node2D
            };
            model.nodes.get_mut(&id).unwrap().camera = camera;
        }
        _ => {
            let n = tree.node_mut(id).unwrap();
            n.processing = !n.processing;
            tree.set_script(id, Editor(shared.clone()));
        }
    }
    model.check(tree);
}

#[test]
fn edits_match_a_brute_force_copy() {
    for seed in 1..=12 {
        let mut tree = SceneTree::new();
        let root = tree.root();
        let copy = Copy {
            name: "root".into(),
            parent: None,
            children: Vec::new(),
            groups: Vec::new(),
            camera: false,
        };
        let shared = Rc::new(RefCell::new(Model {
            nodes: HashMap::from([(root, copy)]),
            root,
            queued: Vec::new(),
            random: Cell::new(0x2545_f491_4f6c_dd1d_u64.wrapping_mul(seed)),
        }));
        for _ in 0..60 {
            for _ in 0..4 {
                edit(&shared, &mut tree);
            }
            if shared.borrow().below(2) == 0 {
                tree.physics_step(DT);
            } else {
                tree.process_step(DT);
            }
            shared.borrow_mut().free_queued();
            shared.borrow().check(&tree);
        }
    }
}

/// `count` nodes under one parent, all called "Enemy".
fn enemies(count: usize) -> (SceneTree, NodeId) {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let parent = tree.add_child(root, Node::node2d("Crowd"));
    for _ in 0..count {
        tree.add_child(parent, Node::node2d("Enemy"));
    }
    (tree, parent)
}

#[test]
fn freed_numbers_are_used_again_from_the_lowest() {
    let (mut tree, parent) = enemies(100);
    let name = |tree: &SceneTree, id| tree.node(id).unwrap().name.clone();
    let find = |tree: &SceneTree, name: &str| tree.get_node_from(parent, name).unwrap();
    for gone in ["Enemy70", "Enemy7", "Enemy", "Enemy100"] {
        let id = find(&tree, gone);
        tree.queue_free(id);
    }
    // Renamed, so its number is free too.
    let id = find(&tree, "Enemy30");
    tree.node_mut(id).unwrap().name = "Boss".into();
    // Not a number that is ever given: "Enemy" and 08.
    let id = find(&tree, "Enemy31");
    tree.node_mut(id).unwrap().name = "Enemy08".into();
    tree.physics_step(DT);
    for expected in [
        "Enemy", "Enemy7", "Enemy30", "Enemy31", "Enemy70", "Enemy100", "Enemy101",
    ] {
        let id = tree.add_child(parent, Node::node2d("Enemy"));
        assert_eq!(name(&tree, id), expected);
    }
    // Renames that have nothing to do with a number do not matter.
    let id = find(&tree, "Boss");
    tree.node_mut(id).unwrap().name = "Boss2".into();
    let id = tree.add_child(parent, Node::node2d("Enemy"));
    assert_eq!(name(&tree, id), "Enemy102");
    // Enemy12 to Enemy19 are numbers of "Enemy1" as well.
    let id = tree.add_child(parent, Node::node2d("Enemy1"));
    assert_eq!(name(&tree, id), "Enemy1");
    let id = tree.add_child(parent, Node::node2d("Enemy1"));
    assert_eq!(name(&tree, id), "Enemy110");
}

#[test]
fn a_script_sees_nodes_disappear_one_by_one() {
    /// Notes how many siblings are left, and who comes first.
    struct Last(Rc<RefCell<Vec<(usize, bool)>>>);
    impl Script for Last {
        fn exit_tree(&mut self, ctx: &mut Ctx) {
            let parent = ctx.tree.node(ctx.id).unwrap().parent().unwrap();
            let children = ctx.tree.node(parent).unwrap().children();
            let first = children.first() == Some(&ctx.id);
            let mut noted = self.0.borrow_mut();
            noted.push((children.len(), first));
            assert_eq!(ctx.tree.node_count(), children.len() + 2);
        }
    }
    let noted = Rc::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let parent = tree.add_child(root, Node::node2d("Crowd"));
    let nodes = (0..30).map(|_| Node::node2d("N").with_script(Last(Rc::clone(&noted))));
    let ids: Vec<NodeId> = nodes.map(|n| tree.add_child(parent, n)).collect();
    for id in ids {
        tree.queue_free(id);
    }
    tree.physics_step(DT);
    let expected: Vec<_> = (1..=30).rev().map(|n| (n, true)).collect();
    assert_eq!(*noted.borrow(), expected);
    assert!(tree.node(parent).unwrap().children().is_empty());
}

#[test]
fn a_script_sees_which_siblings_are_left() {
    /// In `exit_tree`, compares the siblings with a list, and changes them.
    struct Leaves(Rc<RefCell<Vec<NodeId>>>, usize);
    impl Script for Leaves {
        fn exit_tree(&mut self, ctx: &mut Ctx) {
            let parent = ctx.tree.node(ctx.id).unwrap().parent().unwrap();
            let root = ctx.tree.root();
            if parent == root {
                return; // It was moved.
            }
            let mut left = self.0.borrow_mut();
            // Not every time, so that several are gone at once.
            if self.1.is_multiple_of(3) {
                assert_eq!(ctx.tree.node(parent).unwrap().children(), *left);
            }
            if self.1.is_multiple_of(4) {
                left.push(ctx.tree.add_child(parent, Node::node2d("New")));
            }
            if self.1.is_multiple_of(5) {
                let moved = left[left.len() / 2];
                if moved != ctx.id {
                    ctx.tree.reparent(moved, root);
                    left.retain(|&c| c != moved);
                }
            }
            left.retain(|&c| c != ctx.id);
        }
    }
    let mut tree = SceneTree::new();
    let root = tree.root();
    let parent = tree.add_child(root, Node::node2d("Crowd"));
    let left = Rc::new(RefCell::new(Vec::new()));
    for i in 0..200 {
        let node = Node::node2d("N").with_script(Leaves(left.clone(), i));
        left.borrow_mut().push(tree.add_child(parent, node));
    }
    let all = left.borrow().clone();
    // From the front, from the end and from in between, then only a few.
    let mut order: Vec<usize> = (0..60).flat_map(|i| [i, 199 - i, (i * 7) % 200]).collect();
    order.extend([100, 90, 110]);
    for (n, i) in order.into_iter().enumerate() {
        tree.queue_free(all[i]);
        if n >= 178 || n == 50 {
            tree.physics_step(DT);
            assert_eq!(tree.node(parent).unwrap().children(), *left.borrow());
        }
    }
}

#[test]
fn nodes_moved_out_while_they_are_freed_are_gone() {
    /// Moves its child to the root and adds a new one, too late for both.
    struct Rescue;
    impl Script for Rescue {
        fn exit_tree(&mut self, ctx: &mut Ctx) {
            let child = ctx.get_node("Child").unwrap();
            let root = ctx.tree.root();
            ctx.tree.reparent(child, root);
            ctx.add_child(Node::node2d("New").with_group("new"));
        }
    }
    let mut tree = SceneTree::new();
    let root = tree.root();
    let parent = tree.add_child(
        root,
        Node::node2d("Parent")
            .with_script(Rescue)
            .with_child(Node::node2d("Child")),
    );
    let child = tree.get_node("Parent/Child").unwrap();
    tree.physics_step(DT);
    tree.queue_free(parent);
    tree.physics_step(DT);
    assert!(!tree.is_alive(parent) && !tree.is_alive(child));
    // The root does not keep the handle of the freed child.
    assert!(tree.node(root).unwrap().children().is_empty());
    assert_eq!(tree.tree_order(), [root]);
    // The new node is alive (in the slot after the others), but in no tree.
    assert_eq!(tree.node_count(), 2);
    assert!(tree.get_nodes_in_group("new").is_empty());
}

#[test]
fn a_node_freed_by_a_step_in_exit_tree_is_freed_once() {
    /// Frees its child, and runs the step in which that happens.
    struct Hurries;
    impl Script for Hurries {
        fn exit_tree(&mut self, ctx: &mut Ctx) {
            let child = ctx.get_node("Child").unwrap();
            ctx.tree.queue_free(child);
            ctx.tree.physics_step(DT);
            assert!(!ctx.tree.is_alive(child));
        }
    }
    let mut tree = SceneTree::new();
    let root = tree.root();
    let node = Node::node2d("Parent").with_script(Hurries);
    let parent = tree.add_child(root, node.with_child(Node::node2d("Child")));
    tree.queue_free(parent);
    tree.physics_step(DT);
    // Both places are used again, each by one node.
    let ids = ["A", "B", "C"].map(|n| tree.add_child(root, Node::node2d(n)));
    assert_eq!(
        ids.map(|id| tree.node(id).unwrap().name.clone()),
        ["A", "B", "C"]
    );
    assert_eq!(tree.node_count(), 4);
    assert_eq!(tree.tree_order(), [root, ids[0], ids[1], ids[2]]);
}

#[test]
fn a_new_node_in_the_place_of_a_freed_one_waits_for_the_next_pass() {
    struct Counts(Rc<Cell<u32>>);
    impl Script for Counts {
        fn process(&mut self, _ctx: &mut Ctx, _delta: f32) {
            self.0.set(self.0.get() + 1);
        }
    }
    /// Runs steps by itself, in which a node goes and another one comes.
    struct Replaces(NodeId, Rc<Cell<u32>>);
    impl Script for Replaces {
        fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
            let Some(old) = ctx.tree.node_mut(self.0) else {
                return;
            };
            old.visible = false;
            ctx.tree.queue_free(self.0);
            ctx.tree.process_step(DT);
            let root = ctx.tree.root();
            let new = ctx.tree.add_child(root, Node::node2d("New"));
            ctx.tree.process_step(DT);
            ctx.tree.set_script(new, Counts(self.1.clone()));
        }
    }
    let mut tree = SceneTree::new();
    let root = tree.root();
    let first = tree.add_child(root, Node::node2d("First"));
    let old = tree.add_child(root, Node::node2d("Old"));
    let count = Rc::new(Cell::new(0));
    tree.set_script(first, Replaces(old, count.clone()));
    tree.process_step(DT);
    assert!(!tree.is_alive(old));
    assert_eq!(count.get(), 0);
    tree.process_step(DT);
    assert_eq!(count.get(), 1);
}

#[test]
fn new_scripts_run_in_tree_order_even_if_a_node_is_freed() {
    type Log = Rc<RefCell<Vec<String>>>;
    struct Says(Log);
    impl Script for Says {
        fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
            self.0.borrow_mut().push(ctx.name().to_owned());
        }
    }
    /// Gives two nodes a script and frees one of them at once.
    struct Starts(Log, [NodeId; 2]);
    impl Script for Starts {
        fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
            for id in self.1 {
                ctx.tree.set_script(id, Says(self.0.clone()));
            }
            ctx.tree.queue_free(self.1[0]);
            ctx.tree.physics_step(DT);
        }
    }
    let mut tree = SceneTree::new();
    let root = tree.root();
    let [first, freed, early, last] =
        ["First", "Freed", "Early", "Last"].map(|n| tree.add_child(root, Node::node2d(n)));
    let log = Log::default();
    tree.set_script(last, Says(log.clone()));
    tree.process_step(DT);
    log.borrow_mut().clear();
    tree.set_script(first, Starts(log.clone(), [freed, early]));
    tree.process_step(DT);
    assert_eq!(*log.borrow(), ["Early", "Last"]);
}

#[test]
fn connections_to_freed_nodes_are_gone_at_once() {
    /// Asks about its connections when it is freed itself.
    struct Asks(NodeId, NodeId, Rc<Cell<bool>>);
    impl Script for Asks {
        fn exit_tree(&mut self, ctx: &mut Ctx) {
            let Asks(source, freed, asked) = self;
            assert!(!ctx.tree.is_connected(*source, "hit", *freed, "f"));
            let left = ctx.tree.connections_from(*source);
            assert_eq!(left, [("hit".into(), ctx.id, "g".into())]);
            asked.set(true);
        }
    }
    let mut tree = SceneTree::new();
    let root = tree.root();
    let [source, first, second] =
        ["Source", "First", "Second"].map(|n| tree.add_child(root, Node::node2d(n)));
    let asked = Rc::new(Cell::new(false));
    tree.set_script(second, Asks(source, first, asked.clone()));
    tree.connect(source, "hit", first, "f");
    tree.connect(source, "hit", second, "g");
    tree.queue_free(first);
    tree.queue_free(second);
    tree.process_step(DT);
    assert!(asked.get());
    assert!(tree.connections_from(source).is_empty());
}

#[test]
fn siblings_can_change_places_while_others_are_freed() {
    struct Sorter(Vec<NodeId>, Rc<RefCell<Vec<Vec<NodeId>>>>);
    impl Script for Sorter {
        fn exit_tree(&mut self, ctx: &mut Ctx) {
            let parent = ctx.tree.root();
            for &id in &self.0 {
                ctx.tree.move_child(id, 0);
                let children = ctx.tree.node(parent).unwrap().children();
                self.1.borrow_mut().push(children.to_vec());
                assert_eq!(ctx.tree.tree_order()[1..], *children);
            }
        }
    }
    let mut tree = SceneTree::new();
    let root = tree.root();
    let ids: Vec<NodeId> = (0..6)
        .map(|_| tree.add_child(root, Node::new("Coin", NodeKind::Node2D)))
        .collect();
    let seen = Rc::new(RefCell::new(Vec::new()));
    // The first is gone when the script of the second runs.
    tree.set_script(ids[1], Sorter(vec![ids[0], ids[3], ids[5]], seen.clone()));
    tree.queue_free(ids[0]);
    tree.queue_free(ids[1]);
    tree.process_step(DT);
    let order = |places: &[usize]| places.iter().map(|&i| ids[i]).collect::<Vec<_>>();
    assert_eq!(
        *seen.borrow(),
        [
            order(&[1, 2, 3, 4, 5]),
            order(&[3, 1, 2, 4, 5]),
            order(&[5, 3, 1, 2, 4]),
        ]
    );
    assert_eq!(tree.node(root).unwrap().children(), order(&[5, 3, 2, 4]));
    assert_eq!(tree.tree_order()[1..], order(&[5, 3, 2, 4]));
}

#[test]
fn nodes_moved_away_from_a_queued_parent_stay() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let wreck = tree.add_child(root, Node::new("Wreck", NodeKind::Node2D));
    let crew = Node::new("Crew", NodeKind::Node2D).with_group("a");
    let crew = tree.add_child(wreck, crew);
    let child = |tree: &mut SceneTree, name| {
        tree.add_child(crew, Node::new(name, NodeKind::Node2D).with_group("a"))
    };
    let kept = child(&mut tree, "Kept");
    let lost = child(&mut tree, "Lost");
    tree.queue_free(wreck);
    tree.queue_free(lost);
    assert!(tree.get_nodes_in_group("a").is_empty());
    tree.reparent(crew, root);
    assert_eq!(tree.get_nodes_in_group("a"), [crew, kept]);
    tree.process_step(DT);
    assert_eq!(tree.tree_order(), [root, crew, kept]);
    assert_eq!(tree.get_nodes_in_group("a"), [crew, kept]);
}

#[test]
fn moves_while_a_branch_is_freed_leave_the_other_nodes_alone() {
    struct Leaving(Rc<dyn Fn(&mut SceneTree)>);
    impl Script for Leaving {
        fn exit_tree(&mut self, ctx: &mut Ctx) {
            (self.0.clone())(ctx.tree);
        }
    }
    struct Counting(Rc<Cell<usize>>);
    impl Script for Counting {
        fn process(&mut self, _ctx: &mut Ctx, _delta: f32) {
            self.0.set(self.0.get() + 1);
        }
    }
    let plain = |name| Node::new(name, NodeKind::Node2D);
    let mut tree = SceneTree::new();
    let root = tree.root();
    let freed = tree.add_child(root, plain("Freed"));
    let first = tree.add_child(freed, plain("First"));
    let second = tree.add_child(freed, plain("Second"));
    let runs = Rc::new(Cell::new(0));
    let others =
        ["Y", "Z"].map(|n| tree.add_child(root, plain(n).with_script(Counting(runs.clone()))));
    // Leaves first: `first` ends up below a new node, with a new node of its own.
    let move_first = move |tree: &mut SceneTree| {
        let new = tree.add_child(second, Node::new("New", NodeKind::Node2D));
        tree.reparent(first, new);
    };
    let add_below = move |tree: &mut SceneTree| {
        tree.add_child(first, Node::new("Newer", NodeKind::Node2D));
    };
    tree.set_script(second, Leaving(Rc::new(move_first)));
    tree.set_script(first, Leaving(Rc::new(add_below)));
    tree.queue_free(freed);
    tree.process_step(DT);
    assert_eq!(tree.tree_order(), [root, others[0], others[1]]);
    let before = runs.get();
    tree.process_step(DT);
    assert_eq!(runs.get(), before + 2);
}
