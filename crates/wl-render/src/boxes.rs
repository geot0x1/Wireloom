//! Plain-text listing of where everything ended up, for `wireloom check --boxes`.
//!
//! It answers "where is it now?" without a screenshot. Positions count from the corner of each
//! element's sheet, as `at` does. Label boxes are the same estimates the readability checks use.

use std::fmt::Write;

use wl_core::geom::{BANNER_H, Point, Rect, TITLE_BLOCK};
use wl_core::ir::{Diagram, Node, NodeKind, NoteKind, WireOrigin};
use wl_layout::{LayoutState, Source};

use crate::decor::frame_rects;
use crate::lint::{Kind, items, one_line};

/// One line per node, note, frame and wire, grouped by sheet.
pub fn boxes(d: &Diagram, l: &LayoutState) -> String {
    let labels = items(d, l);
    let sheet = d.sheet.size_px();
    let pages = d.pages.len() + 1;
    let page_of = |y: f64| {
        if pages == 1 {
            0
        } else {
            ((y / d.page_top(1)).floor().max(0.0) as usize).min(pages - 1)
        }
    };
    let frames = frame_rects(d, l);
    let mut out = String::new();
    let _ = writeln!(out, "sheet {}x{}", num(sheet.w), num(sheet.h));
    if d.title.is_some() {
        if d.title.as_ref().is_some_and(|t| t.banner) {
            let _ = writeln!(out, "title banner 0,0 {}x{}", num(sheet.w), num(BANNER_H));
        } else {
            let at = l.title_block.pos;
            let _ = writeln!(
                out,
                "title block {} {}x{}",
                xy(at),
                num(TITLE_BLOCK.w),
                num(TITLE_BLOCK.h)
            );
        }
    }
    for page in 0..pages {
        let top = d.page_top(page);
        let at = |p: Point| xy(Point::new(p.x, p.y - top));
        let rect = |r: Rect| format!("{} {}x{}", at(Point::new(r.x, r.y)), num(r.w), num(r.h));
        if pages > 1 {
            let name = match page {
                0 => None,
                n => d.pages[n - 1].as_deref(),
            };
            match name {
                Some(n) => {
                    let _ = writeln!(out, "\npage {} \"{n}\"", page + 1);
                }
                None => {
                    let _ = writeln!(out, "\npage {}", page + 1);
                }
            }
        }
        for (i, (n, p)) in d.nodes.iter().zip(&l.nodes).enumerate() {
            if n.place.page != page {
                continue;
            }
            let body = Rect {
                x: p.pos.x,
                y: p.pos.y,
                w: n.size.w,
                h: n.size.h,
            };
            let place = match n.kind {
                // A splice is a point on its wires.
                NodeKind::Splice { .. } => at(p.pos),
                _ => rect(body),
            };
            let _ = writeln!(out, "{} {}{place}{}", n.id, describe(n), source(p.source));
            // Where a wire meets each cavity or pad, so parts can be lined up with them.
            if matches!(&n.kind, NodeKind::Connector(c) if c.face.is_some()) {
                for pin in &n.pins {
                    let Some(a) = pin.anchors.first() else {
                        continue;
                    };
                    let abs = Point::new(p.pos.x + a.pos.x, p.pos.y + a.pos.y);
                    let _ = writeln!(out, "  pin {} {}", pin.name, at(abs));
                }
            }
            for item in labels.iter().filter(|it| it.node == Some(i)) {
                if matches!(item.kind, Kind::PartLabel | Kind::PadLabel) {
                    let _ = writeln!(
                        out,
                        "  {}label \"{}\" {}",
                        if item.kind == Kind::PadLabel {
                            "pad "
                        } else {
                            ""
                        },
                        one_line(&item.text),
                        rect(item.rect)
                    );
                }
            }
        }
        for (n, p) in d.notes.iter().zip(&l.notes) {
            if n.place.page != page {
                continue;
            }
            let body = Rect {
                x: p.pos.x,
                y: p.pos.y,
                w: n.size.w,
                h: n.size.h,
            };
            let text = if n.kind == NoteKind::Table {
                String::new()
            } else {
                format!(" \"{}\"", one_line(&n.text))
            };
            let _ = writeln!(
                out,
                "{} note {}{text} {}{}",
                n.id,
                note_kind(n.kind),
                rect(body),
                source(p.source)
            );
        }
        for (f, r) in d.frames.iter().zip(&frames) {
            if page_of(r.y) != page {
                continue;
            }
            let _ = writeln!(
                out,
                "{} frame \"{}\" {}",
                f.id,
                one_line(&f.title),
                rect(*r)
            );
        }
        for (i, bus) in d.buses.iter().enumerate() {
            if d.node(bus.members[0].node).place.page != page {
                continue;
            }
            let g = wl_layout::bus_geometry(d, l, i);
            let _ = writeln!(
                out,
                "bus {} rail {} -- {}: {} pins",
                bus.name,
                at(g.rail[0]),
                at(g.rail[1]),
                bus.members.len()
            );
        }
        for (i, (w, r)) in d.wires.iter().zip(&l.wires).enumerate() {
            if d.wire_page(w) != page {
                continue;
            }
            let route: Vec<String> = r.points.iter().map(|&p| at(p)).collect();
            let kind = match w.origin {
                WireOrigin::Explicit => "",
                WireOrigin::NetLeg | WireOrigin::NetTrunk => " net",
            };
            let (a, b) = (d.pin_path(w.ends[0]), d.pin_path(w.ends[1]));
            // An ID made from the two ends says nothing new.
            let id = w.id.as_str();
            let named = id != format!("{a}--{b}") && id != format!("{b}--{a}");
            let _ = writeln!(
                out,
                "wire {}{a} -- {b}{kind}: {}{}",
                if named {
                    format!("{id} ")
                } else {
                    String::new()
                },
                route.join(" "),
                source(r.source)
            );
            for item in labels.iter().filter(|it| it.wire == Some(i)) {
                let _ = writeln!(
                    out,
                    "  label \"{}\" {}",
                    one_line(&item.text),
                    rect(item.rect)
                );
            }
        }
    }
    out
}

fn describe(n: &Node) -> String {
    match &n.kind {
        NodeKind::Connector(c) if c.face.is_some() => "connector face ".into(),
        NodeKind::Connector(_) => "connector ".into(),
        NodeKind::Part(p) if p.back => format!("part {} back ", p.def),
        NodeKind::Part(p) => format!("part {} ", p.def),
        NodeKind::Splice { .. } => "splice ".into(),
        NodeKind::End { text } => format!("end \"{}\" ", one_line(text)),
        NodeKind::Block { title, .. } => format!("block \"{}\" ", one_line(title)),
        NodeKind::Cable { .. } => "cable ".into(),
    }
}

fn note_kind(k: NoteKind) -> &'static str {
    match k {
        NoteKind::Info => "info",
        NoteKind::Warning => "warning",
        NoteKind::Danger => "danger",
        NoteKind::Text => "text",
        NoteKind::Heading => "heading",
        NoteKind::Subheading => "subheading",
        NoteKind::Boxed => "boxed",
        NoteKind::Caution => "caution",
        NoteKind::Table => "table",
        NoteKind::Tag => "tag",
        NoteKind::Legend => "legend",
    }
}

/// Marks what the saved layout decides, since `at` and `via` do not move those.
fn source(s: Source) -> &'static str {
    match s {
        Source::Auto => "",
        Source::Saved => " (saved)",
        Source::Adjusted => " (saved, adjusted)",
    }
}

fn xy(p: Point) -> String {
    format!("{},{}", num(p.x), num(p.y))
}

/// Whole pixels, or one decimal when the value is off the pixel grid.
fn num(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    if r.fract() == 0.0 {
        format!("{}", r as i64)
    } else {
        format!("{r:.1}")
    }
}
