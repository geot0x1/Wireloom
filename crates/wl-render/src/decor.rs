//! Geometry that follows other elements: frames around their members and the leader lines of
//! notes. viewer.js has the same `frameRects` and `leaderEnds`.

use wl_core::geom::{Point, Rect, text_width};
use wl_core::ir::{Diagram, Frame, Target};
use wl_layout::LayoutState;

/// Height a frame adds for its title.
const TITLE_ROOM: f64 = 20.0;

/// Room a frame's title needs above, below and across.
pub fn title_room(f: &Frame) -> (f64, f64, f64) {
    if f.title.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let width = text_width(&f.title, 12.0).ceil() + 16.0;
    if f.title_bottom {
        (0.0, TITLE_ROOM, width)
    } else {
        (TITLE_ROOM, 0.0, width)
    }
}

/// The box of every frame: its members plus the padding.
pub fn frame_rects(d: &Diagram, l: &LayoutState) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::with_capacity(d.frames.len());
    for f in &d.frames {
        let nodes = f.nodes.iter().map(|i| {
            let (p, s) = (l.nodes[i.0].pos, d.node(*i).size);
            Rect {
                x: p.x,
                y: p.y,
                w: s.w,
                h: s.h,
            }
        });
        let notes = f.notes.iter().map(|i| {
            let (p, s) = (l.notes[i.0].pos, d.notes[i.0].size);
            Rect {
                x: p.x,
                y: p.y,
                w: s.w,
                h: s.h,
            }
        });
        let inner = f.frames.iter().map(|&i| out[i]);
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for r in nodes.chain(notes).chain(inner) {
            x0 = x0.min(r.x);
            y0 = y0.min(r.y);
            x1 = x1.max(r.x + r.w);
            y1 = y1.max(r.y + r.h);
        }
        if x0 > x1 {
            (x0, y0, x1, y1) = (0.0, 0.0, 0.0, 0.0);
        }
        let (above, below, across) = title_room(f);
        let x = x0 - f.pad;
        let y = y0 - f.pad - above;
        out.push(Rect {
            x,
            y,
            w: (x1 + f.pad - x).max(across),
            h: y1 + f.pad + below - y,
        });
    }
    out
}

/// Where the line from the centre of `r` to `toward` leaves `r`.
fn edge_point(r: Rect, toward: Point) -> Point {
    let c = Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
    let (dx, dy) = (toward.x - c.x, toward.y - c.y);
    let reach = |half: f64, d: f64| if d == 0.0 { 1.0 } else { half / d.abs() };
    let t = reach(r.w / 2.0, dx).min(reach(r.h / 2.0, dy)).min(1.0);
    Point::new(c.x + dx * t, c.y + dy * t)
}

/// The notes with a leader line, and the line's two ends.
pub fn leader_ends(d: &Diagram, l: &LayoutState) -> Vec<(usize, [Point; 2])> {
    let frames = frame_rects(d, l);
    let mut out = Vec::new();
    for (i, (n, p)) in d.notes.iter().zip(&l.notes).enumerate() {
        let (Some(target), Some(_)) = (n.attach, n.leader) else {
            continue;
        };
        let from = Rect {
            x: p.pos.x,
            y: p.pos.y,
            w: n.size.w,
            h: n.size.h,
        };
        let to = match target {
            Target::Node(i) => {
                let (p, s) = (l.nodes[i.0].pos, d.node(i).size);
                Rect {
                    x: p.x,
                    y: p.y,
                    w: s.w,
                    h: s.h,
                }
            }
            Target::Frame(i) => frames[i],
        };
        let centre = |r: Rect| Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
        out.push((
            i,
            [edge_point(from, centre(to)), edge_point(to, centre(from))],
        ));
    }
    out
}

/// Radius of the bump where a wire hops over another.
pub const HOP_R: f64 = 4.0;

/// Where each wire hops over the wires it crosses (`wire_crossings hop`): for every segment of
/// every wire, the x of each crossing. Only a horizontal run hops, over the vertical runs of
/// wires in other nets on the same sheet. A crossing near a bend, a pin or another hop is left
/// plain. viewer.js has the same function (`wireHops`).
pub fn wire_hops(d: &Diagram, l: &LayoutState) -> Vec<Vec<Vec<f64>>> {
    use wl_core::ir::Corner;
    let page: Vec<usize> = d.wires.iter().map(|w| d.wire_page(w)).collect();
    d.wires
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let pts = &l.wires[i].points;
            let segments = pts.len().saturating_sub(1);
            let mut out = vec![Vec::new(); segments];
            let corner = match w.line.corner {
                Corner::Sharp => 0.0,
                Corner::Round => 8.0,
                // A curve has no straight run to hop on.
                Corner::Curve => return out,
            };
            for (k, run) in pts.windows(2).enumerate() {
                if (run[0].y - run[1].y).abs() > 1e-6 {
                    continue;
                }
                let (lo, hi) = (run[0].x.min(run[1].x), run[0].x.max(run[1].x));
                let m = HOP_R + 2.0;
                let (from, to) = (
                    lo + m + if k > 0 { corner } else { 0.0 },
                    hi - m - if k + 1 < segments { corner } else { 0.0 },
                );
                let mut xs: Vec<f64> = Vec::new();
                for (j, other) in d.wires.iter().enumerate() {
                    if j == i || other.net == w.net || page[j] != page[i] {
                        continue;
                    }
                    for q in l.wires[j].points.windows(2) {
                        if (q[0].x - q[1].x).abs() > 1e-6 {
                            continue;
                        }
                        let (y0, y1) = (q[0].y.min(q[1].y), q[0].y.max(q[1].y));
                        let x = q[0].x;
                        if x > from && x < to && run[0].y > y0 + 0.5 && run[0].y < y1 - 0.5 {
                            xs.push(x);
                        }
                    }
                }
                xs.sort_by(f64::total_cmp);
                let mut kept: Vec<f64> = Vec::new();
                for x in xs {
                    if kept.last().is_none_or(|p| x - p >= 2.0 * HOP_R + 2.0) {
                        kept.push(x);
                    }
                }
                out[k] = kept;
            }
            out
        })
        .collect()
}
