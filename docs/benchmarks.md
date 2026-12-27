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
- Transforms updated: global transforms computed and stored, in 2D and 3D.
- Pairs tested: pairs of shapes compared to find collisions, touching or not. Pairs that were left out
  because the boxes around them are apart do not count, nor do pairs of rigid bodies that both sleep;
  `Counters::boxes_tested`, which is not in the table, tells how many boxes were looked at for that.
- Draw items: 2D items in the draw list, such as sprites and tiles. For meshes, the Notes column tells
  how many were drawn in the last frame.
- Draw calls: calls to the graphics driver, in the last frame.

They come from `SceneTree::counters()`, `Renderer::draw_calls()` and `Renderer::meshes_drawn()`, which also work in tests. Unlike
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
| Idle 3D nodes | the idle nodes, as `Node3D`s |
| Moving 3D nodes | the moving nodes, as `Node3D`s |
| 3D nodes under one moving parent | `Node3D`s that do nothing, all below one that a script moves |
| 3D meshes | a field of boxes with one mesh and 4 materials, all on screen; nothing moves |
| 3D meshes, camera turns | the same field around a camera that turns by one degree per frame |
| Moving 3D meshes | the resting camera, but each box moves itself in `process` |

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
> medians of single runs differ, by up to 30%. The counters were the same every time, except that they
> are averages over as many frames as were measured.

```text
RGE 0.1.0, release build, full run, at most 20 s per scenario
CPU: Intel(R) Xeon(R) Processor @ 2.10GHz, 4 threads, linux
Graphics: llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, software)
```

### Many meshes

The same surface of the same mesh, with the same material, takes one draw call for all nodes that show it, and
another for those that are mirrored. Meshes that the camera does not see are left out, and where nothing changed,
nothing is sorted or sent again. "Before" is the first version that drew meshes, with one draw call for each. The
median ms of five full runs of each, taking turns:

| Scenario | Size | Before | Now | Draw calls before | Now | Meshes drawn before | Now |
|---|---|--:|--:|--:|--:|--:|--:|
| 3D meshes: step | 10,000 | 0.024 | 0.022 | – | – | – | – |
| 3D meshes: draw_list | 10,000 | 0.859 | 0.753 | – | – | – | – |
| 3D meshes: render | 10,000 | 1.571 | 0.206 | 10,000 | 4 | 10,000 | 10,000 |
| 3D meshes, camera turns: step | 10,000 | 0.024 | 0.020 | – | – | – | – |
| 3D meshes, camera turns: draw_list | 10,000 | 0.849 | 0.702 | – | – | – | – |
| 3D meshes, camera turns: render | 10,000 | 1.539 | 0.399 | 10,000 | 4 | 10,000 | 2,905 |
| Moving 3D meshes: step | 10,000 | 1.236 | 1.242 | – | – | – | – |
| Moving 3D meshes: draw_list | 10,000 | 0.585 | 0.453 | – | – | – | – |
| Moving 3D meshes: render | 10,000 | 1.456 | 0.562 | 10,000 | 4 | 10,000 | 10,000 |

What stands out:

- `render` takes a quarter to an eighth of the time where meshes rest, and two fifths where all of them move.
- The draw list does the same work in both versions. It is quicker here probably because the driver,
  which draws on the same four processor cores, has less to do beside it.
- The draw list walks over all nodes in each frame, also where none changed. That is the largest part now.
- With a real GPU the time that it needs is not in these rows. Fewer draw calls help there too, and so does
  leaving out what is not seen, but this machine cannot measure it.

2D does the same work as before, with the same counters. The rows that are drawn, and the plain nodes, once
more, since they differ by less than the runs do: the median ms of 14 short runs of each, taking turns.

| Scenario | Size | Before | Now |
|---|---|--:|--:|
| Idle nodes | 50,000 | 0.885 | 0.889 |
| Moving nodes | 10,000 | 1.109 | 1.113 |
| Tile map: step | 1,000 x 1,000 | 0.017 | 0.018 |
| Tile map: draw_list | 1,000 x 1,000 | 0.603 | 0.607 |
| Tile map: render | 1,000 x 1,000 | 0.278 | 0.280 |
| Characters on a tile map | 100 on 1,000 x 1,000 | 0.226 | 0.228 |
| Sprites: step | 20,000 | 1.119 | 1.117 |
| Sprites: draw_list | 20,000 | 1.377 | 1.274 |
| Sprites: render | 20,000 | 1.409 | 1.401 |

Mipmaps are made once for each texture that a 3D material shows, and again after it changed. They take a
third more graphics memory. Textures that are only used in 2D have none. For one of 512 x 512 pixels that is
replaced in each frame, `render` takes 5.1 ms here instead of 0.3 with `TextureFilter3D::Linear`, which has no
mipmaps (100 boxes, median of 60 frames). The driver of this machine draws on the processor, so a graphics card
will differ.

### Smooth edges and bright light

3D is drawn into a target that keeps light brighter than white, with four samples for each pixel, and one
triangle more turns that light into colors. "Before" had neither. The median ms of five full runs of each,
taking turns, with 10,000 meshes and the same 4 draw calls:

| Scenario | Before | Now, `Msaa::Disabled` | Now, `Msaa::X4` |
|---|--:|--:|--:|
| 3D meshes: step | 0.024 | 0.025 | 0.026 |
| 3D meshes: draw_list | 0.845 | 0.837 | 0.771 |
| 3D meshes: render | 0.223 | 0.251 | 0.257 |
| 3D meshes, camera turns: step | 0.019 | 0.022 | 0.030 |
| 3D meshes, camera turns: draw_list | 0.755 | 0.771 | 0.795 |
| 3D meshes, camera turns: render | 0.445 | 0.481 | 0.545 |
| Moving 3D meshes: step | 1.432 | 1.443 | 1.556 |
| Moving 3D meshes: draw_list | 0.519 | 0.515 | 0.530 |
| Moving 3D meshes: render | 0.635 | 0.653 | 0.661 |

- `render` has one more draw call to record, and one more target to keep track of: about 0.03 ms.
- The rest is probably the driver. It draws on the same four processor cores, and has four times as many samples
  to look after while the next frame is prepared: `step` does the same work as before and takes longer too.
- These rows are the time to hand a frame over. The software driver llvmpipe, which draws on the processor, needs
  much longer for the whole frame, until the picture can be read: 33 ms before, 38 ms with `Msaa::Disabled` and
  71 ms with `Msaa::X4` (100 spheres at 1280 x 720, median of five runs). So where there is no graphics card, as in
  many virtual machines, turn MSAA off.
- What MSAA costs a graphics card is not known: this machine has none. On phones it is what matters: press M in
  the example `meshes_3d`.

Graphics memory for the targets of 3D, by the way in which it is drawn:

| Way | Bytes for each pixel | At 1920 x 1080 |
|---|--:|--:|
| Float target, 4 samples | 56 | 116 MB |
| No float target, 4 samples | 32 | 66 MB |
| Float target, 1 sample | 12 | 25 MB |
| No float target, 1 sample (as before) | 4 | 8 MB |

A picture of another size, such as one made by `draw_scene`, has targets of its own. A tree without a 3D camera
has none of them. 2D takes as long as before, within what the runs differ. The median ms of five short runs of
each, taking turns:

| Scenario | Size | Before | Now |
|---|---|--:|--:|
| Idle nodes | 50,000 | 0.999 | 0.876 |
| Moving nodes | 10,000 | 1.081 | 1.035 |
| Tile map: step | 1,000 x 1,000 | 0.020 | 0.019 |
| Tile map: draw_list | 1,000 x 1,000 | 0.819 | 0.725 |
| Tile map: render | 1,000 x 1,000 | 0.324 | 0.309 |
| Characters on a tile map | 100 on 1,000 x 1,000 | 0.225 | 0.221 |
| Sprites: step | 20,000 | 1.155 | 1.162 |
| Sprites: draw_list | 20,000 | 1.345 | 1.574 |
| Sprites: render | 20,000 | 1.479 | 1.469 |

### With 3D nodes

This was measured when there were `Node3D` and `Camera3D`, but nothing 3D was drawn. The
transforms of 3D nodes are in a table of their own, and only nodes that moved, and those below them, are
looked at. This table shows the median of seven runs.

| Scenario | Size | Frames | Median ms | p99 ms | Nodes visited | Transforms updated | Pairs tested | Draw items | Draw calls | Notes |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|---|
| Idle nodes | 50,000 | 300 | 0.969 | 1.064 | 50,501 | 0 | 0 | 0 | – | of which draw_list 0.962 ms |
| Moving nodes | 10,000 | 300 | 0.950 | 1.178 | 60,101 | 10,000 | 0 | 0 | – | of which draw_list 0.161 ms |
| Add nodes | 16,000 | 20 | 4.973 | 6.864 | 95,335 | 16,000 | 0 | – | – | |
| Remove nodes | 16,000 | 20 | 4.249 | 4.674 | 48,000 | 0 | 0 | – | – | |
| Add nodes | 50,000 | 20 | 17.016 | 23.850 | 297,635 | 50,000 | 0 | – | – | |
| Remove nodes | 50,000 | 20 | 14.095 | 16.320 | 150,000 | 0 | 0 | – | – | |
| Add nodes, one name | 16,000 | 20 | 6.931 | 8.148 | 112,150 | 16,000 | 0 | – | – | |
| Remove nodes, one name | 16,000 | 20 | 5.709 | 5.929 | 48,000 | 0 | 0 | – | – | |
| Rigid bodies | 2,000 | 300 | 5.591 | 7.049 | 11,900 | 1,873 | 4,332 | 0 | – | of which draw_list 0.029 ms |
| Moving characters | 1,000 | 300 | 1.207 | 1.434 | 9,415 | 1,000 | 3,852 | 0 | – | of which draw_list 0.015 ms |
| Ray casts | 10,000 among 1,000 bodies | 300 | 5.821 | 6.038 | 2,014 | 0 | 32,653 | 0 | – | of which draw_list 0.013 ms |
| Sprites: step | 20,000 | 300 | 1.033 | 1.259 | 21,000 | 20,200 | 0 | 0 | – | |
| Sprites: draw_list | 20,000 | 300 | 1.202 | 1.480 | 20,201 | 0 | 0 | 20,000 | – | |
| Sprites: render | 20,000 | 300 | 1.347 | 1.595 | – | – | – | – | 200 | |
| Tile map: step | 1,000 x 1,000 | 300 | 0.015 | 0.030 | 17 | 1 | 0 | 0 | – | |
| Tile map: draw_list | 1,000 x 1,000 | 300 | 0.536 | 0.662 | 5 | 0 | 0 | 3,726 | – | |
| Tile map: render | 1,000 x 1,000 | 300 | 0.277 | 0.354 | – | – | – | – | 1 | |
| Characters on a tile map | 100 on 1,000 x 1,000 | 300 | 0.221 | 0.258 | 1,005 | 100 | 321 | 328 | – | of which draw_list 0.079 ms |
| Idle 3D nodes | 50,000 | 300 | 0.959 | 1.053 | 50,501 | 0 | 0 | 0 | – | of which draw_list 0.952 ms |
| Moving 3D nodes | 10,000 | 300 | 0.873 | 0.995 | 50,201 | 10,000 | 0 | 0 | – | of which draw_list 0.160 ms |
| 3D nodes under one moving parent | 10,000 | 300 | 0.364 | 0.430 | 20,006 | 10,001 | 0 | 0 | – | of which draw_list 0.157 ms |

What stands out:

- 3D nodes that rest cost nothing in a step. The draw list still walks over them, as over idle 2D nodes.
- 10,000 3D nodes that move themselves take as long as 2D ones, with a matrix twice as large.
- It does not matter how deep they are: 10,000 that change below a chain of 1,000 nodes take 0.4 to 0.5
  ms, as below one of 10. Each node above them is looked at once in an update.

The scenes in 2D do the same work as before, with the same counters. The median ms of seven full runs of
each, taking turns:

| Scenario | Size | Before 3D nodes | With them |
|---|---|--:|--:|
| Idle nodes | 50,000 | 0.961 | 0.969 |
| Moving nodes | 10,000 | 1.111 | 0.950 |
| Add nodes | 16,000 | 5.419 | 4.973 |
| Remove nodes | 16,000 | 4.651 | 4.249 |
| Add nodes | 50,000 | 18.286 | 17.016 |
| Remove nodes | 50,000 | 15.326 | 14.095 |
| Add nodes, one name | 16,000 | 6.940 | 6.931 |
| Remove nodes, one name | 16,000 | 5.701 | 5.709 |
| Rigid bodies | 2,000 | 5.761 | 5.591 |
| Moving characters | 1,000 | 1.249 | 1.207 |
| Ray casts | 10,000 among 1,000 bodies | 5.956 | 5.821 |
| Sprites: step | 20,000 | 1.004 | 1.033 |
| Sprites: draw_list | 20,000 | 1.206 | 1.202 |
| Sprites: render | 20,000 | 1.347 | 1.347 |
| Tile map: step | 1,000 x 1,000 | 0.015 | 0.015 |
| Tile map: draw_list | 1,000 x 1,000 | 0.527 | 0.536 |
| Tile map: render | 1,000 x 1,000 | 0.275 | 0.277 |
| Characters on a tile map | 100 on 1,000 x 1,000 | 0.218 | 0.221 |

These differences are smaller than those between single runs of the same program. The step of the sprites
was 8% slower at first, in each of 15 runs: code that only nodes with a new kind need was built into the
loop that places all nodes. It is kept out of it now.

Not in the table: a step with 10,000 tweens of `position:x` in 2D takes 0.75 instead of 0.71 ms, the
medians of 60 pairs of runs. The value of a tween has room for a rotation now.

Memory for each node, everything that is kept for it included, after three frames:

| Tree | 65,449 nodes | 66,661 nodes |
|---|--:|--:|
| 2D nodes only, before | 506 bytes | 924 bytes |
| 2D nodes only | 506 bytes | 924 bytes |
| every other node 3D | 642 bytes | 1,062 bytes |
| 3D nodes only | 642 bytes | 1,191 bytes |

It depends on how full the lists are, which double when they grow. The table takes 128 bytes for each
place in it, used or not, and 4 for each node of the tree as soon as one was 3D.

### Boxes around shapes: after

Every body, area and character, and each convex piece of a collision polygon, has a box around it, and
the boxes are kept in blocks of 8, blocks of blocks, and so on. Rigid bodies, areas, `move_and_slide`,
ray casts and point queries compare shapes only where the boxes touch. A tile map has such blocks over
its own rectangles. The results are the same as before, to the last bit.

| Scenario | Size | Frames | Median ms | p99 ms | Nodes visited | Transforms updated | Pairs tested | Draw items | Draw calls | Notes |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|---|
| Idle nodes | 50,000 | 300 | 0.948 | 1.042 | 50,501 | 0 | 0 | 0 | – | of which draw_list 0.963 ms |
| Moving nodes | 10,000 | 300 | 1.114 | 1.229 | 60,101 | 10,000 | 0 | 0 | – | of which draw_list 0.178 ms |
| Add nodes | 16,000 | 20 | 5.214 | 6.817 | 95,335 | 16,000 | 0 | – | – | |
| Remove nodes | 16,000 | 20 | 4.309 | 4.712 | 48,000 | 0 | 0 | – | – | |
| Add nodes | 50,000 | 20 | 20.056 | 25.759 | 297,635 | 50,000 | 0 | – | – | |
| Remove nodes | 50,000 | 20 | 15.493 | 17.137 | 150,000 | 0 | 0 | – | – | |
| Add nodes, one name | 16,000 | 20 | 6.997 | 9.035 | 112,150 | 16,000 | 0 | – | – | |
| Remove nodes, one name | 16,000 | 20 | 5.765 | 6.032 | 48,000 | 0 | 0 | – | – | |
| Rigid bodies | 2,000 | 300 | 5.879 | 7.345 | 11,900 | 1,873 | 4,332 | 0 | – | of which draw_list 0.031 ms |
| Moving characters | 1,000 | 300 | 1.243 | 1.486 | 9,415 | 1,000 | 3,852 | 0 | – | of which draw_list 0.016 ms |
| Ray casts | 10,000 among 1,000 bodies | 300 | 5.996 | 6.251 | 2,014 | 0 | 32,653 | 0 | – | of which draw_list 0.013 ms |
| Sprites: step | 20,000 | 300 | 1.079 | 1.316 | 21,000 | 20,200 | 0 | 0 | – | |
| Sprites: draw_list | 20,000 | 300 | 1.268 | 1.649 | 20,201 | 0 | 0 | 20,000 | – | |
| Sprites: render | 20,000 | 300 | 1.396 | 1.727 | – | – | – | – | 200 | |
| Tile map: step | 1,000 x 1,000 | 300 | 0.015 | 0.029 | 17 | 1 | 0 | 0 | – | |
| Tile map: draw_list | 1,000 x 1,000 | 300 | 0.587 | 0.955 | 5 | 0 | 0 | 3,726 | – | |
| Tile map: render | 1,000 x 1,000 | 300 | 0.281 | 0.371 | – | – | – | – | 1 | |
| Characters on a tile map | 100 on 1,000 x 1,000 | 300 | 0.228 | 0.270 | 1,005 | 100 | 321 | 328 | – | of which draw_list 0.082 ms |

What stands out:

- Ray casts take 1/77 of the time, characters 1/22, characters on the tile map 1/610, and rigid bodies
  1/59. Before, only 49 frames of the rigid bodies fitted into the time. In the first 60 frames, while
  they still fall, one takes 2.9 ms now; later, in the pile, 5.9.
- The work no longer grows with what is far away. Four times as many characters or bodies in the same
  crowd, or a map with four times the area, do not make more pairs for each; a test holds the scenes to
  that.
- The solver of the rigid bodies did not change. With 10,000 of them in a pile a step takes 22 ms.
- The other rows do the same work as before. Their times differ by less than single runs do, except the
  step of the sprites: each of the five runs was slower than each before, by 7% in the median. A node
  that changes is noted for the boxes too, whatever its kind.

Cases that are not in the table, measured with a separate program, also taking turns; 20 platforms and:

| Case | Before | Now |
|---|--:|--:|
| 1 rigid body, awake | 6.9 µs | 2.4 µs |
| 10 | 30 µs | 11 µs |
| 50 | 180 µs | 40 µs |
| 1 character | 4.6 µs | 1.6 µs |
| 10 | 35 µs | 7.8 µs |
| 50 | 365 µs | 44 µs |
| 1 character, and 10,000 sprites that move | 0.60 ms | 0.82 ms |
| 1 character, and 10,000 sprites that move, with a child each | 1.24 ms | 1.69 ms |

Without the platforms:

| Case | Before | Now |
|---|--:|--:|
| 1,000 moving areas and 200 bodies | 2.0 ms | 0.37 ms |
| 2,000 sleeping rigid bodies in a pile | 4.5 ms | 0.84 ms |
| 1,000 sleeping rigid bodies, and 1,000 turned bodies with a collision polygon each | 6.1 ms | 0.31 ms |
| 100 times: move the parent of 1,000 bodies, cast a ray | 6.8 ms | 7.5 ms |
| 3 characters, and 10,000 moving areas that do not monitor | 0.81 ms | 1.35 ms |
| 100 areas on top of 300 bodies, all touching | 4.4 ms | 5.6 ms |
| 100 areas at one place | 0.50 ms | 0.71 ms |
| 300 areas at one place | 5.9 ms | 7.7 ms |
| 1,000 characters that start within 10 px, first frame | 146 ms | 242 ms |
| slowest later step of these | 160 ms | 110 ms |

1,000 rays among 1,000 bodies took 45 ms before, whatever their length. Now it matters:

| Length of each ray | Pairs tested | Now |
|---|--:|--:|
| 100 px | 1,005 | 0.37 ms |
| 1,000 px | 7,142 | 1.3 ms |
| 10,000 px | 25,269 | 2.2 ms |
| 1,000,000 px | 1,000,000 | 32 ms |

What this costs:

- The first question after a change looks at each node that changed since the last one, whether it can
  collide or not, and at all shapes below those that moved. The tables above show it for sprites and for
  areas such as coins, which slides did not look at before. A script that moves the parent of many bodies
  before each ray pays it for each ray. Moving first and then casting all rays costs that once.
- Boxes that moved far are looked at one by one, until that has cost as much as sorting all boxes anew.
- Where everything touches everything the boxes leave out nothing, and looking at them comes on top. Two
  areas that touch also find each other twice. A character in a heap asks for what is near again when it
  is pushed far, each time with twice the room.
- Shapes with an endless box are compared with everything, as before: polygons so thin or bent that
  rounding decides what they contain, or thinner than a thousandth of a pixel, and whatever lies more
  than 100 million pixels away or has a number that is none.
- Rounding makes long rays less exact, so they look at more on both sides: at 2 px for each 1,000 px of
  their length, all along. A ray of 1,000,000 px takes in a whole screen. A ray that is
  only as long as needed is quicker.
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

### Boxes around shapes: before

Transforms were stored already. Every ray and `move_and_slide` looked at every shape, and on a tile map
at every merged rectangle of tiles, and rigid bodies tested every pair, twice.

| Scenario | Size | Frames | Median ms | p99 ms | Nodes visited | Transforms updated | Pairs tested | Draw items | Draw calls | Notes |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|---|
| Idle nodes | 50,000 | 300 | 0.963 | 1.123 | 50,501 | 0 | 0 | 0 | – | of which draw_list 0.956 ms |
| Moving nodes | 10,000 | 300 | 1.042 | 1.148 | 60,101 | 10,000 | 0 | 0 | – | of which draw_list 0.181 ms |
| Add nodes | 16,000 | 20 | 5.177 | 7.230 | 95,335 | 16,000 | 0 | – | – | |
| Remove nodes | 16,000 | 20 | 4.515 | 4.966 | 48,000 | 0 | 0 | – | – | |
| Add nodes | 50,000 | 20 | 17.533 | 25.200 | 297,635 | 50,000 | 0 | – | – | |
| Remove nodes | 50,000 | 20 | 14.232 | 15.988 | 150,000 | 0 | 0 | – | – | |
| Add nodes, one name | 16,000 | 20 | 6.396 | 8.078 | 112,150 | 16,000 | 0 | – | – | |
| Remove nodes, one name | 16,000 | 20 | 5.314 | 5.430 | 48,000 | 0 | 0 | – | – | |
| Rigid bodies | 2,000 | 49 of 300 | 345.850 | 360.535 | 12,032 | 1,999 | 4,010,003 | 0 | – | of which draw_list 0.046 ms |
| Moving characters | 1,000 | 300 | 26.990 | 28.315 | 1,209,616 | 1,000 | 1,323,600 | 0 | – | of which draw_list 0.019 ms |
| Ray casts | 10,000 among 1,000 bodies | 34 of 300 | 463.682 | 482.061 | 10,003,014 | 0 | 10,499,500 | 0 | – | of which draw_list 0.022 ms |
| Sprites: step | 20,000 | 300 | 1.010 | 1.292 | 21,000 | 20,200 | 0 | 0 | – | |
| Sprites: draw_list | 20,000 | 300 | 1.274 | 1.863 | 20,201 | 0 | 0 | 20,000 | – | |
| Sprites: render | 20,000 | 300 | 1.400 | 1.748 | – | – | – | – | 200 | |
| Tile map: step | 1,000 x 1,000 | 300 | 0.015 | 0.030 | 17 | 1 | 0 | 0 | – | |
| Tile map: draw_list | 1,000 x 1,000 | 300 | 0.580 | 0.753 | 5 | 0 | 0 | 3,726 | – | |
| Tile map: render | 1,000 x 1,000 | 300 | 0.280 | 0.385 | – | – | – | – | 1 | |
| Characters on a tile map | 100 on 1,000 x 1,000 | 138 of 300 | 138.124 | 145.681 | 10,905 | 100 | 118,497,450 | 328 | – | of which draw_list 0.240 ms |
