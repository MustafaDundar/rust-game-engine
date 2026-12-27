//! What tools need to know about node types and their properties in scene
//! files: names, groups, kinds of values, ranges and defaults. What is in the
//! `properties` of 3D nodes is in [`node_types_3d`](crate::node_types_3d).
//!
//! Loading a scene does not use this table, so a type that is missing here
//! works all the same; tools only know less about it.

/// A node type, as in a scene file's `type`.
#[derive(Debug)]
pub struct NodeTypeInfo {
    pub name: &'static str,
    /// Where lists of types show it: `"2D"`, `"Interface"`, `"Physics"` ...
    pub group: &'static str,
    /// What it is for, in one line.
    pub description: &'static str,
    /// Fields that a new node starts with besides its name and type (RON).
    pub template: &'static str,
    pub sections: &'static [&'static PropertySection],
}

impl NodeTypeInfo {
    /// The property called `name`, if this type has it.
    pub fn property(&self, name: &str) -> Option<&'static PropertyInfo> {
        self.sections
            .iter()
            .flat_map(|s| s.properties)
            .find(|p| p.name == name)
    }

    /// Whether containers lay such a node out, and tab containers show it as a
    /// page (see [`SceneTree::tab_pages`](crate::SceneTree::tab_pages)).
    pub fn is_control(&self) -> bool {
        matches!(
            self.name,
            "Button"
                | "CheckBox"
                | "CheckButton"
                | "ColorRect"
                | "Sprite2D"
                | "Label"
                | "HSlider"
                | "VSlider"
                | "LineEdit"
                | "TextEdit"
                | "ProgressBar"
                | "OptionButton"
                | "ItemList"
                | "Tree"
                | "RichTextLabel"
                | "TouchScreenButton"
                | "HBoxContainer"
                | "VBoxContainer"
                | "GridContainer"
                | "MarginContainer"
                | "CenterContainer"
                | "PanelContainer"
                | "ScrollContainer"
                | "TabContainer"
        )
    }
}

/// Properties that belong together. Types share many of them.
#[derive(Debug)]
pub struct PropertySection {
    pub title: &'static str,
    pub properties: &'static [PropertyInfo],
}

/// A property of a node in a scene file.
#[derive(Debug)]
pub struct PropertyInfo {
    pub name: &'static str,
    pub kind: PropertyKind,
    /// The value without the field, in RON. `None` if it depends on other
    /// fields, or if there is no value that means the same.
    pub default: Option<&'static str>,
}

/// The kind of value a property has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PropertyKind {
    Bool,
    Int {
        min: i64,
        max: i64,
    },
    Float {
        min: f64,
        max: f64,
        /// A sensible amount to change it by.
        step: f64,
    },
    Text,
    MultilineText,
    /// `(x, y)`
    Vec2,
    /// `(min, max)`
    Range,
    /// `(left, top, right, bottom)`
    Sides,
    /// `"#rrggbb"`, `"#rrggbbaa"`, `(r, g, b)` or `(r, g, b, a)`
    Color,
    /// One of these names, written without quotes.
    Enum(&'static [&'static str]),
    /// One of these texts, written in quotes.
    Choice(&'static [&'static str]),
    /// A number whose 32 bits are layers.
    Layers,
    /// A path relative to the scene, to a file with one of these extensions.
    File(&'static [&'static str]),
    /// A path to another node, relative to this one.
    NodePath,
    /// Anything else, such as lists and maps.
    Ron,
}

/// The fields of a node with `instance` that override the instanced scene's
/// root. Others have no effect.
pub const INSTANCE_OVERRIDES: &[&str] = &[
    "position",
    "rotation_degrees",
    "scale",
    "anchor",
    "z_index",
    "visible",
    "material",
    "use_parent_material",
    "theme",
    "theme_type_variation",
    "theme_overrides",
    "groups",
    "meta",
    "script",
    "connections",
    // Only if the root is a 3D node, which does not take the first four.
    "properties",
];

/// Every node type, group by group.
pub fn node_types() -> &'static [NodeTypeInfo] {
    TYPES
}

/// The node type called `name`.
pub fn node_type(name: &str) -> Option<&'static NodeTypeInfo> {
    TYPES.iter().find(|t| t.name == name)
}

use PropertyKind::{
    Bool, Choice, Color, Enum, File, Layers, MultilineText, NodePath, Range, Ron, Sides, Text, Vec2,
};

/// A property with a default.
const fn p(name: &'static str, kind: PropertyKind, default: &'static str) -> PropertyInfo {
    PropertyInfo {
        name,
        kind,
        default: Some(default),
    }
}

/// A property without one (see [`PropertyInfo::default`]).
const fn unset(name: &'static str, kind: PropertyKind) -> PropertyInfo {
    PropertyInfo {
        name,
        kind,
        default: None,
    }
}

const fn section(title: &'static str, properties: &'static [PropertyInfo]) -> PropertySection {
    PropertySection { title, properties }
}

const fn int(min: i64, max: i64) -> PropertyKind {
    PropertyKind::Int { min, max }
}

const fn float(min: f64, max: f64, step: f64) -> PropertyKind {
    PropertyKind::Float { min, max, step }
}

/// Any number, such as a position or a speed.
const NUMBER: PropertyKind = float(-1e9, 1e9, 1.0);
/// A length, a distance or an amount that counts from 0.
const LENGTH: PropertyKind = float(0.0, 1e9, 1.0);
const FACTOR: PropertyKind = float(0.0, 1e6, 0.1);
const RATIO: PropertyKind = float(0.0, 1.0, 0.05);
const DEGREES: PropertyKind = float(-1e6, 1e6, 1.0);
/// Larger glyphs do not fit the font atlas.
const FONT_SIZE: PropertyKind = float(1.0, 1024.0, 1.0);

const IMAGE: PropertyKind = File(&["png", "jpg", "jpeg"]);
const FONT: PropertyKind = File(&["ttf", "otf"]);
const SOUND: PropertyKind = File(&["wav", "ogg", "mp3", "flac"]);
const ALIGN: PropertyKind = Choice(&["left", "center", "right"]);
const SHADOW_FILTER: PropertyKind = Enum(&["None", "Pcf5", "Pcf13"]);
const LINE_CAP: PropertyKind = Enum(&["None", "Box", "Round"]);
const SCROLL_MODE: PropertyKind = Enum(&["Disabled", "Auto", "ShowAlways", "ShowNever"]);

// ---------------------------------------------------------------------------
// Sections many types share
// ---------------------------------------------------------------------------

const TRANSFORM: &PropertySection = &section(
    "Transform",
    &[
        p("position", Vec2, "(0, 0)"),
        p("rotation_degrees", DEGREES, "0"),
        p("scale", Vec2, "(1, 1)"),
        unset("anchor", Vec2),
    ],
);

const VISIBILITY: &PropertySection = &section(
    "Visibility",
    &[
        p("visible", Bool, "true"),
        p("z_index", int(-1_000_000, 1_000_000), "0"),
        unset("material", Ron),
        p("use_parent_material", Bool, "false"),
    ],
);

const THEME: &PropertySection = &section(
    "Theme",
    &[
        unset("theme", File(&["ron"])),
        unset("theme_type_variation", Text),
        p("theme_overrides", Ron, "{}"),
    ],
);

const NODE: &PropertySection = &section(
    "Node",
    &[
        unset("script", Text),
        p("groups", Ron, "[]"),
        p("meta", Ron, "{}"),
        p("connections", Ron, "[]"),
    ],
);

const TEXT: &PropertySection = &section("Text", &[p("text", Text, "\"\"")]);

const LONG_TEXT: &PropertySection = &section("Text", &[p("text", MultilineText, "\"\"")]);

const FONT_16: &PropertySection = &section(
    "Font",
    &[
        unset("font", FONT),
        p("font_size", FONT_SIZE, "16"),
        p("msdf", Bool, "false"),
    ],
);

const FONT_18: &PropertySection = &section(
    "Font",
    &[
        unset("font", FONT),
        p("font_size", FONT_SIZE, "18"),
        p("msdf", Bool, "false"),
    ],
);

/// The font of controls whose text is as large as they are.
const FONT_OF_SIZE: &PropertySection = &section(
    "Font",
    &[
        unset("font", FONT),
        unset("font_size", FONT_SIZE),
        p("msdf", Bool, "false"),
    ],
);

const COLOR: &PropertySection = &section("Color", &[p("color", Color, "\"#ffffff\"")]);

const COLLISION: &PropertySection = &section(
    "Collision",
    &[
        unset("shape", Ron),
        p("collision_layer", Layers, "1"),
        p("collision_mask", Layers, "1"),
    ],
);

const JOINT: &PropertySection = &section(
    "Joint",
    &[
        p("node_a", NodePath, "\"\""),
        p("node_b", NodePath, "\"\""),
        p("bias", RATIO, "0"),
        p("disable_collision", Bool, "true"),
    ],
);

const SHADOW: &PropertySection = &section(
    "Shadow",
    &[
        p("shadow_enabled", Bool, "false"),
        p("shadow_color", Color, "\"#00000000\""),
        p("shadow_item_cull_mask", Layers, "1"),
        p("shadow_filter", SHADOW_FILTER, "None"),
        p("shadow_filter_smooth", FACTOR, "0"),
    ],
);

const BUTTON: &PropertySection = &section(
    "Button",
    &[
        p("size", Vec2, "(120, 40)"),
        p("disabled", Bool, "false"),
        p("button_pressed", Bool, "false"),
        unset("button_group", Text),
    ],
);

/// The colors of a `CheckBox` or a `CheckButton`.
const CHECK_COLORS: &PropertySection = &section(
    "Colors",
    &[
        p("color", Color, "\"#00000000\""),
        p("text_color", Color, "\"#ffffff\""),
        p("hover_color", Color, "(1, 1, 1, 0.06)"),
        p("pressed_color", Color, "(1, 1, 1, 0.1)"),
        p("toggle_mode", Bool, "true"),
    ],
);

const CONTAINER: &PropertySection = &section(
    "Container",
    &[
        p("size", Vec2, "(0, 0)"),
        p("pivot", Vec2, "(0, 0)"),
        unset("color", Color),
        p("margins", Sides, "(0, 0, 0, 0)"),
    ],
);

const BOX: &PropertySection = &section(
    "Box",
    &[
        p("separation", NUMBER, "4"),
        p(
            "alignment",
            Choice(&["begin", "center", "end"]),
            "\"begin\"",
        ),
    ],
);

const SOUND_PLAYER: &PropertySection = &section(
    "Sound",
    &[
        unset("stream", SOUND),
        p("volume_db", float(-80.0, 80.0, 1.0), "0"),
        p("pitch_scale", float(0.01, 100.0, 0.05), "1"),
        p("autoplay", Bool, "false"),
        unset("looping", Bool),
        p("bus", Text, "\"Master\""),
    ],
);

const VISIBILITY_MODE: PropertyKind = Choice(&["always", "touchscreen_only"]);
const PROCESS: PropertyKind = Enum(&["Idle", "Physics", "Manual"]);

// ---------------------------------------------------------------------------
// The types
// ---------------------------------------------------------------------------

const fn info(
    group: &'static str,
    name: &'static str,
    description: &'static str,
    template: &'static str,
    sections: &'static [&'static PropertySection],
) -> NodeTypeInfo {
    NodeTypeInfo {
        name,
        group,
        description,
        template,
        sections,
    }
}

/// All that 3D nodes have in common with others. The rest is in
/// [`node_types_3d`](crate::node_types_3d).
const VISIBILITY_3D: &PropertySection = &section("Visibility", &[p("visible", Bool, "true")]);

const TYPES: &[NodeTypeInfo] = &[
    // ------------------------------------------------------------------ 2D
    info(
        "2D",
        "Node2D",
        "A place in the world that other nodes move along with",
        "",
        &[TRANSFORM, VISIBILITY, NODE],
    ),
    info("2D", "Node", "Groups nodes without a place", "", &[NODE]),
    info(
        "2D",
        "Sprite2D",
        "Shows a picture",
        "",
        &[
            TRANSFORM,
            &section(
                "Sprite",
                &[
                    unset("texture", IMAGE),
                    unset("size", Vec2),
                    p("color", Color, "\"#ffffff\""),
                    p("centered", Bool, "true"),
                    p("uv_rect", Sides, "(0, 0, 1, 1)"),
                    p("pixelated", Bool, "true"),
                    unset("normal_map", IMAGE),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "2D",
        "AnimatedSprite2D",
        "Plays pictures from a sprite sheet",
        "",
        &[
            TRANSFORM,
            &section(
                "Sprite",
                &[
                    unset("texture", IMAGE),
                    p("hframes", int(1, 10_000), "1"),
                    p("vframes", int(1, 10_000), "1"),
                    p("animations", Ron, "[]"),
                    unset("size", Vec2),
                    p("color", Color, "\"#ffffff\""),
                    p("centered", Bool, "true"),
                    p("flip_h", Bool, "false"),
                    p("pixelated", Bool, "true"),
                    unset("normal_map", IMAGE),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "2D",
        "ColorRect",
        "A rectangle of one color",
        "",
        &[
            TRANSFORM,
            &section(
                "Rectangle",
                &[
                    p("size", Vec2, "(32, 32)"),
                    p("color", Color, "\"#ffffff\""),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "2D",
        "Circle2D",
        "A disc of one color",
        "",
        &[
            TRANSFORM,
            &section(
                "Circle",
                &[p("radius", LENGTH, "16"), p("color", Color, "\"#ffffff\"")],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "2D",
        "Polygon2D",
        "A filled outline",
        "points: [(0, -32), (32, 32), (-32, 32)]",
        &[
            TRANSFORM,
            &section(
                "Polygon",
                &[p("points", Ron, "[]"), p("color", Color, "\"#ffffff\"")],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "2D",
        "Line2D",
        "A line through points",
        "points: [(0, 0), (100, 0)]",
        &[
            TRANSFORM,
            &section(
                "Line",
                &[
                    p("points", Ron, "[]"),
                    p("width", LENGTH, "10"),
                    p("color", Color, "\"#ffffff\""),
                    p("closed", Bool, "false"),
                    p("joint_mode", Enum(&["Sharp", "Bevel", "Round"]), "Sharp"),
                    p("begin_cap_mode", LINE_CAP, "None"),
                    p("end_cap_mode", LINE_CAP, "None"),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "2D",
        "Label",
        "A line of text, also in the world",
        "text: \"Label\"",
        &[
            TRANSFORM,
            LONG_TEXT,
            FONT_16,
            &section(
                "Look",
                &[
                    p("color", Color, "\"#ffffff\""),
                    p("align", ALIGN, "\"left\""),
                ],
            ),
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "2D",
        "TileMapLayer",
        "A level made of tiles",
        "tile_set: (texture: \"\", tile_size: (16, 16))",
        &[
            TRANSFORM,
            &section(
                "Tiles",
                &[
                    unset("tile_set", Ron),
                    p("map", Ron, "[]"),
                    p("legend", Ron, "{}"),
                    p("map_origin", Ron, "(0, 0)"),
                    p("cells", Ron, "[]"),
                    p("cell_terrains", Ron, "[]"),
                    p("collision_layer", Layers, "1"),
                    p("color", Color, "\"#ffffff\""),
                    p("pixelated", Bool, "true"),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "2D",
        "CPUParticles2D",
        "Sprays particles: smoke, sparks, rain",
        "",
        &[
            TRANSFORM,
            &section(
                "Particles",
                &[
                    p("emitting", Bool, "true"),
                    p("amount", int(1, 100_000), "8"),
                    p("lifetime", float(0.01, 1e6, 0.1), "1"),
                    p("one_shot", Bool, "false"),
                    p("explosiveness", RATIO, "0"),
                    p("lifetime_randomness", RATIO, "0"),
                    p("local_coords", Bool, "false"),
                    p("seed", int(0, u32::MAX as i64), "0"),
                ],
            ),
            &section(
                "Movement",
                &[
                    p("emission", Ron, "Point"),
                    p("direction", Vec2, "(1, 0)"),
                    p("spread", float(0.0, 180.0, 1.0), "45"),
                    p("gravity", Vec2, "(0, 980)"),
                    p("initial_velocity", Range, "(0, 0)"),
                    p("angular_velocity", Range, "(0, 0)"),
                    p("damping", Range, "(0, 0)"),
                ],
            ),
            &section(
                "Look",
                &[
                    unset("texture", IMAGE),
                    p("particle_size", LENGTH, "8"),
                    p("scale_amount", Range, "(1, 1)"),
                    p("scale_end", FACTOR, "1"),
                    p("color", Color, "\"#ffffff\""),
                    unset("color_end", Color),
                    p("pixelated", Bool, "true"),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "2D",
        "Camera2D",
        "Chooses the part of the world on the screen",
        "",
        &[
            TRANSFORM,
            &section(
                "Camera",
                &[
                    p("current", Bool, "true"),
                    p("zoom", Vec2, "(1, 1)"),
                    p("offset", Vec2, "(0, 0)"),
                    p("limit", Sides, "(-10000000, -10000000, 10000000, 10000000)"),
                    p("limit_smoothed", Bool, "false"),
                    unset("position_smoothing_speed", LENGTH),
                    p("drag_horizontal_enabled", Bool, "false"),
                    p("drag_vertical_enabled", Bool, "false"),
                    p("drag_margins", Sides, "(0.2, 0.2, 0.2, 0.2)"),
                ],
            ),
            NODE,
        ],
    ),
    info(
        "2D",
        "CanvasLayer",
        "Keeps its children on the screen, such as a HUD",
        "",
        &[
            &section(
                "Layer",
                &[
                    p("layer", int(-1_000_000, 1_000_000), "1"),
                    p("follow_safe_area", Bool, "false"),
                ],
            ),
            TRANSFORM,
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "2D",
        "Path2D",
        "A curve to move along",
        "curve: [(0, 0), (200, 0)]",
        &[
            TRANSFORM,
            &section(
                "Path",
                &[
                    p("curve", Ron, "[]"),
                    p("bake_interval", float(0.1, 1e6, 1.0), "5"),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "2D",
        "PathFollow2D",
        "Moves its children along the Path2D above it",
        "",
        &[
            &section(
                "Follow",
                &[
                    p("progress", NUMBER, "0"),
                    unset("progress_ratio", RATIO),
                    p("h_offset", NUMBER, "0"),
                    p("v_offset", NUMBER, "0"),
                    p("rotates", Bool, "true"),
                    p("cubic_interp", Bool, "true"),
                    p("looping", Bool, "true"),
                ],
            ),
            TRANSFORM,
            VISIBILITY,
            NODE,
        ],
    ),
    // ------------------------------------------------------------- Physics
    info(
        "Physics",
        "StaticBody2D",
        "A floor or a wall that does not move",
        "shape: Rect(size: (64, 64))",
        &[
            TRANSFORM,
            &section(
                "Collision",
                &[
                    unset("shape", Ron),
                    p("collision_layer", Layers, "1"),
                    p("one_way", Bool, "false"),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "Physics",
        "CharacterBody2D",
        "A body that a script moves, such as the player",
        "shape: Rect(size: (32, 32))",
        &[TRANSFORM, COLLISION, VISIBILITY, NODE],
    ),
    info(
        "Physics",
        "RigidBody2D",
        "A body that falls, rolls and bounces by itself",
        "shape: Rect(size: (32, 32))",
        &[
            TRANSFORM,
            COLLISION,
            &section(
                "Body",
                &[
                    p("mass", float(0.001, 1e6, 0.1), "1"),
                    p("gravity_scale", float(-1e6, 1e6, 0.1), "1"),
                    p("friction", RATIO, "1"),
                    p("bounce", RATIO, "0"),
                    p("linear_velocity", Vec2, "(0, 0)"),
                    p("angular_speed", float(-1e6, 1e6, 0.1), "0"),
                    p("linear_damp", FACTOR, "0"),
                    p("angular_damp", FACTOR, "0"),
                    p("lock_rotation", Bool, "false"),
                    p("freeze", Bool, "false"),
                    p("can_sleep", Bool, "true"),
                    p("contact_monitor", Bool, "false"),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "Physics",
        "Area2D",
        "Notices bodies that enter it",
        "shape: Rect(size: (64, 64))",
        &[
            TRANSFORM,
            COLLISION,
            &section("Area", &[p("monitoring", Bool, "true")]),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "Physics",
        "CollisionPolygon2D",
        "An outline for the body or area above it",
        "points: [(-32, -32), (32, -32), (32, 32), (-32, 32)]",
        &[
            TRANSFORM,
            &section(
                "Polygon",
                &[p("points", Ron, "[]"), p("disabled", Bool, "false")],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "Physics",
        "RayCast2D",
        "Finds what a line hits first",
        "",
        &[
            TRANSFORM,
            &section(
                "Ray",
                &[
                    p("target_position", Vec2, "(0, 50)"),
                    p("enabled", Bool, "true"),
                    p("collision_mask", Layers, "1"),
                    p("exclude_parent", Bool, "true"),
                    p("hit_from_inside", Bool, "false"),
                    p("collide_with_areas", Bool, "false"),
                    p("collide_with_bodies", Bool, "true"),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "Physics",
        "PinJoint2D",
        "Holds two bodies together at a point",
        "",
        &[
            TRANSFORM,
            JOINT,
            &section(
                "Pin",
                &[
                    p("softness", FACTOR, "0"),
                    p("angular_limit_enabled", Bool, "false"),
                    p("angular_limit_lower", float(-1e6, 1e6, 0.1), "0"),
                    p("angular_limit_upper", float(-1e6, 1e6, 0.1), "0"),
                    p("motor_enabled", Bool, "false"),
                    p("motor_target_velocity", float(-1e6, 1e6, 0.1), "0"),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "Physics",
        "DampedSpringJoint2D",
        "A spring between two bodies",
        "",
        &[
            TRANSFORM,
            JOINT,
            &section(
                "Spring",
                &[
                    p("length", LENGTH, "50"),
                    p("rest_length", LENGTH, "0"),
                    p("stiffness", FACTOR, "20"),
                    p("damping", FACTOR, "1"),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "Physics",
        "GrooveJoint2D",
        "Lets a body slide along a line",
        "",
        &[
            TRANSFORM,
            JOINT,
            &section(
                "Groove",
                &[p("length", LENGTH, "50"), p("initial_offset", LENGTH, "25")],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    // ---------------------------------------------------------- Navigation
    info(
        "Navigation",
        "NavigationRegion2D",
        "An area that agents find their way through",
        "outlines: [[(0, 0), (400, 0), (400, 300), (0, 300)]]",
        &[
            TRANSFORM,
            &section(
                "Region",
                &[
                    p("outlines", Ron, "[]"),
                    p("agent_radius", float(0.0, 1e6, 1.0), "10"),
                    p("enabled", Bool, "true"),
                    p("navigation_layers", Layers, "1"),
                    p("enter_cost", FACTOR, "0"),
                    p("travel_cost", FACTOR, "1"),
                    p("bake_on_ready", Bool, "false"),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "Navigation",
        "NavigationAgent2D",
        "Finds the way for the node above it",
        "",
        &[
            &section(
                "Agent",
                &[
                    p("path_desired_distance", LENGTH, "20"),
                    p("target_desired_distance", LENGTH, "10"),
                    p("navigation_layers", Layers, "1"),
                    p("avoidance_enabled", Bool, "false"),
                    p("agent_radius", LENGTH, "10"),
                    p("max_speed", LENGTH, "100"),
                ],
            ),
            NODE,
        ],
    ),
    info(
        "Navigation",
        "NavigationObstacle2D",
        "Something that agents go around",
        "radius: 32",
        &[
            TRANSFORM,
            &section(
                "Obstacle",
                &[
                    p("radius", LENGTH, "0"),
                    p("points", Ron, "[]"),
                    p("avoidance_enabled", Bool, "true"),
                    unset("affect_navigation_mesh", Bool),
                    p("carve_navigation_mesh", Bool, "false"),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    // -------------------------------------------------------------- Lights
    info(
        "Lights",
        "PointLight2D",
        "A lamp",
        "",
        &[
            TRANSFORM,
            &section(
                "Light",
                &[
                    p("enabled", Bool, "true"),
                    p("radius", LENGTH, "128"),
                    p("color", Color, "\"#ffffff\""),
                    p("energy", FACTOR, "1"),
                    p("height", LENGTH, "0"),
                    p("offset", Vec2, "(0, 0)"),
                    unset("texture", IMAGE),
                    p("texture_scale", FACTOR, "1"),
                    p("pixelated", Bool, "true"),
                ],
            ),
            SHADOW,
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "Lights",
        "DirectionalLight2D",
        "The sun or the moon: light from one side",
        "",
        &[
            TRANSFORM,
            &section(
                "Light",
                &[
                    p("enabled", Bool, "true"),
                    p("color", Color, "\"#ffffff\""),
                    p("energy", FACTOR, "1"),
                    p("height", RATIO, "0"),
                    p("max_distance", LENGTH, "10000"),
                ],
            ),
            SHADOW,
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "Lights",
        "LightOccluder2D",
        "Casts shadows",
        "points: [(-16, -16), (16, -16), (16, 16), (-16, 16)]",
        &[
            TRANSFORM,
            &section(
                "Occluder",
                &[
                    p("points", Ron, "[]"),
                    p("closed", Bool, "true"),
                    p(
                        "cull_mode",
                        Enum(&["Disabled", "Clockwise", "CounterClockwise"]),
                        "Disabled",
                    ),
                    p("occluder_light_mask", Layers, "1"),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "Lights",
        "CanvasModulate",
        "Tints the world: how dark the night is",
        "color: \"#404060\"",
        &[COLOR, VISIBILITY, NODE],
    ),
    // ----------------------------------------------------------- Interface
    info(
        "Interface",
        "Button",
        "A button with a text",
        "text: \"Button\"",
        &[
            TRANSFORM,
            TEXT,
            BUTTON,
            FONT_OF_SIZE,
            &section(
                "Colors",
                &[
                    p("color", Color, "\"#3a3f5c\""),
                    p("text_color", Color, "\"#ffffff\""),
                    p("hover_color", Color, "\"#4b5178\""),
                    p("pressed_color", Color, "\"#2a2e44\""),
                    p("toggle_mode", Bool, "false"),
                ],
            ),
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "Interface",
        "CheckBox",
        "A box to check",
        "text: \"CheckBox\"",
        &[
            TRANSFORM,
            TEXT,
            BUTTON,
            FONT_OF_SIZE,
            CHECK_COLORS,
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "Interface",
        "CheckButton",
        "A switch",
        "text: \"CheckButton\"",
        &[
            TRANSFORM,
            TEXT,
            BUTTON,
            FONT_OF_SIZE,
            CHECK_COLORS,
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "Interface",
        "OptionButton",
        "A button that opens a list to choose from",
        "items: [\"First\", \"Second\"]",
        &[
            TRANSFORM,
            &section(
                "Options",
                &[
                    p("items", Ron, "[]"),
                    unset("selected", int(-1, i32::MAX as i64)),
                    p("allow_reselect", Bool, "false"),
                    p("size", Vec2, "(200, 36)"),
                    p("disabled", Bool, "false"),
                ],
            ),
            FONT_OF_SIZE,
            &section(
                "Colors",
                &[
                    p("color", Color, "\"#3a3f5c\""),
                    p("text_color", Color, "\"#ffffff\""),
                ],
            ),
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "Interface",
        "ItemList",
        "A list of texts to select from",
        "items: [\"First\", \"Second\"]",
        &[
            TRANSFORM,
            &section(
                "List",
                &[
                    p("items", Ron, "[]"),
                    p(
                        "select_mode",
                        Enum(&["Single", "Multi", "Toggle"]),
                        "Single",
                    ),
                    p("selected", int(-1, i32::MAX as i64), "-1"),
                    p("allow_reselect", Bool, "false"),
                    p("max_columns", int(0, 10_000), "1"),
                    p("auto_height", Bool, "false"),
                    p("size", Vec2, "(240, 160)"),
                ],
            ),
            FONT_18,
            &section(
                "Colors",
                &[
                    p("color", Color, "\"#23263a\""),
                    p("text_color", Color, "\"#ffffff\""),
                ],
            ),
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "Interface",
        "Tree",
        "A tree of items to fold, select and edit",
        "tree_items: [(text: [\"Root\"], children: [(text: [\"Item\"])])]",
        &[
            TRANSFORM,
            &section(
                "Tree",
                &[
                    p("tree_items", Ron, "[]"),
                    unset("tree_root_item", Ron),
                    p("tree_columns", Ron, "[]"),
                    p("column_titles_visible", Bool, "false"),
                    p("size", Vec2, "(240, 160)"),
                    p("select_mode", Enum(&["Single", "Row", "Multi"]), "Single"),
                    unset("hide_root", Bool),
                    p("hide_folding", Bool, "false"),
                    p("enable_recursive_folding", Bool, "true"),
                    p("allow_reselect", Bool, "false"),
                    p("allow_rmb_select", Bool, "true"),
                    p("scroll_horizontal_enabled", Bool, "true"),
                    p("scroll_vertical_enabled", Bool, "true"),
                    p("pixelated", Bool, "true"),
                ],
            ),
            FONT_18,
            &section(
                "Look",
                &[
                    p("color", Color, "\"#23263a\""),
                    p("text_color", Color, "\"#ffffff\""),
                    p("draw_guides", Bool, "true"),
                    p("draw_relationship_lines", Bool, "false"),
                    unset("title_font", FONT),
                    p("title_msdf", Bool, "false"),
                    p("tree_style", Ron, "{}"),
                ],
            ),
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "Interface",
        "LineEdit",
        "A line of text to type",
        "",
        &[
            TRANSFORM,
            TEXT,
            &section(
                "Input",
                &[
                    p("placeholder_text", Text, "\"\""),
                    p("max_length", int(0, i32::MAX as i64), "0"),
                    p("secret", Bool, "false"),
                    p("editable", Bool, "true"),
                    p("size", Vec2, "(200, 36)"),
                ],
            ),
            FONT_OF_SIZE,
            &section(
                "Colors",
                &[
                    p("color", Color, "\"#1d2033\""),
                    p("text_color", Color, "\"#ffffff\""),
                ],
            ),
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "Interface",
        "TextEdit",
        "Lines of text to type",
        "",
        &[
            TRANSFORM,
            LONG_TEXT,
            &section(
                "Input",
                &[
                    p("placeholder_text", MultilineText, "\"\""),
                    p("editable", Bool, "true"),
                    p("size", Vec2, "(320, 200)"),
                    p("wrap_mode", Enum(&["None", "Boundary"]), "None"),
                    p("scroll_past_end_of_file", Bool, "false"),
                    p("highlight_current_line", Bool, "false"),
                    p("draw_line_numbers", Bool, "false"),
                    p("tab_size", int(1, 64), "4"),
                    p("line_spacing", float(-1000.0, 1000.0, 1.0), "4"),
                    p("empty_selection_clipboard_enabled", Bool, "true"),
                ],
            ),
            FONT_18,
            &section(
                "Colors",
                &[
                    p("color", Color, "\"#1d2033\""),
                    p("text_color", Color, "\"#ffffff\""),
                    p("readonly_color", Color, "(1, 1, 1, 0.6)"),
                    p("placeholder_color", Color, "(1, 1, 1, 0.4)"),
                    p("selected_text_color", Color, "\"#00000000\""),
                    p("caret_color", Color, "\"#e9f5f3\""),
                    p("selection_color", Color, "(0.16, 0.62, 0.56, 0.55)"),
                    p("current_line_color", Color, "(1, 1, 1, 0.06)"),
                    p("line_number_color", Color, "(1, 1, 1, 0.35)"),
                ],
            ),
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "Interface",
        "RichTextLabel",
        "Text with colors, sizes and links (BBCode)",
        "text: \"Text\", bbcode_enabled: true",
        &[
            TRANSFORM,
            LONG_TEXT,
            &section(
                "Rich text",
                &[
                    p("bbcode_enabled", Bool, "false"),
                    p("size", Vec2, "(300, 100)"),
                    p("fit_content", Bool, "false"),
                    p("autowrap", Bool, "true"),
                    p("align", ALIGN, "\"left\""),
                    p("line_separation", float(-1000.0, 1000.0, 1.0), "0"),
                    p("visible_characters", int(-1, i32::MAX as i64), "-1"),
                    p("color", Color, "\"#ffffff\""),
                ],
            ),
            FONT_16,
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "Interface",
        "HSlider",
        "A number to drag",
        "",
        &[
            TRANSFORM,
            &section(
                "Slider",
                &[
                    p("min_value", float(-1e12, 1e12, 1.0), "0"),
                    p("max_value", float(-1e12, 1e12, 1.0), "100"),
                    p("step", float(0.0, 1e12, 1.0), "1"),
                    unset("value", float(-1e12, 1e12, 1.0)),
                    p("size", Vec2, "(200, 24)"),
                    p("color", Color, "\"#2a9d8f\""),
                ],
            ),
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "Interface",
        "ProgressBar",
        "Shows how far something is",
        "value: 50",
        &[
            TRANSFORM,
            &section(
                "Progress",
                &[
                    p("min_value", float(-1e12, 1e12, 1.0), "0"),
                    p("max_value", float(-1e12, 1e12, 1.0), "100"),
                    p("step", float(0.0, 1e12, 0.01), "0.01"),
                    unset("value", float(-1e12, 1e12, 1.0)),
                    p("show_percentage", Bool, "true"),
                    p(
                        "fill_mode",
                        Enum(&["BeginToEnd", "EndToBegin", "TopToBottom", "BottomToTop"]),
                        "BeginToEnd",
                    ),
                    p("size", Vec2, "(200, 27)"),
                    p("color", Color, "\"#2a9d8f\""),
                    unset("font", FONT),
                    p("msdf", Bool, "false"),
                ],
            ),
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "Interface",
        "VBoxContainer",
        "Places its children below each other",
        "",
        &[TRANSFORM, CONTAINER, BOX, VISIBILITY, THEME, NODE],
    ),
    info(
        "Interface",
        "HBoxContainer",
        "Places its children beside each other",
        "",
        &[TRANSFORM, CONTAINER, BOX, VISIBILITY, THEME, NODE],
    ),
    info(
        "Interface",
        "MarginContainer",
        "Leaves room around its children",
        "margins: (8, 8, 8, 8)",
        &[TRANSFORM, CONTAINER, VISIBILITY, THEME, NODE],
    ),
    info(
        "Interface",
        "CenterContainer",
        "Places its children in its middle",
        "",
        &[TRANSFORM, CONTAINER, VISIBILITY, THEME, NODE],
    ),
    info(
        "Interface",
        "PanelContainer",
        "A box behind its children",
        "",
        &[
            TRANSFORM,
            &section(
                "Panel",
                &[
                    p("size", Vec2, "(0, 0)"),
                    p("pivot", Vec2, "(0, 0)"),
                    p("color", Color, "(0.08, 0.1, 0.16, 0.85)"),
                    p("margins", Sides, "(16, 16, 16, 16)"),
                ],
            ),
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "Interface",
        "ScrollContainer",
        "Scrolls a child that is larger than it",
        "size: (200, 200)",
        &[
            TRANSFORM,
            CONTAINER,
            &section(
                "Scroll",
                &[
                    p("horizontal_scroll_mode", SCROLL_MODE, "Auto"),
                    p("vertical_scroll_mode", SCROLL_MODE, "Auto"),
                    p("follow_focus", Bool, "false"),
                    p("scroll_deadzone", LENGTH, "0"),
                ],
            ),
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "Interface",
        "TabContainer",
        "Shows one child at a time, with tabs to choose",
        "size: (300, 200)",
        &[
            TRANSFORM,
            &section(
                "Tabs",
                &[
                    p("size", Vec2, "(0, 0)"),
                    p("pivot", Vec2, "(0, 0)"),
                    p("current_tab", int(-1, i32::MAX as i64), "-1"),
                    p("tabs_visible", Bool, "true"),
                    p("tab_titles", Ron, "{}"),
                    p("color", Color, "(0.08, 0.1, 0.16, 0.85)"),
                    p("margins", Sides, "(8, 8, 8, 8)"),
                ],
            ),
            FONT_18,
            VISIBILITY,
            THEME,
            NODE,
        ],
    ),
    info(
        "Interface",
        "TouchScreenButton",
        "A button for fingers that holds an input action",
        "shape: Circle(radius: 48)",
        &[
            TRANSFORM,
            &section(
                "Touch",
                &[
                    unset("shape", Ron),
                    unset("action", Text),
                    p("passby_press", Bool, "false"),
                    p("visibility_mode", VISIBILITY_MODE, "\"always\""),
                ],
            ),
            TEXT,
            FONT_OF_SIZE,
            &section(
                "Look",
                &[
                    unset("texture", IMAGE),
                    p("color", Color, "(1, 1, 1, 0.25)"),
                    p("pressed_color", Color, "(1, 1, 1, 0.5)"),
                    p("text_color", Color, "\"#ffffff\""),
                    p("pixelated", Bool, "true"),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    info(
        "Interface",
        "TouchJoystick",
        "A joystick for a finger that drives input actions",
        "actions: (\"ui_left\", \"ui_right\", \"ui_up\", \"ui_down\")",
        &[
            TRANSFORM,
            &section(
                "Joystick",
                &[
                    unset("actions", Ron),
                    p("radius", LENGTH, "64"),
                    unset("knob_radius", LENGTH),
                    p("deadzone", RATIO, "0.2"),
                    p("visibility_mode", VISIBILITY_MODE, "\"always\""),
                    p("color", Color, "(1, 1, 1, 0.18)"),
                    p("knob_color", Color, "(1, 1, 1, 0.45)"),
                ],
            ),
            VISIBILITY,
            NODE,
        ],
    ),
    // ----------------------------------------------------------- Animation
    info(
        "Animation",
        "AnimationPlayer",
        "Changes properties of other nodes over time",
        "",
        &[
            &section(
                "Animation",
                &[
                    p("library", Ron, "{}"),
                    unset("autoplay", Text),
                    p("root_node", NodePath, "\"..\""),
                    p("speed_scale", float(-1000.0, 1000.0, 0.1), "1"),
                    p("process_callback", PROCESS, "Idle"),
                ],
            ),
            NODE,
        ],
    ),
    info(
        "Animation",
        "AnimationTree",
        "Blends animations and switches between them",
        "",
        &[
            &section(
                "Animation",
                &[
                    unset("tree_root", Ron),
                    unset("anim_player", NodePath),
                    p("parameters", Ron, "{}"),
                    p("active", Bool, "true"),
                    p("deterministic", Bool, "true"),
                    p("library", Ron, "{}"),
                    p("root_node", NodePath, "\"..\""),
                    p("process_callback", PROCESS, "Idle"),
                ],
            ),
            NODE,
        ],
    ),
    info(
        "Animation",
        "Timer",
        "Emits a signal after a while",
        "",
        &[
            &section(
                "Timer",
                &[
                    p("wait_time", float(0.001, 1e6, 0.1), "1"),
                    p("one_shot", Bool, "false"),
                    p("autostart", Bool, "false"),
                ],
            ),
            NODE,
        ],
    ),
    // --------------------------------------------------------------- Audio
    info(
        "Audio",
        "AudioStreamPlayer",
        "Plays a sound or music",
        "",
        &[SOUND_PLAYER, NODE],
    ),
    info(
        "Audio",
        "AudioStreamPlayer2D",
        "Plays a sound that comes from its place",
        "",
        &[
            TRANSFORM,
            SOUND_PLAYER,
            &section(
                "Distance",
                &[
                    p("max_distance", LENGTH, "2000"),
                    p("attenuation", FACTOR, "1"),
                    p("panning_strength", FACTOR, "1"),
                ],
            ),
            NODE,
        ],
    ),
    info(
        "Audio",
        "AudioListener2D",
        "Hears sounds in place of the screen's middle",
        "",
        &[
            TRANSFORM,
            &section("Listener", &[p("current_listener", Bool, "true")]),
            NODE,
        ],
    ),
    // ------------------------------------------------------------------ 3D
    info(
        "3D",
        "Node3D",
        "A place in the 3D world that other 3D nodes move along with",
        "",
        &[VISIBILITY_3D, NODE],
    ),
    info(
        "3D",
        "Camera3D",
        "The eye in the 3D world",
        "",
        &[VISIBILITY_3D, NODE],
    ),
    info(
        "3D",
        "MeshInstance3D",
        "Shows a mesh: a box, a sphere or another shape",
        "",
        &[VISIBILITY_3D, NODE],
    ),
    info(
        "3D",
        "DirectionalLight3D",
        "A sun: shines on everything from the same side",
        "",
        &[VISIBILITY_3D, NODE],
    ),
    info(
        "3D",
        "OmniLight3D",
        "A lamp: shines to all sides from where it stands",
        "",
        &[VISIBILITY_3D, NODE],
    ),
    info(
        "3D",
        "SpotLight3D",
        "A spotlight: shines in a cone along its -Z",
        "",
        &[VISIBILITY_3D, NODE],
    ),
    info(
        "3D",
        "StaticBody3D",
        "A floor or a wall that stops other 3D bodies",
        "",
        &[VISIBILITY_3D, NODE],
    ),
    info(
        "3D",
        "RigidBody3D",
        "A 3D body that falls, rolls and is pushed",
        "",
        &[VISIBILITY_3D, NODE],
    ),
    info(
        "3D",
        "CharacterBody3D",
        "A 3D body that a script moves: a player, an enemy",
        "",
        &[VISIBILITY_3D, NODE],
    ),
    info(
        "3D",
        "WorldEnvironment",
        "The background of the 3D world and the light from all sides",
        "",
        &[VISIBILITY_3D, NODE],
    ),
];
