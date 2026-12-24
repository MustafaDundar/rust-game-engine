## A camera that turns by one degree per frame.
extends Camera3D


func _process(_delta: float) -> void:
	rotate_y(deg_to_rad(1.0))
