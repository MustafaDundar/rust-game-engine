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

- Nodes visited: nodes looked at by each system, and those looked at to keep the lists of nodes and
  the boxes around shapes up to date, to find a child by its name, and to add, move or free a node.
- Transforms updated: global transforms computed and stored.
- Pairs tested: pairs of shapes compared to find collisions, touching or not. Pairs that were left out
  because the boxes around them are apart do not count; `Counters::boxes_tested`, which is not in the
  table, tells how many boxes were looked at for that.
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
> medians of single runs differ: by up to 14% for the sprites and everything that collides, and up to
> 73% for the others. The counters were the same every time, except that they are averages over as
> many frames as were measured.

```text
RGE 0.1.0, release build, full run, at most 20 s per scenario
CPU: Intel(R) Xeon(R) Processor @ 2.10GHz, 4 threads, linux
Graphics: llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, software)
```

### Now

Every body, area and character, and each convex piece of a collision polygon, has a box around it, and
the boxes are kept in blocks of 8, blocks of blocks, and so on. Rigid bodies, areas, `move_and_slide`,
ray casts and point queries compare shapes only where the boxes touch. A tile map has such blocks over
its own rectangles. The results are the same as before, to the last bit.

| Scenario | Size | Frames | Median ms | p99 ms | Nodes visited | Transforms updated | Pairs tested | Draw items | Draw calls | Notes |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|---|
| Idle nodes | 50,000 | 300 | 0.974 | 1.216 | 50,501 | 0 | 0 | 0 | – | of which draw_list 0.973 ms |
| Moving nodes | 10,000 | 300 | 1.016 | 1.263 | 60,101 | 10,000 | 0 | 0 | – | of which draw_list 0.175 ms |
| Add nodes | 16,000 | 20 | 5.384 | 7.672 | 95,335 | 16,000 | 0 | – | – | |
| Remove nodes | 16,000 | 20 | 4.506 | 5.400 | 48,000 | 0 | 0 | – | – | |
| Add nodes | 50,000 | 20 | 23.708 | 28.848 | 297,635 | 50,000 | 0 | – | – | |
| Remove nodes | 50,000 | 20 | 16.247 | 18.309 | 150,000 | 0 | 0 | – | – | |
| Add nodes, one name | 16,000 | 20 | 6.928 | 9.658 | 112,150 | 16,000 | 0 | – | – | |
| Remove nodes, one name | 16,000 | 20 | 5.571 | 6.073 | 48,000 | 0 | 0 | – | – | |
| Rigid bodies | 2,000 | 300 | 6.013 | 7.722 | 11,900 | 1,873 | 5,489 | 0 | – | of which draw_list 0.030 ms |
| Moving characters | 1,000 | 300 | 1.255 | 1.625 | 9,415 | 1,000 | 3,852 | 0 | – | of which draw_list 0.016 ms |
| Ray casts | 10,000 among 1,000 bodies | 300 | 5.925 | 6.369 | 2,014 | 0 | 32,653 | 0 | – | of which draw_list 0.013 ms |
| Sprites: step | 20,000 | 300 | 1.162 | 1.562 | 21,000 | 20,200 | 0 | 0 | – | |
| Sprites: draw_list | 20,000 | 300 | 1.404 | 2.062 | 20,201 | 0 | 0 | 20,000 | – | |
| Sprites: render | 20,000 | 300 | 1.486 | 2.350 | – | – | – | – | 200 | |
| Tile map: step | 1,000 x 1,000 | 300 | 0.020 | 0.036 | 17 | 1 | 0 | 0 | – | |
| Tile map: draw_list | 1,000 x 1,000 | 300 | 0.901 | 1.884 | 5 | 0 | 0 | 3,726 | – | |
| Tile map: render | 1,000 x 1,000 | 300 | 0.337 | 0.529 | – | – | – | – | 1 | |
| Characters on a tile map | 100 on 1,000 x 1,000 | 300 | 0.224 | 0.275 | 1,005 | 100 | 321 | 328 | – | of which draw_list 0.084 ms |

What stands out:

- Ray casts take 1/79 of the time, characters 1/22, characters on the tile map 1/620, and rigid bodies
  1/60. Before, only 45 frames of the rigid bodies fitted into the time. In the first 60 frames, while
  they still fall, one takes 3.1 ms now; later, in the pile, 6.0.
- The work no longer grows with what is far away. Four times as many characters or bodies in the same
  crowd, or eight times as many elsewhere, do not make more pairs for each; a test holds the scenes to
  that.
- The solver of the rigid bodies did not change. With 10,000 of them in a pile a step takes 22 ms.
- The other rows do the same work as before. Their times differ by less than single runs do, except the
  step of the sprites: each of the five runs was slower than each before, by 5% in the median. A node
  that changes is noted for the boxes too, whatever its kind.

Cases that are not in the table, measured with a separate program, also taking turns; 20 platforms and:

| Case | Before | Now |
|---|--:|--:|
| 1 rigid body, awake | 6.9 µs | 2.4 µs |
| 10 | 30 µs | 11 µs |
| 50 | 183 µs | 42 µs |
| 1 character | 4.6 µs | 1.7 µs |
| 10 | 35 µs | 7.8 µs |
| 50 | 365 µs | 42 µs |
| 1 character, and 10,000 sprites that move | 0.66 ms | 0.82 ms |
| 1 character, and 10,000 sprites that move, with a child each | 1.32 ms | 1.69 ms |

Without the platforms:

| Case | Before | Now |
|---|--:|--:|
| 1,000 moving areas and 200 bodies | 1.9 ms | 0.34 ms |
| 2,000 sleeping rigid bodies in a pile | 4.5 ms | 0.89 ms |
| 100 areas on top of 300 bodies, all touching | 4.8 ms | 5.5 ms |
| 100 times: move the parent of 1,000 bodies, cast a ray | 6.9 ms | 17.4 ms |

What this costs:

- The first question after a change looks at each node that changed since the last one, whether it can
  collide or not, and at all shapes below those that moved. The table above shows it for sprites. It is
  most for a script that moves the parent of many bodies before each ray: with 1,000 of them a ray takes
  174 instead of 69 µs. Moving first and then casting all rays costs that once.
- Where everything touches everything the boxes leave out nothing, and looking at them comes on top.
- Shapes with an endless box are compared with everything, as before: polygons so thin or bent that
  rounding decides what they contain, and whatever lies more than 100 million pixels away or has a
  number that is none.
- A shape takes about 80 bytes more, a rectangle of a tile map 18. A changed cell still builds all
  rectangles of its map anew, and now their blocks.

What stored transforms and the kept order cost. This was measured when they came, before the boxes:

- An update that has to compute every node takes 5 to 18% longer than when all transforms were
  computed, and twice as long if they are all below each other: it also compares and remembers what
  the transforms were computed from, and sorts nodes with children. Together with the changes, which
  got quicker, the first takes no longer.
- Asking for the transform of a node takes longer than before while a change further up is not stored
  yet: it goes up to that change, and then computes everything as before.
- A node takes 32 to 63 bytes more, with everything that is kept for it. How much depends on how full
  the lists are, which double when they grow: 566 instead of 534 bytes with 65,449 nodes, but 979
  instead of 916 with 66,661.
- `node_mut` notes which node may have changed, now for the transforms too. The first call for a
  node in a frame takes 6 to 7 ns and later calls 3.6, as before within the noise. The next search by
  kind or group looks at each of those nodes again, and so does the next update.
- A node that is added below one that changed in the same frame is placed twice: at once, where its
  parent was, and by the next update. It also goes up the tree twice: below a chain of 1,000 nodes
  whose top moved, adding and freeing 100 nodes took 0.9 to 1.1 instead of 0.6 ms.
- Now and then a node is added where no room is left in the order, and all nodes get new places: 0.7
  ms with 50,000 nodes.
- Adding a node walks down to the last node below its parent, and up to the root. In a chain of
  thousands of nodes, one inside the other, adding a child to each from the top down takes 4.6 to
  6.3 s for 16,000 (4.3 to 5.9 before).
- Moving nodes out of a parent one by one, neither first nor last, still searches its children, and
  freeing some children goes through that parent's list once per frame.

### Before

Transforms were stored already. Every ray and `move_and_slide` looked at every shape, and on a tile map
at every merged rectangle of tiles, and rigid bodies tested every pair, twice.

| Scenario | Size | Frames | Median ms | p99 ms | Nodes visited | Transforms updated | Pairs tested | Draw items | Draw calls | Notes |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|---|
| Idle nodes | 50,000 | 300 | 0.933 | 1.110 | 50,501 | 0 | 0 | 0 | – | of which draw_list 0.850 ms |
| Moving nodes | 10,000 | 300 | 1.037 | 1.164 | 60,101 | 10,000 | 0 | 0 | – | of which draw_list 0.155 ms |
| Add nodes | 16,000 | 20 | 5.208 | 7.302 | 95,335 | 16,000 | 0 | – | – | |
| Remove nodes | 16,000 | 20 | 4.428 | 5.131 | 48,000 | 0 | 0 | – | – | |
| Add nodes | 50,000 | 20 | 22.762 | 25.944 | 297,635 | 50,000 | 0 | – | – | |
| Remove nodes | 50,000 | 20 | 15.785 | 17.426 | 150,000 | 0 | 0 | – | – | |
| Add nodes, one name | 16,000 | 20 | 6.732 | 9.396 | 112,150 | 16,000 | 0 | – | – | |
| Remove nodes, one name | 16,000 | 20 | 5.631 | 6.218 | 48,000 | 0 | 0 | – | – | |
| Rigid bodies | 2,000 | 45 of 300 | 358.672 | 426.188 | 12,032 | 1,999 | 4,010,003 | 0 | – | of which draw_list 0.050 ms |
| Moving characters | 1,000 | 300 | 27.616 | 30.543 | 1,209,616 | 1,000 | 1,323,600 | 0 | – | of which draw_list 0.020 ms |
| Ray casts | 10,000 among 1,000 bodies | 33 of 300 | 469.336 | 489.138 | 10,003,014 | 0 | 10,499,500 | 0 | – | of which draw_list 0.025 ms |
| Sprites: step | 20,000 | 300 | 1.107 | 1.659 | 21,000 | 20,200 | 0 | 0 | – | |
| Sprites: draw_list | 20,000 | 300 | 1.429 | 2.139 | 20,201 | 0 | 0 | 20,000 | – | |
| Sprites: render | 20,000 | 300 | 1.507 | 2.476 | – | – | – | – | 200 | |
| Tile map: step | 1,000 x 1,000 | 300 | 0.026 | 0.050 | 17 | 1 | 0 | 0 | – | |
| Tile map: draw_list | 1,000 x 1,000 | 300 | 1.040 | 2.080 | 5 | 0 | 0 | 3,726 | – | |
| Tile map: render | 1,000 x 1,000 | 300 | 0.369 | 0.608 | – | – | – | – | 1 | |
| Characters on a tile map | 100 on 1,000 x 1,000 | 136 of 300 | 139.401 | 221.345 | 10,905 | 100 | 118,497,450 | 328 | – | of which draw_list 0.266 ms |
