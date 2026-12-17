//! Deterministic initial placement: connected components laid out in columns (docs/design.md §5.3).

use std::collections::{HashMap, VecDeque};

use wl_core::geom::{Dir, Point, Rect, TITLE_BLOCK};
use wl_core::ir::{Diagram, NodeIdx, NodeKind, PinRef, WireOrigin};

pub const MARGIN: f64 = 60.0;
const COLUMN_GAP: f64 = 220.0;
const ROW_GAP: f64 = 60.0;
const COMPONENT_GAP: f64 = 100.0;
/// Room above/below parts for their ID and label text.
const LABEL_ROOM: f64 = 18.0;

pub use wl_core::geom::snap;

/// One edge of the placement graph: from node `from` through pin `via` to node `to`.
#[derive(Clone, Copy)]
struct Edge {
    via: PinRef,
    to: NodeIdx,
}

/// Auto positions (top-left) for every non-splice node. Splices are positioned later by
/// [`splice_position`] because they depend on final member positions.
pub fn place_nodes(d: &Diagram) -> HashMap<NodeIdx, Point> {
    let mut pos = HashMap::new();
    for page in 0..=d.pages.len() {
        pos.extend(place_page(d, page));
    }
    pos
}

/// The automatic columns of one sheet.
fn place_page(d: &Diagram, page: usize) -> HashMap<NodeIdx, Point> {
    let n = d.nodes.len();
    // Explicit wires first, then net membership (each member links to every other member).
    let mut explicit: Vec<Vec<Edge>> = vec![Vec::new(); n];
    for w in d.wires.iter().filter(|w| w.origin == WireOrigin::Explicit) {
        let [a, b] = w.ends;
        // Free wire ends are placed afterwards, beside their pin.
        if a.node != b.node && !d.node(a.node).is_end() && !d.node(b.node).is_end() {
            explicit[a.node.0].push(Edge { via: a, to: b.node });
            explicit[b.node.0].push(Edge { via: b, to: a.node });
        }
    }
    let mut net_edges: Vec<Vec<Edge>> = vec![Vec::new(); n];
    for net in d.nets.iter().filter(|n| n.name.is_some()) {
        for &p in &net.pins {
            for &q in &net.pins {
                if p.node != q.node {
                    net_edges[p.node.0].push(Edge { via: p, to: q.node });
                }
            }
        }
    }
    let edges: Vec<Vec<Edge>> = (0..n)
        .map(|i| explicit[i].iter().chain(&net_edges[i]).copied().collect())
        .collect();
    let real: Vec<NodeIdx> = (0..n)
        .map(NodeIdx)
        .filter(|i| !d.node(*i).is_splice() && !d.node(*i).is_end())
        .filter(|i| d.node(*i).place.page == page)
        .collect();

    let mut col: HashMap<NodeIdx, i64> = HashMap::new();
    let mut order: Vec<NodeIdx> = Vec::new(); // discovery order
    let mut components: Vec<Vec<NodeIdx>> = Vec::new();
    for &start in &real {
        if col.contains_key(&start) {
            continue;
        }
        // Collect the component, then root it at the node with the most pins.
        let mut members = vec![start];
        let mut seen = std::collections::HashSet::from([start]);
        let mut i = 0;
        while i < members.len() {
            for e in &edges[members[i].0] {
                if seen.insert(e.to) {
                    members.push(e.to);
                }
            }
            i += 1;
        }
        members.sort();
        let root = *members
            .iter()
            .max_by(|a, b| {
                d.node(**a)
                    .pins
                    .len()
                    .cmp(&d.node(**b).pins.len())
                    .then(b.cmp(a))
            })
            .expect("component is never empty");

        // Breadth-first over explicit wires; only when that is exhausted, step over a net edge
        // (from the earliest-discovered node that has one) and continue.
        let mut comp = Vec::new();
        let mut queue = VecDeque::from([root]);
        col.insert(root, 0);
        let place = |u: NodeIdx, e: &Edge, col: &mut HashMap<NodeIdx, i64>| {
            let dir = d.pin(e.via).anchors.first().map_or(Dir::Right, |a| a.dir);
            let c = col[&u] + if dir == Dir::Left { -1 } else { 1 };
            col.insert(e.to, c);
        };
        loop {
            while let Some(u) = queue.pop_front() {
                comp.push(u);
                order.push(u);
                for e in &explicit[u.0] {
                    if !col.contains_key(&e.to) {
                        place(u, e, &mut col);
                        queue.push_back(e.to);
                    }
                }
            }
            let next = comp.iter().find_map(|u| {
                net_edges[u.0]
                    .iter()
                    .find(|e| !col.contains_key(&e.to))
                    .map(|e| (*u, *e))
            });
            match next {
                Some((u, e)) => {
                    place(u, &e, &mut col);
                    queue.push_back(e.to);
                }
                None => break,
            }
        }
        components.push(comp);
    }

    let mut pos = HashMap::new();
    let mut top = d.page_top(page) + MARGIN;
    for comp in components {
        let min_col = comp.iter().map(|i| col[i]).min().unwrap_or(0);
        let max_col = comp.iter().map(|i| col[i]).max().unwrap_or(0);
        let columns: Vec<Vec<NodeIdx>> = (min_col..=max_col)
            .map(|c| {
                let mut v: Vec<NodeIdx> = comp.iter().copied().filter(|i| col[i] == c).collect();
                v.sort_by_key(|i| order.iter().position(|o| o == i));
                v
            })
            .collect();
        let outer_h = |i: &NodeIdx| d.node(*i).size.h + 2.0 * LABEL_ROOM;
        let col_height = |c: &Vec<NodeIdx>| {
            c.iter().map(outer_h).sum::<f64>() + ROW_GAP * (c.len().saturating_sub(1)) as f64
        };
        let comp_h = columns.iter().map(col_height).fold(0.0, f64::max);
        let mut x = MARGIN;
        for c in &columns {
            let width = c.iter().map(|i| d.node(*i).size.w).fold(0.0, f64::max);
            let mut y = top + (comp_h - col_height(c)) / 2.0;
            for i in c {
                let node = d.node(*i);
                let nx = x + (width - node.size.w) / 2.0;
                pos.insert(*i, Point::new(snap(nx), snap(y + LABEL_ROOM)));
                y += outer_h(i) + ROW_GAP;
            }
            x += width + COLUMN_GAP;
        }
        top += comp_h + COMPONENT_GAP;
    }
    pos
}

/// Straight run between a pin and the free end hanging on it.
const END_GAP: f64 = 48.0;
/// Longer beside a cable, to leave room for the core number and the colour name.
const CORE_END_GAP: f64 = 112.0;

/// Auto position of the free wire end `end`: straight out of its pin, moved further along the
/// wire while it overlaps another node.
pub fn end_position(d: &Diagram, end: NodeIdx, pos: &HashMap<NodeIdx, Point>) -> Point {
    let partner = d.wires.iter().find_map(|w| {
        let [a, b] = w.ends;
        match (a.node == end, b.node == end) {
            (true, _) => Some(b),
            (_, true) => Some(a),
            _ => None,
        }
    });
    let found = partner.and_then(|p| {
        let anchors = &d.pin(p).anchors;
        let mut anchor = *anchors.first()?;
        if anchors.len() > 1 {
            anchor = anchors[free_side(d, p, pos)];
        }
        if d.node(p.node).is_splice() {
            anchor.dir = away_from_splice(d, p.node, pos);
        }
        Some((*pos.get(&p.node)?, anchor))
    });
    let Some((at, anchor)) = found else {
        return Point::new(MARGIN, MARGIN);
    };
    let size = d.node(end).size;
    let v = anchor.dir.vector();
    let beside_cable =
        partner.is_some_and(|p| matches!(d.node(p.node).kind, NodeKind::Cable { .. }));
    let gap = if beside_cable { CORE_END_GAP } else { END_GAP };
    let reach = anchor.stub + gap;
    let tip = at + anchor.pos + Point::new(v.x * reach, v.y * reach);
    // The end's anchor facing the pin goes on `tip`.
    let mut p = match anchor.dir {
        Dir::Right => Point::new(tip.x, tip.y - size.h / 2.0),
        Dir::Left => Point::new(tip.x - size.w, tip.y - size.h / 2.0),
        Dir::Down => Point::new(tip.x - size.w / 2.0, tip.y),
        Dir::Up => Point::new(tip.x - size.w / 2.0, tip.y - size.h),
    };
    let taken: Vec<Rect> = pos
        .iter()
        .filter(|(i, _)| {
            let n = d.node(**i);
            !n.is_splice() && !matches!(&n.kind, NodeKind::Part(part) if part.back)
        })
        .map(|(i, p)| {
            let s = d.node(*i).size;
            Rect {
                x: p.x,
                y: p.y,
                w: s.w,
                h: s.h,
            }
        })
        .collect();
    for _ in 0..50 {
        let me = Rect {
            x: p.x,
            y: p.y,
            w: size.w,
            h: size.h,
        };
        if !taken.iter().any(|r| r.intersects(&me)) {
            break;
        }
        p = p + Point::new(v.x * 24.0, v.y * 24.0);
    }
    p
}

/// Barycentre of a splice's members, snapped to the grid (top-left of the splice node, whose
/// centre is then on the grid too).
pub fn splice_position(d: &Diagram, splice: NodeIdx, pos: &HashMap<NodeIdx, Point>) -> Point {
    let members: Vec<Point> = d
        .wires
        .iter()
        .filter(|w| w.origin != WireOrigin::NetTrunk)
        .filter(|w| w.ends[1].node == splice || w.ends[0].node == splice)
        .map(|w| {
            if w.ends[0].node == splice {
                w.ends[1]
            } else {
                w.ends[0]
            }
        })
        .filter_map(|p| {
            let at = pos.get(&p.node)?;
            let a = d.pin(p).anchors.first()?;
            Some(*at + a.pos)
        })
        .collect();
    if members.is_empty() {
        return Point::new(MARGIN, MARGIN);
    }
    let n = members.len() as f64;
    let cx = members.iter().map(|p| p.x).sum::<f64>() / n;
    let cy = members.iter().map(|p| p.y).sum::<f64>() / n;
    let half = wl_core::geom::SPLICE / 2.0;
    Point::new(snap(cx) - half, snap(cy) - half)
}

/// Auto positions for the splices of a rail (a net with several), lined up so that the trunks
/// run straight: horizontal when the members are spread further across than down.
pub fn rail_positions(
    d: &Diagram,
    splices: &[NodeIdx],
    pos: &HashMap<NodeIdx, Point>,
) -> Vec<Point> {
    // Where each splice's members leave their pins.
    let members: Vec<Vec<Point>> = splices
        .iter()
        .map(|&s| {
            d.wires
                .iter()
                .filter(|w| w.origin == WireOrigin::NetLeg && w.ends[1].node == s)
                .filter_map(|w| {
                    let p = w.ends[0];
                    let a = d.pin(p).anchors.first()?;
                    let v = a.dir.vector();
                    Some(*pos.get(&p.node)? + a.pos + Point::new(v.x * a.stub, v.y * a.stub))
                })
                .collect()
        })
        .collect();
    let all: Vec<Point> = members.iter().flatten().copied().collect();
    if all.is_empty() {
        return vec![Point::new(MARGIN, MARGIN); splices.len()];
    }
    let mean = |v: &[Point]| {
        let n = v.len() as f64;
        Point::new(
            v.iter().map(|p| p.x).sum::<f64>() / n,
            v.iter().map(|p| p.y).sum::<f64>() / n,
        )
    };
    let spread = |f: fn(&Point) -> f64| {
        let (lo, hi) = all
            .iter()
            .map(f)
            .fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        hi - lo
    };
    let across = spread(|p| p.x) >= spread(|p| p.y);
    let step = if across {
        Point::new(48.0, 0.0)
    } else {
        Point::new(0.0, 48.0)
    };
    let mut at: Vec<Option<Point>> = members
        .iter()
        .map(|m| (!m.is_empty()).then(|| mean(m)))
        .collect();
    // A splice with only free ends continues the rail from its neighbour.
    for i in 1..at.len() {
        if at[i].is_none() {
            at[i] = at[i - 1].map(|p| p + step);
        }
    }
    for i in (0..at.len() - 1).rev() {
        if at[i].is_none() {
            at[i] = at[i + 1].map(|p| Point::new(p.x - step.x, p.y - step.y));
        }
    }
    let line = mean(&all);
    let half = wl_core::geom::SPLICE / 2.0;
    at.into_iter()
        .map(|p| {
            let p = p.unwrap_or(line);
            let (x, y) = if across { (p.x, line.y) } else { (line.x, p.y) };
            Point::new(snap(x) - half, snap(y) - half)
        })
        .collect()
}

/// The anchor of a pin with several that faces away from whatever else is wired to it.
fn free_side(d: &Diagram, pin: PinRef, pos: &HashMap<NodeIdx, Point>) -> usize {
    let anchors = &d.pin(pin).anchors;
    let used = d.wires.iter().find_map(|w| {
        let [a, b] = w.ends;
        let other = if a == pin {
            b
        } else if b == pin {
            a
        } else {
            return None;
        };
        let node = d.node(other.node);
        (!node.is_end()).then(|| (pos.get(&other.node).copied(), node.size))
    });
    let (Some(at), Some((Some(other), size))) = (pos.get(&pin.node), used) else {
        return 0;
    };
    let toward = other + Point::new(size.w / 2.0, size.h / 2.0);
    let taken = crate::route::choose_anchor(*at, anchors, toward);
    (0..anchors.len()).find(|&i| i != taken).unwrap_or(0)
}

/// Which way a free end leaves a splice: away from whatever else the splice connects.
fn away_from_splice(d: &Diagram, splice: NodeIdx, pos: &HashMap<NodeIdx, Point>) -> Dir {
    let (mut dx, mut dy) = (0.0, 0.0);
    for w in &d.wires {
        let [a, b] = w.ends;
        let other = match (a.node == splice, b.node == splice) {
            (true, _) => b,
            (_, true) => a,
            _ => continue,
        };
        if d.node(other.node).is_end() {
            continue;
        }
        let (Some(from), Some(to), Some(anchor)) = (
            pos.get(&splice),
            pos.get(&other.node),
            d.pin(other).anchors.first(),
        ) else {
            continue;
        };
        dx += from.x - (to.x + anchor.pos.x);
        dy += from.y - (to.y + anchor.pos.y);
    }
    match (f64::abs(dx) >= f64::abs(dy), dx < 0.0, dy < 0.0) {
        (true, true, _) => Dir::Left,
        (true, false, _) => Dir::Right,
        (false, _, true) => Dir::Up,
        (false, _, false) => Dir::Down,
    }
}

/// Bounding box of placed nodes (including label room).
pub fn content_bounds(d: &Diagram, pos: &HashMap<NodeIdx, Point>) -> Rect {
    let mut r: Option<Rect> = None;
    for (i, p) in pos {
        let s = d.node(*i).size;
        let b = Rect {
            x: p.x,
            y: p.y - LABEL_ROOM,
            w: s.w,
            h: s.h + 2.0 * LABEL_ROOM,
        };
        r = Some(match r {
            None => b,
            Some(a) => {
                let x0 = a.x.min(b.x);
                let y0 = a.y.min(b.y);
                Rect {
                    x: x0,
                    y: y0,
                    w: (a.x + a.w).max(b.x + b.w) - x0,
                    h: (a.y + a.h).max(b.y + b.h) - y0,
                }
            }
        });
    }
    r.unwrap_or(Rect {
        x: MARGIN,
        y: MARGIN,
        w: 0.0,
        h: 0.0,
    })
}

/// Auto positions for notes: a row under the content of their sheet.
pub fn place_notes(d: &Diagram, pos: &HashMap<NodeIdx, Point>) -> Vec<Point> {
    let mut rows: Vec<(f64, f64)> = (0..=d.pages.len())
        .map(|page| {
            let on_page: HashMap<NodeIdx, Point> = pos
                .iter()
                .filter(|(i, _)| d.node(**i).place.page == page)
                .map(|(i, p)| (*i, *p))
                .collect();
            let bottom = if on_page.is_empty() {
                d.page_top(page) + MARGIN
            } else {
                let content = content_bounds(d, &on_page);
                content.y + content.h
            };
            (MARGIN, snap(bottom + 60.0))
        })
        .collect();
    d.notes
        .iter()
        .map(|n| {
            let (x, y) = &mut rows[n.place.page];
            let p = Point::new(snap(*x), *y);
            *x += n.size.w + 30.0;
            p
        })
        .collect()
}

/// Bottom-right corner of the sheet, inside the frame.
pub fn place_title_block(d: &Diagram) -> Point {
    let sheet = d.sheet.size_px();
    Point::new(
        snap(sheet.w - 20.0 - TITLE_BLOCK.w),
        snap(sheet.h - 20.0 - TITLE_BLOCK.h),
    )
}

/// Rectangle a node occupies, with room for labels.
pub fn node_rect(d: &Diagram, i: NodeIdx, p: Point) -> Rect {
    let s = d.node(i).size;
    Rect {
        x: p.x,
        y: p.y - LABEL_ROOM,
        w: s.w,
        h: s.h + 2.0 * LABEL_ROOM,
    }
}
