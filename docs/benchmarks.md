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

- Nodes visited: nodes looked at while walking down the tree (each system that walks it counts
  every node once), and siblings looked at when adding or removing.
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

## Baseline

RGE before the speedups that this benchmark was made for.

> **Measured in a 4-core cloud container without a GPU.** `render` drew with a software driver. Use
> these numbers to compare RGE with itself, not with other engines or machines. A second run right
> after this one gave medians up to 12% away; runs while the container was busy with other work were
> up to 65% slower (the sprites' `step`). The counters were the same every time.

```text
RGE 0.1.0, release build, full run, at most 20 s per scenario
CPU: Intel(R) Xeon(R) Processor @ 2.10GHz, 4 threads, linux
Graphics: llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, software)
```

| Scenario | Size | Frames | Median ms | p99 ms | Nodes visited | Pairs tested | Draw items | Draw calls | Notes |
|---|---|--:|--:|--:|--:|--:|--:|--:|---|
| Idle nodes | 50,000 | 300 | 58.545 | 68.228 | 2,272,545 | 0 | 0 | – | of which draw_list 6.054 ms |
| Moving nodes | 10,000 | 300 | 9.363 | 10.780 | 454,545 | 0 | 0 | – | of which draw_list 0.952 ms |
| Add nodes | 16,000 | 20 | 776.495 | 867.320 | 128,648,080 | 0 | – | – | |
| Remove nodes | 16,000 | 20 | 58.503 | 65.290 | 128,264,080 | 0 | – | – | |
| Add nodes | 50,000 | 1 of 20 | 11152.458 | 11152.458 | 1,252,025,080 | 0 | – | – | |
| Remove nodes | 50,000 | 1 of 20 | 513.416 | 513.416 | 1,250,825,080 | 0 | – | – | |
| Add nodes, one name | 16,000 | 0 of 20 | – | – | – | – | – | – | stopped after 20.5 s with 3,904 of 16,000 nodes added |
| Remove nodes, one name | 16,000 | 0 of 20 | – | – | – | – | – | – | nothing to remove |
| Rigid bodies | 2,000 | 37 of 300 | 435.220 | 488.475 | 93,104 | 4,010,003 | 0 | – | of which draw_list 0.076 ms |
| Moving characters | 1,000 | 300 | 39.388 | 43.675 | 1,269,630 | 1,323,600 | 0 | – | of which draw_list 0.052 ms |
| Ray casts | 10,000 among 1,000 bodies | 19 of 300 | 696.528 | 713.093 | 10,165,540 | 10,499,500 | 0 | – | of which draw_list 0.046 ms |
| Sprites: step | 20,000 | 278 of 300 | 22.933 | 31.808 | 808,040 | 0 | 0 | – | |
| Sprites: draw_list | 20,000 | 278 of 300 | 3.341 | 4.386 | 101,005 | 0 | 20,000 | – | |
| Sprites: render | 20,000 | 278 of 300 | 1.740 | 2.330 | – | – | – | 200 | |
| Tile map: step | 1,000 x 1,000 | 300 | 0.032 | 0.062 | 120 | 0 | 0 | – | |
| Tile map: draw_list | 1,000 x 1,000 | 300 | 1.231 | 2.480 | 15 | 0 | 3,726 | – | |
| Tile map: render | 1,000 x 1,000 | 300 | 0.408 | 0.628 | – | – | – | 1 | |
| Characters on a tile map | 100 on 1,000 x 1,000 | 100 of 300 | 182.874 | 198.195 | 15,035 | 118,497,450 | 328 | – | of which draw_list 0.306 ms |

What stands out:

- Adding nodes compares each name with those of all siblings, so 50,000 children take 11 seconds.
  With one name for all it is worse: after 20 seconds, 3,904 of 16,000 were added.
- Rigid bodies test every pair, twice: once to push them apart, and once more while looking for
  areas that something overlaps (this scene has none).
- Every ray cast and every `move_and_slide` walks the whole tree and looks at every shape, and
  on a tile map at every merged rectangle of tiles.
- 50,000 idle nodes are walked 45 times per frame, once by each system that looks for its nodes.
