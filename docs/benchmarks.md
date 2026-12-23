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

- Nodes visited: nodes looked at by each system, and those looked at to keep the lists of nodes up
  to date, to find a child by its name, and to add, move or free a node. ("Before" did not count
  all of the latter.)
- Transforms updated: global transforms computed and stored.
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
> container is shared, so the medians of the three runs differ: most by up to 40%, but adding,
> removing and moving nodes now by up to 120% (adding 50,000 took 20 to 44 ms), and rigid bodies
> and ray casts before by 70% (the last run was the slow one). The counters were the same every
> time.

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
| Idle nodes | 50,000 | 300 | 5.783 | 6.881 | 252,505 | 0 | 0 | – | of which draw_list 1.225 ms |
| Moving nodes | 10,000 | 300 | 2.252 | 2.571 | 80,505 | 0 | 0 | – | of which draw_list 0.235 ms |
| Add nodes | 16,000 | 20 | 10.957 | 12.894 | 143,343 | 0 | – | – | |
| Remove nodes | 16,000 | 20 | 8.831 | 9.251 | 96,008 | 0 | – | – | |
| Add nodes | 50,000 | 20 | 44.294 | 48.065 | 447,643 | 0 | – | – | |
| Remove nodes | 50,000 | 20 | 33.943 | 36.328 | 300,008 | 0 | – | – | |
| Add nodes, one name | 16,000 | 20 | 9.335 | 18.075 | 160,158 | 0 | – | – | |
| Remove nodes, one name | 16,000 | 20 | 7.837 | 11.668 | 96,008 | 0 | – | – | |
| Rigid bodies | 2,000 | 41 of 300 | 380.913 | 554.926 | 16,129 | 4,010,003 | 0 | – | of which draw_list 0.031 ms |
| Moving characters | 1,000 | 300 | 36.503 | 55.454 | 1,213,472 | 1,323,600 | 0 | – | of which draw_list 0.022 ms |
| Ray casts | 10,000 among 1,000 bodies | 25 of 300 | 592.768 | 731.771 | 10,007,062 | 10,499,500 | 0 | – | of which draw_list 0.018 ms |
| Sprites: step | 20,000 | 300 | 2.872 | 4.425 | 81,404 | 0 | 0 | – | |
| Sprites: draw_list | 20,000 | 300 | 1.378 | 1.791 | 20,201 | 0 | 20,000 | – | |
| Sprites: render | 20,000 | 300 | 1.598 | 2.574 | – | – | – | 200 | |
| Tile map: step | 1,000 x 1,000 | 300 | 0.023 | 0.052 | 26 | 0 | 0 | – | |
| Tile map: draw_list | 1,000 x 1,000 | 300 | 0.930 | 1.899 | 5 | 0 | 3,726 | – | |
| Tile map: render | 1,000 x 1,000 | 300 | 0.345 | 0.593 | – | – | – | 1 | |
| Characters on a tile map | 100 on 1,000 x 1,000 | 132 of 300 | 143.153 | 180.966 | 11,217 | 118,497,450 | 328 | – | of which draw_list 0.275 ms |

What stands out:

- 50,000 idle nodes are still walked five times per frame: four times to update the transforms, and
  once by the draw list. Everything else looks only at nodes it has work for: those of some kinds,
  in a group, or with a script. Outside a frame's normal work, the F3 overlay counts all nodes,
  `tree_order()` lists them, and a script that runs a step by itself makes that step walk the tree.
  The first time some kinds are asked for takes one walk.
- Adding and freeing take about the same time per node, however many siblings there are and whatever
  their names.
- Rigid bodies test every pair, twice: once to push them apart, and once more while looking for
  areas that something overlaps (this scene has none). The table shows them faster only because
  that run before was slow. In nine more short runs of each, taking turns, the medians were 297 to
  347 ms before and 310 to 394 ms now, on average 7% slower. The steps do the same work; the
  compiled code of the standard library that hashes each pair came out a little longer.
- Every ray cast and every `move_and_slide` still looks at every shape, and on a tile map at every
  merged rectangle of tiles.

Small scenes gained too, measured with a separate program: a frame of 10 mixed nodes went from 7.1
to 2.5 µs, one of 200 from 68 to 24 µs.

What this costs:

- `node_mut` notes which node may have changed. On scenes of up to 1,000 nodes the first call for a
  node in a frame takes 8 to 17 ns instead of 1.4 to 2.2, and later calls 5 to 10. The next search
  by kind or group then looks at each of those nodes again: 33 to 63 ns per node together with one
  `get_node`, instead of 4 to 5.
- An idle node takes about 510 bytes instead of 400.
- Freeing 50 siblings whose `exit_tree` asks for the parent's children takes 26 instead of 14 µs;
  with 200 it takes 69 to 82 instead of 56 µs, and with 2,000 it is faster than before.
- Now and then a node is added where no room is left in the order, and all nodes get new places:
  0.7 ms with 50,000 nodes.
- Adding a node walks down to the last node below its parent. In a chain of thousands of nodes, one
  inside the other, adding a child to each from the top down takes 2 to 3 times as long as before
  (5.6 instead of 2.0 s for 16,000).
- Moving nodes out of a parent one by one, neither first nor last, still searches its children, and
  freeing some children goes through that parent's list once per frame.

### Before

Every system walked the whole tree, 48 times per frame in all, and each new name was compared with
those of all siblings.

| Scenario | Size | Frames | Median ms | p99 ms | Nodes visited | Pairs tested | Draw items | Draw calls | Notes |
|---|---|--:|--:|--:|--:|--:|--:|--:|---|
| Idle nodes | 50,000 | 300 | 62.350 | 83.242 | 2,424,048 | 0 | 0 | – | of which draw_list 5.979 ms |
| Moving nodes | 10,000 | 300 | 7.846 | 10.613 | 484,848 | 0 | 0 | – | of which draw_list 0.743 ms |
| Add nodes | 16,000 | 20 | 712.341 | 852.625 | 128,696,086 | 0 | – | – | |
| Remove nodes | 16,000 | 20 | 55.115 | 64.961 | 128,264,086 | 0 | – | – | |
| Add nodes | 50,000 | 1 of 20 | 13205.965 | 13205.965 | 1,252,175,086 | 0 | – | – | |
| Remove nodes | 50,000 | 1 of 20 | 429.495 | 429.495 | 1,250,825,086 | 0 | – | – | |
| Add nodes, one name | 16,000 | 0 of 20 | – | – | – | – | – | – | stopped after 20.1 s with 3,520 of 16,000 nodes added |
| Remove nodes, one name | 16,000 | 0 of 20 | – | – | – | – | – | – | nothing to remove |
| Rigid bodies | 2,000 | 28 of 300 | 543.525 | 579.346 | 99,176 | 4,010,003 | 0 | – | of which draw_list 0.112 ms |
| Moving characters | 1,000 | 300 | 43.394 | 56.648 | 1,273,272 | 1,323,600 | 0 | – | of which draw_list 0.059 ms |
| Ray casts | 10,000 among 1,000 bodies | 15 of 300 | 959.438 | 1073.944 | 10,168,576 | 10,499,500 | 0 | – | of which draw_list 0.062 ms |
| Sprites: step | 20,000 | 244 of 300 | 25.289 | 34.232 | 868,643 | 0 | 0 | – | |
| Sprites: draw_list | 20,000 | 244 of 300 | 3.318 | 4.890 | 101,005 | 0 | 20,000 | – | |
| Sprites: render | 20,000 | 244 of 300 | 1.604 | 2.607 | – | – | – | 200 | |
| Tile map: step | 1,000 x 1,000 | 300 | 0.026 | 0.061 | 129 | 0 | 0 | – | |
| Tile map: draw_list | 1,000 x 1,000 | 300 | 1.096 | 2.232 | 15 | 0 | 3,726 | – | |
| Tile map: render | 1,000 x 1,000 | 300 | 0.401 | 0.731 | – | – | – | 1 | |
| Characters on a tile map | 100 on 1,000 x 1,000 | 122 of 300 | 147.833 | 206.888 | 15,344 | 118,497,450 | 328 | – | of which draw_list 0.270 ms |
