//! What the log says of animations that cannot do what they are for.

use std::sync::Mutex;

use rge_core::prelude::*;

static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Keep;

impl log::Log for Keep {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        LOG.lock().unwrap().push(record.args().to_string());
    }

    fn flush(&self) {}
}

/// The node of an animation made in code is only known when it plays.
#[test]
fn a_2d_node_with_a_track_for_3d_ones_is_named_once() {
    log::set_logger(&Keep).unwrap();
    log::set_max_level(log::LevelFilter::Warn);
    let animation = || Animation::new(1.0).value_track("Body:fov", [(0.0, 1.0), (1.0, 5.0)]);
    let player = AnimationPlayer::new()
        .with_animation("x", animation())
        .with_autoplay("x");
    let mut blend = AnimationTree::new(AnimationNode::animation("x"));
    blend.add_animation("x", animation());
    let players = [
        NodeKind::AnimationPlayer(Box::new(player)),
        NodeKind::AnimationTree(Box::new(blend)),
    ];
    for kind in players {
        let mut tree = SceneTree::new();
        let root = tree.root();
        tree.add_child(root, Node::rect("Body", Vec2::ONE, Color::WHITE));
        tree.add_child(root, Node::new("Player", kind));
        for _ in 0..5 {
            tree.process_step(0.1);
        }
        let log = std::mem::take(&mut *LOG.lock().unwrap());
        assert_eq!(log.len(), 1, "{log:?}");
        let expected = "'/root/Body': a ColorRect has no property 'fov'";
        assert!(log[0].contains(expected), "{log:?}");
    }
}
