//! Global transforms computed anew each time, from what any game can read:
//! what the engine must return, whatever it remembers.

use rge_core::NodeData;
use rge_core::prelude::*;
use rge_core::{Affine2, Rect2};

/// What `SceneTree::global_transform` returns, with all changes so far.
pub fn current(tree: &SceneTree, id: NodeId) -> Affine2 {
    let Some(n) = tree.node(id).filter(|n| n.kind.is_2d()) else {
        return Affine2::IDENTITY;
    };
    let local = local(n, area(tree, id));
    if matches!(n.kind, NodeKind::CanvasLayer { .. }) {
        return local;
    }
    let parent = n.parent().map(|p| current(tree, p));
    parent.unwrap_or(Affine2::IDENTITY) * local
}

/// The area that `current` places a node in.
fn area(tree: &SceneTree, id: NodeId) -> Rect2 {
    let mut parent = tree.node(id).and_then(|n| n.parent());
    let mut direct = true;
    while let Some(n) = parent.and_then(|p| tree.node(p)) {
        if let NodeKind::CanvasLayer {
            follow_safe_area, ..
        } = n.kind
        {
            let safe = tree.viewport_safe_area();
            return match (follow_safe_area, direct) {
                (true, true) => safe,
                (true, false) => Rect2::new(Vec2::ZERO, safe.size),
                _ => tree.viewport_rect(),
            };
        }
        direct = false;
        parent = n.parent();
    }
    tree.viewport_rect()
}

fn local(n: &NodeData, area: Rect2) -> Affine2 {
    let mut t = n.transform;
    t.position += area.position + n.anchor.unwrap_or(Vec2::ZERO) * area.size;
    t.to_affine()
}

/// The transforms that an update stores, for every node of the tree. They
/// differ from `current` for a layer below one that follows the safe area.
pub fn stored(tree: &SceneTree) -> Vec<(NodeId, Affine2)> {
    let (whole, safe) = (tree.viewport_rect(), tree.viewport_safe_area());
    let mut out = Vec::new();
    let mut stack = vec![(tree.root(), Affine2::IDENTITY, whole)];
    while let Some((id, above, area)) = stack.pop() {
        let n = tree.node(id).unwrap();
        let (global, below) = match n.kind {
            NodeKind::CanvasLayer {
                follow_safe_area, ..
            } => (local(n, whole), if follow_safe_area { safe } else { whole }),
            _ => {
                let global = match n.kind.is_2d() {
                    true => above * local(n, area),
                    false => Affine2::IDENTITY,
                };
                (global, Rect2::new(Vec2::ZERO, area.size))
            }
        };
        out.push((id, global));
        stack.extend(n.children().iter().map(|&c| (c, global, below)));
    }
    out
}

/// Compares bits, so 0 is not -0; NaN is NaN.
pub fn is_same(a: Affine2, b: Affine2) -> bool {
    let bits = |t: Affine2| {
        t.to_cols_array()
            .map(|x| if x.is_nan() { 0 } else { x.to_bits() })
    };
    bits(a) == bits(b) && a.is_nan() == b.is_nan()
}

/// `SceneTree::global_transform` includes every change so far.
pub fn check_current(tree: &SceneTree, id: NodeId) {
    let (is, expected) = (tree.global_transform(id), current(tree, id));
    let path = || tree.path_of(id);
    assert!(is_same(is, expected), "{}: {is}, not {expected}", path());
}

/// `NodeData::global_position` of every node, right after an update.
pub fn check_stored(tree: &SceneTree) {
    for (id, expected) in stored(tree) {
        let at = Affine2::from_translation(tree.node(id).unwrap().global_position());
        let expected = Affine2::from_translation(expected.translation);
        let path = || tree.path_of(id);
        assert!(
            is_same(at, expected),
            "{}: stored {}, not {}",
            path(),
            at.translation,
            expected.translation
        );
    }
}
