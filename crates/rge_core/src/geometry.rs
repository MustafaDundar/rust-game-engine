//! Polygon helpers: triangulation (for drawing `Polygon2D`), convex
//! decomposition (for `CollisionPolygon2D`), and area / centroid / inertia
//! (for rigid bodies).

use glam::Vec2;

fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

/// Twice the signed area: positive when the points go clockwise on screen
/// (y down), i.e. counter-clockwise in math coordinates.
pub fn signed_area2(points: &[Vec2]) -> f32 {
    let n = points.len();
    (0..n).map(|i| cross(points[i], points[(i + 1) % n])).sum()
}

/// Whether the polygon is convex (collinear points allowed).
pub fn is_convex(points: &[Vec2]) -> bool {
    let n = points.len();
    if n < 3 {
        return false;
    }
    let mut sign = 0.0f32;
    for i in 0..n {
        let (a, b, c) = (points[i], points[(i + 1) % n], points[(i + 2) % n]);
        let z = cross(b - a, c - b);
        if z.abs() > 1e-6 {
            if sign != 0.0 && z.signum() != sign {
                return false;
            }
            sign = z.signum();
        }
    }
    sign != 0.0
}

fn point_in_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let d1 = cross(b - a, p - a);
    let d2 = cross(c - b, p - b);
    let d3 = cross(a - c, p - c);
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

/// Splits a simple polygon (convex or concave, either winding) into
/// triangles by ear clipping. Returns indices into `points`.
pub fn triangulate(points: &[Vec2]) -> Vec<[usize; 3]> {
    let n = points.len();
    if n < 3 {
        return Vec::new();
    }
    // Work in one winding so "convex corner" has one sign.
    let mut idx: Vec<usize> = (0..n).collect();
    if signed_area2(points) < 0.0 {
        idx.reverse();
    }
    let mut out = Vec::with_capacity(n - 2);
    let mut guard = 0;
    while idx.len() > 3 && guard < n * n {
        guard += 1;
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, c) = (points[ia], points[ib], points[ic]);
            if cross(b - a, c - b) <= 1e-9 {
                continue; // reflex or flat corner
            }
            let blocked = idx
                .iter()
                .any(|&j| j != ia && j != ib && j != ic && point_in_triangle(points[j], a, b, c));
            if !blocked {
                out.push([ia, ib, ic]);
                idx.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            // Self-intersecting or degenerate: drop a vertex and carry on.
            idx.remove(0);
        }
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

/// Splits a simple polygon into convex pieces of at most `max_vertices`
/// points (triangulation, then merging neighbors while the result stays
/// convex: Hertel–Mehlhorn). Pieces keep the polygon's winding.
pub fn convex_decompose(points: &[Vec2], max_vertices: usize) -> Vec<Vec<Vec2>> {
    if points.len() <= max_vertices && is_convex(points) {
        return vec![points.to_vec()];
    }
    let flip = signed_area2(points) < 0.0;
    let mut pieces: Vec<Vec<usize>> = triangulate(points)
        .into_iter()
        .map(|t| t.to_vec())
        .collect();
    // Triangles come out in positive winding; merge across shared edges.
    let mut merged = true;
    while merged {
        merged = false;
        'outer: for i in 0..pieces.len() {
            for j in (i + 1)..pieces.len() {
                if let Some(joined) = join(&pieces[i], &pieces[j])
                    && joined.len() <= max_vertices
                {
                    let pts: Vec<Vec2> = joined.iter().map(|&k| points[k]).collect();
                    if is_convex(&pts) {
                        pieces[i] = joined;
                        pieces.swap_remove(j);
                        merged = true;
                        break 'outer;
                    }
                }
            }
        }
    }
    pieces
        .into_iter()
        .map(|p| {
            let mut pts: Vec<Vec2> = p.into_iter().map(|k| points[k]).collect();
            if flip {
                pts.reverse();
            }
            pts
        })
        .collect()
}

/// Joins two index loops (same winding) sharing an edge `a→b` / `b→a`.
fn join(p: &[usize], q: &[usize]) -> Option<Vec<usize>> {
    let (np, nq) = (p.len(), q.len());
    for i in 0..np {
        let (a, b) = (p[i], p[(i + 1) % np]);
        for j in 0..nq {
            if q[j] == b && q[(j + 1) % nq] == a {
                // p up to a, then q from after a around to before b, then b…
                let mut out = Vec::with_capacity(np + nq - 2);
                for k in 0..np {
                    out.push(p[(i + 1 + k) % np]); // starts at b, ends at a
                }
                for k in 2..nq {
                    out.push(q[(j + k) % nq]);
                }
                return Some(out);
            }
        }
    }
    None
}

/// Area, centroid and polar moment of area about the centroid (∫ r² dA) of
/// a simple polygon, whatever its winding.
pub fn area_centroid_inertia(points: &[Vec2]) -> (f32, Vec2, f32) {
    let n = points.len();
    let (mut a2, mut c, mut i_origin) = (0.0f32, Vec2::ZERO, 0.0f32);
    for k in 0..n {
        let (p, q) = (points[k], points[(k + 1) % n]);
        let w = cross(p, q);
        a2 += w;
        c += (p + q) * w;
        i_origin += w * (p.dot(p) + p.dot(q) + q.dot(q));
    }
    if a2.abs() < 1e-9 {
        return (0.0, points.first().copied().unwrap_or_default(), 0.0);
    }
    let area = a2 * 0.5;
    let centroid = c / (3.0 * a2);
    // ∫ r² dA about the origin, then moved to the centroid (parallel axis).
    let i_o = i_origin / 12.0;
    let i_c = i_o - area * centroid.length_squared();
    (area.abs(), centroid, i_c.abs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec2;

    fn l_shape() -> Vec<Vec2> {
        // An "L": 3 x 3 with the top-right 2 x 2 cut out (area 5).
        vec![
            vec2(0.0, 0.0),
            vec2(1.0, 0.0),
            vec2(1.0, 2.0),
            vec2(3.0, 2.0),
            vec2(3.0, 3.0),
            vec2(0.0, 3.0),
        ]
    }

    #[test]
    fn triangulates_concave_polygons_in_both_windings() {
        for mut pts in [l_shape(), l_shape()] {
            let tris = triangulate(&pts);
            assert_eq!(tris.len(), pts.len() - 2);
            let area: f32 = tris
                .iter()
                .map(|t| signed_area2(&[pts[t[0]], pts[t[1]], pts[t[2]]]).abs() * 0.5)
                .sum();
            assert!((area - 5.0).abs() < 1e-5, "{area}");
            pts.reverse();
        }
        let mut rev = l_shape();
        rev.reverse();
        let area: f32 = triangulate(&rev)
            .iter()
            .map(|t| signed_area2(&[rev[t[0]], rev[t[1]], rev[t[2]]]).abs() * 0.5)
            .sum();
        assert!((area - 5.0).abs() < 1e-5);
    }

    #[test]
    fn decomposes_into_few_convex_pieces() {
        let parts = convex_decompose(&l_shape(), 8);
        assert_eq!(parts.len(), 2, "{parts:?}");
        assert!(parts.iter().all(|p| is_convex(p)));
        let area: f32 = parts.iter().map(|p| area_centroid_inertia(p).0).sum();
        assert!((area - 5.0).abs() < 1e-5);
        // A convex polygon stays whole; a big circle-ish one is split by the vertex limit.
        let square = [
            vec2(0.0, 0.0),
            vec2(1.0, 0.0),
            vec2(1.0, 1.0),
            vec2(0.0, 1.0),
        ];
        assert_eq!(convex_decompose(&square, 8).len(), 1);
        let circle: Vec<Vec2> = (0..20)
            .map(|i| Vec2::from_angle(i as f32 / 20.0 * std::f32::consts::TAU) * 10.0)
            .collect();
        let parts = convex_decompose(&circle, 8);
        assert!(parts.len() >= 3 && parts.iter().all(|p| p.len() <= 8 && is_convex(p)));
    }

    #[test]
    fn mass_properties_of_a_square() {
        let sq = [
            vec2(1.0, 1.0),
            vec2(3.0, 1.0),
            vec2(3.0, 3.0),
            vec2(1.0, 3.0),
        ];
        let (area, c, i) = area_centroid_inertia(&sq);
        assert_eq!(area, 4.0);
        assert!(c.distance(vec2(2.0, 2.0)) < 1e-5);
        // Square of side s: polar moment s^4 / 6.
        assert!((i - 16.0 / 6.0).abs() < 1e-4, "{i}");
    }
}
