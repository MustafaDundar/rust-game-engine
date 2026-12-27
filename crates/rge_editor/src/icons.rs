//! Small pictures for node types, drawn when the editor starts.

use std::collections::HashMap;

use rge::rge_core::node_types;
use rge::{Color, SceneTree, TextureId, Vec2};

/// Pixels of an icon, which is shown at half of it.
const SIZE: usize = 32;
/// Icons are described on a grid of this size.
const GRID: f32 = 16.0;

/// Shapes, separated by `;`: `r` an outlined and `R` a filled rectangle (left,
/// top, right, bottom), `o` a circle and `O` a disc (center, radius), `l` a line
/// through points.
fn shapes(name: &str) -> &'static str {
    match name {
        "Node2D" => "o 8 8 5.5",
        "Node" => "o 8 8 4",
        "Sprite2D" => "r 2 3 14 13;O 5.5 6.5 1.3;l 3 12 7 8.5 9 10.5 11 7.5 13.5 11",
        "AnimatedSprite2D" => "r 2 5 11 14;l 5 2.5 14 2.5 14 11;O 6.5 9.5 1.6",
        "ColorRect" => "R 3 4 13 12",
        "Circle2D" => "O 8 8 5.5",
        "Polygon2D" => "l 8 2.5 13.5 7 11 13.5 4.5 13 2.5 6.5 8 2.5",
        "Line2D" => "l 2.5 12 6 4.5 10 11 13.5 4",
        "Label" => "l 3 4 13 4;l 8 4 8 13",
        "TileMapLayer" => "R 2 2 7 7;R 9 2 14 7;R 2 9 7 14;r 9.7 9.7 13.3 13.3",
        "CPUParticles2D" => "O 4 11 2;O 8 6 1.6;O 12 10 1.3;O 12 3.5 1;O 4.5 4 1",
        "Camera2D" => "r 2 5 10 12;l 10 8 14 5.5 14 11.5 10 9",
        "CanvasLayer" => "l 8 2.5 14 5.5 8 8.5 2 5.5 8 2.5;l 2 9.5 8 12.8 14 9.5",
        "Path2D" => "l 3 13 4 8 8 8 12 8 13 3;O 3 13 1.6;O 13 3 1.6",
        "PathFollow2D" => "l 2 11 14 11;O 7 11 2.3;l 9.5 3 13 5.5 9.5 8;l 5 5.5 13 5.5",
        "StaticBody2D" => "r 2.5 3 13.5 9;l 4 13 6 10;l 8 13 10 10;l 12 13 13.5 10.5",
        "CharacterBody2D" => "O 8 4 2.2;l 8 6 8 10 5 14;l 8 10 11 14;l 4 8 12 8",
        "RigidBody2D" => "o 8 6 3.8;l 4 13 12 13;l 6 10.8 5 13",
        "Area2D" => {
            "l 2.5 6 2.5 2.5 6 2.5;l 10 2.5 13.5 2.5 13.5 6;l 13.5 10 13.5 13.5 10 13.5;l 6 13.5 2.5 13.5 2.5 10;O 8 8 1.8"
        }
        "CollisionPolygon2D" => {
            "l 3 4 12 2.5 13.5 10 7 13.5 3 4;O 3 4 1.5;O 12 2.5 1.5;O 7 13.5 1.5"
        }
        "RayCast2D" => "l 8 2 8 13;l 4.5 9.5 8 13.5 11.5 9.5",
        "PinJoint2D" => "o 8 8 2.5;l 2 2 6 6;l 10 10 14 14",
        "DampedSpringJoint2D" => "l 8 1.5 8 3.5 4 5 12 7 4 9 12 11 8 12.5 8 14.5",
        "GrooveJoint2D" => "l 5 2 5 14;l 11 2 11 14;O 8 7 2",
        "NavigationRegion2D" => "l 2.5 12 5 3 13 5 11 13 2.5 12;l 5 3 11 13",
        "NavigationAgent2D" => "l 8 2 13 13 8 10.5 3 13 8 2",
        "NavigationObstacle2D" => "o 8 8 5.5;l 4.2 4.2 11.8 11.8",
        "PointLight2D" => {
            "O 8 8 2.8;l 8 1.5 8 3;l 8 13 8 14.5;l 1.5 8 3 8;l 13 8 14.5 8;l 3.5 3.5 4.5 4.5;l 11.5 11.5 12.5 12.5;l 12.5 3.5 11.5 4.5;l 4.5 11.5 3.5 12.5"
        }
        "DirectionalLight2D" => "O 5 5 3;l 9 6 14 9;l 7.5 9 11 13.5;l 4.5 10 5 14",
        "LightOccluder2D" => "o 8 8 5.5;R 8 3.5 12 12.5",
        "CanvasModulate" => "o 8 8 5.5;R 3.5 8 12.5 11.5",
        "Button" => "r 1.5 4.5 14.5 11.5;l 5 8 11 8",
        "CheckBox" => "r 2.5 2.5 13.5 13.5;l 5 8 7.5 10.5 11.5 5",
        "CheckButton" => "r 1.5 5 14.5 11;O 11 8 2.2",
        "OptionButton" => "r 1.5 4.5 14.5 11.5;l 8.5 7 10.5 9.2 12.5 7",
        "ItemList" => "r 2.5 2 13.5 14;l 5 5 11 5;l 5 8 11 8;l 5 11 11 11",
        "Tree" => "l 4 2 4 12 8 12;l 4 6 8 6;R 9 4.5 14 7.5;R 9 10.5 14 13.5",
        "LineEdit" => "r 1.5 4.5 14.5 11.5;l 4.5 6.5 4.5 9.5",
        "TextEdit" => "r 2 2 14 14;l 4.5 4.5 4.5 7;l 7 5.8 11.5 5.8;l 4.5 10 11 10",
        "RichTextLabel" => "l 3 4 13 4;l 3 7.3 10 7.3;l 3 10.6 13 10.6;l 3 13.5 8 13.5",
        "HSlider" => "l 1.5 8 14.5 8;O 10 8 2.6",
        "ProgressBar" => "r 1.5 5.5 14.5 10.5;R 2 6 9 10",
        "VBoxContainer" => "r 2 2 14 14;l 2 6 14 6;l 2 10 14 10",
        "HBoxContainer" => "r 2 2 14 14;l 6 2 6 14;l 10 2 10 14",
        "MarginContainer" => "r 2 2 14 14;r 5 5 11 11",
        "CenterContainer" => "r 2 2 14 14;R 6 6 10 10",
        "PanelContainer" => "r 2 2 14 14;l 2 5 14 5",
        "ScrollContainer" => "r 2 2 14 14;R 10 4 12 9",
        "TabContainer" => "l 2 5 14 5 14 14 2 14 2 2 7 2 7 5",
        "TouchScreenButton" => "o 8 8 5.5;O 8 8 2.3",
        "TouchJoystick" => "o 8 8 5.8;O 10 6 2.6",
        "AnimationPlayer" => "l 4.5 3 12.5 8 4.5 13 4.5 3",
        "AnimationTree" => "l 2 2.5 6.5 5.2 2 8 2 2.5;l 6.5 5.2 12 5.2 12 10;O 12 11.5 2",
        "Timer" => "o 8 9 5;l 8 9 8 6;l 6 2 10 2",
        "AudioStreamPlayer" => "O 5 12 2.2;l 7 12 7 3 12 4.5 12 7.5",
        "AudioStreamPlayer2D" => {
            "l 2 6 4.5 6 8 3 8 13 4.5 10 2 10 2 6;l 10.5 6 11.5 8 10.5 10;l 12.8 4 14.3 8 12.8 12"
        }
        "AudioListener2D" => "l 4 9 4 6 6 3 10 3 12 6 11 9 9 11 8.5 13.5 6 13.5",
        "Node3D" => "l 8 2 13 5 13 11 8 14 3 11 3 5 8 2;l 3 5 8 8 13 5;l 8 8 8 14",
        "Camera3D" => "r 2 6 9 12;l 9 8.5 14 6 14 12 9 9.8;l 2 6 4.5 3 11.5 3 9 6",
        "MeshInstance3D" => {
            "l 3 3 13 3 13 13 3 13 3 3;l 3 13 13 3;O 3 3 1.9;O 13 3 1.9;O 13 13 1.9;O 3 13 1.9"
        }
        "DirectionalLight3D" => {
            "O 8 5 2.8;l 8 9.5 8 14.5;l 5.8 12.3 8 14.5 10.2 12.3;l 3 9 3 12.5;l 13 9 13 12.5"
        }
        "OmniLight3D" => {
            "O 8 8 2.8;l 8 1.5 8 3.2;l 8 12.8 8 14.5;l 1.5 8 3.2 8;l 12.8 8 14.5 8;l 3.5 3.5 4.7 4.7;l 11.3 11.3 12.5 12.5;l 12.5 3.5 11.3 4.7;l 4.7 11.3 3.5 12.5"
        }
        "SpotLight3D" => "O 8 3.8 2.2;l 5.5 6.5 2.5 13.5 13.5 13.5 10.5 6.5;l 8 7 8 13.5",
        "StaticBody3D" => {
            "l 8 2 13 5 13 11 8 14 3 11 3 5 8 2;l 3 5 8 8 13 5;l 8 8 8 14;l 3 8 8 11 13 8"
        }
        "RigidBody3D" => "o 8 8 5.5;l 2.5 8 5 9.8 11 9.8 13.5 8;l 8 2.5 9.8 5 9.8 11 8 13.5",
        "CharacterBody3D" => {
            "O 8 3.6 1.9;l 8 6 8 10;l 4.5 7.5 11.5 7.5;l 5.5 14 8 10 10.5 14;l 2 14.5 14 14.5"
        }
        "WorldEnvironment" => {
            "o 8 8 6;l 2 8 14 8;l 8 2 5.2 5 5.2 11 8 14;l 8 2 10.8 5 10.8 11 8 14"
        }
        "scene" => "r 2 6 14 13;l 2 6 13 2.5;l 6 5 7.5 9;l 10 4 11.5 8",
        "folder" => "l 2 13 2 3.5 6.5 3.5 8 5.5 14 5.5 14 13 2 13",
        "shown" => {
            "l 1.5 8 4.5 4.8 8 3.8 11.5 4.8 14.5 8 11.5 11.2 8 12.2 4.5 11.2 1.5 8;O 8 8 2.1"
        }
        "hidden" => {
            "l 2 7 4.8 9.6 8 10.5 11.2 9.6 14 7;l 4.3 10 3.2 11.8;l 8 10.8 8 13;l 11.7 10 12.8 11.8"
        }
        // A type the editor does not know yet.
        _ => "l 5 5.5 6 3.5 10 3.5 11 6 8 8.5 8 10;O 8 13 1.1",
    }
}

/// The color of a group of node types.
pub fn group_color(group: &str) -> Color {
    Color::hex(match group {
        "2D" => 0x8da5f3,
        "3D" => 0xfc7f9c,
        "Interface" => 0x8eef97,
        "Physics" => 0xfc8f7f,
        "Navigation" => 0x6fd6c8,
        "Lights" => 0xf7d774,
        "Animation" => 0xc38ef1,
        "Audio" => 0xf2a65a,
        _ => 0xc8cddc,
    })
}

/// The icons by the name of what they stand for.
pub struct Icons {
    textures: HashMap<&'static str, TextureId>,
    unknown: TextureId,
}

impl Icons {
    pub fn new(tree: &mut SceneTree) -> Self {
        let mut add = |name: &str, color: Color| {
            let pixels = draw(shapes(name), color);
            let size = SIZE as u32;
            tree.textures.create_rgba(size, size, pixels, false)
        };
        let unknown = add("", group_color(""));
        let mut textures = HashMap::new();
        for info in node_types() {
            textures.insert(info.name, add(info.name, group_color(info.group)));
        }
        textures.insert("scene", add("scene", group_color("")));
        textures.insert("folder", add("folder", group_color("Lights")));
        textures.insert("shown", add("shown", Color::hex(0x8c94a8)));
        textures.insert("hidden", add("hidden", Color::hex(0x5d6579)));
        Self { textures, unknown }
    }

    pub fn get(&self, name: &str) -> TextureId {
        self.textures.get(name).copied().unwrap_or(self.unknown)
    }
}

/// Draws shapes with soft edges.
fn draw(shapes: &str, color: Color) -> Vec<u8> {
    let mut cover = vec![0.0_f32; SIZE * SIZE];
    let pixel = GRID / SIZE as f32;
    for shape in shapes.split(';') {
        let mut parts = shape.split_whitespace();
        let kind = parts.next().unwrap_or_default();
        let v: Vec<f32> = parts.filter_map(|p| p.parse().ok()).collect();
        for (i, cover) in cover.iter_mut().enumerate() {
            let at = Vec2::new((i % SIZE) as f32 + 0.5, (i / SIZE) as f32 + 0.5) * pixel;
            // Negative inside.
            let distance = match (kind, &v[..]) {
                ("R", &[l, t, r, b]) => rect(at, l, t, r, b),
                ("r", &[l, t, r, b]) => rect(at, l, t, r, b).abs() - 0.65,
                ("O", &[x, y, radius]) => at.distance(Vec2::new(x, y)) - radius,
                ("o", &[x, y, radius]) => (at.distance(Vec2::new(x, y)) - radius).abs() - 0.65,
                ("l", points) => {
                    let segments = points.windows(4).step_by(2);
                    let near = segments.map(|s| segment(at, s)).fold(f32::MAX, f32::min);
                    near - 0.65
                }
                _ => f32::MAX,
            };
            *cover = cover.max((0.5 - distance / pixel).clamp(0.0, 1.0));
        }
    }
    let byte = |v: f32| (v * 255.0).round() as u8;
    let rgb = [byte(color.r), byte(color.g), byte(color.b)];
    let pixels = cover.iter();
    pixels
        .flat_map(|&c| [rgb[0], rgb[1], rgb[2], byte(c)])
        .collect()
}

fn rect(at: Vec2, l: f32, t: f32, r: f32, b: f32) -> f32 {
    (l - at.x).max(at.x - r).max(t - at.y).max(at.y - b)
}

fn segment(at: Vec2, ends: &[f32]) -> f32 {
    let (a, b) = (Vec2::new(ends[0], ends[1]), Vec2::new(ends[2], ends[3]));
    let along = (at - a).dot(b - a) / (b - a).length_squared().max(1e-6);
    at.distance(a.lerp(b, along.clamp(0.0, 1.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_type_has_an_icon_that_can_be_read() {
        for info in node_types() {
            let text = shapes(info.name);
            assert_ne!(text, shapes(""), "{} has no icon", info.name);
            for shape in text.split(';') {
                let mut parts = shape.split(' ');
                let kind = parts.next().expect("a letter");
                let numbers = parts.map(|p| p.parse::<f32>().expect("a number"));
                let numbers = numbers.collect::<Vec<_>>().len();
                let good = match kind {
                    "r" | "R" => numbers == 4,
                    "o" | "O" => numbers == 3,
                    "l" => numbers >= 4 && numbers % 2 == 0,
                    _ => false,
                };
                assert!(good, "{}: {shape}", info.name);
            }
            let drawn = draw(text, Color::WHITE);
            assert!(drawn.chunks(4).filter(|p| p[3] > 128).count() > 20);
        }
    }
}
