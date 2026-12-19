//! Layout: the `.layout.json` sidecar, initial placement, orthogonal routing and the merge of a
//! saved layout with a freshly compiled diagram (docs/design.md §5).

pub mod check;
pub mod file;
pub mod place;
pub mod route;
pub mod status;

use std::collections::{BTreeMap, HashMap, HashSet};

use wl_core::geom::{Point, Rect, TITLE_BLOCK, snap};
use wl_core::ir::{Diagram, ElemId, NodeIdx, WireIdx};

pub use check::{LAYOUT_LOSS, OVERRIDDEN, check_layout, deny_layout_loss};
pub use file::{LabelPos, LayoutFile, LayoutFileError, Pos, WireRoute};
use route::{End, Shape};
pub use status::{LayoutStatus, Orphan, layout_status};

/// Where a position or route came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Taken unchanged from the layout file.
    Saved,
    /// Taken from the layout file and re-attached to moved pins.
    Adjusted,
    /// Computed by the compiler.
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub pos: Point,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoutedWire {
    /// Index into each end pin's `anchors`.
    pub anchors: [usize; 2],
    /// Channel offset used by the automatic route (also used by the viewer when re-routing).
    pub lane: f64,
    /// Interior bends of a hand-drawn route; `None` for an automatic route.
    pub manual: Option<Vec<Point>>,
    /// Full drawn polyline in absolute coordinates.
    pub points: Vec<Point>,
    pub source: Source,
    /// Saved position of each label, in the order the wire writes them; `None` is automatic.
    pub labels: Vec<Option<LabelPos>>,
}

/// Fully resolved geometry for one diagram, indexed like the IR vectors.
#[derive(Debug, Clone)]
pub struct LayoutState {
    pub nodes: Vec<Placed>,
    pub wires: Vec<RoutedWire>,
    pub notes: Vec<Placed>,
    pub title_block: Placed,
}

impl LayoutState {
    pub fn node_pos(&self, i: NodeIdx) -> Point {
        self.nodes[i.0].pos
    }

    /// Absolute position and direction of the anchor a wire end uses.
    pub fn wire_end(&self, d: &Diagram, w: WireIdx, end: usize) -> End {
        let pin = d.wires[w.0].ends[end];
        let anchor = &d.pin(pin).anchors[self.wires[w.0].anchors[end]];
        End::at(self.node_pos(pin.node), anchor)
    }
}

/// What the merge did with a saved layout.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MergeReport {
    /// Elements that had no saved position or route.
    pub new: Vec<ElemId>,
    /// Hand-drawn routes that no longer fit their pins and were auto-routed.
    pub rerouted: Vec<ElemId>,
    /// Layout entries whose element no longer exists.
    pub stale: Vec<ElemId>,
}

/// A saved position, pulled onto the grid. Files saved before the grid was 4 px can be off it.
fn on_grid(p: &Pos) -> Point {
    Point::new(snap(p.x), snap(p.y))
}

/// A saved label position with the fraction kept inside the route.
fn clean_label(p: LabelPos) -> LabelPos {
    LabelPos {
        at: if p.at.is_finite() {
            p.at.clamp(0.0, 1.0)
        } else {
            0.5
        },
        flip: p.flip,
    }
}

/// Merges `saved` (if any) with automatic placement and routing.
pub fn resolve(d: &Diagram, saved: Option<&LayoutFile>) -> (LayoutState, MergeReport) {
    // The layout file counts from the corner of each element's sheet; here everything is on
    // one canvas.
    let mut migrated = saved.cloned().unwrap_or_default();
    migrated.migrate(d);
    let saved_file = &shift_pages(d, migrated, 1.0);
    let top = |i: NodeIdx| Point::new(0.0, d.page_top(d.node(i).place.page));
    let mut report = MergeReport::default();
    let auto = place::place_nodes(d);

    // ── group origins ──
    // A saved piece fixes its module's origin; otherwise the `at` on the `use` does.
    let group_top = |g: usize| {
        let node = d.nodes.iter().position(|n| n.place.group == Some(g));
        node.map_or(Point::default(), |i| top(NodeIdx(i)))
    };
    let mut origins: Vec<Option<Point>> = d
        .groups
        .iter()
        .enumerate()
        .map(|(g, group)| group.at.map(|at| group_top(g) + at))
        .collect();
    let mut fixed = vec![false; d.groups.len()];
    for node in &d.nodes {
        if let (Some(g), Some(local), Some(p)) = (
            node.place.group,
            node.place.at,
            saved_file.nodes.get(&node.id),
        ) {
            if !fixed[g] {
                origins[g] = Some(Point::new(snap(p.x) - local.x, snap(p.y) - local.y));
                fixed[g] = true;
            }
        }
    }

    // ── nodes ──
    let mut pos: HashMap<NodeIdx, Point> = HashMap::new();
    let mut sources: HashMap<NodeIdx, Source> = HashMap::new();
    let mut occupied: Vec<Rect> = Vec::new();
    for (i, node) in d.nodes.iter().enumerate() {
        if let Some(p) = saved_file.nodes.get(&node.id) {
            let i = NodeIdx(i);
            pos.insert(i, on_grid(p));
            sources.insert(i, Source::Saved);
            if !node.is_splice() {
                occupied.push(place::node_rect(d, i, pos[&i]));
            }
        }
    }
    // Pieces whose position the script gives.
    let mut scripted =
        |i: NodeIdx, p: Point, pos: &mut HashMap<NodeIdx, Point>, occupied: &mut Vec<Rect>| {
            occupied.push(place::node_rect(d, i, p));
            pos.insert(i, p);
            sources.insert(i, Source::Auto);
            if saved.is_some() {
                report.new.push(d.node(i).id.clone());
            }
        };
    for (i, node) in d.nodes.iter().enumerate() {
        let i = NodeIdx(i);
        let Some(at) = node.place.at else { continue };
        let origin = match node.place.group {
            Some(g) => origins[g],
            None => Some(top(i)),
        };
        if let (false, Some(origin)) = (pos.contains_key(&i), origin) {
            scripted(i, origin + at, &mut pos, &mut occupied);
        }
    }
    // Modules placed nowhere go below what is already there, one under the other.
    for (g, origin) in origins.iter_mut().enumerate() {
        if origin.is_some() {
            continue;
        }
        let sheet = group_top(g).y;
        let next = sheet + d.page_top(1);
        let bottom = occupied
            .iter()
            .filter(|r| r.y >= sheet - place::MARGIN && r.y < next)
            .map(|r| r.y + r.h)
            .fold(sheet, f64::max);
        let o = Point::new(place::MARGIN, place::snap(bottom + place::MARGIN));
        *origin = Some(o);
        for (i, node) in d.nodes.iter().enumerate() {
            let i = NodeIdx(i);
            if let (Some(at), true) = (node.place.at, node.place.group == Some(g)) {
                if !pos.contains_key(&i) {
                    scripted(i, o + at, &mut pos, &mut occupied);
                }
            }
        }
    }
    // Everything else is placed automatically.
    let avoid = saved.is_some() || !occupied.is_empty();
    for (i, node) in d.nodes.iter().enumerate() {
        let i = NodeIdx(i);
        if pos.contains_key(&i) || node.is_splice() || node.is_end() {
            continue;
        }
        let mut p = auto[&i];
        if saved.is_some() {
            report.new.push(node.id.clone());
        }
        // Push down until it overlaps nothing already placed.
        while avoid
            && occupied
                .iter()
                .any(|r| r.intersects(&place::node_rect(d, i, p).inflate(10.0)))
        {
            p.y += 20.0;
        }
        occupied.push(place::node_rect(d, i, p));
        pos.insert(i, p);
        sources.insert(i, Source::Auto);
    }
    // A rail's splices are lined up together; those not saved take their place on the line.
    for net in d.nets.iter().filter(|n| n.splices.len() > 1) {
        let line = place::rail_positions(d, &net.splices, &pos);
        for (&i, p) in net.splices.iter().zip(line) {
            if let std::collections::hash_map::Entry::Vacant(slot) = pos.entry(i) {
                if saved.is_some() {
                    report.new.push(d.node(i).id.clone());
                }
                slot.insert(p);
                sources.insert(i, Source::Auto);
            }
        }
    }
    for (i, node) in d.nodes.iter().enumerate() {
        let i = NodeIdx(i);
        if node.is_splice() && !pos.contains_key(&i) {
            if saved.is_some() {
                report.new.push(node.id.clone());
            }
            pos.insert(i, place::splice_position(d, i, &pos));
            sources.insert(i, Source::Auto);
        }
    }
    // Free ends go last: each hangs beside a pin that now has a position.
    for (i, node) in d.nodes.iter().enumerate() {
        let i = NodeIdx(i);
        if node.is_end() && !pos.contains_key(&i) {
            if saved.is_some() {
                report.new.push(node.id.clone());
            }
            let p = place::end_position(d, i, &pos);
            pos.insert(i, p);
            sources.insert(i, Source::Auto);
        }
    }
    let nodes: Vec<Placed> = (0..d.nodes.len())
        .map(|i| Placed {
            pos: pos[&NodeIdx(i)],
            source: sources[&NodeIdx(i)],
        })
        .collect();

    // ── notes & title block ──
    let real_pos: HashMap<NodeIdx, Point> = pos
        .iter()
        .filter(|(i, _)| !d.node(**i).is_splice())
        .map(|(i, p)| (*i, *p))
        .collect();
    let auto_notes = place::place_notes(d, &real_pos);
    let notes = d
        .notes
        .iter()
        .zip(auto_notes)
        .map(|(n, auto)| match saved_file.notes.get(&n.id) {
            Some(p) => Placed {
                pos: on_grid(p),
                source: Source::Saved,
            },
            None => {
                if saved.is_some() {
                    report.new.push(n.id.clone());
                }
                let written = n.place.at.map(|at| match n.place.group {
                    Some(g) => origins[g].unwrap_or_default() + at,
                    None => Point::new(0.0, d.page_top(n.place.page)) + at,
                });
                Placed {
                    pos: written.unwrap_or(auto),
                    source: Source::Auto,
                }
            }
        })
        .collect();
    let title_block = match saved_file.title_block {
        Some(p) => Placed {
            pos: on_grid(&p),
            source: Source::Saved,
        },
        None => Placed {
            pos: place::place_title_block(d),
            source: Source::Auto,
        },
    };

    // ── wires ──
    let center = |i: NodeIdx| {
        let s = d.node(i).size;
        pos[&i] + Point::new(s.w / 2.0, s.h / 2.0)
    };
    let saved_labels = |w: &wl_core::ir::Wire| -> Vec<Option<LabelPos>> {
        saved_file
            .label_pos
            .get(&w.id)
            .map(|l| l.iter().map(|p| p.map(clean_label)).collect())
            .unwrap_or_default()
    };
    let mut wires: Vec<RoutedWire> = Vec::with_capacity(d.wires.len());
    let mut ends: Vec<[End; 2]> = Vec::with_capacity(d.wires.len());
    for w in &d.wires {
        let [pa, pb] = w.ends;
        let mut ia = route::choose_anchor(pos[&pa.node], &d.pin(pa).anchors, center(pb.node));
        let mut ib = route::choose_anchor(pos[&pb.node], &d.pin(pb).anchors, center(pa.node));
        // A free end faces the pin it hangs on, not the centre of that pin's node.
        if d.node(pa.node).is_end() {
            let toward = pos[&pb.node] + d.pin(pb).anchors[ib].pos;
            ia = route::choose_anchor(pos[&pa.node], &d.pin(pa).anchors, toward);
        }
        if d.node(pb.node).is_end() {
            let toward = pos[&pa.node] + d.pin(pa).anchors[ia].pos;
            ib = route::choose_anchor(pos[&pb.node], &d.pin(pb).anchors, toward);
        }
        let ea = End::at(pos[&pa.node], &d.pin(pa).anchors[ia]);
        let eb = End::at(pos[&pb.node], &d.pin(pb).anchors[ib]);

        let mut manual = None;
        let mut source = Source::Auto;
        if w.follow.is_some() {
            // A paired wire has no route of its own; a hand-drawn one saved earlier is dropped.
            if saved_file.wires.contains_key(&w.id) {
                report.rerouted.push(w.id.clone());
            }
            ends.push([ea, eb]);
            wires.push(RoutedWire {
                anchors: [ia, ib],
                lane: 0.0,
                manual: None,
                points: Vec::new(),
                source,
                labels: saved_labels(w),
            });
            continue;
        }
        if let Some(r) = saved_file.wires.get(&w.id) {
            let expected = [d.pin_path(pa), d.pin_path(pb)];
            let bends: Vec<Point> = r
                .bends
                .iter()
                .map(|b| Point::new(snap(b[0]), snap(b[1])))
                .collect();
            match (r.ends == expected)
                .then(|| route::resnap(&ea, &eb, &bends))
                .flatten()
            {
                Some(snapped) => {
                    source = if snapped == bends {
                        Source::Saved
                    } else {
                        Source::Adjusted
                    };
                    manual = Some(snapped);
                }
                None => report.rerouted.push(w.id.clone()),
            }
        }
        if manual.is_none() && !w.via.is_empty() {
            let origin = w
                .group
                .and_then(|g| origins[g])
                .unwrap_or_else(|| top(w.ends[0].node));
            let bends: Vec<Point> = w.via.iter().map(|p| origin + *p).collect();
            manual = route::resnap(&ea, &eb, &bends);
            if manual.is_none() {
                report.rerouted.push(w.id.clone());
            }
        }
        ends.push([ea, eb]);
        wires.push(RoutedWire {
            anchors: [ia, ib],
            lane: 0.0,
            manual,
            points: Vec::new(),
            source,
            labels: saved_labels(w),
        });
    }
    assign_lanes(d, &ends, &mut wires);
    for (i, (w, [ea, eb])) in wires.iter_mut().zip(&ends).enumerate() {
        if d.wires[i].follow.is_some() {
            continue;
        }
        let bends = match &w.manual {
            Some(b) => b.clone(),
            None => route::auto_bends(ea, eb, w.lane),
        };
        w.points = route::polyline(ea, eb, &bends);
    }
    // Paired wires run beside the wire they follow, which now has its route.
    for (i, wire) in d.wires.iter().enumerate() {
        let Some(first) = wire.follow else { continue };
        let primary = &d.wires[first.0];
        let (pts, [ea, eb]) = (wires[first.0].points.clone(), ends[i]);
        // The second wire may be written from the far end.
        let reversed =
            wire.ends[0].node == primary.ends[1].node && wire.ends[0].node != primary.ends[0].node;
        let near_start = if reversed { eb.pos } else { ea.pos };
        let bends = route::pair_bends(&pts, wire.gap, route::side_of(&pts, near_start));
        let bends: Vec<Point> = if reversed {
            bends.into_iter().rev().collect()
        } else {
            bends
        };
        let bends =
            route::resnap(&ea, &eb, &bends).unwrap_or_else(|| route::auto_bends(&ea, &eb, 0.0));
        wires[i].points = route::polyline(&ea, &eb, &bends);
    }

    // ── stale entries ──
    let node_ids: HashSet<&ElemId> = d.nodes.iter().map(|n| &n.id).collect();
    let wire_ids: HashSet<&ElemId> = d.wires.iter().map(|w| &w.id).collect();
    let note_ids: HashSet<&ElemId> = d.notes.iter().map(|n| &n.id).collect();
    report.stale.extend(
        saved_file
            .nodes
            .keys()
            .filter(|k| !node_ids.contains(k))
            .cloned(),
    );
    report.stale.extend(
        saved_file
            .wires
            .keys()
            .filter(|k| !wire_ids.contains(k))
            .cloned(),
    );
    for k in saved_file
        .label_pos
        .keys()
        .filter(|k| !wire_ids.contains(k))
    {
        if !report.stale.contains(k) {
            report.stale.push(k.clone());
        }
    }
    report.stale.extend(
        saved_file
            .notes
            .keys()
            .filter(|k| !note_ids.contains(k))
            .cloned(),
    );

    (
        LayoutState {
            nodes,
            wires,
            notes,
            title_block,
        },
        report,
    )
}

/// A bus drawn on the sheet: a rail across its pins and a drop to each.
#[derive(Debug, Clone, PartialEq)]
pub struct BusGeom {
    /// The two ends of the rail.
    pub rail: [Point; 2],
    /// From each pin to the rail, in member order.
    pub drops: Vec<[Point; 2]>,
    /// Members strictly between the ends of the rail, where a dot joins drop and rail.
    pub joints: Vec<Point>,
    /// Baseline point of the label and its `text-anchor`.
    pub label: (Point, &'static str),
}

/// Geometry of bus `i`, from where its pins are.
pub fn bus_geometry(d: &Diagram, state: &LayoutState, i: usize) -> BusGeom {
    let bus = &d.buses[i];
    let v = bus.dir.vector();
    let pins: Vec<(Point, Point)> = bus
        .members
        .iter()
        .map(|m| {
            let a = d
                .pin(*m)
                .anchors
                .iter()
                .find(|a| a.dir == bus.dir)
                .unwrap_or(&d.pin(*m).anchors[0]);
            let e = End::at(state.node_pos(m.node), a);
            (e.pos, e.stub_point())
        })
        .collect();
    let horizontal_rail = !bus.dir.is_horizontal();
    let tips = pins
        .iter()
        .map(|(_, tip)| if horizontal_rail { tip.y } else { tip.x });
    let rail = if v.x + v.y < 0.0 {
        tips.fold(f64::INFINITY, f64::min)
    } else {
        tips.fold(f64::NEG_INFINITY, f64::max)
    };
    let along = |p: Point| if horizontal_rail { p.x } else { p.y };
    let (lo, hi) = pins
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), (p, _)| {
            (lo.min(along(*p)), hi.max(along(*p)))
        });
    let at = |a: f64, r: f64| {
        if horizontal_rail {
            Point::new(a, r)
        } else {
            Point::new(r, a)
        }
    };
    let drops = pins
        .iter()
        .map(|(p, _)| [*p, at(along(*p), rail)])
        .collect();
    let joints = pins
        .iter()
        .map(|(p, _)| along(*p))
        .filter(|a| *a > lo && *a < hi)
        .map(|a| at(a, rail))
        .collect();
    let label = match bus.dir {
        wl_core::geom::Dir::Up => (at(lo, rail - 5.0), "start"),
        wl_core::geom::Dir::Down => (at(lo, rail + 13.0), "start"),
        wl_core::geom::Dir::Left => (at(lo - 6.0, rail - 5.0), "end"),
        wl_core::geom::Dir::Right => (at(lo - 6.0, rail + 5.0), "start"),
    };
    BusGeom {
        rail: [at(lo, rail), at(hi, rail)],
        drops,
        joints,
        label,
    }
}

/// Spreads automatic routes that share a channel 8 px apart so parallel runs never overlap.
fn assign_lanes(d: &Diagram, ends: &[[End; 2]], wires: &mut [RoutedWire]) {
    const BUCKET: f64 = 40.0;
    const SPACING: f64 = 8.0;
    let mut groups: BTreeMap<(Shape, i64), Vec<usize>> = BTreeMap::new();
    for (i, w) in wires.iter().enumerate() {
        if w.manual.is_some() || d.wires[i].follow.is_some() {
            continue;
        }
        let [a, b] = &ends[i];
        let shape = route::shape(a, b);
        if shape == Shape::L {
            continue;
        }
        let key = (route::channel(a, b) / BUCKET).floor() as i64;
        groups.entry((shape, key)).or_default().push(i);
    }
    for ((shape, _), mut members) in groups {
        // Order by the first stub's position across the channel, then ID, for determinism.
        let across = |i: usize| {
            let [a, b] = &ends[i];
            match shape {
                Shape::ZH | Shape::CH => a.stub_point().y.min(b.stub_point().y),
                _ => a.stub_point().x.min(b.stub_point().x),
            }
        };
        members.sort_by(|x, y| {
            across(*x)
                .total_cmp(&across(*y))
                .then(d.wires[*x].id.cmp(&d.wires[*y].id))
        });
        let n = members.len() as f64;
        for (k, i) in members.into_iter().enumerate() {
            wires[i].lane = match shape {
                Shape::CH | Shape::CV => 12.0 + k as f64 * SPACING,
                _ => (k as f64 - (n - 1.0) / 2.0) * SPACING,
            };
        }
    }
}

/// The layout file that reproduces `state` exactly: every position, and hand-drawn routes only.
pub fn to_layout_file(d: &Diagram, state: &LayoutState) -> LayoutFile {
    shift_pages(d, canvas_layout(d, state), -1.0)
}

/// Moves every saved position by its sheet's offset, down with `sign` 1 and back with -1.
fn shift_pages(d: &Diagram, mut file: LayoutFile, sign: f64) -> LayoutFile {
    if d.pages.is_empty() {
        return file;
    }
    let by = |page: usize| sign * d.page_top(page);
    for n in &d.nodes {
        if let Some(p) = file.nodes.get_mut(&n.id) {
            p.y += by(n.place.page);
        }
    }
    for n in &d.notes {
        if let Some(p) = file.notes.get_mut(&n.id) {
            p.y += by(n.place.page);
        }
    }
    for w in &d.wires {
        if let Some(r) = file.wires.get_mut(&w.id) {
            r.bends.iter_mut().for_each(|b| b[1] += by(d.wire_page(w)));
        }
    }
    file
}

fn canvas_layout(d: &Diagram, state: &LayoutState) -> LayoutFile {
    let pos = |p: Point| Pos { x: p.x, y: p.y };
    LayoutFile {
        nodes: d
            .nodes
            .iter()
            .zip(&state.nodes)
            .map(|(n, p)| (n.id.clone(), pos(p.pos)))
            .collect(),
        wires: d
            .wires
            .iter()
            .zip(&state.wires)
            .filter_map(|(w, r)| {
                let bends = r.manual.as_ref()?;
                Some((
                    w.id.clone(),
                    WireRoute {
                        ends: [d.pin_path(w.ends[0]), d.pin_path(w.ends[1])],
                        bends: bends.iter().map(|b| [b.x, b.y]).collect(),
                    },
                ))
            })
            .collect(),
        notes: d
            .notes
            .iter()
            .zip(&state.notes)
            .map(|(n, p)| (n.id.clone(), pos(p.pos)))
            .collect(),
        title_block: d.title.as_ref().map(|_| pos(state.title_block.pos)),
        label_pos: d
            .wires
            .iter()
            .zip(&state.wires)
            .filter(|(_, r)| r.labels.iter().any(Option::is_some))
            .map(|(w, r)| (w.id.clone(), r.labels.clone()))
            .collect(),
        ..LayoutFile::default()
    }
}

/// Size of the title block frame (re-exported for backends).
pub const TITLE_BLOCK_SIZE: wl_core::geom::Size = TITLE_BLOCK;
