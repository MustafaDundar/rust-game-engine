#!/usr/bin/env bash
# Builds RGE examples for the browser (WebAssembly) into a static site.
#
#   tools/build_web.sh                      # default demos -> dist/web
#   tools/build_web.sh platformer           # just one example
#   OUT=public tools/build_web.sh           # other output folder
#
# Needs: rustup target add wasm32-unknown-unknown
#        cargo install wasm-bindgen-cli --version <same as wasm-bindgen in Cargo.lock>
# Optional: wasm-opt (binaryen) to shrink the output.
# Serve the folder over HTTP (e.g. `python3 -m http.server -d dist/web`),
# browsers do not load WebAssembly modules from file:// URLs.
set -euo pipefail
cd "$(dirname "$0")/.."

OUT=${OUT:-dist/web}
PROFILE=web
ALL=(platformer meshes_3d physics_3d lights physics navigation positional_audio animation_tree shaders pathfinding ui notebook dialogue tilemap scene_file stretch star_map coin_collector showcase)
if [ "$#" -gt 0 ]; then EXAMPLES=("$@"); else EXAMPLES=("${ALL[@]}"); fi

title_of() {
  case "$1" in
    platformer) echo "Platformer" ;;
    coin_collector) echo "Coin Collector" ;;
    showcase) echo "Showcase" ;;
    tilemap) echo "Tilemap" ;;
    scene_file) echo "Scene Files" ;;
    stretch) echo "Stretch Modes" ;;
    physics) echo "Physics" ;;
    ui) echo "UI" ;;
    notebook) echo "Notebook" ;;
    dialogue) echo "Dialogue" ;;
    pathfinding) echo "Path Finding" ;;
    shaders) echo "Shaders" ;;
    animation_tree) echo "AnimationTree" ;;
    navigation) echo "Navigation" ;;
    positional_audio) echo "Positional Audio" ;;
    lights) echo "Lights & Normal Maps" ;;
    star_map) echo "Star Map" ;;
    meshes_3d) echo "Meshes (3D)" ;;
    physics_3d) echo "Physics (3D)" ;;
    *) echo "$1" ;;
  esac
}
hint_of() {
  case "$1" in
    platformer) echo "A/D or arrows to run · Space to jump · Esc for the menu · touch controls on phones" ;;
    coin_collector) echo "Arrows / WASD to move" ;;
    showcase) echo "A/D to walk · Space to jump · click to drop a ball · Q/E to zoom" ;;
    tilemap) echo "A/D to run · Space to jump · N night · click to paint tiles · F3/F4 debug" ;;
    scene_file) echo "A/D to move · Space to jump · Down+Space to drop through · L lights" ;;
    stretch) echo "1 mode · 2 aspect · 3 integer scaling · Q/E factor · resize the browser window" ;;
    physics) echo "click/tap: box · right click: ball · E: rock · Space: blast · R: reset · F4: shapes" ;;
    ui) echo "wheel, drag or arrows to scroll · switch tabs · pick a save slot · Save" ;;
    notebook) echo "click a page · double-click to rename · click the text to write · Ctrl+Z undo" ;;
    dialogue) echo "Space or click to go on · click a choice or press 1 / 2" ;;
    pathfinding) echo "click to walk · right click: wall on/off · D: diagonals · J: jump points" ;;
    shaders) echo "click a slime to flash it · Space: dissolve · L: lights out" ;;
    animation_tree) echo "←/→ move · Shift: run · Space: jump · X or click: attack · T: slow motion · mouse: look" ;;
    navigation) echo "click: send the crowd · right click / S: scatter · A: avoidance · N: mesh · P: paths" ;;
    positional_audio) echo "click or WASD: walk (the first click starts the sound) · L: listener on/off" ;;
    lights) echo "mouse: torch · wheel or W/S: torch height · Q/E: turn the sun · 1/2: sun/torch · N: normal maps" ;;
    star_map) echo "wheel, Q/E or a pinch: zoom · drag: move · F: sharp (MSDF) or normal font · R: reset" ;;
    meshes_3d) echo "drag or arrows: look around · wheel, W/S or a pinch: distance · Q/E: sun · U: unshaded · O: orthogonal · M: smooth edges" ;;
    physics_3d) echo "WASD or arrows: walk · Space: jump · drag: look around · F or a click: throw a ball · R: again" ;;
    *) echo "" ;;
  esac
}
blurb_of() {
  case "$1" in
    platformer) echo "CharacterBody2D, move_and_slide, one-way and moving platforms, tweens, menu." ;;
    coin_collector) echo "Signals, timers, Area2D, groups, Camera2D, HUD, generated sounds." ;;
    showcase) echo "Text, AnimatedSprite2D, mouse input and camera zoom." ;;
    tilemap) echo "TileMapLayer with terrain auto-tiling, camera limits and shake, tile painting." ;;
    scene_file) echo "A level loaded from RON scene files, sub-scenes and CPU particles." ;;
    stretch) echo "One 320×180 pixel-art design filling any window: Godot's stretch modes." ;;
    physics) echo "RigidBody2D boxes, balls and rocks; polygons, joints, a wrecking ball." ;;
    ui) echo "A settings screen: TabContainer, ItemList, ScrollContainer, LineEdit, OptionButton, sliders." ;;
    notebook) echo "Pages inside pages: a Tree with titles edited in place, and a TextEdit with undo. Saved in the browser." ;;
    dialogue) echo "RichTextLabel: BBCode, wave / shake / rainbow effects, a typewriter, [url] choices." ;;
    pathfinding) echo "AStarGrid2D over a TileMapLayer maze: slimes chase you; build walls to block them." ;;
    shaders) echo "Materials: WGSL fragment shaders with uniforms, blend modes, unshaded items." ;;
    animation_tree) echo "A blend tree: a state machine with cross-fades, blend spaces, a filtered OneShot slash and slow motion." ;;
    navigation) echo "A navigation mesh baked around walls, agents that follow paths and avoid each other." ;;
    positional_audio) echo "AudioStreamPlayer2D: sounds fade with distance and pan as you walk around a camp." ;;
    lights) echo "Normal-mapped bricks, shields and crates under a torch and a low sun (DirectionalLight2D) with shadows." ;;
    star_map) echo "Zoom into a map of the sky: MSDF fonts keep every label sharp." ;;
    meshes_3d) echo "The first 3D scene: primitive meshes, materials, glass, a sun from morning to evening, and 2D labels in front." ;;
    physics_3d) echo "A yard to walk through: crates that fall, a ramp, a lift, and balls to throw." ;;
    *) echo "" ;;
  esac
}

lock_version=$(grep -A1 '^name = "wasm-bindgen"$' Cargo.lock | sed -n 's/^version = "\(.*\)"/\1/p')
cli_version=$(wasm-bindgen --version | awk '{print $2}')
if [ "$lock_version" != "$cli_version" ]; then
  echo "wasm-bindgen CLI is $cli_version but Cargo.lock uses $lock_version." >&2
  echo "Run: cargo install wasm-bindgen-cli --version $lock_version" >&2
  exit 1
fi

mkdir -p "$OUT"
for ex in "${EXAMPLES[@]}"; do
  echo "==> $ex"
  cargo build -p rge --profile "$PROFILE" --target wasm32-unknown-unknown --example "$ex"
  wasm-bindgen --target web --no-typescript --out-dir "$OUT/$ex" --out-name game \
    "target/wasm32-unknown-unknown/$PROFILE/examples/$ex.wasm"
  if command -v wasm-opt >/dev/null; then
    wasm-opt -O2 --enable-bulk-memory --enable-nontrapping-float-to-int \
      "$OUT/$ex/game_bg.wasm" -o "$OUT/$ex/game_bg.wasm"
  fi
  # Demos with a stretch mode fill the whole browser window.
  body_class=""
  case "$ex" in stretch | platformer | physics | ui | notebook | dialogue | pathfinding | shaders | animation_tree | navigation | positional_audio | lights | star_map | meshes_3d | physics_3d) body_class="fill" ;; esac
  sed -e "s|{{TITLE}}|$(title_of "$ex")|g" -e "s|{{HINT}}|$(hint_of "$ex")|g" \
    -e "s|{{BODY_CLASS}}|$body_class|g" \
    web/index.html > "$OUT/$ex/index.html"
  echo "    $(du -h "$OUT/$ex/game_bg.wasm" | cut -f1) $OUT/$ex/game_bg.wasm"
done

# Gallery page listing every demo that has been built into $OUT.
cards=""
for ex in "${ALL[@]}"; do
  [ -f "$OUT/$ex/game_bg.wasm" ] || continue
  cards+="      <a class=\"card\" href=\"$ex/\"><b>$(title_of "$ex")</b>$(blurb_of "$ex")</a>"$'\n'
done
python3 - "$OUT/index.html" "$cards" <<'EOF'
import sys
out, cards = sys.argv[1], sys.argv[2]
page = open("web/gallery.html").read().replace("{{CARDS}}", cards.rstrip("\n"))
open(out, "w").write(page)
EOF
echo "Done. Serve with: python3 -m http.server -d $OUT 8080"
