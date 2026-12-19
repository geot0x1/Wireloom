//! Validated netlist IR. Every cross-reference is a resolved index; every placeable or routable
//! element has a stable [`ElemId`] that keys the `.layout.json` sidecar.

use std::collections::HashMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use smol_str::SmolStr;
use wl_syntax::Span;

use crate::color::{Color, Gauge, WireColor};
use crate::geom::{ConnectorGeom, Dir, Point, Size};

/// Stable, user-visible key, persisted in `.layout.json`. Never derived from declaration order.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ElemId(pub SmolStr);

impl ElemId {
    pub fn new(s: impl AsRef<str>) -> Self {
        ElemId(SmolStr::new(s))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ElemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

macro_rules! index_type {
    ($($name:ident),*) => {$(
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub usize);
    )*};
}
index_type!(NodeIdx, PinIdx, WireIdx, NetIdx, NoteIdx, AssetId);

#[derive(Debug, Clone)]
pub struct Diagram {
    pub sheet: Sheet,
    pub theme: Theme,
    pub title: Option<TitleBlock>,
    /// Connectors, parts and splices: everything that has pins.
    pub nodes: Vec<Node>,
    /// Every drawn conductor: explicit wires, net legs and (M2) trunks.
    pub wires: Vec<Wire>,
    pub nets: Vec<Net>,
    pub notes: Vec<Note>,
    /// Regions drawn around other elements. A frame only contains earlier ones.
    pub frames: Vec<Frame>,
    /// Labels on vertical runs lie along the wire in the installer theme too.
    pub rotated_labels: bool,
    /// Names of the sheets after the first, from `page` blocks.
    pub pages: Vec<Option<String>>,
    /// Colour of the sheets, from `sheet ... [background=...]`.
    pub background: Option<Color>,
    /// Look of the sheets, from `sheet ... [style=...]`.
    pub style: SheetStyle,
    /// `wire_crossings hop`: a wire hops over the wires it crosses.
    pub hop: bool,
    /// Bars drawn from `bus`: a rail with a drop to each pin.
    pub buses: Vec<Bus>,
    pub assets: Vec<Asset>,
    /// One per top-level `use`: its pieces are placed and dragged together.
    pub groups: Vec<Group>,
    /// `(old, new)`: IDs older versions gave to elements, by position in the script. A saved
    /// layout keyed by an old ID is read as the new one.
    pub aliases: Vec<(ElemId, ElemId)>,
    pub(crate) node_index: HashMap<ElemId, NodeIdx>,
}

impl Diagram {
    /// How far down the canvas sheet `page` starts. Sheets are stacked without a gap.
    pub fn page_top(&self, page: usize) -> f64 {
        page as f64 * crate::geom::round_up(self.sheet.size_px().h, crate::geom::GRID)
    }

    /// The sheet a wire is drawn on.
    pub fn wire_page(&self, w: &Wire) -> usize {
        self.node(w.ends[0].node).place.page
    }

    pub fn node(&self, i: NodeIdx) -> &Node {
        &self.nodes[i.0]
    }

    pub fn find_node(&self, id: &str) -> Option<NodeIdx> {
        self.node_index.get(&ElemId::new(id)).copied()
    }

    pub fn pin(&self, r: PinRef) -> &Pin {
        &self.nodes[r.node.0].pins[r.pin.0]
    }

    /// `X1.A3` style name of a pin, as used in `.layout.json` wire `ends`.
    pub fn pin_path(&self, r: PinRef) -> String {
        // A free wire end has a single pin, so its ID names it.
        if self.node(r.node).is_end() {
            return self.node(r.node).id.to_string();
        }
        format!("{}.{}", self.node(r.node).id, self.pin(r).name)
    }

    pub fn asset(&self, a: AssetId) -> &Asset {
        &self.assets[a.0]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub name: SheetSize,
    pub landscape: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SheetSize {
    /// Width and height in px, as drawn.
    Custom(u32, u32),
    Letter,
    A4,
    A3,
    A2,
    A1,
}

impl Sheet {
    /// Paper size in px at 96 dpi (width, height), honouring orientation.
    pub fn size_px(&self) -> Size {
        let (w_mm, h_mm) = self.size_mm();
        Size {
            w: (w_mm * 96.0 / 25.4).round(),
            h: (h_mm * 96.0 / 25.4).round(),
        }
    }

    pub fn size_mm(&self) -> (f64, f64) {
        let (long, short) = match self.name {
            SheetSize::Custom(w, h) => {
                return (f64::from(w) * 25.4 / 96.0, f64::from(h) * 25.4 / 96.0);
            }
            SheetSize::Letter => (279.4, 215.9),
            SheetSize::A4 => (297.0, 210.0),
            SheetSize::A3 => (420.0, 297.0),
            SheetSize::A2 => (594.0, 420.0),
            SheetSize::A1 => (841.0, 594.0),
        };
        if self.landscape {
            (long, short)
        } else {
            (short, long)
        }
    }

    pub fn css_name(&self) -> String {
        if let SheetSize::Custom(w, h) = self.name {
            return format!("{w}px {h}px");
        }
        format!(
            "{:?} {}",
            self.name,
            if self.landscape {
                "landscape"
            } else {
                "portrait"
            }
        )
    }
}

impl Default for Sheet {
    fn default() -> Self {
        Sheet {
            name: SheetSize::A3,
            landscape: true,
        }
    }
}

/// How the sheet looks, from `sheet ... [style=...]`: paper, ink and line colours. It changes no
/// text and no position; `Theme` decides what is written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SheetStyle {
    /// White paper, dark ink.
    #[default]
    Standard,
    /// White lines on blue paper.
    Blueprint,
    /// Light ink on a dark sheet.
    Dark,
    /// Pure black on white, for printing and photocopies.
    Mono,
}

impl SheetStyle {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "standard" => Some(Self::Standard),
            "blueprint" => Some(Self::Blueprint),
            "dark" => Some(Self::Dark),
            "mono" => Some(Self::Mono),
            _ => None,
        }
    }

    /// Name used in the CSS class `style-<name>`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Blueprint => "blueprint",
            Self::Dark => "dark",
            Self::Mono => "mono",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Theme {
    /// Technical harness drawing: IDs, pin names, colour codes and a sheet frame.
    #[default]
    Standard,
    /// Installation sheet for field installers: only the texts written in the script.
    Installer,
}

/// A bar that feeds many pins: one rail across them and a short drop to each (`bus`).
#[derive(Debug, Clone)]
pub struct Bus {
    pub id: ElemId,
    pub name: String,
    pub color: WireColor,
    pub width: Option<f64>,
    /// Written beside the rail; the name unless `label` says otherwise.
    pub label: Option<String>,
    /// Pins the bar feeds, in written order.
    pub members: Vec<PinRef>,
    /// The way every member leaves, so the side the rail is on.
    pub dir: Dir,
    pub net: NetIdx,
    pub span: Span,
}

/// A label on a filled pill (`tag`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tag {
    pub fill: Color,
    /// Lettering; black or white by the fill when `None`.
    pub ink: Option<Color>,
}

impl Tag {
    /// Light yellow, as a name tag on a drawing.
    pub const DEFAULT_FILL: &'static str = "#fff200";
}

#[derive(Debug, Clone, Default)]
pub struct TitleBlock {
    /// `style banner`: a full-width band across the top of the sheet.
    pub banner: bool,
    pub fill: Option<Color>,
    pub ink: Option<Color>,
    /// `style side`: the logo fills a full-height column on the left.
    pub side_logo: bool,
    pub title: String,
    pub subtitle: Option<String>,
    pub logo: Option<AssetId>,
    pub version: Option<String>,
    pub date: Option<String>,
    pub page: Option<String>,
    pub author: Option<String>,
    /// Who the sheet is for, written under the title.
    pub customer: Option<String>,
    /// Release state, such as `RELEASE`.
    pub status: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Group {
    pub name: ElemId,
    /// Origin written on the `use`, if any.
    pub at: Option<Point>,
    /// The instance ID on the `use`.
    pub span: Span,
}

/// Position written in the script.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Placement {
    /// Sheet the element is on, from 0. `at` is relative to that sheet's corner.
    pub page: usize,
    /// Index into [`Diagram::groups`] for the pieces of a module instance.
    pub group: Option<usize>,
    /// Relative to the group's origin when grouped (always set then), else absolute.
    pub at: Option<Point>,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub id: ElemId,
    pub label: Option<String>,
    pub kind: NodeKind,
    /// Local bounding box; the node origin is its top-left corner.
    pub size: Size,
    pub pins: Vec<Pin>,
    pub place: Placement,
    pub span: Span,
}

impl Node {
    pub fn find_pin(&self, name: &str) -> Option<PinIdx> {
        self.pins.iter().position(|p| p.name == name).map(PinIdx)
    }

    pub fn is_splice(&self) -> bool {
        matches!(self.kind, NodeKind::Splice { .. })
    }

    pub fn is_end(&self) -> bool {
        matches!(self.kind, NodeKind::End { .. })
    }
}

#[derive(Debug, Clone)]
pub enum NodeKind {
    Connector(Connector),
    Part(Part),
    Splice {
        net: NetIdx,
    },
    /// A free wire end written as `end "text"`: a label with one wire on it.
    End {
        text: String,
    },
    /// A box with named pins on its sides.
    Block {
        title: String,
        fill: Option<Color>,
        rounded: bool,
        /// Pins before this index were declared and show their names. The rest are the hidden
        /// middle pins of the sides that declare none.
        named: usize,
        /// The title is written on a pill.
        tag: Option<Tag>,
    },
    /// The sheath of a multi-core cable. Core `i` owns pins `2i` (`L<n>`) and `2i + 1` (`R<n>`),
    /// joined inside the sheath.
    Cable {
        name: Option<String>,
        cores: Vec<u32>,
        /// Cores whose `#n` is not written.
        hidden: Vec<bool>,
        /// Quarter turns clockwise, as for parts.
        turns: u8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectorView {
    /// Looking into the mating face.
    Mating,
    /// Looking at the wire-entry side: the face grid is mirrored horizontally.
    Rear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectorExit {
    Left,
    Right,
    Both,
}

#[derive(Debug, Clone)]
pub struct Connector {
    pub name: Option<String>,
    pub rows: u32,
    pub cols: u32,
    /// Row-major cavities as seen in the **mating** view; `None` is an empty cavity.
    pub cells: Vec<Option<PinIdx>>,
    pub exit: ConnectorExit,
    pub view: ConnectorView,
    pub geom: ConnectorGeom,
    /// Set for `style face`: only the cavity grid is drawn and wires leave the cavities.
    pub face: Option<FaceStyle>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceStyle {
    pub cell: Size,
    /// Latch tab, above or below the grid.
    pub key: Option<Dir>,
    pub style: FaceKind,
    /// Outline of the connector body around the cavities.
    pub shell: Option<Shell>,
    /// `style pads`: labels stand turned on the outer side of the end rows, not beside the pad.
    pub labels_outside: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FaceKind {
    #[default]
    Cavities,
    /// Round solder pads; the first pin is square.
    Pads,
    /// Screw terminals, each wired from above and below.
    Terminals,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Box,
    /// Wider at the top, as a D connector or an OBD2 socket.
    Trapezoid,
}

impl Connector {
    /// Cavity at (row, col) as it must be *drawn* for this connector's view.
    pub fn drawn_cell(&self, row: u32, col: u32) -> Option<PinIdx> {
        let col = match self.view {
            ConnectorView::Mating => col,
            ConnectorView::Rear => self.cols - 1 - col,
        };
        self.cells[(row * self.cols + col) as usize]
    }
}

#[derive(Debug, Clone)]
pub struct Part {
    pub def: SmolStr,
    pub symbol: Option<AssetId>,
    /// Drawn under the wires (enclosure outlines and other backdrops).
    pub back: bool,
    /// Text inside the part's box.
    pub text: Option<String>,
    /// The label is written on a pill.
    pub tag: Option<Tag>,
    /// Side of the part its label is written on.
    pub label_side: Option<Dir>,
    /// Quarter turns clockwise. The node's size and anchors are already turned.
    pub turns: u8,
    /// Size of the box before turning; the artwork is drawn in it.
    pub unturned: Size,
}

#[derive(Debug, Clone)]
pub struct Pin {
    pub name: SmolStr,
    pub label: Option<String>,
    /// Places a wire may leave this pin. The router picks one per wire (see docs/design.md §4).
    pub anchors: Vec<Anchor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    /// Node-local position.
    pub pos: Point,
    pub dir: Dir,
    /// Length of the straight run out of the pin before the first bend.
    pub stub: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PinRef {
    pub node: NodeIdx,
    pub pin: PinIdx,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Dash {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Corner {
    #[default]
    Sharp,
    Round,
    /// As round as the segments allow.
    Curve,
}

/// How a wire is drawn, apart from its colour.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LineStyle {
    /// Arrowheads at the first and second end.
    pub arrows: [bool; 2],
    pub dash: Dash,
    pub corner: Corner,
    /// Stroke width in px; `None` leaves it to the theme.
    pub width: Option<f64>,
    /// The label is written on a tag of the wire's colour.
    pub tag: bool,
    /// A filled dot at the first and second end.
    pub dots: [bool; 2],
}

/// What a note points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Node(NodeIdx),
    /// Index into [`Diagram::frames`].
    Frame(usize),
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub id: ElemId,
    pub title: String,
    pub nodes: Vec<NodeIdx>,
    pub notes: Vec<NoteIdx>,
    pub frames: Vec<usize>,
    pub dash: Dash,
    pub fill: Option<Color>,
    pub rounded: bool,
    pub title_bottom: bool,
    /// Room between the members and the edge.
    pub pad: f64,
    pub span: Span,
}

/// The grid of a [`NoteKind::Table`] note.
#[derive(Debug, Clone, Default)]
pub struct Table {
    /// Every row has one cell for each column.
    pub rows: Vec<Vec<String>>,
    pub widths: Vec<f64>,
    pub heights: Vec<f64>,
    /// The first row is a heading.
    pub header: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Overrides of a note's usual lettering.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TextStyle {
    pub bold: Option<bool>,
    pub italic: bool,
    /// Font size in px.
    pub size: Option<f64>,
    pub color: Option<Color>,
    pub align: Option<Align>,
    /// Quarter turns clockwise.
    pub turns: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireOrigin {
    Explicit,
    NetLeg,
    NetTrunk,
}

#[derive(Debug, Clone)]
pub struct Wire {
    pub id: ElemId,
    pub ends: [PinRef; 2],
    pub color: WireColor,
    pub gauge: Option<Gauge>,
    pub label: Option<String>,
    /// Fractions of the route length to write the label at; empty means the longest segment.
    pub label_at: Vec<f64>,
    pub line: LineStyle,
    pub net: NetIdx,
    pub origin: WireOrigin,
    /// Bend points from `via`, relative like [`Placement::at`].
    pub via: Vec<Point>,
    /// Runs beside this wire (`pairs`): its route is derived from that wire's.
    pub follow: Option<WireIdx>,
    /// Distance from the wire it follows, in px; on that wire when it is followed.
    pub gap: f64,
    pub group: Option<usize>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Net {
    pub id: ElemId,
    /// `None` for implicit nets formed only by point-to-point wires.
    pub name: Option<String>,
    /// Real pins on the net (splice pins excluded).
    pub pins: Vec<PinRef>,
    /// Splice nodes of the net. M1 creates at most one; M2 adds trunks between several.
    pub splices: Vec<NodeIdx>,
    pub wires: Vec<WireIdx>,
    pub span: Option<Span>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteKind {
    Info,
    Warning,
    Danger,
    /// Bare text.
    Text,
    Heading,
    Subheading,
    /// Text in a neutral dashed box.
    Boxed,
    /// Dashed box with a large warning triangle above the text.
    Caution,
    /// Ruled rows and columns, from `table`.
    Table,
    /// Text on a filled pill (`note ... tag`).
    Tag,
    /// Coloured line samples with their meaning, from `legend`.
    Legend,
}

impl NoteKind {
    /// Font size the style sheet draws this kind at.
    pub fn font_size(self) -> f64 {
        match self {
            NoteKind::Info | NoteKind::Warning | NoteKind::Danger => 12.0,
            NoteKind::Text | NoteKind::Boxed | NoteKind::Caution | NoteKind::Table => 11.0,
            NoteKind::Tag | NoteKind::Legend => 11.0,
            NoteKind::Heading => 30.0,
            NoteKind::Subheading => 22.0,
        }
    }

    /// Font size used to estimate the width, line height, horizontal and vertical padding.
    /// The boxed kinds use a smaller estimate so their frames hug the 11 px text.
    pub fn metrics(self) -> (f64, f64, f64, f64) {
        match self {
            NoteKind::Info | NoteKind::Warning | NoteKind::Danger => (12.0, 16.0, 56.0, 24.0),
            NoteKind::Text => (11.0, 14.0, 0.0, 4.0),
            NoteKind::Table => (11.0, 14.0, 16.0, 10.0),
            NoteKind::Heading => (30.0, 36.0, 0.0, 4.0),
            NoteKind::Subheading => (22.0, 28.0, 0.0, 4.0),
            NoteKind::Boxed => (9.4, 14.0, 16.0, 16.0),
            NoteKind::Caution => (8.9, 14.0, 16.0, 56.0),
            NoteKind::Tag => (11.0, 14.0, 20.0, 10.0),
            NoteKind::Legend => (11.0, 20.0, 0.0, 0.0),
        }
    }
}

/// The rows of a `legend`.
#[derive(Debug, Clone, Default)]
pub struct Legend {
    pub title: Option<String>,
    pub rows: Vec<(WireColor, String)>,
}

#[derive(Debug, Clone)]
pub struct Note {
    pub id: ElemId,
    pub kind: NoteKind,
    pub text: String,
    pub attach: Option<Target>,
    /// Line from the note to what it is attached to.
    pub leader: Option<Dash>,
    pub table: Option<Table>,
    /// Pill colours of a [`NoteKind::Tag`].
    pub tag: Option<Tag>,
    /// Rows of a [`NoteKind::Legend`].
    pub legend: Option<Legend>,
    /// Box on the sheet; already turned when `style.turns` is odd.
    pub size: Size,
    pub style: TextStyle,
    pub place: Placement,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Asset {
    /// Path as written in the script, for messages.
    pub name: String,
    pub mime: &'static str,
    pub data: Vec<u8>,
}
