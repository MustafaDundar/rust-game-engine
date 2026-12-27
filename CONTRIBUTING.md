# Contributing to RGE

Thanks for helping! Issues and pull requests of every size are welcome. That includes bug
reports, docs fixes, new nodes and examples.

## Getting started

```bash
cargo run --example coin_collector   # try the demo
cargo test --workspace               # run all tests
```

Before opening a PR, please run:

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Guidelines

- Game logic belongs in `rge_core` and should stay free of GPU and window dependencies, so it
  can be tested headlessly. Add a test in `crates/rge_core/tests/` for new behaviour.
- Rendering changes go in `rge_render`. If you change `sprite.wgsl`, the `shader` test validates
  it with naga (`mesh.wgsl` for 3D too).
- The `golden` test plays examples and a few small scenes without a window and compares the last
  frame with the PNGs in `crates/rge/tests/golden/`. A new way of drawing needs a scene there
  (`scenes.rs`) that shows it clearly. The test needs Mesa's software Vulkan driver (Debian and
  Ubuntu: `sudo apt install mesa-vulkan-drivers`) and says that it was skipped without one. When
  it fails, it names the actual and difference images it wrote to `target/tmp/golden/` (in CI:
  the `golden-differences` artifact). If the change is intended, update the PNGs, look at them
  and commit them:

  ```bash
  RGE_UPDATE_GOLDENS=1 cargo test -p rge --test golden
  ```

  On a Mac, `brew install mesa vulkan-loader` has the driver too, and a feature makes wgpu look for
  it. `lights` differs a bit there; the PNGs are those of Linux, so do not update that one:

  ```bash
  DYLD_FALLBACK_LIBRARY_PATH=/opt/homebrew/lib \
    VK_DRIVER_FILES=/opt/homebrew/share/vulkan/icd.d/lvp_icd.aarch64.json \
    cargo test -p rge -p rge_render --features rge_render/vulkan-on-mac
  ```
- The 3D scenes among them (`scenes_3d.rs`) are drawn in Chrome with WebGL2 too, and compared with the
  same PNGs. CI does this, or you, with Node 22, Chrome and `wasm-bindgen`:

  ```bash
  cargo build -p rge --example web_golden --target wasm32-unknown-unknown
  wasm-bindgen --target web --no-typescript --out-dir target/web_golden \
    target/wasm32-unknown-unknown/debug/examples/web_golden.wasm
  node tools/web_golden.mjs target/web_golden
  ```

  It draws them three times: as the browser is, without float targets, and with float targets that
  fail without a word. Pictures that differ are in `target/tmp/web_golden/` (in CI: the
  `web-golden-differences` artifact).
  Another driver puts edges on other pixels, so give textures there soft contrast.
- `NAME.simple.png` is how a 3D scene looks on a GPU without float targets, where that is not the same as
  `NAME.png`: only light brighter than white may differ, at edges, on glass and behind it. The other scenes
  must look alike both ways. The tests in `headless_3d.rs` run both ways too: add new ones to the list at
  its top.
- Claims about speed need numbers: see [docs/benchmarks.md](docs/benchmarks.md).
- Follow Godot's naming where it makes sense (`queue_free`, `get_node`, `area_entered`). That
  helps Godot users feel at home.
- Keep dependencies on their latest stable versions.

Good first issues are tagged
[`good first issue`](https://github.com/MustafaDundar/rust-game-engine/labels/good%20first%20issue).
