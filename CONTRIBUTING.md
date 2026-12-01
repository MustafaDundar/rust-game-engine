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
  it with naga.
- Follow Godot's naming where it makes sense (`queue_free`, `get_node`, `area_entered`). That
  helps Godot users feel at home.
- Keep dependencies on their latest stable versions.

Good first issues are tagged
[`good first issue`](https://github.com/MustafaDundar/rust-game-engine/labels/good%20first%20issue).
