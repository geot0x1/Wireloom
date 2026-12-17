//! Self-contained interactive HTML: the SVG, a JSON model of the geometry, and the viewer.

use serde::Serialize;
use wl_core::geom::Dir;
use wl_core::ir::{Diagram, Target};
use wl_layout::LayoutState;

use crate::svg::{esc, write_svg};
use crate::{Backend, RenderError, RenderInput};

const VIEWER_JS: &str = include_str!("../viewer/viewer.js");
const VIEWER_CSS: &str = include_str!("../viewer/viewer.css");

pub struct HtmlBackend;

impl Backend for HtmlBackend {
    fn id(&self) -> &'static str {
        "html"
    }

    fn extension(&self) -> &'static str {
        "html"
    }

    fn render(
        &self,
        input: &RenderInput<'_>,
        out: &mut dyn std::io::Write,
    ) -> Result<(), RenderError> {
        let d = input.diagram;
        let title = d
            .title
            .as_ref()
            .map_or(input.opts.fallback_title.as_str(), |t| t.title.as_str());
        let model = model_json(d, input.layout, &input.opts.layout_file_name);

        let mut svg = String::new();
        write_svg(&mut svg, d, input.layout);

        let mut html = String::with_capacity(svg.len() + VIEWER_JS.len() + 4096);
        html.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
        html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
        html.push_str("<meta name=\"generator\" content=\"wireloom\">\n");
        html.push_str(&format!("<title>{}</title>\n", esc(title)));
        html.push_str(&format!(
            "<style>\n@page {{ size: {}; margin: 0; }}\n{VIEWER_CSS}</style>\n</head>\n<body>\n",
            d.sheet.css_name()
        ));
        html.push_str(&format!(
            concat!(
                "<header id=\"wl-toolbar\">",
                "<span class=\"tb-name\">{}</span>",
                "<button id=\"wl-save\" title=\"Download the layout sidecar (Ctrl+S)\">Save layout</button>",
                "<button id=\"wl-fit\" title=\"Fit drawing to window (F)\">Fit</button>",
                "<button id=\"wl-sheet\" title=\"Show the sheet only (S)\">Sheet</button>",
                "<button id=\"wl-print\" title=\"Print or save as PDF\">Print</button>",
                "<span id=\"wl-status\"></span>",
                "<span class=\"tb-help\">drag parts (Alt: one piece of a module) · drag a wire segment to re-route, or at its knot to move the joint · double-click a wire to reset · wheel to zoom · drag background to pan</span>",
                "</header>\n<main id=\"wl-stage\">\n"
            ),
            esc(title)
        ));
        html.push_str(&svg);
        html.push_str("</main>\n<script type=\"application/json\" id=\"wl-model\">");
        // `</` cannot appear inside a script element.
        html.push_str(&model.replace("</", "<\\/"));
        html.push_str("</script>\n<script>\n");
        html.push_str(VIEWER_JS);
        html.push_str("</script>\n</body>\n</html>\n");
        out.write_all(html.as_bytes())?;
        Ok(())
    }
}

// ── model passed to viewer.js ───────────────────────────────────────────────

#[derive(Serialize)]
struct Model<'a> {
    schema: u32,
    file: &'a str,
    /// Installer theme: vertical wire labels stay upright.
    upright: bool,
    sheet: [f64; 2],
    /// Sheets stacked in `sheet`.
    pages: usize,
    /// `wire_crossings hop`: wires are paths with a bump over each crossing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    hop: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    buses: Vec<MBus>,
    /// Drag snapping pitch: wl_core::geom::GRID.
    grid: f64,
    nodes: Vec<MNode<'a>>,
    wires: Vec<MWire<'a>>,
    notes: Vec<MItem<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    frames: Vec<MFrame>,
    /// `[note, 0 for a node or 1 for a frame, its index]`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    leaders: Vec<[usize; 3]>,
    title: Option<[f64; 2]>,
}

#[derive(Serialize)]
struct MNode<'a> {
    id: &'a str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    /// Module instance this node moves with.
    #[serde(skip_serializing_if = "Option::is_none")]
    g: Option<usize>,
    /// A free wire end: it picks its anchor by the other pin, not the other node's centre.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    e: bool,
    /// Top of the node's sheet; the layout file counts from there.
    #[serde(skip_serializing_if = "is_zero")]
    py: f64,
    /// Anchors per pin: `[x, y, dir, stub]`.
    pins: Vec<Vec<(f64, f64, &'static str, f64)>>,
}

#[derive(Serialize)]
struct MWire<'a> {
    id: &'a str,
    /// `[node index, pin index]` per end.
    ends: [[usize; 2]; 2],
    /// Pin paths written into the layout file.
    paths: [String; 2],
    lane: f64,
    /// Corner radius of a rounded or curved wire; 0 for a sharp one drawn as a path to hop.
    #[serde(skip_serializing_if = "Option::is_none")]
    r: Option<f64>,
    /// Wires of one net never hop over each other.
    net: usize,
    /// The wire this one runs beside, and the gap.
    #[serde(skip_serializing_if = "Option::is_none")]
    follow: Option<usize>,
    #[serde(skip_serializing_if = "is_zero")]
    gap: f64,
    #[serde(rename = "labelAt", skip_serializing_if = "<[f64]>::is_empty")]
    label_at: &'a [f64],
    /// Saved label positions (`null`: automatic), as in the layout file's `label_pos`.
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    labels: &'a [Option<wl_layout::LabelPos>],
    manual: Option<Vec<[f64; 2]>>,
    #[serde(skip_serializing_if = "is_zero")]
    py: f64,
}

#[derive(Serialize)]
struct MBus {
    /// `[node index, pin index]` of each pin the bus feeds.
    members: Vec<[usize; 2]>,
    dir: &'static str,
}

#[derive(Serialize)]
struct MFrame {
    /// Member nodes, notes and frames.
    n: Vec<usize>,
    t: Vec<usize>,
    f: Vec<usize>,
    pad: f64,
    above: f64,
    below: f64,
    across: f64,
}

#[derive(Serialize)]
struct MItem<'a> {
    id: &'a str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    #[serde(skip_serializing_if = "is_zero")]
    py: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    g: Option<usize>,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn dir_name(d: Dir) -> &'static str {
    match d {
        Dir::Left => "left",
        Dir::Right => "right",
        Dir::Up => "up",
        Dir::Down => "down",
    }
}

/// JSON model consumed by viewer.js (also used by the Rust/JS parity test).
pub fn model_json(d: &Diagram, l: &LayoutState, file: &str) -> String {
    let sheet = d.sheet.size_px();
    let model = Model {
        schema: wl_layout::file::SCHEMA,
        file,
        upright: d.theme == wl_core::ir::Theme::Installer && !d.rotated_labels,
        sheet: [sheet.w, d.page_top(d.pages.len()) + sheet.h],
        pages: d.pages.len() + 1,
        hop: d.hop,
        buses: d
            .buses
            .iter()
            .map(|b| MBus {
                members: b.members.iter().map(|m| [m.node.0, m.pin.0]).collect(),
                dir: dir_name(b.dir),
            })
            .collect(),
        grid: wl_core::geom::GRID,
        nodes: d
            .nodes
            .iter()
            .zip(&l.nodes)
            .map(|(n, p)| MNode {
                id: n.id.as_str(),
                x: p.pos.x,
                y: p.pos.y,
                w: n.size.w,
                h: n.size.h,
                g: n.place.group,
                e: n.is_end(),
                py: d.page_top(n.place.page),
                pins: n
                    .pins
                    .iter()
                    .map(|pin| {
                        pin.anchors
                            .iter()
                            .map(|a| (a.pos.x, a.pos.y, dir_name(a.dir), a.stub))
                            .collect()
                    })
                    .collect(),
            })
            .collect(),
        wires: d
            .wires
            .iter()
            .zip(&l.wires)
            .map(|(w, r)| MWire {
                id: w.id.as_str(),
                ends: [
                    [w.ends[0].node.0, w.ends[0].pin.0],
                    [w.ends[1].node.0, w.ends[1].pin.0],
                ],
                paths: [d.pin_path(w.ends[0]), d.pin_path(w.ends[1])],
                lane: r.lane,
                r: crate::svg::corner_radius(w.line.corner).or(d.hop.then_some(0.0)),
                net: w.net.0,
                follow: w.follow.map(|f| f.0),
                gap: w.gap,
                label_at: &w.label_at,
                labels: &r.labels,
                manual: r
                    .manual
                    .as_ref()
                    .map(|b| b.iter().map(|p| [p.x, p.y]).collect()),
                py: d.page_top(d.wire_page(w)),
            })
            .collect(),
        notes: d
            .notes
            .iter()
            .zip(&l.notes)
            .map(|(n, p)| MItem {
                id: n.id.as_str(),
                x: p.pos.x,
                y: p.pos.y,
                w: n.size.w,
                h: n.size.h,
                py: d.page_top(n.place.page),
                g: n.place.group,
            })
            .collect(),
        frames: d
            .frames
            .iter()
            .map(|f| {
                let (above, below, across) = crate::decor::title_room(f);
                MFrame {
                    n: f.nodes.iter().map(|i| i.0).collect(),
                    t: f.notes.iter().map(|i| i.0).collect(),
                    f: f.frames.clone(),
                    pad: f.pad,
                    above,
                    below,
                    across,
                }
            })
            .collect(),
        leaders: d
            .notes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| match (n.attach, n.leader) {
                (Some(Target::Node(t)), Some(_)) => Some([i, 0, t.0]),
                (Some(Target::Frame(t)), Some(_)) => Some([i, 1, t]),
                _ => None,
            })
            .collect(),
        title: d
            .title
            .as_ref()
            .map(|_| [l.title_block.pos.x, l.title_block.pos.y]),
    };
    serde_json::to_string(&model).expect("model serializes")
}
