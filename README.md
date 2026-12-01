# RGE: a Godot-inspired 2D game engine in Rust

[![CI](https://github.com/MustafaDundar/rust-game-engine/actions/workflows/ci.yml/badge.svg)](https://github.com/MustafaDundar/rust-game-engine/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

RGE is a small, open-source 2D game engine written in Rust. If you have used Godot, it should
feel familiar: you build a **scene tree** of **nodes**, attach **scripts** with `ready` /
`process` / `physics_process` callbacks, and connect nodes with **signals**.

![Coin Collector demo](docs/screenshot.png)

> ⚠️ Early stage (v0.1). The API will change.

## Features

- **Scene tree**: nodes with names, paths (`"Player/Sprite"`, `"../Hud"`, `"/root/Main"`),
  groups, reparenting, deferred `queue_free`, and Godot-style unique names (`Coin`, `Coin2`, …)
- **Built-in nodes**: `Node`, `Node2D`, `Sprite2D`, `ColorRect`, `Circle2D`, `Camera2D`,
  `Area2D`, `Timer`
- **Scripts**: implement the `Script` trait and get `ready`, `process`, `physics_process`,
  `on_signal` and `exit_tree` callbacks
- **Signals**: `emit_signal` / `connect` with typed `Variant` arguments, plus built-in
  `timeout`, `area_entered` and `area_exited` signals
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
cargo run --example coin_collector
```

Move with the arrow keys or WASD, and press Esc to quit.

You need a recent stable Rust toolchain (1.88 or newer). On Linux, install your distribution's
Vulkan or GL drivers.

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
| `rge_core`   | Scene tree, nodes, scripts, signals, input, areas, draw list. No GPU.     |
| `rge_render` | wgpu renderer that turns a `DrawList` into instanced draw calls           |
| `rge`        | Window and main loop (winit), plus re-exports. This is the crate games use |

How a frame runs:

1. Window events update `Input`.
2. `physics_step` runs at a fixed rate: `physics_process`, then transforms, then area overlaps,
   then signals, then frees.
3. `process_step` runs once per frame: timers, then `process`, then signals, then frees.
4. `draw_list()` collects the visible nodes sorted by z, and the renderer draws them.

Signals are **deferred**: handlers run right after the current batch of callbacks. That way a
handler never runs while another script is mutably borrowed.

## Roadmap

- [ ] PNG and image loading (`image` crate)
- [ ] Text rendering and a basic UI (`Label`, `Button`)
- [ ] Audio (`AudioStreamPlayer`)
- [ ] Physics bodies (`CharacterBody2D` with `move_and_slide`, static colliders)
- [ ] Sprite sheets and `AnimatedSprite2D`
- [ ] Scene files (load and save a tree from RON or JSON)
- [ ] Tilemaps
- [ ] Web (WASM) and Android/iOS targets
- [ ] An editor

Contributions are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

## Türkçe özet

RGE, Rust ile yazılmış, Godot'dan esinlenen açık kaynaklı bir 2D oyun motorudur. Oyunlar
düğümlerden (node) oluşan bir sahne ağacıyla kurulur. Düğümlere `ready`, `process` ve
`physics_process` çağrıları alan script'ler eklenir, düğümler birbiriyle sinyallerle konuşur.
Örnek oyunu çalıştırmak için `cargo run --example coin_collector` komutunu kullanın.

## License

MIT. See [LICENSE](LICENSE).
