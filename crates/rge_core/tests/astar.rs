//! AStarGrid2D and AStar2D against Godot's documented behavior.

use glam::{IVec2, Vec2, ivec2, vec2};
use rge_core::{AStar2D, AStarGrid2D, DiagonalMode, Heuristic, TextureId};
use rge_core::{TileCollision, TileMapLayer, TileSet};

fn grid(size: i32) -> AStarGrid2D {
    let mut g = AStarGrid2D::new();
    g.region = (IVec2::ZERO, IVec2::splat(size));
    g.cell_size = Vec2::splat(16.0);
    g.update();
    g
}

#[test]
fn godots_example_path() {
    // From Godot's AStarGrid2D docs: a 32x32 region of 16 px cells.
    let mut g = grid(32);
    assert_eq!(
        g.get_id_path(ivec2(0, 0), ivec2(3, 4), false),
        [
            ivec2(0, 0),
            ivec2(1, 1),
            ivec2(2, 2),
            ivec2(3, 3),
            ivec2(3, 4)
        ]
    );
    assert_eq!(
        g.get_point_path(ivec2(0, 0), ivec2(3, 4), false),
        [
            vec2(0.0, 0.0),
            vec2(16.0, 16.0),
            vec2(32.0, 32.0),
            vec2(48.0, 48.0),
            vec2(48.0, 64.0)
        ]
    );
}

/// Path length in steps, and whether every step moves to a neighbor that is free.
fn check(g: &AStarGrid2D, path: &[IVec2], diagonal: bool) {
    for w in path.windows(2) {
        let d = (w[1] - w[0]).abs();
        assert!(
            d.max_element() == 1,
            "{:?} -> {:?} is not a neighbor",
            w[0],
            w[1]
        );
        assert!(
            diagonal || d.x + d.y == 1,
            "diagonal step {:?} -> {:?}",
            w[0],
            w[1]
        );
        assert!(!g.is_point_solid(w[1]));
    }
}

#[test]
fn walls_diagonals_and_weights() {
    let mut g = grid(10);
    // A wall at x = 5 from y = 0 to 8: the way around is through (5, 9).
    g.fill_solid_region((ivec2(5, 0), ivec2(1, 9)), true);
    let path = g.get_id_path(ivec2(2, 2), ivec2(8, 2), false);
    check(&g, &path, true);
    assert!(path.contains(&ivec2(5, 9)));
    assert_eq!((path[0], *path.last().unwrap()), (ivec2(2, 2), ivec2(8, 2)));

    g.diagonal_mode = DiagonalMode::Never;
    g.default_compute_heuristic = Heuristic::Manhattan;
    g.default_estimate_heuristic = Heuristic::Manhattan;
    let path = g.get_id_path(ivec2(2, 2), ivec2(8, 2), false);
    check(&g, &path, false);
    assert_eq!(
        path.len(),
        3 + 7 + 3 + 7 + 1,
        "down 7, across 6, up 7 (plus start)"
    );

    // Corner cutting: a diagonal between two solid cells.
    let mut g = grid(3);
    g.set_point_solid(ivec2(1, 0), true);
    g.set_point_solid(ivec2(0, 1), true);
    assert_eq!(
        g.get_id_path(ivec2(0, 0), ivec2(1, 1), false).len(),
        2,
        "Always squeezes through"
    );
    g.diagonal_mode = DiagonalMode::AtLeastOneWalkable;
    assert!(
        g.get_id_path(ivec2(0, 0), ivec2(1, 1), false).is_empty(),
        "boxed in"
    );
    g.set_point_solid(ivec2(0, 1), false);
    assert_eq!(g.get_id_path(ivec2(0, 0), ivec2(1, 1), false).len(), 2);
    g.diagonal_mode = DiagonalMode::OnlyIfNoObstacles;
    assert_eq!(
        g.get_id_path(ivec2(0, 0), ivec2(1, 1), false).len(),
        3,
        "around the corner"
    );

    // Weights: a swamp across the straight way makes the path go around it.
    let mut g = grid(7);
    g.diagonal_mode = DiagonalMode::Never;
    g.fill_weight_scale_region((ivec2(3, 0), ivec2(1, 6)), 10.0);
    let path = g.get_id_path(ivec2(0, 3), ivec2(6, 3), false);
    assert!(
        path.contains(&ivec2(3, 6)),
        "crosses below the swamp: {path:?}"
    );
}

#[test]
fn blocked_partial_and_solid_ends() {
    let mut g = grid(8);
    // A closed box around (6, 6).
    for c in [
        ivec2(5, 5),
        ivec2(6, 5),
        ivec2(7, 5),
        ivec2(5, 6),
        ivec2(5, 7),
    ] {
        g.set_point_solid(c, true);
    }
    assert!(g.get_id_path(ivec2(0, 0), ivec2(6, 6), false).is_empty());
    let partial = g.get_id_path(ivec2(0, 0), ivec2(6, 6), true);
    let last = *partial.last().unwrap();
    assert!(
        (last - ivec2(6, 6)).abs().max_element() == 2,
        "ends next to the box: {last:?}"
    );
    // A solid start gives nothing, even to itself; the same cell gives itself.
    assert!(g.get_id_path(ivec2(5, 5), ivec2(5, 5), false).is_empty());
    assert_eq!(
        g.get_id_path(ivec2(1, 1), ivec2(1, 1), false),
        [ivec2(1, 1)]
    );
    // Out of bounds: nothing.
    assert!(g.get_id_path(ivec2(0, 0), ivec2(20, 0), false).is_empty());
}

#[test]
fn jump_point_search_finds_the_same_way() {
    for mode in [
        DiagonalMode::Always,
        DiagonalMode::Never,
        DiagonalMode::AtLeastOneWalkable,
        DiagonalMode::OnlyIfNoObstacles,
    ] {
        let mut g = grid(20);
        g.diagonal_mode = mode;
        g.fill_solid_region((ivec2(10, 0), ivec2(1, 15)), true);
        g.fill_solid_region((ivec2(4, 8), ivec2(4, 1)), true);
        let plain = g.get_point_path(ivec2(1, 1), ivec2(18, 3), false);
        g.jumping_enabled = true;
        let jumped = g.get_point_path(ivec2(1, 1), ivec2(18, 3), false);
        assert!(!jumped.is_empty(), "{mode:?}");
        assert!(jumped.len() <= plain.len(), "jump points only");
        let len = |p: &[Vec2]| p.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
        assert!(
            (len(&plain) - len(&jumped)).abs() < 1.0,
            "{mode:?}: same length"
        );
        assert_eq!(
            (jumped[0], *jumped.last().unwrap()),
            (plain[0], *plain.last().unwrap())
        );
    }
}

#[test]
fn grids_from_tilemaps() {
    let set = TileSet::new(TextureId::WHITE, (16, 16), (8, 5))
        .with_terrain("stone", (4, 0), TileCollision::Solid)
        .with_collision((0, 4), TileCollision::OneWay);
    let mut layer = TileMapLayer::new(set);
    layer.set_cells_terrain(&[(2, 0), (2, 1), (2, 2)], 0);
    layer.set_cell((0, 3), (0, 4)); // a one-way plank is walkable
    layer.set_cell((4, 3), (0, 4));
    let mut g = layer.astar_grid(None);
    assert_eq!(g.region, (ivec2(0, 0), ivec2(5, 4)));
    assert!(g.is_point_solid(ivec2(2, 1)));
    assert!(!g.is_point_solid(ivec2(0, 3)));
    assert_eq!(
        g.get_point_position(ivec2(1, 2)),
        Some(vec2(24.0, 40.0)),
        "cell centers"
    );
    let path = g.get_id_path(ivec2(0, 0), ivec2(4, 0), false);
    assert!(
        path.iter().all(|c| c.x != 2 || c.y == 3),
        "around the wall: {path:?}"
    );
}

#[test]
fn astar2d_graphs() {
    let mut a = AStar2D::new();
    // A square of four points with a long and a short way from 1 to 3.
    a.add_point(1, vec2(0.0, 0.0), 1.0);
    a.add_point(2, vec2(0.0, 10.0), 1.0);
    a.add_point(3, vec2(10.0, 10.0), 1.0);
    a.add_point(4, vec2(100.0, 0.0), 1.0);
    a.connect_points(1, 2, true);
    a.connect_points(2, 3, true);
    a.connect_points(1, 4, true);
    a.connect_points(4, 3, false); // one way
    assert_eq!(a.get_id_path(1, 3, false), [1, 2, 3]);
    assert_eq!(
        a.get_point_path(1, 3, false),
        [vec2(0.0, 0.0), vec2(0.0, 10.0), vec2(10.0, 10.0)]
    );
    assert!(a.are_points_connected(4, 3, false));
    assert!(!a.are_points_connected(4, 3, true));

    // Weights and disabled points reroute; one-way links stay one way.
    a.set_point_weight_scale(2, 50.0);
    assert_eq!(a.get_id_path(1, 3, false), [1, 4, 3]);
    assert_eq!(
        a.get_id_path(3, 1, false),
        [3, 2, 1],
        "4 -> 3 only goes one way"
    );
    a.set_point_disabled(2, true);
    assert!(a.get_id_path(3, 1, false).is_empty());
    assert_eq!(
        a.get_id_path(3, 1, true),
        [3],
        "partial: stays at the closest reachable point"
    );

    assert_eq!(a.get_closest_point(vec2(9.0, 9.0), false), Some(3));
    assert_eq!(
        a.get_closest_point(vec2(0.0, 9.0), false),
        Some(1),
        "2 is disabled"
    );
    assert_eq!(a.get_closest_point(vec2(0.0, 9.0), true), Some(2));
    assert_eq!(
        a.get_closest_position_in_segment(vec2(50.0, -3.0)),
        Some(vec2(50.0, 0.0))
    );
    a.remove_point(4);
    assert_eq!(a.get_point_connections(1), [2]);
    assert_eq!(a.get_available_point_id(), 0);
}
