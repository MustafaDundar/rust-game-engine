## Turns around its starting point.
extends Node2D

var center := Vector2.ZERO
var angle := 0.0


func _process(delta: float) -> void:
	angle += delta
	position = center + Vector2.from_angle(angle) * 10.0
