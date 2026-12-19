//! Top-side geometry from modern KiCad PCB files. Coordinates are millimetres.
use sexp::{Atom, Sexp};
use std::collections::BTreeMap;

fn list(s: &Sexp) -> &[Sexp] {
    if let Sexp::List(l) = s { l } else { &[] }
}
fn value(l: &[Sexp], i: usize) -> String {
    match l.get(i) {
        Some(Sexp::Atom(Atom::S(s))) => s.clone(),
        Some(Sexp::Atom(a)) => Sexp::Atom(a.clone()).to_string(),
        _ => String::new(),
    }
}
fn key(l: &[Sexp]) -> &str {
    match l.first() {
        Some(Sexp::Atom(Atom::S(s))) => s,
        _ => "",
    }
}
fn children<'a>(l: &'a [Sexp], name: &'a str) -> impl Iterator<Item = &'a [Sexp]> {
    l.iter().map(list).filter(move |s| key(s) == name)
}
fn field<'a>(l: &'a [Sexp], name: &str) -> &'a [Sexp] {
    l.iter()
        .map(list)
        .find(|s| key(s) == name)
        .unwrap_or_default()
}
fn num(l: &[Sexp], i: usize) -> f64 {
    match l.get(i) {
        Some(Sexp::Atom(Atom::I(x))) => *x as f64,
        Some(Sexp::Atom(Atom::F(x))) => *x,
        _ => 0.,
    }
}
#[derive(Debug, Clone, Copy, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}
fn point(l: &[Sexp]) -> Point {
    Point {
        x: num(l, 1),
        y: num(l, 2),
    }
}
impl Point {
    pub fn transform(self, origin: Self, degrees: f64) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        Self {
            x: origin.x + self.x * c - self.y * s,
            y: origin.y + self.x * s + self.y * c,
        }
    }
}
#[derive(Debug)]
pub struct Pad {
    pub number: String,
    pub net: String,
    pub at: Point,
    pub size: Point,
    pub angle: f64,
}
#[derive(Debug)]
pub struct Footprint {
    pub reference: String,
    pub name: String,
    pub at: Point,
    pub angle: f64,
    pub pads: Vec<Pad>,
    pub courtyard: Option<(Point, Point)>,
}
impl Footprint {
    pub fn connector(&self) -> bool {
        let prefix = self
            .reference
            .trim_end_matches(|c: char| c.is_ascii_digit());
        matches!(prefix, "J" | "X" | "CN" | "P") && prefix != self.reference
    }
    pub fn pins(&self) -> impl Iterator<Item = &Pad> {
        self.pads.iter().filter(|p| !p.number.is_empty())
    }
}
#[derive(Debug)]
pub struct Board {
    pub origin: Point,
    pub size: Point,
    pub footprints: Vec<Footprint>,
    pub tracks: Vec<(Point, Point, f64)>,
    pub edges: Vec<(Point, Point)>,
    pub silk: Vec<(Point, f64, String)>,
}
fn bounds(points: impl Iterator<Item = Point>) -> Option<(Point, Point)> {
    let mut points = points;
    let first = points.next()?;
    Some(points.fold((first, first), |(a, b), p| {
        (
            Point {
                x: a.x.min(p.x),
                y: a.y.min(p.y),
            },
            Point {
                x: b.x.max(p.x),
                y: b.y.max(p.y),
            },
        )
    }))
}
fn footprint(l: &[Sexp], nets: &BTreeMap<String, String>) -> Footprint {
    let reference = children(l, "property")
        .find(|p| value(p, 1) == "Reference")
        .or_else(|| children(l, "fp_text").find(|p| value(p, 1) == "reference"))
        .map(|p| value(p, 2))
        .unwrap_or_default();
    let at = field(l, "at");
    let pads = children(l, "pad")
        .map(|p| {
            let net = field(p, "net");
            let id = value(net, 1);
            let name = if net.len() > 2 {
                value(net, 2)
            } else {
                nets.get(&id).cloned().unwrap_or(id)
            };
            let loc = field(p, "at");
            Pad {
                number: value(p, 1),
                net: name,
                at: point(loc),
                size: point(field(p, "size")),
                angle: -num(loc, 3),
            }
        })
        .collect();
    let courtyard = bounds(
        l.iter()
            .map(list)
            .filter(|p| {
                matches!(key(p), "fp_line" | "fp_rect") && value(field(p, "layer"), 1) == "F.CrtYd"
            })
            .flat_map(|p| [point(field(p, "start")), point(field(p, "end"))]),
    );
    Footprint {
        reference,
        name: value(l, 1),
        at: point(at),
        angle: -num(at, 3),
        pads,
        courtyard,
    }
}
/// Tessellate a three-point KiCad arc. Include the cardinal extrema so board
/// bounds do not depend on sampling density or the choice of midpoint.
fn arc(
    edges: &mut Vec<(Point, Point)>,
    start: Point,
    mid: Point,
    end: Point,
) -> Result<(), String> {
    use std::f64::consts::{FRAC_PI_2, TAU};
    let (u, v) = (mid.x - start.x, mid.y - start.y);
    let (x, y) = (end.x - start.x, end.y - start.y);
    let det = 2. * (u * y - v * x);
    if det.abs() < 1e-12 {
        return Err("degenerate arc on Edge.Cuts".into());
    }
    let a = u * u + v * v;
    let b = x * x + y * y;
    let cx = start.x + (a * y - b * v) / det;
    let cy = start.y + (b * u - a * x) / det;
    let radius = (start.x - cx).hypot(start.y - cy);
    let angle = |p: Point| (p.y - cy).atan2(p.x - cx);
    let first = angle(start);
    let direction = det.signum();
    let distance = |theta: f64| ((theta - first) * direction).rem_euclid(TAU);
    let sweep = distance(angle(end));
    // Bound the deviation from the circle to 0.01 mm for ordinary PCB radii.
    let step = (2. * (1. - 0.01 / radius).clamp(-1., 1.).acos()).min(0.15);
    let count = ((sweep / step).ceil() as usize).clamp(1, 16384);
    let mut offsets: Vec<_> = (1..count)
        .map(|i| sweep * i as f64 / count as f64)
        .collect();
    offsets.extend(
        (0..4)
            .map(|i| distance(i as f64 * FRAC_PI_2))
            .filter(|&t| t > 0. && t < sweep),
    );
    offsets.sort_by(f64::total_cmp);
    let mut previous = start;
    for t in offsets {
        let (sin, cos) = (first + direction * t).sin_cos();
        let next = Point {
            x: cx + radius * cos,
            y: cy + radius * sin,
        };
        edges.push((previous, next));
        previous = next;
    }
    edges.push((previous, end));
    Ok(())
}

pub fn parse(text: &str) -> Result<Board, String> {
    let tree = sexp::parse(text).map_err(|e| format!("KiCad: {e}"))?;
    let root = list(&tree);
    if key(root) != "kicad_pcb" {
        return Err("expected a kicad_pcb file".into());
    }
    let nets = children(root, "net")
        .map(|n| (value(n, 1), value(n, 2)))
        .collect();
    let mut edges = Vec::new();
    let mut tracks = Vec::new();
    let mut silk = Vec::new();
    let mut footprints = Vec::new();
    for l in root.iter().map(list) {
        let layer = value(field(l, "layer"), 1);
        match (key(l), layer.as_str()) {
            ("footprint", "F.Cu") => footprints.push(footprint(l, &nets)),
            ("segment", "F.Cu") => tracks.push((
                point(field(l, "start")),
                point(field(l, "end")),
                num(field(l, "width"), 1),
            )),
            ("gr_text", "F.SilkS") => {
                let at = field(l, "at");
                silk.push((point(at), -num(at, 3), value(l, 1)))
            }
            ("gr_line" | "gr_arc" | "gr_rect", "Edge.Cuts") => {
                let a = point(field(l, "start"));
                let b = point(field(l, "end"));
                if key(l) == "gr_rect" {
                    let c = Point { x: a.x, y: b.y };
                    let d = Point { x: b.x, y: a.y };
                    edges.extend([(a, c), (c, b), (b, d), (d, a)])
                } else if key(l) == "gr_arc" {
                    let mid = point(field(l, "mid"));
                    arc(&mut edges, a, mid, b)?
                } else {
                    edges.push((a, b))
                }
            }
            ("gr_poly", "Edge.Cuts") => {
                let pts: Vec<_> = children(field(l, "pts"), "xy").map(point).collect();
                for pair in pts.windows(2) {
                    edges.push((pair[0], pair[1]))
                }
                if let (Some(a), Some(b)) = (pts.last(), pts.first()) {
                    edges.push((*a, *b))
                }
            }
            _ => {}
        }
    }
    let (origin, end) = bounds(edges.iter().flat_map(|&(a, b)| [a, b]))
        .ok_or("missing line, arc, polygon or rectangle on Edge.Cuts")?;
    let size = Point {
        x: end.x - origin.x,
        y: end.y - origin.y,
    };
    if !(0.1..=5000.).contains(&size.x) || !(0.1..=5000.).contains(&size.y) {
        return Err("invalid or unsupported board size".into());
    }
    footprints.sort_by_key(|p| (p.reference.len(), p.reference.clone()));
    Ok(Board {
        origin,
        size,
        footprints,
        tracks,
        edges,
        silk,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arc_extrema_in_both_directions() {
        for (start, end) in [("0 10", "20 10"), ("20 10", "0 10")] {
            let b = parse(&format!(
                r#"(kicad_pcb (gr_arc (start {start}) (mid 4 2) (end {end}) (layer "Edge.Cuts")))"#
            ))
            .unwrap();
            assert!(b.origin.y.abs() < 1e-8);
            assert!(b.edges.len() > 10);
            assert!((b.size.y - 10.).abs() < 1e-8);
        }
    }
}
