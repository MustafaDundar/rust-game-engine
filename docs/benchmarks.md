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
  to date, to find a child by its name, and to add, move or free a node.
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
> these numbers to compare RGE with itself, not with other engines or machines. The two programs took
> turns, five full runs each; the tables show the median of the five. The container is shared, so the
> medians of single runs differ: most by up to 60%, but some by 80 to 170% (adding and removing with
> one name, moving nodes and characters, ray casts, the tile map). The counters were the same every
> time, except that rigid bodies are counted over as many frames as were measured.

```text
RGE 0.1.0, release build, full run, at most 20 s per scenario
CPU: Intel(R) Xeon(R) Processor @ 2.10GHz, 4 threads, linux
Graphics: llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, software)
```

### Now

Transforms are computed for nodes that changed, and for those below them. Asking for the global
transform of any other node returns the stored one.

| Scenario | Size | Frames | Median ms | p99 ms | Nodes visited | Transforms updated | Pairs tested | Draw items | Draw calls | Notes |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|---|
| Idle nodes | 50,000 | 300 | 0.976 | 1.149 | 50,501 | 0 | 0 | 0 | – | of which draw_list 0.968 ms |
| Moving nodes | 10,000 | 300 | 1.074 | 1.224 | 60,101 | 10,000 | 0 | 0 | – | of which draw_list 0.173 ms |
| Add nodes | 16,000 | 20 | 4.693 | 7.188 | 95,335 | 16,000 | 0 | – | – | |
| Remove nodes | 16,000 | 20 | 4.061 | 5.002 | 48,000 | 0 | 0 | – | – | |
| Add nodes | 50,000 | 20 | 22.010 | 27.314 | 297,635 | 50,000 | 0 | – | – | |
| Remove nodes | 50,000 | 20 | 15.422 | 21.554 | 150,000 | 0 | 0 | – | – | |
| Add nodes, one name | 16,000 | 20 | 5.875 | 8.786 | 112,150 | 16,000 | 0 | – | – | |
| Remove nodes, one name | 16,000 | 20 | 4.743 | 6.707 | 48,000 | 0 | 0 | – | – | |
| Rigid bodies | 2,000 | 43 of 300 | 374.170 | 512.899 | 12,032 | 1,999 | 4,010,003 | 0 | – | of which draw_list 0.060 ms |
| Moving characters | 1,000 | 300 | 27.274 | 41.879 | 1,209,616 | 1,000 | 1,323,600 | 0 | – | of which draw_list 0.045 ms |
| Ray casts | 10,000 among 1,000 bodies | 29 of 300 | 460.522 | 928.115 | 10,003,014 | 0 | 10,499,500 | 0 | – | of which draw_list 0.052 ms |
| Sprites: step | 20,000 | 300 | 1.136 | 1.996 | 21,000 | 20,200 | 0 | 0 | – | |
| Sprites: draw_list | 20,000 | 300 | 1.523 | 2.791 | 20,201 | 0 | 0 | 20,000 | – | |
| Sprites: render | 20,000 | 300 | 1.523 | 2.800 | – | – | – | – | 200 | |
| Tile map: step | 1,000 x 1,000 | 300 | 0.023 | 0.043 | 17 | 1 | 0 | 0 | – | |
| Tile map: draw_list | 1,000 x 1,000 | 300 | 0.982 | 2.244 | 5 | 0 | 0 | 3,726 | – | |
| Tile map: render | 1,000 x 1,000 | 300 | 0.360 | 0.683 | – | – | – | – | 1 | |
| Characters on a tile map | 100 on 1,000 x 1,000 | 135 of 300 | 141.073 | 241.662 | 10,905 | 100 | 118,497,450 | 328 | – | of which draw_list 0.293 ms |

What stands out:

- The steps do nothing for idle nodes. With 50,000 of them they take about 1 µs instead of 3.9 ms.
  What is left of that frame is the draw list, which still walks all nodes. Outside a frame's normal
  work, the F3 overlay counts all nodes, `tree_order()` lists them, and a script that runs a step by
  itself makes that step walk the tree. The first time some kinds are asked for takes one walk.
- When the window, the content scale or the safe area changes, the next update computes all
  transforms.
- Physics no longer computes where the bodies are for each question: ray casts take a quarter less
  time. They and every `move_and_slide` still look at every shape, and on a tile map at every merged
  rectangle of tiles, and rigid bodies test every pair, twice: once to push them apart, and once
  more while looking for areas that something overlaps (this scene has none).
- The draw list of the sprites takes 15% longer, though it runs the same instructions. The steps
  used to walk all nodes just before it, so that it found them in the processor's cache; after a
  frame was rendered, it now fetches them itself. A second draw list right after the first takes the
  same time as before, and step and draw list together take 2.7 instead of 4.2 ms.
- Adding and freeing take about the same time per node, however many siblings there are and whatever
  their names.

Cases that are not in the table, measured with a separate program, also taking turns:

| Case | Before | Now |
|---|--:|--:|
| A frame of 10 mixed nodes | 2.9 µs | 2.5 µs |
| of 50 | 9.2 µs | 7.7 µs |
| of 200 | 36 µs | 31 µs |
| of 500 | 111 µs | 101 µs |
| Steps, 10,000 nodes that move in both `physics_process` and `process` | 1.68 ms | 1.40 ms |
| Steps, 10,000 nodes moved by one script, in shuffled order | 1.25 ms | 0.91 ms |
| Steps, the top of a chain of 2,000 nodes moves | 105 µs | 33 µs |
| 50,000 nodes that all change before each of the four updates: changing and updating them | 7.6 ms | 7.5 ms |
| of which the updates | 3.7 ms | 4.4 ms |

What this costs:

- An update that has to compute every node takes 13 to 24% longer than before, because it also
  compares and remembers what the transforms were computed from. Together with the changes, which
  got quicker, it takes the same time.
- A node takes 32 bytes more: 566 instead of 534, with everything that is kept for it.
- `node_mut` notes which node may have changed, now for the transforms too. The first call for a
  node in a frame takes 5 to 7 ns and later calls about 3.7, as before, since all notes are now in
  one place. The next search by kind or group looks at each of those nodes again, and so does the
  next update.
- A node that is added below one that changed in the same frame is placed twice: at once, where its
  parent was, and by the next update.
- Now and then a node is added where no room is left in the order, and all nodes get new places: 0.7
  ms with 50,000 nodes.
- Adding a node walks down to the last node below its parent, and up to the root. In a chain of
  thousands of nodes, one inside the other, adding a child to each from the top down takes 5.4 to
  5.8 s for 16,000 (5.3 before).
- Moving nodes out of a parent one by one, neither first nor last, still searches its children, and
  freeing some children goes through that parent's list once per frame.

### Before

The order of the nodes was kept already, and so were lists of the nodes of each kind, in each group
and with scripts. All global transforms were computed four times per frame, and again up to the root
for each question. (Before that, every system walked the whole tree, 48 times per frame in all, and
each new name was compared with those of all siblings: 50,000 idle nodes took 62 ms, and adding as
many took 13 s.)

| Scenario | Size | Frames | Median ms | p99 ms | Nodes visited | Transforms updated | Pairs tested | Draw items | Draw calls | Notes |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|---|
| Idle nodes | 50,000 | 300 | 4.897 | 7.505 | 252,505 | 202,004 | 0 | 0 | – | of which draw_list 0.964 ms |
| Moving nodes | 10,000 | 300 | 1.544 | 2.171 | 80,505 | 40,404 | 0 | 0 | – | of which draw_list 0.157 ms |
| Add nodes | 16,000 | 20 | 6.223 | 8.983 | 143,343 | 80,008 | 0 | – | – | |
| Remove nodes | 16,000 | 20 | 5.006 | 6.450 | 96,008 | 48,008 | 0 | – | – | |
| Add nodes | 50,000 | 20 | 26.315 | 34.897 | 447,643 | 250,008 | 0 | – | – | |
| Remove nodes | 50,000 | 20 | 18.246 | 22.416 | 300,008 | 150,008 | 0 | – | – | |
| Add nodes, one name | 16,000 | 20 | 8.361 | 10.830 | 160,158 | 80,008 | 0 | – | – | |
| Remove nodes, one name | 16,000 | 20 | 6.806 | 8.411 | 96,008 | 48,008 | 0 | – | – | |
| Rigid bodies | 2,000 | 30 of 300 | 392.658 | 873.859 | 16,129 | 8,096 | 4,010,003 | 0 | – | of which draw_list 0.032 ms |
| Moving characters | 1,000 | 300 | 34.223 | 59.917 | 1,213,472 | 5,856 | 1,323,600 | 0 | – | of which draw_list 0.024 ms |
| Ray casts | 10,000 among 1,000 bodies | 22 of 300 | 619.219 | 903.241 | 10,007,062 | 4,048 | 10,499,500 | 0 | – | of which draw_list 0.022 ms |
| Sprites: step | 20,000 | 300 | 2.864 | 5.696 | 81,404 | 80,804 | 0 | 0 | – | |
| Sprites: draw_list | 20,000 | 300 | 1.322 | 2.608 | 20,201 | 0 | 0 | 20,000 | – | |
| Sprites: render | 20,000 | 300 | 1.577 | 3.166 | – | – | – | – | 200 | |
| Tile map: step | 1,000 x 1,000 | 300 | 0.026 | 0.056 | 26 | 12 | 0 | 0 | – | |
| Tile map: draw_list | 1,000 x 1,000 | 300 | 1.009 | 2.261 | 5 | 0 | 0 | 3,726 | – | |
| Tile map: render | 1,000 x 1,000 | 300 | 0.363 | 0.672 | – | – | – | – | 1 | |
| Characters on a tile map | 100 on 1,000 x 1,000 | 125 of 300 | 140.251 | 225.853 | 11,217 | 512 | 118,497,450 | 328 | – | of which draw_list 0.254 ms |
