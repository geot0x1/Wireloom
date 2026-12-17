//! Readability checks on the drawn sheet (docs/design.md §3): boxes and labels on top of each
//! other, wires running through them, and things that fall off the sheet.
//!
//! Text is not measured by a browser here, so its boxes are estimates. A finding needs a few
//! pixels of overlap, to stay quiet about things that only touch.

use wl_core::geom::{BANNER_H, Dir, Point, Rect, TITLE_BLOCK, text_width};
use wl_core::ir::{Diagram, FaceKind, Node, NodeKind, NoteKind, Theme};
use wl_layout::LayoutState;
use wl_syntax::Diagnostic;

use crate::svg::{pad_label_spot, part_label_spot, part_tag_spot, upright, wire_label_spots};

/// Two boxes or labels overlap.
pub const OVERLAP: &str = "W0401";
/// A wire runs through a box or a label.
pub const WIRE_THROUGH: &str = "W0402";
/// Something is outside its sheet.
pub const OFF_SHEET: &str = "W0403";

/// Depth, in px, two things must share in both directions to count.
const TOLERANCE: f64 = 3.0;
/// Parts this small are knots, joints and dots, which sit on wires on purpose.
const DOT: f64 = 8.0;
/// Room beside a cable's sheath for its `#n` core numbers.
const CORE_NUMBER: f64 = 16.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Body,
    PartLabel,
    /// Label of one pad of a `style pads` connector.
    PadLabel,
    WireLabel,
}

pub(crate) struct Item {
    pub(crate) kind: Kind,
    name: String,
    /// Lettering of a label, as drawn.
    pub(crate) text: String,
    pub(crate) rect: Rect,
    page: usize,
    /// Node the item belongs to.
    pub(crate) node: Option<usize>,
    /// Module instance: its pieces are arranged in the library, not against each other.
    group: Option<usize>,
    /// Wire a label belongs to.
    pub(crate) wire: Option<usize>,
}

/// Every readability warning for `d` as arranged in `l`.
pub fn lint(d: &Diagram, l: &LayoutState) -> Vec<Diagnostic> {
    let items = items(d, l);
    let mut out = Vec::new();
    overlaps(d, &items, &mut out);
    wires_through(d, l, &items, &mut out);
    off_sheet(d, &items, &mut out);
    out
}

pub(crate) fn items(d: &Diagram, l: &LayoutState) -> Vec<Item> {
    let mut out = Vec::new();
    for (i, (n, p)) in d.nodes.iter().zip(&l.nodes).enumerate() {
        if hidden(n) {
            continue;
        }
        let at = p.pos;
        let item = |kind, name, text, rect| Item {
            kind,
            name,
            text,
            rect,
            page: n.place.page,
            node: Some(i),
            group: n.place.group,
            wire: None,
        };
        let name = match &n.kind {
            NodeKind::End { text } => format!("end \"{}\"", one_line(text)),
            _ => format!("`{}`", n.id),
        };
        let mut body = rect(at.x, at.y, n.size.w, n.size.h);
        // A free end has no box, only its lettering in the middle of one.
        if let NodeKind::End { text } = &n.kind {
            body = centred(body, lettering_width(text, 11.0));
        }
        out.push(item(Kind::Body, name, String::new(), body));
        if let NodeKind::Connector(c) = &n.kind {
            if let Some(f) = c.face.filter(|f| f.style == FaceKind::Pads) {
                for (row, col) in (0..c.rows).flat_map(|r| (0..c.cols).map(move |k| (r, k))) {
                    let Some(p) = c.drawn_cell(row, col) else {
                        continue;
                    };
                    let pin = &n.pins[p.0];
                    let Some(label) = &pin.label else { continue };
                    let below = pin.anchors.first().is_some_and(|a| a.dir == Dir::Up);
                    let mut r = pad_label_spot(c, f, row, col, below, label).rect();
                    r.x += at.x;
                    r.y += at.y;
                    out.push(item(
                        Kind::PadLabel,
                        format!("the label of pad `{}.{}`", n.id, pin.name),
                        label.clone(),
                        r,
                    ));
                }
            }
        }
        if let (NodeKind::Part(part), Some(label)) = (&n.kind, &n.label) {
            let size = if d.theme == Theme::Installer {
                12.0
            } else {
                10.0
            };
            if part.tag.is_some() {
                let (pill, ..) = part_tag_spot(d, n, part, label);
                out.push(item(
                    Kind::PartLabel,
                    format!("the label of `{}`", n.id),
                    label.clone(),
                    rect(at.x + pill.x, at.y + pill.y, pill.w, pill.h),
                ));
                continue;
            }
            let (x, mut y, anchor) = part_label_spot(n, part);
            // The style sheet lifts a label above its part clear of the ID.
            if d.theme == Theme::Standard && part.label_side == Some(Dir::Up) {
                y -= 11.0;
            }
            out.push(item(
                Kind::PartLabel,
                format!("the label of `{}`", n.id),
                label.clone(),
                text_rect(at.x + x, at.y + y, label, size, anchor),
            ));
        }
    }
    for (n, p) in d.notes.iter().zip(&l.notes) {
        let mut body = rect(p.pos.x, p.pos.y, n.size.w, n.size.h);
        // Bare text has no box either, and its size is estimated with room to spare.
        if n.kind == NoteKind::Text && n.style.turns == 0 && n.style.align.is_none() {
            let size = n.style.size.unwrap_or(n.kind.font_size());
            body.w = body.w.min(lettering_width(&n.text, size));
        }
        out.push(Item {
            kind: Kind::Body,
            name: format!("`{}`", n.id),
            text: String::new(),
            rect: body,
            page: n.place.page,
            node: None,
            group: n.place.group,
            wire: None,
        });
    }
    if d.title.is_some() {
        for page in 0..=d.pages.len() {
            let at = l.title_block.pos;
            let banner = d.title.as_ref().is_some_and(|t| t.banner);
            out.push(Item {
                kind: Kind::Body,
                name: if banner {
                    "the title banner"
                } else {
                    "the title block"
                }
                .into(),
                text: String::new(),
                rect: if banner {
                    rect(0.0, d.page_top(page), d.sheet.size_px().w, BANNER_H)
                } else {
                    rect(at.x, at.y + d.page_top(page), TITLE_BLOCK.w, TITLE_BLOCK.h)
                },
                page,
                node: None,
                group: None,
                wire: None,
            });
        }
    }
    for (i, (w, r)) in d.wires.iter().zip(&l.wires).enumerate() {
        for (p, horizontal, flip, text) in wire_label_spots(d, w, r) {
            out.push(Item {
                kind: Kind::WireLabel,
                name: format!("label \"{}\" of wire `{}`", one_line(&text), w.id),
                rect: wire_label_rect(d, w.line.tag, p, horizontal, flip, &text),
                text,
                page: d.wire_page(w),
                node: None,
                group: None,
                wire: Some(i),
            });
        }
    }
    out
}

/// Nodes that are meant to lie under or on other things.
fn hidden(n: &Node) -> bool {
    match &n.kind {
        NodeKind::Splice { .. } => true,
        NodeKind::Part(p) => p.back || (n.size.w <= DOT && n.size.h <= DOT),
        _ => false,
    }
}

/// Width of the longest line of `text` as drawn.
fn lettering_width(text: &str, size: f64) -> f64 {
    text.lines()
        // SVG draws a run of spaces as one.
        .map(|line| {
            let drawn = line.split_whitespace().collect::<Vec<_>>().join(" ");
            text_width(&drawn, size) * 0.85
        })
        .fold(0.0, f64::max)
}

/// `r` narrowed to `w` about its middle.
fn centred(r: Rect, w: f64) -> Rect {
    let w = w.min(r.w);
    rect(r.x + (r.w - w) / 2.0, r.y, w, r.h)
}

fn wire_label_rect(
    d: &Diagram,
    tag: bool,
    p: Point,
    horizontal: bool,
    flip: bool,
    text: &str,
) -> Rect {
    if tag {
        let long = text_width(text, 10.0) + 12.0;
        let (w, h) = if horizontal {
            (long, 16.0)
        } else {
            (16.0, long)
        };
        return rect(p.x - w / 2.0, p.y - h / 2.0, w, h);
    }
    let size = if d.theme == Theme::Installer {
        10.0
    } else {
        9.0
    };
    let base = if flip { p.y + 12.0 } else { p.y - 4.0 };
    if horizontal {
        return text_rect(p.x, base, text, size, "middle");
    }
    if upright(d) {
        return if flip {
            text_rect(p.x - 5.0, p.y + 3.0, text, size, "end")
        } else {
            text_rect(p.x + 5.0, p.y + 3.0, text, size, "start")
        };
    }
    // Turned a quarter anticlockwise about `p`: the letters stand to the left of the wire, or
    // to the right when flipped.
    let flat = text_rect(p.x, base, text, size, "middle");
    let x = if flip {
        p.x + 12.0 - 0.8 * size
    } else {
        p.x - 4.0 - 0.8 * size
    };
    rect(x, p.y - flat.w / 2.0, size, flat.w)
}

/// The box of one line of text with its baseline at `y`.
fn text_rect(x: f64, y: f64, text: &str, size: f64, anchor: &str) -> Rect {
    // `text_width` is generous, for sizing boxes; trim it so near misses are not reported.
    let w = text_width(text, size) * 0.9;
    let left = match anchor {
        "middle" => x - w / 2.0,
        "end" => x - w,
        _ => x,
    };
    rect(left, y - 0.8 * size, w, size)
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}

pub(crate) fn one_line(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if joined.chars().count() > 24 {
        format!("{}…", joined.chars().take(24).collect::<String>())
    } else {
        joined
    }
}

fn shares(a: Rect, b: Rect) -> bool {
    let depth = |a0: f64, a1: f64, b0: f64, b1: f64| a1.min(b1) - a0.max(b0);
    depth(a.x, a.x + a.w, b.x, b.x + b.w) > TOLERANCE
        && depth(a.y, a.y + a.h, b.y, b.y + b.h) > TOLERANCE
}

/// `x,y` on the item's own sheet, as `at` counts, with the sheet number when there are several.
fn place(d: &Diagram, x: f64, y: f64, page: usize) -> String {
    let at = format!("{},{}", x.round(), (y - d.page_top(page)).round());
    if d.pages.is_empty() {
        at
    } else {
        format!("{at} on page {}", page + 1)
    }
}

fn overlaps(d: &Diagram, items: &[Item], out: &mut Vec<Diagnostic>) {
    for (i, a) in items.iter().enumerate() {
        for b in &items[i + 1..] {
            let same = |x: Option<usize>, y: Option<usize>| x.is_some() && x == y;
            // The pads of one connector are not arranged against each other, but their labels are.
            let pads = a.kind == Kind::PadLabel && b.kind == Kind::PadLabel;
            if (!pads && (same(a.node, b.node) || same(a.group, b.group))) || same(a.wire, b.wire) {
                continue;
            }
            let (mut ra, mut rb) = (a.rect, b.rect);
            // A label must also stay clear of a cable's core numbers.
            for (label, other, r) in [(a, b, &mut rb), (b, a, &mut ra)] {
                let cable = other
                    .node
                    .is_some_and(|n| matches!(d.nodes[n].kind, NodeKind::Cable { .. }));
                if label.kind == Kind::WireLabel && cable && other.rect.w >= other.rect.h {
                    r.x -= CORE_NUMBER;
                    r.w += 2.0 * CORE_NUMBER;
                }
            }
            if shares(ra, rb) {
                out.push(Diagnostic::warning(
                    OVERLAP,
                    format!(
                        "{} overlaps {} at {}",
                        a.name,
                        b.name,
                        place(d, ra.x.max(rb.x), ra.y.max(rb.y), a.page)
                    ),
                ));
            }
        }
    }
}

/// The part of an axis-parallel segment inside `r`, shrunk by the tolerance.
fn crosses(a: Point, b: Point, r: Rect) -> Option<Point> {
    let (x0, x1) = (r.x + TOLERANCE, r.x + r.w - TOLERANCE);
    let (y0, y1) = (r.y + TOLERANCE, r.y + r.h - TOLERANCE);
    let (left, right) = (a.x.min(b.x).max(x0), a.x.max(b.x).min(x1));
    let (top, bottom) = (a.y.min(b.y).max(y0), a.y.max(b.y).min(y1));
    (left <= right && top <= bottom).then(|| Point::new(left, top))
}

fn wires_through(d: &Diagram, l: &LayoutState, items: &[Item], out: &mut Vec<Diagnostic>) {
    for (i, (w, r)) in d.wires.iter().zip(&l.wires).enumerate() {
        let ends = w.ends.map(|p| p.node.0);
        for item in items {
            let own = match item.kind {
                Kind::WireLabel => item.wire == Some(i),
                // A wire may cross its own parts, and the other pieces of their module.
                Kind::Body | Kind::PartLabel | Kind::PadLabel => {
                    item.node.is_some_and(|n| ends.contains(&n))
                        || item.group.is_some_and(|g| {
                            ends.iter().any(|&n| d.nodes[n].place.group == Some(g))
                        })
                }
            };
            if own {
                continue;
            }
            if let Some(at) = r
                .points
                .windows(2)
                .find_map(|s| crosses(s[0], s[1], item.rect))
            {
                out.push(Diagnostic::warning(
                    WIRE_THROUGH,
                    format!(
                        "wire `{}` runs through {} at {}",
                        w.id,
                        item.name,
                        place(d, at.x, at.y, item.page)
                    ),
                ));
            }
        }
    }
}

fn off_sheet(d: &Diagram, items: &[Item], out: &mut Vec<Diagnostic>) {
    let sheet = d.sheet.size_px();
    for item in items {
        let r = item.rect;
        let top = d.page_top(item.page);
        if r.x < -TOLERANCE
            || r.y < top - TOLERANCE
            || r.x + r.w > sheet.w + TOLERANCE
            || r.y + r.h > top + sheet.h + TOLERANCE
        {
            out.push(Diagnostic::warning(
                OFF_SHEET,
                format!(
                    "{} is partly off the {}x{} sheet, at {}",
                    item.name,
                    sheet.w.round(),
                    sheet.h.round(),
                    place(d, r.x, r.y, item.page)
                ),
            ));
        }
    }
}
