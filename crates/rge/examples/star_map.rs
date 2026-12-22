//! Star map — labels in the world that stay sharp at any zoom, with an MSDF
//! font (Godot's `multichannel_signed_distance_field` import option). Switch
//! to the normal font to see the difference: its glyphs are rasterized at the
//! label's size, so they blur when the camera zooms in.
//!
//! Run with: `cargo run --example star_map`
//! Controls: wheel, Q/E or a pinch: zoom · drag or arrows: move · F: MSDF or
//! normal font · R: back to the start · Esc: quit

use rge::prelude::*;

const W: f32 = 1280.0;
const H: f32 = 720.0;
const MIN_ZOOM: f32 = 0.65;
const MAX_ZOOM: f32 = 32.0;
/// Map units per degree of the sky.
const DEGREE: f32 = 7.0;
/// The map is cut open where no constellation is, at this right ascension.
const CUT: f32 = 13.85;
const DECLINATION: (f32, f32) = (-46.0, 70.0);
/// Height of the bar at the bottom.
const BAR: f32 = 64.0;

const SKY: u32 = 0x070b1a;
const LINE: u32 = 0x3b5b92;

/// Bayer letter, name, right ascension (hours), declination (degrees),
/// magnitude (smaller is brighter) and distance in light years.
type Star = (&'static str, &'static str, f32, f32, f32, f32);

struct Constellation {
    name: &'static str,
    meaning: &'static str,
    /// Where its name is written.
    label: (f32, f32),
    stars: &'static [Star],
    lines: &'static [(usize, usize)],
}

#[rustfmt::skip]
const CONSTELLATIONS: &[Constellation] = &[
    Constellation {
        name: "Orion", meaning: "the Hunter", label: (5.62, 14.5),
        stars: &[
            ("α", "Betelgeuse", 5.92, 7.4, 0.5, 550.0), ("β", "Rigel", 5.24, -8.2, 0.13, 860.0),
            ("γ", "Bellatrix", 5.42, 6.35, 1.64, 250.0), ("δ", "Mintaka", 5.53, -0.3, 2.23, 1200.0),
            ("ε", "Alnilam", 5.60, -1.2, 1.69, 2000.0), ("ζ", "Alnitak", 5.68, -1.94, 1.77, 1260.0),
            ("κ", "Saiph", 5.80, -9.67, 2.06, 650.0), ("λ", "Meissa", 5.585, 9.93, 3.33, 1100.0),
        ],
        lines: &[(0, 2), (2, 3), (3, 4), (4, 5), (5, 0), (5, 6), (6, 1), (1, 3), (7, 0), (7, 2)],
    },
    Constellation {
        name: "Canis Major", meaning: "the Greater Dog", label: (7.55, -21.0),
        stars: &[
            ("α", "Sirius", 6.75, -16.7, -1.46, 8.6), ("β", "Mirzam", 6.38, -17.96, 1.98, 490.0),
            ("ε", "Adhara", 6.98, -28.97, 1.5, 430.0), ("δ", "Wezen", 7.14, -26.4, 1.84, 1600.0),
            ("η", "Aludra", 7.40, -29.3, 2.45, 2000.0),
        ],
        lines: &[(1, 0), (0, 3), (3, 2), (3, 4)],
    },
    Constellation {
        name: "Canis Minor", meaning: "the Lesser Dog", label: (7.75, 1.0),
        stars: &[
            ("α", "Procyon", 7.655, 5.22, 0.34, 11.5), ("β", "Gomeisa", 7.45, 8.29, 2.89, 160.0),
        ],
        lines: &[(0, 1)],
    },
    Constellation {
        name: "Gemini", meaning: "the Twins", label: (7.25, 36.5),
        stars: &[
            ("α", "Castor", 7.577, 31.89, 1.58, 51.0), ("β", "Pollux", 7.755, 28.03, 1.14, 34.0),
            ("γ", "Alhena", 6.63, 16.4, 1.93, 110.0), ("ε", "Mebsuta", 6.73, 25.13, 2.98, 840.0),
            ("μ", "Tejat", 6.38, 22.5, 2.87, 230.0), ("δ", "Wasat", 7.335, 21.98, 3.53, 60.0),
        ],
        lines: &[(0, 3), (3, 4), (0, 1), (1, 5), (5, 2)],
    },
    Constellation {
        name: "Taurus", meaning: "the Bull", label: (4.55, 10.5),
        stars: &[
            ("α", "Aldebaran", 4.60, 16.5, 0.86, 65.0), ("β", "Elnath", 5.44, 28.6, 1.65, 134.0),
            ("η", "Alcyone", 3.79, 24.1, 2.87, 440.0), ("ζ", "Tianguan", 5.63, 21.14, 3.0, 440.0),
            ("γ", "Prima Hyadum", 4.33, 15.63, 3.65, 154.0),
        ],
        lines: &[(2, 4), (4, 0), (0, 3), (4, 1)],
    },
    Constellation {
        name: "Auriga", meaning: "the Charioteer", label: (5.55, 50.5),
        stars: &[
            ("α", "Capella", 5.278, 46.0, 0.08, 43.0), ("β", "Menkalinan", 5.99, 44.95, 1.9, 81.0),
            ("θ", "Mahasim", 5.995, 37.2, 2.65, 166.0), ("ι", "Hassaleh", 4.95, 33.17, 2.69, 490.0),
        ],
        lines: &[(0, 1), (1, 2), (3, 0), (2, 3)],
    },
    Constellation {
        name: "Perseus", meaning: "the Hero", label: (3.2, 57.5),
        stars: &[
            ("α", "Mirfak", 3.405, 49.86, 1.79, 510.0), ("β", "Algol", 3.136, 40.96, 2.12, 90.0),
            ("γ", "Al Fakhbir", 3.08, 53.5, 2.93, 240.0), ("ε", "Epsilon Persei", 3.964, 40.0, 2.89, 640.0),
            ("ζ", "Zeta Persei", 3.902, 31.88, 2.85, 750.0),
        ],
        lines: &[(2, 0), (0, 1), (0, 3), (3, 4)],
    },
    Constellation {
        name: "Cassiopeia", meaning: "the Queen", label: (1.0, 52.0),
        stars: &[
            ("α", "Schedar", 0.675, 56.54, 2.24, 228.0), ("β", "Caph", 0.153, 59.15, 2.28, 54.0),
            ("γ", "Gamma Cassiopeiae", 0.945, 60.72, 2.47, 550.0), ("δ", "Ruchbah", 1.43, 60.24, 2.68, 99.0),
            ("ε", "Segin", 1.906, 63.67, 3.37, 410.0),
        ],
        lines: &[(1, 0), (0, 2), (2, 3), (3, 4)],
    },
    Constellation {
        name: "Andromeda", meaning: "the Princess", label: (1.0, 29.5),
        stars: &[
            ("α", "Alpheratz", 0.14, 29.09, 2.06, 97.0), ("β", "Mirach", 1.162, 35.62, 2.05, 197.0),
            ("γ", "Almach", 2.065, 42.33, 2.26, 350.0),
        ],
        lines: &[(0, 1), (1, 2)],
    },
    Constellation {
        name: "Pegasus", meaning: "the Winged Horse", label: (23.6, 21.5),
        stars: &[
            ("α", "Markab", 23.08, 15.2, 2.49, 133.0), ("β", "Scheat", 23.063, 28.08, 2.42, 196.0),
            ("γ", "Algenib", 0.22, 15.18, 2.83, 390.0), ("ε", "Enif", 21.736, 9.875, 2.39, 690.0),
            // Alpheratz, drawn by Andromeda: magnitude 99 hides it.
            ("", "", 0.14, 29.09, 99.0, 0.0),
        ],
        lines: &[(3, 0), (0, 1), (0, 2), (2, 4), (4, 1)],
    },
    Constellation {
        name: "Ursa Major", meaning: "the Great Bear", label: (12.2, 64.0),
        stars: &[
            ("α", "Dubhe", 11.062, 61.75, 1.79, 123.0), ("β", "Merak", 11.03, 56.38, 2.37, 80.0),
            ("γ", "Phecda", 11.897, 53.69, 2.44, 83.0), ("δ", "Megrez", 12.257, 57.03, 3.31, 81.0),
            ("ε", "Alioth", 12.90, 55.96, 1.77, 83.0), ("ζ", "Mizar", 13.399, 54.93, 2.04, 83.0),
            ("η", "Alkaid", 13.79, 49.3, 1.86, 104.0),
        ],
        lines: &[(0, 1), (1, 2), (2, 3), (3, 0), (3, 4), (4, 5), (5, 6)],
    },
    Constellation {
        name: "Leo", meaning: "the Lion", label: (10.95, 26.5),
        stars: &[
            ("α", "Regulus", 10.139, 11.97, 1.4, 79.0), ("γ", "Algieba", 10.333, 19.84, 2.08, 130.0),
            ("β", "Denebola", 11.818, 14.57, 2.14, 36.0), ("δ", "Zosma", 11.235, 20.52, 2.56, 58.0),
            ("θ", "Chertan", 11.237, 15.43, 3.32, 165.0), ("ζ", "Adhafera", 10.278, 23.42, 3.44, 270.0),
            ("ε", "Algenubi", 9.764, 23.77, 2.98, 250.0),
        ],
        lines: &[(0, 1), (1, 5), (5, 6), (1, 3), (3, 2), (2, 4), (4, 0), (3, 4)],
    },
    Constellation {
        name: "Virgo", meaning: "the Maiden", label: (12.6, -7.5),
        stars: &[
            ("α", "Spica", 13.42, -11.16, 0.97, 250.0), ("γ", "Porrima", 12.694, -1.45, 2.74, 38.0),
            ("ε", "Vindemiatrix", 13.036, 10.96, 2.83, 110.0),
        ],
        lines: &[(0, 1), (1, 2)],
    },
    Constellation {
        name: "Boötes", meaning: "the Herdsman", label: (14.9, 45.0),
        stars: &[
            ("α", "Arcturus", 14.261, 19.18, -0.05, 37.0), ("ε", "Izar", 14.75, 27.07, 2.35, 200.0),
            ("γ", "Seginus", 14.535, 38.31, 3.03, 87.0), ("β", "Nekkar", 15.032, 40.39, 3.5, 225.0),
            ("δ", "Princeps", 15.258, 33.31, 3.47, 122.0), ("η", "Muphrid", 13.911, 18.4, 2.68, 37.0),
        ],
        lines: &[(5, 0), (0, 1), (1, 4), (4, 3), (3, 2), (2, 0)],
    },
    Constellation {
        name: "Scorpius", meaning: "the Scorpion", label: (17.35, -28.0),
        stars: &[
            ("α", "Antares", 16.49, -26.43, 1.06, 550.0), ("δ", "Dschubba", 16.005, -22.62, 2.29, 440.0),
            ("β", "Acrab", 16.09, -19.8, 2.56, 400.0), ("λ", "Shaula", 17.56, -37.1, 1.62, 570.0),
            ("θ", "Sargas", 17.622, -43.0, 1.86, 300.0), ("ε", "Larawag", 16.836, -34.29, 2.29, 64.0),
        ],
        lines: &[(2, 1), (1, 0), (0, 5), (5, 4), (4, 3)],
    },
    Constellation {
        name: "Lyra", meaning: "the Lyre", label: (18.3, 44.5),
        stars: &[
            ("α", "Vega", 18.616, 38.78, 0.03, 25.0), ("β", "Sheliak", 18.835, 33.36, 3.52, 960.0),
            ("γ", "Sulafat", 18.982, 32.69, 3.25, 620.0),
        ],
        lines: &[(0, 1), (1, 2), (2, 0)],
    },
    Constellation {
        name: "Cygnus", meaning: "the Swan", label: (20.3, 51.5),
        stars: &[
            ("α", "Deneb", 20.69, 45.28, 1.25, 2600.0), ("γ", "Sadr", 20.37, 40.26, 2.23, 1800.0),
            ("β", "Albireo", 19.512, 27.96, 3.05, 430.0), ("ε", "Aljanah", 20.77, 33.97, 2.48, 73.0),
            ("δ", "Fawaris", 19.75, 45.13, 2.87, 165.0),
        ],
        lines: &[(0, 1), (1, 2), (4, 1), (1, 3)],
    },
    Constellation {
        name: "Aquila", meaning: "the Eagle", label: (19.55, 3.0),
        stars: &[
            ("α", "Altair", 19.846, 8.87, 0.76, 16.7), ("γ", "Tarazed", 19.77, 10.61, 2.72, 395.0),
            ("β", "Alshain", 19.92, 6.41, 3.71, 44.7), ("ζ", "Okab", 19.09, 13.86, 2.99, 83.0),
        ],
        lines: &[(3, 1), (1, 0), (0, 2)],
    },
];

/// Where a point of the sky is on the map. Seen from below, right ascension
/// grows to the left.
fn on_map(right_ascension: f32, declination: f32) -> Vec2 {
    let hours = if right_ascension > CUT {
        right_ascension - 24.0
    } else {
        right_ascension
    };
    // A bit narrower than square, so that the figures keep their shape.
    vec2(-hours * 15.0 * 0.85, -declination) * DEGREE
}

/// The corners of the map.
fn sky() -> (Vec2, Vec2) {
    (
        on_map(CUT, DECLINATION.1),
        on_map(CUT + 0.001, DECLINATION.0),
    )
}

fn start_view() -> (Vec2, f32) {
    (on_map(5.6, 13.0), 1.0)
}

/// Moves the camera and switches the fonts.
struct Map {
    /// Where the zoom is going; the camera follows smoothly.
    zoom: f32,
    /// The world position under the mouse while dragging.
    grabbed: Option<Vec2>,
    /// Distance between two fingers in the last frame.
    pinch: Option<f32>,
    msdf: bool,
}

impl Map {
    fn show_fonts(&self, ctx: &mut Ctx) {
        let font = if self.msdf {
            ctx.tree.fonts.msdf(FontId::DEFAULT)
        } else {
            FontId::DEFAULT
        };
        for id in ctx.tree.get_nodes_in_group("map_text") {
            if let Some(NodeKind::Label { font: f, .. }) =
                ctx.tree.node_mut(id).map(|n| &mut n.kind)
            {
                *f = font;
            }
        }
        let name = if self.msdf { "MSDF" } else { "normal" };
        ctx.set_text("Hud/Font", format!("Labels: {name} font"));
        let hint = if self.msdf {
            "Drawn from distance fields: sharp at any zoom"
        } else {
            "Rasterized at the label's size: blurry when zoomed in"
        };
        ctx.set_text("Hud/Why", hint);
    }
}

impl Script for Map {
    fn ready(&mut self, ctx: &mut Ctx) {
        let button = ctx.get_node("Hud/Switch").expect("a button");
        ctx.connect(button, "pressed", "switch_font");
        self.show_fonts(ctx);
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, _args: &[Variant]) {
        if method == "switch_font" {
            self.msdf = !self.msdf;
            self.show_fonts(ctx);
        }
    }

    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        if ctx.input().is_action_just_pressed("switch_font") {
            self.msdf = !self.msdf;
            self.show_fonts(ctx);
        }
        let camera = ctx.get_node("Camera").expect("a camera");
        let (mut center, mut zoom) = (ctx.global_position(), 1.0);
        if let Some(c) = ctx.tree.camera_mut(camera) {
            zoom = c.zoom.x;
        }
        if let Some(n) = ctx.tree.node(camera) {
            center = n.transform.position;
        }
        let view = ctx.tree.viewport_size();
        let input = ctx.input();

        // Two fingers zoom towards the point between them, the mouse to itself.
        let mut focus = input.mouse_position();
        let fingers: Vec<Vec2> = input.touches().iter().map(|t| t.position).collect();
        if let [a, b] = fingers[..] {
            let distance = a.distance(b).max(1.0);
            if let Some(last) = self.pinch {
                self.zoom *= distance / last;
                zoom = self.zoom;
            }
            self.pinch = Some(distance);
            focus = (a + b) * 0.5;
        } else {
            self.pinch = None;
        }
        let keys = input.get_axis("zoom_out", "zoom_in");
        let wheel = input.wheel_delta().y + input.wheel_pixel_delta().y / 60.0;
        self.zoom *= 1.2f32.powf(wheel) * 4.0f32.powf(keys * delta);
        self.zoom = self.zoom.clamp(MIN_ZOOM, MAX_ZOOM);

        // What is under the mouse stays there while the zoom changes.
        let offset = focus - view * 0.5;
        let under = center + offset / zoom;
        zoom *= (self.zoom / zoom).powf(1.0 - (-14.0 * delta).exp());
        center = under - offset / zoom;

        // Dragging keeps hold of the grabbed place.
        if input.is_mouse_button_just_pressed(MouseButton::Left) && focus.y < view.y - BAR {
            self.grabbed = Some(under);
        }
        if !input.is_mouse_button_pressed(MouseButton::Left) || fingers.len() > 1 {
            self.grabbed = None;
        }
        if let Some(grabbed) = self.grabbed {
            center = grabbed - offset / zoom;
        }
        let keys = input.get_vector("ui_left", "ui_right", "ui_up", "ui_down");
        center += keys * 500.0 * delta / zoom;
        if input.is_action_just_pressed("reset") {
            (center, self.zoom) = start_view();
            zoom = self.zoom;
        }
        let (min, max) = sky();
        center = center.clamp(min, max);

        if let Some(c) = ctx.tree.camera_mut(camera) {
            c.zoom = Vec2::splat(zoom);
        }
        if let Some(n) = ctx.tree.node_mut(camera) {
            n.transform.position = center;
        }
        // Stars and lines grow slower than the map, and the small print only
        // shows once it can be read.
        for id in ctx.tree.get_nodes_in_group("star") {
            if let Some(n) = ctx.tree.node_mut(id) {
                n.transform.scale = Vec2::splat(zoom.powf(-0.6));
            }
        }
        for id in ctx.tree.get_nodes_in_group("line") {
            if let Some(NodeKind::Line2D(l)) = ctx.tree.node_mut(id).map(|n| &mut n.kind) {
                l.width = zoom.powf(-0.6);
            }
        }
        for id in ctx.tree.get_nodes_in_group("details") {
            if let Some(n) = ctx.tree.node_mut(id) {
                n.visible = zoom > 3.0;
            }
        }
        ctx.set_text("Hud/Zoom", format!("{zoom:.1}x"));
    }
}

fn text(name: &str, text: impl Into<String>, size: f32, color: Color) -> Node {
    Node::label(name, text, size, color).with_group("map_text")
}

/// Where a star's name goes: below and to the right, unless a neighbour's
/// name is there.
fn name_place(name: &str) -> (HAlign, Vec2) {
    match name {
        "Betelgeuse" | "Alnitak" | "Sirius" | "Epsilon Persei" | "Ruchbah" | "Muphrid" => {
            (HAlign::Right, vec2(-6.0, 1.0))
        }
        "Aldebaran" => (HAlign::Right, vec2(-6.0, -13.0)),
        "Mintaka" | "Gamma Cassiopeiae" => (HAlign::Left, vec2(6.0, -13.0)),
        _ => (HAlign::Left, vec2(6.0, 1.0)),
    }
}

/// Roughly the color of the brighter stars.
fn star_color(name: &str) -> Color {
    match name {
        "Betelgeuse" | "Antares" | "Aldebaran" | "Arcturus" => Color::hex(0xffb38a),
        "Pollux" | "Capella" | "Dubhe" | "Enif" | "Schedar" | "Scheat" => Color::hex(0xffe0ae),
        "Rigel" | "Bellatrix" | "Spica" | "Alnitak" | "Alnilam" | "Mintaka" => Color::hex(0xb4ccff),
        _ => Color::hex(0xf2f5ff),
    }
}

fn constellation(c: &Constellation) -> Node {
    let mut lines = Node::node2d("Lines");
    for (i, (a, b)) in c.lines.iter().enumerate() {
        let ends = [a, b].map(|s| on_map(c.stars[*s].2, c.stars[*s].3));
        lines = lines.with_child(
            Node::line(format!("Line{i}"), ends.to_vec(), 1.0, Color::hex(LINE)).with_group("line"),
        );
    }
    let mut stars = Node::node2d("Stars");
    // Above all the stars, so that no glow covers a neighbour's name.
    let mut names = Node::node2d("Names");
    for (letter, name, ra, dec, magnitude, distance) in c.stars {
        if *magnitude > 90.0 {
            continue;
        }
        let radius = 1.6 + (4.0 - magnitude).max(0.0) * 0.75;
        let color = star_color(name);
        let details = format!("magnitude {magnitude} · {distance} light years");
        let at = on_map(*ra, *dec);
        let (align, offset) = name_place(name);
        stars = stars.with_child(Node::node2d(*name).with_position(at).with_children([
            Node::circle("Glow", radius * 2.2, color.with_alpha(0.12)).with_group("star"),
            Node::circle("Star", radius, color).with_group("star"),
        ]));
        names = names.with_child(
            Node::node2d(*name).with_position(at).with_children([
                text(
                    "Name",
                    format!("{letter} {name}"),
                    9.0,
                    Color::hex(0xb9c4de),
                )
                .with_align(align)
                .with_position(offset),
                text("Details", details, 2.5, Color::hex(0x8492b3))
                    .with_align(align)
                    .with_position(offset + vec2(0.0, 10.6))
                    .with_group("details"),
            ]),
        );
    }
    let at = on_map(c.label.0, c.label.1);
    Node::node2d(c.name).with_children([
        lines,
        stars,
        names,
        text("Name", c.name, 20.0, Color::hex(0x7fb2ff))
            .with_align(HAlign::Center)
            .with_position(at + vec2(0.0, -14.0)),
        text("Meaning", c.meaning, 7.0, Color::hex(0x5f82bd))
            .with_align(HAlign::Center)
            .with_position(at + vec2(0.0, 9.0)),
    ])
}

/// Faint nameless stars, and a grid of hours and degrees.
fn background() -> Node {
    let (min, max) = sky();
    let mut root = Node::node2d("Background");
    let grid = Color::hex(0x141d38);
    for hour in 0..24 {
        let x = on_map(hour as f32, 0.0).x;
        root = root.with_children([
            Node::line(
                format!("Hour{hour}"),
                vec![vec2(x, min.y), vec2(x, max.y)],
                1.0,
                grid,
            )
            .with_group("line"),
            text(
                &format!("H{hour}"),
                format!("{hour}h"),
                6.0,
                Color::hex(0x4a5a86),
            )
            .with_position(vec2(x + 2.0, 0.0)),
        ]);
    }
    for i in -2..=3 {
        let y = on_map(0.0, i as f32 * 20.0).y;
        let ends = vec![vec2(min.x, y), vec2(max.x, y)];
        root =
            root.with_child(Node::line(format!("Degrees{i}"), ends, 1.0, grid).with_group("line"));
    }
    let mut seed = 0x2545_f491u32;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % 10_000) as f32 / 10_000.0
    };
    for i in 0..500 {
        let at = min + (max - min) * vec2(random(), random());
        let color = Color::hex(0xc8d4ff).with_alpha(0.15 + 0.4 * random());
        root = root.with_child(
            Node::circle(format!("Dust{i}"), 0.5 + 0.6 * random(), color)
                .with_position(at)
                .with_group("star"),
        );
    }
    root
}

fn hud() -> Node {
    let dim = Color::hex(0x9aa7c7);
    Node::canvas_layer("Hud", 1).with_children([
        Node::rect(
            "Bar",
            vec2(8000.0, BAR),
            Color::hex(0x0d1430).with_alpha(0.92),
        )
        .with_anchor(vec2(0.0, 1.0))
        .with_position(vec2(-2000.0, -BAR)),
        Node::label("Font", "", 20.0, Color::hex(0xffd166))
            .with_anchor(vec2(0.0, 1.0))
            .with_position(vec2(20.0, -BAR + 8.0)),
        Node::label("Why", "", 15.0, dim)
            .with_anchor(vec2(0.0, 1.0))
            .with_position(vec2(20.0, -BAR + 35.0)),
        Node::button("Switch", "Switch font (F)", vec2(190.0, 40.0))
            .with_anchor(vec2(0.5, 1.0))
            .with_position(vec2(-95.0, -BAR + 12.0)),
        Node::label("Zoom", "", 20.0, Color::hex(0xffd166))
            .with_align(HAlign::Right)
            .with_anchor(vec2(1.0, 1.0))
            .with_position(vec2(-20.0, -BAR + 8.0)),
        Node::label(
            "Help",
            "wheel or Q/E: zoom · drag: move · R: reset",
            15.0,
            dim,
        )
        .with_align(HAlign::Right)
        .with_anchor(vec2(1.0, 1.0))
        .with_position(vec2(-20.0, -BAR + 35.0)),
    ])
}

fn main() {
    let config = AppConfig::new("RGE Star Map")
        .with_size(W as u32, H as u32)
        .with_stretch(ContentScale::canvas_items(W, H));
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(SKY);
        tree.input.add_action("zoom_in", [Key::E]);
        tree.input.add_action("zoom_out", [Key::Q]);
        tree.input.add_action("switch_font", [Key::F]);
        tree.input.add_action("reset", [Key::R]);
        let (center, zoom) = start_view();
        let root = tree.root();
        tree.add_child(
            root,
            Node::node2d("Map")
                .with_script(Map {
                    zoom,
                    grabbed: None,
                    pinch: None,
                    msdf: true,
                })
                .with_children([
                    Node::camera("Camera").with_position(center),
                    background(),
                    Node::node2d("Constellations")
                        .with_children(CONSTELLATIONS.iter().map(constellation)),
                    hud(),
                ]),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
