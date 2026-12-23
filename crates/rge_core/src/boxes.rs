//! Boxes that tell what may be near, so that not everything has to be compared
//! with everything.

use crate::Vec2;

/// A box. It may be larger than what is in it, never smaller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bounds {
    pub min: Vec2,
    pub max: Vec2,
}

/// Farther out, the exact tests may take anything for a hit: they multiply up to
/// four lengths, which get too large for an `f32`, and endless is not more than
/// endless.
const FARTHEST: f32 = 1e8;

impl Bounds {
    /// For what has no sensible box: numbers that are too large or not numbers.
    pub const EVERYWHERE: Bounds = Bounds {
        min: Vec2::NEG_INFINITY,
        max: Vec2::INFINITY,
    };

    pub fn new(min: Vec2, max: Vec2) -> Self {
        // Not with a NaN either.
        let is_sensible = |v: Vec2| v.abs().cmple(Vec2::splat(FARTHEST)).all();
        match is_sensible(min) && is_sensible(max) {
            true => Self { min, max },
            false => Self::EVERYWHERE,
        }
    }

    pub fn around(points: &[Vec2]) -> Self {
        let (mut min, mut max) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
        for &p in points {
            // `min` and `max` would drop a NaN.
            if !p.is_finite() {
                return Self::EVERYWHERE;
            }
            (min, max) = (min.min(p), max.max(p));
        }
        Self::new(min, max)
    }

    /// Whether the boxes surely do not touch. Never true with a NaN in it.
    #[inline]
    pub fn is_apart(&self, other: &Bounds) -> bool {
        (self.min.x > other.max.x)
            | (other.min.x > self.max.x)
            | (self.min.y > other.max.y)
            | (other.min.y > self.max.y)
    }

    /// Whether `other` is inside. Never true with a NaN in it.
    pub fn contains(&self, other: &Bounds) -> bool {
        self.min.cmple(other.min).all() && self.max.cmpge(other.max).all()
    }

    pub fn union(&self, other: &Bounds) -> Self {
        Self::new(self.min.min(other.min), self.max.max(other.max))
    }

    pub fn grow(&self, by: f32) -> Self {
        Self::new(self.min - by, self.max + by)
    }

    pub fn longer_side(&self) -> f32 {
        (self.max - self.min).max_element()
    }

    pub fn center(&self) -> Vec2 {
        // Not the half of a sum, which may be endless.
        self.min * 0.5 + self.max * 0.5
    }

    /// How far off computed places around here may be. Numbers get coarser far
    /// from the origin: 4e-6 is 34 to 67 steps from one `f32` to the next.
    ///
    /// This, `Segment::SLACK` and what `WorldShape::reach` adds for polygons are
    /// not derived but tried. A search for the inputs that need the most took up
    /// to half of them for rays that pass the tip of a thin polygon, two fifths
    /// for rectangles that move toward one, and a third for circles. So tests
    /// that still pass with less do not show that less is enough.
    pub fn slack(&self) -> f32 {
        let farthest = self.min.abs().max(self.max.abs()).max_element();
        0.01 + 4e-6 * farthest
    }
}

/// How many boxes have one around them.
const BLOCK: usize = 8;

/// Boxes in blocks, with a box around each block, and so on up.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Blocks {
    /// The boxes themselves, the boxes around 8 of them, ...
    levels: Vec<Vec<Bounds>>,
}

impl Blocks {
    /// Neighbors in the list should be near each other (see [`rank`]).
    pub fn new(boxes: Vec<Bounds>) -> Self {
        let mut levels = vec![boxes];
        while let Some(last) = levels.last().filter(|l| l.len() > BLOCK) {
            let around = |block: &[Bounds]| {
                let (first, others) = block.split_first().expect("chunks are not empty");
                others.iter().fold(*first, |all, b| all.union(b))
            };
            let next = last.chunks(BLOCK).map(around).collect();
            levels.push(next);
        }
        Self { levels }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.levels.first().map_or(0, Vec::len)
    }

    /// Visits the boxes that `misses` does not leave out, in order. It must
    /// leave out nothing that touches a smaller box inside the one it is asked
    /// about. Returns how many boxes it was asked about.
    pub fn near(&self, misses: impl Fn(&Bounds) -> bool, mut visit: impl FnMut(usize)) -> usize {
        match self.levels.len() {
            0 => 0,
            n => self.walk(n - 1, 0, &misses, &mut visit),
        }
    }

    fn walk(
        &self,
        level: usize,
        block: usize,
        misses: &impl Fn(&Bounds) -> bool,
        visit: &mut impl FnMut(usize),
    ) -> usize {
        let from = block * BLOCK;
        let boxes = &self.levels[level][from..];
        let boxes = &boxes[..boxes.len().min(BLOCK)];
        let mut looked = boxes.len();
        for (i, b) in boxes.iter().enumerate() {
            if misses(b) {
                continue;
            }
            match level {
                0 => visit(from + i),
                _ => looked += self.walk(level - 1, from + i, misses, visit),
            }
        }
        looked
    }
}

/// An order of boxes that keeps neighbors together: strips from left to right,
/// each from top to bottom.
pub(crate) fn rank(boxes: &[Bounds]) -> Vec<u32> {
    let mut order: Vec<u32> = (0..boxes.len() as u32).collect();
    let sort = |ids: &mut [u32], along: fn(Vec2) -> f32| {
        let at = |i: &u32| along(boxes[*i as usize].center());
        ids.sort_unstable_by(|a, b| at(a).total_cmp(&at(b)).then(a.cmp(b)));
    };
    sort(&mut order, |c| c.x);
    let blocks = boxes.len().div_ceil(BLOCK);
    let strip = (blocks as f32).sqrt().ceil() as usize * BLOCK;
    for ids in order.chunks_mut(strip.max(1)) {
        sort(ids, |c| c.y);
    }
    order
}

/// A line from one point to another.
pub(crate) struct Segment {
    from: Vec2,
    dir: Vec2,
    length: f32,
    slack: f32,
    /// Around the line, with the slack.
    bounds: Bounds,
}

impl Segment {
    /// How far off a hit may be, for each unit of the way: tests of long lines
    /// against small shapes round that much.
    pub const SLACK: f32 = 2e-3;

    pub fn new(from: Vec2, to: Vec2) -> Self {
        let bounds = Bounds::around(&[from, to]);
        let dir = to - from;
        let length = dir.length();
        let slack = bounds.slack() + Self::SLACK * length;
        Self {
            from,
            dir,
            length,
            slack,
            bounds: bounds.grow(slack),
        }
    }

    /// Whether the line surely does not touch the box: it ends before, or all
    /// of the box is on one side of it. Never true with a NaN in it.
    pub fn misses(&self, b: &Bounds) -> bool {
        if self.bounds.is_apart(b) {
            return true;
        }
        let to_center = b.center() - self.from;
        let half = (b.max - b.min) * 0.5 + self.slack;
        let reach = self.dir.x.abs() * half.y + self.dir.y.abs() * half.x;
        let far = self.length + half.max_element() + to_center.length();
        // The second part is for the rounding here.
        self.dir.perp_dot(to_center).abs() > reach + 1e-6 * self.length * far
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32, size: f32) -> Bounds {
        Bounds::new(Vec2::new(x, y), Vec2::new(x + size, y + size))
    }

    /// Boxes all over the place, some of them large.
    fn many(n: usize) -> Vec<Bounds> {
        let number = |i: usize, k: usize| ((i * k) % 1009) as f32;
        (0..n)
            .map(|i| at(number(i, 37), number(i, 593), number(i, 7) % 13.0 + 1.0))
            .collect()
    }

    #[test]
    fn boxes_that_touch_are_not_apart() {
        let b = at(0.0, 0.0, 10.0);
        assert!(!b.is_apart(&at(10.0, 10.0, 1.0)));
        assert!(b.is_apart(&at(10.1, 0.0, 1.0)) && at(10.1, 0.0, 1.0).is_apart(&b));
        assert!(b.is_apart(&at(0.0, -2.0, 1.0)) && at(0.0, -2.0, 1.0).is_apart(&b));
        assert!(!b.is_apart(&Bounds::EVERYWHERE) && !Bounds::EVERYWHERE.is_apart(&b));
        assert!(!Bounds::EVERYWHERE.is_apart(&Bounds::EVERYWHERE));
    }

    #[test]
    fn numbers_that_are_not_finite_are_everywhere() {
        for odd in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let odd = Vec2::new(3.0, odd);
            for points in [[odd, Vec2::ZERO], [Vec2::ZERO, odd]] {
                assert_eq!(Bounds::around(&points), Bounds::EVERYWHERE);
                assert_eq!(Bounds::new(points[0], points[1]), Bounds::EVERYWHERE);
                assert!(!Segment::new(points[0], points[1]).misses(&at(9.0, 9.0, 1.0)));
            }
        }
        assert_eq!(Bounds::around(&[]), Bounds::EVERYWHERE);
        assert_eq!(at(0.0, 0.0, 1.0).grow(f32::MAX * 2.0), Bounds::EVERYWHERE);
        let nan = Bounds {
            min: Vec2::NAN,
            max: Vec2::NAN,
        };
        let b = at(0.0, 0.0, 1.0);
        assert!(!nan.is_apart(&b) && !b.is_apart(&nan));
        assert!(!nan.contains(&b) && !b.contains(&nan));
    }

    #[test]
    fn blocks_find_what_a_look_at_every_box_finds() {
        for n in [0, 1, 7, 8, 9, 64, 65, 600] {
            let mut boxes = many(n);
            if n > 8 {
                boxes[5] = Bounds::EVERYWHERE;
            }
            let order = rank(&boxes);
            let mut all = order.clone();
            all.sort_unstable();
            assert!(all.iter().copied().eq(0..n as u32));
            let boxes: Vec<Bounds> = order.iter().map(|&i| boxes[i as usize]).collect();
            let blocks = Blocks::new(boxes.clone());
            assert_eq!(blocks.len(), n);
            for area in many(50) {
                let mut found = Vec::new();
                let looked = blocks.near(|b| area.is_apart(b), |i| found.push(i));
                let expected = (0..n).filter(|&i| !area.is_apart(&boxes[i]));
                assert!(found.iter().copied().eq(expected));
                assert!(n < 600 || looked < 250, "looked at {looked} boxes");
            }
        }
    }

    #[test]
    fn a_line_misses_boxes_on_one_side() {
        let line = Segment::new(Vec2::ZERO, Vec2::new(100.0, 100.0));
        assert!(!line.misses(&at(40.0, 40.0, 5.0)));
        assert!(!line.misses(&at(100.0, 100.0, 5.0)));
        assert!(line.misses(&at(40.0, 60.0, 5.0)) && line.misses(&at(60.0, 40.0, 5.0)));
        assert!(line.misses(&at(110.0, 110.0, 5.0)) && line.misses(&at(-10.0, -10.0, 5.0)));
        // A point.
        let point = Segment::new(Vec2::ONE, Vec2::ONE);
        assert!(!point.misses(&at(0.0, 0.0, 2.0)) && point.misses(&at(2.0, 0.0, 2.0)));
    }
}
