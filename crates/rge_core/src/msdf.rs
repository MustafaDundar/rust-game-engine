//! Multichannel signed distance fields of glyphs, for fonts that stay sharp
//! at any size (Godot's `multichannel_signed_distance_field` import option).
//!
//! A distance field stores how far each texel is from the glyph's outline
//! instead of how much of it is covered, so it can be enlarged and still give
//! a crisp edge. One channel rounds off corners; three channels, each seeing
//! only some of the edges, keep them: the outline is where the *median* of
//! the three crosses one half (Viktor Chlumsky's method).
//!
//! How a field is made:
//! 1. The outline comes from ttf-parser; its curves are cut into lines so
//!    short that the difference is far below what the field can show.
//! 2. Overlapping contours are merged, so no edge runs inside the glyph.
//! 3. The outline is split at its corners, and the parts get two of the three
//!    channels each, so that neighbors at a corner share only one.
//! 4. Every line writes its distance into the texels near it, which is what
//!    makes this fast enough for builds without optimization: far texels are
//!    just "inside" or "outside".
//! 5. Where interpolating the channels between texels would put the edge in
//!    the wrong place, they fall back to the plain distance (kept in alpha).

use i_overlay::core::{fill_rule::FillRule, overlay::Overlay, overlay_rule::OverlayRule};
use i_overlay::i_float::int::point::IntPoint;

/// Size in pixels at which the fields are made, Godot's default `msdf_size`.
pub const MSDF_SIZE: f32 = 48.0;

/// Width in texels of the band around the outline that holds distances
/// (Godot's `msdf_pixel_range`). Godot's default of 16 leaves room for wide
/// outlines, which have fields of their own here; 8 packs more glyphs into a
/// texture, gives distances twice the precision and still antialiases text a
/// sixth of [`MSDF_SIZE`] tall.
pub const MSDF_PIXEL_RANGE: f32 = 8.0;

/// What a field is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FieldKind {
    /// The glyph itself, and outlines a few texels wide.
    Glyph,
    /// Wide outlines: half the size, with distances far beyond the glyph.
    /// These are round and smooth, so one channel is enough.
    Outline,
}

impl FieldKind {
    /// Pixels per em.
    pub fn size(self) -> f32 {
        match self {
            Self::Glyph => MSDF_SIZE,
            Self::Outline => MSDF_SIZE * 0.5,
        }
    }

    /// Width of the band around the outline that holds distances, in texels.
    pub fn range(self) -> f32 {
        match self {
            Self::Glyph => MSDF_PIXEL_RANGE,
            Self::Outline => 32.0,
        }
    }
}

/// Curves are cut so that lines are at most this far off, in texels.
const FLATNESS: f32 = 0.015;
/// ... and turn at most this much from one line to the next, in radians.
const MAX_TURN: f32 = 0.3;
/// Outlines turning by more than this (the sine of it) have a corner.
const CORNER_SINE: f32 = 0.2;
/// Contours closer than this touch, in texels.
const TOUCH: f32 = 1e-3;
/// A contour turning back closer to itself than this (the sine) has a slit.
const FOLD_SINE: f32 = 0.005;
/// How far off the edge may be before the plain distance is tried, in texels.
const TOLERANCE: f32 = 0.2;
/// Distances below this look like an edge when they should be `CLEAR` of one.
const FAINT: f32 = 0.1;
const CLEAR: f32 = 0.35;
/// The space between four texels is checked at this many points each way, or
/// at more where all four agree and only the channels between them may not.
const CHECKS: usize = 3;
const FINE_CHECKS: usize = 6;

/// The distance field of one glyph.
pub(crate) struct Field {
    /// Top-left texel relative to the pen on the baseline, y down.
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    /// Three distance channels and the plain distance in alpha: 0 is
    /// half the range outside, 255 half the range inside. (Fields of
    /// [`FieldKind::Outline`] have the plain distance everywhere.)
    pub pixels: Vec<u8>,
}

/// Makes the field of a glyph. `None` if it has no outline (a space).
pub(crate) fn generate(font: &[u8], glyph: u16, kind: FieldKind) -> Option<Field> {
    let face = ttf_parser::Face::parse(font, 0).ok()?;
    let mut outline = Outline::new(kind.size() / f32::from(face.units_per_em().max(1)));
    face.outline_glyph(ttf_parser::GlyphId(glyph), &mut outline)?;
    outline.field(kind)
}

/// A closed contour of straight lines; `corner[i]` tells whether the outline
/// turns sharply at `points[i]` (as opposed to within a curve).
#[derive(Clone, Debug, Default)]
struct Contour {
    points: Vec<[f32; 2]>,
    corner: Vec<bool>,
}

/// Collects a glyph's outline in texels, y down.
struct Outline {
    scale: f32,
    contours: Vec<Contour>,
    open: Contour,
    /// Directions at the start and the end of the open contour.
    first_dir: [f32; 2],
    last_dir: [f32; 2],
}

fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn length(v: [f32; 2]) -> f32 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

fn is_corner(from: [f32; 2], to: [f32; 2], sine: f32) -> bool {
    let cross = from[0] * to[1] - from[1] * to[0];
    let dot = from[0] * to[0] + from[1] * to[1];
    dot <= 0.0 || cross.abs() > sine * length(from) * length(to)
}

/// Angle between two directions.
fn turn(from: [f32; 2], to: [f32; 2]) -> f32 {
    let cross = from[0] * to[1] - from[1] * to[0];
    let dot = from[0] * to[0] + from[1] * to[1];
    cross.atan2(dot).abs()
}

impl Outline {
    fn new(scale: f32) -> Self {
        Self {
            scale,
            contours: Vec::new(),
            open: Contour::default(),
            first_dir: [0.0; 2],
            last_dir: [0.0; 2],
        }
    }

    fn map(&self, x: f32, y: f32) -> [f32; 2] {
        [x * self.scale, -y * self.scale]
    }

    /// Adds a Bézier curve (or line) from the pen through `rest`.
    fn segment(&mut self, rest: &[[f32; 2]]) {
        let Some(&start) = self.open.points.last() else {
            return;
        };
        let mut p = [start; 4];
        p[1..=rest.len()].copy_from_slice(rest);
        let n = rest.len();
        // Control points can sit on the ends: the tangent then points at the
        // next one that doesn't.
        let away = |v: &[f32; 2]| length(*v) > 1e-4;
        let Some(first) = (1..=n).map(|i| sub(p[i], p[0])).find(away) else {
            return;
        };
        let Some(last) = (0..n).rev().map(|i| sub(p[n], p[i])).find(away) else {
            return;
        };
        if self.open.points.len() == 1 {
            self.first_dir = first;
        } else if let Some(corner) = self.open.corner.last_mut() {
            *corner = is_corner(self.last_dir, first, CORNER_SINE);
        }
        self.last_dir = last;

        // A curve strays from its chords by its second derivative / 8n².
        let bend = |i: usize| {
            length([
                p[i][0] - 2.0 * p[i + 1][0] + p[i + 2][0],
                p[i][1] - 2.0 * p[i + 1][1] + p[i + 2][1],
            ])
        };
        let (steps, turned) = match n {
            2 => ((bend(0) * 0.25 / FLATNESS).sqrt(), turn(first, last)),
            3 => {
                let mid = sub(p[2], p[1]);
                (
                    (bend(0).max(bend(1)) * 0.75 / FLATNESS).sqrt(),
                    turn(first, mid) + turn(mid, last),
                )
            }
            _ => (1.0, 0.0),
        };
        let steps = steps.max(turned / MAX_TURN).ceil().clamp(1.0, 64.0) as usize;
        for i in 1..=steps {
            let at = if i == steps {
                p[n]
            } else {
                let t = i as f32 / steps as f32;
                let s = 1.0 - t;
                let w = match n {
                    2 => [s * s, 2.0 * s * t, t * t, 0.0],
                    _ => [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t],
                };
                [
                    w[0] * p[0][0] + w[1] * p[1][0] + w[2] * p[2][0] + w[3] * p[3][0],
                    w[0] * p[0][1] + w[1] * p[1][1] + w[2] * p[2][1] + w[3] * p[3][1],
                ]
            };
            self.open.points.push(at);
            self.open.corner.push(false);
        }
    }

    fn finish(&mut self) {
        if let (Some(&first), Some(&last)) = (self.open.points.first(), self.open.points.last()) {
            if length(sub(first, last)) > 1e-4 {
                self.segment(&[first]);
            }
            let mut c = std::mem::take(&mut self.open);
            c.points.pop();
            c.corner.pop();
            if c.points.len() >= 3 {
                c.corner[0] = is_corner(self.last_dir, self.first_dir, CORNER_SINE);
                self.contours.push(c);
            }
        }
        self.open = Contour::default();
    }

    fn field(mut self, kind: FieldKind) -> Option<Field> {
        self.finish();
        let mut lo = [f32::MAX; 2];
        let mut hi = [f32::MIN; 2];
        for p in self.contours.iter().flat_map(|c| &c.points) {
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
        if lo[0] > hi[0] {
            return None;
        }
        let range = kind.range();
        let margin = range * 0.5;
        let (left, top) = ((lo[0] - margin).floor(), (lo[1] - margin).floor());
        let width = ((hi[0] + margin).ceil() - left) as usize;
        let height = ((hi[1] + margin).ceil() - top) as usize;
        if width > 4096 || height > 4096 {
            return None;
        }
        for p in self.contours.iter_mut().flat_map(|c| &mut c.points) {
            *p = [p[0] - left, p[1] - top];
        }
        let mut contours = self.contours;
        let mut inside = Inside::new(&contours, width, height);
        if inside.overlaps || hidden_edges(&contours) {
            contours = merge(&contours);
            inside = Inside::new(&contours, width, height);
        }
        let mut painter = Painter::new(width, height, margin, inside);
        painter.edges = color_edges(&contours, painter.inside.orientation);
        if kind == FieldKind::Outline {
            painter.edges.iter_mut().for_each(|e| e.channels = 1);
            painter.distances();
            for texel in painter.values.as_chunks_mut::<4>().0 {
                let plain = texel[3];
                texel[..3].fill(plain);
            }
        } else {
            painter.distances();
            painter.correct();
        }
        Some(Field {
            left: left as i32,
            top: top as i32,
            width: width as u32,
            height: height as u32,
            pixels: painter
                .values
                .iter()
                .map(|v| ((v / range + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8)
                .collect(),
        })
    }
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish();
        let p = self.map(x, y);
        self.open.points.push(p);
        self.open.corner.push(false);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.segment(&[self.map(x, y)]);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.segment(&[self.map(x1, y1), self.map(x, y)]);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.segment(&[self.map(x1, y1), self.map(x2, y2), self.map(x, y)]);
    }
    fn close(&mut self) {
        self.finish();
    }
}

/// Which texels are inside the outline, by the nonzero winding rule.
struct Inside {
    /// Texel centers, row by row.
    texels: Vec<bool>,
    /// Which way outer contours run: 1 or -1.
    orientation: f32,
    /// Contours overlap, or run different ways.
    overlaps: bool,
}

impl Inside {
    fn new(contours: &[Contour], width: usize, height: usize) -> Self {
        // Crossings of the rows through texel centers, and halfway between
        // (only to look for overlaps).
        let mut rows: Vec<Vec<(f32, i32)>> = vec![Vec::new(); height * 2];
        for c in contours {
            for (i, a) in c.points.iter().enumerate() {
                let b = &c.points[(i + 1) % c.points.len()];
                let (top, bottom, way) = if a[1] < b[1] { (a, b, 1) } else { (b, a, -1) };
                let slope = (bottom[0] - top[0]) / (bottom[1] - top[1]);
                // Row r is at (r + 1) / 2.
                let mut r = (top[1] * 2.0 - 1.0).ceil().max(0.0) as usize;
                while r < rows.len() {
                    let y = (r + 1) as f32 * 0.5;
                    if y >= bottom[1] {
                        break;
                    }
                    if y >= top[1] {
                        rows[r].push((top[0] + (y - top[1]) * slope, way));
                    }
                    r += 1;
                }
            }
        }
        let mut texels = vec![false; width * height];
        let mut orientation = 0;
        let mut overlaps = false;
        for (r, row) in rows.iter_mut().enumerate() {
            row.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            for i in 0..row.len() {
                winding += row[i].1;
                let end = row.get(i + 1).map_or(row[i].0, |n| n.0);
                if winding == 0 || end - row[i].0 < 1e-3 {
                    continue;
                }
                if orientation == 0 {
                    orientation = winding.signum();
                }
                overlaps |= winding != orientation;
                if r % 2 == 0 {
                    let from = (row[i].0 - 0.5).ceil().max(0.0) as usize;
                    let to = ((end - 0.5).ceil().max(0.0) as usize).min(width);
                    if from < to {
                        texels[r / 2 * width + from..r / 2 * width + to].fill(true);
                    }
                }
            }
        }
        Self {
            texels,
            orientation: if orientation < 0 { -1.0 } else { 1.0 },
            overlaps,
        }
    }
}

/// Whether edges may run inside the glyph where [`Inside`], which only looks
/// along some rows, doesn't see them.
fn hidden_edges(contours: &[Contour]) -> bool {
    let mut largest = 0.0f32;
    let mut bounds: Vec<(f32, [f32; 4])> = Vec::with_capacity(contours.len());
    for c in contours {
        let n = c.points.len();
        let mut area = 0.0;
        let mut r = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for (i, &a) in c.points.iter().enumerate() {
            let b = c.points[(i + 1) % n];
            let (d, e) = (sub(b, a), sub(c.points[(i + 2) % n], b));
            let cross = d[0] * e[1] - d[1] * e[0];
            let dot = d[0] * e[0] + d[1] * e[1];
            if dot < 0.0 && cross.abs() < FOLD_SINE * -dot {
                // The contour goes back over itself: a slit without a width.
                return true;
            }
            area += a[0] * b[1] - a[1] * b[0];
            r = [
                r[0].min(a[0]),
                r[1].min(a[1]),
                r[2].max(a[0]),
                r[3].max(a[1]),
            ];
        }
        if area.abs() > largest.abs() {
            largest = area;
        }
        bounds.push((area, r));
    }
    let meet = |a: &[f32; 4], b: &[f32; 4]| {
        a[0] <= b[2] + TOUCH && b[0] <= a[2] + TOUCH && a[1] <= b[3] + TOUCH && b[1] <= a[3] + TOUCH
    };
    let holds = |a: &[f32; 4], b: &[f32; 4]| {
        a[0] < b[0] - TOUCH && a[1] < b[1] - TOUCH && a[2] > b[2] + TOUCH && a[3] > b[3] + TOUCH
    };
    let filled = |area: f32| (area > 0.0) == (largest > 0.0);
    bounds.iter().enumerate().any(|(i, (area, a))| {
        let same_way = bounds[i + 1..]
            .iter()
            // They may overlap in a sliver, or share an edge, as a cedilla or
            // ogonek does with the baseline of its letter.
            .any(|(other, b)| filled(*area) == filled(*other) && meet(a, b));
        // A hole must be inside something.
        let stray = !filled(*area)
            && !bounds
                .iter()
                .any(|(other, b)| filled(*other) && holds(b, a));
        same_way || stray
    })
}

/// The union of the contours (nonzero winding), without edges inside it.
fn merge(contours: &[Contour]) -> Vec<Contour> {
    const GRID: f32 = 65536.0;
    let mut known = std::collections::HashMap::new();
    let input: Vec<Vec<IntPoint<i32>>> = contours
        .iter()
        .map(|c| {
            c.points
                .iter()
                .zip(&c.corner)
                .map(|(p, corner)| {
                    let at = ((p[0] * GRID).round() as i32, (p[1] * GRID).round() as i32);
                    *known.entry(at).or_insert(false) |= *corner;
                    IntPoint::new(at.0, at.1)
                })
                .collect()
        })
        .collect();
    let shapes = Overlay::from_subj_and_clip(&input, &[] as &[Vec<IntPoint<i32>>])
        .overlay(OverlayRule::Subject, FillRule::NonZero);
    shapes
        .into_iter()
        .flatten()
        .filter(|c| c.len() >= 3)
        .map(|c| {
            let points: Vec<[f32; 2]> = c
                .iter()
                .map(|p| [p.x as f32 / GRID, p.y as f32 / GRID])
                .collect();
            let n = points.len();
            let corner = (0..n)
                .map(|i| {
                    let from = sub(points[i], points[(i + n - 1) % n]);
                    let to = sub(points[(i + 1) % n], points[i]);
                    // A point where contours met may turn more than any curve.
                    match known.get(&(c[i].x, c[i].y)) {
                        Some(false) => is_corner(from, to, (MAX_TURN * 1.5).sin()),
                        Some(true) => true,
                        None => is_corner(from, to, CORNER_SINE),
                    }
                })
                .collect();
            Contour { points, corner }
        })
        .collect()
}

/// One line of the outline.
#[derive(Clone, Copy, Debug)]
struct Edge {
    a: [f32; 2],
    b: [f32; 2],
    /// Unit vector from a to b, times the outline's orientation in `side`.
    dir: [f32; 2],
    len: f32,
    side: f32,
    /// Which channels see it, one bit each.
    channels: u8,
    /// It starts or ends at a corner between differently colored edges.
    corner_a: bool,
    corner_b: bool,
}

/// Splits the contours at their corners and gives each part two channels,
/// neighbors sharing one.
fn color_edges(contours: &[Contour], side: f32) -> Vec<Edge> {
    // Magenta, yellow, cyan.
    const COLORS: [u8; 3] = [0b101, 0b011, 0b110];
    let mut edges = Vec::new();
    for (index, c) in contours.iter().enumerate() {
        let n = c.points.len();
        let corners: Vec<usize> = (0..n).filter(|&i| c.corner[i]).collect();
        let first = corners.first().copied().unwrap_or(0);
        let mut part = 0;
        for k in 0..n {
            let i = (first + k) % n;
            let j = (i + 1) % n;
            if k > 0 && c.corner[i] {
                part += 1;
            }
            let channels = match corners.len() {
                // Different colors inside and outside an O keep thin
                // strokes from fading between texels.
                0 => COLORS[index % 3],
                // A drop: its only corner needs different colors on both
                // sides, so they change along the way.
                1 => [COLORS[0], 0b111, COLORS[1]][k * 3 / n],
                // The last part must differ from the first too.
                parts if part + 1 == parts && part % 3 == 0 => COLORS[1],
                _ => COLORS[part % 3],
            };
            let (a, b) = (c.points[i], c.points[j]);
            let d = sub(b, a);
            let len = length(d);
            if len < 1e-6 {
                continue;
            }
            edges.push(Edge {
                a,
                b,
                dir: [d[0] / len, d[1] / len],
                len,
                side,
                channels,
                corner_a: c.corner[i],
                corner_b: c.corner[j],
            });
        }
    }
    edges
}

/// Works out the values of a field: signed distances in texels, positive
/// inside. Loops here are written plainly (indices, no iterator chains):
/// they are the hot ones, and must be quick without optimization too.
struct Painter {
    width: usize,
    height: usize,
    /// Distances are known up to this far from the outline.
    reach: f32,
    inside: Inside,
    edges: Vec<Edge>,
    /// Four values per texel: the channels and the plain distance.
    values: Vec<f32>,
}

impl Painter {
    fn new(width: usize, height: usize, reach: f32, inside: Inside) -> Self {
        Self {
            width,
            height,
            reach,
            inside,
            edges: Vec::new(),
            values: vec![0.0; width * height * 4],
        }
    }

    /// The texels whose centers are within `reach` of a box, clamped to the field.
    fn texels(&self, lo: [f32; 2], hi: [f32; 2], reach: f32) -> [usize; 4] {
        let from = |v: f32| (v - reach - 0.5).ceil().max(0.0) as usize;
        let to = |v: f32, n: usize| ((v + reach + 0.5).floor().max(0.0) as usize).min(n);
        [
            from(lo[0]),
            from(lo[1]),
            to(hi[0], self.width),
            to(hi[1], self.height),
        ]
    }

    fn distances(&mut self) {
        let reach = self.reach;
        let reach2 = reach * reach;
        let n = self.width * self.height;
        // Per channel: squared distance to the nearest edge, how far past its
        // end (ties at a corner go to the edge seen most squarely), and the
        // signed distance.
        let mut nearest = vec![reach2; n * 3];
        let mut past = vec![0.0f32; n * 3];
        let mut signed = vec![0.0f32; n * 3];
        for x in 0..n {
            if self.inside.texels[x] {
                signed[x * 3..x * 3 + 3].fill(reach);
            } else {
                signed[x * 3..x * 3 + 3].fill(-reach);
            }
        }
        let (nearest, past, signed) = (&mut nearest[..], &mut past[..], &mut signed[..]);
        for e in &self.edges {
            let lo = [e.a[0].min(e.b[0]), e.a[1].min(e.b[1])];
            let hi = [e.a[0].max(e.b[0]), e.a[1].max(e.b[1])];
            let [x0, y0, x1, y1] = self.texels(lo, hi, reach);
            let (ax, ay) = (e.a[0], e.a[1]);
            let (dx, dy, len) = (e.dir[0], e.dir[1], e.len);
            let mut y = y0;
            while y < y1 {
                let py = y as f32 + 0.5 - ay;
                let mut x = x0;
                while x < x1 {
                    let px = x as f32 + 0.5 - ax;
                    // Along the line, and across it (positive inside).
                    let along = px * dx + py * dy;
                    let across = (px * dy - py * dx) * e.side;
                    let mut d2 = across * across;
                    let mut over = 0.0;
                    let mut value = across;
                    if along < 0.0 {
                        d2 = px * px + py * py;
                        over = -along;
                        if !e.corner_a {
                            value = d2.sqrt().copysign(across);
                        }
                    } else if along > len {
                        let qx = x as f32 + 0.5 - e.b[0];
                        let qy = y as f32 + 0.5 - e.b[1];
                        d2 = qx * qx + qy * qy;
                        over = along - len;
                        if !e.corner_b {
                            value = d2.sqrt().copysign(across);
                        }
                    }
                    if d2 < reach2 {
                        let at = (y * self.width + x) * 3;
                        let mut c = 0;
                        while c < 3 {
                            if e.channels >> c & 1 != 0 {
                                let k = at + c;
                                if d2 < nearest[k] || (d2 == nearest[k] && over < past[k]) {
                                    nearest[k] = d2;
                                    past[k] = over;
                                    signed[k] = value;
                                }
                            }
                            c += 1;
                        }
                    }
                    x += 1;
                }
                y += 1;
            }
        }
        let values = &mut self.values[..];
        for i in 0..n {
            let k = i * 3;
            // Every edge is in some channel, so one of them has the nearest.
            let d = nearest[k].min(nearest[k + 1]).min(nearest[k + 2]).sqrt();
            let plain = if self.inside.texels[i] { d } else { -d };
            values[i * 4..i * 4 + 3].copy_from_slice(&signed[k..k + 3]);
            values[i * 4 + 3] = plain;
        }
    }

    /// Signed distance to the outline at a point.
    fn exact(&self, p: [f32; 2]) -> f32 {
        let mut best = f32::MAX;
        let mut over = 0.0;
        let mut signed = 0.0;
        for e in &self.edges {
            let (px, py) = (p[0] - e.a[0], p[1] - e.a[1]);
            let along = px * e.dir[0] + py * e.dir[1];
            let across = (px * e.dir[1] - py * e.dir[0]) * e.side;
            let (d2, past) = if along < 0.0 {
                (px * px + py * py, -along)
            } else if along > e.len {
                let (qx, qy) = (p[0] - e.b[0], p[1] - e.b[1]);
                (qx * qx + qy * qy, along - e.len)
            } else {
                (across * across, 0.0)
            };
            if d2 < best || (d2 == best && past < over) {
                best = d2;
                over = past;
                signed = across;
            }
        }
        best.sqrt().copysign(signed)
    }

    /// The field at a point between four texels (`i` is the top-left one), as
    /// the GPU will interpolate it: the median and the plain distance.
    fn sample(values: &[f32], i: usize, w: usize, fx: f32, fy: f32) -> (f32, f32) {
        let (a, b, c, d) = (i * 4, i * 4 + 4, (i + w) * 4, (i + w) * 4 + 4);
        let (wa, wb) = ((1.0 - fx) * (1.0 - fy), fx * (1.0 - fy));
        let (wc, wd) = ((1.0 - fx) * fy, fx * fy);
        let v = |k: usize| {
            values[a + k] * wa + values[b + k] * wb + values[c + k] * wc + values[d + k] * wd
        };
        (median(v(0), v(1), v(2)), v(3))
    }

    /// Point `s` of an `n` by `n` grid between four texels.
    fn check(s: usize, n: usize) -> (f32, f32) {
        let step = 1.0 / n as f32;
        (((s % n) as f32 + 0.5) * step, ((s / n) as f32 + 0.5) * step)
    }

    /// How closely to check between the texels at `i`: not at all where every
    /// channel is clearly on the same side.
    fn checks(&self, i: usize) -> usize {
        let v = &self.values[..];
        let (mut inside, mut outside, mut medians) = (0, 0, 0);
        for k in [
            i * 4,
            i * 4 + 4,
            (i + self.width) * 4,
            (i + self.width) * 4 + 4,
        ] {
            let (a, b, c) = (v[k], v[k + 1], v[k + 2]);
            inside += u32::from(a > FAINT && b > FAINT && c > FAINT);
            outside += u32::from(a < -FAINT && b < -FAINT && c < -FAINT);
            medians += u32::from(median(a, b, c) > 0.0);
        }
        if inside == 4 || outside == 4 {
            0
        } else if medians == 0 || medians == 4 {
            FINE_CHECKS
        } else {
            CHECKS
        }
    }

    /// Looks between the texels for places where the median puts the edge
    /// clearly wrong (channels that disagree there because they follow
    /// different edges), and uses the plain distance in the texels around
    /// if that is better.
    fn correct(&mut self) {
        let w = self.width;
        for y in 0..self.height - 1 {
            for x in 0..w - 1 {
                let i = y * w + x;
                let n = self.checks(i);
                let mut s = 0;
                while s < n * n {
                    let (fx, fy) = Self::check(s, n);
                    s += 1;
                    let (m, plain) = Self::sample(&self.values, i, w, fx, fy);
                    // The plain distance is only wrong at corners.
                    let same = (m > 0.0) == (plain > 0.0);
                    if same && (m.abs() > FAINT || plain.abs() < CLEAR) {
                        continue;
                    }
                    let exact = self.exact([x as f32 + 0.5 + fx, y as f32 + 0.5 + fy]);
                    if exact.abs() > TOLERANCE && misplaced(m, exact) > 0 {
                        self.fall_back(x, y);
                        break;
                    }
                }
            }
        }
    }

    /// Replaces the channels of the texels around cell (`x`, `y`) by the
    /// plain distance where that brings more of the outline to its place.
    fn fall_back(&mut self, x: usize, y: usize) {
        let w = self.width;
        let i = y * w + x;
        let all = [i, i + 1, i + w, i + w + 1];
        let mut best = 0;
        let mut chosen: &[usize] = &[];
        for texels in [&all[..], &all[..1], &all[1..2], &all[2..3], &all[3..]] {
            let mut changed = self.values.clone();
            for &t in texels {
                let plain = changed[t * 4 + 3];
                changed[t * 4..t * 4 + 3].fill(plain);
            }
            let mut score = 0;
            for cy in y.max(1) - 1..(y + 2).min(self.height - 1) {
                for cx in x.max(1) - 1..(x + 2).min(w - 1) {
                    for s in 0..FINE_CHECKS * FINE_CHECKS {
                        let (fx, fy) = Self::check(s, FINE_CHECKS);
                        let (old, _) = Self::sample(&self.values, cy * w + cx, w, fx, fy);
                        let (new, _) = Self::sample(&changed, cy * w + cx, w, fx, fy);
                        let faint = (old.abs() < FAINT) != (new.abs() < FAINT);
                        if faint || (old > 0.0) != (new > 0.0) {
                            let exact = self.exact([cx as f32 + 0.5 + fx, cy as f32 + 0.5 + fy]);
                            score += misplaced(old, exact) - misplaced(new, exact);
                        }
                    }
                }
            }
            if score > best {
                best = score;
                chosen = texels;
            }
        }
        for &t in chosen {
            let plain = self.values[t * 4 + 3];
            self.values[t * 4..t * 4 + 3].fill(plain);
        }
    }
}

/// How wrong a field's distance is: on the other side of the outline, or
/// nearly there though the outline is far (a gray speck).
fn misplaced(value: f32, exact: f32) -> i32 {
    if (value > 0.0) != (exact > 0.0) {
        4
    } else {
        i32::from(value.abs() < FAINT && exact.abs() > CLEAR)
    }
}

fn median(a: f32, b: f32, c: f32) -> f32 {
    a.min(b).max(a.max(b).min(c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ttf_parser::OutlineBuilder;

    /// An outline in texels, y up, like a font's.
    fn outline(draw: impl FnOnce(&mut Outline)) -> Field {
        let mut o = Outline::new(1.0);
        draw(&mut o);
        o.field(FieldKind::Glyph).expect("has an outline")
    }

    fn rect(o: &mut Outline, x0: f32, y0: f32, x1: f32, y1: f32, reverse: bool) {
        let mut p = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        if reverse {
            p.reverse();
        }
        o.move_to(p[0].0, p[0].1);
        for (x, y) in &p[1..] {
            o.line_to(*x, *y);
        }
        o.close();
    }

    /// The field's median (or plain) distance at an outline position.
    fn at(f: &Field, x: f32, y: f32, plain: bool) -> f32 {
        let (x, y) = (x - f.left as f32 - 0.5, -y - f.top as f32 - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let texel = |dx: usize, dy: usize, c: usize| {
            let (tx, ty) = (x0 as usize + dx, y0 as usize + dy);
            f32::from(f.pixels[(ty * f.width as usize + tx) * 4 + c]) / 255.0
        };
        let (fx, fy) = (x - x0, y - y0);
        let mix = |c| {
            (texel(0, 0, c) * (1.0 - fx) + texel(1, 0, c) * fx) * (1.0 - fy)
                + (texel(0, 1, c) * (1.0 - fx) + texel(1, 1, c) * fx) * fy
        };
        let v = if plain {
            mix(3)
        } else {
            median(mix(0), mix(1), mix(2))
        };
        (v - 0.5) * MSDF_PIXEL_RANGE
    }

    /// Every point of `f` that is clearly on one side of the outline is on it.
    fn check_sides(f: &Field, distance: impl Fn(f32, f32) -> f32, what: &str) {
        let (w, h) = (f.width as f32 - 1.0, f.height as f32 - 1.0);
        for i in 0..200 {
            for j in 0..200 {
                let x = f.left as f32 + 0.5 + w * i as f32 / 200.0;
                let y = -(f.top as f32 + 0.5 + h * j as f32 / 200.0);
                let d = distance(x, y);
                let got = at(f, x, y, false);
                if d.abs() > 0.15 {
                    assert_eq!(
                        got > 0.0,
                        d > 0.0,
                        "{what}: {got} instead of {d} at {x}, {y}"
                    );
                }
            }
        }
    }

    /// Signed distance to a box, sharp corners included.
    fn boxed(x: f32, y: f32, r: [f32; 4]) -> f32 {
        (x - r[0]).min(r[2] - x).min(y - r[1]).min(r[3] - y)
    }

    #[test]
    fn a_box_keeps_its_corners() {
        for reverse in [false, true] {
            let r = [2.3, 1.7, 22.6, 17.2];
            let f = outline(|o| rect(o, r[0], r[1], r[2], r[3], reverse));
            check_sides(&f, |x, y| boxed(x, y, r), "box");
            // Just inside the corner: one channel alone would round it off.
            assert!(at(&f, r[2] - 0.2, r[3] - 0.2, false) > 0.1);
            assert!(at(&f, r[2] - 0.2, r[3] - 0.2, true) < 0.0);
        }
    }

    #[test]
    fn overlapping_contours_are_merged() {
        let (a, b) = ([0.0, 0.0, 20.0, 6.0], [7.0, -8.0, 13.0, 14.0]);
        let cross = |x: f32, y: f32| boxed(x, y, a).max(boxed(x, y, b));
        for (ra, rb) in [(false, false), (true, true)] {
            let f = outline(|o| {
                rect(o, a[0], a[1], a[2], a[3], ra);
                rect(o, b[0], b[1], b[2], b[3], rb);
            });
            check_sides(&f, cross, "cross");
            // No edges are left where one box runs through the other: the
            // middle is as far inside as it can be from the inner corners.
            assert!(at(&f, 10.0, 3.0, true) > 3.2, "{ra} {rb}");
            assert!(at(&f, 10.0, 0.0, false) > 1.0, "{ra} {rb}");
        }
        // Contours in opposite directions cut a hole instead, as in any
        // font renderer (the winding numbers add up to zero).
        let hole = |x: f32, y: f32| {
            let (a, b) = (boxed(x, y, a), boxed(x, y, b));
            a.max(b).min(-a.min(b))
        };
        let f = outline(|o| {
            rect(o, a[0], a[1], a[2], a[3], false);
            rect(o, b[0], b[1], b[2], b[3], true);
        });
        check_sides(&f, hole, "hole");

        // A sliver of an overlap, thinner than a texel.
        let (a, b) = ([0.0, 0.0, 20.0, 8.1], [0.0, 7.9, 20.0, 16.0]);
        let f = outline(|o| {
            rect(o, a[0], a[1], a[2], a[3], false);
            rect(o, b[0], b[1], b[2], b[3], false);
        });
        check_sides(&f, |x, y| boxed(x, y, [0.0, 0.0, 20.0, 16.0]), "sliver");
        assert!(at(&f, 10.0, 8.0, false) > 3.9);
    }

    #[test]
    fn touching_contours_are_merged() {
        // A cedilla starts right on the baseline of its letter.
        let (a, b) = ([0.0, 0.0, 20.0, 9.0], [6.0, -9.0, 14.0, 0.0]);
        let tee = |x: f32, y: f32| {
            let join = boxed(x, y, [b[0], b[1], b[2], a[3]]);
            boxed(x, y, a).max(join)
        };
        for reverse in [false, true] {
            let f = outline(|o| {
                rect(o, a[0], a[1], a[2], a[3], reverse);
                rect(o, b[0], b[1], b[2], b[3], reverse);
            });
            check_sides(&f, tee, "tee");
            // No edge is left where they touch.
            let (join, plain) = (at(&f, 10.0, 0.0, false), at(&f, 10.0, 0.0, true));
            assert!(join > 1.0 && plain > 3.5, "{join} {plain}");
        }

        // A contour that runs into the middle of a box and back again.
        let r = [0.0, 0.0, 20.0, 16.0];
        let f = outline(|o| {
            o.move_to(0.0, 0.0);
            for (x, y) in [(20.0, 0.0), (20.0, 16.0), (10.0, 16.0), (10.0, 6.0)] {
                o.line_to(x, y);
            }
            o.line_to(10.0, 16.0);
            o.line_to(0.0, 16.0);
            o.close();
        });
        check_sides(&f, |x, y| boxed(x, y, r), "slit");
        assert!(at(&f, 10.0, 10.0, false) > 3.5);

        // A sliver beside a box, running the other way: no hole, and it must
        // not turn the box inside out where they touch.
        let f = outline(|o| {
            rect(o, r[0], r[1], r[2], r[3], false);
            rect(o, 20.0, 8.0, 20.1, 8.1, true);
        });
        check_sides(&f, |x, y| boxed(x, y, r), "stray");
    }

    #[test]
    fn outline_fields_reach_far() {
        let r = [0.0, 0.0, 20.0, 16.0];
        let mut o = Outline::new(1.0);
        rect(&mut o, r[0], r[1], r[2], r[3], false);
        let f = o.field(FieldKind::Outline).unwrap();
        let range = FieldKind::Outline.range();
        for (x, y, want) in [
            (-12.0, 8.0, -12.0),
            (10.0, 27.0, -11.0),
            (26.0, 24.0, -10.0),
            (5.0, 8.0, 5.0),
        ] {
            for plain in [false, true] {
                let got = at(&f, x, y, plain) * range / MSDF_PIXEL_RANGE;
                assert!((got - want).abs() < 0.15, "{got} {want}");
            }
        }
    }

    #[test]
    fn holes_and_curves() {
        // A ring of two circles, one made of cubic and one of quadratic curves.
        let f = outline(|o| {
            let (r, k) = (14.0, 14.0 * 0.552_284_8);
            o.move_to(r, 0.0);
            o.curve_to(r, k, k, r, 0.0, r);
            o.curve_to(-k, r, -r, k, -r, 0.0);
            o.curve_to(-r, -k, -k, -r, 0.0, -r);
            o.curve_to(k, -r, r, -k, r, 0.0);
            o.close();
            let n = 12;
            let step = -std::f32::consts::TAU / n as f32;
            let (r, m) = (8.0, 8.0 / (step * 0.5).cos());
            o.move_to(r, 0.0);
            for i in 0..n {
                let a = step * i as f32;
                let (c, e) = (a + step * 0.5, a + step);
                o.quad_to(m * c.cos(), m * c.sin(), r * e.cos(), r * e.sin());
            }
            o.close();
        });
        for i in 0..360 {
            let (s, c) = (i as f32).to_radians().sin_cos();
            for r in [5.0, 7.0, 8.0, 9.0, 11.0, 13.0, 14.0, 15.0, 16.5] {
                let want = (r - 8.0f32).min(14.0 - r);
                for plain in [false, true] {
                    let got = at(&f, r * c, r * s, plain);
                    // Three texels from both sides the ridge is a bit blunt.
                    let off = if r == 11.0 { 0.6 } else { 0.08 };
                    assert!((got - want).abs() < off, "{got} {want} at {r}, {i} degrees");
                }
            }
        }
    }

    #[test]
    fn a_drop_has_one_sharp_corner() {
        let f = outline(|o| {
            o.move_to(0.0, 20.0);
            o.curve_to(12.0, 6.0, 9.0, 0.0, 0.0, 0.0);
            o.curve_to(-9.0, 0.0, -12.0, 6.0, 0.0, 20.0);
            o.close();
        });
        // Its tip is about 80 degrees wide.
        assert!(at(&f, 0.0, 19.6, false) > 0.0);
        assert!(at(&f, 0.0, 19.6, true) < 0.0);
        assert!(at(&f, 0.0, 20.5, false) < 0.0);
    }

    #[test]
    fn empty_and_broken_outlines() {
        assert!(Outline::new(1.0).field(FieldKind::Glyph).is_none());
        let mut o = Outline::new(1.0);
        o.move_to(1.0, 1.0);
        o.line_to(1.0, 1.0);
        o.close();
        o.line_to(5.0, 5.0);
        o.move_to(2.0, 2.0);
        o.line_to(9.0, 2.0);
        o.close();
        assert!(o.field(FieldKind::Glyph).is_none());
        assert!(generate(b"not a font", 3, FieldKind::Glyph).is_none());
    }
}
