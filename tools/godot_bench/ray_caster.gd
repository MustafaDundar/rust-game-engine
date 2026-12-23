## Casts rays in all directions every physics step.
extends Node2D

var rays := 0
var hits := 0
var turn := 0.0


func _physics_process(delta: float) -> void:
	turn += delta
	hits = 0
	var space := get_world_2d().direct_space_state
	# One query object for all rays: making one for each would only be slower.
	var query := PhysicsRayQueryParameters2D.new()
	for i in rays:
		var from := Vector2((i % 100) * 12.8, (i / 100 % 100) * 7.2)
		query.from = from
		query.to = from + Vector2.from_angle(i + turn) * 200.0
		if not space.intersect_ray(query).is_empty():
			hits += 1
