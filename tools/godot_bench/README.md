# The benchmark scenes in Godot

The scenes of [`crates/rge_bench`](../../crates/rge_bench) for Godot 4.8, in typed GDScript: the
same sizes, positions, frame counts and time limits, and the same Markdown table.
[docs/benchmarks.md](../../docs/benchmarks.md) has the rules for comparing the two.

> **This project has not been run yet.** It was written without a copy of Godot. Every class,
> method, property and setting it uses was looked up in the
> [Godot 4.8 documentation](https://docs.godotengine.org/en/4.8/), and the scripts were only
> checked for syntax. Expect to fix something on the first run, check that the scenes look right,
> and then remove this note.

## Running

With a window, for the scenes that are drawn:

```bash
godot --path tools/godot_bench --fixed-fps 60 --disable-vsync -- --quick
```

Without one, for everything else. Nothing is drawn, shown or prepared for drawing then, so the
frame times hold nothing but the scene's own work:

```bash
godot --headless --path tools/godot_bench --fixed-fps 60 -- --quick
```

Options after `--`: `--quick` (fewer frames), `--budget SECONDS` (the most time for one scenario;
3 when quick, else 20) and `--only TEXT` (only scenarios with the text in their name or in the name
of one of their rows).

`--fixed-fps 60` is needed: it gives every frame exactly one physics step, as in `rge_bench`.
The Notes column says so when that did not happen.

These commands run the editor's build of the engine, which is slower than what players get; the
first line of the output then says `DEBUG or editor`. Numbers to publish need a release build: add
an export preset, export with `--export-release`, and start the exported program with the same
options (without `--path`).

## What is measured

| Row | Time |
|---|---|
| most scenes | from one `SceneTree.process_frame` to the next: `_process`, drawing and presenting (nothing with `--headless`), and the next physics step |
| `...: step` | the same without the time between `RenderingServer.frame_pre_draw` and `frame_post_draw` |
| `...: draw` | that time; compare it with RGE's `draw_list` and `render` together |
| adding, removing | the loop that adds or frees the nodes, and the frame after it |

With a window, "most scenes" and `step` also include handing the finished picture to the system.

The counters are not the same as RGE's:

- Nodes visited and transforms updated: Godot does not count them, so the columns are empty.
- Pairs tested: `Performance.PHYSICS_2D_COLLISION_PAIRS`, the pairs its broad phase found, in the
  last frame. RGE counts every pair of shapes it compared.
- Draw items and draw calls: `RenderingServer.viewport_get_render_info` for the canvas and for what is
  visible in 3D, in the last frame. RGE names the meshes that it drew in the Notes column.

RGE's whole frames always include its draw list, even when there is nothing to see. Godot's do the
matching work (finding what is visible) only with a window. So compare a `--headless` row with RGE's
time minus the `draw_list` part that RGE's Notes column gives, or use a window for all scenes.

The scenes with meshes have a sun without shadows and materials without highlights, since RGE has neither
yet. Godot still computes roughness for each pixel, which matters for the GPU's time, not for these rows.

Differences that cannot be avoided: Godot's bodies need a `CollisionShape2D` child, so its physics
scenes have about twice the nodes; and scripts are GDScript here and Rust there. That second one is
part of the comparison, but say so when you publish numbers.
