//! Syntax tree of one `.wl` file. It mirrors the source closely; meaning is assigned in `wl-core`.

use crate::span::{Span, Spanned};

pub type Ident = Spanned<String>;

#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// `import "path" (as alias)?`
    Import {
        path: Spanned<String>,
        alias: Option<Ident>,
    },
    Module(ModuleDecl),
    Use(UseDecl),
    /// `port NAME = id.pin`, only inside a module.
    Port(PortDecl),
    Sheet {
        size: Ident,
        orientation: Option<Ident>,
        /// `[background=#d9f1ff]`
        attrs: Vec<Attr>,
        span: Span,
    },
    ConnectorView {
        view: Ident,
        span: Span,
    },
    /// `theme installer`: how the drawing is styled.
    Theme {
        name: Ident,
        span: Span,
    },
    /// `wire_labels colour el`: wires without a `label` show their colour's name.
    WireLabels {
        what: Ident,
        /// Given with `colour` only.
        language: Option<Ident>,
        span: Span,
    },
    /// `wire_crossings hop|plain`
    WireCrossings {
        mode: Ident,
        span: Span,
    },
    Title(TitleDecl),
    Connector(ConnectorDecl),
    PartDef(PartDefDecl),
    Part(PartDecl),
    Wire(WireDecl),
    Net(NetDecl),
    Cable(CableDecl),
    Block(BlockDecl),
    Image(ImageDecl),
    Frame(FrameDecl),
    Table(TableDecl),
    Page(PageDecl),
    Show(ShowDecl),
    Note(NoteDecl),
    Bus(BusDecl),
    Legend(LegendDecl),
    Unused(UnusedDecl),
}

impl Item {
    pub fn span(&self) -> Span {
        match self {
            Item::Import { path, .. } => path.span,
            Item::Module(m) => m.span,
            Item::Use(u) => u.span,
            Item::Port(p) => p.span,
            Item::Sheet { span, .. }
            | Item::ConnectorView { span, .. }
            | Item::Theme { span, .. }
            | Item::WireCrossings { span, .. }
            | Item::WireLabels { span, .. } => *span,
            Item::Title(t) => t.span,
            Item::Connector(c) => c.span,
            Item::PartDef(p) => p.span,
            Item::Part(p) => p.span,
            Item::Wire(w) => w.span,
            Item::Net(n) => n.span,
            Item::Cable(c) => c.span,
            Item::Block(b) => b.span,
            Item::Image(i) => i.span,
            Item::Frame(f) => f.span,
            Item::Table(t) => t.span,
            Item::Page(p) => p.span,
            Item::Show(s) => s.span,
            Item::Note(n) => n.span,
            Item::Bus(b) => b.span,
            Item::Legend(l) => l.span,
            Item::Unused(u) => u.span,
        }
    }

    /// Short name of the item kind, for diagnostics.
    pub fn kind_name(&self) -> &'static str {
        match self {
            Item::Import { .. } => "import",
            Item::Module(_) => "module",
            Item::Use(_) => "use",
            Item::Port(_) => "port",
            Item::Sheet { .. } => "sheet",
            Item::ConnectorView { .. } => "connector_view",
            Item::Theme { .. } => "theme",
            Item::WireLabels { .. } => "wire_labels",
            Item::WireCrossings { .. } => "wire_crossings",
            Item::Title(_) => "title",
            Item::Connector(_) => "connector",
            Item::PartDef(_) => "partdef",
            Item::Part(_) => "part",
            Item::Wire(_) => "wire",
            Item::Net(_) => "net",
            Item::Cable(_) => "cable",
            Item::Block(_) => "block",
            Item::Image(_) => "image",
            Item::Frame(_) => "frame",
            Item::Table(_) => "table",
            Item::Page(_) => "page",
            Item::Show(_) => "show",
            Item::Note(_) => "note",
            Item::Bus(_) => "bus",
            Item::Legend(_) => "legend",
            Item::Unused(_) => "unused",
        }
    }
}

/// A value in `key value` or `key=value` position: a quoted string or a bare word
/// such as `RD/WH`, `1.0`, `X1` or `#ff8800`.
#[derive(Debug, Clone, PartialEq)]
pub struct Value {
    pub text: String,
    pub quoted: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Attr {
    pub key: Ident,
    pub value: Value,
}

/// `at X,Y`: where the item sits, in the diagram or relative to its module.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct At {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModuleDecl {
    pub name: Ident,
    pub items: Vec<Item>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UseDecl {
    pub id: Ident,
    pub module: Ident,
    pub at: Option<At>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PortDecl {
    pub name: PinName,
    pub pin: PinRef,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TitleDecl {
    pub entries: Vec<(Ident, Value)>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConnectorDecl {
    pub id: Ident,
    pub name: Option<Spanned<String>>,
    pub entries: Vec<ConnectorEntry>,
    pub at: Option<At>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConnectorEntry {
    Grid {
        rows: Spanned<u32>,
        cols: Spanned<u32>,
        span: Span,
    },
    Pins(Vec<PinItem>),
    /// `fill rows|columns`: whether the pin list fills the grid row by row or column by column.
    Fill(Ident),
    Exit(Ident),
    View(Ident),
    Labels(Vec<(PinName, Spanned<String>)>),
    /// `style list|face|pads|terminal`
    Style(Ident),
    /// `shell box|trapezoid`: an outline around a face.
    Shell(Ident),
    /// `cell W x H`: cavity size of a face-style connector.
    Cell {
        w: Spanned<f64>,
        h: Spanned<f64>,
        span: Span,
    },
    /// `side PIN DIR, …`: where each wire leaves a face-style cavity.
    Sides(Vec<(PinName, Ident)>),
    /// `key top|bottom`: the latch tab drawn on a face-style connector.
    Key(Ident),
    /// `labels auto|outside|beside`: where the labels of `style pads` are written.
    LabelSide(Ident),
}

/// One entry of a `pins` list.
#[derive(Debug, Clone, PartialEq)]
pub enum PinItem {
    Single(PinName),
    Range {
        from: PinName,
        to: PinName,
        span: Span,
    },
    /// `-`: an empty cavity.
    Hole(Span),
}

/// A pin name, bare (`A1`, `V+`, `0V`) or quoted (`"V-"`).
pub type PinName = Spanned<String>;

#[derive(Debug, Clone, PartialEq)]
pub struct PartDefDecl {
    pub name: Ident,
    pub entries: Vec<PartDefEntry>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PartDefEntry {
    Svg(Spanned<String>),
    /// `layer back|front`
    Layer(Ident),
    Size {
        w: Spanned<f64>,
        h: Spanned<f64>,
        span: Span,
    },
    Pin {
        name: PinName,
        x: Spanned<f64>,
        y: Spanned<f64>,
        exit: Ident,
        span: Span,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct PartDecl {
    pub id: Ident,
    pub def: Ident,
    pub attrs: Vec<Attr>,
    pub at: Option<At>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PinRef {
    pub node: Ident,
    pub pin: PinName,
    pub span: Span,
}

/// `end "text" (at X,Y)?`: a wire end that is a free label instead of a pin.
#[derive(Debug, Clone, PartialEq)]
pub struct EndDecl {
    pub text: Spanned<String>,
    pub at: Option<At>,
    pub span: Span,
}

/// One side of a `wire`.
#[derive(Debug, Clone, PartialEq)]
pub enum Endpoint {
    Pin(PinRef),
    End(EndDecl),
}

#[derive(Debug, Clone, PartialEq)]
pub struct WireDecl {
    pub id: Option<Ident>,
    pub from: Endpoint,
    pub to: Endpoint,
    pub attrs: Vec<Attr>,
    /// `via X,Y, …`: bend points of the route.
    pub via: Vec<At>,
    /// `pairs a -- b [..]`: a second wire that runs beside this one.
    pub pair: Option<Box<PairDecl>>,
    pub span: Span,
}

/// The second wire of `wire a -- b [..] pairs c -- d [..]`.
#[derive(Debug, Clone, PartialEq)]
pub struct PairDecl {
    pub from: Endpoint,
    pub to: Endpoint,
    pub attrs: Vec<Attr>,
    pub span: Span,
}

/// `bus NAME [..] { pin, pin, ... }`: one bar that feeds many pins.
#[derive(Debug, Clone, PartialEq)]
pub struct BusDecl {
    pub name: Spanned<String>,
    pub attrs: Vec<Attr>,
    pub members: Vec<PinRef>,
    pub span: Span,
}

/// `unused X1.3, X1.5..8, U1`: pins meant to have no wire.
#[derive(Debug, Clone, PartialEq)]
pub struct UnusedDecl {
    pub targets: Vec<UnusedTarget>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UnusedTarget {
    pub node: Ident,
    /// First pin, and the last one of a range. `None` is every pin of the component.
    pub pins: Option<(PinName, Option<PinName>)>,
    pub span: Span,
}

/// `legend ID [..] { RD "text", BK ... } (at X,Y)?`: the wire colours in use.
#[derive(Debug, Clone, PartialEq)]
pub struct LegendDecl {
    pub id: Ident,
    pub attrs: Vec<Attr>,
    /// A colour and the text written beside it.
    pub entries: Vec<(Value, Option<Spanned<String>>)>,
    pub at: Option<At>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetDecl {
    pub name: Spanned<String>,
    pub attrs: Vec<Attr>,
    /// Members written directly in the net. They share one splice.
    pub members: Vec<NetMember>,
    /// `splice NAME? { … }` blocks: one splice each, joined in order.
    pub splices: Vec<SpliceDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetMember {
    pub pin: Endpoint,
    pub attrs: Vec<Attr>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpliceDecl {
    pub name: Option<Ident>,
    pub members: Vec<NetMember>,
    pub span: Span,
}

/// `cable ID "name"? [..] { #1 a -- b … } (at X,Y)?`: conductors in one sheath.
#[derive(Debug, Clone, PartialEq)]
pub struct CableDecl {
    pub id: Ident,
    pub name: Option<Spanned<String>>,
    pub attrs: Vec<Attr>,
    pub cores: Vec<CoreDecl>,
    pub at: Option<At>,
    pub span: Span,
}

/// `#N endpoint -- endpoint [..]` inside a cable.
#[derive(Debug, Clone, PartialEq)]
pub struct CoreDecl {
    pub number: Spanned<u32>,
    pub from: Endpoint,
    pub to: Endpoint,
    pub attrs: Vec<Attr>,
    pub span: Span,
}

/// `block ID "title"? [..] { size W x H  SIDE pin, … } (at X,Y)?`: a box with named pins.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockDecl {
    pub id: Ident,
    pub title: Option<Spanned<String>>,
    pub attrs: Vec<Attr>,
    pub size: Option<(Spanned<f64>, Spanned<f64>)>,
    /// `top|bottom|left|right` and its pins.
    pub sides: Vec<(Ident, Vec<PinName>)>,
    pub at: Option<At>,
    pub span: Span,
}

/// `image ID "file" [..] (at X,Y)?`: a picture without pins.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageDecl {
    pub id: Ident,
    pub path: Spanned<String>,
    pub attrs: Vec<Attr>,
    pub at: Option<At>,
    pub span: Span,
}

/// `frame ID "title"? [..] { member, … }`: a region drawn around its members.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameDecl {
    pub id: Ident,
    pub title: Option<Spanned<String>>,
    pub attrs: Vec<Attr>,
    pub members: Vec<Ident>,
    pub span: Span,
}

/// `table ID [..] { "a" | "b" ; "c" | "d" } (at X,Y)?`
#[derive(Debug, Clone, PartialEq)]
pub struct TableDecl {
    pub id: Ident,
    pub attrs: Vec<Attr>,
    pub rows: Vec<Vec<Spanned<String>>>,
    pub at: Option<At>,
    pub span: Span,
}

/// `page "name"? { … }`: a further sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct PageDecl {
    pub name: Option<Spanned<String>>,
    pub items: Vec<Item>,
    pub span: Span,
}

/// `show ID : CONNECTOR [..] (at X,Y)?`: a second drawing of a connector.
#[derive(Debug, Clone, PartialEq)]
pub struct ShowDecl {
    pub id: Ident,
    pub target: Ident,
    pub attrs: Vec<Attr>,
    pub at: Option<At>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NoteDecl {
    pub id: Ident,
    pub kind: Ident,
    pub attrs: Vec<Attr>,
    pub text: Spanned<String>,
    pub at: Option<At>,
    pub span: Span,
}
