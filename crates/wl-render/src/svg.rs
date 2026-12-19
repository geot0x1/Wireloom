//! SVG writer shared by all SVG-based backends.
//!
//! Every interactive element carries `data-idx` (its index in the IR vector) so the viewer can find
//! it. All coordinates are absolute; nodes are positioned with `transform="translate(x,y)"`.

use std::fmt::Write as _;

use base64::Engine as _;
use wl_core::geom::{BANNER_H, Dir, Point, Rect, TITLE_BLOCK, pad_label_len, text_width};
use wl_core::ir::{
    Align, AssetId, Connector, ConnectorView, Corner, Dash, Diagram, FaceKind, FaceStyle, Node,
    NodeKind, Note, NoteKind, Part, Shell, Table, Tag, Theme, TitleBlock, Wire,
};
use wl_layout::{LayoutState, RoutedWire, route};

/// XML-escapes text and attribute values.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Compact number formatting: at most two decimals, no trailing zeros.
pub fn num(v: f64) -> String {
    let s = format!("{:.2}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

pub fn points_attr(pts: &[Point]) -> String {
    pts.iter()
        .map(|p| format!("{},{}", num(p.x), num(p.y)))
        .collect::<Vec<_>>()
        .join(" ")
}

fn data_uri(d: &Diagram, a: AssetId) -> String {
    let asset = d.asset(a);
    format!(
        "data:{};base64,{}",
        asset.mime,
        base64::engine::general_purpose::STANDARD.encode(&asset.data)
    )
}

/// Area the drawing occupies: the sheet plus anything placed outside it.
pub fn drawing_bounds(d: &Diagram, l: &LayoutState) -> Rect {
    let sheet = d.sheet.size_px();
    let bottom = d.page_top(d.pages.len()) + sheet.h;
    let (mut x0, mut y0, mut x1, mut y1) = (0.0_f64, 0.0_f64, sheet.w, bottom);
    let mut grow = |r: Rect| {
        x0 = x0.min(r.x);
        y0 = y0.min(r.y);
        x1 = x1.max(r.x + r.w);
        y1 = y1.max(r.y + r.h);
    };
    for (n, p) in d.nodes.iter().zip(&l.nodes) {
        grow(Rect {
            x: p.pos.x,
            y: p.pos.y - 20.0,
            w: n.size.w,
            h: n.size.h + 40.0,
        });
    }
    for (n, p) in d.notes.iter().zip(&l.notes) {
        grow(Rect {
            x: p.pos.x,
            y: p.pos.y,
            w: n.size.w,
            h: n.size.h,
        });
    }
    for r in crate::decor::frame_rects(d, l) {
        grow(r);
    }
    for w in &l.wires {
        for p in &w.points {
            grow(Rect {
                x: p.x,
                y: p.y,
                w: 0.0,
                h: 0.0,
            });
        }
    }
    Rect {
        x: x0 - 20.0,
        y: y0 - 20.0,
        w: x1 - x0 + 40.0,
        h: y1 - y0 + 40.0,
    }
}

/// Writes the complete `<svg>` element.
pub fn write_svg(out: &mut String, d: &Diagram, l: &LayoutState) {
    let vb = drawing_bounds(d, l);
    let sheet = d.sheet.size_px();
    let _ = writeln!(
        out,
        r#"<svg id="wl-svg" class="theme-{} style-{}" xmlns="http://www.w3.org/2000/svg" viewBox="{} {} {} {}" data-sheet="{} {}">"#,
        match d.theme {
            Theme::Standard => "standard",
            Theme::Installer => "installer",
        },
        d.style.name(),
        num(vb.x),
        num(vb.y),
        num(vb.w),
        num(vb.h),
        num(sheet.w),
        num(sheet.h)
    );
    let paper = d
        .background
        .map_or(String::new(), |c| format!(r#" style="fill:{}""#, c.css()));
    for page in 0..=d.pages.len() {
        let y = d.page_top(page);
        let _ = writeln!(
            out,
            r#"<rect class="sheet"{paper} x="0" y="{}" width="{w}" height="{h}"/><rect class="sheet-frame" x="10" y="{}" width="{iw}" height="{ih}"/>"#,
            num(y),
            num(y + 10.0),
            w = num(sheet.w),
            h = num(sheet.h),
            iw = num(sheet.w - 20.0),
            ih = num(sheet.h - 20.0)
        );
    }

    write_frames(out, d, l);
    let is_back = |n: &Node| matches!(&n.kind, NodeKind::Part(p) if p.back);
    out.push_str("<g id=\"wl-back\">\n");
    for (i, (n, p)) in d.nodes.iter().zip(&l.nodes).enumerate() {
        if is_back(n) {
            write_node(out, d, i, n, p.pos);
        }
    }
    out.push_str("</g>\n<g id=\"wl-wires\">\n");
    let hops = if d.hop {
        crate::decor::wire_hops(d, l)
    } else {
        Vec::new()
    };
    for (i, (w, r)) in d.wires.iter().zip(&l.wires).enumerate() {
        write_wire(out, d, i, w, r, hops.get(i).map_or(&[][..], Vec::as_slice));
    }
    out.push_str("</g>\n<g id=\"wl-buses\">\n");
    for i in 0..d.buses.len() {
        write_bus(out, d, l, i);
    }
    out.push_str("</g>\n<g id=\"wl-nodes\">\n");
    for (i, (n, p)) in d.nodes.iter().zip(&l.nodes).enumerate() {
        if !is_back(n) {
            write_node(out, d, i, n, p.pos);
        }
    }
    out.push_str("</g>\n<g id=\"wl-leaders\">\n");
    for (i, [a, b]) in crate::decor::leader_ends(d, l) {
        let dash = dash_css(d.notes[i].leader.unwrap_or_default());
        let _ = writeln!(
            out,
            r#"<line class="leader" data-idx="{i}" x1="{}" y1="{}" x2="{}" y2="{}" style="{dash}"/>"#,
            num(a.x),
            num(a.y),
            num(b.x),
            num(b.y)
        );
    }
    out.push_str("</g>\n<g id=\"wl-notes\">\n");
    for (i, (n, p)) in d.notes.iter().zip(&l.notes).enumerate() {
        write_note(out, i, n, p.pos);
    }
    out.push_str("</g>\n");
    if let Some(t) = &d.title {
        // Each sheet has its own, at the same place, numbered when there are several.
        let count = d.pages.len() + 1;
        for page in 0..count {
            let mut t = t.clone();
            if count > 1 {
                t.page = Some(format!("{}/{count}", page + 1));
                if let Some(Some(name)) = page.checked_sub(1).map(|i| &d.pages[i]) {
                    t.subtitle = Some(name.clone());
                }
            }
            let pos = l.title_block.pos + Point::new(0.0, d.page_top(page));
            write_title_block(out, d, &t, pos, page);
        }
    }
    out.push_str("</svg>\n");
}

/// Text shown along a wire: label, colour code and gauge.
pub fn wire_caption(w: &Wire) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(l) = &w.label {
        parts.push(l.clone());
    }
    parts.push(w.color.code());
    if let Some(g) = w.gauge {
        parts.push(g.to_string());
    }
    parts.join(" · ")
}

/// Whether labels on vertical runs stand upright beside them: the installer theme, unless the
/// sheet asks for rotated labels.
pub(crate) fn upright(d: &Diagram) -> bool {
    d.theme == Theme::Installer && !d.rotated_labels
}

/// Where a wire's label is written: the point on the route, whether that run is horizontal,
/// whether the label is on the far side of the wire, and the text. Empty for a wire with
/// nothing to say. A position saved in the layout file beats the script's `label_at`.
pub fn wire_label_spots(d: &Diagram, w: &Wire, r: &RoutedWire) -> Vec<(Point, bool, bool, String)> {
    let caption = match d.theme {
        Theme::Standard => Some(wire_caption(w)),
        Theme::Installer => w.label.clone(),
    };
    let Some(caption) = caption.filter(|c| !c.is_empty()) else {
        return Vec::new();
    };
    let auto: Vec<Option<(Point, bool)>> = if w.label_at.is_empty() {
        vec![route::label_point(&r.points)]
    } else {
        w.label_at
            .iter()
            .map(|f| route::point_at(&r.points, *f))
            .collect()
    };
    auto.into_iter()
        .enumerate()
        .filter_map(|(k, spot)| match r.labels.get(k).copied().flatten() {
            Some(l) => route::point_at(&r.points, l.at).map(|(p, h)| (p, h, l.flip)),
            None => spot.map(|(p, h)| (p, h, false)),
        })
        .map(|(p, horizontal, flip)| (p, horizontal, flip, caption.clone()))
        .collect()
}

fn write_wire(
    out: &mut String,
    d: &Diagram,
    i: usize,
    w: &Wire,
    r: &RoutedWire,
    hops: &[Vec<f64>],
) {
    let pts = points_attr(&r.points);
    let base = w.color.base.css();
    let title = format!(
        "{} — {} ↔ {}",
        w.id,
        d.pin_path(w.ends[0]),
        d.pin_path(w.ends[1])
    );
    let _ = write!(
        out,
        r#"<g class="wire{}{}" data-idx="{i}" data-id="{}"><title>{}</title>"#,
        if w.color.base.is_light() || w.color.stripe.is_some_and(|s| s.is_light()) {
            " light"
        } else {
            ""
        },
        // A paired wire is moved with the wire it follows.
        if w.follow.is_some() {
            " pair-follow"
        } else {
            ""
        },
        esc(w.id.as_str()),
        esc(&title)
    );
    write_line(out, (d, hops), i, w, r, &pts, &base);
    for (p, horizontal, flip, caption) in wire_label_spots(d, w, r) {
        if w.line.tag {
            write_tag(out, w, p, horizontal, &caption);
            continue;
        }
        // Standard: rotated along vertical runs. Installer: upright, beside them.
        // `flip` writes it on the other side of the wire.
        let above = if flip { p.y + 12.0 } else { p.y - 4.0 };
        let (x, y, extra) = match (horizontal, upright(d)) {
            (true, _) => (p.x, above, String::new()),
            (false, false) => (
                p.x,
                above,
                format!(r#" transform="rotate(-90 {} {})""#, num(p.x), num(p.y)),
            ),
            (false, true) if flip => (p.x - 5.0, p.y + 3.0, r#" style="text-anchor:end""#.into()),
            (false, true) => (p.x + 5.0, p.y + 3.0, r#" style="text-anchor:start""#.into()),
        };
        let _ = write!(
            out,
            r#"<text class="w-label" x="{}" y="{}"{extra}>{}</text>"#,
            num(x),
            num(y),
            esc(&caption)
        );
    }
    out.push_str("</g>\n");
}

fn dash_css(dash: Dash) -> &'static str {
    match dash {
        Dash::Solid => "",
        Dash::Dashed => "stroke-dasharray:8 6;stroke-linecap:butt;",
        Dash::Dotted => "stroke-dasharray:2 5;",
    }
}

fn write_frames(out: &mut String, d: &Diagram, l: &LayoutState) {
    out.push_str("<g id=\"wl-frames\">\n");
    let rects = crate::decor::frame_rects(d, l);
    for (i, (f, r)) in d.frames.iter().zip(rects).enumerate() {
        let fill = f
            .fill
            .map_or(String::new(), |c| format!("fill:{};", c.css()));
        let ink = if f.fill.is_some_and(|c| c.is_dark()) {
            r#" style="fill:#fff""#
        } else {
            ""
        };
        let _ = write!(
            out,
            r#"<g class="frame" data-idx="{i}" data-id="{}"><rect x="{}" y="{}" width="{}" height="{}" rx="{}" style="{fill}{}"/>"#,
            esc(f.id.as_str()),
            num(r.x),
            num(r.y),
            num(r.w),
            num(r.h),
            if f.rounded { 10 } else { 0 },
            dash_css(f.dash)
        );
        if !f.title.is_empty() {
            let y = if f.title_bottom {
                r.y + r.h - 8.0
            } else {
                r.y + 16.0
            };
            let _ = write!(
                out,
                r#"<text class="frame-t" x="{}" y="{}"{ink}>{}</text>"#,
                num(r.x + 8.0),
                num(y),
                esc(&f.title)
            );
        }
        out.push_str("</g>\n");
    }
    out.push_str("</g>\n");
}

/// A label on a pill of the wire's colour, lying along the wire.
fn write_tag(out: &mut String, w: &Wire, at: Point, horizontal: bool, caption: &str) {
    let width = (wl_core::geom::text_width(caption, 10.0) + 12.0).ceil();
    let turn = if horizontal { "" } else { " rotate(-90)" };
    let ink = if w.color.base.is_dark() {
        "#fff"
    } else {
        "#111"
    };
    let _ = write!(
        out,
        r#"<g class="w-label w-tag" transform="translate({},{}){turn}"><rect x="{}" y="-8" width="{}" height="16" rx="3" fill="{}"/><text y="3.5" style="fill:{ink}">{}</text></g>"#,
        num(at.x),
        num(at.y),
        num(-width / 2.0),
        num(width),
        w.color.base.css(),
        esc(caption)
    );
}

/// Corner radius of a wire's route.
pub fn corner_radius(c: Corner) -> Option<f64> {
    match c {
        Corner::Sharp => None,
        Corner::Round => Some(8.0),
        Corner::Curve => Some(10_000.0),
    }
}

/// SVG path through `pts` with its corners rounded by up to `radius`. A segment between two
/// corners gives half of itself to each. viewer.js has the same function.
pub fn path_data(pts: &[Point], radius: f64) -> String {
    path_data_hops(pts, radius, &[])
}

/// [`path_data`] with a bump over each crossing: `hops[k]` lists the x of the crossings on
/// segment `k`, which must be horizontal.
pub fn path_data_hops(pts: &[Point], radius: f64, hops: &[Vec<f64>]) -> String {
    let at = |p: Point| format!("{},{}", num(p.x), num(p.y));
    let len = |a: Point, b: Point| (b.x - a.x).abs() + (b.y - a.y).abs();
    let Some(&first) = pts.first() else {
        return String::new();
    };
    let mut d = format!("M{}", at(first));
    let hop = |d: &mut String, k: usize| {
        let Some(list) = hops.get(k).filter(|l| !l.is_empty()) else {
            return;
        };
        let (a, b) = (pts[k], pts[k + 1]);
        let right = b.x > a.x;
        let mut xs = list.clone();
        xs.sort_by(f64::total_cmp);
        if !right {
            xs.reverse();
        }
        let r = crate::decor::HOP_R;
        for x in xs {
            let (x0, x1) = if right {
                (x - r, x + r)
            } else {
                (x + r, x - r)
            };
            let _ = write!(
                d,
                "L{},{}A{} {} 0 0 {} {},{}",
                num(x0),
                num(a.y),
                num(r),
                num(r),
                u8::from(right),
                num(x1),
                num(a.y)
            );
        }
    };
    for i in 1..pts.len().saturating_sub(1) {
        hop(&mut d, i - 1);
        let (a, p, b) = (pts[i - 1], pts[i], pts[i + 1]);
        let (before, after) = (len(a, p), len(p, b));
        let share = |l: f64, end: bool| if end { l } else { l / 2.0 };
        let r = radius
            .min(share(before, i == 1))
            .min(share(after, i + 2 == pts.len()));
        if radius <= 0.0 {
            let _ = write!(d, "L{}", at(p));
            continue;
        }
        let toward = |q: Point, l: f64| {
            let t = if l > 0.0 { r / l } else { 0.0 };
            Point::new(p.x + (q.x - p.x) * t, p.y + (q.y - p.y) * t)
        };
        let _ = write!(
            d,
            "L{}Q{} {}",
            at(toward(a, before)),
            at(p),
            at(toward(b, after))
        );
    }
    if pts.len() > 1 {
        hop(&mut d, pts.len() - 2);
        let _ = write!(d, "L{}", at(pts[pts.len() - 1]));
    }
    d
}

/// The path of a wire that is drawn as one: rounded, or hopping. `None` for a plain polyline.
pub fn wire_path(d: &Diagram, w: &Wire, pts: &[Point], hops: &[Vec<f64>]) -> Option<String> {
    let radius = match corner_radius(w.line.corner) {
        Some(r) => r,
        None if d.hop => 0.0,
        None => return None,
    };
    Some(path_data_hops(pts, radius, hops))
}

/// The strokes of one wire: outline, colour, stripe and the wide invisible one that is grabbed.
fn write_line(
    out: &mut String,
    (d, hops): (&Diagram, &[Vec<f64>]),
    i: usize,
    w: &Wire,
    r: &RoutedWire,
    pts: &str,
    base: &str,
) {
    let line = &w.line;
    let shape = match wire_path(d, w, &r.points, hops) {
        None => format!(r#"polyline class="{{}}" points="{pts}""#),
        Some(path) => format!(r#"path class="{{}}" d="{path}""#),
    };
    let dash = dash_css(line.dash);
    let style = |extra: f64| {
        let width = line.width.map_or(String::new(), |v| {
            format!("stroke-width:{}px;", num(v + extra))
        });
        if width.is_empty() && dash.is_empty() {
            String::new()
        } else {
            format!(r#" style="{width}{dash}""#)
        }
    };
    let element = |class: &str, rest: &str| format!("<{}{rest}/>", shape.replace("{}", class));

    if line.arrows.contains(&true) {
        let size = line.width.map_or(10.0, |v| (v * 3.0).max(10.0));
        let _ = write!(
            out,
            r#"<marker id="wl-head-{i}" viewBox="0 0 10 8" refX="9" refY="4" markerWidth="{}" markerHeight="{}" markerUnits="userSpaceOnUse" orient="auto-start-reverse"><path d="M0,0L10,4L0,8z" fill="{base}"/></marker>"#,
            num(size),
            num(size * 0.8)
        );
    }
    if line.dots.contains(&true) {
        let size = line.width.map_or(9.0, |v| (v * 3.0).max(9.0));
        let _ = write!(
            out,
            r#"<marker id="wl-dot-{i}" viewBox="0 0 10 10" refX="5" refY="5" markerWidth="{}" markerHeight="{}" markerUnits="userSpaceOnUse"><circle cx="5" cy="5" r="5" fill="{base}"/></marker>"#,
            num(size),
            num(size)
        );
    }
    let mut heads = String::new();
    for (on, attr) in line.arrows.iter().zip(["marker-start", "marker-end"]) {
        if *on {
            let _ = write!(heads, r#" {attr}="url(#wl-head-{i})""#);
        }
    }
    // A dot takes the place of an arrowhead at the same end.
    for (on, attr) in line.dots.iter().zip(["marker-start", "marker-end"]) {
        if *on && !heads.contains(attr) {
            let _ = write!(heads, r#" {attr}="url(#wl-dot-{i})""#);
        }
    }

    out.push_str(&element("w-outline", &style(1.9)));
    out.push_str(&element(
        "w-base",
        &format!(r#" stroke="{base}"{}{heads}"#, style(0.0)),
    ));
    if let Some(st) = w.color.stripe {
        let width = line.width.map_or(String::new(), |v| {
            format!(r#" style="stroke-width:{}px""#, num(v))
        });
        out.push_str(&element(
            "w-stripe",
            &format!(r#" stroke="{}"{width}"#, st.css()),
        ));
    }
    out.push_str(&element("w-hit", ""));
}

/// A bus: the rail, a drop to each pin and a dot where a drop meets the rail between its ends.
fn write_bus(out: &mut String, d: &Diagram, l: &LayoutState, i: usize) {
    let bus = &d.buses[i];
    let g = wl_layout::bus_geometry(d, l, i);
    let base = bus.color.base.css();
    let _ = write!(
        out,
        r#"<g class="bus{}" data-idx="{i}" data-id="{}"><title>{}</title>"#,
        if bus.color.base.is_light() {
            " light"
        } else {
            ""
        },
        esc(bus.id.as_str()),
        esc(&format!("{} — {} pins", bus.id, bus.members.len()))
    );
    let width = bus.width.map_or(String::new(), |v| {
        format!(r#" style="stroke-width:{}px""#, num(v))
    });
    let outline = bus.width.map_or(String::new(), |v| {
        format!(r#" style="stroke-width:{}px""#, num(v + 1.9))
    });
    let path = bus_path(&g);
    let _ = write!(
        out,
        r#"<path class="b-outline" d="{path}"{outline}/><path class="b-base" d="{path}" stroke="{base}"{width}/>"#
    );
    for (k, joint) in g.drops.iter().map(|d| d[1]).enumerate() {
        let inner = g.joints.contains(&joint);
        let _ = write!(
            out,
            r#"<circle class="b-joint{}" data-k="{k}" cx="{}" cy="{}" r="3.6" fill="{base}"/>"#,
            if inner { "" } else { " off" },
            num(joint.x),
            num(joint.y)
        );
    }
    if let Some(label) = &bus.label {
        let _ = write!(
            out,
            r#"<text class="b-label" x="{}" y="{}" style="text-anchor:{}">{}</text>"#,
            num(g.label.0.x),
            num(g.label.0.y),
            g.label.1,
            esc(label)
        );
    }
    out.push_str("</g>\n");
}

/// The rail and all drops as one path of separate strokes. viewer.js builds the same string.
pub fn bus_path(g: &wl_layout::BusGeom) -> String {
    let at = |p: Point| format!("{},{}", num(p.x), num(p.y));
    let mut d = format!("M{}L{}", at(g.rail[0]), at(g.rail[1]));
    for drop in &g.drops {
        let _ = write!(d, "M{}L{}", at(drop[0]), at(drop[1]));
    }
    d
}

fn write_node(out: &mut String, d: &Diagram, i: usize, n: &Node, pos: Point) {
    let class = match n.kind {
        NodeKind::Connector(_) => "connector",
        NodeKind::Part(_) => "part",
        // On a rail, a point where only two wires meet needs no dot.
        NodeKind::Splice { net } if d.nets[net.0].splices.len() > 1 && degree(d, i) < 3 => {
            "splice bare"
        }
        NodeKind::Splice { .. } => "splice",
        NodeKind::End { .. } => "end",
        NodeKind::Cable { .. } => "cable",
        NodeKind::Block { .. } => "block",
    };
    let _ = write!(
        out,
        r#"<g class="node {class}" data-idx="{i}" data-id="{}" transform="translate({},{})">"#,
        esc(n.id.as_str()),
        num(pos.x),
        num(pos.y)
    );
    match &n.kind {
        NodeKind::Connector(c) => match c.face {
            Some(f) => write_face(out, n, c, f),
            None => write_connector(out, n, c),
        },
        NodeKind::Part(p) => write_part(out, d, n, p),
        NodeKind::End { text } => write_end(out, n, text),
        NodeKind::Block {
            title,
            fill,
            rounded,
            named,
            tag,
        } => write_block(out, d.theme, n, title, (*fill, *tag), *rounded, *named),
        NodeKind::Cable {
            name,
            cores,
            hidden,
            turns,
        } => write_cable(out, d.theme, n, name.as_deref(), (cores, hidden), *turns),
        NodeKind::Splice { net } => {
            let name = d.nets[net.0].name.clone().unwrap_or_default();
            let c = num(wl_core::geom::SPLICE / 2.0);
            let _ = write!(
                out,
                r#"<title>Splice {}</title><circle class="splice-dot" cx="{c}" cy="{c}" r="4.5"/>"#,
                esc(&name)
            );
        }
    }
    out.push_str("</g>\n");
}

fn degree(d: &Diagram, node: usize) -> usize {
    d.wires
        .iter()
        .flat_map(|w| w.ends)
        .filter(|p| p.node.0 == node)
        .count()
}

/// A box with its title in the middle and the names of its declared pins inside its edges.
fn write_block(
    out: &mut String,
    theme: Theme,
    n: &Node,
    title: &str,
    (fill, tag): (Option<wl_core::color::Color>, Option<Tag>),
    rounded: bool,
    named: usize,
) {
    let (w, h) = (n.size.w, n.size.h);
    if theme == Theme::Standard {
        let _ = write!(
            out,
            r#"<text class="p-id" x="0" y="-6">{}</text>"#,
            esc(n.id.as_str())
        );
    }
    let paint = fill.map_or(String::new(), |c| format!(r#" style="fill:{}""#, c.css()));
    // Lettering turns white on a dark fill.
    let ink = if fill.is_some_and(|c| c.is_dark()) {
        r#" style="fill:#fff""#
    } else {
        ""
    };
    let _ = write!(
        out,
        r#"<rect class="body" x="0" y="0" width="{}" height="{}" rx="{}"{paint}/>"#,
        num(w),
        num(h),
        if rounded { 8 } else { 0 }
    );
    let lines: Vec<&str> = title.lines().collect();
    let top = (h - lines.len() as f64 * 16.0) / 2.0;
    // A tagged title sits on a pill of its own.
    let ink = match tag {
        Some(t) => {
            let room = lines
                .iter()
                .map(|l| text_width(l, 12.0))
                .fold(0.0, f64::max)
                * 1.08
                + 16.0;
            let _ = write!(
                out,
                r#"<rect class="p-pill" x="{}" y="{}" width="{}" height="{}" rx="{}" style="fill:{}"/>"#,
                num((w - room) / 2.0),
                num(top - 3.0),
                num(room),
                num(lines.len() as f64 * 16.0 + 6.0),
                num((lines.len() as f64 * 16.0 + 6.0).min(18.0) / 2.0 + 1.0),
                t.fill.css()
            );
            format!(r#" style="fill:{}""#, tag_ink(&t))
        }
        None => ink.to_string(),
    };
    for (i, line) in lines.iter().enumerate() {
        let _ = write!(
            out,
            r#"<text class="block-t" x="{}" y="{}"{ink}>{}</text>"#,
            num(w / 2.0),
            num(top + i as f64 * 16.0 + 12.0),
            esc(line)
        );
    }
    for pin in n.pins.iter().take(named) {
        let Some(a) = pin.anchors.first() else {
            continue;
        };
        let (dx, dy, anchor) = match a.dir {
            Dir::Left => (4.0, 3.0, "start"),
            Dir::Right => (-4.0, 3.0, "end"),
            Dir::Up => (0.0, 11.0, "middle"),
            Dir::Down => (0.0, -5.0, "middle"),
        };
        let _ = write!(
            out,
            r#"<text class="block-pin" x="{}" y="{}" text-anchor="{anchor}"{ink}>{}</text>"#,
            num(a.pos.x + dx),
            num(a.pos.y + dy),
            esc(&pin.name)
        );
    }
}

/// The sheath, its name, and `#n` outside it beside each pin.
fn write_cable(
    out: &mut String,
    theme: Theme,
    n: &Node,
    name: Option<&str>,
    (cores, hidden): (&[u32], &[bool]),
    turns: u8,
) {
    let (w, h) = (n.size.w, n.size.h);
    if theme == Theme::Standard {
        let _ = write!(
            out,
            r#"<text class="p-id" x="0" y="-6">{}</text>"#,
            esc(n.id.as_str())
        );
    }
    let _ = write!(
        out,
        r#"<rect class="body" x="0" y="0" width="{}" height="{}"/>"#,
        num(w),
        num(h)
    );
    if let Some(name) = name {
        let (x, y) = (num(w / 2.0), num(h / 2.0));
        let spin = if turns % 2 == 1 {
            format!(r#" transform="rotate(-90 {x} {y})""#)
        } else {
            String::new()
        };
        let _ = write!(
            out,
            r#"<text class="cable-name" x="{x}" y="{y}"{spin}>{}</text>"#,
            esc(name)
        );
    }
    // Cores closer than usual get smaller numbers, so that they do not run together.
    let across = if turns % 2 == 1 { w } else { h };
    let class = if across < cores.len() as f64 * 16.0 {
        "core-n tight"
    } else {
        "core-n"
    };
    for (i, pin) in n.pins.iter().enumerate() {
        let Some(a) = pin.anchors.first() else {
            continue;
        };
        if hidden[i / 2] {
            continue;
        }
        let (dx, dy, anchor) = match a.dir {
            Dir::Left => (-3.0, -3.0, "end"),
            Dir::Right => (3.0, -3.0, "start"),
            Dir::Up => (2.0, -3.0, "start"),
            Dir::Down => (2.0, 10.0, "start"),
        };
        let _ = write!(
            out,
            r#"<text class="{class}" x="{}" y="{}" text-anchor="{anchor}">#{}</text>"#,
            num(a.pos.x + dx),
            num(a.pos.y + dy),
            cores[i / 2]
        );
    }
}

/// A free wire end: its text, centred, over an invisible box to drag it by.
fn write_end(out: &mut String, n: &Node, text: &str) {
    let (w, h) = (n.size.w, n.size.h);
    let _ = write!(
        out,
        r#"<rect class="body" x="0" y="0" width="{}" height="{}" rx="2"/>"#,
        num(w),
        num(h)
    );
    let lines: Vec<&str> = text.lines().collect();
    let top = (h - lines.len() as f64 * 14.0) / 2.0;
    for (i, line) in lines.iter().enumerate() {
        let _ = write!(
            out,
            r#"<text class="end-t" x="{}" y="{}">{}</text>"#,
            num(w / 2.0),
            num(top + i as f64 * 14.0 + 11.0),
            esc(line)
        );
    }
}

fn write_connector(out: &mut String, n: &Node, c: &Connector) {
    let g = &c.geom;
    let (w, h) = (g.size.w, g.size.h);
    let _ = write!(
        out,
        r#"<rect class="body" x="0" y="0" width="{}" height="{}" rx="4"/>"#,
        num(w),
        num(h)
    );
    let _ = write!(
        out,
        r#"<path class="header" d="M0,4 a4,4 0 0 1 4,-4 h{} a4,4 0 0 1 4,4 v{} h-{} z"/>"#,
        num(w - 8.0),
        num(g.header_h - 4.0),
        num(w)
    );
    let _ = write!(
        out,
        r#"<text class="c-id" x="8" y="15">{}</text>"#,
        esc(n.id.as_str())
    );
    if let Some(name) = &c.name {
        let _ = write!(
            out,
            r#"<text class="c-name" x="8" y="28">{}</text>"#,
            esc(name)
        );
    }

    // Cavity face grid, mirrored for rear view.
    let _ = write!(out, r#"<g class="face">"#);
    for row in 0..c.rows {
        for col in 0..c.cols {
            let x = g.face.x + f64::from(col) * g.cell;
            let y = g.face.y + f64::from(row) * g.cell;
            match c.drawn_cell(row, col) {
                Some(p) => {
                    let name = &n.pins[p.0].name;
                    let _ = write!(
                        out,
                        r#"<rect class="cav" x="{}" y="{}" width="{c}" height="{c}"/><text class="cav-t" x="{}" y="{}">{}</text>"#,
                        num(x),
                        num(y),
                        num(x + g.cell / 2.0),
                        num(y + g.cell / 2.0 + 2.5),
                        esc(name),
                        c = num(g.cell)
                    );
                }
                None => {
                    let _ = write!(
                        out,
                        r#"<rect class="cav empty" x="{}" y="{}" width="{c}" height="{c}"/>"#,
                        num(x),
                        num(y),
                        c = num(g.cell)
                    );
                }
            }
        }
    }
    let caption = match c.view {
        ConnectorView::Mating => "MATING VIEW",
        ConnectorView::Rear => "REAR VIEW · wire side",
    };
    let _ = write!(
        out,
        r#"</g><text class="view-cap" x="{}" y="{}">{caption}</text>"#,
        num(w / 2.0),
        num(g.caption_y)
    );

    // Pin list.
    for (i, pin) in n.pins.iter().enumerate() {
        let y = g.rows_top + i as f64 * g.row_h;
        if i % 2 == 1 {
            let _ = write!(
                out,
                r#"<rect class="row-alt" x="1" y="{}" width="{}" height="{}"/>"#,
                num(y),
                num(w - 2.0),
                num(g.row_h)
            );
        }
        let ty = num(g.row_center(i) + 4.0);
        let _ = write!(
            out,
            r#"<text class="pin-n" x="{}" y="{ty}">{}</text>"#,
            num(g.name_x),
            esc(&pin.name)
        );
        if let Some(l) = &pin.label {
            let _ = write!(
                out,
                r#"<text class="pin-l" x="{}" y="{ty}">{}</text>"#,
                num(g.label_x),
                esc(l)
            );
        }
        for a in &pin.anchors {
            let _ = write!(
                out,
                r#"<circle class="pin-dot" cx="{}" cy="{}" r="2"/>"#,
                num(a.pos.x),
                num(a.pos.y)
            );
        }
    }
    let _ = write!(
        out,
        r#"<line class="rows-sep" x1="0" y1="{y}" x2="{}" y2="{y}"/>"#,
        num(w),
        y = num(g.rows_top)
    );
}

/// A `style face` connector: just the cavities, each showing its label or pin name.
fn write_face(out: &mut String, n: &Node, c: &Connector, f: FaceStyle) {
    let (w, h) = (n.size.w, n.size.h);
    if let Some(key) = f.key {
        let y = if key == Dir::Up { -9.0 } else { h };
        let _ = write!(
            out,
            r#"<rect class="face-key" x="{}" y="{}" width="20" height="9"/>"#,
            num(w / 2.0 - 10.0),
            num(y)
        );
    }
    if let Some(shell) = f.shell {
        let (x0, x1, y0, y1) = (-12.0, w + 12.0, -12.0, h + 12.0);
        // A trapezoid narrows toward the bottom.
        let slant = match shell {
            Shell::Box => 0.0,
            Shell::Trapezoid => 14.0,
        };
        let _ = write!(
            out,
            r#"<path class="body shell" d="M{},{}L{},{}L{},{}L{},{}Z"/>"#,
            num(x0 - slant),
            num(y0),
            num(x1 + slant),
            num(y0),
            num(x1),
            num(y1),
            num(x0),
            num(y1)
        );
    }
    for row in 0..c.rows {
        for col in 0..c.cols {
            let x = f64::from(col) * f.cell.w;
            let y = f64::from(row) * f.cell.h;
            match f.style {
                FaceKind::Pads => {
                    write_pad(out, n, c, f, row, col);
                    continue;
                }
                FaceKind::Terminals => {
                    write_terminal(out, n, c, f, row, col);
                    continue;
                }
                FaceKind::Cavities => {}
            }
            let _ = write!(
                out,
                r#"<rect class="body face-cell" x="{}" y="{}" width="{}" height="{}"/>"#,
                num(x),
                num(y),
                num(f.cell.w),
                num(f.cell.h)
            );
            if let Some(p) = c.drawn_cell(row, col) {
                let pin = &n.pins[p.0];
                let _ = write!(
                    out,
                    r#"<text class="face-t" x="{}" y="{}">{}</text>"#,
                    num(x + f.cell.w / 2.0),
                    num(y + f.cell.h / 2.0 + 4.0),
                    esc(pin.label.as_deref().unwrap_or(&pin.name))
                );
            }
        }
    }
    if c.view == ConnectorView::Rear {
        let _ = write!(
            out,
            r#"<text class="view-cap" x="{}" y="-12">REAR VIEW · wire side</text>"#,
            num(w / 2.0)
        );
    }
}

/// A round solder pad with a hole, square for the first pin. Its label sits on the side the
/// wire does not use.
fn write_pad(out: &mut String, n: &Node, c: &Connector, f: FaceStyle, row: u32, col: u32) {
    let Some(p) = c.drawn_cell(row, col) else {
        return;
    };
    let pin = &n.pins[p.0];
    let (cx, cy) = (
        (f64::from(col) + 0.5) * f.cell.w,
        (f64::from(row) + 0.5) * f.cell.h,
    );
    let r = f.cell.w.min(f.cell.h) * 0.36;
    // A lead from the pad to where the wire starts.
    if let Some(a) = pin.anchors.first() {
        let _ = write!(
            out,
            r#"<line class="lead" x1="{}" y1="{}" x2="{}" y2="{}"/>"#,
            num(cx),
            num(cy),
            num(a.pos.x),
            num(a.pos.y)
        );
    }
    if p.0 == 0 {
        let _ = write!(
            out,
            r#"<rect class="body pad" x="{}" y="{}" width="{}" height="{}"/>"#,
            num(cx - r),
            num(cy - r),
            num(r * 2.0),
            num(r * 2.0)
        );
    } else {
        let _ = write!(
            out,
            r#"<circle class="body pad" cx="{}" cy="{}" r="{}"/>"#,
            num(cx),
            num(cy),
            num(r)
        );
    }
    let _ = write!(
        out,
        r#"<circle class="hole" cx="{}" cy="{}" r="{}"/>"#,
        num(cx),
        num(cy),
        num(r * 0.45)
    );
    if let Some(label) = &pin.label {
        let below = pin.anchors.first().is_some_and(|a| a.dir == Dir::Up);
        match pad_label_spot(c, f, row, col, below, label) {
            PadLabel::Beside { x, y, .. } => {
                let _ = write!(
                    out,
                    r#"<text class="pad-t" x="{}" y="{}">{}</text>"#,
                    num(x),
                    num(y),
                    esc(label)
                );
            }
            PadLabel::Outside { x, y, end, .. } => {
                let _ = write!(
                    out,
                    r#"<text class="pad-t pad-v{}" x="{}" y="{}" transform="rotate(-90 {} {})">{}</text>"#,
                    if end { " pad-e" } else { "" },
                    num(x),
                    num(y),
                    num(x),
                    num(y),
                    esc(label)
                );
            }
        }
    }
}

/// Where the label of the pad at (`row`, `col`) is written, relative to the connector.
pub(crate) enum PadLabel {
    /// Level, centred on the pad, on the side its wire does not use.
    Beside { x: f64, y: f64, rect: Rect },
    /// Turned to read bottom to top, beyond the end row, just right of the wire. `end`: the
    /// text ends at `y` (bottom row) instead of starting there.
    Outside {
        x: f64,
        y: f64,
        end: bool,
        rect: Rect,
    },
}

impl PadLabel {
    pub(crate) fn rect(&self) -> Rect {
        match self {
            PadLabel::Beside { rect, .. } | PadLabel::Outside { rect, .. } => *rect,
        }
    }
}

/// `below`: the wire leaves upward, so a label beside the pad goes under it.
pub(crate) fn pad_label_spot(
    c: &Connector,
    f: FaceStyle,
    row: u32,
    col: u32,
    below: bool,
    label: &str,
) -> PadLabel {
    let (cx, cy) = (
        (f64::from(col) + 0.5) * f.cell.w,
        (f64::from(row) + 0.5) * f.cell.h,
    );
    let r = f.cell.w.min(f.cell.h) * 0.36;
    let len = pad_label_len(label);
    let outer = f.labels_outside && (row == 0 || row + 1 == c.rows);
    if !outer {
        let y = if below { cy + r + 11.0 } else { cy - r - 4.0 };
        let rect = Rect {
            x: cx - len / 2.0,
            y: y - 8.0,
            w: len,
            h: 10.0,
        };
        return PadLabel::Beside { x: cx, y, rect };
    }
    let x = cx + 10.0;
    if row == 0 {
        let y = cy - r - 3.0;
        let rect = Rect {
            x: x - 8.0,
            y: y - len,
            w: 10.0,
            h: len,
        };
        PadLabel::Outside {
            x,
            y,
            end: false,
            rect,
        }
    } else {
        let y = cy + r + 3.0;
        let rect = Rect {
            x: x - 8.0,
            y,
            w: 10.0,
            h: len,
        };
        PadLabel::Outside {
            x,
            y,
            end: true,
            rect,
        }
    }
}

/// One screw terminal: a screw above and below its number.
fn write_terminal(out: &mut String, n: &Node, c: &Connector, f: FaceStyle, row: u32, col: u32) {
    let (x, y) = (f64::from(col) * f.cell.w, f64::from(row) * f.cell.h);
    let (w, h) = (f.cell.w, f.cell.h);
    let _ = write!(
        out,
        r#"<rect class="body terminal" x="{}" y="{}" width="{}" height="{}"/>"#,
        num(x),
        num(y),
        num(w),
        num(h)
    );
    for line in [y + h * 0.36, y + h * 0.64] {
        let _ = write!(
            out,
            r#"<line class="lead" x1="{}" y1="{}" x2="{}" y2="{}"/>"#,
            num(x),
            num(line),
            num(x + w),
            num(line)
        );
    }
    let r = (w * 0.28).min(h * 0.14);
    for cy in [y + h * 0.18, y + h * 0.82] {
        let (cx, d) = (x + w / 2.0, r * 0.7);
        let _ = write!(
            out,
            r#"<circle class="screw" cx="{}" cy="{}" r="{}"/><line class="slot" x1="{}" y1="{}" x2="{}" y2="{}"/>"#,
            num(cx),
            num(cy),
            num(r),
            num(cx - d),
            num(cy + d),
            num(cx + d),
            num(cy - d)
        );
    }
    if let Some(p) = c.drawn_cell(row, col) {
        let pin = &n.pins[p.0];
        let _ = write!(
            out,
            r#"<text class="face-t" x="{}" y="{}">{}</text>"#,
            num(x + w / 2.0),
            num(y + h / 2.0 + 4.0),
            esc(pin.label.as_deref().unwrap_or(&pin.name))
        );
    }
}

/// Baseline point of a part's label, relative to the node, and its `text-anchor`.
pub(crate) fn part_label_spot(n: &Node, p: &Part) -> (f64, f64, &'static str) {
    let (w, h) = (n.size.w, n.size.h);
    match p.label_side {
        None => (0.0, h + 14.0, "start"),
        Some(Dir::Down) => (w / 2.0, h + 14.0, "middle"),
        Some(Dir::Up) => (w / 2.0, -9.0, "middle"),
        Some(Dir::Left) => (-4.0, h / 2.0 + 4.0, "end"),
        Some(Dir::Right) => (w + 4.0, h / 2.0 + 4.0, "start"),
    }
}

/// Lettering on a pill: black on a light fill, white on a dark one, unless `tag_color` says.
fn tag_ink(t: &Tag) -> String {
    match t.ink {
        Some(c) => c.css(),
        None if t.fill.is_dark() => "#fff".into(),
        None => "#111".into(),
    }
}

/// Font size of the lettering on a pill.
pub(crate) const TAG_FONT: f64 = 11.0;

/// The pill of a tagged part label, relative to the part, and where its lettering starts.
pub(crate) fn part_tag_spot(
    d: &Diagram,
    n: &Node,
    p: &Part,
    label: &str,
) -> (Rect, f64, f64, &'static str) {
    let (x, mut y, anchor) = part_label_spot(n, p);
    // Clear of the part's ID, which the standard theme writes above it.
    if d.theme == Theme::Standard && p.label_side == Some(Dir::Up) {
        y -= 12.0;
    }
    let w = (text_width(label, TAG_FONT) * 1.05 + 14.0).ceil();
    let (left, text_x, text_anchor) = match anchor {
        "end" => (x - w, x - 7.0, "end"),
        "middle" => (x - w / 2.0, x, "middle"),
        _ => (x, x + 7.0, "start"),
    };
    let pill = Rect {
        x: left,
        y: y - 13.0,
        w,
        h: 18.0,
    };
    (pill, text_x, y, text_anchor)
}

fn write_part(out: &mut String, d: &Diagram, n: &Node, p: &Part) {
    let (w, h) = (n.size.w, n.size.h);
    // Dot-sized helpers and background outlines carry no ID, and small parts have no room for pin names.
    if !p.back && !p.def.is_empty() && (w >= 16.0 || h >= 16.0) {
        let _ = write!(
            out,
            r#"<text class="p-id" x="0" y="-6">{}</text>"#,
            esc(n.id.as_str())
        );
    }
    let pin_names = w >= 32.0 && h >= 32.0;
    // The artwork is turned as a whole; all text stays upright.
    let (aw, ah) = (p.unturned.w, p.unturned.h);
    let turned = match p.turns {
        1 => Some((ah, 0.0)),
        2 => Some((aw, ah)),
        3 => Some((0.0, aw)),
        _ => None,
    };
    if let Some((x, y)) = turned {
        let _ = write!(
            out,
            r#"<g transform="translate({},{}) rotate({})">"#,
            num(x),
            num(y),
            u32::from(p.turns) * 90
        );
    }
    match p.symbol {
        Some(a) => {
            let _ = write!(
                out,
                r#"<image href="{}" x="0" y="0" width="{}" height="{}" preserveAspectRatio="xMidYMid meet"/>"#,
                data_uri(d, a),
                num(aw),
                num(ah)
            );
        }
        None => {
            let _ = write!(
                out,
                r#"<rect class="body" x="0" y="0" width="{}" height="{}" rx="3"/><text class="p-def" x="{}" y="{}">{}</text>"#,
                num(aw),
                num(ah),
                num(aw / 2.0),
                num(ah / 2.0 + 4.0),
                esc(&p.def)
            );
        }
    }
    if turned.is_some() {
        out.push_str("</g>");
    }
    if let Some(t) = &p.text {
        let _ = write!(
            out,
            r#"<text class="p-text" x="{}" y="{}">{}</text>"#,
            num(w / 2.0),
            num(h / 2.0 + 4.0),
            esc(t)
        );
    }
    for pin in &n.pins {
        for a in &pin.anchors {
            // Pin name sits just inside the part, away from the exit direction.
            let (dx, dy, anchor) = match a.dir {
                Dir::Left => (4.0, 3.0, "start"),
                Dir::Right => (-4.0, 3.0, "end"),
                Dir::Up => (0.0, 11.0, "middle"),
                Dir::Down => (0.0, -5.0, "middle"),
            };
            let _ = write!(
                out,
                r#"<circle class="pin-dot" cx="{}" cy="{}" r="2"/>"#,
                num(a.pos.x),
                num(a.pos.y)
            );
            if pin_names {
                let _ = write!(
                    out,
                    r#"<text class="pp-n" x="{}" y="{}" text-anchor="{anchor}">{}</text>"#,
                    num(a.pos.x + dx),
                    num(a.pos.y + dy),
                    esc(&pin.name)
                );
            }
        }
    }
    if let (Some(l), Some(tag)) = (&n.label, &p.tag) {
        let (pill, x, y, anchor) = part_tag_spot(d, n, p, l);
        let _ = write!(
            out,
            r#"<rect class="p-pill" x="{}" y="{}" width="{}" height="{}" rx="{}" style="fill:{}"/><text class="p-tag" x="{}" y="{}" style="fill:{};text-anchor:{anchor}">{}</text>"#,
            num(pill.x),
            num(pill.y),
            num(pill.w),
            num(pill.h),
            num(pill.h / 2.0),
            tag.fill.css(),
            num(x),
            num(y),
            tag_ink(tag),
            esc(l)
        );
    } else if let Some(l) = &n.label {
        let (x, y, anchor) = part_label_spot(n, p);
        let above = if p.label_side == Some(Dir::Up) {
            " above"
        } else {
            ""
        };
        let _ = write!(
            out,
            r#"<text class="p-label{above}" x="{}" y="{}" style="text-anchor:{anchor}">{}</text>"#,
            num(x),
            num(y),
            esc(l)
        );
    }
}

fn write_note(out: &mut String, i: usize, n: &Note, pos: Point) {
    let kind = match n.kind {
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
    };
    let _ = write!(
        out,
        r#"<g class="note {kind}" data-idx="{i}" data-id="{}" transform="translate({},{})"><rect class="note-box" x="0" y="0" width="{}" height="{}" rx="4"/>"#,
        esc(n.id.as_str()),
        num(pos.x),
        num(pos.y),
        num(n.size.w),
        num(n.size.h)
    );
    if let Some(t) = &n.table {
        write_table(out, t, n.style.size);
        out.push_str("</g>\n");
        return;
    }
    if let Some(lg) = &n.legend {
        write_legend(out, lg);
        out.push_str("</g>\n");
        return;
    }
    if let (NoteKind::Tag, Some(tag)) = (n.kind, &n.tag) {
        let (w, h) = (n.size.w, n.size.h);
        let _ = write!(
            out,
            r#"<rect class="p-pill" x="0" y="0" width="{}" height="{}" rx="{}" style="fill:{}"/>"#,
            num(w),
            num(h),
            num((h / 2.0).min(14.0)),
            tag.fill.css()
        );
        let size = n.style.size.unwrap_or(n.kind.font_size());
        let ink = tag_ink(tag);
        let lines: Vec<&str> = n.text.lines().collect();
        let line_h = size * 1.27;
        let top = (h - lines.len() as f64 * line_h) / 2.0;
        for (k, line) in lines.iter().enumerate() {
            let _ = write!(
                out,
                r#"<text class="p-tag" x="{}" y="{}" style="fill:{ink};font-size:{}px;text-anchor:middle">{}</text>"#,
                num(w / 2.0),
                num(top + k as f64 * line_h + size * 0.9),
                num(size),
                esc(line)
            );
        }
        out.push_str("</g>\n");
        return;
    }
    let style = &n.style;
    let scale = style.size.map_or(1.0, |s| s / n.kind.font_size());
    let (_, line_h, _, _) = n.kind.metrics();
    let line_h = line_h * scale;
    // The box before turning: the lettering is laid out in it.
    let (w, h) = if style.turns % 2 == 1 {
        (n.size.h, n.size.w)
    } else {
        (n.size.w, n.size.h)
    };
    let turned = match style.turns {
        1 => Some((h, 0.0)),
        2 => Some((w, h)),
        3 => Some((0.0, w)),
        _ => None,
    };
    if let Some((x, y)) = turned {
        let _ = write!(
            out,
            r#"<g transform="translate({},{}) rotate({})">"#,
            num(x),
            num(y),
            u32::from(style.turns) * 90
        );
    }
    // Lower the first baseline along with a larger font.
    let grow = (scale - 1.0) * n.kind.font_size();
    let (left, ty) = match n.kind {
        NoteKind::Info | NoteKind::Warning | NoteKind::Danger => (40.0, 24.0 + grow),
        // Tables are drawn above.
        NoteKind::Text | NoteKind::Table | NoteKind::Tag | NoteKind::Legend => (0.0, 12.0 * scale),
        NoteKind::Heading | NoteKind::Subheading => (0.0, line_h - 6.0 * scale),
        NoteKind::Boxed => (8.0, 17.0 + grow),
        NoteKind::Caution => (8.0, 56.0 + grow),
    };
    let centred = matches!(n.kind, NoteKind::Heading | NoteKind::Subheading);
    let align = style
        .align
        .unwrap_or(if centred { Align::Center } else { Align::Left });
    let (tx, anchor) = match align {
        Align::Left => (left, "start"),
        Align::Center => (w / 2.0, "middle"),
        Align::Right => (w - left.min(8.0), "end"),
    };
    let mut css = String::new();
    if style.align.is_some() {
        let _ = write!(css, "text-anchor:{anchor};");
    }
    if let Some(s) = style.size {
        let _ = write!(css, "font-size:{}px;", num(s));
    }
    if let Some(b) = style.bold {
        let _ = write!(css, "font-weight:{};", if b { 700 } else { 400 });
    }
    if style.italic {
        css.push_str("font-style:italic;");
    }
    if let Some(c) = style.color {
        let _ = write!(css, "fill:{};", c.css());
    }
    let css = if css.is_empty() {
        css
    } else {
        format!(r#" style="{css}""#)
    };
    match n.kind {
        NoteKind::Text
        | NoteKind::Heading
        | NoteKind::Subheading
        | NoteKind::Boxed
        | NoteKind::Tag
        | NoteKind::Legend => {}
        NoteKind::Caution => out.push_str(r#"<path class="caution-icon" d="M22,8 L36,34 L8,34 Z"/><text class="caution-glyph" x="22" y="31">!</text>"#),
        NoteKind::Info => out.push_str(r#"<circle class="note-icon" cx="20" cy="22" r="9"/><text class="note-glyph" x="20" y="26">i</text>"#),
        _ => out.push_str(r#"<path class="note-icon" d="M20,11 L30,29 L10,29 Z"/><text class="note-glyph" x="20" y="27">!</text>"#),
    }
    for (k, line) in n.text.lines().enumerate() {
        let _ = write!(
            out,
            r#"<text class="note-t" x="{}" y="{}"{css}>{}</text>"#,
            num(tx),
            num(ty + k as f64 * line_h),
            esc(line)
        );
    }
    if turned.is_some() {
        out.push_str("</g>");
    }
    out.push_str("</g>\n");
}

/// A legend: a title, then a sample of each wire colour with its meaning.
fn write_legend(out: &mut String, lg: &wl_core::ir::Legend) {
    let mut y = 6.0;
    if let Some(t) = &lg.title {
        let _ = write!(
            out,
            r#"<text class="note-t lg-title" x="8" y="18">{}</text>"#,
            esc(t)
        );
        y = 26.0;
    }
    for (c, text) in &lg.rows {
        let cy = y + 10.0;
        let light = c.base.is_light() || c.stripe.is_some_and(|s| s.is_light());
        if light {
            let _ = write!(
                out,
                r#"<line class="lg-line lg-outline" x1="8" y1="{cy}" x2="44" y2="{cy}"/>"#,
                cy = num(cy)
            );
        }
        let _ = write!(
            out,
            r#"<line class="lg-line" x1="8" y1="{cy}" x2="44" y2="{cy}" stroke="{}"/>"#,
            c.base.css(),
            cy = num(cy)
        );
        if let Some(st) = c.stripe {
            let _ = write!(
                out,
                r#"<line class="lg-line lg-stripe" x1="8" y1="{cy}" x2="44" y2="{cy}" stroke="{}"/>"#,
                st.css(),
                cy = num(cy)
            );
        }
        let _ = write!(
            out,
            r#"<text class="note-t lg-text" x="52" y="{}">{}</text>"#,
            num(cy + 4.0),
            esc(text)
        );
        y += 20.0;
    }
}

/// The cells of a table, each with its text centred.
fn write_table(out: &mut String, t: &Table, size: Option<f64>) {
    let font = size.unwrap_or(11.0);
    let line = font + 3.0;
    let mut y = 0.0;
    for (r, (row, &h)) in t.rows.iter().zip(&t.heights).enumerate() {
        let head = t.header && r == 0;
        let mut x = 0.0;
        for (cell, &w) in row.iter().zip(&t.widths) {
            let _ = write!(
                out,
                r#"<rect class="{}" x="{}" y="{}" width="{}" height="{}"/>"#,
                if head { "cell head" } else { "cell" },
                num(x),
                num(y),
                num(w),
                num(h)
            );
            let lines: Vec<&str> = cell.lines().collect();
            let top = y + (h - lines.len() as f64 * line) / 2.0;
            for (k, text) in lines.iter().enumerate() {
                let _ = write!(
                    out,
                    r#"<text class="{}" x="{}" y="{}" style="font-size:{}px">{}</text>"#,
                    if head { "cell-t head" } else { "cell-t" },
                    num(x + w / 2.0),
                    num(top + k as f64 * line + font - 0.5),
                    num(font),
                    esc(text)
                );
            }
            x += w;
        }
        y += h;
    }
}

/// `style side`: a full-height logo column, centred title and subtitle, then the fields.
fn write_side_title(out: &mut String, d: &Diagram, t: &TitleBlock) {
    let (w, h) = (TITLE_BLOCK.w, TITLE_BLOCK.h);
    let mut left = 0.0;
    if let Some(logo) = t.logo {
        left = 120.0;
        let _ = write!(
            out,
            r#"<image href="{}" x="8" y="8" width="104" height="{}" preserveAspectRatio="xMidYMid meet"/>"#,
            data_uri(d, logo),
            num(h - 16.0)
        );
    }
    let mid = left + (w - left) / 2.0;
    let room = w - left - 16.0;
    let mut centred = |class: &str, y: f64, font: f64, text: &str| {
        let _ = write!(
            out,
            r#"<text class="{class}" x="{}" y="{y}" style="text-anchor:middle"{}>{}</text>"#,
            num(mid),
            fit_attr(text, font, room, true),
            esc(text)
        );
    };
    centred("tb-title", 30.0, 16.0, &t.title);
    if let Some(s) = &t.subtitle {
        centred("tb-sub", 48.0, 12.0, s);
    }
    if let Some(c) = &t.customer {
        let y = if t.subtitle.is_some() { 64.0 } else { 50.0 };
        centred("tb-sub", y, 12.0, c);
    }
    // A status needs a third row, so the other two move up.
    let [first, second, third] = if t.status.is_some() {
        [82.0, 97.0, 112.0]
    } else {
        [84.0, 104.0, 104.0]
    };
    let fields = [
        ("Date", &t.date, 0.0, first),
        ("Schematic version", &t.version, 0.0, second),
        ("Status", &t.status, 0.0, third),
        ("Page", &t.page, 175.0, third),
        ("Author", &t.author, 175.0, first),
    ];
    for (cap, val, dx, y) in fields {
        if let Some(v) = val {
            let _ = write!(
                out,
                r#"<text class="tb-val tb-field" x="{}" y="{y}">{cap}: {}</text>"#,
                num(left + 12.0 + dx),
                esc(v)
            );
        }
    }
}

/// `textLength` attributes that squeeze `text` into `room` px when it would overflow.
fn fit_attr(text: &str, font: f64, room: f64, bold: bool) -> String {
    let est = wl_core::geom::text_width(text, font) * if bold { 1.08 } else { 1.0 };
    if est > room {
        format!(
            r#" textLength="{}" lengthAdjust="spacingAndGlyphs""#,
            num(room)
        )
    } else {
        String::new()
    }
}

/// `style banner`: a band across the top of the sheet with the title centred in it.
fn write_banner(out: &mut String, d: &Diagram, t: &TitleBlock, page: usize) {
    let sheet = d.sheet.size_px();
    let top = d.page_top(page);
    let fill = t.fill.map_or_else(|| "#1e6fd9".to_string(), |c| c.css());
    let ink = t.ink.map_or_else(
        || {
            if t.fill.is_none_or(|c| c.is_dark()) {
                "#fff".to_string()
            } else {
                "#111".to_string()
            }
        },
        |c| c.css(),
    );
    let _ = write!(
        out,
        r#"<g class="title-banner" data-page="{page}" style="fill:{ink}"><rect class="tb-band" x="0" y="{}" width="{}" height="{}" style="fill:{fill}"/>"#,
        num(top),
        num(sheet.w),
        num(BANNER_H)
    );
    let fields: Vec<&String> = [&t.version, &t.date, &t.author, &t.page]
        .into_iter()
        .flatten()
        .collect();
    let side = if fields.is_empty() { 24.0 } else { 220.0 };
    let room = sheet.w - 2.0 * side;
    let (title_y, sub_y) = if t.subtitle.is_some() || t.customer.is_some() {
        (30.0, 47.0)
    } else {
        (36.0, 0.0)
    };
    let _ = write!(
        out,
        r#"<text class="tb-banner" x="{}" y="{}"{}>{}</text>"#,
        num(sheet.w / 2.0),
        num(top + title_y),
        fit_attr(&t.title, 24.0, room, true),
        esc(&t.title)
    );
    let sub = [&t.subtitle, &t.customer]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" · ");
    if !sub.is_empty() {
        let _ = write!(
            out,
            r#"<text class="tb-banner-sub" x="{}" y="{}"{}>{}</text>"#,
            num(sheet.w / 2.0),
            num(top + sub_y),
            fit_attr(&sub, 12.0, room, false),
            esc(&sub)
        );
    }
    if !fields.is_empty() {
        let line = fields
            .iter()
            .map(|f| f.as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        let _ = write!(
            out,
            r#"<text class="tb-banner-sub" x="{}" y="{}" style="text-anchor:end">{}</text>"#,
            num(sheet.w - 20.0),
            num(top + 33.0),
            esc(&line)
        );
    }
    out.push_str("</g>\n");
}

fn write_title_block(out: &mut String, d: &Diagram, t: &TitleBlock, pos: Point, page: usize) {
    if t.banner {
        write_banner(out, d, t, page);
        return;
    }
    let (w, h) = (TITLE_BLOCK.w, TITLE_BLOCK.h);
    let _ = write!(
        out,
        r#"<g {} data-page="{page}" transform="translate({},{})"><rect class="tb-box" x="0" y="0" width="{}" height="{}"/>"#,
        // Dragging the first sheet's block moves them all.
        if page == 0 {
            r#"id="wl-title" class="title-block""#
        } else {
            r#"class="title-copy""#
        },
        num(pos.x),
        num(pos.y),
        num(w),
        num(h)
    );
    if t.side_logo {
        write_side_title(out, d, t);
        out.push_str("</g>\n");
        return;
    }
    let text_x = if let Some(logo) = t.logo {
        let _ = write!(
            out,
            r#"<image href="{}" x="8" y="8" width="84" height="48" preserveAspectRatio="xMidYMid meet"/><line class="tb-line" x1="100" y1="0" x2="100" y2="64"/>"#,
            data_uri(d, logo)
        );
        110.0
    } else {
        10.0
    };
    let room = w - text_x - 10.0;
    // With three lines of heading they sit closer together.
    let [title_y, sub_y] = if t.customer.is_some() {
        [22, 40]
    } else {
        [26, 46]
    };
    if let Some(c) = &t.customer {
        let _ = write!(
            out,
            r#"<text class="tb-sub" x="{}" y="{}"{}>{}</text>"#,
            num(text_x),
            if t.subtitle.is_some() { 56 } else { 44 },
            fit_attr(c, 12.0, room, false),
            esc(c)
        );
    }
    let _ = write!(
        out,
        r#"<text class="tb-title" x="{}" y="{title_y}"{}>{}</text>"#,
        num(text_x),
        fit_attr(&t.title, 16.0, room, true),
        esc(&t.title)
    );
    if let Some(s) = &t.subtitle {
        let _ = write!(
            out,
            r#"<text class="tb-sub" x="{}" y="{sub_y}"{}>{}</text>"#,
            num(text_x),
            fit_attr(s, 12.0, room, false),
            esc(s)
        );
    }
    let _ = write!(
        out,
        r#"<line class="tb-line" x1="0" y1="64" x2="{}" y2="64"/>"#,
        num(w)
    );
    let mut fields = vec![
        ("VERSION", &t.version),
        ("DATE", &t.date),
        ("PAGE", &t.page),
        ("AUTHOR", &t.author),
    ];
    if t.status.is_some() {
        fields.push(("STATUS", &t.status));
    }
    let cell = w / fields.len() as f64;
    for (k, (cap, val)) in fields.iter().enumerate() {
        let x = k as f64 * cell;
        if k > 0 {
            let _ = write!(
                out,
                r#"<line class="tb-line" x1="{x}" y1="64" x2="{x}" y2="{}"/>"#,
                num(h),
                x = num(x)
            );
        }
        let _ = write!(
            out,
            r#"<text class="tb-cap" x="{}" y="78">{cap}</text>"#,
            num(x + 8.0)
        );
        if let Some(v) = val {
            let _ = write!(
                out,
                r#"<text class="tb-val" x="{}" y="102"{}>{}</text>"#,
                num(x + 8.0),
                fit_attr(v, 12.0, cell - 16.0, false),
                esc(v)
            );
        }
    }
    out.push_str("</g>\n");
}
