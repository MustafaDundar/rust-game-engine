## Moves the camera over the map.
extends Camera2D


func _process(delta: float) -> void:
	position += Vector2(300.0, 200.0) * delta
