## Runs the scenes of crates/rge_bench in Godot and prints the same Markdown
## table. See README.md.
extends Node

const Scenes := preload("res://scenes.gd")

## Frames that run before measuring starts.
const WARM_UP := 10
const NOT_COUNTED := -1

var quick := false
## The most time to spend on the frames of one scenario, in microseconds.
var budget := 0
var only := ""

var rows: PackedStringArray = []
## The scenarios that `--only` left out.
var left_out: PackedStringArray = []
var draw_start := 0
## Time spent drawing since it was last set to 0; stays 0 without a window.
var draw_time := 0
var physics_steps := 0


func _ready() -> void:
	if not _parse(OS.get_cmdline_user_args()):
		get_tree().quit(2)
		return
	RenderingServer.frame_pre_draw.connect(_on_pre_draw)
	RenderingServer.frame_post_draw.connect(_on_post_draw)
	get_tree().physics_frame.connect(_on_physics_frame)
	_run()


func _parse(args: PackedStringArray) -> bool:
	var seconds := 0.0
	var i := 0
	while i < args.size():
		var value := args[i + 1] if i + 1 < args.size() else ""
		match args[i]:
			"--quick":
				quick = true
			"--budget" when value.is_valid_float():
				seconds = value.to_float()
				i += 1
			"--only" when not value.is_empty():
				only = value.to_lower()
				i += 1
			_:
				printerr("Options: --quick, --budget SECONDS, --only TEXT")
				return false
		i += 1
	if seconds <= 0.0:
		seconds = 3.0 if quick else 20.0
	budget = roundi(seconds * 1_000_000.0)
	return true


func _run() -> void:
	print("Godot %s, %s build, %s run, at most %s s per scenario" % [
		Engine.get_version_info()["string"],
		"DEBUG or editor" if OS.is_debug_build() else "release",
		"quick" if quick else "full",
		String.num(budget / 1_000_000.0),
	])
	print("CPU: %s, %d threads, %s" % [
		OS.get_processor_name(), OS.get_processor_count(), OS.get_name()])
	print("Graphics: %s (%s)" % [
		RenderingServer.get_video_adapter_name(),
		RenderingServer.get_current_rendering_method()])
	print("")

	await _scene("Idle nodes", "50,000", 300,
			func() -> Node: return Scenes.idle_nodes(50_000))
	await _scene("Moving nodes", "10,000", 300,
			func() -> Node: return Scenes.moving_nodes(10_000))
	await _add_and_remove(16_000, true)
	await _add_and_remove(50_000, true)
	await _add_and_remove(16_000, false)
	await _scene("Rigid bodies", "2,000", 300,
			func() -> Node: return Scenes.rigid_bodies(2_000))
	await _scene("Moving characters", "1,000", 300,
			func() -> Node: return Scenes.characters(1_000))
	await _scene("Ray casts", "10,000 among 1,000 bodies", 300,
			func() -> Node: return Scenes.ray_casts(10_000, 1_000))
	await _drawn_scene("Sprites", "20,000", 300,
			func() -> Node: return Scenes.sprites(20_000))
	await _drawn_scene("Tile map", "1,000 x 1,000", 300,
			func() -> Node: return Scenes.tile_map(1_000))
	await _scene("Characters on a tile map", "100 on 1,000 x 1,000", 300,
			func() -> Node: return Scenes.tile_map_characters(1_000, 100))
	await _scene("Idle 3D nodes", "50,000", 300,
			func() -> Node: return Scenes.idle_nodes_3d(50_000))
	await _scene("Moving 3D nodes", "10,000", 300,
			func() -> Node: return Scenes.moving_nodes_3d(10_000))
	await _scene("3D nodes under one moving parent", "10,000", 300,
			func() -> Node: return Scenes.moving_parent_3d(10_000))
	await _drawn_scene("3D meshes", "10,000", 300,
			func() -> Node: return Scenes.meshes_3d(10_000))
	await _drawn_scene("3D meshes, camera turns", "10,000", 300,
			func() -> Node: return Scenes.meshes_3d_around(10_000))
	await _drawn_scene("Moving 3D meshes", "10,000", 300,
			func() -> Node: return Scenes.moving_meshes_3d(10_000))

	if rows.is_empty():
		printerr("no scenario has \"%s\" in its name; there are:\n  %s" % [
			only, "\n  ".join(left_out)])
		get_tree().quit(2)
		return
	print("| Scenario | Size | Frames | Median ms | p99 ms | Nodes visited"
			+ " | Transforms updated | Pairs tested | Draw items | Draw calls | Notes |")
	print("|---|---|--:|--:|--:|--:|--:|--:|--:|--:|---|")
	for row in rows:
		print(row)
	get_tree().quit()


func _on_pre_draw() -> void:
	draw_start = Time.get_ticks_usec()


func _on_post_draw() -> void:
	draw_time += Time.get_ticks_usec() - draw_start


func _on_physics_frame() -> void:
	physics_steps += 1


## Whether to run this scenario, whose rows are called `names`; says so, since
## some take a while.
func _starts(scenario: String, names: PackedStringArray, size: String) -> bool:
	var runs := only.is_empty() or scenario.to_lower().contains(only)
	for row_name in names:
		runs = runs or row_name.to_lower().contains(only)
	if runs:
		printerr("%s (%s) ..." % [scenario, size])
	else:
		left_out.append("%s (%s)" % [scenario, size])
	return runs


func _frames(full: int) -> int:
	return maxi(full / 5, 1) if quick else full


## Whole frames, from one `process_frame` to the next: `_process`, drawing (if
## there is a window) and the next physics step.
func _scene(scenario: String, size: String, frames: int, build: Callable) -> void:
	if _starts(scenario, PackedStringArray(), size):
		var measured: Dictionary = await _measure(_frames(frames), build)
		_add_row(scenario, size, measured["whole"], _frames(frames),
				measured["pairs"], NOT_COUNTED, NOT_COUNTED, measured["note"])


## The same, but drawing gets a row of its own.
func _drawn_scene(scenario: String, size: String, frames: int, build: Callable) -> void:
	var names := PackedStringArray([scenario + ": step", scenario + ": draw"])
	if not _starts(scenario, names, size):
		return
	var planned := _frames(frames)
	var measured: Dictionary = await _measure(planned, build)
	_add_row(scenario + ": step", size, measured["step"], planned,
			measured["pairs"], NOT_COUNTED, NOT_COUNTED, measured["note"])
	var draw: PackedFloat64Array = measured["draw"]
	if draw.is_empty():
		_add_row(scenario + ": draw", size, draw, planned,
				NOT_COUNTED, NOT_COUNTED, NOT_COUNTED, "nothing is drawn without a window")
	else:
		_add_row(scenario + ": draw", size, draw, planned,
				NOT_COUNTED, measured["items"], measured["draw_calls"], "")


## Plays a scene. Returns its frame times in milliseconds and the counters of
## the last frame.
func _measure(planned: int, build: Callable) -> Dictionary:
	var scene: Node = build.call()
	add_child(scene)
	var viewport := get_viewport().get_viewport_rid()
	var whole := PackedFloat64Array()
	var step := PackedFloat64Array()
	var draw := PackedFloat64Array()
	var start := Time.get_ticks_usec()
	await get_tree().process_frame
	for i in WARM_UP:
		# Leaves half the time for frames that count.
		if (Time.get_ticks_usec() - start) * 2 >= budget:
			break
		await get_tree().process_frame
	physics_steps = 0
	for i in planned:
		draw_time = 0
		var frame_start := Time.get_ticks_usec()
		await get_tree().process_frame
		var now := Time.get_ticks_usec()
		whole.append((now - frame_start) / 1000.0)
		step.append((now - frame_start - draw_time) / 1000.0)
		if draw_time > 0:
			draw.append(draw_time / 1000.0)
		if now - start >= budget:
			break
	var note := ""
	if physics_steps != whole.size():
		note = "%d physics steps: run with --fixed-fps 60" % physics_steps
	var result := {
		"whole": whole,
		"step": step,
		"draw": draw,
		"pairs": roundi(Performance.get_monitor(Performance.PHYSICS_2D_COLLISION_PAIRS)),
		"items": _render_info(viewport, RenderingServer.VIEWPORT_RENDER_INFO_OBJECTS_IN_FRAME),
		"draw_calls": _render_info(
				viewport, RenderingServer.VIEWPORT_RENDER_INFO_DRAW_CALLS_IN_FRAME),
		"note": note,
	}
	await _remove(scene)
	return result


## What a viewport drew in its last frame, in 2D and in 3D.
func _render_info(viewport: RID, info: RenderingServer.ViewportRenderInfo) -> int:
	return (RenderingServer.viewport_get_render_info(viewport,
			RenderingServer.VIEWPORT_RENDER_INFO_TYPE_CANVAS, info)
			+ RenderingServer.viewport_get_render_info(viewport,
			RenderingServer.VIEWPORT_RENDER_INFO_TYPE_VISIBLE, info))


func _remove(scene: Node) -> void:
	scene.queue_free()
	for i in 3:
		await get_tree().process_frame


## Frames in which `count` children are added to one node, and frames in which
## they are all freed.
func _add_and_remove(count: int, own_names: bool) -> void:
	var names := "" if own_names else ", one name"
	var size := _thousands(count)
	var row_names := PackedStringArray(["Add nodes" + names, "Remove nodes" + names])
	if not _starts("Add and remove nodes" + names, row_names, size):
		return
	var crowd := Node2D.new()
	add_child(crowd)
	var planned := _frames(20)
	var adding := PackedFloat64Array()
	var removing := PackedFloat64Array()
	var adding_note := ""
	var removing_note := ""
	await get_tree().process_frame
	var start := Time.get_ticks_usec()
	for repeat in planned:
		var added: Array[Node2D] = []
		var frame_start := Time.get_ticks_usec()
		for i in count:
			# Reading the clock all the time would cost something too.
			if i % 64 == 0 and Time.get_ticks_usec() - start >= budget:
				break
			var node := Scenes.crowd_member(i, own_names)
			crowd.add_child(node)
			added.append(node)
		if added.size() < count:
			# A part of a frame is no sample.
			if adding.is_empty():
				adding_note = "stopped after %.1f s with %s of %s nodes added" % [
					(Time.get_ticks_usec() - frame_start) / 1_000_000.0,
					_thousands(added.size()), size]
				removing_note = "nothing to remove"
			break
		await get_tree().process_frame
		adding.append((Time.get_ticks_usec() - frame_start) / 1000.0)
		frame_start = Time.get_ticks_usec()
		for node in added:
			node.queue_free()
		await get_tree().process_frame
		removing.append((Time.get_ticks_usec() - frame_start) / 1000.0)
		if Time.get_ticks_usec() - start >= budget:
			break
	_add_row(row_names[0], size, adding, planned,
			NOT_COUNTED, NOT_COUNTED, NOT_COUNTED, adding_note)
	_add_row(row_names[1], size, removing, planned,
			NOT_COUNTED, NOT_COUNTED, NOT_COUNTED, removing_note)
	await _remove(crowd)


func _add_row(scenario: String, size: String, samples: PackedFloat64Array, planned: int,
		pairs: int, items: int, draw_calls: int, note: String) -> void:
	var frames := str(samples.size())
	if samples.size() < planned:
		frames += " of %d" % planned
	# Godot does not count the nodes it visits.
	rows.append("| %s | %s | %s | %s | %s | – | – | %s | %s | %s | %s |" % [
		scenario, size, frames,
		_percentile(samples, 50.0), _percentile(samples, 99.0),
		_count(pairs), _count(items), _count(draw_calls), note])


## The smallest sample that at least `percent` % of all samples do not exceed
## (nearest rank): with fewer than 100 samples, p99 is the slowest.
func _percentile(samples: PackedFloat64Array, percent: float) -> String:
	if samples.is_empty():
		return "–"
	var sorted := samples.duplicate()
	sorted.sort()
	var rank := maxi(ceili(percent / 100.0 * sorted.size()), 1)
	return "%.3f" % sorted[rank - 1]


func _count(n: int) -> String:
	return "–" if n == NOT_COUNTED else _thousands(n)


## `1234567` as `1,234,567`.
func _thousands(n: int) -> String:
	var text := str(n)
	var i := text.length() - 3
	while i > 0:
		text = text.insert(i, ",")
		i -= 3
	return text
