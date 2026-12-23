//! 2D navigation, like Godot's: navigation polygons baked into convex
//! pieces, regions merged into one map, path queries (A* over polygons and a
//! funnel to pull the path tight), `NavigationAgent2D` path following and
//! RVO avoidance (ORCA, as Godot's RVO2), and obstacles.
//!
//! ```
//! # use rge_core::*;
//! let mut tree = SceneTree::new();
//! let mut nav = NavigationPolygon::new().with_agent_radius(0.0);
//! nav.add_outline(vec![vec2(0.0, 0.0), vec2(200.0, 0.0), vec2(200.0, 200.0), vec2(0.0, 200.0)]);
//! nav.add_outline(vec![vec2(50.0, 50.0), vec2(150.0, 50.0), vec2(150.0, 150.0), vec2(50.0, 150.0)]); // a hole
//! nav.bake();
//! let root = tree.root();
//! tree.add_child(root, Node::navigation_region("Region", nav));
//! let path = tree.navigation_get_path(vec2(25.0, 100.0), vec2(175.0, 100.0), true, 1);
//! assert_eq!(path.first(), Some(&vec2(25.0, 100.0)));
//! assert_eq!(path.last(), Some(&vec2(175.0, 100.0)));
//! assert!(path.len() == 4); // around a corner of the hole
//! ```

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use glam::{Affine2, Vec2};

use crate::lists::Tag;
use crate::{NodeId, NodeKind, SceneTree, Shape2D, Variant};

// ---------------------------------------------------------------------------
// Navigation polygons
// ---------------------------------------------------------------------------

/// Walkable area (Godot's `NavigationPolygon`): outlines baked into convex
/// polygons. Outlines inside other outlines are holes. Baking shrinks the
/// area by `agent_radius`, so agents keep their distance from walls.
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationPolygon {
    outlines: Vec<Vec<Vec2>>,
    /// Distance kept from the edges when baking (Godot's default: 10).
    pub agent_radius: f32,
    vertices: Vec<Vec2>,
    polygons: Vec<Vec<usize>>,
}

impl Default for NavigationPolygon {
    fn default() -> Self {
        Self {
            outlines: Vec::new(),
            agent_radius: 10.0,
            vertices: Vec::new(),
            polygons: Vec::new(),
        }
    }
}

/// Obstructions for [`NavigationPolygon::bake_with`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NavigationSourceGeometry {
    /// Solid outlines: removed from the walkable area, which then shrinks by
    /// the agent radius around them.
    pub obstructions: Vec<Vec<Vec2>>,
    /// Removed after shrinking, exactly as drawn (Godot's
    /// `carve_navigation_mesh` obstacles).
    pub carves: Vec<Vec<Vec2>>,
}

fn to_arrays(p: &[Vec2]) -> Vec<[f32; 2]> {
    p.iter().map(|v| [v.x, v.y]).collect()
}

fn from_array(p: &[f32; 2]) -> Vec2 {
    Vec2::new(p[0], p[1])
}

impl NavigationPolygon {
    pub fn new() -> Self {
        Self::default()
    }

    /// A rectangle outline, baked.
    pub fn from_rect(position: Vec2, size: Vec2, agent_radius: f32) -> Self {
        let mut n = Self::new().with_agent_radius(agent_radius);
        n.add_outline(vec![
            position,
            position + Vec2::new(size.x, 0.0),
            position + size,
            position + Vec2::new(0.0, size.y),
        ]);
        n.bake();
        n
    }

    pub fn with_agent_radius(mut self, radius: f32) -> Self {
        self.agent_radius = radius.max(0.0);
        self
    }

    pub fn with_outline(mut self, outline: Vec<Vec2>) -> Self {
        self.add_outline(outline);
        self
    }

    /// Adds an outline. Call [`NavigationPolygon::bake`] afterwards.
    pub fn add_outline(&mut self, outline: Vec<Vec2>) {
        if outline.len() >= 3 {
            self.outlines.push(outline);
        }
    }

    pub fn outlines(&self) -> &[Vec<Vec2>] {
        &self.outlines
    }

    pub fn clear_outlines(&mut self) {
        self.outlines.clear();
    }

    /// Sets the baked polygons by hand (Godot's `set_vertices` and
    /// `add_polygon`). Each polygon must be convex.
    pub fn set_polygons(&mut self, vertices: Vec<Vec2>, polygons: Vec<Vec<usize>>) {
        let n = vertices.len();
        self.vertices = vertices;
        self.polygons = polygons
            .into_iter()
            .filter(|p| p.len() >= 3 && p.iter().all(|&i| i < n))
            .collect();
    }

    /// The baked vertices.
    pub fn vertices(&self) -> &[Vec2] {
        &self.vertices
    }

    /// The baked convex polygons, as indices into [`NavigationPolygon::vertices`].
    pub fn polygons(&self) -> &[Vec<usize>] {
        &self.polygons
    }

    /// Polygon `i`'s points.
    pub fn polygon_points(&self, i: usize) -> Vec<Vec2> {
        self.polygons
            .get(i)
            .map(|p| p.iter().map(|&v| self.vertices[v]).collect())
            .unwrap_or_default()
    }

    /// Bakes the outlines into convex polygons.
    pub fn bake(&mut self) {
        self.bake_with(&NavigationSourceGeometry::default());
    }

    /// Bakes the outlines minus `source`'s obstructions.
    pub fn bake_with(&mut self, source: &NavigationSourceGeometry) {
        use i_overlay::core::fill_rule::FillRule;
        use i_overlay::core::overlay_rule::OverlayRule;
        use i_overlay::float::simplify::SimplifyShape;
        use i_overlay::float::single::SingleFloatOverlay;
        use i_overlay::mesh::float::outline::offset::OutlineOffset;
        use i_overlay::mesh::float::style::{LineJoin, OutlineStyle};
        use i_triangle::float::triangulatable::Triangulatable;

        self.vertices.clear();
        self.polygons.clear();
        let outlines: Vec<Vec<[f32; 2]>> = self.outlines.iter().map(|o| to_arrays(o)).collect();
        if outlines.is_empty() {
            return;
        }
        // Nested outlines are holes.
        let mut shapes = outlines.simplify_shape(FillRule::EvenOdd);
        let solid: Vec<Vec<[f32; 2]>> = source.obstructions.iter().map(|o| to_arrays(o)).collect();
        if !solid.is_empty() && !shapes.is_empty() {
            shapes = shapes.overlay(&solid, OverlayRule::Difference, FillRule::NonZero);
        }
        if self.agent_radius > 0.0 && !shapes.is_empty() {
            let style = OutlineStyle::new(-self.agent_radius).line_join(LineJoin::Bevel);
            shapes = shapes.outline(&style);
        }
        let carves: Vec<Vec<[f32; 2]>> = source.carves.iter().map(|o| to_arrays(o)).collect();
        if !carves.is_empty() && !shapes.is_empty() {
            shapes = shapes.overlay(&carves, OverlayRule::Difference, FillRule::NonZero);
        }
        if shapes.is_empty() {
            return;
        }
        let convex = shapes.triangulate().into_delaunay().to_convex_polygons();
        let mut index: HashMap<(u32, u32), usize> = HashMap::new();
        for poly in convex {
            if poly.len() < 3 {
                continue;
            }
            let ids: Vec<usize> = poly
                .iter()
                .map(|p| {
                    let v = from_array(p);
                    *index
                        .entry((v.x.to_bits(), v.y.to_bits()))
                        .or_insert_with(|| {
                            self.vertices.push(v);
                            self.vertices.len() - 1
                        })
                })
                .collect();
            self.polygons.push(ids);
        }
    }
}

// ---------------------------------------------------------------------------
// Nodes
// ---------------------------------------------------------------------------

/// Where [`SceneTree::bake_navigation_polygon`] looks for obstructions
/// (Godot's `source_geometry_mode`).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum NavigationSourceMode {
    /// The region's own children and their descendants.
    #[default]
    RegionChildren,
    /// Nodes in a group, and their descendants.
    Group(String),
    /// Only those nodes of the group, not their children.
    GroupExplicit(String),
}

/// A walkable area in the world (Godot's `NavigationRegion2D`). Regions
/// whose polygons share edges are joined into one navigation map.
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationRegion {
    pub navigation_polygon: NavigationPolygon,
    pub enabled: bool,
    /// Bit mask: paths only use regions with a layer in the query's mask.
    pub navigation_layers: u32,
    /// Added to a path's cost when it enters this region from another.
    pub enter_cost: f32,
    /// Multiplies distances travelled inside this region.
    pub travel_cost: f32,
    /// Where baking looks for static bodies and obstacles to cut out.
    pub source_geometry_mode: NavigationSourceMode,
    /// Physics layers of static bodies cut out when baking.
    pub parsed_collision_mask: u32,
    /// Bakes from the scene (outlines minus static bodies and obstacles)
    /// once the region is in the tree.
    pub bake_on_ready: bool,
}

impl NavigationRegion {
    pub fn new(navigation_polygon: NavigationPolygon) -> Self {
        Self {
            navigation_polygon,
            enabled: true,
            navigation_layers: 1,
            enter_cost: 0.0,
            travel_cost: 1.0,
            source_geometry_mode: NavigationSourceMode::RegionChildren,
            parsed_collision_mask: u32::MAX,
            bake_on_ready: false,
        }
    }
}

/// How a path is pulled tight (Godot's `PathPostProcessing`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathPostProcessing {
    /// The shortest path through the polygons, hugging corners.
    #[default]
    CorridorFunnel,
    /// Through the middle of each polygon edge crossed.
    EdgeCentered,
    /// Only the start and the end point of each polygon (no smoothing).
    None,
}

/// Follows paths and avoids other agents (Godot's `NavigationAgent2D`). It
/// moves nothing itself: its parent reads [`SceneTree::navigation_agent_next_path_position`]
/// and moves, and with avoidance it moves by the `velocity_computed` signal.
///
/// Signals: `path_changed`, `waypoint_reached` (position), `target_reached`,
/// `navigation_finished`, `velocity_computed` (safe velocity).
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationAgent {
    target_position: Vec2,
    target_submitted: bool,
    /// Waypoints count as reached within this distance.
    pub path_desired_distance: f32,
    /// The target counts as reached within this distance.
    pub target_desired_distance: f32,
    /// A new path is found when the agent strays this far from its path.
    pub path_max_distance: f32,
    pub navigation_layers: u32,
    pub path_postprocessing: PathPostProcessing,
    /// Avoidance (RVO): computes `velocity_computed` from `velocity`.
    pub avoidance_enabled: bool,
    pub radius: f32,
    pub neighbor_distance: f32,
    pub max_neighbors: usize,
    /// How far ahead (seconds) other agents are avoided.
    pub time_horizon_agents: f32,
    pub max_speed: f32,
    /// Layers this agent is on, and layers of agents it avoids.
    pub avoidance_layers: u32,
    pub avoidance_mask: u32,
    /// Agents with a lower priority give way to higher ones (0..1).
    pub avoidance_priority: f32,
    // Runtime.
    path: Vec<Vec2>,
    path_index: usize,
    path_map_version: u64,
    target_reached: bool,
    navigation_finished: bool,
    last_waypoint_reached: bool,
    velocity: Vec2,
    velocity_submitted: bool,
    rvo_velocity: Vec2,
    safe_velocity: Vec2,
}

impl Default for NavigationAgent {
    fn default() -> Self {
        Self {
            target_position: Vec2::ZERO,
            target_submitted: false,
            path_desired_distance: 20.0,
            target_desired_distance: 10.0,
            path_max_distance: 100.0,
            navigation_layers: 1,
            path_postprocessing: PathPostProcessing::CorridorFunnel,
            avoidance_enabled: false,
            radius: 10.0,
            neighbor_distance: 500.0,
            max_neighbors: 10,
            time_horizon_agents: 1.0,
            max_speed: 100.0,
            avoidance_layers: 1,
            avoidance_mask: 1,
            avoidance_priority: 1.0,
            path: Vec::new(),
            path_index: 0,
            path_map_version: 0,
            target_reached: false,
            navigation_finished: false,
            last_waypoint_reached: false,
            velocity: Vec2::ZERO,
            velocity_submitted: false,
            rvo_velocity: Vec2::ZERO,
            safe_velocity: Vec2::ZERO,
        }
    }
}

impl NavigationAgent {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_avoidance(mut self, radius: f32, max_speed: f32) -> Self {
        self.avoidance_enabled = true;
        self.radius = radius;
        self.max_speed = max_speed;
        self
    }

    pub fn with_distances(mut self, path_desired: f32, target_desired: f32) -> Self {
        self.path_desired_distance = path_desired;
        self.target_desired_distance = target_desired;
        self
    }

    pub fn target_position(&self) -> Vec2 {
        self.target_position
    }

    /// Sets where to go; a path is found when it is next needed.
    pub fn set_target_position(&mut self, target: Vec2) {
        self.target_position = target;
        self.target_submitted = true;
        self.request_repath();
    }

    /// The velocity the agent wants. With avoidance, `velocity_computed`
    /// gives back a safe one after the physics step's scripts.
    pub fn set_velocity(&mut self, velocity: Vec2) {
        self.velocity = velocity;
        self.velocity_submitted = true;
    }

    /// Replaces the avoidance's current velocity (after teleporting).
    pub fn set_velocity_forced(&mut self, velocity: Vec2) {
        self.rvo_velocity = velocity;
        self.set_velocity(velocity);
    }

    pub fn velocity(&self) -> Vec2 {
        self.velocity
    }

    /// The last velocity avoidance computed.
    pub fn safe_velocity(&self) -> Vec2 {
        self.safe_velocity
    }

    /// The current path (Godot's `get_current_navigation_path`).
    pub fn current_navigation_path(&self) -> &[Vec2] {
        &self.path
    }

    pub fn current_navigation_path_index(&self) -> usize {
        self.path_index
    }

    pub fn is_target_reached(&self) -> bool {
        self.target_reached
    }

    /// The end of the current path (the closest reachable point to the target).
    pub fn final_position(&self) -> Option<Vec2> {
        self.path.last().copied()
    }

    /// True if the path ends within `target_desired_distance` of the target.
    pub fn is_target_reachable(&self) -> bool {
        self.final_position()
            .is_some_and(|f| f.distance(self.target_position) <= self.target_desired_distance)
    }

    fn request_repath(&mut self) {
        self.path.clear();
        self.path_index = 0;
        self.target_reached = false;
        self.navigation_finished = false;
        self.last_waypoint_reached = false;
    }
}

/// Something agents steer around (Godot's `NavigationObstacle2D`): a circle
/// avoided by agents, and/or an outline cut out of navigation polygons when
/// they are baked from the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationObstacle {
    /// Agents keep out of this circle (0: none).
    pub radius: f32,
    /// Outline (around the node) cut from the navigation mesh when baking.
    pub vertices: Vec<Vec2>,
    pub avoidance_enabled: bool,
    pub avoidance_layers: u32,
    /// The obstacle's own velocity, for agents to predict.
    pub velocity: Vec2,
    /// Cut `vertices` from navigation polygons baked from the scene.
    pub affect_navigation_mesh: bool,
    /// Cut exactly, without the agent radius around it.
    pub carve_navigation_mesh: bool,
}

impl Default for NavigationObstacle {
    fn default() -> Self {
        Self {
            radius: 0.0,
            vertices: Vec::new(),
            avoidance_enabled: true,
            avoidance_layers: 1,
            velocity: Vec2::ZERO,
            affect_navigation_mesh: false,
            carve_navigation_mesh: false,
        }
    }
}

impl NavigationObstacle {
    pub fn circle(radius: f32) -> Self {
        Self {
            radius,
            ..Self::default()
        }
    }

    pub fn outline(vertices: Vec<Vec2>) -> Self {
        Self {
            vertices,
            affect_navigation_mesh: true,
            ..Self::default()
        }
    }
}

// ---------------------------------------------------------------------------
// The map
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct MapPoly {
    points: Vec<Vec2>,
    region: Option<NodeId>,
    layers: u32,
    enter_cost: f32,
    travel_cost: f32,
    /// For each edge (points[i] → points[i+1]): the polygon across it.
    neighbors: Vec<Option<usize>>,
}

/// The merged navigation map and the agents' state (Godot's NavigationServer2D).
#[derive(Clone, Debug, Default)]
pub struct NavigationServer {
    polys: Vec<MapPoly>,
    signature: Vec<(NodeId, [f32; 6], bool, u32)>,
    region_versions: HashMap<NodeId, NavigationPolygon>,
    version: u64,
    /// Edges of different regions closer than this are joined (Godot's
    /// `edge_connection_margin`, default 1).
    pub edge_connection_margin: f32,
}

impl NavigationServer {
    /// Bumped whenever the map changes.
    pub fn map_version(&self) -> u64 {
        self.version
    }

    /// The map's convex polygons, in world coordinates.
    pub fn map_polygons(&self) -> impl Iterator<Item = &[Vec2]> {
        self.polys.iter().map(|p| p.points.as_slice())
    }
}

fn point_in_convex(p: Vec2, poly: &[Vec2]) -> bool {
    let n = poly.len();
    let mut sign = 0.0f32;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let c = (b - a).perp_dot(p - a);
        if c.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = c.signum();
        } else if c.signum() != sign {
            return false;
        }
    }
    true
}

pub(crate) fn closest_on_segment(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = b - a;
    let l2 = ab.length_squared();
    if l2 <= f32::EPSILON {
        return a;
    }
    a + ab * ((p - a).dot(ab) / l2).clamp(0.0, 1.0)
}

fn closest_in_poly(p: Vec2, poly: &[Vec2]) -> Vec2 {
    if point_in_convex(p, poly) {
        return p;
    }
    let mut best = poly[0];
    let mut d = f32::MAX;
    for i in 0..poly.len() {
        let q = closest_on_segment(p, poly[i], poly[(i + 1) % poly.len()]);
        let dq = q.distance_squared(p);
        if dq < d {
            d = dq;
            best = q;
        }
    }
    best
}

#[derive(PartialEq)]
struct Open {
    f: f32,
    poly: usize,
}

impl Eq for Open {}

impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        other.f.total_cmp(&self.f).then(other.poly.cmp(&self.poly))
    }
}

/// `cross(b - a, c - a)`.
fn tri(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (b - a).perp_dot(c - a)
}

/// The simple stupid funnel: shortest path through `portals` (left, right),
/// the first and last being the start and end points.
fn funnel(portals: &[(Vec2, Vec2)]) -> Vec<Vec2> {
    let mut path = vec![portals[0].0];
    let mut apex = portals[0].0;
    let (mut left, mut right) = portals[0];
    let (mut li, mut ri) = (0usize, 0usize);
    let mut i = 1;
    while i < portals.len() {
        let (l, r) = portals[i];
        // Narrow the right side.
        if tri(apex, right, r) >= 0.0 {
            if apex == right || tri(apex, left, r) < 0.0 {
                right = r;
                ri = i;
            } else {
                path.push(left);
                apex = left;
                let ai = li;
                (left, right) = (apex, apex);
                (li, ri) = (ai, ai);
                i = ai + 1;
                continue;
            }
        }
        // Narrow the left side.
        if tri(apex, left, l) <= 0.0 {
            if apex == left || tri(apex, right, l) > 0.0 {
                left = l;
                li = i;
            } else {
                path.push(right);
                apex = right;
                let ai = ri;
                (left, right) = (apex, apex);
                (li, ri) = (ai, ai);
                i = ai + 1;
                continue;
            }
        }
        i += 1;
    }
    let end = portals[portals.len() - 1].0;
    if path.last() != Some(&end) {
        path.push(end);
    }
    path
}

impl NavigationServer {
    fn closest_poly(&self, p: Vec2, layers: u32) -> Option<(usize, Vec2)> {
        let mut best = None;
        let mut d = f32::MAX;
        for (i, poly) in self.polys.iter().enumerate() {
            if poly.layers & layers == 0 {
                continue;
            }
            let q = closest_in_poly(p, &poly.points);
            let dq = q.distance_squared(p);
            if dq < d {
                d = dq;
                best = Some((i, q));
            }
        }
        best
    }

    /// The closest point on the map to `p` (Godot's `map_get_closest_point`).
    pub fn closest_point(&self, p: Vec2, layers: u32) -> Option<Vec2> {
        self.closest_poly(p, layers).map(|(_, q)| q)
    }

    /// A path from `from` to `to` (both moved onto the map). If `to` can't be
    /// reached, the path ends at the closest reachable point.
    pub fn get_path(
        &self,
        from: Vec2,
        to: Vec2,
        mode: PathPostProcessing,
        layers: u32,
    ) -> Vec<Vec2> {
        let Some((start_poly, start)) = self.closest_poly(from, layers) else {
            return Vec::new();
        };
        let Some((end_poly, mut end)) = self.closest_poly(to, layers) else {
            return Vec::new();
        };
        // A* over polygons; the cost is the distance between the points
        // where the path crosses edges.
        let n = self.polys.len();
        let mut g = vec![f32::MAX; n];
        let mut entry = vec![Vec2::ZERO; n];
        let mut came: Vec<Option<(usize, usize)>> = vec![None; n];
        let mut closed = vec![false; n];
        let mut open = BinaryHeap::new();
        g[start_poly] = 0.0;
        entry[start_poly] = start;
        open.push(Open {
            f: start.distance(end),
            poly: start_poly,
        });
        let mut found = start_poly == end_poly;
        // The polygon closest to the target, in case it is unreachable.
        let mut nearest = (start_poly, start.distance(end));
        while let Some(Open { poly, .. }) = open.pop() {
            if closed[poly] {
                continue;
            }
            closed[poly] = true;
            if poly == end_poly {
                found = true;
                break;
            }
            let p = &self.polys[poly];
            let d = closest_in_poly(to, &p.points).distance(to);
            if d < nearest.1 {
                nearest = (poly, d);
            }
            for (e, nb) in p.neighbors.iter().enumerate() {
                let Some(nb) = *nb else { continue };
                if closed[nb] || self.polys[nb].layers & layers == 0 {
                    continue;
                }
                let a = p.points[e];
                let b = p.points[(e + 1) % p.points.len()];
                let q = closest_on_segment(entry[poly], a, b);
                let np = &self.polys[nb];
                let mut cost = g[poly] + entry[poly].distance(q) * p.travel_cost;
                if np.region != p.region {
                    cost += np.enter_cost;
                }
                if cost < g[nb] {
                    g[nb] = cost;
                    entry[nb] = q;
                    came[nb] = Some((poly, e));
                    open.push(Open {
                        f: cost + q.distance(end),
                        poly: nb,
                    });
                }
            }
        }
        let target_poly = if found {
            end_poly
        } else {
            end = closest_in_poly(to, &self.polys[nearest.0].points);
            nearest.0
        };
        // Portals from the start to the target polygon.
        let mut portals = vec![(end, end)];
        let mut at = target_poly;
        while let Some((prev, e)) = came[at] {
            if at == start_poly {
                break;
            }
            let p = &self.polys[prev];
            let a = p.points[e];
            let b = p.points[(e + 1) % p.points.len()];
            // Left and right as seen walking from `prev` into `at`.
            let center = p.points.iter().copied().sum::<Vec2>() / p.points.len() as f32;
            if tri(center, a, b) > 0.0 {
                portals.push((b, a));
            } else {
                portals.push((a, b));
            }
            at = prev;
        }
        portals.push((start, start));
        portals.reverse();
        let mut path = match mode {
            PathPostProcessing::CorridorFunnel => funnel(&portals),
            PathPostProcessing::EdgeCentered => {
                portals.iter().map(|(l, r)| (*l + *r) * 0.5).collect()
            }
            PathPostProcessing::None => vec![start, end],
        };
        path.dedup_by(|a, b| a.distance_squared(*b) < 1e-8);
        path
    }

    /// Rebuilds the map when regions changed. Returns true if it did.
    fn sync(&mut self, regions: Vec<(NodeId, Affine2, &NavigationRegion)>) -> bool {
        let signature: Vec<(NodeId, [f32; 6], bool, u32)> = regions
            .iter()
            .map(|(id, t, r)| (*id, t.to_cols_array(), r.enabled, r.navigation_layers))
            .collect();
        let polys_same = regions.iter().all(|(id, _, r)| {
            self.region_versions
                .get(id)
                .is_some_and(|p| *p == r.navigation_polygon)
        }) && self.region_versions.len() == regions.len();
        if signature == self.signature && polys_same {
            return false;
        }
        self.signature = signature;
        self.region_versions = regions
            .iter()
            .map(|(id, _, r)| (*id, r.navigation_polygon.clone()))
            .collect();
        self.polys.clear();
        for (id, t, r) in &regions {
            if !r.enabled {
                continue;
            }
            let nav = &r.navigation_polygon;
            for poly in nav.polygons() {
                let points: Vec<Vec2> = poly
                    .iter()
                    .map(|&i| t.transform_point2(nav.vertices()[i]))
                    .collect();
                self.polys.push(MapPoly {
                    neighbors: vec![None; points.len()],
                    points,
                    region: Some(*id),
                    layers: r.navigation_layers,
                    enter_cost: r.enter_cost,
                    travel_cost: r.travel_cost,
                });
            }
        }
        // Join polygons that share an edge (vertices within the margin).
        let margin = if self.edge_connection_margin > 0.0 {
            self.edge_connection_margin
        } else {
            1.0
        };
        let key = |p: Vec2| ((p.x / margin).round() as i64, (p.y / margin).round() as i64);
        type Key = (i64, i64);
        let mut edges: HashMap<(Key, Key), (usize, usize)> = HashMap::new();
        for pi in 0..self.polys.len() {
            let n = self.polys[pi].points.len();
            for e in 0..n {
                let a = key(self.polys[pi].points[e]);
                let b = key(self.polys[pi].points[(e + 1) % n]);
                let k = if a < b { (a, b) } else { (b, a) };
                match edges.get(&k) {
                    Some(&(qi, qe)) if qi != pi => {
                        self.polys[pi].neighbors[e] = Some(qi);
                        self.polys[qi].neighbors[qe] = Some(pi);
                    }
                    _ => {
                        edges.insert(k, (pi, e));
                    }
                }
            }
        }
        self.version += 1;
        true
    }
}

// ---------------------------------------------------------------------------
// Avoidance (ORCA, from RVO2)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Line {
    point: Vec2,
    direction: Vec2,
}

fn det(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

const RVO_EPS: f32 = 1e-5;

fn linear_program1(
    lines: &[Line],
    no: usize,
    radius: f32,
    opt: Vec2,
    dir_opt: bool,
    result: &mut Vec2,
) -> bool {
    let l = lines[no];
    let dot = l.point.dot(l.direction);
    let disc = dot * dot + radius * radius - l.point.length_squared();
    if disc < 0.0 {
        return false;
    }
    let sq = disc.sqrt();
    let (mut t_left, mut t_right) = (-dot - sq, -dot + sq);
    for other in &lines[..no] {
        let denom = det(l.direction, other.direction);
        let numer = det(other.direction, l.point - other.point);
        if denom.abs() <= RVO_EPS {
            if numer < 0.0 {
                return false;
            }
            continue;
        }
        let t = numer / denom;
        if denom >= 0.0 {
            t_right = t_right.min(t);
        } else {
            t_left = t_left.max(t);
        }
        if t_left > t_right {
            return false;
        }
    }
    *result = if dir_opt {
        if opt.dot(l.direction) > 0.0 {
            l.point + t_right * l.direction
        } else {
            l.point + t_left * l.direction
        }
    } else {
        let t = l.direction.dot(opt - l.point);
        l.point + t.clamp(t_left, t_right) * l.direction
    };
    true
}

fn linear_program2(
    lines: &[Line],
    radius: f32,
    opt: Vec2,
    dir_opt: bool,
    result: &mut Vec2,
) -> usize {
    *result = if dir_opt {
        opt * radius
    } else if opt.length_squared() > radius * radius {
        opt.normalize_or_zero() * radius
    } else {
        opt
    };
    for i in 0..lines.len() {
        if det(lines[i].direction, lines[i].point - *result) > 0.0 {
            let temp = *result;
            if !linear_program1(lines, i, radius, opt, dir_opt, result) {
                *result = temp;
                return i;
            }
        }
    }
    lines.len()
}

fn linear_program3(lines: &[Line], begin: usize, radius: f32, result: &mut Vec2) {
    let mut distance = 0.0;
    for i in begin..lines.len() {
        if det(lines[i].direction, lines[i].point - *result) > distance {
            let mut proj = Vec::with_capacity(i);
            for j in 0..i {
                let d = det(lines[i].direction, lines[j].direction);
                let point = if d.abs() <= RVO_EPS {
                    if lines[i].direction.dot(lines[j].direction) > 0.0 {
                        continue;
                    }
                    0.5 * (lines[i].point + lines[j].point)
                } else {
                    lines[i].point
                        + (det(lines[j].direction, lines[i].point - lines[j].point) / d)
                            * lines[i].direction
                };
                proj.push(Line {
                    point,
                    direction: (lines[j].direction - lines[i].direction).normalize_or_zero(),
                });
            }
            let temp = *result;
            let opt = Vec2::new(-lines[i].direction.y, lines[i].direction.x);
            if linear_program2(&proj, radius, opt, true, result) < proj.len() {
                *result = temp;
            }
            distance = det(lines[i].direction, lines[i].point - *result);
        }
    }
}

/// One body for avoidance.
#[derive(Clone, Copy, Debug)]
struct Body {
    position: Vec2,
    velocity: Vec2,
    radius: f32,
    layers: u32,
    priority: f32,
    /// Obstacles don't take part of the avoiding.
    obstacle: bool,
}

/// RVO2's `computeNewVelocity` for one agent.
#[allow(clippy::too_many_arguments)]
fn orca(
    me: &Body,
    preferred: Vec2,
    max_speed: f32,
    horizon: f32,
    neighbors: &[Body],
    dt: f32,
) -> Vec2 {
    let inv_h = 1.0 / horizon.max(1e-3);
    let mut lines = Vec::with_capacity(neighbors.len());
    for other in neighbors {
        let rel_pos = other.position - me.position;
        let rel_vel = me.velocity - other.velocity;
        let dist_sq = rel_pos.length_squared();
        let r = me.radius + other.radius;
        let r_sq = r * r;
        let direction;
        let u;
        if dist_sq > r_sq {
            let w = rel_vel - inv_h * rel_pos;
            let w_len_sq = w.length_squared();
            let dot1 = w.dot(rel_pos);
            if dot1 < 0.0 && dot1 * dot1 > r_sq * w_len_sq {
                let w_len = w_len_sq.sqrt();
                let unit_w = w / w_len;
                direction = Vec2::new(unit_w.y, -unit_w.x);
                u = (r * inv_h - w_len) * unit_w;
            } else {
                let leg = (dist_sq - r_sq).sqrt();
                direction = if det(rel_pos, w) > 0.0 {
                    Vec2::new(
                        rel_pos.x * leg - rel_pos.y * r,
                        rel_pos.x * r + rel_pos.y * leg,
                    ) / dist_sq
                } else {
                    -Vec2::new(
                        rel_pos.x * leg + rel_pos.y * r,
                        -rel_pos.x * r + rel_pos.y * leg,
                    ) / dist_sq
                };
                u = rel_vel.dot(direction) * direction - rel_vel;
            }
        } else {
            // Already overlapping: separate within this step.
            let inv_dt = 1.0 / dt.max(1e-4);
            let w = rel_vel - inv_dt * rel_pos;
            let w_len = w.length().max(1e-6);
            let unit_w = w / w_len;
            direction = Vec2::new(unit_w.y, -unit_w.x);
            u = (r * inv_dt - w_len) * unit_w;
        }
        // Share the work with other agents (by priority); obstacles don't move.
        let share = if other.obstacle {
            1.0
        } else {
            let total = me.priority + other.priority;
            if total > 0.0 {
                other.priority / total
            } else {
                0.5
            }
        };
        lines.push(Line {
            point: me.velocity + share * u,
            direction,
        });
    }
    // A slight turn of the wanted velocity breaks perfect symmetry (agents
    // meeting head-on would otherwise stop nose to nose): everyone keeps a
    // little to the same side, so they pass each other.
    let preferred = Vec2::from_angle(0.02).rotate(preferred);
    let mut result = Vec2::ZERO;
    let fail = linear_program2(&lines, max_speed, preferred, false, &mut result);
    if fail < lines.len() {
        linear_program3(&lines, fail, max_speed, &mut result);
    }
    result
}

// ---------------------------------------------------------------------------
// Scene tree glue
// ---------------------------------------------------------------------------

/// A circle as a polygon.
fn circle_points(center: Vec2, radius: f32, segments: usize) -> Vec<Vec2> {
    (0..segments)
        .map(|i| {
            let a = i as f32 / segments as f32 * std::f32::consts::TAU;
            center + Vec2::new(a.cos(), a.sin()) * radius
        })
        .collect()
}

fn shape_outline(shape: &Shape2D) -> Option<Vec<Vec2>> {
    if shape.is_empty() {
        return None;
    }
    Some(match shape {
        Shape2D::Circle { radius } => circle_points(Vec2::ZERO, *radius, 16),
        Shape2D::Rect { size } => {
            let h = *size * 0.5;
            vec![
                Vec2::new(-h.x, -h.y),
                Vec2::new(h.x, -h.y),
                h,
                Vec2::new(-h.x, h.y),
            ]
        }
        Shape2D::Convex(c) => c.points().to_vec(),
    })
}

impl SceneTree {
    pub fn navigation_region(&self, id: NodeId) -> Option<&NavigationRegion> {
        match &self.node(id)?.kind {
            NodeKind::NavigationRegion2D(r) => Some(r),
            _ => None,
        }
    }

    pub fn navigation_region_mut(&mut self, id: NodeId) -> Option<&mut NavigationRegion> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::NavigationRegion2D(r) => Some(r),
            _ => None,
        }
    }

    pub fn navigation_agent(&self, id: NodeId) -> Option<&NavigationAgent> {
        match &self.node(id)?.kind {
            NodeKind::NavigationAgent2D(a) => Some(a),
            _ => None,
        }
    }

    pub fn navigation_agent_mut(&mut self, id: NodeId) -> Option<&mut NavigationAgent> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::NavigationAgent2D(a) => Some(a),
            _ => None,
        }
    }

    pub fn navigation_obstacle_mut(&mut self, id: NodeId) -> Option<&mut NavigationObstacle> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::NavigationObstacle2D(o) => Some(o),
            _ => None,
        }
    }

    /// The navigation map, up to date with the regions.
    pub fn navigation_map(&mut self) -> &NavigationServer {
        self.sync_navigation();
        &self.navigation
    }

    /// A path between two points (Godot's `NavigationServer2D.map_get_path`):
    /// `optimize` pulls it tight around corners, else it goes through edge
    /// middles. `layers` is a mask of region navigation layers.
    pub fn navigation_get_path(
        &mut self,
        from: Vec2,
        to: Vec2,
        optimize: bool,
        layers: u32,
    ) -> Vec<Vec2> {
        self.sync_navigation();
        let mode = if optimize {
            PathPostProcessing::CorridorFunnel
        } else {
            PathPostProcessing::EdgeCentered
        };
        self.navigation.get_path(from, to, mode, layers)
    }

    /// The closest point on the navigation map.
    pub fn navigation_closest_point(&mut self, p: Vec2, layers: u32) -> Option<Vec2> {
        self.sync_navigation();
        self.navigation.closest_point(p, layers)
    }

    fn sync_navigation(&mut self) {
        // Regions waiting to be baked from the scene.
        let pending: Vec<NodeId> = self
            .nodes_of(Tag::NavigationRegion2D)
            .iter()
            .copied()
            .filter(|&id| {
                self.node(id).is_some_and(|n| {
                    n.is_ready
                        && matches!(&n.kind, NodeKind::NavigationRegion2D(r) if r.bake_on_ready)
                })
            })
            .collect();
        for id in pending {
            self.bake_navigation_polygon(id);
            if let Some(r) = self.navigation_region_mut(id) {
                r.bake_on_ready = false;
            }
        }
        let regions: Vec<(NodeId, Affine2)> = self
            .nodes_of(Tag::NavigationRegion2D)
            .iter()
            .copied()
            .filter(|&id| {
                self.node(id).is_some_and(|n| {
                    !n.queued_for_free && matches!(n.kind, NodeKind::NavigationRegion2D(_))
                })
            })
            .map(|id| (id, self.global_transform(id)))
            .collect();
        let mut server = std::mem::take(&mut self.navigation);
        let list: Vec<(NodeId, Affine2, &NavigationRegion)> = regions
            .iter()
            .filter_map(|&(id, t)| Some((id, t, self.navigation_region(id)?)))
            .collect();
        server.sync(list);
        self.navigation = server;
    }

    /// Bakes a region's navigation polygon from its outlines minus static
    /// bodies and obstacles found by its `source_geometry_mode` (Godot's
    /// `bake_navigation_polygon`).
    pub fn bake_navigation_polygon(&mut self, region: NodeId) {
        let Some(r) = self.navigation_region(region) else {
            return;
        };
        let roots: Vec<(NodeId, bool)> = match &r.source_geometry_mode {
            NavigationSourceMode::RegionChildren => self
                .node(region)
                .map(|n| n.children().iter().map(|&c| (c, true)).collect())
                .unwrap_or_default(),
            NavigationSourceMode::Group(g) => self
                .get_nodes_in_group(g)
                .into_iter()
                .map(|c| (c, true))
                .collect(),
            NavigationSourceMode::GroupExplicit(g) => self
                .get_nodes_in_group(g)
                .into_iter()
                .map(|c| (c, false))
                .collect(),
        };
        let mask = r.parsed_collision_mask;
        let to_local = self.global_transform(region).inverse();
        let mut source = NavigationSourceGeometry::default();
        let mut stack: Vec<(NodeId, bool)> = roots;
        while let Some((id, recurse)) = stack.pop() {
            let Some(n) = self.node(id) else { continue };
            let t = to_local * self.global_transform(id);
            let place = |pts: Vec<Vec2>| {
                pts.into_iter()
                    .map(|p| t.transform_point2(p))
                    .collect::<Vec<_>>()
            };
            match &n.kind {
                NodeKind::StaticBody2D {
                    shape,
                    collision_layer,
                    ..
                } if collision_layer & mask != 0 => {
                    if let Some(o) = shape_outline(shape) {
                        source.obstructions.push(place(o));
                    }
                    for &c in n.children() {
                        if let Some(NodeKind::CollisionPolygon2D(p)) = self.node(c).map(|c| &c.kind)
                            && !p.disabled
                        {
                            let tc = to_local * self.global_transform(c);
                            source.obstructions.push(
                                p.polygon()
                                    .iter()
                                    .map(|v| tc.transform_point2(*v))
                                    .collect(),
                            );
                        }
                    }
                }
                NodeKind::NavigationObstacle2D(o)
                    if o.affect_navigation_mesh && o.vertices.len() >= 3 =>
                {
                    let pts = place(o.vertices.clone());
                    if o.carve_navigation_mesh {
                        source.carves.push(pts);
                    } else {
                        source.obstructions.push(pts);
                    }
                }
                _ => {}
            }
            if recurse {
                stack.extend(n.children().iter().map(|&c| (c, true)));
            }
        }
        if let Some(r) = self.navigation_region_mut(region) {
            r.navigation_polygon.bake_with(&source);
        }
    }

    /// The position the agent's parent should move toward next (Godot's
    /// `get_next_path_position`). Finds a path when needed and advances along
    /// it, emitting the agent's signals.
    pub fn navigation_agent_next_path_position(&mut self, agent: NodeId) -> Vec2 {
        self.update_navigation_agent(agent);
        let origin = self.agent_origin(agent);
        match self.navigation_agent(agent) {
            Some(a) if !a.path.is_empty() => a.path[a.path_index.min(a.path.len() - 1)],
            _ => origin,
        }
    }

    /// True once the agent reached its target or the end of its path (Godot's
    /// `is_navigation_finished`).
    pub fn is_navigation_finished(&mut self, agent: NodeId) -> bool {
        self.update_navigation_agent(agent);
        self.navigation_agent(agent)
            .is_none_or(|a| !a.target_submitted || a.navigation_finished)
    }

    /// Distance from the agent's parent to its target.
    pub fn navigation_distance_to_target(&self, agent: NodeId) -> f32 {
        self.navigation_agent(agent).map_or(0.0, |a| {
            self.agent_origin(agent).distance(a.target_position)
        })
    }

    fn agent_origin(&self, agent: NodeId) -> Vec2 {
        let parent = self.node(agent).and_then(|n| n.parent).unwrap_or(agent);
        self.global_transform(parent).translation
    }

    /// Godot's `_update_navigation`.
    fn update_navigation_agent(&mut self, agent: NodeId) {
        let Some(a) = self.navigation_agent(agent) else {
            return;
        };
        if !a.target_submitted {
            return;
        }
        self.sync_navigation();
        let origin = self.agent_origin(agent);
        let map_version = self.navigation.version;
        let a = self.navigation_agent(agent).unwrap();
        let mut reload = a.path.is_empty() || a.path_map_version != map_version;
        if !reload && a.path_index > 0 && a.path_index < a.path.len() {
            let p = closest_on_segment(origin, a.path[a.path_index - 1], a.path[a.path_index]);
            reload = origin.distance(p) >= a.path_max_distance;
        }
        let mut signals: Vec<(&'static str, Vec<Variant>)> = Vec::new();
        if reload {
            let (target, mode, layers) = (
                a.target_position,
                a.path_postprocessing,
                a.navigation_layers,
            );
            let path = self.navigation.get_path(origin, target, mode, layers);
            let a = self.navigation_agent_mut(agent).unwrap();
            a.path = path;
            a.path_index = 0;
            a.path_map_version = map_version;
            a.navigation_finished = false;
            a.last_waypoint_reached = false;
            signals.push(("path_changed", vec![]));
        }
        let a = self.navigation_agent_mut(agent).unwrap();
        if !a.path.is_empty() && !a.navigation_finished {
            let within_target = origin.distance(a.target_position) < a.target_desired_distance;
            // Advance to the farthest waypoint in reach.
            if !a.last_waypoint_reached {
                while origin.distance(a.path[a.path_index]) < a.path_desired_distance {
                    signals.push((
                        "waypoint_reached",
                        vec![Variant::Vec2(a.path[a.path_index])],
                    ));
                    if a.path_index == a.path.len() - 1 {
                        a.last_waypoint_reached = true;
                        break;
                    }
                    a.path_index += 1;
                }
            }
            if within_target {
                if !a.target_reached {
                    a.target_reached = true;
                    signals.push(("target_reached", vec![]));
                }
                a.navigation_finished = true;
                signals.push(("navigation_finished", vec![]));
            } else if a.last_waypoint_reached && !a.is_target_reachable() {
                a.navigation_finished = true;
                signals.push(("navigation_finished", vec![]));
            }
        }
        for (name, args) in signals {
            self.emit_signal(agent, name, args);
        }
    }

    /// Per physics step after scripts: agents follow paths and avoidance
    /// computes safe velocities.
    pub(crate) fn update_navigation(&mut self, delta: f32) {
        let mut agents = Vec::new();
        let mut obstacles = Vec::new();
        let kinds = [Tag::NavigationAgent2D, Tag::NavigationObstacle2D];
        for &id in self.nodes_of(kinds).iter() {
            let Some(n) = self.node(id) else { continue };
            if !n.is_ready || n.queued_for_free {
                continue;
            }
            match &n.kind {
                NodeKind::NavigationAgent2D(_) => agents.push(id),
                NodeKind::NavigationObstacle2D(o) if o.avoidance_enabled && o.radius > 0.0 => {
                    obstacles.push(Body {
                        position: self.global_transform(id).translation,
                        velocity: o.velocity,
                        radius: o.radius,
                        layers: o.avoidance_layers,
                        priority: 1.0,
                        obstacle: true,
                    })
                }
                _ => {}
            }
        }
        if agents.is_empty() {
            return;
        }
        for &id in &agents {
            self.update_navigation_agent(id);
        }
        // Avoidance.
        let bodies: Vec<(NodeId, Body)> = agents
            .iter()
            .filter_map(|&id| {
                let a = self.navigation_agent(id)?;
                a.avoidance_enabled.then(|| {
                    (
                        id,
                        Body {
                            position: self.agent_origin(id),
                            velocity: a.rvo_velocity,
                            radius: a.radius,
                            layers: a.avoidance_layers,
                            priority: a.avoidance_priority.clamp(0.0, 1.0),
                            obstacle: false,
                        },
                    )
                })
            })
            .collect();
        let mut results = Vec::new();
        for (i, (id, me)) in bodies.iter().enumerate() {
            let a = self.navigation_agent(*id).unwrap();
            if !a.velocity_submitted {
                continue;
            }
            let mut near: Vec<(f32, Body)> = bodies
                .iter()
                .enumerate()
                .filter(|(j, (_, o))| *j != i && o.layers & a.avoidance_mask != 0)
                .map(|(_, (_, o))| (o.position.distance_squared(me.position), *o))
                .chain(
                    obstacles
                        .iter()
                        .filter(|o| o.layers & a.avoidance_mask != 0)
                        .map(|o| (o.position.distance_squared(me.position), *o)),
                )
                .filter(|(d, o)| d.sqrt() - o.radius <= a.neighbor_distance)
                .collect();
            near.sort_by(|x, y| x.0.total_cmp(&y.0));
            near.truncate(a.max_neighbors);
            let neighbors: Vec<Body> = near.into_iter().map(|(_, b)| b).collect();
            let v = orca(
                me,
                a.velocity,
                a.max_speed,
                a.time_horizon_agents,
                &neighbors,
                delta,
            );
            results.push((*id, v));
        }
        for (id, v) in results {
            if let Some(a) = self.navigation_agent_mut(id) {
                a.velocity_submitted = false;
                a.rvo_velocity = v;
                a.safe_velocity = v;
            }
            self.emit_signal(id, "velocity_computed", vec![Variant::Vec2(v)]);
        }
        for &id in &agents {
            if let Some(a) = self.navigation_agent_mut(id) {
                a.velocity_submitted = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bakes_holes_and_radius() {
        let mut n = NavigationPolygon::new().with_agent_radius(0.0);
        n.add_outline(vec![
            Vec2::ZERO,
            Vec2::new(100.0, 0.0),
            Vec2::new(100.0, 100.0),
            Vec2::new(0.0, 100.0),
        ]);
        n.bake();
        assert_eq!(n.polygons().len(), 1);
        n.add_outline(vec![
            Vec2::new(40.0, 40.0),
            Vec2::new(60.0, 40.0),
            Vec2::new(60.0, 60.0),
            Vec2::new(40.0, 60.0),
        ]);
        n.bake();
        assert!(n.polygons().len() >= 4);
        let area: f32 = (0..n.polygons().len())
            .map(|i| crate::signed_area2(&n.polygon_points(i)).abs() * 0.5)
            .sum();
        assert!((area - (10000.0 - 400.0)).abs() < 1.0, "{area}");
        // Every polygon is convex.
        for i in 0..n.polygons().len() {
            assert!(crate::is_convex(&n.polygon_points(i)));
        }
        // The radius keeps 10 px from walls and the hole.
        n.agent_radius = 10.0;
        n.bake();
        let area: f32 = (0..n.polygons().len())
            .map(|i| crate::signed_area2(&n.polygon_points(i)).abs() * 0.5)
            .sum();
        // 80x80 inside the walls, minus the hole grown by 10 with bevelled
        // corners (40x40 less four 10x10 half squares).
        assert!((area - (80.0 * 80.0 - 1400.0)).abs() < 1.0, "{area}");
    }

    #[test]
    fn funnel_hugs_corners() {
        // An L corridor: start bottom-left, end top-right, around (10, 10).
        let mut n = NavigationPolygon::new().with_agent_radius(0.0);
        n.add_outline(vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(30.0, 0.0),
            Vec2::new(30.0, 10.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(10.0, 30.0),
            Vec2::new(0.0, 30.0),
        ]);
        n.bake();
        let mut server = NavigationServer::default();
        let region = NavigationRegion::new(n);
        let id = SceneTree::new().root();
        server.sync(vec![(id, Affine2::IDENTITY, &region)]);
        let path = server.get_path(
            Vec2::new(5.0, 28.0),
            Vec2::new(28.0, 5.0),
            PathPostProcessing::CorridorFunnel,
            1,
        );
        assert_eq!(
            path,
            vec![
                Vec2::new(5.0, 28.0),
                Vec2::new(10.0, 10.0),
                Vec2::new(28.0, 5.0)
            ]
        );
        // Straight when the way is clear.
        let path = server.get_path(
            Vec2::new(2.0, 2.0),
            Vec2::new(28.0, 5.0),
            PathPostProcessing::CorridorFunnel,
            1,
        );
        assert_eq!(path.len(), 2);
    }

    #[test]
    fn orca_two_agents_head_on() {
        let a = Body {
            position: Vec2::new(-50.0, 0.0),
            velocity: Vec2::new(100.0, 0.0),
            radius: 10.0,
            layers: 1,
            priority: 1.0,
            obstacle: false,
        };
        let b = Body {
            position: Vec2::new(50.0, 0.0),
            velocity: Vec2::new(-100.0, 0.0),
            ..a
        };
        let v = orca(&a, Vec2::new(100.0, 0.0), 100.0, 1.0, &[b], 1.0 / 60.0);
        // Steers aside, within the speed limit.
        assert!(v.y.abs() > 1.0, "{v}");
        assert!(v.length() <= 100.0 + 1e-3);
    }
}
