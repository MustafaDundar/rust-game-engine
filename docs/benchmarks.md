# Benchmarks

`crates/rge_bench` measures RGE. `tools/godot_bench` holds the same scenes for Godot 4.8.

## Running

```bash
cargo run --release -p rge_bench              # a few minutes
cargo run --release -p rge_bench -- --quick   # fewer frames: under a minute
cargo run --release -p rge_bench -- --only sprites --budget 60
```

`--only` takes any part of a name in the table; a scenario with several rows runs whole.

The command prints a Markdown table. `--budget` is the most time, in seconds, for the frames of one
scenario (20, or 3 when quick). A scenario that needs longer is stopped, and the table tells how
many frames were measured. A frame that has begun is finished, so a run can take a little longer.

For Godot, see [tools/godot_bench/README.md](../tools/godot_bench/README.md). That project has not
been run yet, so there are no Godot numbers here.

## What is measured

A frame is one physics step, one process step and the draw list, at a fixed 1/60 s, after 10
frames of warm-up. Building the scene is not included. Times are wall-clock times of the main
thread, where all of RGE's own work happens. The Notes column tells how much of that the draw list
took (its median), since Godot does the same work only with a window. Adding and removing nodes is
measured without the draw list. For the scenes that draw, there are three rows:

- `step`: the physics and process steps.
- `draw_list`: turning the tree into a list of things to draw.
- `render`: giving that list to the graphics driver, without a window, at 1280 x 720. The time the
  GPU then needs is not included.

Median and p99 are measured frames (nearest rank). **With fewer than 100 frames, p99 is simply the
slowest frame.**

The counters are averages per frame:

- Nodes visited: nodes looked at by each system, and siblings looked at when adding.
- Pairs tested: pairs of shapes looked at to find collisions, touching or not.
- Draw items: items in the draw list, such as sprites and tiles.
- Draw calls: calls to the graphics driver.

They come from `SceneTree::counters()` and `Renderer::draw_calls()`, which also work in tests. Unlike
times they are the same on every machine, so tests can hold them to a limit; the scenes in
`rge_bench::scenes` take their size as a parameter for that. Counting is too cheap to measure: with
and without it, the times below differ by less than two runs of the same program do.

| Scenario | What happens |
|---|---|
| Idle nodes | `Node2D`s without scripts, in groups of 100 |
| Moving nodes | nodes that each move themselves in `process` |
| Add / Remove nodes | all children of one node are added, or freed, in one frame, and that frame runs; "one name" adds them all as `Enemy`, so that each needs a free name |
| Rigid bodies | circles and boxes fall into a pit and pile up |
| Moving characters | `move_and_slide` on 100 floors between walls |
| Ray casts | rays of 200 pixels among static circles |
| Sprites | sprites in moving groups of 100, with 4 textures, all on screen |
| Tile map | a camera scrolls over a filled map |
| Characters on a tile map | `move_and_slide` on floors made of tiles |

## Rules for comparing

- The same machine, one program after the other, with nothing else running.
- Release builds of both engines. Godot's editor is not one.
- Compare median and p99, and the same number of frames: a scenario that was stopped early in one
  engine (rigid bodies above all, which first fall and then settle) needs a larger `--budget`.
- Godot without a window (`--headless`) prepares nothing to draw. Compare such a row with RGE's
  time minus the `draw_list` part in the Notes column, or run Godot with a window.
- Publish the whole table, also the rows RGE loses, with the header lines about the machine.
- Claims about speed in this repository need a table made this way.

## Results

> **Measured in a 4-core cloud container without a GPU.** `render` drew with a software driver. Use
> these numbers to compare RGE with itself, not with other engines or machines. The two tables were
> measured one right after the other. This was done three times; the last pair is shown. The
> container is shared, so the medians of the three runs differ: most by up to 40%, the tile map's
> small ones by up to 85%, moving nodes now by 72% (1.3 to 2.2 ms), and ray casts before took
> 1,310 ms once instead of 613 and 640. The counters were the same every time.

```text
RGE 0.1.0, release build, full run, at most 20 s per scenario
CPU: Intel(R) Xeon(R) Processor @ 2.10GHz, 4 threads, linux
Graphics: llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, software)
```

### Now

The order of the nodes is kept, and so are lists of the nodes of each kind, in each group and with
scripts.

| Scenario | Size | Frames | Median ms | p99 ms | Nodes visited | Pairs tested | Draw items | Draw calls | Notes |
|---|---|--:|--:|--:|--:|--:|--:|--:|---|
| Idle nodes | 50,000 | 300 | 5.347 | 7.084 | 252,505 | 0 | 0 | – | of which draw_list 1.051 ms |
| Moving nodes | 10,000 | 300 | 2.236 | 2.783 | 70,505 | 0 | 0 | – | of which draw_list 0.224 ms |
| Add nodes | 16,000 | 20 | 7.015 | 9.772 | 96,127 | 0 | – | – | |
| Remove nodes | 16,000 | 20 | 5.586 | 6.991 | 80,008 | 0 | – | – | |
| Add nodes | 50,000 | 20 | 29.467 | 49.309 | 300,127 | 0 | – | – | |
| Remove nodes | 50,000 | 20 | 21.080 | 35.727 | 250,008 | 0 | – | – | |
| Add nodes, one name | 16,000 | 20 | 7.717 | 12.107 | 112,942 | 0 | – | – | |
| Remove nodes, one name | 16,000 | 20 | 6.096 | 9.704 | 80,008 | 0 | – | – | |
| Rigid bodies | 2,000 | 39 of 300 | 391.711 | 640.665 | 14,129 | 4,010,003 | 0 | – | of which draw_list 0.031 ms |
| Moving characters | 1,000 | 300 | 31.951 | 54.942 | 1,211,472 | 1,323,600 | 0 | – | of which draw_list 0.020 ms |
| Ray casts | 10,000 among 1,000 bodies | 27 of 300 | 560.507 | 581.609 | 10,007,062 | 10,499,500 | 0 | – | of which draw_list 0.019 ms |
| Sprites: step | 20,000 | 300 | 2.738 | 3.817 | 81,204 | 0 | 0 | – | |
| Sprites: draw_list | 20,000 | 300 | 1.289 | 1.633 | 20,201 | 0 | 20,000 | – | |
| Sprites: render | 20,000 | 300 | 1.549 | 2.147 | – | – | – | 200 | |
| Tile map: step | 1,000 x 1,000 | 300 | 0.024 | 0.042 | 25 | 0 | 0 | – | |
| Tile map: draw_list | 1,000 x 1,000 | 300 | 0.953 | 1.798 | 4 | 0 | 3,726 | – | |
| Tile map: render | 1,000 x 1,000 | 300 | 0.330 | 0.576 | – | – | – | 1 | |
| Characters on a tile map | 100 on 1,000 x 1,000 | 136 of 300 | 138.767 | 141.869 | 11,017 | 118,497,450 | 328 | – | of which draw_list 0.273 ms |

What stands out:

- 50,000 idle nodes are still walked five times per frame: four times to update the transforms, and
  once by the draw list. Everything else looks only at nodes it has work for: those of some kinds,
  in a group, or with a script. Outside a frame's normal work, the F3 overlay counts all nodes,
  `tree_order()` lists them, and a script that runs a step by itself makes that step walk the tree.
  The first time some kinds are asked for takes one walk.
- Adding and freeing take about the same time per node, however many siblings there are and whatever
  their names.
- Rigid bodies take as long as before: in three more short runs of each, taking turns, 356 to 375 ms
  before and 364 to 376 ms now. They test every pair, twice: once to push them apart, and once more
  while looking for areas that something overlaps (this scene has none).
- Every ray cast and every `move_and_slide` still looks at every shape, and on a tile map at every
  merged rectangle of tiles.

Small scenes gained too, measured with a separate program: a frame of 10 mixed nodes went from 6.7
to 2.9 µs, one of 200 from about 80 to 37 µs. `node_mut` is slower, 4.4 instead of 2.5 ns, since it
notes which node may have changed.

### Before

Every system walked the whole tree, 48 times per frame in all, and each new name was compared with
those of all siblings.

| Scenario | Size | Frames | Median ms | p99 ms | Nodes visited | Pairs tested | Draw items | Draw calls | Notes |
|---|---|--:|--:|--:|--:|--:|--:|--:|---|
| Idle nodes | 50,000 | 287 of 300 | 64.827 | 122.149 | 2,424,048 | 0 | 0 | – | of which draw_list 6.211 ms |
| Moving nodes | 10,000 | 300 | 9.550 | 16.111 | 484,848 | 0 | 0 | – | of which draw_list 0.915 ms |
| Add nodes | 16,000 | 20 | 714.438 | 891.238 | 128,696,086 | 0 | – | – | |
| Remove nodes | 16,000 | 20 | 55.495 | 59.941 | 128,264,086 | 0 | – | – | |
| Add nodes | 50,000 | 1 of 20 | 12959.816 | 12959.816 | 1,252,175,086 | 0 | – | – | |
| Remove nodes | 50,000 | 1 of 20 | 489.138 | 489.138 | 1,250,825,086 | 0 | – | – | |
| Add nodes, one name | 16,000 | 0 of 20 | – | – | – | – | – | – | stopped after 20.1 s with 3,968 of 16,000 nodes added |
| Remove nodes, one name | 16,000 | 0 of 20 | – | – | – | – | – | – | nothing to remove |
| Rigid bodies | 2,000 | 43 of 300 | 369.070 | 568.058 | 99,176 | 4,010,003 | 0 | – | of which draw_list 0.071 ms |
| Moving characters | 1,000 | 300 | 33.960 | 49.803 | 1,273,272 | 1,323,600 | 0 | – | of which draw_list 0.048 ms |
| Ray casts | 10,000 among 1,000 bodies | 23 of 300 | 613.143 | 782.904 | 10,168,576 | 10,499,500 | 0 | – | of which draw_list 0.045 ms |
| Sprites: step | 20,000 | 247 of 300 | 24.390 | 42.329 | 868,643 | 0 | 0 | – | |
| Sprites: draw_list | 20,000 | 247 of 300 | 3.235 | 5.514 | 101,005 | 0 | 20,000 | – | |
| Sprites: render | 20,000 | 247 of 300 | 1.568 | 3.249 | – | – | – | 200 | |
| Tile map: step | 1,000 x 1,000 | 300 | 0.027 | 0.051 | 129 | 0 | 0 | – | |
| Tile map: draw_list | 1,000 x 1,000 | 300 | 1.065 | 2.191 | 15 | 0 | 3,726 | – | |
| Tile map: render | 1,000 x 1,000 | 300 | 0.375 | 0.715 | – | – | – | 1 | |
| Characters on a tile map | 100 on 1,000 x 1,000 | 104 of 300 | 161.732 | 286.020 | 15,344 | 118,497,450 | 328 | – | of which draw_list 0.280 ms |
