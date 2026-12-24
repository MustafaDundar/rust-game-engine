## A mesh that turns around its starting point, on the ground.
extends MeshInstance3D

var center := Vector3.ZERO
var angle := 0.0


func _process(delta: float) -> void:
	angle += delta
	position = center + Vector3(cos(angle), 0.0, sin(angle)) * 10.0
