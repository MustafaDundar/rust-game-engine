# RGE: a Godot-inspired 2D game engine in Rust

[![CI](https://github.com/MustafaDundar/rust-game-engine/actions/workflows/ci.yml/badge.svg)](https://github.com/MustafaDundar/rust-game-engine/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

RGE is a small, open-source 2D game engine written in Rust. If you have used Godot, it should
feel familiar: you build a **scene tree** of **nodes**, attach **scripts** with `ready` /
`process` / `physics_process` callbacks, and connect nodes with **signals**.

| Coin Collector | Showcase |
|---|---|
| ![Coin Collector demo](docs/screenshot.png) | ![Showcase demo](docs/showcase.png) |

> ⚠️ Early stage (v0.1). The API will change.

## Features

- **Scene tree**: nodes with names, paths (`"Player/Sprite"`, `"../Hud"`, `"/root/Main"`),
  groups, reparenting, deferred `queue_free`, and Godot-style unique names (`Coin`, `Coin2`, …)
- **Built-in nodes**: `Node`, `Node2D`, `Sprite2D`, `AnimatedSprite2D`, `ColorRect`, `Circle2D`,
  `Label`, `Camera2D`, `CanvasLayer`, `Area2D`, `Timer`, `AudioStreamPlayer`
- **Scripts**: implement the `Script` trait and get `ready`, `process`, `physics_process`,
  `on_signal` and `exit_tree` callbacks
- **Signals**: `emit_signal` / `connect` with typed `Variant` arguments, plus built-in
  `timeout`, `area_entered`, `area_exited`, `animation_finished` and `finished` signals
- **Text**: `Label` with left, center and right alignment, multi-line text, and custom TTF/OTF
  fonts. Text uses a glyph atlas built with fontdue. The bundled default font is Fira Sans, which
  covers Turkish, Greek and Cyrillic characters
- **UI layers**: `CanvasLayer` draws HUDs and menus in screen space, unaffected by the camera
- **Sprite-sheet animation**: `AnimatedSprite2D` with named animations, looping or one-shot, and
  `flip_h`
- **Images**: load PNG or JPEG with `textures.load("player.png", pixelated)`
- **Audio**: one-shot sounds and `AudioStreamPlayer` with volume and pitch, played through kira.
  Supports WAV, OGG, MP3 and FLAC. A `synth` module generates retro sound effects in code. If no
  audio device is found, the game runs silently
- **Input map**: named actions (`ui_left`, `jump`, …), `get_axis`, `get_vector`, just-pressed
  and just-released state
- **Fixed-step physics loop** (60 Hz by default) with a variable-rate render loop
- **Area2D overlap detection** with circle and rectangle shapes
- **Instanced wgpu renderer** that batches by texture and draws anti-aliased circles, z-index
  ordering, tiling sprites and pixel-art filtering
- **Headless core**: `rge_core` has no GPU or window dependency, so game logic can be unit-tested

## Quick start

```bash
git clone https://github.com/MustafaDundar/rust-game-engine
cd rust-game-engine
cargo run --example coin_collector   # move with arrows/WASD, Esc quits
cargo run --example showcase         # text, animation, mouse, zoom
```

You need a recent stable Rust toolchain (1.88 or newer). On Linux, also install the ALSA headers
and your distribution's Vulkan or GL drivers, for example
`sudo apt install libasound2-dev mesa-vulkan-drivers`.

## A minimal game

```rust
use rge::prelude::*;

struct Player {
    speed: f32,
}

impl Script for Player {
    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        let dir = ctx.input().get_vector("ui_left", "ui_right", "ui_up", "ui_down");
        ctx.translate(dir * self.speed * delta);
    }
}

fn main() {
    rge::run(AppConfig::new("My Game"), |tree| {
        let root = tree.root();
        tree.add_child(
            root,
            Node::node2d("Player")
                .with_position(vec2(400.0, 300.0))
                .with_script(Player { speed: 300.0 })
                .with_child(Node::circle("Body", 20.0, Color::hex(0x4fc3f7))),
        );
    })
    .unwrap();
}
```

### Text, HUD and sound

```rust
let coin = tree.audio.load_file("assets/coin.ogg");
let hero = tree.textures.load("assets/hero.png", true)?;

Node::node2d("Main").with_children([
    Node::animated_sprite("Hero", hero, vec2(64.0, 64.0), 4, 2)
        .with_animation("idle", [0, 1, 2, 3], 6.0, true)
        .with_animation("attack", [4, 5, 6, 7], 12.0, false),
    Node::canvas_layer("Hud", 1).with_child(
        Node::label("Score", "Score: 0", 24.0, Color::WHITE).with_position(vec2(16.0, 16.0)),
    ),
]);

// In a script:
ctx.set_text("Hud/Score", format!("Score: {score}"));
ctx.play_sound(coin);
ctx.play_animation("Hero", "attack");
```

### Signals

```rust
// Wire a child's signal to a method of this node while building the scene...
Node::node("Main")
    .with_script(Main::default())
    .with_child(Node::timer("SpawnTimer", 1.0, false, true))
    .with_connection("SpawnTimer", "timeout", "on_spawn");

// ...and handle it in the script.
impl Script for Main {
    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        if method == "on_spawn" { /* ... */ }
    }
}
```

## Architecture

| Crate        | What it does                                                             |
|--------------|--------------------------------------------------------------------------|
| `rge_core`   | Scene tree, nodes, scripts, signals, input, areas, text layout, animation and the audio API. No GPU or audio device needed |
| `rge_render` | wgpu renderer that turns a `DrawList` into instanced draw calls, with separate world and screen projections |
| `rge`        | Window and main loop (winit), audio playback (kira), plus re-exports. This is the crate games use |

How a frame runs:

1. Window events update `Input`.
2. `physics_step` runs at a fixed rate: `physics_process`, then transforms, then area overlaps,
   then signals, then frees.
3. `process_step` runs once per frame: timers and animations, then `process`, then signals, then
   frees.
4. The audio backend plays queued sounds and reports finished players.
5. `draw_list()` collects the visible nodes sorted by canvas layer and z, and lays out text into
   the glyph atlas. The renderer then draws them.

Signals are **deferred**: handlers run right after the current batch of callbacks. That way a
handler never runs while another script is mutably borrowed.

## Roadmap

- [x] PNG and JPEG loading
- [x] Text rendering (`Label`) with a bundled font
- [x] Screen-space UI layers (`CanvasLayer`)
- [x] Audio (`AudioStreamPlayer`, one-shot sounds, generated effects)
- [x] Sprite sheets and `AnimatedSprite2D`
- [ ] UI controls (`Button`, `Panel`, anchors and containers)
- [ ] Physics bodies (`CharacterBody2D` with `move_and_slide`, static colliders)
- [ ] Tweens (`create_tween()`) and particles
- [ ] Scene files (load and save a tree from RON or JSON)
- [ ] Crisp zoomed text (SDF fonts)
- [ ] Tilemaps
- [ ] Web (WASM) and Android/iOS targets
- [ ] An editor

Contributions are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

## Türkçe özet

RGE, Rust ile yazılmış, Godot'dan esinlenen açık kaynaklı bir 2D oyun motorudur. Oyunlar
düğümlerden (node) oluşan bir sahne ağacıyla kurulur. Düğümlere `ready`, `process` ve
`physics_process` çağrıları alan script'ler eklenir, düğümler birbiriyle sinyallerle konuşur.
Yazı (Türkçe karakter desteğiyle), arayüz katmanı, sprite animasyonu, PNG yükleme ve ses de
destekleniyor. Örnekleri çalıştırmak için `cargo run --example coin_collector` ve
`cargo run --example showcase` komutlarını kullanın.

## License

MIT. See [LICENSE](LICENSE).
