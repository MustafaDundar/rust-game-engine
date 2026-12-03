//! Tests for text, canvas layers, animation and audio.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{AudioCommand, DrawShape};

#[test]
fn labels_produce_glyph_quads_with_the_atlas_texture() {
    let mut tree = SceneTree::new();
    let label = tree.add_child(
        tree.root(),
        Node::label("Title", "Merhaba Dünya", 32.0, Color::WHITE).with_position(vec2(10.0, 20.0)),
    );
    let list = tree.draw_list();
    // 12 visible letters (the space has no bitmap).
    assert_eq!(list.items.len(), 12);
    let atlas = list.items[0].texture;
    assert_ne!(atlas, TextureId::WHITE);
    assert!(
        list.items
            .iter()
            .all(|i| i.texture == atlas && i.shape == DrawShape::Rect)
    );
    // The atlas upload is queued for the renderer.
    assert!(tree.textures.take_pending().iter().any(|u| u.id == atlas));

    // Glyphs are placed to the right of and below the label's origin.
    assert!(
        list.items
            .iter()
            .all(|i| i.transform.translation.x >= 10.0 && i.transform.translation.y >= 20.0)
    );

    // Changing the text changes the quads; reused glyphs need no new upload.
    if let NodeKind::Label { text, .. } = &mut tree.node_mut(label).unwrap().kind {
        *text = "Merhaba".into();
    }
    assert_eq!(tree.draw_list().items.len(), 7);
    assert!(tree.textures.take_pending().is_empty());
}

#[test]
fn canvas_layer_items_are_screen_space_and_drawn_last() {
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::canvas_layer("Hud", 1)
            .with_child(Node::rect("Bar", vec2(100.0, 10.0), Color::GREEN).with_z_index(-5)),
    );
    tree.add_child(
        tree.root(),
        Node::node2d("World")
            .with_position(vec2(500.0, 500.0))
            .with_child(Node::rect("Ground", vec2(10.0, 10.0), Color::BLUE).with_z_index(50)),
    );
    tree.add_child(
        tree.root(),
        Node::camera("Cam").with_position(vec2(1000.0, 0.0)),
    );
    let list = tree.draw_list();
    assert_eq!(list.items.len(), 2);
    let (world, hud) = (&list.items[0], &list.items[1]);
    assert!(!world.screen_space && world.layer == 0);
    assert!(
        hud.screen_space && hud.layer == 1,
        "HUD draws after the world despite lower z"
    );
    // HUD transform ignores the camera and parent world transforms.
    assert_eq!(hud.transform.translation, vec2(0.0, 0.0));
}

#[test]
fn animated_sprite_advances_loops_and_signals() {
    struct Listener(Rc<RefCell<u32>>);
    impl Script for Listener {
        fn on_signal(&mut self, _ctx: &mut Ctx, method: &str, _args: &[Variant]) {
            if method == "done" {
                *self.0.borrow_mut() += 1;
            }
        }
    }
    let finished = Rc::new(RefCell::new(0));
    let mut tree = SceneTree::new();
    let sprite = tree.add_child(
        tree.root(),
        Node::animated_sprite("Hero", TextureId::WHITE, vec2(32.0, 32.0), 4, 2)
            .with_animation("run", [0, 1, 2, 3], 10.0, true)
            .with_animation("die", [4, 5], 10.0, false)
            .with_script(Listener(finished.clone()))
            .with_connection(".", "animation_finished", "done"),
    );
    let frame = |tree: &SceneTree| match &tree.node(sprite).unwrap().kind {
        NodeKind::AnimatedSprite2D(s) => (s.animation.clone(), s.frame, s.frame_uv()),
        _ => unreachable!(),
    };

    tree.process_step(0.25); // 2.5 frames at 10 fps
    assert_eq!(frame(&tree).1, 2);
    tree.process_step(0.2); // wraps around
    assert_eq!(frame(&tree).1, 0);
    assert_eq!(frame(&tree).2, [0.0, 0.0, 0.25, 0.5]);

    tree.play_animation(sprite, "die");
    tree.process_step(0.1);
    assert_eq!(frame(&tree).1, 1);
    // Cell 5 is column 1 of row 1.
    assert_eq!(frame(&tree).2, [0.25, 0.5, 0.5, 1.0]);
    tree.process_step(0.1);
    assert_eq!(*finished.borrow(), 1);
    tree.process_step(1.0);
    assert_eq!(*finished.borrow(), 1, "non-looping animation finishes once");
}

#[test]
fn audio_players_queue_commands_and_emit_finished() {
    struct Listener(Rc<RefCell<bool>>);
    impl Script for Listener {
        fn on_signal(&mut self, _ctx: &mut Ctx, _method: &str, _args: &[Variant]) {
            *self.0.borrow_mut() = true;
        }
    }
    let got_finished = Rc::new(RefCell::new(false));
    let mut tree = SceneTree::new();
    let beep = tree
        .audio
        .load_pcm(22_050, synth::sweep(22_050, 0.1, 880.0, 440.0, true));
    let music = tree.add_child(
        tree.root(),
        Node::audio_player("Music", beep)
            .with_autoplay(true)
            .with_volume_db(-6.0)
            .with_script(Listener(got_finished.clone()))
            .with_connection(".", "finished", "on_finished"),
    );
    tree.flush_ready();
    assert_eq!(
        tree.audio.take_commands(),
        vec![AudioCommand::Play {
            sound: beep,
            volume_db: -6.0,
            pitch: 1.0,
            player: Some(music),
            bus: "Master".into(),
            panning: 0.0,
        }]
    );

    tree.notify_audio_finished(music);
    tree.flush_signals();
    assert!(*got_finished.borrow());

    // Freeing a playing player stops its sound.
    tree.play_audio(music);
    tree.audio.take_commands();
    tree.queue_free(music);
    tree.process_step(0.016);
    assert_eq!(
        tree.audio.take_commands(),
        vec![AudioCommand::Stop { player: music }]
    );
}

#[test]
fn ctx_helpers_change_labels() {
    struct Hud;
    impl Script for Hud {
        fn ready(&mut self, ctx: &mut Ctx) {
            ctx.set_text("Score", "Skor: 42");
        }
    }
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::canvas_layer("Hud", 1)
            .with_script(Hud)
            .with_child(Node::label("Score", "", 20.0, Color::WHITE)),
    );
    tree.flush_ready();
    let score = tree.get_node("Hud/Score").unwrap();
    assert!(
        matches!(&tree.node(score).unwrap().kind, NodeKind::Label { text, .. } if text == "Skor: 42")
    );
}
