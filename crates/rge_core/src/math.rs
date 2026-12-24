use glam::{Affine2, Vec2};

/// An axis-aligned rectangle: a top-left `position` and a `size` (Godot's `Rect2`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect2 {
    pub position: Vec2,
    pub size: Vec2,
}

impl Rect2 {
    pub const fn new(position: Vec2, size: Vec2) -> Self {
        Self { position, size }
    }

    /// The bottom-right corner.
    pub fn end(&self) -> Vec2 {
        self.position + self.size
    }

    pub fn center(&self) -> Vec2 {
        self.position + self.size * 0.5
    }

    /// Whether `p` is inside (the start edges count, the end edges do not).
    pub fn has_point(&self, p: Vec2) -> bool {
        p.x >= self.position.x && p.y >= self.position.y && p.x < self.end().x && p.y < self.end().y
    }

    /// The overlap of two rectangles (zero-sized when they do not overlap).
    pub fn intersection(&self, other: &Rect2) -> Rect2 {
        let start = self.position.max(other.position);
        let end = self.end().min(other.end());
        Rect2::new(start, (end - start).max(Vec2::ZERO))
    }

    /// The rectangle grown by `by` on every side (shrunk when negative).
    pub fn grow(&self, by: f32) -> Rect2 {
        Rect2::new(
            self.position - Vec2::splat(by),
            self.size + Vec2::splat(2.0 * by),
        )
    }
}

/// An RGBA color in sRGB space with components in `0.0..=1.0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const WHITE: Color = Color::rgb(1.0, 1.0, 1.0);
    pub const BLACK: Color = Color::rgb(0.0, 0.0, 0.0);
    pub const RED: Color = Color::rgb(1.0, 0.0, 0.0);
    pub const GREEN: Color = Color::rgb(0.0, 1.0, 0.0);
    pub const BLUE: Color = Color::rgb(0.0, 0.0, 1.0);
    pub const YELLOW: Color = Color::rgb(1.0, 1.0, 0.0);
    pub const TRANSPARENT: Color = Color::rgba(0.0, 0.0, 0.0, 0.0);

    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    /// A color from hue (0..1, wrapping), saturation and value (Godot's `Color.from_hsv`).
    pub fn from_hsv(h: f32, s: f32, v: f32) -> Self {
        let h = h.rem_euclid(1.0) * 6.0;
        let c = v * s;
        let x = c * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        Self::rgb(r + m, g + m, b + m)
    }

    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Builds a color from a `0xRRGGBB` hex value.
    pub const fn hex(rgb: u32) -> Self {
        Self::rgb(
            ((rgb >> 16) & 0xff) as f32 / 255.0,
            ((rgb >> 8) & 0xff) as f32 / 255.0,
            (rgb & 0xff) as f32 / 255.0,
        )
    }

    /// From `"#rrggbb"` or `"#rrggbbaa"`, as scene files have it.
    pub(crate) fn from_text(text: &str) -> Option<Self> {
        let hex = text.trim_start_matches('#');
        if !hex.is_ascii() || (hex.len() != 6 && hex.len() != 8) {
            return None;
        }
        let part = |i: usize| {
            let part = u8::from_str_radix(hex.get(i..i + 2)?, 16);
            part.ok().map(|v| v as f32 / 255.0)
        };
        let a = if hex.len() == 8 { part(6)? } else { 1.0 };
        Some(Self::rgba(part(0)?, part(2)?, part(4)?, a))
    }

    /// Mixes toward black by `amount` (0..1), like Godot's `Color.darkened`.
    pub fn darkened(self, amount: f32) -> Color {
        let k = 1.0 - amount.clamp(0.0, 1.0);
        Color::rgba(self.r * k, self.g * k, self.b * k, self.a)
    }

    /// Mixes toward white by `amount` (0..1), like Godot's `Color.lightened`.
    pub fn lightened(self, amount: f32) -> Color {
        let k = amount.clamp(0.0, 1.0);
        Color::rgba(
            self.r + (1.0 - self.r) * k,
            self.g + (1.0 - self.g) * k,
            self.b + (1.0 - self.b) * k,
            self.a,
        )
    }

    /// Linear blend from `self` (t = 0) to `to` (t = 1), Godot's `Color.lerp`.
    pub fn lerp(self, to: Color, t: f32) -> Color {
        Color::rgba(
            self.r + (to.r - self.r) * t,
            self.g + (to.g - self.g) * t,
            self.b + (to.b - self.b) * t,
            self.a + (to.a - self.a) * t,
        )
    }

    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// Converts to linear space, which is what the GPU blends in.
    pub fn to_linear(self) -> [f32; 4] {
        fn lin(c: f32) -> f32 {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        [lin(self.r), lin(self.g), lin(self.b), self.a]
    }
}

impl std::ops::Mul for Color {
    type Output = Color;

    /// Component-wise multiply, used for tinting (`modulate`).
    fn mul(self, o: Color) -> Color {
        Color::rgba(self.r * o.r, self.g * o.g, self.b * o.b, self.a * o.a)
    }
}

impl Default for Color {
    fn default() -> Self {
        Color::WHITE
    }
}

/// Position, rotation (radians) and scale of a 2D node, relative to its parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform2D {
    pub position: Vec2,
    pub rotation: f32,
    pub scale: Vec2,
}

impl Transform2D {
    pub const IDENTITY: Transform2D = Transform2D {
        position: Vec2::ZERO,
        rotation: 0.0,
        scale: Vec2::ONE,
    };

    pub fn from_position(position: Vec2) -> Self {
        Self {
            position,
            ..Self::IDENTITY
        }
    }

    pub fn to_affine(&self) -> Affine2 {
        Affine2::from_scale_angle_translation(self.scale, self.rotation, self.position)
    }
}

impl Default for Transform2D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_color() {
        let c = Color::hex(0xff8000);
        assert_eq!(c.r, 1.0);
        assert!((c.g - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(c.b, 0.0);
    }

    #[test]
    fn linear_conversion_keeps_extremes() {
        assert_eq!(Color::WHITE.to_linear(), [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(Color::BLACK.to_linear(), [0.0, 0.0, 0.0, 1.0]);
    }
}
