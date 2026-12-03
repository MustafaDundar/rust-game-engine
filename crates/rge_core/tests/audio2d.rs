//! AudioStreamPlayer2D: distance falloff and panning relative to the listener.

use rge_core::prelude::*;
use rge_core::{AudioCommand, SILENT_DB, Spatial2D, linear_to_db};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn godot_falloff_formula() {
    let s = Spatial2D::default();
    assert_eq!(s.mix(0.0, 0.0, 1280.0, 0.5), (1.0, 0.0));
    assert!(close(s.mix(1000.0, 0.0, 1280.0, 0.5).0, 0.5));
    let steep = Spatial2D {
        attenuation: 2.0,
        ..s
    };
    assert!(close(steep.mix(1000.0, 0.0, 1280.0, 0.5).0, 0.25));
    assert_eq!(s.mix(2500.0, 0.0, 1280.0, 0.5), (0.0, 0.0));
    // Panning: a screen width to the right is full right times the strengths.
    assert!(close(s.mix(0.0, 1280.0, 1280.0, 0.5).1, 0.5));
    assert!(close(s.mix(0.0, -5000.0, 1280.0, 0.5).1, -0.5));
}

/// A tree with a looping 2D player at `at`.
fn setup(at: Vec2) -> (SceneTree, NodeId) {
    let mut tree = SceneTree::new();
    let sound = tree.audio.load_pcm(8_000, vec![0.0; 800]);
    let root = tree.root();
    let player = tree.add_child(
        root,
        Node::audio_player_2d("Hum", sound)
            .with_position(at)
            .with_volume_db(-3.0),
    );
    tree.flush_ready();
    tree.audio.take_commands();
    (tree, player)
}

fn play_command(tree: &mut SceneTree) -> (f32, f32) {
    match tree.audio.take_commands().as_slice() {
        [
            AudioCommand::Play {
                volume_db, panning, ..
            },
        ] => (*volume_db, *panning),
        other => panic!("{other:?}"),
    }
}

#[test]
fn screen_center_is_the_default_listener() {
    // No camera: the screen center is (640, 360) in a 1280x720 view.
    let (mut tree, player) = setup(vec2(840.0, 360.0));
    assert_eq!(
        tree.node(player).unwrap().kind.class_name(),
        "AudioStreamPlayer2D"
    );
    tree.play_audio(player);
    let (db, pan) = play_command(&mut tree);
    // 200 px away: 0.9 of the volume, on top of the player's -3 dB.
    assert!(close(db, -3.0 + linear_to_db(0.9)), "{db}");
    assert!(close(pan, 200.0 / 1280.0 * 0.5), "{pan}");
    // Moving it sends a new mix; far away it is silent.
    tree.node_mut(player).unwrap().transform.position = vec2(3000.0, 360.0);
    tree.process_step(0.016);
    match tree.audio.take_commands().as_slice() {
        [
            AudioCommand::SetMix {
                volume_db, panning, ..
            },
        ] => {
            assert_eq!(*volume_db, SILENT_DB);
            assert_eq!(*panning, 0.0);
        }
        other => panic!("{other:?}"),
    }
    // Nothing changes: nothing is sent.
    tree.process_step(0.016);
    assert!(tree.audio.take_commands().is_empty());
    // Stopped players are no longer updated.
    tree.stop_audio(player);
    tree.node_mut(player).unwrap().transform.position = vec2(640.0, 360.0);
    tree.process_step(0.016);
    assert!(matches!(
        tree.audio.take_commands().as_slice(),
        [AudioCommand::Stop { .. }]
    ));
}

#[test]
fn camera_zoom_scales_panning() {
    let (mut tree, player) = setup(vec2(100.0, 0.0));
    let root = tree.root();
    let cam = tree.add_child(root, Node::camera("Cam"));
    tree.flush_ready();
    tree.camera_mut(cam).unwrap().zoom = Vec2::splat(2.0);
    tree.update_transforms();
    tree.play_audio(player);
    let (_, pan) = play_command(&mut tree);
    // 100 px right of the camera, drawn 200 px right on screen.
    assert!(close(pan, 200.0 / 1280.0 * 0.5), "{pan}");
}

#[test]
fn listener_position_and_rotation() {
    let (mut tree, player) = setup(vec2(500.0, 0.0));
    let root = tree.root();
    let ear = tree.add_child(
        root,
        Node::audio_listener("Ear")
            .with_position(vec2(400.0, 0.0))
            .with_rotation(std::f32::consts::PI),
    );
    tree.flush_ready();
    tree.update_transforms();
    tree.play_audio(player);
    let (db, pan) = play_command(&mut tree);
    assert!(close(db, -3.0 + linear_to_db(1.0 - 100.0 / 2000.0)));
    // The listener faces the other way: the sound on its right is heard left.
    assert!(pan < 0.0, "{pan}");
    // A second listener made current takes over.
    let other = tree.add_child(
        root,
        Node::audio_listener("Other").with_position(vec2(500.0, 0.0)),
    );
    tree.flush_ready();
    tree.make_audio_listener_current(other);
    let NodeKind::AudioListener2D { current } = tree.node(ear).unwrap().kind else {
        panic!()
    };
    assert!(!current);
    tree.update_transforms();
    assert_eq!(tree.audio_mix_2d(player), Some((-3.0, 0.0)));
}

#[cfg(feature = "scene")]
#[test]
fn scene_file_round_trip() {
    use rge_core::PackedScene;
    let scene = PackedScene::parse(
        r#"(
    name: "Level",
    type: "Node2D",
    children: [
        (name: "Ear", type: "AudioListener2D", position: (10, 0)),
        (name: "Fire", type: "AudioStreamPlayer2D", max_distance: 600, attenuation: 2, panning_strength: 1.5),
    ],
)"#,
        ".",
    )
    .unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let level = tree.instantiate_scene(root, &scene).unwrap();
    let fire = tree.get_node_from(level, "Fire").unwrap();
    let NodeKind::AudioStreamPlayer {
        spatial: Some(s), ..
    } = &tree.node(fire).unwrap().kind
    else {
        panic!()
    };
    assert_eq!(
        (s.max_distance, s.attenuation, s.panning_strength),
        (600.0, 2.0, 1.5)
    );
    let saved = PackedScene::pack(&tree, level, ".").unwrap();
    let again = PackedScene::parse(&saved.to_ron().unwrap(), ".").unwrap();
    assert_eq!(saved.root, again.root);
    assert_eq!(
        again.root.children[1].type_name.as_deref(),
        Some("AudioStreamPlayer2D")
    );
    assert_eq!(
        again.root.children[0].type_name.as_deref(),
        Some("AudioListener2D")
    );
}
