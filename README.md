# RGE: a Godot-inspired 2D game engine in Rust

[![CI](https://github.com/MustafaDundar/rust-game-engine/actions/workflows/ci.yml/badge.svg)](https://github.com/MustafaDundar/rust-game-engine/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

RGE is a small, open-source 2D game engine written in Rust. If you have used Godot, it should
feel familiar: you build a **scene tree** of **nodes**, attach **scripts** with `ready` /
`process` / `physics_process` callbacks, and connect nodes with **signals**.

**Try it in the browser:** [mustafadundar.github.io/rust-game-engine](https://mustafadundar.github.io/rust-game-engine/)
(19 demos, built and published by CI on every push).

| Tilemap (auto-tiled terrain, painted with the mouse, hot reloaded) | Debug overlay: F3 stats, F4 collision shapes |
|---|---|
| ![Tilemap demo](docs/tilemap.png) | ![Debug overlay](docs/debug_overlay.png) |
| **Platformer** | **Start menu** (a `VBoxContainer`; the volume slider has gamepad/keyboard focus) |
| ![Platformer demo](docs/platformer.png) | ![Platformer menu](docs/platformer_menu.png) |
| **Scene file** (level, particles and one-way platforms from `.ron`) | **Scene editor**, itself made with RGE |
| ![Scene file demo](docs/scene_file.png) | ![Scene editor](docs/editor.png) |
| **In the browser** (WebAssembly, WebGL2 fallback) | **Stretch modes**: one 320×180 design, 4:3 with bars and ultra-wide with `Expand` |
| ![Tilemap demo running in Chrome](docs/web.png) | ![Stretch demo](docs/stretch.png) |
| **Touch controls** (phone-sized browser, two fingers: run + jump) | **RigidBody2D** (the `physics` example after Space blasted the pyramid) |
| ![Touch controls on a phone](docs/touch.png) | ![Physics demo](docs/physics.png) |
| **Coin Collector** | **Showcase** |
| ![Coin Collector demo](docs/screenshot.png) | ![Showcase demo](docs/showcase.png) |
| **Meshes in 3D** (the `meshes_3d` example: no files, all made in code) | |
| ![Meshes in 3D](docs/meshes_3d.png) | |

> ⚠️ Early stage (v0.1). The API will change.

## Features

- **Scene tree**: nodes with names, paths (`"Player/Sprite"`, `"../Hud"`, `"/root/Main"`),
  groups, reparenting, deferred `queue_free`, and Godot-style unique names (`Coin`, `Coin2`, …)
- **Built-in nodes**: `Node`, `Node2D`, `Sprite2D`, `AnimatedSprite2D`, `ColorRect`, `Circle2D`,
  `Label`, `Button`, `Camera2D`, `CanvasLayer`, `Area2D`, `StaticBody2D`, `CharacterBody2D`,
  `RigidBody2D`, `RayCast2D`, `AnimationPlayer`, `AnimationTree`, `CPUParticles2D`, `Timer`,
  `AudioStreamPlayer`, `AudioStreamPlayer2D`, `AudioListener2D`, `NavigationRegion2D`,
  `NavigationAgent2D`, `NavigationObstacle2D`
- **First 3D**: `MeshInstance3D` with Godot's primitive meshes or your own, `StandardMaterial3D` with
  metal, roughness and glow, a sun (`DirectionalLight3D`), lamps (`OmniLight3D`, `SpotLight3D`), a
  `WorldEnvironment` with ambient light, shadows of all three kinds of light, and `Camera3D`, with 2D drawn in
  front. In code, scene files, tweens, animations and the editor. See [3D](#3d)
- **Scene files**: the engine's version of Godot's `.tscn` and `PackedScene`. You describe a tree
  in a readable RON file and load it with `tree.load_scene(parent, "level.ron")`. Scenes can be
  instanced inside other scenes, and a live tree can be saved back with `PackedScene::pack`.
  Scripts are referenced by name, and scripts read per-node settings with `ctx.meta_f32("speed",
  …)`. Typos in field names are reported as errors instead of being silently ignored
- **Scene editor** for Linux, Windows and macOS: scene tree, zoomable view, properties, undo and
  a Run button. It is an RGE application itself, and keeps the comments and layout of your files.
  See [Scene editor](#scene-editor)
- **Particles**: `CPUParticles2D` follows Godot's emission timing (`amount`, `lifetime`,
  `explosiveness`, `one_shot`). Particles can be emitted from a point, circle, rectangle or ring,
  and have spread, gravity, damping, spin, and a color and size ramp over their lifetime. One-shot
  emitters send a `finished` signal when done
- **Tilemaps**: `TileMapLayer` and `TileSet` work like Godot 4's. Paint cells with `set_cell`,
  `set_cells_terrain` or ASCII maps, and convert positions with `local_to_map` and `map_to_local`.
  Terrains pick their edge tiles automatically from the 4 neighbours (Godot's "match sides" mode,
  16 tiles per terrain). Solid and one-way tiles are **merged into as few collision rectangles as
  possible**, so bodies never snag on the seams between tiles. Only visible cells are drawn
- **Hot reload**: `FileWatcher` reloads scenes when they change on disk, and
  `PackedScene::dependencies()` lists every file a scene uses
- **One-way platforms**: jump through them from below and land on top. To drop down, turn off the
  platform's collision layer in the body's mask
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
- **Audio**: one-shot sounds and `AudioStreamPlayer` with volume and pitch, played through kira;
  positional `AudioStreamPlayer2D` with distance falloff and panning, and `AudioListener2D`.
  Supports WAV, OGG, MP3 and FLAC. A `synth` module generates retro sound effects in code. If no
  audio device is found, the game runs silently
- **Input map**: named actions (`ui_left`, `jump`, …) with `get_axis`, `get_vector` and
  `get_action_strength`, plus just-pressed and just-released state. Like Godot, a press shows up
  both in the next frame and in the next physics tick, so jumps are not lost when the screen runs
  faster than physics (for example 144 Hz)
- **Gamepads** (gilrs): buttons are named by position (`South` = Xbox A or PlayStation ✕). Sticks
  are analog with a dead zone, and the default `ui_*` actions already include the D-pad, the
  left stick, A and B
- **Camera2D** works like Godot's: limits, position smoothing (same formula as Godot), drag
  margins and offset. Screen shake is an extra: `tree.shake_camera(strength, seconds)`
- **Debug overlay**: F3 shows FPS, nodes, quads, bodies, tweens and particles. F4 draws every 2D
  collision shape (bodies, areas, merged tile colliders, one-way edges)
- **Fixed-step physics loop** (60 Hz by default) with a variable-rate render loop
- **Character physics**: `CharacterBody2D.move_and_slide()` works like Godot's. It uses swept
  collision, so fast bodies do not tunnel through walls. It slides along surfaces, reports
  `is_on_floor`, `is_on_wall` and `is_on_ceiling`, and supports floor snapping and grounded or
  floating motion modes. Defaults match Godot: 4 slides, a 45° floor angle and a 0.08 safe margin.
  Rotated `StaticBody2D` and `RigidBody2D` boxes collide exactly, so a turned box is a ramp:
  characters walk up and down it, stand still on it (`floor_stop_on_slope`) and are blocked by
  slopes steeper than the floor angle (`floor_block_on_wall`)
- **Collision layers and masks** for bodies and areas
- **Area2D** emits `area_entered`, `area_exited`, `body_entered` and `body_exited`. Shapes can be
  circles or rectangles
- **AnimationPlayer**: keyframe tracks for position, rotation, scale and color, plus method
  tracks that call script functions. Nearest, linear and cubic interpolation, Godot's per-key
  easing curve, linear and ping-pong loops, `play_backwards`, `pause`, `seek`, `queue`,
  `autoplay` and Godot's signals. Animations can be written in scene files
- **AnimationTree**: Godot's state machine (travel, conditions, cross-fades, at-end
  transitions, priorities, nested machines), 1D/2D blend spaces and blend trees (`Blend2/3`,
  `Add2/3`, `Sub2`, `OneShot`, `TimeScale`, `TimeSeek`, `Transition`) with track filters
- **Ray casts**: a `RayCast2D` node updates every physics frame like Godot's. `intersect_ray`
  and `intersect_point` query the world directly, with masks, exclusions, areas and
  `hit_from_inside`
- **Tweens**: Godot's `Tween` API with `tween_property` (position, rotation, scale, modulate),
  `tween_interval`, `tween_callback`, `parallel`, `chain`, `set_loops`, relative values and
  delays. All 12 transition types and 4 ease types follow Godot's easing equations
- **Buttons** for mouse UI, with hover and pressed states and the `pressed`, `button_down`,
  `button_up`, `mouse_entered` and `mouse_exited` signals. **Anchors** keep UI pinned to window
  edges or the center when the window is resized
- **Rigid body physics** (`RigidBody2D`): boxes and balls that fall, stack, tumble, roll, bounce
  and slide, with mass, friction, bounce, damping, impulses and forces, sleeping, freezing,
  `lock_rotation` and contact signals. A sequential-impulse solver with warm starting, a block
  solver for resting faces and split impulses, using Godot's default gravity, damping, iteration
  and sleep settings. Static bodies (rotated too), tilemaps and characters are obstacles;
  characters can stand on rigid bodies
- **UI containers and focus**: `VBoxContainer`, `HBoxContainer`, `MarginContainer`,
  `CenterContainer` and `PanelContainer` lay out buttons, labels and sliders (with separation,
  alignment and fill like Godot's defaults); `HSlider` with `value_changed`; `CheckBox`, `CheckButton` and radio groups; `LineEdit` text
  fields (with the on-screen keyboard on Android, iOS and in mobile browsers); `TextEdit` for text of many
  lines, with undo; `Tree` for items inside items, with columns; `ProgressBar`; keyboard/gamepad focus
  that moves to the nearest control with `ui_up/down/left/right` and presses with `ui_accept`
- **Instanced wgpu renderer** that batches by texture and draws anti-aliased circles, z-index
  ordering, tiling sprites and pixel-art filtering
- **Stretch modes** like Godot's *Display → Window → Stretch*: design for one base resolution and
  let the engine fit any window or phone screen. `canvas_items` (sharp, text is re-rasterized at
  the screen's resolution) or `viewport` (true low-res pixel art), aspect `keep` / `expand` /
  `keep_width` / `keep_height` / `ignore`, integer scaling, a scale factor, and correct mouse
  coordinates through the black bars
- **Touch screens**: multitouch, the first finger acts as the mouse (so `Button` menus work on
  phones, like Godot's `emulate_mouse_from_touch`), `TouchScreenButton` (holds an input action,
  pass-by press for d-pads, shown only on touch screens if you like) and a `TouchJoystick` that
  gives analog `get_vector` input. Keyboard, gamepad and touch all drive the same actions
- **Audio buses** like Godot's AudioServer: `Master` plus your own (`Music`, `SFX`…) with volume
  in dB or 0–1, mute and routing; looping music with an optional intro; `AudioStreamPlayer.bus`
- **Save data** like Godot's `user://`: a per-game folder on desktops, the app's private storage
  on Android and `localStorage` in browsers, written atomically. `ConfigFile` reads and writes
  Godot's settings format, and `fs::save_ron` / `load_ron` store any `serde` struct
- **Runs on Android**: the same game code builds into an APK (NativeActivity, so no Java,
  Kotlin or Gradle). `tools/build_android.sh` builds, aligns (16 KB pages) and signs it
- **Runs on iPhone and iPad**: `tools/build_ios.sh` builds any example into an iOS app (no Xcode
  project needed) and can launch it in the simulator. HUDs can follow the display's safe area,
  away from the notch and the home indicator
- **Runs in the browser**: the same game code compiles to WebAssembly and renders with WebGPU,
  falling back to WebGL2 where WebGPU is missing. Files can be embedded into the binary
  (`embed_files!`, like Godot's exported `.pck`), so scene files and textures work on the web too
- **Headless core**: `rge_core` has no GPU or window dependency, so game logic can be unit-tested

## Quick start

```bash
git clone https://github.com/MustafaDundar/rust-game-engine
cd rust-game-engine
cargo run --example tilemap          # tile level, slimes with RayCast2D, paint tiles, hot reload
cargo run --example scene_file       # level loaded from .ron, particles, save/reload
cargo run --example platformer       # menu, physics, tweens, moving platform
cargo run --example stretch          # one 320x180 design in any window size; resize it
cargo run --example ui               # settings screen: tabs, scrolling list, save slots, text field, check boxes
cargo run --example notebook         # pages in a Tree, written in a TextEdit, saved to user://
cargo run --example dialogue         # NPC conversation: rich text, effects, typewriter, choices
cargo run --example pathfinding      # AStarGrid2D maze: click to walk, slimes chase you
cargo run --example shaders          # materials: flash, outline, dissolve, wave, blend modes
cargo run --example animation_tree   # knight: state machine, walk/run blend space, look at the mouse
cargo run --example navigation       # a crowd of bots: navigation mesh, paths, avoidance
cargo run --example positional_audio # walk around a camp: sounds fade with distance and pan
cargo run --example lights           # normal-mapped bricks under a torch and a low sun with shadows
cargo run --example star_map         # zoom into a sky full of labels that stay sharp (MSDF fonts)
cargo run --example physics_3d       # 3D: walk, jump, ride a lift, throw balls at crates
cargo run --example physics          # RigidBody2D playground: boxes, balls, rocks, a bowl, a wrecking ball on a chain
cargo run --example coin_collector   # move with arrows/WASD, Esc quits
cargo run --example showcase         # text, animation, mouse, zoom
```

You need a recent stable Rust toolchain (1.88 or newer). On Linux, also install the ALSA and udev
headers and your distribution's Vulkan or GL drivers, for example
`sudo apt install libasound2-dev libudev-dev mesa-vulkan-drivers`.

### In the browser

The demos are online at [mustafadundar.github.io/rust-game-engine](https://mustafadundar.github.io/rust-game-engine/):
every push to `main` builds them and publishes them to the `gh-pages` branch. To build them
yourself:

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130   # must match wasm-bindgen in Cargo.lock
tools/build_web.sh                                 # or: tools/build_web.sh platformer
python3 -m http.server -d dist/web 8080            # open http://localhost:8080
```

`build_web.sh` compiles each example with the size-optimized `web` profile, runs `wasm-bindgen`
(and `wasm-opt` if it is installed) and writes one page per demo plus an index page. Browsers only
start audio after a user gesture, so sound turns on with the first key press or click. Games that
load files embed them for the web build:

```rust
#[cfg(target_arch = "wasm32")]
rge::embed_files!("examples/scenes/tile_level.ron", "examples/assets/tileset.png");
```

Loaders (`PackedScene::load`, `Textures::load`, `Fonts::load_file`) read embedded files first and
fall back to the disk, so the native build still hot reloads the real files.

### On Android

```bash
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk
# Android SDK with: ndk;30.0.16248370  build-tools;37.0.0  platforms;android-37.0, plus a JDK
ANDROID_HOME=~/Android/Sdk tools/build_android.sh   # -> dist/android/rge-platformer.apk
adb install -r dist/android/rge-platformer.apk
```

The APK is the platformer example with its touch controls. Every CI run also builds it (the
`rge-platformer-apk` artifact). An Android app is a library with an `android_main` entry point;
`crates/rge_android_demo` shows the whole pattern: it hands the app to RGE and calls the example's
normal `main`:

```rust
#[unsafe(no_mangle)]
fn android_main(app: rge::android::AndroidApp) {
    rge::android::init(app);
    my_game::main(); // calls rge::run(...) as on desktop
}
```

The window surface is recreated when the app comes back from the background, and the back button
acts as Escape (`ui_cancel`). Gamepads are not supported on Android yet.

### On iPhone and iPad

On a Mac with Xcode 26:

```bash
rustup target add aarch64-apple-ios-sim aarch64-apple-ios
tools/build_ios.sh platformer --run     # build, boot an iPhone simulator, install and launch
tools/build_ios.sh platformer --device  # a device build in dist/ios/platformer.app
```

An iOS game is an ordinary example or binary: `rge::run` works unchanged, the script just wraps
the executable in an app bundle (Info.plist, icon, landscape orientation) and signs it. For a
real device set `CODESIGN_IDENTITY` and `PROVISIONING_PROFILE` and install with
`xcrun devicectl device install app`. Every CI run builds the app, starts it in the iOS
simulator and keeps the screenshot the game takes of itself (the `rge-ios` artifact).

Touch controls show from the start, `LineEdit`s open the on-screen keyboard, sound plays through
Core Audio and save data goes to the app's `Library/Application Support`. Build with Xcode 26
for now: apps built with the iOS 27 SDK must use UIKit's scene life cycle to launch, and winit
0.30 does not yet (apps built with Xcode 26 run on iOS 27 too).

Start games in the simulator with the script: wgpu 31.0.1 stops there right after the start, and
the script builds the simulator app with a corrected copy of one wgpu crate. Devices use wgpu as
it is.

### Screenshots

`tree.save_screenshot("user://shot.png")` saves the next frame as a PNG, like Godot's
`get_viewport().get_texture().get_image().save_png(..)`. Setting `RGE_SCREENSHOT=path[@seconds]`
makes any game save one by itself (after a second by default), which is how CI photographs the
game in the iOS simulator. In-memory frames are `rge_core::Image` values. Browsers do not
support screenshots yet.

### Safe area

Phones have notches, rounded corners and home indicators. `tree.display_safe_area()` (Godot's
`DisplayServer.get_display_safe_area()`) is the part of the window they leave free, and
`tree.viewport_safe_area()` is the same in viewport units. A `CanvasLayer` with
`follow_safe_area` places its nodes in it, so anchors keep the HUD and touch buttons clear:

```rust
Node::canvas_layer("Hud", 1)
    .with_follow_safe_area(true) // `follow_safe_area: true` in scene files
    .with_children([/* anchored as usual */])
```

On desktops the whole window is safe; set `RGE_SAFE_AREA_INSETS=left,top,right,bottom` (pixels)
to try a notch.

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

### Scene files

```ron
// level.ron
(
    name: "Level",
    children: [
        (name: "Ground", type: "StaticBody2D", position: (512, 600), shape: Rect(size: (1024, 80)),
         children: [(name: "Fill", type: "ColorRect", size: (1024, 80), position: (-512, -40), color: "#457b9d")]),
        (name: "Ledge", type: "StaticBody2D", one_way: true, position: (300, 460), shape: Rect(size: (200, 12))),
        (name: "Player", type: "CharacterBody2D", script: "Player", shape: Rect(size: (28, 28)),
         meta: {"speed": 260.0}),
        (name: "Coin1", instance: "coin.ron", position: (300, 420)),
        (name: "Sparks", type: "CPUParticles2D", amount: 40, lifetime: 0.7, direction: (0, -1),
         initial_velocity: (40, 90), color: "#ffd166", color_end: "#e6394600"),
    ],
)
```

```rust
tree.scripts.register::<Player>("Player");          // name used in the file
let level = tree.load_scene(tree.root(), "level.ron")?;
// ...later, write the live tree back to disk:
PackedScene::pack(&tree, level, "scenes").unwrap().save("saved.ron")?;
```

### Scene editor

```bash
cargo run -p rge_editor                                            # or with a scene:
cargo run -p rge_editor -- crates/rge/examples/scenes/level.ron
```

![Scene editor](docs/editor.png)

It opens and saves the same `.ron` files that games load with `load_scene`. The scene in it is a
picture: no physics, animations, sounds or scripts run while you edit.

- **Scene tree** (left): add, delete, rename (F2 or a double click) and drag nodes to reorder them
  or give them another parent. A node stays where it is on the screen then; hold Alt to keep its
  numbers instead. The eye hides a node. Node paths in signal connections, joints and animations
  follow renamed and moved nodes.
- **View** (middle): click to select, click again for the node below, drag to move, drag from an
  empty place to select what is inside a rectangle. The wheel zooms, the middle button or Space
  and a drag pans. *Lights* off shows night scenes in full color, *Shapes* shows collision shapes.
- **Properties** (right): values in the file are bright, defaults are dimmed, × goes back to the
  default. Enter or leaving a field takes the value over (Shift+Enter starts a new line); one that
  cannot be used turns red, leaves the scene as it is and waits until you select the node again.
  Lists, shapes and everything without a field of its own are edited as RON text.
- **Files stay yours**: only the text of what you change is replaced. Comments, layout, unknown
  scripts, metadata and missing files stay as they are, and undoing everything gives the same
  bytes again. A failed save leaves the old file alone, write-protected files are not replaced,
  changes by other programs are noticed, and the editor asks before it drops anything, also a value
  that is still being typed. Unsaved work is offered again after a crash. Nodes that are pasted into
  a scene in another folder still find their files.
- **Problems**: missing files, paths to nodes that are not there, and pictures and shaders that the
  GPU refuses are listed; the rest of the scene is shown all the same.
- **Run** (F5) saves the scene and starts it in a process of its own; what it prints is shown
  below the view, the last 2000 lines of it. Scripts are in your game's program, so tell the editor in *Setup* how to start
  it, once per project (the nearest folder with a `Cargo.toml`). The path of the scene replaces
  `{scene}` in the command and is in the variable `RGE_SCENE`:

  ```text
  cargo run -- {scene}
  cargo run -p rge --example scene_file
  ```

  ```rust
  let scene = std::env::var("RGE_SCENE").unwrap_or("scenes/level.ron".into());
  ```

  Without a command the scene is shown without its scripts.

| Keys (Cmd instead of Ctrl on a Mac) | |
|---|---|
| Ctrl+N, Ctrl+O, Ctrl+S, Ctrl+Shift+S | New, open, save, save as |
| Ctrl+Z, Ctrl+Shift+Z or Ctrl+Y | Undo, redo |
| Ctrl+X, Ctrl+C, Ctrl+V, Ctrl+D | Cut, copy, paste (nodes are text on the clipboard), duplicate |
| Ctrl+Shift+A, F2, Delete | Add a node, rename, delete |
| Alt+Up, Alt+Down | Move among the siblings |
| Arrows, with Shift | Move by 1, or by a step of the grid |
| Shift or Ctrl and a click | Select more nodes |
| F, Shift+F, Ctrl+0, G | Show the selection, show all, 100 %, snap to the grid |
| F5, F8, Esc | Run, stop, cancel or select nothing |

3D nodes are edited with the numbers of their properties; the view shows the 2D nodes only. The mesh or
material of a `MeshInstance3D` is a list of types, whose properties are in the rows below it. Those with a
name (`#wood`) are shared: what you change there changes for all nodes that use it. New names are written in the
`resources` row of the root. Copied nodes take what they use along, also into another scene.

Not there yet: a 3D view; handles to turn, scale and resize; changing several nodes' properties at once;
editing the inside of an instance in place (*Open scene* opens its file); a color picker; signals
other than as text; painting tile maps; editing animations and scripts. Copies of joints and
other nodes with paths still point to the original nodes. Setting a property of thousands of nodes
one after another gets slow, and on a Mac *Quit* in the Dock closes the editor without a question
(Cmd+Q and the window's button ask).

### Stretch modes (multiple resolutions)

```rust
// Godot's recommendation for most 2D games: sharp at any size, no black bars.
let config = AppConfig::new("My game").with_stretch(ContentScale::canvas_items(1280.0, 720.0));
// Pixel art: render at 320x180, scale by whole numbers, black bars around.
let config = AppConfig::new("My game").with_stretch(ContentScale::pixel_art(320.0, 180.0));
```

Scripts keep working in viewport units: `tree.viewport_size()` is the stretched size, anchors
stick to its edges and the mouse position is already converted. `tree.set_content_scale(..)`
changes it at runtime (the `stretch` example cycles through every mode with the 1/2/3 keys).
In the browser a stretched game fills the page.

### Rigid bodies

```rust
// A crate: the body is centered on the node and invisible, so give it a look.
let size = vec2(48.0, 48.0);
tree.add_child(root, Node::rigid_body("Crate", Shape2D::Rect { size })
    .with_position(vec2(400.0, 100.0))
    .with_rigid(|b| { b.mass = 2.0; b.friction = 0.8; })
    .with_child(Node::rect("Look", size, Color::hex(0xe76f51)).with_position(-size * 0.5)));

tree.apply_central_impulse(crate_id, vec2(0.0, -600.0));   // a kick
tree.apply_impulse(crate_id, vec2(200.0, 0.0), vec2(0.0, -24.0)); // a kick that also spins it
tree.physics_settings_mut().gravity = vec2(0.0, 400.0);    // moon gravity
```

Like in Godot, let the simulation move rigid bodies (impulses, forces, velocities) instead of
setting their position every frame. With `contact_monitor` a body emits `body_entered` /
`body_exited`. A character that should push crates applies an impulse to what
`slide_collisions()` reports.

A rotated `StaticBody2D` is the quickest way to build a ramp:

```rust
Node::static_body("Ramp", Shape2D::Rect { size: vec2(600.0, 40.0) })
    .with_position(vec2(400.0, 300.0))
    .with_rotation(-25f32.to_radians())
```

### Keyframe animation

An `AnimationPlayer` animates its parent's children from keyframes. Track paths are
`"Node:property"`, and the properties are the ones tweens use: `position`, `position:x`,
`position:y`, `rotation`, `scale`, `modulate` and `modulate:a`. The coins in the examples spin
with one (`examples/scenes/coin.ron`). Shortened, with a method track added:

```ron
(name: "Anim", type: "AnimationPlayer", autoplay: "spin", library: {
    "spin": (length: 1.6, loop_mode: Linear, tracks: [
        // (time, value) or (time, value, easing): -1.6 eases in and out
        (path: "Body:scale", keys: [(0, (1, 1)), (0.3, (0.12, 1), -1.6), (0.6, (1, 1))]),
        (path: "Glow:scale", keys: [(0, (1, 1)), (0.8, (1.3, 1.3)), (1.6, (1, 1))], interpolation: Cubic),
        (path: ".", calls: [(0.3, "on_edge")]),   // calls the coin script's on_signal("on_edge")
    ]),
}),
```

The same in code, then played from a script:

```rust
let jump = Animation::new(0.4)
    .value_track("Sprite:scale", [(0.0, vec2(1.0, 1.0)), (0.1, vec2(1.3, 0.7)), (0.4, vec2(1.0, 1.0))])
    .method_track(".", [(0.1, "on_takeoff")]);
let player = AnimationPlayer::new().with_animation("jump", jump);
// ...
ctx.play_animation("Anim", "jump");           // same call as for AnimatedSprite2D
ctx.tree.animation_player_mut(anim).unwrap().queue("idle");
```

Like Godot, the player emits `animation_started`, `animation_finished` (not for loops),
`animation_changed` when the queue moves on, and `current_animation_changed`.

### Joints

```rust
// Paths go from the joint to the bodies. An empty node_b pins node_a to the world.
Node::pin_joint("Hinge", "../Door", "../Frame").with_position(hinge_point),
Node::spring_joint("Spring", "../Ceiling", "../Crate", 80.0),        // 80 px along the joint's +Y
Node::groove_joint("Rail", "../Track", "../Cart", 200.0, 0.0),       // Cart slides along 200 px
// Pin options: softness, angular limits, and a motor.
Node::pin_joint("Wheel", "../Car", "../Tire").with_joint(|j| {
    if let JointKind::Pin { motor_enabled, motor_target_velocity, .. } = &mut j.kind {
        *motor_enabled = true;
        *motor_target_velocity = 6.0;   // radians per second
    }
}),
```

The joints follow Godot's `PinJoint2D`, `DampedSpringJoint2D` and `GrooveJoint2D`, with
Godot's parameters and defaults. The solver is Chipmunk2D's, as in Godot's own 2D physics, and
joints are solved together with contacts. By default joined bodies don't collide with each other
(`disable_collision`). Bodies joined into one group fall asleep and wake up together. One
deliberate difference: a pin inside its rotation limits turns freely, as in Chipmunk's
`cpRotaryLimitJoint`; Godot's port locks it there. Press F4 to see joints. The physics example
has a wrecking ball on a chain and a crate hanging on a spring.

### Paths and moving platforms

```rust
// A Path2D holds a Curve2D (straight points, or Bézier handles with add_point);
// a PathFollow2D child sits `progress` pixels along it.
Node::path("Track", Curve2D::from_points([vec2(1060.0, 470.0), vec2(1280.0, 470.0)]))
    .with_children([
        Node::path_follow("Follow")
            .with_path_follow(|f| f.rotates = false)
            .with_child(Node::static_body("Platform", Shape2D::Rect { size: vec2(140.0, 22.0) })),
        // Swing it back and forth: "progress" and "progress_ratio" animate like any property.
        Node::animation_player("Anim", AnimationPlayer::new()
            .with_animation("swing", Animation::new(1.5)
                .with_loop(LoopMode::PingPong)
                .value_track("Follow:progress_ratio", [(0.0, 0.0), (1.5, 1.0)]))
            .with_autoplay("swing")),
    ]),
```

Curves are baked into points 5 px apart (`bake_interval`) like Godot's, and followers loop,
rotate, interpolate and take `h_offset`/`v_offset` as in Godot (`set_path_progress`,
`closest_offset` and more). The engine measures how static bodies and tile maps move between
physics steps, as Godot does for AnimatableBody2D, so moving platforms need no code.
`move_and_slide` carries characters standing on them, and jumping off adds the platform's speed
(`platform_on_leave`, default `AddVelocity`). Rigid bodies ride along through friction. F4 shows
paths. The platformer's moving platform is built this way.

### Polygons and lines

```rust
// Draw: a filled polygon (convex or concave) and a line with round joints.
Node::polygon("Hill", outline.clone(), Color::hex(0x3d405b)),
Node::line("Rim", top_edge, 6.0, Color::hex(0x81b29a)).with_line(|l| {
    l.joint_mode = LineJoint::Round;      // Sharp (default), Bevel or Round
    l.end_cap_mode = LineCap::Round;      // None (default), Box or Round
}),

// Collide: any simple outline on a static body or area, like Godot's CollisionPolygon2D.
Node::static_body("Terrain", Shape2D::EMPTY)
    .with_child(Node::collision_polygon("Shape", outline)),

// A convex shape (3 to 8 points) for any body, rigid ones included.
Node::rigid_body("Rock", Shape2D::convex(&points).unwrap()),
```

Concave outlines are split into convex pieces of at most 8 points, as Godot does. Characters
walk on them, rigid bodies roll on them, and rays and areas see them. Rigid polygons get
Box2D-style contacts (reference face and clipping) and inertia from their area. Polygons are
triangulated once and drawn as triangles in the same batch as sprites. In scene files:
`type: "Polygon2D"`, `"Line2D"` and `"CollisionPolygon2D"` take `points`, and shapes can be
`Convex(points: [...])`. The physics example has a concave bowl and polygon rocks (press E).
Not done yet: textured polygons, and polygon shapes for `CharacterBody2D` itself, which moves
with the polygon's bounding box.

### Ray casts

A `RayCast2D` casts from its node to `target_position` at the start of every physics frame, so
`physics_process` reads fresh results. By default it ignores its parent body, hits layer 1 and
points 50 px down, as in Godot. The slimes in the tilemap example patrol with two of them
(see `examples/scenes/slime.ron`):

```rust
// In the scene file: (name: "Ledge", type: "RayCast2D", position: (14, 0), target_position: (0, 24))
let floor_ahead = ctx.raycast("Ledge").is_some_and(|r| r.is_colliding());
if !floor_ahead {
    self.dir = -self.dir; // turn around at the edge
}

// One-off queries, like PhysicsDirectSpaceState2D.intersect_ray:
let query = RayQuery::new(from, to).with_mask(1).with_exclude([player]);
if let Some(hit) = ctx.tree.intersect_ray(&query) {
    println!("hit {:?} at {} facing {}", hit.collider, hit.position, hit.normal);
}
```

Press F4 to see rays: red up to the hit point with a tick along the surface normal.

### Menus: containers, sliders and focus

```rust
Node::canvas_layer("Menu", 1).with_child(
    Node::panel("Options")                       // background + 16 px margins
        .with_anchor(vec2(0.5, 0.5))
        .with_pivot(vec2(0.5, 0.5))              // stays centered whatever its size
        .with_child(Node::vbox("Box").with_separation(12.0).with_children([
            Node::label("Title", "Options", 32.0, Color::WHITE).with_align(HAlign::Center),
            Node::hslider("Music", 0.0, 1.0, 0.8, 240.0).with_step(0.05),
            Node::button("Back", "Back", vec2(240.0, 48.0)),
        ])),
)
// later: tree.grab_focus(back_button); connect "value_changed" on the slider
```

Containers re-layout every frame, so text changes and window resizes just work. Scene files
support them too (`type: "VBoxContainer"`, `separation`, `alignment`, `margins`, `pivot`,
`type: "HSlider"` with `min_value`/`max_value`/`step`/`value`).

### Scrolling lists and drop-downs

```rust
Node::scroll_container("Scroll", vec2(460.0, 440.0))          // Godot's ScrollContainer
    .with_scroll_modes(ScrollMode::Disabled, ScrollMode::Auto)    // a vertical list
    .with_follow_focus(true)                                      // keyboard/gamepad scrolls too
    .with_child(Node::vbox("List").with_children(rows)),
Node::option_button("Quality", ["Low", "Medium", "High"], vec2(200.0, 36.0)),  // item_selected(i)
```

A scroll container scrolls with the mouse wheel (an eighth of the view per notch, as in Godot),
by dragging with touch or the mouse (with fling), or with its scroll bars. It clips its content:
draw items carry a clip rectangle, and the renderer turns it into a GPU scissor. Controls
scrolled out of view can't be clicked, and a press that turns into a drag never presses a button.
An `OptionButton` opens on press like Godot's, its list pops up over everything, and it works
from the keyboard. The new `ui` example is a settings screen built from these controls, and it
saves to `user://settings.cfg`.

### 2D lighting

```rust
Node::canvas_modulate("Night", Color::hex(0x3a4170)),               // darkens the world
Node::point_light("Torch", 230.0, Color::hex(0xffad5c))              // Godot's PointLight2D
    .with_position(vec2(120.0, 510.0))
    .with_light(|l| l.energy = 1.6),
// Flicker it: tween or keyframe "energy" (and "color") like any other property.
tree.create_tween(torch).tween_property(torch, "energy", 1.2f32, 0.15);
```

A `CanvasModulate` tints everything in the world, and each `PointLight2D` adds its color back
on top (Godot's Add mode): the renderer draws the lights into a light map, then multiplies the
world by it. Lights are soft circles of `radius`, or a `texture` scaled by `texture_scale`.
Only the world is lit: `CanvasLayer` content (the HUD) is untouched, and a scene with no
lighting nodes renders exactly as before. The `scene_file` example is now a night scene with
flickering torches, moonlight and a lantern on the player; press L to switch the lighting off.

Shadows work as in Godot: give a light `shadow_enabled` and put `LightOccluder2D` outlines on
things that should block it.

```rust
Node::point_light("Torch", 230.0, Color::hex(0xffad5c)).with_light(|l| l.shadow_enabled = true),
Node::light_occluder("Shadow", [vec2(-20.0, -20.0), vec2(20.0, -20.0), vec2(20.0, 20.0), vec2(-20.0, 20.0)])
    .with_occluder(|o| o.cull_mode = CullMode::CounterClockwise),   // the crate itself stays lit
```

Each edge facing a light throws a shadow wedge away from it; the renderer draws the light on
its own, marks the wedges, and adds the rest to the light map, so shadows are pixel-sharp at any
distance. `shadow_color` (transparent by default) sets what shadowed areas get instead,
`shadow_item_cull_mask` / `occluder_light_mask` pick which lights an occluder blocks, `closed: false`
makes an open line, and `cull_mode` decides whether the occluder's own area is shaded.

Soft shadows use Godot's filters: `shadow_filter: Pcf5` or `Pcf13` samples the shadow edge at
angles around the light (as Godot's shadow atlas does), so the soft edge widens with distance;
`shadow_filter_smooth` makes it wider. Tiles block light too, like Godot's TileSet occlusion
layers:

```ron
tile_set: (texture: "tileset.png", tile_size: (16, 16),
    occlusion_cull_mode: CounterClockwise,     // tiles stay lit, shadows start behind them
    terrains: [(name: "stone", origin: (4, 0), collision: Solid, occluder: true)],
    tiles: [(atlas: (1, 4), occluder_polygon: [(6, 0), (10, 0), (10, 16), (6, 16)])]),
```

Whole-tile occluders merge: sides shared by two of them are dropped, so a wall of tiles throws
one shadow. In the `tilemap` example, N turns on night mode: torches (found through their
`"light"` custom data) and the player's lantern cast soft shadows from the terrain.

#### Normal maps and the sun

```rust
// A normal map for a texture, like Godot's CanvasTexture (OpenGL style, green up).
tree.textures.set_normal_map(bricks, Some(bricks_normal));
// Or make one from a height map (white is high), like Godot's Image method.
let mut bumps: Image = height_map;
bumps.bump_map_to_normal_map(6.0);

Node::point_light("Torch", 400.0, Color::hex(0xffb36b))
    .with_light(|l| l.height = 90.0),            // pixels above the wall: lights bumps from the front
Node::directional_light("Sun", Color::hex(0xbcd4ff), 0.6)   // Godot's DirectionalLight2D
    .with_rotation(-0.5)                         // shines along +y: down, here from the upper left
    .with_directional_light(|l| {
        l.height = 0.35;                         // 0: from the side, 1: from the front
        l.shadow_enabled = true;                 // shadows stretch max_distance away
    }),
```

Normal-mapped textures are shaded by where each light comes from, with Godot's formulas: a
point light's `height` lifts it above the canvas, a directional light's `height` turns it
toward the viewer. Normals turn and flip with the sprite, sprite sheet cells and tiled
textures work, and things without a normal map stay fully lit as before. The renderer writes
the world's normals into a buffer and shades each light by it as it draws the light map, so
shadows and normal maps combine. A `DirectionalLight2D` lights the whole world from one
direction; its shadows run from every occluder along the light, up to `max_distance`. Scene
files take `normal_map: "bricks_n.png"` on sprites, `height` on lights and
`type: "DirectionalLight2D"`. The `lights` example has a brick wall, shields and crates under
a torch that follows the mouse and a low sun you can turn. Not yet: specular maps.

### Materials and shaders

```rust
// A custom fragment shader, like Godot's ShaderMaterial (WGSL instead of Godot's language).
let flash = tree.materials.load_shader("shaders/flash.wgsl")?;
let mat = tree.materials.add(Material::shader(flash));
tree.add_child(root, Node::sprite("Hero", texture, vec2(64.0, 64.0)).with_material(mat));
tree.materials.set_shader_parameter(mat, "flash", 0.8);       // hit!

// Godot's CanvasItemMaterial: blend and light modes.
let glow = tree.materials.add(Material::canvas_item(BlendMode::Add, LightMode::Unshaded));
```

```wgsl
// shaders/flash.wgsl
uniform flash: f32 = 0.0;
uniform flash_color: vec4<f32> = vec4(1.0, 1.0, 1.0, 1.0);

fn fragment(f: Fragment) -> vec4<f32> {
    return vec4(mix(f.color.rgb, u.flash_color.rgb, u.flash), f.color.a);
}
```

A shader is a `fragment` function with Godot's canvas_item built-ins in `f`: `uv`, `color`
(texture × modulate), `modulate`, `time`, `screen_uv`, `texture_pixel_size` and `frag_coord`;
the item's texture is `tex` / `samp`. `uniform name: type = default;` lines declare parameters
(`f32`, `vec2<f32>`, `vec3<f32>`, `vec4<f32>`, up to 16), read as `u.name`. Shaders are
checked with naga before they reach the GPU: a mistake is logged with its line and the item is
drawn plainly instead of stopping the game. The same happens when the GPU or its driver refuses a
shader (WebGL2 has no `textureGather`, for example). Not so in browsers with WebGPU: the picture stays
black there, and the reason is in the browser's console. Blend modes are Godot's (Mix, Add, Sub, Mul,
PremultAlpha, with Godot's blend factors) and light modes are Normal, Unshaded and LightOnly.
Nodes take `use_parent_material`, and scene files take
`material: (shader: "flash.wgsl", params: {"flash": [0.5]}, blend_mode: Add)`.

Lighting now happens per item, as in Godot: each lit item multiplies its color by the light
map as it is drawn, so unshaded items stay bright in the dark. The new `shaders` example is a
gallery: hit flash, outline, dissolve, wave, grayscale, hue shift, additive glows and an
unshaded slime when the lights go out. Not yet: vertex shaders, `SCREEN_TEXTURE`, and tweening
shader parameters.

### AnimationTree

```rust
// Idle, walk and run blended by speed; feet stay in step (cyclic sync).
let moving = BlendSpace1D::new(0.0, 1.0)
    .with_point("idle", 0.0).with_point("walk", 0.45).with_point("run", 1.0)
    .with_sync_mode(SyncMode::CyclicMutable);
let sm = StateMachine::new()
    .with_state("Move", moving)
    .with_state("Jump", AnimationNode::animation("jump"))
    .with_state("Attack", AnimationNode::animation("attack"))
    .with_transition("Start", "Move", StateMachineTransition::auto())
    .with_transition("Move", "Jump", StateMachineTransition::new().with_condition("jumping").with_xfade(0.1))
    .with_transition("Move", "Attack", StateMachineTransition::new())
    .with_transition("Attack", "Move", StateMachineTransition::at_end().with_xfade(0.15));
let mut anim_tree = AnimationTree::new(sm);          // or .with_anim_player("../Player")
// ... add the animations, then each frame:
let t = tree.animation_tree_mut(id).unwrap();
t.set("parameters/Move/blend_position", speed / RUN_SPEED);
t.set("parameters/conditions/jumping", !on_floor && velocity.y < 0.0);
t.playback_mut("").travel("Attack");                 // the cheapest route of transitions
```

Like Godot, the tree reads its animations from its own library or from an `AnimationPlayer`,
and is driven by parameters: blend positions, advance conditions and the state machine's
playback (`travel`, `start`, `next`, `stop`, and the current state, fading state and travel
path). Transitions switch immediately, in sync (keeping the position) or at the end of the
current animation, with a cross-fade and an ease curve. Blend spaces interpolate, or play the
closest point (discrete, with or without carrying the position), and keep inactive animations
frozen, running, or time-scaled into one cycle. 2D blend spaces are triangulated with Delaunay.
Blending is deterministic by default: properties no active animation touches go back to their
`RESET` pose. Signals: `state_started`, `state_finished`, `animation_started`,
`animation_finished`; method tracks still call scripts. A new `"frame"` track property drives
an `AnimatedSprite2D`'s sheet cell for frame-by-frame animation. Scene files take
`type: "AnimationTree"` with a `tree_root`. Not yet: grouped state machines and advance
expressions.

#### Blend trees

```rust
// Attack over the arms only: the legs keep running (Godot's OneShot with a filter).
let root = BlendTree::new()
    .with_node("Locomotion", sm)
    .with_node("Attack", AnimationNode::animation("attack"))
    .with_node("Slash", OneShot::new().with_fades(0.05, 0.15).with_filters(["Body/Arm", "."]))
    .with_node("Speed", AnimationNode::time_scale())
    .with_connection("Slash", 0, "Locomotion")   // input 0: "in"
    .with_connection("Slash", 1, "Attack")       // input 1: "shot"
    .with_connection("Speed", 0, "Slash")
    .with_connection(BlendTree::OUTPUT, 0, "Speed");
t.set("Slash/request", OneShotRequest::Fire);
t.set("Speed/scale", 0.3);                         // slow motion
t.playback_mut("Locomotion").travel("Jump");       // nested machines by path
```

A blend tree is Godot's `AnimationNodeBlendTree`: named nodes whose inputs are connected to
other nodes, one of them connected to the output (`connect_node` refuses loops). The nodes
work like Godot's, with the same parameters:

| Node | Inputs | Parameters |
|---|---|---|
| `blend2()` | in, blend | `blend_amount` 0…1 |
| `blend3()` | -blend, in, +blend | `blend_amount` -1…1 |
| `add2()` / `add3()` | in, add / -add, in, +add | `add_amount` (adds on top of `in`) |
| `sub2()` | in, sub | `sub_amount` |
| `OneShot` | in, shot | `request` (Fire, Abort, FadeOut); read-only `active`, `internal_active` |
| `time_scale()` | in | `scale` (1; 0 freezes, negative plays backwards) |
| `time_seek()` | in | `seek_request` (back to -1 after the jump) |
| `AnimationNodeTransition` | one per state | `transition_request`; read-only `current_state`, `current_index` |

Filters (`with_filters(["Body/Arm", "Body:modulate"])`) limit `Blend2`, `Add2/3`, `Sub2` and
`OneShot` to some tracks: a node path takes all its properties, `node:property` one of them.
`OneShot` fades in and out (with ease curves), can add instead of replace, restarts by
itself after a (random) delay, and emits `one_shot_started` / `one_shot_finished`.
`AnimationNodeTransition` cross-fades between its inputs, can move on by itself when an input
ends, and emits `state_started` / `state_finished`. Blend trees, state machines and blend
spaces nest inside each other in any order. The `animation_tree` example slashes while running
and has a slow-motion key.

### Themes

```rust
let mut theme = Theme::new();
theme.set_stylebox("normal", "Button", StyleBox::flat(Color::hex(0x264653))
    .with_corner_radius(8.0)
    .with_border(1.0, Color::hex(0x2a9d8f))
    .with_shadow(8.0, vec2(0.0, 3.0), Color::BLACK.with_alpha(0.4)));
theme.set_stylebox("hover", "Button", StyleBox::flat(Color::hex(0x2a9d8f)));
theme.set_color("font_color", "Label", Color::hex(0xa8dadc));
theme.set_type_variation("HeaderLabel", "Label");             // a Label with its own items
theme.set_color("font_color", "HeaderLabel", Color::hex(0xffd166));
let id = tree.themes.add(theme);                                // or tree.load_theme("ui/theme.ron")?
let menu = Node::vbox("Menu").with_theme(id).with_children([
    Node::label("Title", "Menu", 32.0, Color::WHITE).with_theme_type_variation("HeaderLabel"),
    Node::button("Quit", "Quit", vec2(200.0, 44.0)).with_theme_override("font_color", Color::RED),
]);
```

Like Godot's `Theme`: items (colors, constants, font sizes, fonts and style boxes) per control
type, inherited by every control below the node that owns the theme, with the closest theme
first and `tree.set_default_theme` (the project theme) last. Type variations fall back to their
base type, and `CheckBox` / `OptionButton` fall back to `Button`. Per-node overrides
(`theme_override_*`) beat every theme, and taking a theme away gives the controls their own
look back. `StyleBox` is Godot's `StyleBoxFlat`: fill, rounded corners, border, soft shadow
and content margins (drawn with anti-aliased rounded shapes). Items by type: `Button`
(`font_color`, `font_size`, `font`; style boxes `normal`, `hover`, `pressed`, `disabled`),
`Label` (`font_color`, `font_size`, `font`), `LineEdit` (`font_color`,
`font_placeholder_color`, `caret_color`, `selection_color`; `normal`), `OptionButton` (as
`Button`, plus `popup_panel`, `popup_hover`), `ProgressBar` (`background`, `fill`,
`font_color`), `HSlider` (`slider`, `grabber_area`, `grabber_color`), `ItemList` (`panel`,
`hovered`, `selected`, `font_color`), `RichTextLabel` (`default_color`, `normal_font_size`,
`normal_font`), `PanelContainer` / `ScrollContainer` (`panel`), `TabContainer` (`panel`,
`tab_selected`, `tab_unselected`, `tab_hovered`, `font_selected_color`,
`font_unselected_color`, `font`), box containers (`separation`) and `MarginContainer`
(`margin_left`...). Theme files are RON (`examples/themes/paper.ron`); scene nodes take
`theme: "theme.ron"`, `theme_type_variation` and `theme_overrides`. The `ui` example has a
theme picker: Default, two themes made in code, and a light theme loaded from a file.

### Positional audio

```rust
let fire = tree.audio.load_file("fire.ogg");
tree.audio.set_looping(fire, true);
let campfire = Node::audio_player_2d("Crackle", fire)
    .with_spatial(Spatial2D { max_distance: 600.0, attenuation: 1.5, panning_strength: 1.0 })
    .with_autoplay(true);
let player = Node::character_body("Player", shape).with_child(Node::audio_listener("Ears"));
```

Like Godot's `AudioStreamPlayer2D`: the volume falls off as `(1 - distance / max_distance)^attenuation`
(silent beyond `max_distance`) and the sound pans by its horizontal position on screen
(`panning_strength` times `tree.audio.panning_strength_2d`, Godot's 0.5 default). Sounds are
heard from the current `AudioListener2D`, turned with its rotation, or from the center of the
screen (following the `Camera2D` and its zoom). The mix follows moving sounds and listeners every
frame with a short glide, and `tree.audio_mix_2d(player)` tells what a player sounds like now.
In browsers, looping sounds started before the first click wait for it instead of being dropped.
Scene files take `AudioStreamPlayer2D` (`max_distance`, `attenuation`, `panning_strength`) and
`AudioListener2D`. Not yet: `Area2D` audio bus overrides and Doppler.

### Navigation

```rust
// A region baked from the scene: the outline minus the static bodies (and
// obstacles with vertices) among its children, shrunk by the agent radius.
let level = Node::navigation_region_baked("Nav", room_outline, 16.0).with_children([walls]);
let bot = Node::character_body("Bot", Shape2D::Circle { radius: 12.0 })
    .with_child(Node::navigation_agent("Agent", NavigationAgent::new().with_avoidance(14.0, 140.0)));

// In the bot's script:
tree.navigation_agent_mut(agent).unwrap().set_target_position(target);
let next = tree.navigation_agent_next_path_position(agent);     // follow the path
tree.navigation_agent_mut(agent).unwrap().set_velocity(dir * speed); // avoidance answers with
// the `velocity_computed` signal: move by that velocity.
let path = tree.navigation_get_path(from, to, true, 1);          // or ask for a path directly
```

Like Godot's navigation: `NavigationPolygon` outlines (inner ones are holes) are baked into
convex polygons with [i_overlay](https://crates.io/crates/i_overlay) and
[i_triangle](https://crates.io/crates/i_triangle), shrunk by `agent_radius`. Baking from the
scene cuts out `StaticBody2D` shapes, `CollisionPolygon2D`s and `NavigationObstacle2D` outlines
(`carve_navigation_mesh` cuts them without the radius). `NavigationRegion2D`s that share edges
join into one map, with navigation layers, enter and travel costs. Paths are found with A* over
the polygons and pulled tight with a funnel (or through edge middles); unreachable targets give
a path to the closest reachable point. `NavigationAgent2D` follows the path like Godot's
(`path_desired_distance`, `target_desired_distance`, `path_max_distance`, repathing when the map
changes) with the signals `path_changed`, `waypoint_reached`, `target_reached`,
`navigation_finished` and `velocity_computed`. Avoidance is RVO2's ORCA between agents and
circular `NavigationObstacle2D`s, with layers, masks and priorities. Scene files take
`NavigationRegion2D` (`outlines`, `agent_radius`, `bake_on_ready`), `NavigationAgent2D` and
`NavigationObstacle2D`. Not yet: navigation links, obstacle outlines in avoidance, tile map
navigation layers and a debug view of the map.

### Path finding

```rust
let mut grid = tree.tilemap(maze).unwrap().astar_grid(None);   // solid tiles are walls
grid.diagonal_mode = DiagonalMode::OnlyIfNoObstacles;           // no corner cutting
let path = grid.get_point_path(from_cell, to_cell, true);       // true: get close if blocked
grid.set_point_solid(ivec2(5, 3), true);                         // a new wall
```

`AStarGrid2D` and `AStar2D` follow Godot's: regions, cell sizes, square and isometric cells,
the four diagonal modes, Euclidean / Manhattan / Octile / Chebyshev heuristics, per-cell weights,
partial paths to the closest reachable cell, and jump point search (`jumping_enabled`) ported
from Godot's code. Godot's documented example path comes out the same. `AStar2D` is a graph of
points you add and connect (one-way or both ways), with weights, disabled points and closest
point queries. The new `pathfinding` example is a maze where slimes chase you; right-click to
build walls and watch them find another way.

### Rich text and dialogue

```rust
Node::rich_text("Text", "Welcome to [color=#ffd166]Emberfall[/color]! The [shake]dragon[/shake] \
    roars and the hills [wave amp=30 freq=6]tremble[/wave]. [url=yes]Help them?[/url]", vec2(820.0, 120.0))
// A typewriter: reveal the text over 2 seconds.
tree.create_tween(text).tween_property(text, "visible_ratio", 1.0f32, 2.0);
// [url] text emits meta_clicked("yes"), meta_hover_started / meta_hover_ended.
```

`RichTextLabel` reads Godot's BBCode: `[b]`, `[i]`, `[u]`, `[s]`, `[color]`, `[bgcolor]`,
`[font_size]`, `[outline_size]` / `[outline_color]`, `[left]` / `[center]` / `[right]`, `[url]`,
`[br]`, `[lb]` / `[rb]`, and the animated `[wave]`, `[shake]`, `[tornado]`, `[rainbow]`, `[pulse]`
and `[fade]` with Godot's parameters, defaults and formulas. Text wraps at word boundaries,
`fit_content` grows the label to its text, and `visible_characters` / `visible_ratio` (tweenable)
reveal it a character at a time. As in Godot, `bbcode_enabled` is off by default in scene files;
`Node::rich_text` turns it on. The new `dialogue` example is an NPC conversation with a
typewriter, effects and clickable choices. Bold is drawn twice a pixel apart and italic is a
slant, since only one font is bundled; `[rainbow]` uses plain HSV rather than Godot's OK HSV.

### Crisp zoomed text (MSDF fonts)

```rust
let sharp = tree.fonts.msdf(FontId::DEFAULT);       // or of any loaded font
Node::label("City", "İstanbul", 14.0, Color::WHITE).with_font(sharp),
// Scene files: (type: "Label", text: "İstanbul", font: "fonts/map.ttf", msdf: true)
```

Glyphs are normally drawn at the label's size, so a label in the world blurs when a `Camera2D`
zooms in or its node is scaled. `Fonts::msdf` returns a variant of a font that draws from distance
fields instead, like Godot's `multichannel_signed_distance_field` import option: edges and corners
stay sharp at any zoom, rotation or stretch, and one small picture of each glyph serves every size.
The variant works wherever a font does (`Label`, `Button`, `LineEdit`, `RichTextLabel` with its
effects, `Tree`, `TextEdit`, `TabContainer` titles, themes) and measures like the original, which stays available for
the HUD: plain text at its own size is a little crisper there, as its glyphs sit on whole pixels.
Any node with a `font` in a scene file, and theme files, can say `msdf: true`. A `[outline_size]`
comes from the distances too, up to 0.6 times the font size: round, without gaps, and one quad per
letter, so it can be translucent.

The fields are generated on first use, on the CPU (about 2 ms a glyph in a debug build), at 48
pixels per em with a distance range of 8 pixels; Godot's defaults are 48 and 16, and the smaller
range keeps more precision and fits more glyphs in an atlas (wide outlines get fields of their
own). A material sees the finished glyph in `f.color`, but sampling `tex` itself gives distances,
as in Godot. Not supported yet: other sizes and ranges per font, and mipmaps, so text much smaller
than 8 pixels gets rough. Hairlines and gaps thinner than about 1/40 of the font size come out
uneven when enlarged. The `star_map` example zooms from
the whole sky to the small print of a star, and switches between both kinds of fonts.

### Tabs and item lists

```rust
Node::tab_container("Tabs", vec2(476.0, 470.0)).with_children([   // Godot's TabContainer
    settings_page,                                  // each child is a page, its name the tab title
    Node::item_list("Slots", ["Slot 1", "Slot 2", "Slot 3"], vec2(460.0, 230.0))
        .with_item_list(|l| l.select_mode = SelectMode::Multi),     // Godot's ItemList
]),
// tree.set_current_tab(tabs, 1); tree.set_tab_title(tabs, 0, "Options");
```

A `TabContainer` shows one child at a time and hides the others, like Godot's; clicking a tab or
pressing left / right on the focused row of tabs switches pages (`tab_selected`, `tab_changed`,
`tab_clicked`, `tab_hovered`). An `ItemList` scrolls with the wheel or its bar, selects in
`Single`, `Multi` (Ctrl+click, Shift+click ranges) or `Toggle` mode, can lay items out in
`max_columns`, and emits Godot's `item_selected`, `multi_selected`, `item_clicked`,
`item_activated` (double-click or Enter) and `empty_clicked`. The arrow keys move through it and
leave it at either end. The `ui` example has a settings page and a list of save slots.

### Trees

```rust
Node::tree("Items", vec2(420.0, 300.0)).with_tree(|t| {            // Godot's Tree
    t.set_columns(2);
    t.select_mode = TreeSelectMode::Row;                            // or Single (a cell), Multi
    let root = t.create_item(None, None);
    let weapons = t.add_item(Some(root), ["Weapons"]);              // one text per column
    let sword = t.add_item(Some(weapons), ["Sword", "12"]);
    t.set_editable(sword, 1, true);                                 // a double click edits it
    t.set_cell_mode(sword, 0, TreeCellMode::Check);                 // String, Check or Icon
    t.set_metadata(sword, 0, "sword.ron");
}),
// Signals carry items as integers: item_collapsed(item), multi_selected(item, column, selected).
let item = TreeItemId::from(args[0].as_int().unwrap());
let t = tree.tree_view(id).unwrap();                                // and tree_view_mut
println!("{} was folded: {}", t.text(item, 0), t.is_collapsed(item));
```

A `Tree` shows items inside items, with columns, like Godot's: inventories, quest logs, file lists.
`TreeItem`s are `TreeItemId` handles into it, which stay invalid once their item is removed. Clicking
an arrow folds an item (Shift: its whole branch), and the arrow keys walk, fold and unfold, leaving
the tree at either end; Enter edits an editable text in place (with everything a `LineEdit` does),
toggles an editable check box or emits `item_activated`. `propagate_check` ticks the items below and
half-ticks those above. Columns have titles, expand ratios and minimum widths, and only the rows in
view are drawn, so thousands of items are fine. Signals have Godot's names. Methods of `Tree` are
silent; `tree.set_tree_selected`, `set_tree_item_collapsed`, `propagate_tree_check` and
`edit_tree_selected` emit them. Themes style type `Tree` with Godot's names (`selected`,
`title_button_normal`, `item_margin`, `draw_relationship_lines`...). In scene files:

```ron
(name: "Items", type: "Tree", size: (420, 300), hide_root: true, select_mode: Row,
 column_titles_visible: true, tree_columns: [(title: "Name"), (title: "Count", expand: false)],
 tree_items: [(text: ["Weapons"], children: [
     (text: ["Sword", "12"], cells: {1: (editable: true)}),
     (text: ["Bow", "8"], collapsed: true, children: [(text: ["Arrows", "40"])]),
 ])])
```

`tree_style: {"item_margin": 24, "selected": (bg_color: "#264653")}` sets the rest of a tree's own
look by theme item names. Unlike in Godot, the right button selects too unless `allow_rmb_select` is
off. Files hold about 30 levels of items; saving a deeper tree is an error. Not supported yet:
buttons in cells, range and custom-drawn cells, editing several lines, drag and drop, tooltips,
searching by typing, and Shift+arrows in `Multi` mode. The `notebook` example keeps its pages in a
`Tree` and saves them, texts included, as a scene file.

### Check boxes, text fields and progress bars

```rust
Node::check_box("Shake", "Screen shake", vec2(240.0, 32.0)).with_button_pressed(true),
Node::check_button("Music", "Music", vec2(240.0, 32.0)),            // an on/off switch
Node::check_box("Easy", "Easy", vec2(240.0, 32.0)).with_button_group("difficulty"),
Node::check_box("Hard", "Hard", vec2(240.0, 32.0)).with_button_group("difficulty"),
Node::line_edit("Name", "Your name", vec2(240.0, 40.0)).with_max_length(16),
Node::progress_bar("Health", 0.0, 100.0, 75.0, vec2(240.0, 20.0)),
// toggled(on) comes before pressed, as in Godot; a group keeps one button on.
// LineEdit: text_changed(text), text_submitted(text) on Enter, editing_toggled(on).
tree.set_progress_value(health, 40.0);
let name = tree.line_edit_text(name_field);
```

While a `LineEdit` is being edited, keyboard keys type text instead of triggering input actions
(so typing a space does not make the player jump; check `tree.is_editing_text()` before reading
raw keys). Text comes from the keyboard layout, including letters like ş and ğ. Android and iOS
show their on-screen keyboard. In browsers a hidden `<input>` takes the text, as Godot's web export
does, so phone keyboards and input methods work too.

Text can be selected and copied like in Godot's `LineEdit`: Shift+arrows, Shift+Home / End,
Ctrl+Shift+arrows (Option on macOS) by word, Ctrl+A, dragging with the mouse and double-clicking
a word. Typing replaces the selection. Ctrl+C, Ctrl+X and Ctrl+V (Cmd on macOS) use the system
clipboard: [arboard](https://crates.io/crates/arboard) on Windows, macOS and Linux (X11 and
Wayland), and the browser's own copy / cut / paste events on the web. Secret fields are never
copied. Scripts can use `tree.clipboard_set(text)` / `clipboard_get()` (Godot's
`DisplayServer.clipboard_*`) and `line_edit.selected_text()`; on Android and iOS the clipboard
stays inside the game for now. The platformer's menu has a music switch and a saved player name, and its HUD shows coins
on a progress bar.

### Multi-line text: TextEdit

```rust
Node::text_edit("Notes", "Write a note...", vec2(400.0, 200.0)).with_text_edit(|e| {
    e.wrap_mode = LineWrappingMode::Boundary;   // wrap at words; None scrolls sideways
    e.draw_line_numbers = true;
    e.highlight_current_line = true;
}),
// text_changed(), text_set(), caret_changed(), lines_edited_from(from, to), editing_toggled(on)
let text = tree.text_edit_text(notes);
let e = tree.text_edit_mut(notes).unwrap();
e.set_caret(3, 0);                              // line and column, from 0
e.insert_text_at_caret("- milk\n- bread\n");
e.undo();
```

Godot's `TextEdit`, for notes, chat, consoles and code. It works like a `LineEdit` (click it or
press `ui_accept` to edit, Escape to stop; keys type instead of triggering actions) with lines:
Enter and Tab type themselves, the arrows, Page Up / Down, Home / End and Ctrl+Home / End move the
caret, Shift selects, a double click takes a word and a triple click a line, and dragging past an
edge scrolls. Ctrl+Backspace / Delete remove a word, and Ctrl+C or Ctrl+X with nothing selected
take the whole line. Ctrl+Z undoes and Ctrl+Shift+Z or Ctrl+Y redoes: typing without a pause is one
step, and `begin_complex_operation()` / `end_complex_operation()` make one step of several edits.
With `editable = false` the text can still be scrolled, selected and copied. Signals come once a
frame, after all its edits. Only the rows in view are drawn, and lines are laid out a few at a time,
so ten thousand of them scroll and type smoothly (with wrapping, the scroll bar goes by an estimate
until all were measured). A theme sets `font_color`, `font_readonly_color`,
`font_placeholder_color`, `font_selected_color`, `caret_color`, `selection_color`,
`current_line_color`, `line_number_color`, `line_spacing`, `font`, `font_size` and the `normal`
style box for type `TextEdit`. Line numbers are part of `CodeEdit` in Godot. Not there yet: several
carets, syntax highlighting, search, other gutters, the minimap, a right-click menu, dragging
selected text, smooth scrolling and a blinking caret; on a touch screen a drag selects instead of
scrolling.

### Music and audio buses

```rust
tree.audio.add_bus("Music", "Master");
tree.audio.set_bus_volume_linear("Music", 0.6);    // from an options slider
let song = tree.audio.load_file("assets/song.ogg");
tree.audio.set_looping(song, true);                // or set_loop_start(song, 4.0) after an intro
tree.add_child(root, Node::audio_player("Bgm", song).with_bus("Music").with_autoplay(true));
tree.audio.set_bus_mute("Music", true);            // a "music off" button
```

The platformer plays a looping tune generated with `synth::melody` on a `Music` bus; M or the
menu switch mutes it, and the choice is saved.

### Saving

```rust
// Settings and small saves: Godot's ConfigFile format.
let mut cfg = ConfigFile::load("user://settings.cfg").unwrap_or_default();
let volume = cfg.get_f32("audio", "volume", 0.8);
cfg.set_value("audio", "volume", 0.5);
cfg.save("user://settings.cfg")?;

// Any serde type, as readable RON.
#[derive(Serialize, Deserialize)]
struct Save { level: u32, coins: Vec<u32> }
rge::fs::save_ron("user://slot1.ron", &save)?;
let save: Save = rge::fs::load_ron("user://slot1.ron")?;
```

`user://` is `~/.local/share/<game>` on Linux, `~/Library/Application Support/<game>` on macOS
(and inside the app's sandbox on iOS), `%APPDATA%\<game>` on Windows (the name comes from the window title or
`AppConfig::with_app_name`). `PackedScene::save("user://level.ron")` works too, so a level editor
can save into it. The platformer keeps its best time in `user://platformer.cfg`.

### Touch controls

```rust
Node::canvas_layer("Hud", 1).with_children([
    Node::touch_joystick("Stick", 90.0)               // drives ui_left/right/up/down
        .with_anchor(vec2(0.0, 1.0))
        .with_position(vec2(140.0, -140.0)),
    Node::touch_button_circle("Jump", 64.0, "jump")   // holds the "jump" action
        .with_touch_text("↑", 52.0)
        .with_touch_visibility(TouchVisibility::TouchscreenOnly)
        .with_anchor(vec2(1.0, 1.0))
        .with_position(vec2(-96.0, -96.0)),
])
```

Game code does not change: `is_action_pressed("jump")` and `get_vector(..)` work the same with
keys, a gamepad or fingers. Raw touches are in `tree.input.touches()`. The platformer example has
touch controls (press T on a desktop to try them with the mouse).

### Tilemaps

```ron
(name: "Ground", type: "TileMapLayer", scale: (2, 2),
 tile_set: (texture: "tileset.png", tile_size: (16, 16),
            tiles: [(atlas: (0, 4), collision: OneWay)],
            terrains: [(name: "grass", origin: (0, 0), collision: Solid)]),
 legend: {"G": "grass", "=": (0, 4)},
 map: [
    "      ====      ",
    "GGGG        GGGG",
    "GGGGGGGGGGGGGGGG",
 ])
```

```rust
let map = tree.tilemap_mut(ground).unwrap();
let cell = map.local_to_map(local_mouse);
map.set_cells_terrain(&[cell], grass);   // edges of the neighbours update too
map.erase_cell((3, 7));
```

Tiles can be animated and carry custom data, as in Godot's `TileSetAtlasSource` and `TileData`:

```ron
tile_set: (texture: "tileset.png", tile_size: (16, 16),
    custom_data_layers: {"hazard": ""},                // name and default value
    tiles: [
        // 4 frames laid out after (4, 5) in the atlas, 0.2 s each.
        (atlas: (4, 5), animation_frames: [0.2, 0.2, 0.2, 0.2], custom_data: {"hazard": "Lava!"}),
        (atlas: (0, 5), animation_frames: [0.12, 0.12, 0.12, 0.12], animation_mode: RandomStartTimes),
    ]),
```

```rust
// In code: TileSet::with_animation((4, 5), 4, 0.2), .with_custom_data((1, 4), "damage", 25)
if let Some(msg) = map.get_cell_custom_data(cell, "hazard").and_then(Variant::as_str) { /* ... */ }
```

Frames follow Godot's layout (`animation_columns`, `animation_separation`), `animation_speed`
scales the timing, and `RandomStartTimes` gives every cell its own stable start so a row of
torches doesn't flicker in step. In the `tilemap` example the torches flicker, a lava pit rolls,
and the player finds spikes and lava through their `hazard` custom data.

### Platformer movement

```rust
struct Player;

impl Script for Player {
    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        let dir = ctx.input().get_axis("ui_left", "ui_right");
        let jump = ctx.input().is_action_just_pressed("ui_accept");
        let body = ctx.body();
        body.velocity.x = dir * 250.0;
        body.velocity.y += 1500.0 * delta;
        if jump && body.is_on_floor() {
            body.velocity.y = -600.0;
        }
        ctx.move_and_slide(delta);
    }
}

// A player and a floor:
Node::character_body("Player", Shape2D::Rect { size: vec2(30.0, 30.0) }).with_script(Player);
Node::static_body("Floor", Shape2D::Rect { size: vec2(800.0, 40.0) }).with_position(vec2(400.0, 500.0));
```

### Tweens

```rust
// In a script: pop a coin, fade it out, then free it.
let me = ctx.id;
ctx.create_tween()
    .tween_property(me, "scale", Vec2::splat(1.6), 0.3)
    .with_trans(Trans::Back)
    .with_ease(Ease::Out)
    .parallel()
    .tween_property(me, "modulate:a", 0.0, 0.3)
    .tween_callback(me, "remove"); // arrives in on_signal
```

### 3D

A `Camera3D` sees what `MeshInstance3D` nodes show, behind everything that is 2D. As in Godot, y is up,
lengths are meters, and a node looks along its -Z. The `meshes_3d` example shows all of this.

![Meshes in 3D](docs/meshes_3d.png)

```rust
let red = tree.materials_3d.add(StandardMaterial3D { albedo_color: Color::hex(0xe76f51), ..Default::default() });
let cube = tree.meshes.add(BoxMesh { material: red, ..Default::default() });
let floor = tree.meshes.add(PlaneMesh { size: vec2(10.0, 10.0), ..Default::default() });
tree.add_child(tree.root(), Node::node3d("World").with_children([
    Node::mesh_instance_3d("Crate", cube).with_position_3d(vec3(0.0, 0.5, 0.0)),
    Node::mesh_instance_3d("Floor", floor),
    Node::directional_light_3d("Sun", DirectionalLight3D::default()).with_rotation_degrees_3d(vec3(-50.0, 30.0, 0.0)),
    Node::world_environment("Sky", Environment::default()), // ambient light in the color of the background
    Node::camera_3d("Eyes", Camera3D::default())
        .with_position_3d(vec3(0.0, 2.0, 4.0))
        .with_rotation_degrees_3d(vec3(-22.0, 0.0, 0.0)),
]));
```

**Without a light, meshes are black**: add a `DirectionalLight3D`, a lamp, a `WorldEnvironment` with ambient
light, or materials with `ShadingMode::Unshaded`. The log says so once.

**Meshes**: `BoxMesh`, `SphereMesh`, `PlaneMesh`, `CylinderMesh` (a cone with `top_radius: 0.0`) and
`CapsuleMesh` have Godot's sizes and UVs. A `BoxMesh` has one picture for all six sides, three beside each
other in two rows. To see a whole picture on each side, give the material `uv1_scale: vec3(3.0, 2.0, 1.0)`. An
`ArrayMesh` has vertices of your own, and what you leave out of a surface (normals, UVs, colors, indices) is
filled in:

```rust
let triangle = MeshSurface {
    // Clockwise, seen from the front.
    vertices: vec![vec3(-0.5, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.5, 0.0, 0.0)],
    ..Default::default()
};
let triangle = tree.meshes.add(ArrayMesh::new(vec![triangle]));
```

> **The front of a triangle is where its vertices go clockwise**, as in Godot. In glTF files and many other
> tools they go counter-clockwise, so swap two vertices of each triangle that you take from there. If you look
> through the front of a mesh and see its inside, this is why. `cull_mode: CullMode3D::Disabled` shows both sides.

**Materials**: `albedo_color` times `albedo_texture`, lit or `Unshaded`. For glass, set `transparency` to
`Transparency::Alpha`; whole objects are sorted by their distance then, so two that go through each other can
look wrong. `material_override` of a node counts before the material of its mesh.

**Lamps**: an `OmniLight3D` shines to all sides, a `SpotLight3D` in a cone along its -Z. Nothing beyond their
range (5 meters if you say nothing) gets light:

```rust
let lamp = OmniLight3D { light_color: Color::hex(0xffb060), light_energy: 2.0, omni_range: 8.0, ..Default::default() };
tree.add_child(root, Node::omni_light_3d("Lamp", lamp).with_position_3d(vec3(0.0, 2.5, 0.0)));

let torch = SpotLight3D { spot_angle: 25.0, spot_range: 12.0, ..Default::default() };
tree.add_child(player, Node::spot_light_3d("Torch", torch)); // shines where the player looks
```

Every pixel looks at every lamp of the picture, so a few cost little and many cost a lot. Lamps whose light the
camera cannot see are left out. Of the others at most 32 are used: the brightest ones, with the longest range, that
are nearest to the camera.

**Shadows** are off until a light has `shadow_enabled`:

```rust
let sun = DirectionalLight3D { shadow_enabled: true, directional_shadow_max_distance: 40.0, ..Default::default() };
tree.add_child(root, Node::directional_light_3d("Sun", sun).with_rotation_degrees_3d(vec3(-50.0, 30.0, 0.0)));
```

A spot with shadows draws the things around it once more, an `OmniLight3D` (or a spot wider than 89 degrees) six
times, and the sun once for each of its parts: four, unless `directional_shadow_mode` says otherwise. That is done
again only when something in the scene or a light moves, and for the sun also when the camera does. All lamps
together have room for 64 such pictures (ten omni lights, for example): the ones that matter least get no shadows
then, and the log says so once.

The sun has shadows up to `directional_shadow_max_distance` meters from the camera (100 if you say nothing): **a
smaller number makes them sharper**. What helps when something looks wrong:

- Stripes on lit surfaces: raise `shadow_bias` or `shadow_normal_bias` a bit.
- Shadows that do not touch the thing that throws them: lower them.
- Edges with steps: raise `shadow_blur`, lower the distance, or raise `tree.directional_shadow_size` (the sun) and
  `tree.positional_shadow_size` (all lamps together). They are 4096, and 2048 on phones and in browsers;
  what is not a power of two is rounded down to one.
- Too slow: `DirectionalShadowMode::Orthogonal` or `Parallel2Splits` for the sun, and smaller sizes.

`cast_shadow` of a `MeshInstance3D` is `ShadowCasting::Off` for what should throw none, `DoubleSided` for thin
things such as a plane, and `ShadowsOnly` for what is seen only by its shadow. Transparent materials throw none.

**Physics**: a `StaticBody3D` is a floor or a wall, a `RigidBody3D` falls, tumbles and is pushed, and a script
moves a `CharacterBody3D`. Each has one `Shape3D` with the node in its middle: a box, a sphere, a capsule or
an endless floor (`Shape3D::world_boundary()`). What it looks like is a child:

```rust
let look = Node::mesh_instance_3d("Look", cube);
tree.add_child(root, Node::static_body_3d("Floor", Shape3D::world_boundary()));
tree.add_child(root, Node::rigid_body_3d("Crate", RigidBody3D::new(Shape3D::new_box(Vec3::ONE)))
    .with_position_3d(vec3(0.0, 5.0, 0.0))
    .with_child(look));

// In the physics_process of a CharacterBody3D:
let gravity = ctx.tree.physics_settings_3d().gravity;
if let Some(body) = ctx.tree.character_body_3d_mut(ctx.id) {
    let up = if body.is_on_floor() && jump { 5.0 } else { body.velocity.y + gravity.y * delta };
    body.velocity = vec3(walk.x, up, walk.y);
}
ctx.tree.move_and_slide_3d(ctx.id, delta);
```

Names, defaults and units are Godot's: meters, kilograms, 9.8 m/s². `apply_central_impulse_3d`,
`apply_force_3d` and their relatives push rigid bodies. As in Godot, characters stop at rigid bodies and do
not push them: do that with an impulse for each of the body's `slide_collisions()`. A static body that a script
or an animation moves is a lift. (On a rigid body that goes down, a character follows one step late.) In scene files a body has `shape`, `shape_size`, `shape_radius` and
`shape_height`. Try the `physics_3d` example. Not yet: areas, rays, joints, several shapes for a body, shapes
made from meshes, 3D shapes in the F4 overlay, and `continuous_cd`: something small and fast can pass through a thin wall.

**Metal, plastic and glow**: `roughness` goes from 0, which has small bright highlights, to 1, which is dull.
`metallic: 1.0` is metal: its color is that of its highlights. `emission` is light that a surface gives by
itself. It lights nothing else, so put a lamp there too:

```rust
let gold = StandardMaterial3D { albedo_color: Color::hex(0xffc850), metallic: 1.0, roughness: 0.3, ..Default::default() };
let neon = StandardMaterial3D {
    emission_enabled: true,
    emission: Color::hex(0x30e0ff),
    emission_energy_multiplier: 2.0,
    ..Default::default()
};
```

Metal shows lights and the ambient color, not the things around it: there are no reflections yet. Without
ambient light it is dark wherever no lamp is reflected.

**Bumps**: a normal map makes a flat surface look like brick, wood or stone when light falls on it:

```rust
let bricks = StandardMaterial3D {
    albedo_texture: tree.textures.load("assets/bricks.png", false)?,
    normal_enabled: true,
    normal_texture: tree.textures.load("assets/bricks_normal.png", false)?,
    normal_scale: 1.0, // 0 is flat
    ..Default::default()
};
```

Any mesh with UVs can have one. The green of the picture must point up, as in Godot; in one made for DirectX it
points down, and bumps look like holes. A height map (white is high) becomes a normal map with
`Image::bump_map_to_normal_map`. The outline of the mesh stays flat, and bumps throw no shadows.
Make a ground of a kilometer or more from several planes: on a single huge one, bumps look grainy up close.

**Models**: Blender and most other 3D programs save glTF files (`.glb`, `.gltf`). They bring their nodes, meshes,
materials and pictures along:

```rust
let house = ctx.tree.load_gltf(ctx.id, "assets/house.glb")?;

// Many of one model: read the file once.
let pine = Gltf::load("assets/pine.glb")?;
for x in 0..10 {
    let node = pine.instantiate(ctx.tree).with_position_3d(vec3(x as f32 * 3.0, 0.0, 0.0));
    ctx.tree.add_child(ctx.id, node);
}
```

In a scene file or the editor, a model is the `instance` of a node, like another scene:
`(name: "House", instance: "house.glb", properties: {"position": (0, 0, -5)})`. All copies share their meshes,
materials and pictures. `cargo run --example model_viewer -- house.glb` shows a file. Not read yet: animations,
skeletons, morph targets, cameras and lights of a file, and compressed ones (Draco, meshopt, KTX2, WebP): export
without compression.

The materials of such models use pictures for more than color, and your own can too: `metallic_texture`,
`roughness_texture` (each from one channel of a picture) and `emission_texture`. `Transparency::AlphaScissor` cuts
holes where a picture is transparent, for leaves and fences: unlike `Alpha` it throws shadows and needs no sorting.

**Meshes and materials are shared.** A node has only an id, so what you change with `get_mut` changes on every
node with that id. The instances of one scene file share theirs too, as in Godot. For one that changes alone, make
a copy:

```rust
let shared = ctx.tree.active_material_3d(ctx.id, 0); // its override, else that of its mesh
let own = ctx.tree.materials_3d.duplicate(shared);
ctx.tree.mesh_instance_3d_mut(ctx.id).unwrap().material_override = own;
ctx.tree.materials_3d.get_mut(own).unwrap().albedo_color = Color::WHITE;
```

Nothing counts who uses an id. Remove such a copy with `remove` when its node goes. After a change of level,
`tree.remove_unused_resources_3d()` removes all meshes and materials that came from scene files and that no node
in the tree uses any more.

**Many meshes** are quick when they share: all nodes with the same mesh and the same material are drawn with one
draw call for each surface of the mesh, and meshes that the camera does not see are left out. So give 1,000 crates
one mesh id and one material id, not a mesh each. Those that are mirrored by a negative scale need draw calls of
their own, and transparent ones share a draw call only where nothing else lies between them. Moving the nodes is
cheap, but `meshes.get_mut` sends the whole mesh to the graphics card again. A change of color with
`materials_3d.get_mut` counts for all that use the material.

**Textures** in 3D have mipmaps, smaller copies that keep them calm in the distance. They need a third more
memory, and only textures of 3D materials have them. With `TextureFilter3D::Linear` or `Nearest` a material does
without. Choose that for a texture that you replace in each frame with `update_rgba`, such as a video:
its mipmaps would be made again each time.

**Bright light**: what is brighter than white is cut off, as in Godot, until the `WorldEnvironment` has a
`tonemap_mode`. Glass is blended before that, so the brighter its light, the more it covers. This one line turns
soft highlights on:

```rust
let environment = Environment { tonemap_mode: ToneMapper::Agx, ..Default::default() };
```

`Agx` keeps the color of bright things for long, and makes all a little darker and paler, so give the sun more
`light_energy`. `Filmic`, `Aces` and `Reinhardt` have a `tonemap_white`, the light that becomes white. With its
default of 1 they still cut highlights off, so use 6 or more. `tonemap_exposure` makes everything 3D brighter or
darker before that. The background and unshaded materials change too, and what is 2D never does. In a scene file
it is `"tonemap_mode": "agx"`.

**Smooth edges**: every pixel in 3D has four samples (MSAA). This one line turns them off, for small phones, or
for the look of hard pixels:

```rust
tree.msaa_3d = Msaa::Disabled;
```

They need graphics memory: up to 56 bytes for each pixel of the window instead of 12, which is 116 MB instead of
25 at 1920 x 1080. Apps on phones may keep most of it in the memory of their tiles. Games in a browser cannot:
there it always needs all of it. Press M in the `meshes_3d` example to compare. The edges of things much brighter
than white stay hard, as in Godot.

> **On a GPU or browser without float targets** 3D is drawn in a simpler way by itself, and the log says
> `3D: simple (no float target)`. Colors are the same, but not those of glass where light is brighter than white:
> it is cut off before the glass is blended, so glass looks darker if it is lit that brightly itself (a sun and
> some ambient light on white glass are enough) or if such things are behind it. With a `tonemap_mode` all glass is
> blended a bit differently. Edges of very bright things are smooth there.

Nodes are moved with methods of their own:

```rust
let player = tree.add_child(root, Node::node3d("Player").with_position_3d(vec3(0.0, 1.0, -4.0)));

// In a script:
ctx.transform_3d_mut().position.y += 1.0;
ctx.set_rotation_degrees_3d(vec3(0.0, 90.0, 0.0));
ctx.move_3d(vec3(0.0, 0.0, -delta));       // along the parent's axes
ctx.look_at_3d(target, Vec3::Y);
ctx.create_tween().tween_property(me, "rotation_degrees:y", 180.0, 1.0);
ctx.create_tween().tween_property(sun, "light_color", Color::hex(0xff9a5a), 5.0);
```

In a scene file everything that is 3D stands in `properties`. A mesh or a material is written where it is used,
or once in the `resources` of the root, under a name that `"#name"` refers to:

```ron
(
    format: 3,
    name: "Room", type: "Node3D",
    resources: {
        "wood": {"type": "StandardMaterial3D", "albedo_color": "#ddaa88", "albedo_texture": "wood.png"},
        "crate": {"type": "BoxMesh", "size": (1, 1, 1), "material": "#wood"},
    },
    children: [
        (name: "Crate", type: "MeshInstance3D", properties: {"mesh": "#crate", "position": (0, 0.5, 0)}),
        (name: "Floor", type: "MeshInstance3D", properties: {
            "mesh": {"type": "PlaneMesh", "size": (20, 20)},
            "material_override": {"type": "StandardMaterial3D", "albedo_color": "#667755"},
        }),
        (name: "Sun", type: "DirectionalLight3D", properties: {"rotation_degrees": (-50, 30, 0)}),
        (name: "World", type: "WorldEnvironment", properties: {
            "ambient_light_source": "color", "ambient_light_color": "#404850"}),
        (name: "Eyes", type: "Camera3D", properties: {
            "position": (0, 2, 4), "rotation_degrees": (-22, 0, 0), "fov": 50}),
    ],
)
```

A scene with meshes, materials, a 3D light or a `WorldEnvironment` starts with `format: 3`, one with only `Node3D`
and `Camera3D` with `format: 2`. Lamps, metal, roughness, emission and `light_specular` need `format: 4`, shadows
`format: 5`, normal maps `format: 6`, 3D models and the textures for metal, roughness and emission `format: 7`,
3D bodies `format: 8`. Saving and the editor add it. Older versions of RGE cannot read such files; scenes without 3D nodes are
saved as before. An `ArrayMesh` made in code cannot be saved, nor can the meshes of a model when a running tree is
saved with `PackedScene::pack`: have the model as an `instance` in the scene file. The log names each node that loses one. To create
many instances of one scene, keep its `PackedScene` instead of loading the file each time.

2D and 3D nodes can be in one tree, and take no place from each other. So a health bar is a 2D node, put
where the camera sees the head. Here its layer has `follow_safe_area`; without that, leave the
subtraction out:

```rust
let head = ctx.global_position_3d() + vec3(0.0, 2.0, 0.0);
if let Some(view) = ctx.tree.current_camera_3d_view() {
    let seen = !view.is_position_behind(head);
    let at = view.unproject_position(head) - ctx.tree.viewport_safe_area().position;
    if let Some(bar) = ctx.tree.node_mut(bar) {
        bar.visible = seen;
        bar.transform.position = at;
    }
}
```

`reparent` keeps the numbers of a node, not its place. To pick something up without moving it:

```rust
let global = tree.global_transform_3d(crate_id);
tree.reparent(crate_id, hand);
tree.set_global_transform_3d(crate_id, global);
```

What differs from Godot:

- Meshes and materials are ids in `tree.meshes` and `tree.materials_3d`, not objects that count who uses them.
- `texture_filter` is in the material only: `pixelated` of a texture counts in 2D. Mipmaps are made by
  themselves, without an import setting. The picture of another scene (`draw_scene`) has none.
- The `colors` of an `ArrayMesh` are sRGB, like every `Color`. In Godot they are linear unless the material has
  `vertex_color_is_srgb`, so the same numbers look darker here.
- One `DirectionalLight3D` gives light, the first visible one. There are no reflections, and no
  textures for metal, roughness or emission yet.
- Normal maps need no tangents in the mesh: their directions come from its UVs.
- All lamps count for all meshes, up to 32 in one picture. In Godot's Compatibility renderer it is 8 of each
  type for each mesh.
- Metal reflects the ambient color. In Godot it reflects the background or the sky, and in the Compatibility
  renderer nothing at all without a sky.
- Tweens and animations change the properties of nodes, not those of a material. Change these in code with
  `tree.materials_3d.get_mut`.
- Far surfaces that are close to each other can flicker. Raise `near` of the camera then: 0.05, as in Godot, is
  made for things right in front of it.
- `tree.disable_3d = true` draws no 3D (`Viewport.disable_3d`), and `tree.debug.unshaded` shows it without light.
- `tree.msaa_3d` is `Msaa::X4`. In Godot it is off by default (`Viewport.msaa_3d`), and has 2 and 8 samples too.
- 3D transforms are read and changed with methods (`transform_3d_mut`, `set_transform_3d`,
  `ctx.…_3d`), not through `node_mut`; `NodeData::transform` means nothing for a 3D node.
- The transform of a node has no shear; its global transform can have one.
- `visible: false` hides everything below, whatever its type.
- `move_3d` moves along the parent's axes. Godot's `translate` is `translate_object_local`.
- Several cameras can have `current: true`: the first in tree order is used. Setting it on another one does
  not clear it there, so to switch, call `make_camera_3d_current`.

An animation can move all of this too, by the names that the scene file has (`"Eyes:fov"`,
`"Eyes:position:z"`). A track with a name that only 3D nodes have (`fov`, `scale:x`), for a
node without it, is an error when a scene file is loaded, and a warning when an animation made in code plays.

`NodeKind`, `Variant`, `TweenValue`, `TweenProperty`, `TrackKind`, `MetaValue` and `KeyValueDesc` will grow with 3D,
so a `match` on one of them needs a `_` arm. So will `MeshInstance3D`, meshes, materials, lights and `Environment`:
end them with `..Default::default()`, and make an `ArrayMesh` with `new`. `DrawList` has the new field `scene_3d`
and `NodeDesc` the new field `resources`. The prelude has new names, such as `Vec3`, `Transform3D`, `Projection`,
`Mesh`, `Transparency`, `Environment`, `ToneMapper` and `Msaa`. A type of the same name that a game imports with `*` must be imported by
name now.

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
| `rge_render` | wgpu renderer that turns a `DrawList` into draw calls: the 3D scene first, then instanced 2D, with separate world and screen projections |
| `rge`        | Window and main loop (winit), audio playback (kira), plus re-exports. This is the crate games use. Natively and in the browser |
| `rge_editor` | The scene editor, an application made with `rge`. Games do not depend on it |

How a frame runs:

1. Window events update `Input`.
2. `physics_step` runs at a fixed rate: `physics_process` (where `move_and_slide` runs), then
   rigid bodies and transforms, then area and body overlaps, then signals, then frees.
3. `process_step` runs once per frame: timers, animations and buttons, then `process`, then
   tweens, then signals, then frees.
4. The audio backend plays queued sounds and reports finished players.
5. `draw_list()` collects the visible nodes sorted by canvas layer and z, and lays out text into
   the glyph atlas. With a `Camera3D` it also says what there is to see in 3D, with numbers that tell what
   changed. The renderer then draws 3D, and 2D over it.

Signals are **deferred**: handlers run right after the current batch of callbacks. That way a
handler never runs while another script is mutably borrowed.

## Roadmap

- [x] PNG and JPEG loading
- [x] Text rendering (`Label`) with a bundled font
- [x] Screen-space UI layers (`CanvasLayer`)
- [x] Audio (`AudioStreamPlayer`, one-shot sounds, generated effects)
- [x] Positional audio (`AudioStreamPlayer2D`, `AudioListener2D`)
- [x] Sprite sheets and `AnimatedSprite2D`
- [x] Physics bodies: `CharacterBody2D` with `move_and_slide`, and `StaticBody2D`
- [x] Collision layers and masks, `body_entered` and `body_exited`
- [x] Tweens (`create_tween()`) with Godot's easing curves
- [x] `Button` and window anchors
- [x] Scene files (RON) with sub-scene instancing, saving, scripts by name, and metadata
- [x] `CPUParticles2D`
- [x] One-way platforms
- [x] Tilemaps with terrain auto-tiling and merged collision
- [x] Hot reload of scene files
- [x] Camera limits, smoothing, drag margins and shake
- [x] Gamepad support
- [x] Debug overlay (stats, collision shapes)
- [x] Animated tiles and per-tile custom data
- [x] UI containers, `HSlider`, keyboard/gamepad focus
- [x] `CheckBox`, `CheckButton`, button groups, `LineEdit`, `ProgressBar`
- [x] `ScrollContainer` (wheel, drag, fling, bars, clipping) and `OptionButton`
- [x] `TabContainer` and `ItemList` (single, multi and toggle selection)
- [x] `RigidBody2D` (boxes and circles)
- [x] Rotated obstacles and slopes for `CharacterBody2D`
- [x] `Polygon2D`, `Line2D`, `CollisionPolygon2D` and convex polygon shapes
- [x] `Path2D`, `PathFollow2D` and moving platforms
- [x] `PinJoint2D` (limits, motor), `DampedSpringJoint2D`, `GrooveJoint2D`
- [x] `RayCast2D`, `intersect_ray` and `intersect_point`
- [x] `AnimationPlayer` with value and method tracks
- [x] `AnimationTree`: state machines, 1D/2D blend spaces
- [x] Navigation: baked navigation polygons, `NavigationAgent2D`, RVO avoidance
- [x] `AnimationTree` blend trees (Blend2/3, Add2/3, Sub2, OneShot, TimeScale, TimeSeek, Transition, filters)
- [x] 2D lighting: `CanvasModulate`, `PointLight2D` and `LightOccluder2D` shadows
- [x] Soft shadows (PCF5 / PCF13) and tiles that block light
- [x] Normal maps, `DirectionalLight2D`
- [x] Text selection and the clipboard in `LineEdit`
- [x] `RichTextLabel` with BBCode, text effects and a typewriter
- [x] Path finding: `AStarGrid2D` (with jump point search) and `AStar2D`
- [x] Materials: custom WGSL fragment shaders with uniforms, Godot's blend and light modes
- [x] Themes: Godot-style `Theme`, type variations, overrides, `StyleBoxFlat`
- [x] `Tree` (columns, check boxes, editing in place) and `TextEdit` (selection, undo, word wrap)
- [x] Crisp zoomed text (MSDF fonts)
- [x] Web (WASM): WebGPU with a WebGL2 fallback, embedded files
- [x] Android (APK, touch, back button, suspend/resume)
- [x] Save data (`user://`, `ConfigFile`, serde helpers)
- [x] Audio buses, looping music
- [x] iOS (app bundle, simulator in CI, touch, on-screen keyboard, safe area)
- [x] Stretch modes (`canvas_items` / `viewport`, aspect, integer scaling) with sharp text
- [x] Touch input: multitouch, mouse emulation, `TouchScreenButton`, virtual joystick
- [x] A scene editor
- [x] 3D: meshes, metal, roughness and glow, a sun, lamps and ambient light, shadows, mipmaps, many meshes with one draw call, normal maps, glTF models, smooth edges, tonemapping
- [x] 3D physics: `StaticBody3D`, `RigidBody3D` and `CharacterBody3D` with boxes, spheres, capsules and endless floors
- [ ] More 3D: reflections, animated models (skeletons), areas, rays and joints
- [ ] Tile map, animation and script editing in the editor

Contributions are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

## Türkçe özet

RGE, Rust ile yazılmış, Godot'dan esinlenen açık kaynaklı bir 2D oyun motorudur. Oyunlar
düğümlerden (node) oluşan bir sahne ağacıyla kurulur. Düğümlere `ready`, `process` ve
`physics_process` çağrıları alan script'ler eklenir, düğümler birbiriyle sinyallerle konuşur.

**Tarayıcıda dene:** [mustafadundar.github.io/rust-game-engine](https://mustafadundar.github.io/rust-game-engine/)
(19 demo; her güncellemede CI tarafından otomatik yayınlanır).

Desteklenenler:

- Türkçe karakterli yazı
- Arayüz katmanı ve butonlar
- Sprite animasyonu
- PNG yükleme ve ses
- Godot'daki gibi `move_and_slide` ile karakter fiziği; döndürülmüş kutular rampa olur (yokuşta durma, dik yokuşu duvar sayma)
- Tween animasyonları
- Parçacık efektleri
- Godot 4'teki gibi `TileMapLayer`: otomatik kenar seçen araziler, birleştirilmiş çarpışma, animasyonlu tile'lar (meşale, lav) ve tile başına özel veri (custom data)
- Kaydedilince kendiliğinden yeniden yüklenen sahne dosyaları
- Godot'daki gibi sınırları ve yumuşak takibi olan kamera, ayrıca ekran sarsıntısı
- Gamepad desteği
- F3/F4 hata ayıklama katmanı
- Alttan geçilebilen platformlar
- `.ron` sahne dosyaları: Godot'daki `.tscn` gibi; seviyeler kod yazmadan düzenlenebilir
- Sahne editörü (Linux, Windows, macOS): `cargo run -p rge_editor` ile açılır ve kendisi de RGE ile yazılmıştır. Sahne ağacı, yakınlaştırılabilen görünüm, özellik paneli, geri al/yinele ve sahneyi çalıştırma düğmesi vardır; dosyalardaki yorumları ve düzeni korur
- İlk 3B çizim: Godot'daki gibi `MeshInstance3D` (kutu, küre, düzlem, silindir, kapsül ya da kodla yapılan `ArrayMesh`), `StandardMaterial3D` (renk, resim, metal, pürüzlülük, ışıma, cam gibi saydamlık), tek güneş (`DirectionalLight3D`), lambalar (`OmniLight3D` her yöne, `SpotLight3D` koni içinde), ortam ışığı ve arka plan (`WorldEnvironment`), `Camera3D`; 2B her zaman önde çizilir. Sahne dosyalarında ve editörde de vardır; ışıklar `shadow_enabled: true` ile gölge düşürür — `meshes_3d` örneği
  - Işık yoksa ağlar (mesh) siyah görünür: bir güneş, lamba ya da ortam ışığı ekleyin
  - `metallic: 1.0` metal yapar, `roughness` küçüldükçe parlama küçülür ve keskinleşir. Metal yalnızca ışıkları ve ortam rengini yansıtır, çevresindeki eşyaları henüz yansıtmaz. `emission` yüzeyi parlatır ama çevresini aydınlatmaz, yanına bir lamba da koyun
  - Kabartma dokusu (`normal_enabled: true` ve `normal_texture`) düz yüzeyi ışıkta tuğla, ahşap ya da taş gibi girintili gösterir; UV'si olan her ağda çalışır. Resmin yeşil kanalı Godot'daki gibi yukarıyı göstermelidir, DirectX için yapılanlarda çıkıntılar çukur görünür
  - Blender gibi programlardan **hazır model** yüklenir (glTF: `.glb`, `.gltf`): kodda `tree.load_gltf(parent, "ev.glb")`, sahne dosyasında ve editörde `instance: "ev.glb"`. Parçaları, malzemeleri ve resimleri birlikte gelir; kopyalar bunları paylaşır. Animasyon ve iskelet henüz okunmaz; dışa aktarırken sıkıştırmayı (Draco) kapatın. Bir dosyaya bakmak için: `cargo run --example model_viewer -- ev.glb`
  - Bir resimde en çok 32 lamba sayılır; kameranın ışığını göremediği lambalar hesaba girmez
  - Kodla yapılan üçgenlerin ön yüzü, köşeleri **saat yönünde** görünen yüzdür (Godot'daki gibi, glTF'in tersi)
  - Ağlar ve materyaller **paylaşılır**: aynı sahne dosyasının kopyaları da aynı materyali kullanır, birinde yapılan değişiklik hepsinde görünür. Tek bir düğüm için `duplicate` ile kopya alın; bölüm değişince kullanılmayanları `remove_unused_resources_3d()` siler
  - Aynı ağı ve aynı materyali kullanan bütün düğümler, ağın her yüzeyi (surface) için tek çizim çağrısıyla (draw call) çizilir (eksi ölçekle aynalananlar ayrı çizilir), kameranın görmediği ağlar atlanır: 1.000 kasa için tek ağ ve tek materyal yeter
  - 3B'deki resimlerin küçük kopyaları (mipmap) kendiliğinden hazırlanır, uzaktaki yüzeyler titreşmez; bunlar üçte bir oranında daha fazla bellek ister, 2B'yi etkilemez. Her karede `update_rgba` ile değişen bir resim (örneğin video) için materyalde `TextureFilter3D::Linear` seçin, yoksa kopyalar her seferinde yeniden hazırlanır
  - 3B'nin kenarları yumuşaktır (4 örnekli MSAA). `tree.msaa_3d = Msaa::Disabled;` satırı bunu kapatır: zayıf telefonlarda daha hızlıdır ve daha az bellek ister (1920 x 1080'de 116 MB yerine 25 MB; telefon uygulamalarında bunun çoğu ekran kartının kendi küçük belleğinde kalabilir, tarayıcıda kalamaz). `meshes_3d` örneğinde M tuşuyla karşılaştırın
  - Beyazdan parlak ışık, Godot'daki gibi, düz beyaz olarak kesilir. Yumuşak parlaklık için tek satır yeter: `Environment { tonemap_mode: ToneMapper::Agx, ..Default::default() }`. `Filmic`, `Aces` ve `Reinhardt` için `tonemap_white` değerini 6 ya da daha büyük yapın. 2B'nin renkleri değişmez
  - Float hedefi olmayan ekran kartlarında ve tarayıcılarda 3B kendiliğinden daha basit bir yolla çizilir; renkler aynıdır, yalnızca cam farklıdır: kendisi beyazdan parlak aydınlanıyorsa (beyaz cama güneş ve biraz ortam ışığı yeter) ya da arkasında beyazdan parlak bir şey varsa daha koyu görünür, `tonemap_mode` seçiliyken de cam biraz farklı karışır
- Godot'daki gibi stretch modları: oyun tek bir çözünürlüğe göre tasarlanır, her pencere ve
  telefon ekranına sığdırılır (`canvas_items`, `viewport`, siyah bantlar, tam sayı ölçekleme)
- Dokunmatik ekran: çoklu dokunuş, `TouchScreenButton`, sanal joystick; menüler parmakla da çalışır
- Godot'daki gibi `AnimationPlayer`: anahtar karelerle (keyframe) konum, dönüş, boyut ve renk animasyonu, belirli anlarda fonksiyon çağırma
- Godot'daki gibi konumsal ses (`AudioStreamPlayer2D`, `AudioListener2D`): sesler uzaklaştıkça kısılır, sağdan/soldan duyulur — `positional_audio` örneği
- Godot'daki gibi navigasyon: duvarların etrafından otomatik çıkarılan navigasyon ağı (`NavigationRegion2D`), yol bulan ve birbirine çarpmadan geçen ajanlar (`NavigationAgent2D`, RVO kaçınma), hareketli engeller — `navigation` örneği
- Godot'daki gibi temalar (`Theme`): arayüzün renkleri, yazı boyutları ve kutu stilleri (yuvarlak köşe, kenarlık, gölge) tek yerden; alt düğümlere aktarılır, düğüm başına değiştirilebilir, dosyadan yüklenebilir — `ui` örneğinde tema seçici
- Godot'daki gibi `AnimationTree`: durum makinesi (Yürü/Zıpla/Düş/Yere in), koşullu ve yumuşak geçişler (cross-fade), animasyon bitince geçiş, `travel` ile en kısa yoldan duruma gitme; hıza göre boşta-yürü-koş karışımı (BlendSpace1D) ve fareye bakan kafa (BlendSpace2D); karışım ağacı (BlendTree): koşarken sadece kollarla kılıç savurma (filtreli OneShot), ağır çekim (TimeScale), Blend2/Add2/Transition — `animation_tree` örneği
- Godot'daki gibi `RayCast2D` ve ışın sorguları (`intersect_ray`): duvarı ve uçurum kenarını gören düşmanlar
- Gerçek fizik (RigidBody2D): kutular, toplar ve çokgen kayalar düşer, üst üste durur, devrilir, yuvarlanır, seker
- Fizik eklemleri: pim (PinJoint2D, motor ve dönüş sınırı), yay (DampedSpringJoint2D), ray (GrooveJoint2D) — zincirler, sarkaçlar, yıkım topu
- 3B fizik: `RigidBody3D` düşer, devrilir, yuvarlanır ve üst üste durur; `CharacterBody3D` yürür, zıplar, yokuş çıkar, asansörle taşınır; `StaticBody3D` zemin ve duvardır. Şekiller kutu, küre, kapsül ve sonsuz zemindir (`Shape3D`), her gövdenin bir şekli olur ve düğüm şeklin ortasındadır. Karakter `RigidBody3D` cisimlerini kendiliğinden itmez. Alan, ışın ve eklem 3B'de henüz yok; çok hızlı ve küçük cisimler ince duvarlardan geçebilir — `physics_3d` örneği
- Yollar (Path2D, PathFollow2D) ve hareketli platformlar: karakter platformla birlikte taşınır, atlayınca platformun hızını alır
- Çokgen çizimi (Polygon2D), çizgi çizimi (Line2D) ve çokgen çarpışma şekilleri (CollisionPolygon2D): içbükey araziler otomatik olarak dışbükey parçalara bölünür
- Materyaller ve shader'lar: Godot'daki `ShaderMaterial` gibi özel WGSL shader'lar (vuruş parlaması, dış çizgi, çözülme, dalga...) ve `CanvasItemMaterial` gibi karışım (Add, Sub, Mul) ve ışık modları (Unshaded) — `shaders` örneği
- Yol bulma: Godot'daki gibi `AStarGrid2D` (köşegen modları, ağırlıklar, jump point search) ve `AStar2D`; tilemap'ten hazır ızgara (`pathfinding` örneği: labirentte kovalayan slime'lar)
- Godot'daki gibi `RichTextLabel`: BBCode ile renkli, kalın, eğik, altı çizili yazı; dalga, sallanma, gökkuşağı, nabız, solma efektleri; daktilo gibi harf harf gösterme; tıklanabilir seçenekler (`dialogue` örneği: NPC konuşması)
- Arayüz: kaydırılabilir liste (ScrollContainer: tekerlek, sürükleme, savurma, kaydırma çubuğu), açılır seçim kutusu (OptionButton), sekmeler (TabContainer), seçilebilir liste (ItemList: tekli, çoklu ve aç/kapa seçim, çift tıklama), VBox/HBox/Margin/Center/Panel konteynerleri, kaydırıcı (HSlider), onay kutusu (CheckBox), anahtar (CheckButton), metin kutusu (LineEdit — Türkçe harfler, Android ve mobil tarayıcıda ekran klavyesi, metin seçme, kopyala/kes/yapıştır), ilerleme çubuğu (ProgressBar), klavye/gamepad ile menüde gezinme
- Godot'daki gibi `Tree`: iç içe açılıp kapanan, sütunlu liste (onay kutuları, simgeler, yerinde düzenleme, 10 000 öğe) ve `TextEdit`: çok satırlı yazı alanı (geri al/yinele, seçme, sözcük kaydırma, satır numaraları) — `notebook` örneği: sayfaları iç içe duran, kendini kaydeden not defteri
- Yakınlaştırınca bulanıklaşmayan yazı: MSDF fontlar (`Fonts::msdf`, sahne dosyalarında ve temalarda `msdf: true`); etiketler, düğmeler, zengin metin, `Tree` ve `TextEdit` dahil bütün yazılarda çalışır — `star_map` örneği: yakınlaştırılabilen yıldız haritası
- 2D ışıklandırma: Godot'daki gibi `CanvasModulate` ile gece karanlığı, `PointLight2D` ile meşale, ay ışığı ve fener; ışıklar animasyonla titreşebilir; `LightOccluder2D` ile gölgeler (kasalar, platformlar duvara gölge düşürür), Godot'daki gibi yumuşak gölge kenarları (PCF) ve ışığı engelleyen tile'lar (tilemap örneğinde N ile gece modu); normal map'ler (tuğlalar ve kalkanlar ışığa göre kabartmalı görünür, yükseklik haritasından normal map üretme) ve güneş gibi `DirectionalLight2D` ile uzun gölgeler — `lights` örneği
- Ses veriyolları (Master/Music/SFX), döngülü müzik, ses düzeyi ve sessize alma
- Kayıt sistemi: Godot'daki gibi `user://` klasörü ve `ConfigFile`; masaüstü, Android, iOS ve web'de çalışır
- Android: aynı oyun kodu APK'ya derlenir (`tools/build_android.sh`, Java/Gradle gerekmez)
- iPhone ve iPad: `tools/build_ios.sh` her örneği iOS uygulamasına çevirir, `--run` ile iPhone
  simülatöründe açar (Mac ve Xcode 26 gerekir). CI her çalışmada uygulamayı simülatörde başlatıp
  ekran görüntüsü alır. Arayüz katmanları ekranın güvenli alanına (çentik, yuvarlak köşeler ve
  alt çubuktan uzak) yerleşebilir: `Node::canvas_layer(..).with_follow_safe_area(true)`
- Ekran görüntüsü: `tree.save_screenshot("user://ekran.png")` sonraki kareyi PNG olarak kaydeder;
  `RGE_SCREENSHOT=yol@saniye` ile her oyun kendi fotoğrafını çeker
- Web tarayıcısında çalışma (WebAssembly): WebGPU, yoksa WebGL2. `tools/build_web.sh` ile
  derlenir; sahne ve resim dosyaları `embed_files!` ile oyunun içine gömülür

Örnekleri şu komutlarla çalıştırabilirsiniz:

```bash
cargo run --example tilemap
cargo run --example scene_file
cargo run --example platformer
cargo run --example meshes_3d
cargo run --example stretch
cargo run --example ui
cargo run --example notebook
cargo run --example star_map
cargo run --example dialogue
cargo run --example pathfinding
cargo run --example shaders
cargo run --example animation_tree
cargo run --example navigation
cargo run --example positional_audio
cargo run --example lights
cargo run --example coin_collector
cargo run --example showcase
```

## Assets

`crates/rge/examples/assets/tileset.png` is generated by `tools/gen_tileset.py` and is under
the same MIT license as the code. The bundled Fira Sans font is under the SIL Open Font License.

## License

MIT. See [LICENSE](LICENSE).
