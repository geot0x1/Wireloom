//! Orthogonal (Manhattan) wire routing.
//!
//! IMPORTANT: `chooseAnchor`, `autoBends`, `resnap` and `polyline` in
//! `crates/wl-render/viewer/viewer.js` implement exactly the same rules. Change both together.

use wl_core::geom::{Dir, Point};
use wl_core::ir::Anchor;

/// A wire end in absolute coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct End {
    pub pos: Point,
    pub dir: Dir,
    pub stub: f64,
}

impl End {
    pub fn at(node_pos: Point, a: &Anchor) -> End {
        End {
            pos: node_pos + a.pos,
            dir: a.dir,
            stub: a.stub,
        }
    }

    /// End of the straight stub run out of the pin.
    pub fn stub_point(&self) -> Point {
        let v = self.dir.vector();
        Point::new(self.pos.x + v.x * self.stub, self.pos.y + v.y * self.stub)
    }
}

/// Picks the anchor that points most directly at `toward`; the first one wins ties.
pub fn choose_anchor(node_pos: Point, anchors: &[Anchor], toward: Point) -> usize {
    let mut best = 0;
    let mut best_score = f64::NEG_INFINITY;
    for (i, a) in anchors.iter().enumerate() {
        let p = node_pos + a.pos;
        let v = a.dir.vector();
        let score = v.x * (toward.x - p.x) + v.y * (toward.y - p.y);
        if score > best_score {
            best = i;
            best_score = score;
        }
    }
    best
}

/// Shape of an automatic route; used to group wires into lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Shape {
    /// Opposite-facing horizontal exits: Z through a vertical channel.
    ZH,
    /// Opposite-facing vertical exits: Z through a horizontal channel.
    ZV,
    /// Same-facing horizontal exits: C around the outside.
    CH,
    /// Same-facing vertical exits.
    CV,
    /// One horizontal, one vertical exit: a single corner.
    L,
}

pub fn shape(a: &End, b: &End) -> Shape {
    match (a.dir.is_horizontal(), b.dir.is_horizontal()) {
        (true, true) if a.dir == b.dir => Shape::CH,
        (true, true) => Shape::ZH,
        (false, false) if a.dir == b.dir => Shape::CV,
        (false, false) => Shape::ZV,
        _ => Shape::L,
    }
}

/// Channel coordinate (x for horizontal shapes, y for vertical) before the lane offset.
pub fn channel(a: &End, b: &End) -> f64 {
    let (sa, sb) = (a.stub_point(), b.stub_point());
    match shape(a, b) {
        Shape::ZH => (sa.x + sb.x) / 2.0,
        Shape::ZV => (sa.y + sb.y) / 2.0,
        Shape::CH if a.dir == Dir::Right => sa.x.max(sb.x),
        Shape::CH => sa.x.min(sb.x),
        Shape::CV if a.dir == Dir::Down => sa.y.max(sb.y),
        Shape::CV => sa.y.min(sb.y),
        Shape::L => 0.0,
    }
}

/// Interior bend points of the automatic route between two ends.
pub fn auto_bends(a: &End, b: &End, lane: f64) -> Vec<Point> {
    let (sa, sb) = (a.stub_point(), b.stub_point());
    let c = channel(a, b);
    match shape(a, b) {
        Shape::ZH => vec![Point::new(c + lane, sa.y), Point::new(c + lane, sb.y)],
        Shape::CH => {
            let x = if a.dir == Dir::Right {
                c + lane.abs()
            } else {
                c - lane.abs()
            };
            vec![Point::new(x, sa.y), Point::new(x, sb.y)]
        }
        Shape::ZV => vec![Point::new(sa.x, c + lane), Point::new(sb.x, c + lane)],
        Shape::CV => {
            let y = if a.dir == Dir::Down {
                c + lane.abs()
            } else {
                c - lane.abs()
            };
            vec![Point::new(sa.x, y), Point::new(sb.x, y)]
        }
        Shape::L if a.dir.is_horizontal() => vec![Point::new(sb.x, sa.y)],
        Shape::L => vec![Point::new(sa.x, sb.y)],
    }
}

/// Re-attaches a hand-drawn route to (possibly moved) ends.
///
/// Segments alternate axis starting with `a`'s exit axis, so the route is only valid when the
/// last segment's axis matches `b`'s exit axis. Returns `None` when it does not; the caller
/// then falls back to an automatic route.
pub fn resnap(a: &End, b: &End, bends: &[Point]) -> Option<Vec<Point>> {
    let n = bends.len();
    if n == 0 {
        return None;
    }
    let first_h = a.dir.is_horizontal();
    let last_h = if n % 2 == 0 { first_h } else { !first_h };
    if last_h != b.dir.is_horizontal() {
        return None;
    }
    let (sa, sb) = (a.stub_point(), b.stub_point());
    let mut out = bends.to_vec();
    if first_h {
        out[0].y = sa.y;
    } else {
        out[0].x = sa.x;
    }
    if last_h {
        out[n - 1].y = sb.y;
    } else {
        out[n - 1].x = sb.x;
    }
    Some(out)
}

/// Full drawn polyline: anchor, stub, bends, stub, anchor, without duplicate or collinear points.
pub fn polyline(a: &End, b: &End, bends: &[Point]) -> Vec<Point> {
    let mut pts = Vec::with_capacity(bends.len() + 4);
    pts.push(a.pos);
    pts.push(a.stub_point());
    pts.extend_from_slice(bends);
    pts.push(b.stub_point());
    pts.push(b.pos);
    simplify(&pts)
}

fn simplify(pts: &[Point]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(pts.len());
    for &p in pts {
        if out.last().is_some_and(|q| same(*q, p)) {
            continue;
        }
        if out.len() >= 2 {
            let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
            let collinear =
                (near(a.x, b.x) && near(b.x, p.x)) || (near(a.y, b.y) && near(b.y, p.y));
            if collinear {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn same(a: Point, b: Point) -> bool {
    near(a.x, b.x) && near(a.y, b.y)
}

/// Bends of a wire that runs beside `primary` (a full simplified route), `gap` px away on the
/// left of its direction of travel when `side` is 1 and on the right when it is -1. Corners are
/// offset concentrically, so the two wires stay parallel through every bend. These are the
/// interior corners only: the ends are the second wire's own pins. viewer.js has the same
/// function (`pairBends`).
pub fn pair_bends(primary: &[Point], gap: f64, side: f64) -> Vec<Point> {
    let n = primary.len();
    if n < 3 {
        return Vec::new();
    }
    let by = gap * side;
    // Unit normal on the left of each segment's direction, for segment `k`.
    let normal = |k: usize| {
        let (a, b) = (primary[k], primary[k + 1]);
        let len = (b.x - a.x).abs() + (b.y - a.y).abs();
        if len == 0.0 {
            Point::new(0.0, 0.0)
        } else {
            Point::new((b.y - a.y) / len, -(b.x - a.x) / len)
        }
    };
    (1..n - 1)
        .map(|i| {
            let (before, after) = (normal(i - 1), normal(i));
            // The vertical one of the two segments decides x; the horizontal one decides y.
            let (v, h) = if near(primary[i - 1].x, primary[i].x) {
                (before, after)
            } else {
                (after, before)
            };
            Point::new(primary[i].x + v.x * by, primary[i].y + h.y * by)
        })
        .collect()
}

/// Which side of a wire's first segment a point lies on: 1 for the left of its direction of
/// travel (also when it is on the line), -1 for the right.
pub fn side_of(primary: &[Point], p: Point) -> f64 {
    let (a, b) = (primary[0], primary[1]);
    let len = (b.x - a.x).abs() + (b.y - a.y).abs();
    if len == 0.0 {
        return 1.0;
    }
    let (nx, ny) = ((b.y - a.y) / len, -(b.x - a.x) / len);
    if (p.x - a.x) * nx + (p.y - a.y) * ny >= -1e-9 {
        1.0
    } else {
        -1.0
    }
}

/// Midpoint of the longest segment, where the wire label goes.
pub fn label_point(pts: &[Point]) -> Option<(Point, bool)> {
    pts.windows(2)
        .map(|w| {
            (
                w[0],
                w[1],
                (w[1].x - w[0].x).abs() + (w[1].y - w[0].y).abs(),
            )
        })
        .fold(None, |best: Option<(Point, Point, f64)>, s| match best {
            Some(b) if b.2 >= s.2 => Some(b),
            _ => Some(s),
        })
        .map(|(p, q, _)| {
            (
                Point::new((p.x + q.x) / 2.0, (p.y + q.y) / 2.0),
                near(p.y, q.y),
            )
        })
}

/// Point at `frac` (0..1) of the route length, and whether its segment is horizontal.
pub fn point_at(pts: &[Point], frac: f64) -> Option<(Point, bool)> {
    let len = |w: &[Point]| (w[1].x - w[0].x).abs() + (w[1].y - w[0].y).abs();
    let mut left = pts.windows(2).map(len).sum::<f64>() * frac;
    let count = pts.len().checked_sub(1)?;
    for (i, w) in pts.windows(2).enumerate() {
        let l = len(w);
        if left <= l || i + 1 == count {
            let t = if l > 0.0 { (left / l).min(1.0) } else { 0.0 };
            let p = Point::new(
                w[0].x + (w[1].x - w[0].x) * t,
                w[0].y + (w[1].y - w[0].y) * t,
            );
            return Some((p, near(w[0].y, w[1].y)));
        }
        left -= l;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(x: f64, y: f64, dir: Dir) -> End {
        End {
            pos: Point::new(x, y),
            dir,
            stub: 12.0,
        }
    }

    fn is_orthogonal(pts: &[Point]) -> bool {
        pts.windows(2)
            .all(|w| near(w[0].x, w[1].x) || near(w[0].y, w[1].y))
    }

    #[test]
    fn z_route_uses_middle_channel_and_lane() {
        let (a, b) = (end(0.0, 0.0, Dir::Right), end(200.0, 100.0, Dir::Left));
        let bends = auto_bends(&a, &b, 8.0);
        assert_eq!(bends, [Point::new(108.0, 0.0), Point::new(108.0, 100.0)]);
        let pts = polyline(&a, &b, &bends);
        assert_eq!(
            pts.len(),
            4,
            "stubs are collinear with the first and last segment: {pts:?}"
        );
        assert!(is_orthogonal(&pts));
    }

    #[test]
    fn c_route_goes_around_the_outside() {
        let (a, b) = (end(100.0, 0.0, Dir::Right), end(50.0, 80.0, Dir::Right));
        let bends = auto_bends(&a, &b, -8.0);
        assert_eq!(bends[0].x, 120.0, "outside the furthest stub plus |lane|");
    }

    #[test]
    fn l_route_has_one_corner() {
        let (a, b) = (end(0.0, 0.0, Dir::Right), end(100.0, 100.0, Dir::Up));
        assert_eq!(auto_bends(&a, &b, 0.0), [Point::new(100.0, 0.0)]);
    }

    #[test]
    fn pair_bends_nest_around_every_corner() {
        // Right, down, right. On the left of travel the second wire is above the first run,
        // east of the downward run (the outside of the right turn), and above the last run.
        let route = [
            Point::new(0.0, 0.0),
            Point::new(100.0, 0.0),
            Point::new(100.0, 80.0),
            Point::new(200.0, 80.0),
        ];
        assert_eq!(
            pair_bends(&route, 8.0, 1.0),
            [Point::new(108.0, -8.0), Point::new(108.0, 72.0)]
        );
        assert_eq!(
            pair_bends(&route, 8.0, -1.0),
            [Point::new(92.0, 8.0), Point::new(92.0, 88.0)]
        );
        assert!(pair_bends(&route[..2], 8.0, 1.0).is_empty());
        assert_eq!(side_of(&route, Point::new(0.0, -16.0)), 1.0);
        assert_eq!(side_of(&route, Point::new(0.0, 16.0)), -1.0);
    }

    #[test]
    fn straight_wire_collapses_to_a_line() {
        let (a, b) = (end(0.0, 50.0, Dir::Right), end(200.0, 50.0, Dir::Left));
        let pts = polyline(&a, &b, &auto_bends(&a, &b, 0.0));
        assert_eq!(pts, [Point::new(0.0, 50.0), Point::new(200.0, 50.0)]);
    }

    #[test]
    fn resnap_follows_moved_ends_and_checks_parity() {
        let a = end(0.0, 0.0, Dir::Right);
        let b = end(300.0, 100.0, Dir::Left);
        let bends = [Point::new(150.0, 0.0), Point::new(150.0, 100.0)];
        assert_eq!(
            resnap(&a, &b, &bends).unwrap(),
            bends,
            "unchanged ends keep the route"
        );
        // Move b down by 40: the last bend follows, the user's channel x is kept.
        let b2 = end(300.0, 140.0, Dir::Left);
        let snapped = resnap(&a, &b2, &bends).unwrap();
        assert_eq!(snapped, [Point::new(150.0, 0.0), Point::new(150.0, 140.0)]);
        assert!(is_orthogonal(&polyline(&a, &b2, &snapped)));
        // b now exits upward: a 2-bend route cannot end vertically.
        let b3 = end(300.0, 140.0, Dir::Up);
        assert_eq!(resnap(&a, &b3, &bends), None);
    }

    #[test]
    fn chooses_anchor_facing_the_other_end() {
        let anchors = [
            Anchor {
                pos: Point::new(100.0, 10.0),
                dir: Dir::Right,
                stub: 12.0,
            },
            Anchor {
                pos: Point::new(0.0, 10.0),
                dir: Dir::Left,
                stub: 12.0,
            },
        ];
        assert_eq!(
            choose_anchor(Point::new(0.0, 0.0), &anchors, Point::new(500.0, 0.0)),
            0
        );
        assert_eq!(
            choose_anchor(Point::new(0.0, 0.0), &anchors, Point::new(-500.0, 0.0)),
            1
        );
    }
}
