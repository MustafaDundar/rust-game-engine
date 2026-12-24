## The benchmark scenes. Every number mirrors crates/rge_bench/src/scenes.rs.
extends RefCounted

const Orbit := preload("res://orbit.gd")
const Orbit3D := preload("res://orbit_3d.gd")
const OrbitMesh := preload("res://orbit_mesh.gd")
const Turn := preload("res://turn.gd")
const Walker := preload("res://walker.gd")
const RayCaster := preload("res://ray_caster.gd")
const Scroll := preload("res://scroll.gd")

const WINDOW := Vector2(1280.0, 720.0)


## Adds `count` nodes made by `make` (called with the index) in groups of 100.
static func _add_grouped(root: Node, count: int, make: Callable) -> void:
	var group: Node2D = null
	for i in count:
		if i % 100 == 0:
			group = Node2D.new()
			group.name = "Group%d" % (i / 100)
			root.add_child(group)
		var node: Node = make.call(i)
		group.add_child(node)


## `count` nodes that do nothing.
static func idle_nodes(count: int) -> Node2D:
	var root := Node2D.new()
	_add_grouped(root, count, func(i: int) -> Node2D:
		var node := Node2D.new()
		node.name = "N%d" % i
		node.position = Vector2(i % 100, i / 100)
		return node)
	return root


## `count` nodes, each moved by a script of its own every frame.
static func moving_nodes(count: int) -> Node2D:
	var root := Node2D.new()
	_add_grouped(root, count, func(i: int) -> Node2D:
		var node := Orbit.new()
		node.name = "N%d" % i
		node.center = Vector2((i % 100) * 12.0, (i / 100) * 7.0)
		node.position = node.center
		node.angle = i
		return node)
	return root


static func _add_grouped_3d(root: Node, count: int, make: Callable) -> void:
	var group: Node3D = null
	for i in count:
		if i % 100 == 0:
			group = Node3D.new()
			group.name = "Group%d" % (i / 100)
			root.add_child(group)
		var node: Node = make.call(i)
		group.add_child(node)


## The same as `idle_nodes` in 3D.
static func idle_nodes_3d(count: int) -> Node3D:
	var root := Node3D.new()
	_add_grouped_3d(root, count, func(i: int) -> Node3D:
		var node := Node3D.new()
		node.name = "N%d" % i
		node.position = Vector3(i % 100, 0.0, i / 100)
		return node)
	return root


## The same as `moving_nodes` in 3D.
static func moving_nodes_3d(count: int) -> Node3D:
	var root := Node3D.new()
	_add_grouped_3d(root, count, func(i: int) -> Node3D:
		var node := Orbit3D.new()
		node.name = "N%d" % i
		node.center = Vector3((i % 100) * 12.0, 0.0, (i / 100) * 7.0)
		node.position = node.center
		node.angle = i
		return node)
	return root


## `count` 3D nodes that do nothing, below one that moves.
static func moving_parent_3d(count: int) -> Node3D:
	var parent := Orbit3D.new()
	parent.name = "Parent"
	for i in count:
		var node := Node3D.new()
		node.name = "N%d" % i
		node.position = Vector3(i % 100, 0.0, i / 100)
		parent.add_child(node)
	return parent


## `count` boxes in rows of 100, 2 metres apart around the middle, with one mesh
## and four materials, below a sun without shadows. `camera` looks at them.
static func _meshes(count: int, camera: Camera3D, moving: bool) -> Node3D:
	var root := Node3D.new()
	root.add_child(camera)
	var sun := DirectionalLight3D.new()
	sun.name = "Sun"
	sun.rotation_degrees = Vector3(-50.0, 30.0, 0.0)
	sun.shadow_enabled = false
	root.add_child(sun)
	var environment := Environment.new()
	environment.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	environment.ambient_light_color = Color(0.3, 0.35, 0.4)
	var world := WorldEnvironment.new()
	world.name = "World"
	world.environment = environment
	root.add_child(world)
	var cube := BoxMesh.new()
	var materials: Array[StandardMaterial3D] = []
	for color: int in [0xd06050ff, 0x60b070ff, 0x5080d0ff, 0xd0b050ff]:
		var material := StandardMaterial3D.new()
		material.albedo_color = Color.hex(color)
		# RGE has neither metal nor roughness yet, and no highlights.
		material.specular_mode = BaseMaterial3D.SPECULAR_DISABLED
		materials.append(material)
	var rows := ceili(count / 100.0)
	_add_grouped_3d(root, count, func(i: int) -> MeshInstance3D:
		var node: MeshInstance3D = OrbitMesh.new() if moving else MeshInstance3D.new()
		node.name = "M%d" % i
		node.mesh = cube
		node.material_override = materials[i % 4]
		var place := Vector3(i % 100, 0.0, i / 100)
		node.position = (place - Vector3(99.0, 0.0, rows - 1.0) / 2.0) * 2.0
		if moving:
			node.center = node.position
			node.angle = i
		return node)
	return root


## Sees all of them, from above.
static func _resting_camera() -> Camera3D:
	var camera := Camera3D.new()
	camera.name = "Camera"
	camera.position = Vector3(0.0, 150.0, 130.0)
	camera.rotation_degrees = Vector3(-55.0, 0.0, 0.0)
	return camera


## `count` boxes that do nothing, all seen.
static func meshes_3d(count: int) -> Node3D:
	return _meshes(count, _resting_camera(), false)


## The boxes of `meshes_3d`, around a camera that turns.
static func meshes_3d_around(count: int) -> Node3D:
	var camera := Turn.new()
	camera.name = "Camera"
	camera.position = Vector3(0.0, 5.0, 0.0)
	return _meshes(count, camera, false)


## The boxes of `meshes_3d`, each moved by a script of its own every frame.
static func moving_meshes_3d(count: int) -> Node3D:
	return _meshes(count, _resting_camera(), true)


## A child for a crowd: with a name of its own, or named like all the others.
static func crowd_member(i: int, own_name: bool) -> Node2D:
	var node := Node2D.new()
	node.name = "N%d" % i if own_name else "Enemy"
	return node


static func _with_shape(body: CollisionObject2D, shape: Shape2D) -> void:
	var collision := CollisionShape2D.new()
	collision.shape = shape
	body.add_child(collision)


static func _rectangle(size: Vector2) -> RectangleShape2D:
	var shape := RectangleShape2D.new()
	shape.size = size
	return shape


static func _static_body(node_name: String, shape: Shape2D, at: Vector2) -> StaticBody2D:
	var body := StaticBody2D.new()
	body.name = node_name
	body.position = at
	_with_shape(body, shape)
	return body


## `count` circles and boxes that fall into a pit and pile up.
static func rigid_bodies(count: int) -> Node2D:
	var root := Node2D.new()
	root.add_child(_static_body(
			"Floor", _rectangle(Vector2(1280.0, 40.0)), Vector2(640.0, 700.0)))
	root.add_child(_static_body(
			"Left", _rectangle(Vector2(40.0, 4000.0)), Vector2(20.0, -1300.0)))
	root.add_child(_static_body(
			"Right", _rectangle(Vector2(40.0, 4000.0)), Vector2(1260.0, -1300.0)))
	var circle := CircleShape2D.new()
	circle.radius = 8.0
	var box := _rectangle(Vector2(14.0, 14.0))
	_add_grouped(root, count, func(i: int) -> RigidBody2D:
		var body := RigidBody2D.new()
		body.name = "B%d" % i
		# Rows of 50, every other one shifted so that they do not stack neatly.
		var column := i % 50
		var row := i / 50
		var shift := 0.0 if row % 2 == 0 else 7.0
		body.position = Vector2(100.0 + column * 22.0 + shift, 660.0 - row * 22.0)
		_with_shape(body, circle if i % 2 == 0 else box)
		return body)
	return root


static func _walker(i: int, at: Vector2, shape: Shape2D) -> CharacterBody2D:
	var body := Walker.new()
	body.name = "C%d" % i
	body.position = at
	# On layer 2, looking at layer 1: characters pass through each other.
	body.collision_layer = 2
	body.collision_mask = 1
	body.speed = 60.0 if i % 2 == 0 else -60.0
	_with_shape(body, shape)
	return body


## `count` characters that walk on 100 platforms between walls.
static func characters(count: int) -> Node2D:
	var root := Node2D.new()
	var platform_shape := _rectangle(Vector2(200.0, 10.0))
	var wall_shape := _rectangle(Vector2(10.0, 60.0))
	# Ten columns of ten floors, each with a wall at its end.
	_add_grouped(root, 200, func(i: int) -> StaticBody2D:
		var corner := Vector2((i / 2 % 10) * 200.0, (i / 20) * 70.0 + 60.0)
		if i % 2 == 0:
			return _static_body("S%d" % i, platform_shape, corner + Vector2(100.0, 5.0))
		return _static_body("S%d" % i, wall_shape, corner + Vector2(5.0, -30.0)))
	root.add_child(_static_body(
			"End", _rectangle(Vector2(10.0, 700.0)), Vector2(2005.0, 350.0)))
	var body_shape := _rectangle(Vector2(10.0, 16.0))
	_add_grouped(root, count, func(i: int) -> CharacterBody2D:
		var platform := i % 100
		var along := 20.0 + (i / 100 % 10) * 17.0
		var at := Vector2((platform % 10) * 200.0 + along, (platform / 10) * 70.0 + 50.0)
		return _walker(i, at, body_shape))
	return root


## `rays` rays of 200 pixels per physics step among `bodies` static circles.
static func ray_casts(rays: int, bodies: int) -> Node2D:
	var root := Node2D.new()
	var circle := CircleShape2D.new()
	circle.radius = 6.0
	_add_grouped(root, bodies, func(i: int) -> StaticBody2D:
		var at := Vector2((i % 40) * 32.0 + 16.0, (i / 40) * 28.0 + 14.0)
		return _static_body("S%d" % i, circle, at))
	var caster := RayCaster.new()
	caster.name = "RayCaster"
	caster.rays = rays
	root.add_child(caster)
	return root


## A square texture of `size` pixels with squares of `cell` pixels.
static func _checkerboard(size: int, cell: int, a: Color, b: Color) -> ImageTexture:
	var image := Image.create_empty(size, size, false, Image.FORMAT_RGBA8)
	for y in size:
		for x in size:
			image.set_pixel(x, y, a if (x / cell + y / cell) % 2 == 0 else b)
	return ImageTexture.create_from_image(image)


## `count` sprites in moving groups of 100. Each group uses one of 4 textures.
static func sprites(count: int) -> Node2D:
	var root := Node2D.new()
	var dark := Color8(40, 40, 40)
	var textures: Array[ImageTexture] = [
		_checkerboard(16, 4, Color8(255, 90, 90), dark),
		_checkerboard(16, 4, Color8(90, 255, 90), dark),
		_checkerboard(16, 4, Color8(90, 90, 255), dark),
		_checkerboard(16, 4, Color8(255, 255, 90), dark),
	]
	var group: Orbit = null
	for i in count:
		var g := i / 100
		if i % 100 == 0:
			group = Orbit.new()
			group.name = "Group%d" % g
			group.center = Vector2((g % 20) * 60.0 + 20.0, (g / 20) * 70.0 + 20.0)
			group.position = group.center
			group.angle = g
			root.add_child(group)
		var sprite := Sprite2D.new()
		sprite.name = "S%d" % i
		sprite.texture = textures[g % 4]
		sprite.position = Vector2((i % 10) * 6.0, (i / 10 % 10) * 7.0)
		group.add_child(sprite)
	return root


## An empty layer with four tiles of 16 pixels.
static func _new_layer(solid: bool) -> TileMapLayer:
	var tiles := TileSet.new()
	tiles.tile_size = Vector2i(16, 16)
	if solid:
		tiles.add_physics_layer()
		tiles.set_physics_layer_collision_layer(0, 1)
	var source := TileSetAtlasSource.new()
	source.texture = _checkerboard(64, 16, Color8(90, 160, 90), Color8(70, 130, 70))
	source.texture_region_size = Vector2i(16, 16)
	# The tiles' data has the tile set's layers once the source is in it.
	tiles.add_source(source, 0)
	for x in 4:
		source.create_tile(Vector2i(x, 0))
		if solid:
			var data := source.get_tile_data(Vector2i(x, 0), 0)
			data.add_collision_polygon(0)
			data.set_collision_polygon_points(0, 0, PackedVector2Array([
				Vector2(-8.0, -8.0), Vector2(8.0, -8.0),
				Vector2(8.0, 8.0), Vector2(-8.0, 8.0),
			]))
	var layer := TileMapLayer.new()
	layer.name = "Map"
	layer.tile_set = tiles
	return layer


## A map of `side` x `side` filled cells and a camera that scrolls over it.
static func tile_map(side: int) -> Node2D:
	var root := Node2D.new()
	var layer := _new_layer(false)
	for y in side:
		for x in side:
			layer.set_cell(Vector2i(x, y), 0, Vector2i((x * 7 + y * 3) % 4, 0))
	root.add_child(layer)
	var camera := Scroll.new()
	camera.name = "Camera"
	camera.position = WINDOW
	root.add_child(camera)
	return root


## A map with floors that have gaps, `side` x `side` cells, and `count`
## characters that walk on them.
static func tile_map_characters(side: int, count: int) -> Node2D:
	var root := Node2D.new()
	var layer := _new_layer(true)
	for y in range(9, side, 10):
		for x in side:
			# Floors of 18 cells, a step at each end, then a gap of 2.
			if x % 20 < 18:
				layer.set_cell(Vector2i(x, y), 0, Vector2i(0, 0))
			if x % 20 == 0 or x % 20 == 17:
				layer.set_cell(Vector2i(x, y - 1), 0, Vector2i(0, 0))
	root.add_child(layer)
	var columns := maxi(side / 20, 1)
	var rows := maxi(side / 10, 1)
	var body_shape := _rectangle(Vector2(10.0, 16.0))
	_add_grouped(root, count, func(i: int) -> CharacterBody2D:
		var at := Vector2((i % columns) * 320.0, (i / columns % rows) * 160.0 + 144.0)
		return _walker(i, at + Vector2(144.0, -8.0), body_shape))
	return root
