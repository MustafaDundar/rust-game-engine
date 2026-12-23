//! Where the parts of the window are.

use rge::{Rect2, Vec2};

/// Height of the row of buttons at the top.
pub const TOOLBAR: f32 = 40.0;
/// Height of the row above the scene tree and the title of the properties.
pub const HEADER: f32 = 36.0;
const STATUS: f32 = 26.0;
/// Width of what can be grabbed between two panels.
const GRIP: f32 = 5.0;
/// The scene view never gets narrower or lower.
const MIN_VIEW: f32 = 200.0;
const MIN_PANEL: f32 = 140.0;
const MIN_OUTPUT: f32 = 80.0;

/// The sizes the user gave the panels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Splits {
    pub tree: f32,
    pub inspector: f32,
    pub output: f32,
}

impl Default for Splits {
    fn default() -> Self {
        Self {
            tree: 290.0,
            inspector: 330.0,
            output: 170.0,
        }
    }
}

/// A border between panels that can be dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Splitter {
    Tree,
    Inspector,
    Output,
}

/// The parts of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rects {
    pub toolbar: Rect2,
    pub tree: Rect2,
    pub view: Rect2,
    pub inspector: Rect2,
    /// Without a size if it is hidden.
    pub output: Rect2,
    pub status: Rect2,
}

impl Rects {
    /// The border at a point of the window.
    pub fn splitter_at(&self, at: Vec2) -> Option<Splitter> {
        let near = |a: f32, b: f32| (a - b).abs() <= GRIP * 0.5 + 1.0;
        let middle = at.y > self.view.position.y && at.y < self.status.position.y;
        let gap = GRIP * 0.5;
        if middle && near(at.x, self.tree.end().x + gap) {
            Some(Splitter::Tree)
        } else if middle && near(at.x, self.inspector.position.x - gap) {
            Some(Splitter::Inspector)
        } else if self.output.size.y > 0.0
            && near(at.y, self.output.position.y - gap)
            && at.x > self.output.position.x
            && at.x < self.output.end().x
        {
            Some(Splitter::Output)
        } else {
            None
        }
    }
}

/// Divides a window. `scale` is how many pixels a unit has: all edges are at
/// whole pixels, so that nothing gets blurred.
pub fn rects(window: Vec2, scale: f32, splits: &Splits, output: bool) -> Rects {
    let window = window.max(Vec2::splat(1.0));
    let snap = |v: f32| (v * scale).round() / scale;
    let rect = |left: f32, top: f32, right: f32, bottom: f32| {
        let (from, to) = (Vec2::new(left, top), Vec2::new(right, bottom));
        let (from, to) = (from.map(snap), to.map(snap));
        Rect2::new(from, (to - from).max(Vec2::ZERO))
    };
    // The panels share what the view leaves.
    let wanted = [splits.tree, splits.inspector].map(|w| w.max(MIN_PANEL));
    let room = (window.x - MIN_VIEW - GRIP * 2.0).max(0.0);
    let shrink = (room / (wanted[0] + wanted[1])).min(1.0);
    let [left, right] = wanted.map(|w| w * shrink);

    let top = TOOLBAR.min(window.y);
    let bottom = (window.y - STATUS).max(top);
    let mut below = bottom;
    if output {
        let height = splits.output.max(MIN_OUTPUT);
        below = bottom - height.min((bottom - top - MIN_VIEW).max(0.0));
    }
    let view_left = left + GRIP;
    let view_right = window.x - right - GRIP;
    let output_top = if output { below + GRIP } else { bottom };
    Rects {
        toolbar: rect(0.0, 0.0, window.x, top),
        tree: rect(0.0, top, left, bottom),
        view: rect(view_left, top, view_right, below),
        inspector: rect(window.x - right, top, window.x, bottom),
        output: rect(view_left, output_top.min(bottom), view_right, bottom),
        status: rect(0.0, bottom, window.x, window.y),
    }
}

/// The sizes after a border was dragged to `at`.
pub fn dragged(splits: &Splits, splitter: Splitter, at: Vec2, window: Vec2) -> Splits {
    let mut out = *splits;
    let across = |size: f32, other: f32| {
        let most = (window.x - MIN_VIEW - other - GRIP * 2.0).max(MIN_PANEL);
        size.clamp(MIN_PANEL, most)
    };
    let half = GRIP * 0.5;
    match splitter {
        Splitter::Tree => out.tree = across(at.x - half, splits.inspector),
        Splitter::Inspector => out.inspector = across(window.x - at.x - half, splits.tree),
        Splitter::Output => {
            let most = (window.y - STATUS - TOOLBAR - MIN_VIEW).max(MIN_OUTPUT);
            out.output = (window.y - STATUS - at.y + half).clamp(MIN_OUTPUT, most);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_shrink_before_the_view_does() {
        let splits = Splits::default();
        for (width, height) in [(1440.0, 900.0), (700.0, 500.0), (320.0, 240.0), (1.0, 1.0)] {
            for scale in [1.0, 1.5, 2.0] {
                for output in [false, true] {
                    let r = rects(Vec2::new(width, height), scale, &splits, output);
                    let all = [r.toolbar, r.tree, r.view, r.inspector, r.output, r.status];
                    for rect in all {
                        assert!(rect.size.cmpge(Vec2::ZERO).all(), "{rect:?}");
                        let pixels = rect.position * scale;
                        assert!((pixels - pixels.round()).length() < 1e-3);
                    }
                    if width > 200.0 {
                        assert!(r.view.size.x >= 199.0, "{width}: {r:?}");
                        assert!(r.tree.end().x < r.view.position.x);
                        assert!(r.view.end().x < r.inspector.position.x);
                    }
                }
            }
        }
        let r = rects(Vec2::new(1440.0, 900.0), 1.0, &splits, false);
        assert_eq!(r.tree.size.x, 290.0);
        assert_eq!(r.view.size.y, 900.0 - TOOLBAR - STATUS);
    }

    #[test]
    fn borders_follow_the_mouse() {
        let window = Vec2::new(1200.0, 800.0);
        let mut splits = Splits::default();
        for (splitter, to) in [
            (Splitter::Tree, Vec2::new(400.0, 300.0)),
            (Splitter::Inspector, Vec2::new(900.0, 300.0)),
            (Splitter::Output, Vec2::new(600.0, 500.0)),
        ] {
            splits = dragged(&splits, splitter, to, window);
            let r = rects(window, 1.0, &splits, true);
            assert_eq!(r.splitter_at(to), Some(splitter), "{r:?}");
        }
        // Never over the whole view.
        let wide = dragged(&splits, Splitter::Tree, Vec2::new(5000.0, 0.0), window);
        assert!(rects(window, 1.0, &wide, false).view.size.x >= 199.0);
    }
}
