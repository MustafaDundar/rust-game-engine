## Walks, falls, and turns around at walls.
extends CharacterBody2D

const GRAVITY := 980.0

var speed := 60.0


func _physics_process(delta: float) -> void:
	velocity.x = speed
	velocity.y += GRAVITY * delta
	move_and_slide()
	if is_on_wall():
		speed = -speed
