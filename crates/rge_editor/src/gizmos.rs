//! The lines the editor draws over the scene: frames, grid, outlines and
//! markers.

use rge::{Color, NodeId, NodeKind, Rect2, SceneTree, Vec2};

use crate::view::View;

/// Lines in the space of the picture of the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Gizmo {
    pub points: Vec<Vec2>,
    pub closed: bool,
    pub width: f32,
    pub color: Color,
}

/// What there is to draw, in positions of the canvas.
#[derive(Default)]
pub struct Shown {
    /// The size of the game's window.
    pub screen: Vec2,
    /// The distance of the lines of the grid.
    pub grid: Option<f32>,
    pub cameras: Vec<Rect2>,
    /// Places of nodes that have no size.
    pub markers: Vec<Vec2>,
    pub hovered: Option<Outline>,
    /// The last one is the one whose properties are shown.
    pub selected: Vec<Outline>,
    /// The rectangle that is being drawn to select what is in it.
    pub area: Option<Rect2>,
}

/// A node on the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outline {
    /// The corners of its rectangle.
    Corners([Vec2; 4]),
    /// The place of a node without a size.
    Marker(Vec2),
}

const SCREEN: Color = Color::rgba(0.45, 0.5, 1.0, 0.55);
const CAMERA: Color = Color::rgba(0.85, 0.45, 0.95, 0.75);
const AXIS_X: Color = Color::rgba(0.95, 0.3, 0.35, 0.45);
const AXIS_Y: Color = Color::rgba(0.45, 0.85, 0.3, 0.45);
const GRID: Color = Color::rgba(1.0, 1.0, 1.0, 0.07);
const GRID_STRONG: Color = Color::rgba(1.0, 1.0, 1.0, 0.14);
const MARKER: Color = Color::rgba(0.75, 0.8, 0.95, 0.75);
const HOVERED: Color = Color::rgba(1.0, 1.0, 1.0, 0.55);
const SELECTED: Color = Color::rgba(1.0, 0.6, 0.25, 1.0);
const ALSO_SELECTED: Color = Color::rgba(1.0, 0.6, 0.25, 0.65);
const AREA: Color = Color::rgba(0.45, 0.75, 1.0, 0.95);

/// A grid whose lines are closer than this is not drawn.
const MIN_GRID: f32 = 8.0;
/// Half the size of a marker.
pub const MARKER_SIZE: f32 = 6.0;

/// The lines to draw, from bottom to top.
pub fn gizmos(view: &View, shown: &Shown) -> Vec<Gizmo> {
    let mut out = Vec::new();
    let place = |p: Vec2| view.to_picture(p);
    let mut line = |points: Vec<Vec2>, closed: bool, width: f32, color: Color| {
        // Far away positions are no positions any more.
        if points
            .iter()
            .all(|p| p.is_finite() && p.abs().max_element() < 1e7)
        {
            out.push(Gizmo {
                points,
                closed,
                width,
                color,
            });
        }
    };
    let size = view.size;

    if let Some(step) = shown.grid.filter(|s| s * view.zoom >= MIN_GRID) {
        let (from, to) = (view.to_canvas(Vec2::ZERO), view.to_canvas(size));
        for axis in 0..2 {
            let first = (from[axis] / step).ceil() as i64;
            let last = (to[axis] / step).floor() as i64;
            for i in first..=last {
                let at = view.snap(place(Vec2::splat(i as f32 * step))[axis]);
                let points = match axis {
                    0 => vec![Vec2::new(at, 0.0), Vec2::new(at, size.y)],
                    _ => vec![Vec2::new(0.0, at), Vec2::new(size.x, at)],
                };
                let color = if i % 8 == 0 { GRID_STRONG } else { GRID };
                line(points, false, 1.0, color);
            }
        }
    }
    let origin = place(Vec2::ZERO).map(|v| view.snap(v));
    if (0.0..size.y).contains(&origin.y) {
        let points = vec![Vec2::new(0.0, origin.y), Vec2::new(size.x, origin.y)];
        line(points, false, 1.0, AXIS_X);
    }
    if (0.0..size.x).contains(&origin.x) {
        let points = vec![Vec2::new(origin.x, 0.0), Vec2::new(origin.x, size.y)];
        line(points, false, 1.0, AXIS_Y);
    }
    let frame = |r: Rect2| corners(r).map(|p| place(p).map(|v| view.snap(v))).to_vec();
    line(
        frame(Rect2::new(Vec2::ZERO, shown.screen)),
        true,
        1.0,
        SCREEN,
    );
    for &camera in &shown.cameras {
        line(frame(camera), true, 1.0, CAMERA);
    }
    let diamond = |at: Vec2, r: f32| {
        let at = place(at);
        [Vec2::X, Vec2::Y, Vec2::NEG_X, Vec2::NEG_Y].map(|d| at + d * r)
    };
    for &at in &shown.markers {
        line(diamond(at, MARKER_SIZE - 1.0).to_vec(), true, 1.5, MARKER);
    }
    let mut outline = |outline: &Outline, width: f32, color: Color| {
        let points = match *outline {
            Outline::Corners(c) => c.map(place),
            Outline::Marker(at) => diamond(at, MARKER_SIZE + 1.0),
        };
        line(points.to_vec(), true, width, color);
    };
    if let Some(hovered) = &shown.hovered {
        outline(hovered, 1.0, HOVERED);
    }
    if let Some((last, others)) = shown.selected.split_last() {
        for other in others {
            outline(other, 1.5, ALSO_SELECTED);
        }
        outline(last, 2.0, SELECTED);
    }
    if let Some(area) = shown.area {
        line(frame(area), true, 1.0, AREA);
    }
    out
}

pub(crate) fn corners(r: Rect2) -> [Vec2; 4] {
    let (a, b) = (r.position, r.end());
    [a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)]
}

/// What the cameras of a scene show in a window of the size `screen`.
pub fn cameras(tree: &SceneTree, screen: Vec2) -> Vec<Rect2> {
    let frame = |id: NodeId| {
        let NodeKind::Camera2D(camera) = &tree.node(id)?.kind else {
            return None;
        };
        if !tree.is_visible_in_tree(id) {
            return None;
        }
        let size = screen / camera.zoom.max(Vec2::splat(1e-4));
        let center = tree.global_transform(id).translation + camera.offset;
        Some(Rect2::new(center - size * 0.5, size))
    };
    tree.tree_order().into_iter().filter_map(frame).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        View {
            size: Vec2::new(400.0, 300.0),
            center: Vec2::new(200.0, 150.0),
            ..View::default()
        }
    }

    #[test]
    fn the_grid_hides_when_it_gets_too_dense() {
        let count = |zoom: f32| {
            let mut view = view();
            view.zoom = zoom;
            let shown = |grid| Shown {
                grid,
                ..Shown::default()
            };
            gizmos(&view, &shown(Some(10.0))).len() - gizmos(&view, &shown(None)).len()
        };
        assert_eq!(count(1.0), 41 + 31);
        assert_eq!(count(0.5), 0);
        assert!(count(4.0) < count(1.0));
    }

    #[test]
    fn the_shown_node_is_on_top() {
        let at = |x: f32| Outline::Marker(Vec2::new(x, 0.0));
        let shown = Shown {
            hovered: Some(at(5.0)),
            selected: vec![at(1.0), at(2.0)],
            ..Shown::default()
        };
        let all = gizmos(&view(), &shown);
        let last = all.last().expect("something");
        assert_eq!((last.color, last.closed), (SELECTED, true));
        // Positions that are none are left out.
        let broken = Shown {
            markers: vec![Vec2::NAN, Vec2::splat(1e30)],
            ..Shown::default()
        };
        let plain = gizmos(&view(), &Shown::default());
        assert_eq!(gizmos(&view(), &broken), plain);
    }
}
