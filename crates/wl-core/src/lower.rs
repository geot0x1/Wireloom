//! AST → IR lowering: import loading, name resolution and electrical rule checks.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use smol_str::SmolStr;
use wl_syntax::ast::{self, Attr, ConnectorEntry, Item, PartDefEntry, PinItem};
use wl_syntax::{Diagnostic, Diagnostics, SourceMap, Span, Spanned};

use crate::color::{Color, Gauge, Language, WireColor};
use crate::geom::{
    ConnectorGeom, Dir, GRID, PIN_STUB, Point, SPLICE, Size, on_grid, pad_label_len, snap,
    text_width,
};
use crate::ir::*;
use crate::loader::{SourceLoader, normalize, parent_dir};

#[derive(Debug, Clone, Default)]
pub struct CompileOptions {
    /// Extra directories searched by `import` after the importing file's own directory.
    pub lib_dirs: Vec<PathBuf>,
}

/// Result of compiling one script. `diagram` is `None` when any error was reported.
pub struct Compilation {
    pub sources: SourceMap,
    pub diagram: Option<Diagram>,
    pub diagnostics: Vec<Diagnostic>,
    /// W0205, one for each component with pins that have no wire. Kept apart because only `check`
    /// reports them.
    pub unconnected: Vec<Diagnostic>,
    /// What the script can use from its own file and its imports. Filled even when there are
    /// errors in the diagram itself.
    pub catalog: Catalog,
}

/// The partdefs and modules a script can name, sorted by name.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub parts: Vec<PartInfo>,
    pub modules: Vec<ModuleInfo>,
}

#[derive(Debug, Clone)]
pub struct PartInfo {
    /// Name as the script writes it, with the import alias if there is one.
    pub name: String,
    pub size: Size,
    /// `layer back`.
    pub back: bool,
    /// Artwork as written in the `svg` line.
    pub svg: Option<String>,
    pub pins: Vec<(SmolStr, Anchor)>,
}

#[derive(Debug, Clone)]
pub struct ModuleInfo {
    pub name: String,
    /// A library `connector`, rather than a `module`.
    pub connector: bool,
    /// Ports of a module, or pins of a connector, in written order.
    pub pins: Vec<String>,
    /// For a connector: its grid, fill order, style and cell size, as written or defaulted.
    pub detail: String,
}

impl Compilation {
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(Diagnostic::is_error)
    }
}

/// Compiles the script at `root` (and its imports) into a validated [`Diagram`].
pub fn compile(root: &Path, loader: &dyn SourceLoader, opts: &CompileOptions) -> Compilation {
    let mut cx = Lowerer::new(loader, opts);
    let diagram = cx.run(root);
    let diagram = if cx.diags.has_errors() { None } else { diagram };
    let catalog = cx.catalog(&normalize(root));
    Compilation {
        sources: cx.sources,
        diagram,
        diagnostics: cx.diags.into_vec(),
        unconnected: cx.unconnected,
        catalog,
    }
}

/// Font size and line height of a free wire end's text.
const END_FONT: f64 = 11.0;
const END_LINE: f64 = 14.0;
/// Distance between the cores of a cable, as between a part's pins.
const CORE_PITCH: f64 = 16.0;
/// Distance between the two wires of a `pairs` cable, centre to centre.
const PAIR_GAP: f64 = 8.0;
/// Room a frame leaves around its members unless `pad` says otherwise.
const FRAME_PAD: f64 = 24.0;

struct LoadedFile {
    path: PathBuf,
    ast: ast::File,
}

/// One resolved `import` of a file.
struct Edge {
    alias: Option<String>,
    target: PathBuf,
    span: Span,
}

/// The definitions a file can name: its own plus everything it imports.
#[derive(Default)]
struct Scope {
    parts: BTreeMap<String, usize>,
    modules: BTreeMap<String, usize>,
}

/// Something a diagram can `use`.
struct ModuleDef {
    file: PathBuf,
    body: Body,
}

#[derive(Clone)]
enum Body {
    /// A `module`: a group of pieces reached through its ports.
    Group(Vec<Item>),
    /// A library `connector`: it becomes one connector, named by the `use`.
    Connector(ast::ConnectorDecl),
}

/// Where lowering currently is: the diagram itself, or inside a module instance.
#[derive(Clone, Default)]
struct Context {
    /// `BELT/` inside instance `BELT`; empty in the diagram.
    prefix: String,
    /// File whose imports decide what names mean.
    file: PathBuf,
    group: Option<usize>,
    /// This module's origin relative to its group's origin.
    offset: Point,
    /// Where the next piece without `at` goes.
    next_y: f64,
    /// Sheet being filled.
    page: usize,
}

struct PartTemplate {
    back: bool,
    size: Size,
    pins: Vec<(SmolStr, Anchor)>,
    symbol: Option<AssetId>,
}

struct Lowerer<'a> {
    loader: &'a dyn SourceLoader,
    opts: &'a CompileOptions,
    sources: SourceMap,
    diags: Diagnostics,
    assets: Vec<Asset>,
    asset_index: HashMap<PathBuf, AssetId>,
    partdefs: Vec<(PartTemplate, Span)>,
    modules: Vec<ModuleDef>,
    scopes: HashMap<PathBuf, Scope>,
    imports: HashMap<PathBuf, Vec<Edge>>,
    cx: Context,
    /// Modules being expanded, to catch recursion.
    stack: Vec<usize>,
    groups: Vec<Group>,
    /// Old order-based IDs and the stable IDs that replace them.
    aliases: Vec<(ElemId, ElemId)>,
    /// Ports of each module instance, by full instance ID.
    instances: HashMap<String, BTreeMap<String, PinRef>>,
    notes: Vec<Note>,
    /// Widest a note may be, in px: the sheet less a margin on each side.
    max_note_w: f64,
    /// Connector declarations by full ID, for `show`.
    connectors: HashMap<String, (ast::ConnectorDecl, ConnectorView)>,
    frames: Vec<Frame>,
    frame_index: HashMap<String, usize>,
    /// `attach` of notes in the body being lowered: note index and target name.
    attach: Vec<(usize, Spanned<String>)>,
    nodes: Vec<Node>,
    node_index: HashMap<ElemId, NodeIdx>,
    /// Every user-declared ID (nodes, explicit wires, nets, notes) with its first definition.
    declared: HashMap<String, Span>,
    /// Pins the script lists as `unused`.
    unused: Vec<PinRef>,
    unconnected: Vec<Diagnostic>,
}

impl<'a> Lowerer<'a> {
    fn new(loader: &'a dyn SourceLoader, opts: &'a CompileOptions) -> Self {
        Self {
            loader,
            opts,
            sources: SourceMap::new(),
            diags: Diagnostics::default(),
            assets: Vec::new(),
            asset_index: HashMap::new(),
            partdefs: Vec::new(),
            modules: Vec::new(),
            scopes: HashMap::new(),
            imports: HashMap::new(),
            cx: Context::default(),
            stack: Vec::new(),
            groups: Vec::new(),
            aliases: Vec::new(),
            instances: HashMap::new(),
            notes: Vec::new(),
            max_note_w: f64::INFINITY,
            frames: Vec::new(),
            connectors: HashMap::new(),
            frame_index: HashMap::new(),
            attach: Vec::new(),
            nodes: Vec::new(),
            node_index: HashMap::new(),
            declared: HashMap::new(),
            unused: Vec::new(),
            unconnected: Vec::new(),
        }
    }

    fn error(
        &mut self,
        code: &'static str,
        span: Span,
        msg: impl Into<String>,
        label: impl Into<String>,
    ) {
        self.diags
            .push(Diagnostic::error(code, msg).with_primary(span, label));
    }

    /// The definitions `root` can name. Run after [`Lowerer::run`].
    fn catalog(&self, root: &Path) -> Catalog {
        let Some(scope) = self.scopes.get(root) else {
            return Catalog::default();
        };
        let parts = scope
            .parts
            .iter()
            .map(|(name, &i)| {
                let t = &self.partdefs[i].0;
                PartInfo {
                    name: name.clone(),
                    size: t.size,
                    back: t.back,
                    // `run` moves the assets into the diagram; the names stay in the index.
                    svg: t.symbol.and_then(|a| {
                        self.asset_index
                            .iter()
                            .find(|(_, id)| **id == a)
                            .and_then(|(p, _)| p.file_name())
                            .map(|f| f.to_string_lossy().into_owned())
                    }),
                    pins: t.pins.clone(),
                }
            })
            .collect();
        let modules = scope
            .modules
            .iter()
            .map(|(name, &i)| {
                let (connector, pins, detail) = match &self.modules[i].body {
                    Body::Group(items) => (
                        false,
                        items
                            .iter()
                            .filter_map(|it| match it {
                                Item::Port(p) => Some(p.name.node.clone()),
                                _ => None,
                            })
                            .collect(),
                        String::new(),
                    ),
                    Body::Connector(c) => (true, connector_pin_names(c), connector_detail(c)),
                };
                ModuleInfo {
                    name: name.clone(),
                    connector,
                    pins,
                    detail,
                }
            })
            .collect();
        // Connectors drawn on the sheet itself are listed too, after the library ones.
        let mut modules: Vec<ModuleInfo> = modules;
        if let Some(file) = self.sources.find(root) {
            let mut own: Vec<_> = self
                .connectors
                .iter()
                .filter(|(id, (c, _))| c.span.file == file && !id.contains('.'))
                .filter(|(id, _)| !modules.iter().any(|m| &m.name == *id))
                .collect();
            own.sort_by_key(|(id, (c, _))| (c.span.start, (*id).clone()));
            for (id, (c, _)) in own {
                modules.push(ModuleInfo {
                    name: id.clone(),
                    connector: true,
                    pins: connector_pin_names(c),
                    detail: connector_detail(c),
                });
            }
        }
        Catalog { parts, modules }
    }

    fn run(&mut self, root: &Path) -> Option<Diagram> {
        let root = normalize(root);
        let root_file = self.load_file(&root, None)?;
        let libs = self.load_imports(&root_file);

        self.define(&root_file, &libs);
        self.cx.file = root_file.path.clone();

        let items = &root_file.ast.items;
        let (sheet, default_view) = self.lower_settings(items);
        self.max_note_w = sheet.size_px().w - 2.0 * NOTE_MARGIN;
        let title = items
            .iter()
            .filter_map(|i| {
                if let Item::Title(t) = i {
                    Some(t)
                } else {
                    None
                }
            })
            .enumerate()
            .filter_map(|(n, t)| {
                if n > 0 {
                    self.error(
                        "E0101",
                        t.span,
                        "duplicate `title` block",
                        "second title block",
                    );
                    return None;
                }
                Some(self.lower_title(t, &root_file.path))
            })
            .next();

        let mut nets = NetBuilder::default();
        self.lower_body(items, default_view, &mut nets);
        let mut pages = Vec::new();
        for item in items {
            if let Item::Page(p) = item {
                pages.push(p.name.as_ref().map(|n| n.node.clone()));
                self.cx.page = pages.len();
                self.lower_body(&p.items, default_view, &mut nets);
            }
        }
        self.cx.page = 0;
        // Checking a library on its own expands every module in it, so mistakes show up.
        let is_library = root.extension().is_some_and(|e| e == "wlib");
        if is_library {
            for item in items {
                if let Item::Module(m) = item {
                    let id = m.name.clone();
                    let decl = ast::UseDecl {
                        span: m.name.span,
                        module: id.clone(),
                        id,
                        at: None,
                    };
                    self.lower_use(&decl, default_view, &mut nets);
                }
            }
        }
        let notes = std::mem::take(&mut self.notes);

        let (color_names, rotated_labels) = self.lower_wire_labels(items);
        let buses = std::mem::take(&mut nets.buses);
        let through = nets.through.clone();
        let (wires, nets) = nets.finish(self, color_names);
        let buses = self.finish_buses(buses);
        let mut notes = notes;
        let mut legend_notes = Vec::new();
        for (page, items) in std::iter::once((0, items.as_slice())).chain(
            items
                .iter()
                .filter_map(|i| if let Item::Page(p) = i { Some(p) } else { None })
                .enumerate()
                .map(|(n, p)| (n + 1, p.items.as_slice())),
        ) {
            self.cx.page = page;
            for item in items {
                if let Item::Legend(l) = item {
                    legend_notes.extend(self.lower_legend(l, &wires, &buses, color_names));
                }
            }
        }
        self.cx.page = 0;
        notes.extend(legend_notes);
        let (background, style, hop) = self.lower_sheet_look(items);

        self.check_grid(&wires);
        self.check_pages(&wires);
        if !is_library && !self.diags.has_errors() {
            self.unconnected = self.find_unconnected(&wires, &buses, &through);
        }

        let theme = self.lower_theme(items);
        Some(Diagram {
            theme,
            sheet,
            title,
            nodes: std::mem::take(&mut self.nodes),
            wires,
            nets,
            notes,
            frames: std::mem::take(&mut self.frames),
            rotated_labels,
            pages,
            background,
            style,
            hop,
            buses,
            aliases: std::mem::take(&mut self.aliases),
            assets: std::mem::take(&mut self.assets),
            groups: std::mem::take(&mut self.groups),
            node_index: std::mem::take(&mut self.node_index),
        })
    }

    /// W0203 for positions written in the script that are off the grid. Pins of partdefs are
    /// checked where they are defined.
    fn check_grid(&mut self, wires: &[Wire]) {
        let off = |p: Point| !on_grid(p.x) || !on_grid(p.y);
        let mut found = Vec::new();
        for g in &self.groups {
            if let Some(at) = g.at.filter(|p| off(*p)) {
                found.push(off_grid(
                    g.span,
                    format!("module instance `{}`", g.name),
                    at,
                ));
            }
        }
        for n in &self.nodes {
            if let Some(at) = n.place.at.filter(|p| off(*p)) {
                let what = if n.place.group.is_some() {
                    "position inside the module"
                } else {
                    "position"
                };
                found.push(off_grid(n.span, format!("{what} of `{}`", n.id), at));
            }
        }
        for w in wires {
            if let Some(p) = w.via.iter().find(|p| off(**p)) {
                found.push(off_grid(
                    w.span,
                    format!("a `via` point of wire `{}`", w.id),
                    *p,
                ));
            }
        }
        self.diags.extend(found);
    }

    /// Nothing can be drawn from one sheet to another.
    fn check_pages(&mut self, wires: &[Wire]) {
        let page = |p: PinRef| self.nodes[p.node.0].place.page;
        let mut found = Vec::new();
        for w in wires {
            if page(w.ends[0]) != page(w.ends[1]) {
                found.push(
                    Diagnostic::error("E0116", format!("wire `{}` runs between two pages", w.id))
                        .with_primary(w.span, "its ends are on different sheets")
                        .with_help("end it on each page with `end \"…\"`"),
                );
            }
        }
        for f in &self.frames {
            let other = f
                .nodes
                .iter()
                .any(|n| self.nodes[n.0].place.page != self.nodes[f.nodes[0].0].place.page);
            if other {
                found.push(
                    Diagnostic::error("E0116", format!("frame `{}` spans two pages", f.id))
                        .with_primary(f.span, "its members are on different sheets"),
                );
            }
        }
        self.diags.extend(found);
    }

    /// W0205 for the components a sheet can wire: its own, and the ports of its module instances.
    /// What a module leaves open inside is its author's business.
    fn find_unconnected(
        &self,
        wires: &[Wire],
        buses: &[Bus],
        through: &[(PinRef, PinRef)],
    ) -> Vec<Diagnostic> {
        let mut same = UnionFind::default();
        for &(a, b) in through.iter().chain(&self.coincident_pins()) {
            same.union(a, b);
        }
        let used: HashSet<PinRef> = wires
            .iter()
            .flat_map(|w| w.ends)
            .chain(buses.iter().flat_map(|b| b.members.iter().copied()))
            .chain(self.unused.iter().copied())
            .map(|p| same.find(p))
            .collect();

        let mut open: Vec<(&str, Vec<&str>)> = Vec::new();
        for (i, node) in self.nodes.iter().enumerate() {
            if node.place.group.is_some() {
                continue;
            }
            let pins = match node.kind {
                NodeKind::Connector(_) | NodeKind::Part(_) => &node.pins[..],
                NodeKind::Block { named, .. } => &node.pins[..named],
                NodeKind::Cable { .. } | NodeKind::Splice { .. } | NodeKind::End { .. } => continue,
            };
            let names = pins.iter().enumerate().filter_map(|(k, pin)| {
                let pin_ref = PinRef {
                    node: NodeIdx(i),
                    pin: PinIdx(k),
                };
                // A pin drawn twice is reported once, where it is declared.
                let root = same.find(pin_ref);
                (root == pin_ref && !used.contains(&root)).then_some(pin.name.as_str())
            });
            open.push((node.id.as_str(), names.collect()));
        }
        for (id, ports) in self.instances.iter().filter(|(id, _)| !id.contains('/')) {
            let names = ports
                .iter()
                .filter(|(_, pin)| !used.contains(&same.find(**pin)))
                .map(|(name, _)| name.as_str());
            open.push((id, names.collect()));
        }
        open.retain(|(_, names)| !names.is_empty());
        open.sort_by_key(|(id, _)| self.declared[*id].start);
        open.iter()
            .map(|(id, names)| unconnected(id, names, self.declared[*id]))
            .collect()
    }

    /// Pins of a part drawn at one point, as on a junction dot, are one terminal.
    fn coincident_pins(&self) -> Vec<(PinRef, PinRef)> {
        let mut pairs = Vec::new();
        for (i, node) in self.nodes.iter().enumerate() {
            if !matches!(node.kind, NodeKind::Part(_)) {
                continue;
            }
            let at = |pin: &Pin| pin.anchors[0].pos;
            for (k, pin) in node.pins.iter().enumerate() {
                let first = node.pins.iter().position(|p| at(p) == at(pin));
                pairs.extend(first.filter(|f| *f != k).map(|f| {
                    let node = NodeIdx(i);
                    (
                        PinRef {
                            node,
                            pin: PinIdx(f),
                        },
                        PinRef {
                            node,
                            pin: PinIdx(k),
                        },
                    )
                }));
            }
        }
        pairs
    }

    // ── files & imports ─────────────────────────────────────────────────────

    fn load_file(&mut self, path: &Path, import_span: Option<Span>) -> Option<LoadedFile> {
        let text = match self.loader.read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) => {
                let d =
                    Diagnostic::error("E0109", format!("cannot read `{}`: {e}", path.display()));
                let d = match import_span {
                    Some(s) => d.with_primary(s, "imported here"),
                    None => d,
                };
                self.diags.push(d);
                return None;
            }
        };
        let id = self.sources.add(path, text);
        // `let`, `repeat`, `${..}` and wire ranges become plain script before parsing. The sources
        // then hold the expanded text, so every span points into what the parser saw.
        if !self.loader.already_expanded(path) {
            match wl_syntax::expand(&self.sources.get(id).text) {
                Ok(expanded) => self.sources.set_text(id, expanded),
                Err(e) => {
                    let span = Span::new(id, e.offset, e.offset + e.len);
                    let d = Diagnostic::error("E0010", e.message).with_primary(span, "here");
                    self.diags.push(match e.help {
                        Some(h) => d.with_help(h),
                        None => d,
                    });
                    return None;
                }
            }
        }
        let (ast, errs) = wl_syntax::parse(id, &self.sources.get(id).text);
        self.diags.extend(errs);
        Some(LoadedFile {
            path: path.to_path_buf(),
            ast: ast?,
        })
    }

    /// Loads every library reachable through `import`, depth-first, each file once.
    fn load_imports(&mut self, root: &LoadedFile) -> Vec<LoadedFile> {
        let mut seen: HashSet<PathBuf> = HashSet::from([root.path.clone()]);
        let mut out = Vec::new();
        let mut queue: Vec<(PathBuf, Spanned<String>, Option<String>)> = imports_of(&root.ast)
            .map(|(s, a)| (root.path.clone(), s.clone(), a))
            .collect();
        queue.reverse();
        while let Some((from, spec, alias)) = queue.pop() {
            let Some(path) = self.resolve_import(&from, &spec.node) else {
                let searched: Vec<String> = std::iter::once(parent_dir(&from))
                    .chain(self.opts.lib_dirs.iter().cloned())
                    .map(|d| format!("`{}`", d.display()))
                    .collect();
                self.diags.push(
                    Diagnostic::error("E0109", format!("import `{}` not found", spec.node))
                        .with_primary(spec.span, "no such file")
                        .with_note(format!("searched: {}", searched.join(", ")))
                        .with_help(
                            "pass a library directory with `--lib <dir>` or set WIRELOOM_LIB",
                        ),
                );
                continue;
            };
            self.imports.entry(from.clone()).or_default().push(Edge {
                alias,
                target: path.clone(),
                span: spec.span,
            });
            if !seen.insert(path.clone()) {
                continue;
            }
            let Some(lib) = self.load_file(&path, Some(spec.span)) else {
                continue;
            };
            for item in &lib.ast.items {
                if !matches!(
                    item,
                    Item::Import { .. } | Item::PartDef(_) | Item::Module(_) | Item::Connector(_)
                ) {
                    self.diags.push(
                        Diagnostic::error(
                            "E0112",
                            format!("`{}` is not allowed in a library file", item.kind_name()),
                        )
                        .with_primary(
                            item.span(),
                            "library files may contain only `import`, `partdef`, `connector` and `module`",
                        )
                        .with_secondary(spec.span, "imported here"),
                    );
                }
            }
            let mut nested: Vec<_> = imports_of(&lib.ast)
                .map(|(s, a)| (path.clone(), s.clone(), a))
                .collect();
            nested.reverse();
            queue.extend(nested);
            out.push(lib);
        }
        out
    }

    fn resolve_import(&self, from: &Path, spec: &str) -> Option<PathBuf> {
        std::iter::once(parent_dir(from))
            .chain(self.opts.lib_dirs.iter().cloned())
            .map(|dir| normalize(&dir.join(spec)))
            .find(|p| self.loader.exists(p))
    }

    fn load_asset(&mut self, spec: &Spanned<String>, relative_to: &Path) -> Option<AssetId> {
        let path = normalize(&parent_dir(relative_to).join(&spec.node));
        if let Some(id) = self.asset_index.get(&path) {
            return Some(*id);
        }
        let mime = match path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("svg") => "image/svg+xml",
            Some("png") => "image/png",
            Some("jpg" | "jpeg") => "image/jpeg",
            _ => {
                self.error(
                    "E0113",
                    spec.span,
                    "unsupported image type",
                    "expected an .svg, .png or .jpg file",
                );
                return None;
            }
        };
        match self.loader.read(&path) {
            Ok(data) => {
                let id = AssetId(self.assets.len());
                self.assets.push(Asset {
                    name: spec.node.clone(),
                    mime,
                    data,
                });
                self.asset_index.insert(path, id);
                Some(id)
            }
            Err(e) => {
                self.diags.push(
                    Diagnostic::error("E0109", format!("cannot read `{}`: {e}", path.display()))
                        .with_primary(spec.span, "referenced here"),
                );
                None
            }
        }
    }

    // ── settings & title ────────────────────────────────────────────────────

    fn lower_settings(&mut self, items: &[Item]) -> (Sheet, ConnectorView) {
        let mut sheet = Sheet::default();
        let mut view = ConnectorView::Mating;
        for item in items {
            match item {
                Item::Sheet {
                    size, orientation, ..
                } => {
                    sheet.name = match size.node.to_ascii_uppercase().as_str() {
                        "LETTER" => SheetSize::Letter,
                        "A4" => SheetSize::A4,
                        "A3" => SheetSize::A3,
                        "A2" => SheetSize::A2,
                        "A1" => SheetSize::A1,
                        custom if custom.contains('X') => {
                            let side = |s: &str| {
                                s.parse::<u32>().ok().filter(|v| (200..=10_000).contains(v))
                            };
                            let parsed = custom
                                .split_once('X')
                                .and_then(|(w, h)| Some((side(w)?, side(h)?)));
                            let Some((w, h)) = parsed else {
                                self.error(
                                    "E0113",
                                    size.span,
                                    "invalid sheet size",
                                    "expected whole px from 200 to 10000, e.g. 1100x850",
                                );
                                continue;
                            };
                            sheet.landscape = w >= h;
                            SheetSize::Custom(w, h)
                        }
                        _ => {
                            self.error(
                                "E0113",
                                size.span,
                                "unknown sheet size",
                                "expected Letter, A4, A3, A2, A1 or WIDTHxHEIGHT",
                            );
                            continue;
                        }
                    };
                    if let Some(o) = orientation {
                        match o.node.as_str() {
                            "landscape" => sheet.landscape = true,
                            "portrait" => sheet.landscape = false,
                            _ => self.error(
                                "E0113",
                                o.span,
                                "unknown orientation",
                                "expected `landscape` or `portrait`",
                            ),
                        }
                    }
                }
                Item::ConnectorView { view: v, .. } => {
                    if let Some(parsed) = self.parse_view(v) {
                        view = parsed;
                    }
                }
                _ => {}
            }
        }
        (sheet, view)
    }

    /// `sheet ... [background=..., style=...]` and `wire_crossings`.
    fn lower_sheet_look(&mut self, items: &[Item]) -> (Option<Color>, SheetStyle, bool) {
        let (mut background, mut style, mut hop) = (None, SheetStyle::default(), false);
        for item in items {
            match item {
                Item::Sheet { attrs, .. } => {
                    for a in attrs {
                        match a.key.node.as_str() {
                            "background" | "bg" => background = self.parse_color(&a.value),
                            "style" => match SheetStyle::parse(&a.value.text) {
                                Some(s) => style = s,
                                None => self.error(
                                    "E0113",
                                    a.value.span,
                                    format!("unknown sheet style `{}`", a.value.text),
                                    "expected `standard`, `blueprint`, `dark` or `mono`",
                                ),
                            },
                            _ => self.unknown_attr(a, "background, style"),
                        }
                    }
                }
                Item::WireCrossings { mode, .. } => match mode.node.as_str() {
                    "hop" => hop = true,
                    "plain" => hop = false,
                    _ => self.error(
                        "E0113",
                        mode.span,
                        "unknown wire crossing",
                        "expected `hop` or `plain`",
                    ),
                },
                _ => {}
            }
        }
        (background, style, hop)
    }

    /// The `wire_labels` settings: the language of colour names, and whether labels on
    /// vertical runs are rotated.
    fn lower_wire_labels(&mut self, items: &[Item]) -> (Option<Language>, bool) {
        let (mut language, mut rotated) = (None, false);
        for item in items {
            let Item::WireLabels {
                what,
                language: lang,
                ..
            } = item
            else {
                continue;
            };
            match (what.node.as_str(), lang) {
                ("rotated", _) => rotated = true,
                ("colour", Some(lang)) => match lang.node.as_str() {
                    "el" => language = Some(Language::El),
                    "en" => language = Some(Language::En),
                    _ => self.error(
                        "E0113",
                        lang.span,
                        format!("unknown language `{}`", lang.node),
                        "expected el or en",
                    ),
                },
                _ => self.error(
                    "E0113",
                    what.span,
                    format!("unknown wire labels `{}`", what.node),
                    "expected `colour el`, `colour en` or `rotated`",
                ),
            }
        }
        (language, rotated)
    }

    fn lower_theme(&mut self, items: &[Item]) -> Theme {
        let mut theme = Theme::Standard;
        for item in items {
            if let Item::Theme { name, .. } = item {
                match name.node.as_str() {
                    "standard" => theme = Theme::Standard,
                    "installer" => theme = Theme::Installer,
                    _ => self.error(
                        "E0113",
                        name.span,
                        "unknown theme",
                        "expected `standard` or `installer`",
                    ),
                }
            }
        }
        theme
    }

    /// Parses `left`, `right`, `up`/`above`/`top` or `down`/`below`/`bottom`.
    fn parse_side(&mut self, text: &str, span: Span) -> Option<Dir> {
        let dir = match text {
            "above" | "top" => Some(Dir::Up),
            "below" | "bottom" => Some(Dir::Down),
            other => Dir::parse(other),
        };
        if dir.is_none() {
            self.error(
                "E0113",
                span,
                "unknown side",
                "expected left, right, up or down",
            );
        }
        dir
    }

    fn parse_view(&mut self, v: &ast::Ident) -> Option<ConnectorView> {
        match v.node.as_str() {
            "mating" => Some(ConnectorView::Mating),
            "rear" => Some(ConnectorView::Rear),
            _ => {
                self.error(
                    "E0113",
                    v.span,
                    "unknown connector view",
                    "expected `mating` or `rear`",
                );
                None
            }
        }
    }

    fn lower_title(&mut self, t: &ast::TitleDecl, root: &Path) -> TitleBlock {
        let mut tb = TitleBlock::default();
        for (key, value) in &t.entries {
            let v = value.text.clone();
            match key.node.as_str() {
                "title" => tb.title = v,
                "subtitle" => tb.subtitle = Some(v),
                "version" => tb.version = Some(v),
                "date" => tb.date = Some(v),
                "page" => tb.page = Some(v),
                "author" => tb.author = Some(v),
                "customer" => tb.customer = Some(v),
                "status" => tb.status = Some(v),
                "style" => match v.as_str() {
                    "side" => tb.side_logo = true,
                    "stacked" => tb.side_logo = false,
                    "banner" => tb.banner = true,
                    _ => self.error(
                        "E0113",
                        value.span,
                        "unknown title style",
                        "expected `side`, `stacked` or `banner`",
                    ),
                },
                "fill" => tb.fill = self.parse_color(value),
                "color" | "colour" => tb.ink = self.parse_color(value),
                "logo" => tb.logo = self.load_asset(&Spanned::new(v, value.span), root),
                _ => self.error(
                    "E0113",
                    key.span,
                    format!("unknown title field `{}`", key.node),
                    "expected title, subtitle, customer, logo, style, fill, color, version, date, page, author or status",
                ),
            }
        }
        tb
    }

    // ── declarations ────────────────────────────────────────────────────────

    /// Registers a user-declared ID; reports E0101 on a clash.
    fn declare(&mut self, id: &str, span: Span, what: &str) -> bool {
        if let Some(prev) = self.declared.get(id) {
            self.diags.push(
                Diagnostic::error("E0101", format!("duplicate ID `{id}`"))
                    .with_primary(span, format!("this {what} reuses `{id}`"))
                    .with_secondary(*prev, "first defined here")
                    .with_note("connectors, parts, wires, nets and notes share one namespace"),
            );
            return false;
        }
        self.declared.insert(id.to_string(), span);
        true
    }

    fn add_node(&mut self, node: Node) -> NodeIdx {
        let idx = NodeIdx(self.nodes.len());
        self.node_index.insert(node.id.clone(), idx);
        self.nodes.push(node);
        idx
    }

    /// Registers every `partdef` and `module`, then works out what each file can name.
    fn define(&mut self, root: &LoadedFile, libs: &[LoadedFile]) {
        let files: Vec<&LoadedFile> = libs.iter().chain([root]).collect();
        let mut module_spans: Vec<Span> = Vec::new();
        for f in &files {
            let is_library = f.path != root.path || f.path.extension().is_some_and(|e| e == "wlib");
            self.scopes.entry(f.path.clone()).or_default();
            for item in &f.ast.items {
                match item {
                    Item::PartDef(d) => self.lower_partdef(d, &f.path),
                    Item::Module(m) => {
                        let body = Body::Group(m.items.clone());
                        self.add_module(&f.path, &m.name, body, &mut module_spans);
                    }
                    Item::Connector(c) if is_library => {
                        let body = Body::Connector(c.clone());
                        self.add_module(&f.path, &c.id, body, &mut module_spans);
                    }
                    _ => {}
                }
            }
        }
        // Imports re-export, so repeat until nothing new arrives (imports may form cycles).
        let mut clashes = HashSet::new();
        loop {
            let mut changed = false;
            for f in &files {
                for edge in self.imports.get(&f.path).map_or(&[][..], Vec::as_slice) {
                    let Some(source) = self.scopes.get(&edge.target) else {
                        continue;
                    };
                    let name = |n: &String| match &edge.alias {
                        Some(a) => format!("{a}.{n}"),
                        None => n.clone(),
                    };
                    let parts: Vec<_> = source
                        .parts
                        .iter()
                        .map(|(n, i)| (false, name(n), *i))
                        .collect();
                    let modules = source.modules.iter().map(|(n, i)| (true, name(n), *i));
                    let incoming: Vec<_> = parts.into_iter().chain(modules).collect();
                    let scope = self.scopes.entry(f.path.clone()).or_default();
                    for (is_module, name, id) in incoming {
                        // Aliased import cycles would otherwise grow names forever.
                        if name.matches('.').count() > 8 {
                            continue;
                        }
                        let map = if is_module {
                            &mut scope.modules
                        } else {
                            &mut scope.parts
                        };
                        match map.get(&name) {
                            None => {
                                map.insert(name, id);
                                changed = true;
                            }
                            Some(have) if *have != id => {
                                clashes.insert((edge.span.start, edge.span, name));
                            }
                            Some(_) => {}
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let mut clashes: Vec<_> = clashes.into_iter().collect();
        clashes.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.cmp(&b.2)));
        for (_, span, name) in clashes {
            self.diags.push(
                Diagnostic::error("E0101", format!("`{name}` is defined twice"))
                    .with_primary(span, "this import brings in a second definition")
                    .with_help("give one import its own names with `import \"…\" as <alias>`"),
            );
        }
    }

    fn add_module(&mut self, file: &Path, name: &ast::Ident, body: Body, spans: &mut Vec<Span>) {
        let scope = self.scopes.entry(file.to_path_buf()).or_default();
        if let Some(&prev) = scope.modules.get(&name.node) {
            let prev = spans[prev];
            self.duplicate_def("module or connector", &name.node, name.span, prev);
            return;
        }
        scope.modules.insert(name.node.clone(), self.modules.len());
        spans.push(name.span);
        self.modules.push(ModuleDef {
            file: file.to_path_buf(),
            body,
        });
    }

    fn duplicate_def(&mut self, what: &str, name: &str, span: Span, prev: Span) {
        self.diags.push(
            Diagnostic::error("E0101", format!("duplicate {what} `{name}`"))
                .with_primary(span, "defined again here")
                .with_secondary(prev, "first defined here"),
        );
    }

    /// Lowers the pieces of the diagram or of one module instance.
    fn lower_body(&mut self, items: &[Item], view: ConnectorView, nets: &mut NetBuilder) {
        for item in items {
            match item {
                Item::Connector(c) => self.lower_connector(c, view),
                Item::Part(p) => self.lower_part(p),
                Item::Cable(c) => self.lower_cable(c),
                Item::Block(b) => self.lower_block(b),
                Item::Image(i) => self.lower_image(i),
                Item::Use(u) => self.lower_use(u, view, nets),
                _ => {}
            }
        }
        // After the connectors they copy, before the wires that use them.
        for item in items {
            if let Item::Show(s) = item {
                self.lower_show(s, nets);
            }
        }
        for item in items {
            match item {
                Item::Wire(w) => self.lower_wire(w, nets),
                Item::Net(n) => self.lower_net(n, nets),
                Item::Cable(c) => self.lower_cores(c, nets),
                Item::Bus(b) => self.lower_bus(b, nets),
                Item::Unused(u) => self.lower_unused(u),
                _ => {}
            }
        }
        for item in items {
            let note = match item {
                Item::Note(n) => self.lower_note(n),
                Item::Table(t) => self.lower_table(t),
                _ => continue,
            };
            self.notes.extend(note);
        }
        for item in items {
            if let Item::Frame(f) = item {
                self.lower_frame(f);
            }
        }
        // A note may point at a frame, so targets are looked up once those exist.
        for (note, target) in std::mem::take(&mut self.attach) {
            let full = self.full(&target.node);
            let found = self
                .node_index
                .get(&ElemId::new(&full))
                .map(|&i| Target::Node(i))
                .or_else(|| self.frame_index.get(&full).map(|&i| Target::Frame(i)));
            match found {
                Some(t) => self.notes[note].attach = Some(t),
                None => self.unknown_node(&target),
            }
        }
    }

    fn lower_use(&mut self, u: &ast::UseDecl, view: ConnectorView, nets: &mut NetBuilder) {
        let known = &self.scopes[&self.cx.file].modules;
        let Some(&def) = known.get(&u.module.node) else {
            let mut d = Diagnostic::error("E0114", format!("unknown module `{}`", u.module.node))
                .with_primary(u.module.span, "not defined or imported");
            d = match suggest(&u.module.node, known.keys().map(String::as_str)) {
                Some(s) => d.with_help(format!("did you mean `{s}`?")),
                None => d.with_help("define it with `module` or `import` a library that does"),
            };
            self.diags.push(d);
            return;
        };
        let items = match self.modules[def].body.clone() {
            Body::Group(items) => items,
            Body::Connector(mut c) => {
                c.id = u.id.clone();
                c.at = u.at;
                let diagram_file =
                    std::mem::replace(&mut self.cx.file, self.modules[def].file.clone());
                self.lower_connector(&c, view);
                self.cx.file = diagram_file;
                return;
            }
        };
        let full = self.full(&u.id.node);
        if !self.declare(&full, u.id.span, "module instance") {
            return;
        }
        if self.stack.contains(&def) {
            self.error(
                "E0115",
                u.module.span,
                format!("module `{}` uses itself", u.module.node),
                "recursive use",
            );
            return;
        }

        let outer = self.cx.clone();
        let at = u.at.map(|a| Point::new(a.x, a.y));
        let (group, offset) = match outer.group {
            Some(g) => (
                g,
                outer.offset + at.unwrap_or(Point::new(0.0, outer.next_y)),
            ),
            None => {
                self.groups.push(Group {
                    name: ElemId::new(&full),
                    at,
                    span: u.id.span,
                });
                (self.groups.len() - 1, Point::default())
            }
        };
        self.cx = Context {
            prefix: format!("{full}/"),
            file: self.modules[def].file.clone(),
            group: Some(group),
            offset,
            next_y: 0.0,
            page: outer.page,
        };
        self.stack.push(def);
        self.lower_body(&items, view, nets);

        let mut ports = BTreeMap::new();
        for item in &items {
            if let Item::Port(p) = item {
                let Some(pin) = self.resolve_pin(&p.pin) else {
                    continue;
                };
                if ports.insert(p.name.node.clone(), pin).is_some() {
                    self.error(
                        "E0107",
                        p.name.span,
                        format!("duplicate port `{}`", p.name.node),
                        "defined again here",
                    );
                }
            }
        }
        self.stack.pop();
        let used = self.cx.next_y;
        self.cx = outer;
        self.cx.next_y += used;
        self.instances.insert(full, ports);
    }

    /// The ID an item gets: its own, qualified by the instance it belongs to.
    fn full(&self, id: &str) -> String {
        format!("{}{id}", self.cx.prefix)
    }

    /// Where a piece `height` px tall goes. Module pieces without `at` are stacked.
    fn placement(&mut self, at: Option<ast::At>, height: f64) -> Placement {
        let at = at.map(|a| Point::new(a.x, a.y));
        let Some(group) = self.cx.group else {
            return Placement {
                page: self.cx.page,
                group: None,
                at,
            };
        };
        let local = at.unwrap_or(Point::new(0.0, self.cx.next_y));
        self.cx.next_y = self.cx.next_y.max(local.y + height + 40.0);
        Placement {
            page: self.cx.page,
            group: Some(group),
            at: Some(self.cx.offset + local),
        }
    }

    fn lower_partdef(&mut self, d: &ast::PartDefDecl, file: &Path) {
        let scope = self.scopes.entry(file.to_path_buf()).or_default();
        if let Some(&prev) = scope.parts.get(&d.name.node) {
            let prev = self.partdefs[prev].1;
            self.diags.push(
                Diagnostic::error("E0101", format!("duplicate partdef `{}`", d.name.node))
                    .with_primary(d.name.span, "defined again here")
                    .with_secondary(prev, "first defined here"),
            );
            return;
        }
        let mut size = None;
        let mut back = false;
        let mut symbol = None;
        let mut pins: Vec<(SmolStr, Anchor)> = Vec::new();
        let mut pin_spans: HashMap<String, Span> = HashMap::new();
        for e in &d.entries {
            match e {
                PartDefEntry::Svg(s) => symbol = self.load_asset(s, file),
                PartDefEntry::Layer(l) => match l.node.as_str() {
                    "back" => back = true,
                    "front" => back = false,
                    _ => self.error("E0113", l.span, "unknown layer", "expected back or front"),
                },
                PartDefEntry::Size { w, h, span } => {
                    if w.node <= 0.0 || h.node <= 0.0 {
                        self.error("E0113", *span, "part size must be positive", "invalid size");
                    } else {
                        size = Some(Size {
                            w: w.node,
                            h: h.node,
                        });
                    }
                }
                PartDefEntry::Pin {
                    name,
                    x,
                    y,
                    exit,
                    span,
                } => {
                    let Some(dir) = Dir::parse(&exit.node) else {
                        self.error(
                            "E0113",
                            exit.span,
                            "unknown exit direction",
                            "expected left, right, up or down",
                        );
                        continue;
                    };
                    if let Some(prev) = pin_spans.get(&name.node) {
                        self.diags.push(
                            Diagnostic::error("E0107", format!("duplicate pin `{}`", name.node))
                                .with_primary(name.span, "defined again here")
                                .with_secondary(*prev, "first defined here"),
                        );
                        continue;
                    }
                    pin_spans.insert(name.node.clone(), *span);
                    if !on_grid(x.node) || !on_grid(y.node) {
                        self.diags.push(off_grid(
                            *span,
                            format!("pin `{}`", name.node),
                            Point::new(x.node, y.node),
                        ));
                    }
                    let anchor = Anchor {
                        pos: Point::new(x.node, y.node),
                        dir,
                        stub: PIN_STUB,
                    };
                    pins.push((SmolStr::new(&name.node), anchor));
                }
            }
        }
        let Some(size) = size else {
            self.error(
                "E0113",
                d.name.span,
                "partdef needs a `size W x H`",
                "missing size",
            );
            return;
        };
        for (name, a) in &pins {
            let (x, y) = (a.pos.x, a.pos.y);
            if x < 0.0 || y < 0.0 || x > size.w || y > size.h {
                self.diags.push(
                    Diagnostic::warning(
                        "W0201",
                        format!(
                            "pin `{name}` lies outside the part's {}x{} box",
                            size.w, size.h
                        ),
                    )
                    .with_primary(pin_spans[name.as_str()], "anchor outside bounding box"),
                );
            }
        }
        let scope = self.scopes.entry(file.to_path_buf()).or_default();
        scope.parts.insert(d.name.node.clone(), self.partdefs.len());
        self.partdefs.push((
            PartTemplate {
                back,
                size,
                pins,
                symbol,
            },
            d.name.span,
        ));
    }

    fn lower_connector(&mut self, c: &ast::ConnectorDecl, default_view: ConnectorView) {
        let id = self.full(&c.id.node);
        if !self.declare(&id, c.id.span, "connector") {
            return;
        }
        self.connectors
            .insert(id.clone(), (c.clone(), default_view));
        let mut grid: Option<(u32, u32, Span)> = None;
        let mut cells: Vec<Option<Spanned<String>>> = Vec::new();
        let mut have_pins = false;
        let mut fill_columns = false;
        let mut exit = ConnectorExit::Right;
        let mut view = default_view;
        let mut labels: Vec<(ast::PinName, String)> = Vec::new();
        let mut ok = true;
        let mut face_style = None;
        let mut shell = None;
        let mut sized = false;
        let mut cell = Size { w: 30.0, h: 28.0 };
        let mut key = None;
        // `Some(true)`: labels outside, `Some(false)`: beside, `None`: by their width.
        let mut labels_outside: Option<bool> = None;
        let mut sides: Vec<(ast::PinName, Dir)> = Vec::new();

        for e in &c.entries {
            match e {
                ConnectorEntry::Grid { rows, cols, span } => {
                    if rows.node == 0 || cols.node == 0 {
                        self.error(
                            "E0113",
                            *span,
                            "grid dimensions must be at least 1x1",
                            "invalid grid",
                        );
                        ok = false;
                    }
                    grid = Some((rows.node, cols.node, *span));
                }
                ConnectorEntry::Pins(items) => {
                    have_pins = true;
                    for it in items {
                        match it {
                            PinItem::Single(p) => cells.push(Some(p.clone())),
                            PinItem::Hole(_) => cells.push(None),
                            PinItem::Range { from, to, span } => {
                                match expand_range(&from.node, &to.node) {
                                    Ok(names) => cells.extend(
                                        names.into_iter().map(|n| Some(Spanned::new(n, *span))),
                                    ),
                                    Err(why) => {
                                        self.error(
                                            "E0105",
                                            *span,
                                            format!(
                                                "malformed pin range `{}..{}`",
                                                from.node, to.node
                                            ),
                                            why,
                                        );
                                        ok = false;
                                    }
                                }
                            }
                        }
                    }
                }
                ConnectorEntry::Fill(f) => match f.node.as_str() {
                    "rows" => fill_columns = false,
                    "columns" => fill_columns = true,
                    _ => {
                        self.error(
                            "E0113",
                            f.span,
                            "unknown fill order",
                            "expected rows or columns",
                        );
                        ok = false;
                    }
                },
                ConnectorEntry::Exit(d) => match d.node.as_str() {
                    "left" => exit = ConnectorExit::Left,
                    "right" => exit = ConnectorExit::Right,
                    "both" => exit = ConnectorExit::Both,
                    "up" | "down" => {
                        self.error(
                            "E0113",
                            d.span,
                            "vertical connector exits are not supported yet",
                            "use left, right or both",
                        );
                        ok = false;
                    }
                    _ => {
                        self.error(
                            "E0113",
                            d.span,
                            "unknown exit side",
                            "expected left, right or both",
                        );
                        ok = false;
                    }
                },
                ConnectorEntry::View(v) => {
                    if let Some(parsed) = self.parse_view(v) {
                        view = parsed;
                    }
                }
                ConnectorEntry::Style(s) => match s.node.as_str() {
                    "face" => face_style = Some(FaceKind::Cavities),
                    "pads" => face_style = Some(FaceKind::Pads),
                    "terminal" => face_style = Some(FaceKind::Terminals),
                    "list" => face_style = None,
                    _ => {
                        self.error(
                            "E0113",
                            s.span,
                            "unknown style",
                            "expected list, face, pads or terminal",
                        );
                        ok = false;
                    }
                },
                ConnectorEntry::Shell(s) => match s.node.as_str() {
                    "box" => shell = Some(Shell::Box),
                    "trapezoid" => shell = Some(Shell::Trapezoid),
                    _ => {
                        self.error(
                            "E0113",
                            s.span,
                            "unknown shell",
                            "expected box or trapezoid",
                        );
                        ok = false;
                    }
                },
                ConnectorEntry::Cell { w, h, span } => {
                    if w.node <= 0.0 || h.node <= 0.0 {
                        self.error("E0113", *span, "cell size must be positive", "invalid size");
                        ok = false;
                    }
                    cell = Size {
                        w: w.node,
                        h: h.node,
                    };
                    sized = true;
                }
                ConnectorEntry::Sides(list) => {
                    for (pin, side) in list {
                        match self.parse_side(&side.node, side.span) {
                            Some(d) => sides.push((pin.clone(), d)),
                            None => ok = false,
                        }
                    }
                }
                ConnectorEntry::Key(k) => {
                    key = self.parse_side(&k.node, k.span);
                    ok &= key.is_some();
                }
                ConnectorEntry::LabelSide(s) => match s.node.as_str() {
                    "auto" => labels_outside = None,
                    "outside" => labels_outside = Some(true),
                    "beside" => labels_outside = Some(false),
                    _ => {
                        self.error(
                            "E0113",
                            s.span,
                            "unknown label side",
                            "expected auto, outside or beside",
                        );
                        ok = false;
                    }
                },
                ConnectorEntry::Labels(ls) => {
                    labels.extend(ls.iter().map(|(p, s)| (p.clone(), s.node.clone())))
                }
            }
        }
        if !have_pins {
            self.error(
                "E0113",
                c.id.span,
                format!("connector `{}` declares no pins", c.id.node),
                "add `pins …`",
            );
            return;
        }

        // Pins in declaration order; duplicates rejected.
        let mut pin_names: Vec<Spanned<String>> = Vec::new();
        let mut cell_pins: Vec<Option<PinIdx>> = Vec::new();
        let mut seen: HashMap<String, Span> = HashMap::new();
        for cell in &cells {
            match cell {
                None => cell_pins.push(None),
                Some(p) => {
                    if let Some(prev) = seen.get(&p.node) {
                        self.diags.push(
                            Diagnostic::error(
                                "E0107",
                                format!("duplicate pin `{}` in connector `{}`", p.node, c.id.node),
                            )
                            .with_primary(p.span, "listed again here")
                            .with_secondary(*prev, "first listed here"),
                        );
                        ok = false;
                        continue;
                    }
                    seen.insert(p.node.clone(), p.span);
                    cell_pins.push(Some(PinIdx(pin_names.len())));
                    pin_names.push(p.clone());
                }
            }
        }

        let (rows, cols) = match grid {
            Some((r, cl, span)) => {
                if (r * cl) as usize != cells.len() {
                    self.diags.push(
                        Diagnostic::error(
                            "E0106",
                            format!("connector `{}` has a {r}x{cl} grid ({} cavities) but lists {} pins", c.id.node, r * cl, cells.len()),
                        )
                        .with_primary(span, format!("{} cavities", r * cl))
                        .with_help("use `-` in the pin list for an empty cavity"),
                    );
                    ok = false;
                }
                (r, cl)
            }
            None => (1, cells.len().max(1) as u32),
        };
        // `fill columns`: the n-th listed cavity goes down the columns, not along the rows. Only
        // the grid position changes; pins keep their declaration order, so IDs are unaffected.
        if fill_columns && rows > 1 && (rows * cols) as usize == cell_pins.len() {
            let (r, cl) = (rows as usize, cols as usize);
            let listed = std::mem::take(&mut cell_pins);
            cell_pins = (0..r * cl)
                .map(|at| listed[(at % cl) * r + at / cl])
                .collect();
        }

        let mut pin_labels: Vec<Option<String>> = vec![None; pin_names.len()];
        for (p, text) in labels {
            match pin_names.iter().position(|n| n.node == p.node) {
                Some(i) => pin_labels[i] = Some(text),
                None => {
                    let names: Vec<&str> = pin_names.iter().map(|n| n.node.as_str()).collect();
                    self.unknown_pin(&c.id.node, &p, &names);
                    ok = false;
                }
            }
        }
        let mut pin_sides: Vec<Option<Dir>> = vec![None; pin_names.len()];
        for (p, side) in sides {
            match pin_names.iter().position(|n| n.node == p.node) {
                Some(i) => pin_sides[i] = Some(side),
                None => {
                    let names: Vec<&str> = pin_names.iter().map(|n| n.node.as_str()).collect();
                    self.unknown_pin(&c.id.node, &p, &names);
                    ok = false;
                }
            }
        }
        if !ok {
            return;
        }

        let mut header = vec![c.id.node.as_str()];
        if let Some(n) = &c.name {
            header.push(n.node.as_str());
        }
        let geom_pins: Vec<(&str, Option<&str>)> = pin_names
            .iter()
            .zip(&pin_labels)
            .map(|(n, l)| (n.node.as_str(), l.as_deref()))
            .collect();
        let geom = ConnectorGeom::compute(rows, cols, &header, &geom_pins);
        let terminals = face_style == Some(FaceKind::Terminals);
        if !sized {
            cell = match face_style {
                Some(FaceKind::Terminals) => Size { w: 40.0, h: 88.0 },
                Some(FaceKind::Pads) => Size { w: 32.0, h: 32.0 },
                _ => cell,
            };
        }
        // A terminal strip has no mating side to be seen from.
        if terminals {
            view = ConnectorView::Mating;
        }
        // Pad labels that do not fit beside their pad go outside the end rows, turned.
        let labels_outside = face_style == Some(FaceKind::Pads)
            && rows > 1
            && labels_outside.unwrap_or_else(|| {
                pin_labels
                    .iter()
                    .flatten()
                    .any(|l| pad_label_len(l) > cell.w)
            });
        let face = face_style.map(|style| FaceStyle {
            cell,
            key,
            style,
            shell,
            labels_outside,
        });
        let size = match face {
            Some(_) => Size {
                w: f64::from(cols) * cell.w,
                h: f64::from(rows) * cell.h,
            },
            None => geom.size,
        };
        // Anchor on the edge of the cavity as drawn (mirrored in rear view).
        let face_anchor = |i: usize| {
            let at = cell_pins.iter().position(|p| *p == Some(PinIdx(i)))? as u32;
            let (row, mut col) = (at / cols, at % cols);
            if view == ConnectorView::Rear {
                col = cols - 1 - col;
            }
            let dir = pin_sides[i].unwrap_or(if row == 0 { Dir::Up } else { Dir::Down });
            let (x, y) = (f64::from(col) * cell.w, f64::from(row) * cell.h);
            // Cells keep the size the script gives them, so the wire end is put on the nearest
            // grid point: along the edge to the nearest one, across it never outside the cell.
            let inward = |v: f64, up: bool| {
                if up {
                    (v / GRID).ceil() * GRID
                } else {
                    (v / GRID).floor() * GRID
                }
            };
            let pos = match dir {
                Dir::Left => Point::new(inward(x, true), snap(y + cell.h / 2.0)),
                Dir::Right => Point::new(inward(x + cell.w, false), snap(y + cell.h / 2.0)),
                Dir::Up => Point::new(snap(x + cell.w / 2.0), inward(y, true)),
                Dir::Down => Point::new(snap(x + cell.w / 2.0), inward(y + cell.h, false)),
            };
            // A wire leaving on the side of a turned label runs straight past it.
            let outer = if row == 0 { Dir::Up } else { Dir::Down };
            let stub = match pin_labels[i].as_deref() {
                Some(l) if labels_outside && dir == outer && (row == 0 || row + 1 == rows) => {
                    PIN_STUB.max(((pad_label_len(l) + 4.0) / GRID).ceil() * GRID)
                }
                _ => PIN_STUB,
            };
            Some(Anchor { pos, dir, stub })
        };
        let pins = pin_names
            .iter()
            .zip(pin_labels.clone())
            .enumerate()
            .map(|(i, (n, label))| {
                let y = geom.row_center(i);
                let left = Anchor {
                    pos: Point::new(0.0, y),
                    dir: Dir::Left,
                    stub: PIN_STUB,
                };
                let right = Anchor {
                    pos: Point::new(geom.size.w, y),
                    dir: Dir::Right,
                    stub: PIN_STUB,
                };
                // A terminal takes a wire from below or above.
                let screws = cell_pins
                    .iter()
                    .position(|p| *p == Some(PinIdx(i)))
                    .filter(|_| terminals)
                    .map(|at| {
                        let x = snap((at as u32 % cols) as f64 * cell.w + cell.w / 2.0);
                        let row = f64::from(at as u32 / cols);
                        [(row * cell.h + cell.h, Dir::Down), (row * cell.h, Dir::Up)]
                            .map(|(y, dir)| Anchor {
                                pos: Point::new(x, snap(y)),
                                dir,
                                stub: PIN_STUB,
                            })
                            .to_vec()
                    });
                let anchors = match (face.and_then(|_| face_anchor(i)), exit) {
                    _ if screws.is_some() => screws.unwrap_or_default(),
                    (Some(a), _) => vec![a],
                    (None, ConnectorExit::Left) => vec![left],
                    (None, ConnectorExit::Right) => vec![right],
                    (None, ConnectorExit::Both) => vec![right, left],
                };
                Pin {
                    name: SmolStr::new(&n.node),
                    label,
                    anchors,
                }
            })
            .collect();

        let place = self.placement(c.at, size.h);
        self.add_node(Node {
            place,
            id: ElemId::new(id),
            label: c.name.as_ref().map(|n| n.node.clone()),
            size,
            kind: NodeKind::Connector(Connector {
                name: c.name.as_ref().map(|n| n.node.clone()),
                rows,
                cols,
                cells: cell_pins.clone(),
                face,
                exit,
                view,
                geom,
            }),
            pins,
            span: c.span,
        });
    }

    /// Lowers `show` as a copy of the connector whose pins are joined to the original's.
    fn lower_show(&mut self, s: &ast::ShowDecl, nets: &mut NetBuilder) {
        let target = self.full(&s.target.node);
        let Some((mut decl, default_view)) = self.connectors.get(&target).cloned() else {
            self.error(
                "E0102",
                s.target.span,
                format!("unknown connector `{}`", s.target.node),
                "`show` draws a connector declared earlier",
            );
            return;
        };
        decl.id = s.id.clone();
        decl.at = s.at;
        decl.span = s.span;
        for a in &s.attrs {
            let value = Spanned::new(a.value.text.clone(), a.value.span);
            let entry = match a.key.node.as_str() {
                "view" => ConnectorEntry::View(value),
                "style" => ConnectorEntry::Style(value),
                _ => {
                    self.unknown_attr(a, "view, style");
                    continue;
                }
            };
            // The last entry of a kind wins.
            decl.entries.push(entry);
        }
        self.lower_connector(&decl, default_view);
        let find = |id: &str| self.node_index.get(&ElemId::new(id)).copied();
        let (Some(from), Some(to)) = (find(&target), find(&self.full(&s.id.node))) else {
            return;
        };
        for pin in 0..self.nodes[from.0]
            .pins
            .len()
            .min(self.nodes[to.0].pins.len())
        {
            nets.through.push((
                PinRef {
                    node: from,
                    pin: PinIdx(pin),
                },
                PinRef {
                    node: to,
                    pin: PinIdx(pin),
                },
            ));
        }
    }

    fn lower_part(&mut self, p: &ast::PartDecl) {
        let id = self.full(&p.id.node);
        if !self.declare(&id, p.id.span, "part") {
            return;
        }
        let known = &self.scopes[&self.cx.file].parts;
        let Some((tpl, _)) = known.get(&p.def.node).map(|&i| &self.partdefs[i]) else {
            let mut d = Diagnostic::error("E0104", format!("unknown partdef `{}`", p.def.node))
                .with_primary(p.def.span, "not defined or imported");
            if let Some(s) = suggest(&p.def.node, known.keys().map(String::as_str)) {
                d = d.with_help(format!("did you mean `{s}`?"));
            } else {
                d = d.with_help("define it with `partdef` or `import` a library that does");
            }
            self.diags.push(d);
            return;
        };
        let (size, symbol, back) = (tpl.size, tpl.symbol, tpl.back);
        let mut pins: Vec<Pin> = tpl
            .pins
            .iter()
            .map(|(name, a)| Pin {
                name: name.clone(),
                label: None,
                anchors: vec![*a],
            })
            .collect();
        let (mut label, mut text, mut label_side) = (None, None, None);
        let mut turns = 0;
        let mut tag = TagAttrs::default();
        for a in &p.attrs {
            if self.tag_attr(&mut tag, a) {
                continue;
            }
            match a.key.node.as_str() {
                "label" => label = Some(a.value.text.clone()),
                "text" => text = Some(a.value.text.clone()),
                "label_side" => label_side = self.parse_side(&a.value.text, a.value.span),
                "rotate" => turns = self.parse_turns(&a.value),
                _ => self.unknown_attr(
                    a,
                    "label, label_side, text, rotate, tag, tag_fill, tag_color",
                ),
            }
        }
        let tag = tag.finish();
        let (size, unturned) = turn(size, &mut pins, turns);
        let place = self.placement(p.at, size.h);
        self.add_node(Node {
            place,
            id: ElemId::new(id),
            label,
            kind: NodeKind::Part(Part {
                def: SmolStr::new(&p.def.node),
                symbol,
                back,
                text,
                tag,
                label_side,
                turns,
                unturned,
            }),
            size,
            pins,
            span: p.span,
        });
    }

    fn lower_wire(&mut self, w: &ast::WireDecl, nets: &mut NetBuilder) {
        let id = w.id.as_ref().map(|i| self.full(&i.node));
        if let (Some(full), Some(i)) = (&id, &w.id) {
            if !self.declare(full, i.span, "wire") {
                return;
            }
        }
        // `gap` belongs to a pair, not to the wire's style.
        let mut gap = PAIR_GAP;
        let mut attrs = Vec::with_capacity(w.attrs.len());
        for a in &w.attrs {
            if a.key.node != "gap" {
                attrs.push(a.clone());
                continue;
            }
            match a.value.text.parse::<f64>() {
                Ok(g) if (4.0..=24.0).contains(&g) && w.pair.is_some() => gap = g,
                _ => self.error(
                    "E0113",
                    a.value.span,
                    "invalid pair gap",
                    "`gap` is 4 to 24 (px) and needs `pairs`",
                ),
            }
        }
        let own_gap = if w.pair.is_some() { gap } else { 0.0 };
        let first = self.lower_wire_ends(
            (&w.from, &w.to),
            &attrs,
            (id, w.span),
            w.via.clone(),
            nets,
            (None, own_gap),
        );
        if let (Some(pair), Some(first)) = (&w.pair, first) {
            self.lower_wire_ends(
                (&pair.from, &pair.to),
                &pair.attrs,
                (None, pair.span),
                Vec::new(),
                nets,
                (Some(first), gap),
            );
        }
    }

    /// One wire of a `wire` item. Returns its ID when it was added.
    fn lower_wire_ends(
        &mut self,
        (from, to): (&ast::Endpoint, &ast::Endpoint),
        attrs: &[Attr],
        (id, span): (Option<String>, Span),
        via: Vec<ast::At>,
        nets: &mut NetBuilder,
        follow: (Option<ElemId>, f64),
    ) -> Option<ElemId> {
        if let (ast::Endpoint::End(_), ast::Endpoint::End(_)) = (from, to) {
            self.error(
                "E0113",
                span,
                "a wire needs at least one pin",
                "both sides are `end`",
            );
            return None;
        }
        // Resolve the pins first: a free end takes its ID from the pin it hangs on.
        let pins = [from, to].map(|e| match e {
            ast::Endpoint::Pin(r) => Some(self.resolve_pin(r)),
            ast::Endpoint::End(_) => None,
        });
        let style = self.wire_style(attrs, WireStyle::default())?;
        if pins.iter().any(|p| matches!(p, Some(None))) {
            return None;
        }
        let pins = pins.map(Option::flatten);
        let (a, b, auto_id) = match (from, to, pins) {
            (_, _, [Some(a), Some(b)]) => (a, b, None),
            (_, ast::Endpoint::End(e), [Some(a), None]) => {
                let (b, auto_id) = self.add_wire_end(e, a, id.as_deref());
                (a, b, Some(auto_id))
            }
            (ast::Endpoint::End(e), _, [None, Some(b)]) => {
                let (a, auto_id) = self.add_wire_end(e, b, id.as_deref());
                (a, b, Some(auto_id))
            }
            _ => return None,
        };
        if a == b {
            self.error(
                "E0113",
                span,
                "wire connects a pin to itself",
                "both ends are the same pin",
            );
            return None;
        }
        let via = via
            .iter()
            .map(|p| self.cx.offset + Point::new(p.x, p.y))
            .collect();
        Some(nets.add_wire(self, id.or(auto_id), [a, b], style, (via, span), follow))
    }

    /// The end of a wire whose other side is `pin`, and the ID to give the wire when it has
    /// none. `wire` is the wire's ID, if written.
    fn add_wire_end(
        &mut self,
        e: &ast::EndDecl,
        pin: PinRef,
        wire: Option<&str>,
    ) -> (PinRef, String) {
        let path = self.pin_path(pin);
        let base = match wire {
            Some(w) => format!("{w}/end"),
            None => format!("{path}/end"),
        };
        let (end, n) = self.add_end(e, &base);
        let wire_id = if n == 1 {
            format!("{path}--end")
        } else {
            format!("{path}--end~{n}")
        };
        (end, wire_id)
    }

    /// Creates the label node of a free wire end, with ID `base` or `base~n` if that is taken.
    /// Returns its pin and `n`.
    fn add_end(&mut self, e: &ast::EndDecl, base: &str) -> (PinRef, usize) {
        // `base` has a `/`, so it cannot clash with a written ID.
        let mut id = base.to_string();
        let mut n = 1;
        while self.node_index.contains_key(&ElemId::new(&id)) {
            n += 1;
            id = format!("{base}~{n}");
        }

        let text = e.text.node.clone();
        let lines: Vec<&str> = text.lines().collect();
        let widest = lines
            .iter()
            .map(|l| text_width(l, END_FONT))
            .fold(0.0, f64::max);
        // Multiples of 8 keep all four anchors on the grid.
        let size = Size {
            w: crate::geom::round_up(widest + 8.0, 8.0),
            h: if lines.is_empty() {
                8.0
            } else {
                crate::geom::round_up(lines.len() as f64 * END_LINE + 2.0, 8.0)
            },
        };
        let anchors = [
            (0.0, size.h / 2.0, Dir::Left),
            (size.w, size.h / 2.0, Dir::Right),
            (size.w / 2.0, 0.0, Dir::Up),
            (size.w / 2.0, size.h, Dir::Down),
        ]
        .into_iter()
        .map(|(x, y, dir)| Anchor {
            pos: Point::new(x, y),
            dir,
            stub: 0.0,
        })
        .collect();
        // Unlike other module pieces, an end without `at` is not stacked: layout puts it
        // beside its pin.
        let at = e.at.map(|a| Point::new(a.x, a.y));
        let place = Placement {
            page: self.cx.page,
            group: self.cx.group,
            at: at.map(|p| self.cx.offset + p),
        };
        let node = self.add_node(Node {
            place,
            id: ElemId::new(&id),
            label: None,
            kind: NodeKind::End { text },
            size,
            pins: vec![Pin {
                name: SmolStr::new("J"),
                label: None,
                anchors,
            }],
            span: e.span,
        });
        (
            PinRef {
                node,
                pin: PinIdx(0),
            },
            n,
        )
    }

    /// The sheath node of a cable. Its cores are wired by [`Self::lower_cores`].
    fn lower_cable(&mut self, c: &ast::CableDecl) {
        let id = self.full(&c.id.node);
        if !self.declare(&id, c.id.span, "cable") {
            return;
        }
        let (mut turns, mut pitch, mut numbers) = (0, CORE_PITCH, true);
        let mut right: Option<(Vec<u32>, Span)> = None;
        for a in &c.attrs {
            match a.key.node.as_str() {
                "rotate" => turns = self.parse_turns(&a.value),
                // Multiples of 8 keep the cores, half a pitch in, on the grid.
                "pitch" => match a.value.text.parse::<f64>() {
                    Ok(p) if [8.0, 16.0, 24.0, 32.0].contains(&p) => pitch = p,
                    _ => self.error(
                        "E0113",
                        a.value.span,
                        "invalid pitch",
                        "expected 8, 16, 24 or 32",
                    ),
                },
                "numbers" => numbers = self.parse_switch(&a.value),
                "right" => {
                    let list: Option<Vec<u32>> = a
                        .value
                        .text
                        .split(',')
                        .map(|v| v.trim().parse().ok())
                        .collect();
                    match list {
                        Some(l) => right = Some((l, a.value.span)),
                        None => self.error(
                            "E0113",
                            a.value.span,
                            "invalid core order",
                            "expected core numbers, e.g. \"2,1,3\"",
                        ),
                    }
                }
                _ => self.unknown_attr(a, "rotate, pitch, right, numbers"),
            }
        }
        if c.cores.is_empty() {
            self.error("E0113", c.id.span, "cable without cores", "add `#1 a -- b`");
            return;
        }
        let name = c.name.as_ref().map(|n| n.node.clone());
        let text = name.as_deref().map_or(0.0, |n| text_width(n, 11.0));
        let width = crate::geom::round_up((text + 24.0).max(96.0), 8.0);
        let height = c.cores.len() as f64 * pitch;
        if let Some((order, span)) = &right {
            let mut want: Vec<u32> = c.cores.iter().map(|core| core.number.node).collect();
            let mut have = order.clone();
            want.sort_unstable();
            have.sort_unstable();
            if want != have {
                self.error(
                    "E0113",
                    *span,
                    "`right` must list every core once",
                    "does not match the cores",
                );
                return;
            }
        }
        let mut cores: Vec<u32> = Vec::new();
        let mut hidden = Vec::new();
        let mut pins = Vec::new();
        for (i, core) in c.cores.iter().enumerate() {
            let n = core.number.node;
            if cores.contains(&n) {
                self.error(
                    "E0107",
                    core.number.span,
                    format!("duplicate core `#{n}`"),
                    "numbered again here",
                );
                return;
            }
            cores.push(n);
            let shown = core
                .attrs
                .iter()
                .filter(|a| a.key.node == "number")
                .fold(numbers, |_, a| self.parse_switch(&a.value));
            hidden.push(!shown);
            // The far side of the sheath may list the cores in another order.
            let across = right
                .as_ref()
                .and_then(|(order, _)| order.iter().position(|&m| m == n))
                .unwrap_or(i);
            let y = |row: usize| row as f64 * pitch + pitch / 2.0;
            for (side, x, dir, y) in [
                ("L", 0.0, Dir::Left, y(i)),
                ("R", width, Dir::Right, y(across)),
            ] {
                pins.push(Pin {
                    name: SmolStr::new(format!("{side}{n}")),
                    label: None,
                    anchors: vec![Anchor {
                        pos: Point::new(x, y),
                        dir,
                        stub: PIN_STUB,
                    }],
                });
            }
        }
        let size = Size {
            w: width,
            h: height,
        };
        let (size, _) = turn(size, &mut pins, turns);
        let place = self.placement(c.at, size.h);
        self.add_node(Node {
            place,
            id: ElemId::new(id),
            label: None,
            kind: NodeKind::Cable {
                name,
                cores,
                hidden,
                turns,
            },
            size,
            pins,
            span: c.span,
        });
    }

    /// Each core is two wires: one into the sheath and one out of it.
    fn lower_cores(&mut self, c: &ast::CableDecl, nets: &mut NetBuilder) {
        let cable = self.full(&c.id.node);
        let Some(&node) = self.node_index.get(&ElemId::new(&cable)) else {
            return;
        };
        for (i, core) in c.cores.iter().enumerate() {
            // The sheath is missing when its declaration was rejected.
            if self.nodes[node.0].pins.len() <= 2 * i + 1 {
                return;
            }
            let sheath = [2 * i, 2 * i + 1].map(|pin| PinRef {
                node,
                pin: PinIdx(pin),
            });
            let ends = [&core.from, &core.to];
            for side in 0..2 {
                // `color=BK..RD`: one colour before the sheath, another after it.
                let attrs: Vec<Attr> = core
                    .attrs
                    .iter()
                    // `number` belongs to the sheath, not to the wire.
                    .filter(|a| a.key.node != "number")
                    .map(|a| {
                        let mut a = a.clone();
                        if matches!(a.key.node.as_str(), "color" | "colour") {
                            if let Some((before, after)) = a.value.text.split_once("..") {
                                a.value.text = [before, after][side].to_string();
                            }
                        }
                        a
                    })
                    .collect();
                let Some(style) = self.wire_style(&attrs, WireStyle::default()) else {
                    break;
                };
                let id = format!("{cable}#{}{}", core.number.node, ["a", "b"][side]);
                let other = match ends[side] {
                    ast::Endpoint::Pin(r) => match self.resolve_pin(r) {
                        Some(p) => p,
                        None => continue,
                    },
                    ast::Endpoint::End(e) => self.add_end(e, &format!("{id}/end")).0,
                };
                // Written order is kept: the first side runs into the sheath.
                let run = if side == 0 {
                    [other, sheath[0]]
                } else {
                    [sheath[1], other]
                };
                nets.add_wire(
                    self,
                    Some(id),
                    run,
                    style,
                    (Vec::new(), core.span),
                    (None, 0.0),
                );
            }
            nets.through.push((sheath[0], sheath[1]));
        }
    }

    fn lower_block(&mut self, b: &ast::BlockDecl) {
        let id = self.full(&b.id.node);
        if !self.declare(&id, b.id.span, "block") {
            return;
        }
        let (mut fill, mut rounded) = (None, false);
        let mut tag = TagAttrs::default();
        for a in &b.attrs {
            if self.tag_attr(&mut tag, a) {
                continue;
            }
            match a.key.node.as_str() {
                "fill" => fill = self.parse_color(&a.value),
                "corner" => match a.value.text.as_str() {
                    "round" => rounded = true,
                    "sharp" => rounded = false,
                    _ => self.error(
                        "E0113",
                        a.value.span,
                        "unknown corner",
                        "expected `sharp` or `round`",
                    ),
                },
                _ => self.unknown_attr(a, "fill, corner, tag, tag_fill, tag_color"),
            }
        }
        let tag = tag.finish();

        // Left, right, top, bottom.
        let mut sides: [Vec<&ast::PinName>; 4] = Default::default();
        let mut seen: Vec<&str> = Vec::new();
        for (side, pins) in &b.sides {
            let Some(k) = SIDES.iter().position(|(name, _)| *name == side.node) else {
                self.error(
                    "E0113",
                    side.span,
                    format!("unknown block side `{}`", side.node),
                    "expected size, left, right, top or bottom",
                );
                continue;
            };
            for pin in pins {
                if seen.contains(&pin.node.as_str()) {
                    self.error(
                        "E0107",
                        pin.span,
                        format!("duplicate pin `{}`", pin.node),
                        "listed again here",
                    );
                    continue;
                }
                seen.push(&pin.node);
                sides[k].push(pin);
            }
        }

        let title = b.title.as_ref().map_or(String::new(), |t| t.node.clone());
        let widest = |pins: &[&ast::PinName]| {
            pins.iter()
                .map(|p| text_width(&p.node, 9.0))
                .fold(0.0, f64::max)
        };
        // Pins above and below are spread far enough apart for their names.
        let across = |pins: &[&ast::PinName]| {
            crate::geom::round_up((widest(pins) + 8.0).max(CORE_PITCH), 8.0)
        };
        let title_w = title
            .lines()
            .map(|l| text_width(l, 12.0))
            .fold(0.0, f64::max);
        let [left, right, top, bottom] = &sides;
        let need_w = (title_w + widest(left) + widest(right) + 24.0)
            .max(top.len() as f64 * across(top) + 16.0)
            .max(bottom.len() as f64 * across(bottom) + 16.0)
            .max(96.0);
        let rows = |n: usize| if n > 0 { 16.0 } else { 0.0 };
        let need_h =
            (title.lines().count() as f64 * 16.0 + 16.0 + rows(top.len()) + rows(bottom.len()))
                .max(left.len().max(right.len()) as f64 * CORE_PITCH + 16.0)
                .max(48.0);
        let size = match &b.size {
            Some((w, h)) => Size {
                w: crate::geom::round_up(w.node.max(GRID), GRID),
                h: crate::geom::round_up(h.node.max(GRID), GRID),
            },
            None => Size {
                w: crate::geom::round_up(need_w, 8.0),
                h: crate::geom::round_up(need_h, 8.0),
            },
        };

        let mut pins: Vec<Pin> = Vec::new();
        let pin = |name: &str, side: usize, along: f64| {
            let dir = SIDES[side].1;
            let pos = match dir {
                Dir::Left => Point::new(0.0, along),
                Dir::Right => Point::new(size.w, along),
                Dir::Up => Point::new(along, 0.0),
                Dir::Down => Point::new(along, size.h),
            };
            Pin {
                name: SmolStr::new(name),
                label: None,
                anchors: vec![Anchor {
                    pos,
                    dir,
                    stub: PIN_STUB,
                }],
            }
        };
        let length = |side: usize| if side < 2 { size.h } else { size.w };
        for (side, list) in sides.iter().enumerate() {
            let pitch = if side < 2 { CORE_PITCH } else { across(list) };
            let start = snap((length(side) - list.len().saturating_sub(1) as f64 * pitch) / 2.0);
            for (i, name) in list.iter().enumerate() {
                pins.push(pin(&name.node, side, start + i as f64 * pitch));
            }
        }
        let named = pins.len();
        for (side, list) in sides.iter().enumerate() {
            if list.is_empty() && !seen.contains(&SIDES[side].0) {
                pins.push(pin(SIDES[side].0, side, snap(length(side) / 2.0)));
            }
        }

        let place = self.placement(b.at, size.h);
        self.add_node(Node {
            place,
            id: ElemId::new(id),
            label: None,
            kind: NodeKind::Block {
                title,
                fill,
                rounded,
                named,
                tag,
            },
            size,
            pins,
            span: b.span,
        });
    }

    /// A picture: a part with artwork, no pins and no definition.
    fn lower_image(&mut self, i: &ast::ImageDecl) {
        let id = self.full(&i.id.node);
        if !self.declare(&id, i.id.span, "image") {
            return;
        }
        let (mut size, mut label, mut label_side) = (None, None, None);
        let (mut turns, mut back) = (0, false);
        for a in &i.attrs {
            match a.key.node.as_str() {
                "size" => {
                    size = a.value.text.split_once('x').and_then(|(w, h)| {
                        let n = |s: &str| s.parse::<f64>().ok().filter(|v| *v > 0.0);
                        Some(Size { w: n(w)?, h: n(h)? })
                    });
                    if size.is_none() {
                        self.error(
                            "E0113",
                            a.value.span,
                            "invalid size",
                            "expected width x height, e.g. 320x240",
                        );
                    }
                }
                "layer" => match a.value.text.as_str() {
                    "back" => back = true,
                    "front" => back = false,
                    _ => self.error(
                        "E0113",
                        a.value.span,
                        "unknown layer",
                        "expected `back` or `front`",
                    ),
                },
                "label" => label = Some(a.value.text.clone()),
                "label_side" => label_side = self.parse_side(&a.value.text, a.value.span),
                "rotate" => turns = self.parse_turns(&a.value),
                _ => self.unknown_attr(a, "size, layer, label, label_side, rotate"),
            }
        }
        let file = self.cx.file.clone();
        let symbol = self.load_asset(&i.path, &file);
        let Some(size) = size else {
            if !i.attrs.iter().any(|a| a.key.node == "size") {
                self.error("E0113", i.id.span, "image without a size", "add [size=WxH]");
            }
            return;
        };
        let (size, unturned) = turn(size, &mut [], turns);
        let place = self.placement(i.at, size.h);
        self.add_node(Node {
            place,
            id: ElemId::new(id),
            label,
            kind: NodeKind::Part(Part {
                def: SmolStr::default(),
                symbol,
                back,
                text: None,
                tag: None,
                label_side,
                turns,
                unturned,
            }),
            size,
            pins: Vec::new(),
            span: i.span,
        });
    }

    fn parse_color(&mut self, value: &ast::Value) -> Option<Color> {
        match WireColor::parse(&value.text) {
            Some(WireColor { base, stripe: None }) => Some(base),
            _ => {
                self.error(
                    "E0108",
                    value.span,
                    format!("unknown colour `{}`", value.text),
                    "expected a code such as RD, or #rrggbb",
                );
                None
            }
        }
    }

    /// Reads `tag`, `tag_fill` and `tag_color` into `tag`. False for any other attribute.
    fn tag_attr(&mut self, tag: &mut TagAttrs, a: &Attr) -> bool {
        match a.key.node.as_str() {
            "tag" => tag.on = Some(self.parse_switch(&a.value)),
            "tag_fill" => tag.fill = self.parse_color(&a.value),
            "tag_color" | "tag_colour" => tag.ink = self.parse_color(&a.value),
            _ => return false,
        }
        true
    }

    /// `yes`/`no`; a key written alone is yes.
    fn parse_switch(&mut self, value: &ast::Value) -> bool {
        match value.text.as_str() {
            "true" | "yes" => true,
            "false" | "no" => false,
            _ => {
                self.error("E0113", value.span, "expected yes or no", "");
                true
            }
        }
    }

    fn parse_turns(&mut self, value: &ast::Value) -> u8 {
        match value.text.as_str() {
            "0" => 0,
            "90" => 1,
            "180" => 2,
            "270" => 3,
            other => {
                self.error(
                    "E0113",
                    value.span,
                    format!("invalid rotation `{other}`"),
                    "expected 0, 90, 180 or 270 (clockwise)",
                );
                0
            }
        }
    }

    fn lower_bus(&mut self, b: &ast::BusDecl, nets: &mut NetBuilder) {
        let name = self.full(&b.name.node);
        if !self.declare(&format!("net:{name}"), b.name.span, "net") {
            return;
        }
        let (mut color, mut width, mut label) = (WireColor::default(), None, None);
        for a in &b.attrs {
            match a.key.node.as_str() {
                "color" | "colour" => match WireColor::parse(&a.value.text) {
                    Some(c) => color = c,
                    None => self.error(
                        "E0108",
                        a.value.span,
                        format!("unknown wire colour `{}`", a.value.text),
                        "use IEC 60757 codes such as RD, or #rrggbb",
                    ),
                },
                "width" => match a.value.text.parse::<f64>() {
                    Ok(w) if (0.5..=24.0).contains(&w) => width = Some(w),
                    _ => self.error(
                        "E0113",
                        a.value.span,
                        "invalid width",
                        "expected 0.5 to 24 (px)",
                    ),
                },
                "label" => label = Some(a.value.text.clone()),
                _ => self.unknown_attr(a, "color, width, label"),
            }
        }
        let mut members: Vec<(PinRef, Span)> = Vec::new();
        for m in &b.members {
            let Some(pin) = self.resolve_pin(m) else {
                return;
            };
            if members.iter().any(|(p, _)| *p == pin) {
                self.error(
                    "E0107",
                    m.span,
                    format!("`{}` is on bus `{}` twice", self.pin_path(pin), b.name.node),
                    "listed again here",
                );
                return;
            }
            members.push((pin, m.span));
        }
        if members.len() < 2 {
            self.error(
                "E0113",
                b.span,
                "a bus needs at least two pins",
                "list the pins it feeds",
            );
            return;
        }
        // Every pin must be able to leave the way the first one does.
        let first = members[0].0;
        let Some(dir) = self.nodes[first.node.0].pins[first.pin.0]
            .anchors
            .first()
            .map(|a| a.dir)
        else {
            return;
        };
        for (pin, span) in &members {
            let has = self.nodes[pin.node.0].pins[pin.pin.0]
                .anchors
                .iter()
                .any(|a| a.dir == dir);
            if !has {
                self.error(
                    "E0113",
                    *span,
                    format!(
                        "bus pin `{}` cannot leave {}",
                        self.pin_path(*pin),
                        dir_word(dir)
                    ),
                    format!(
                        "the first pin of the bus leaves {}, and all of them must",
                        dir_word(dir)
                    ),
                );
                return;
            }
        }
        let Some(net_no) = nets.add_bus(self, name.clone(), b.name.span, &members) else {
            return;
        };
        nets.buses.push(PendingBus {
            name,
            net_no,
            color,
            width,
            label,
            members: members.into_iter().map(|m| m.0).collect(),
            dir,
            span: b.span,
        });
    }

    fn finish_buses(&mut self, buses: Vec<PendingBus>) -> Vec<Bus> {
        buses
            .into_iter()
            .map(|b| Bus {
                id: ElemId::new(format!("bus:{}", b.name)),
                label: b
                    .label
                    .or_else(|| Some(b.name.clone()))
                    .filter(|l| !l.is_empty()),
                name: b.name,
                color: b.color,
                width: b.width,
                members: b.members,
                dir: b.dir,
                net: NetIdx(b.net_no),
                span: b.span,
            })
            .collect()
    }

    /// A `legend`: the colours of the wires drawn on its sheet, or the ones it lists.
    fn lower_legend(
        &mut self,
        l: &ast::LegendDecl,
        wires: &[Wire],
        buses: &[Bus],
        names: Option<Language>,
    ) -> Option<Note> {
        let id = self.full(&l.id.node);
        if !self.declare(&id, l.id.span, "legend") {
            return None;
        }
        let mut title = None;
        for a in &l.attrs {
            match a.key.node.as_str() {
                "title" => title = Some(a.value.text.clone()).filter(|t| !t.is_empty()),
                _ => self.unknown_attr(a, "title"),
            }
        }
        let language = names.unwrap_or(Language::En);
        let describe = |c: &WireColor| -> String {
            match c.name(language) {
                Some(n) => n
                    .split('-')
                    .map(|w| {
                        let mut ch = w.chars();
                        ch.next().map_or(String::new(), |f| {
                            f.to_uppercase().collect::<String>() + &ch.as_str().to_lowercase()
                        })
                    })
                    .collect::<Vec<_>>()
                    .join("-"),
                None => c.code(),
            }
        };
        let mut rows: Vec<(WireColor, String)> = Vec::new();
        if l.entries.is_empty() {
            let page = self.cx.page;
            let used = wires
                .iter()
                .filter(|w| self.nodes[w.ends[0].node.0].place.page == page)
                .map(|w| w.color)
                .chain(
                    buses
                        .iter()
                        .filter(|b| self.nodes[b.members[0].node.0].place.page == page)
                        .map(|b| b.color),
                );
            for c in used {
                if !rows.iter().any(|(r, _)| *r == c) {
                    rows.push((c, describe(&c)));
                }
            }
        } else {
            for (colour, text) in &l.entries {
                let Some(c) = WireColor::parse(&colour.text).filter(|_| !colour.quoted) else {
                    self.diags.push(
                        Diagnostic::error(
                            "E0108",
                            format!("unknown wire colour `{}`", colour.text),
                        )
                        .with_primary(colour.span, "not a colour")
                        .with_help("write a colour code such as RD, then the text for it"),
                    );
                    return None;
                };
                let text = text
                    .as_ref()
                    .map_or_else(|| describe(&c), |t| t.node.clone());
                rows.push((c, text));
            }
        }
        if rows.is_empty() {
            self.diags.push(
                Diagnostic::warning("W0204", format!("legend `{id}` has no wires to list"))
                    .with_primary(l.span, "no wire on this sheet has a colour"),
            );
        }
        let (title_h, row_h) = (if title.is_some() { 26.0 } else { 6.0 }, 20.0);
        let widest = rows
            .iter()
            .map(|(_, t)| text_width(t, 11.0))
            .chain(title.iter().map(|t| text_width(t, 12.0) * 1.1))
            .fold(60.0, f64::max);
        let size = Size {
            w: crate::geom::round_up(widest + 64.0, 10.0),
            h: crate::geom::round_up(title_h + rows.len() as f64 * row_h + 6.0, 2.0),
        };
        let place = self.placement(l.at, size.h);
        Some(Note {
            id: ElemId::new(id),
            kind: NoteKind::Legend,
            text: String::new(),
            attach: None,
            leader: None,
            table: None,
            tag: None,
            legend: Some(Legend { title, rows }),
            size,
            style: TextStyle::default(),
            place,
            span: l.span,
        })
    }

    fn lower_unused(&mut self, u: &ast::UnusedDecl) {
        for t in &u.targets {
            let pins = match &t.pins {
                None => self.all_pins(&t.node),
                Some((first, None)) => self.resolve_pins(t, vec![first.node.clone()]),
                Some((first, Some(last))) => match expand_range(&first.node, &last.node) {
                    Ok(names) => self.resolve_pins(t, names),
                    Err(why) => {
                        self.error(
                            "E0105",
                            t.span,
                            format!("malformed pin range `{}..{}`", first.node, last.node),
                            why,
                        );
                        continue;
                    }
                },
            };
            self.unused.extend(pins);
        }
    }

    fn resolve_pins(&mut self, t: &ast::UnusedTarget, names: Vec<String>) -> Vec<PinRef> {
        names
            .into_iter()
            .filter_map(|name| {
                self.resolve_pin(&ast::PinRef {
                    node: t.node.clone(),
                    pin: Spanned::new(name, t.span),
                    span: t.span,
                })
            })
            .collect()
    }

    /// Every pin of a component, or every port of a module instance.
    fn all_pins(&mut self, id: &ast::Ident) -> Vec<PinRef> {
        let full = self.full(&id.node);
        if let Some(&node) = self.node_index.get(&ElemId::new(&full)) {
            return (0..self.nodes[node.0].pins.len())
                .map(|pin| PinRef {
                    node,
                    pin: PinIdx(pin),
                })
                .collect();
        }
        if let Some(ports) = self.instances.get(&full) {
            return ports.values().copied().collect();
        }
        self.unknown_node(id);
        Vec::new()
    }

    fn lower_net(&mut self, n: &ast::NetDecl, nets: &mut NetBuilder) {
        let name = self.full(&n.name.node);
        let net_id = format!("net:{name}");
        if !self.declare(&net_id, n.name.span, "net") {
            return;
        }
        let Some(style) = self.wire_style(&n.attrs, WireStyle::default()) else {
            return;
        };
        if style.label.is_some() {
            self.error(
                "E0113",
                n.name.span,
                "`label` is set per member, not per net",
                "remove `label` here",
            );
        }
        if !n.splices.is_empty() && !n.members.is_empty() {
            self.error(
                "E0113",
                n.name.span,
                "a net with `splice` blocks lists every member in one",
                "has members outside the blocks",
            );
            return;
        }
        // Without blocks, all members share one splice.
        let blocks: Vec<(Option<&ast::SpliceDecl>, &[ast::NetMember])> = if n.splices.is_empty() {
            vec![(None, &n.members[..])]
        } else {
            n.splices
                .iter()
                .map(|s| (Some(s), &s.members[..]))
                .collect()
        };

        let mut splices: Vec<SpliceMembers<'_>> = Vec::new();
        let mut seen: Vec<(PinRef, Span)> = Vec::new();
        let (mut ok, mut count) = (true, 0);
        for (i, (block, members)) in blocks.into_iter().enumerate() {
            let number = (i + 1).to_string();
            let named = block.and_then(|b| b.name.as_ref());
            let tag = named.map_or(number.clone(), |name| name.node.clone());
            let legacy = format!("{name}#{tag}");
            // An unnamed block of several is named by its first pin, not by its place in the
            // script, so adding a block before it keeps its saved position.
            let id = match (block, named) {
                (Some(_), None) => members
                    .iter()
                    .filter_map(|m| match &m.pin {
                        ast::Endpoint::Pin(r) => Some(format!("{}.{}", r.node.node, r.pin.node)),
                        ast::Endpoint::End(_) => None,
                    })
                    .min()
                    .map_or(legacy.clone(), |p| format!("{name}#@{p}")),
                _ => legacy.clone(),
            };
            if let Some(block) = block {
                if splices.iter().any(|s| s.id == id) {
                    self.error(
                        "E0101",
                        block.span,
                        format!("duplicate splice `{tag}`"),
                        "used again here",
                    );
                    ok = false;
                }
                if members.is_empty() {
                    self.error("E0110", block.span, "empty `splice`", "needs a member");
                    ok = false;
                }
            }
            let mut list = Vec::new();
            for m in members {
                let style = self.wire_style(&m.attrs, style.clone());
                let (target, span) = match &m.pin {
                    ast::Endpoint::End(e) => (Some(MemberEnd::Free(e)), e.span),
                    ast::Endpoint::Pin(r) => (self.resolve_pin(r).map(MemberEnd::Pin), r.span),
                };
                let (Some(target), Some(style)) = (target, style) else {
                    ok = false;
                    continue;
                };
                if let MemberEnd::Pin(pin) = target {
                    if let Some((_, prev)) = seen.iter().find(|(p, _)| *p == pin) {
                        self.diags.push(
                            Diagnostic::warning(
                                "W0202",
                                format!(
                                    "pin `{}` is listed twice in net `{}`",
                                    self.pin_path(pin),
                                    n.name.node
                                ),
                            )
                            .with_primary(span, "listed again here")
                            .with_secondary(*prev, "first listed here"),
                        );
                        continue;
                    }
                    seen.push((pin, span));
                }
                count += 1;
                list.push((target, style, span));
            }
            splices.push(SpliceMembers {
                id,
                legacy,
                members: list,
            });
        }
        if !ok {
            return;
        }
        if count < 2 {
            self.diags.push(
                Diagnostic::error(
                    "E0110",
                    format!("net `{}` needs at least 2 members", n.name.node),
                )
                .with_primary(n.name.span, format!("{count} distinct member(s)")),
            );
            return;
        }
        nets.add_net(self, n, &style, splices);
    }

    fn lower_note(&mut self, n: &ast::NoteDecl) -> Option<Note> {
        let id = self.full(&n.id.node);
        if !self.declare(&id, n.id.span, "note") {
            return None;
        }
        let kind = match n.kind.node.as_str() {
            "text" => NoteKind::Text,
            "heading" => NoteKind::Heading,
            "subheading" => NoteKind::Subheading,
            "boxed" => NoteKind::Boxed,
            "caution" => NoteKind::Caution,
            "info" => NoteKind::Info,
            "warning" => NoteKind::Warning,
            "danger" => NoteKind::Danger,
            "tag" => NoteKind::Tag,
            _ => {
                self.error(
                    "E0113",
                    n.kind.span,
                    "unknown note kind",
                    "expected info, warning, danger, text, heading, subheading, boxed, caution or tag",
                );
                return None;
            }
        };
        let mut attach: Option<Spanned<String>> = None;
        let mut leader = None;
        let mut style = TextStyle::default();
        let mut width: Option<f64> = None;
        let mut tag_fill = None;
        for a in &n.attrs {
            match a.key.node.as_str() {
                "fill" if kind == NoteKind::Tag => tag_fill = self.parse_color(&a.value),
                "attach" => attach = Some(Spanned::new(a.value.text.clone(), a.value.span)),
                "leader" => match a.value.text.as_str() {
                    "true" | "solid" => leader = Some(Dash::Solid),
                    "dashed" => leader = Some(Dash::Dashed),
                    "dotted" => leader = Some(Dash::Dotted),
                    _ => self.error(
                        "E0113",
                        a.value.span,
                        "unknown leader",
                        "expected solid, dashed or dotted",
                    ),
                },
                "bold" | "italic" => {
                    let on = match a.value.text.as_str() {
                        "true" | "yes" => true,
                        "false" | "no" => false,
                        _ => {
                            self.error("E0113", a.value.span, "expected yes or no", "");
                            continue;
                        }
                    };
                    if a.key.node == "bold" {
                        style.bold = Some(on);
                    } else {
                        style.italic = on;
                    }
                }
                "size" => match a.value.text.parse::<f64>() {
                    Ok(s) if (6.0..=96.0).contains(&s) => style.size = Some(s),
                    _ => self.error(
                        "E0113",
                        a.value.span,
                        "invalid size",
                        "expected 6 to 96 (px)",
                    ),
                },
                "color" | "colour" => style.color = self.parse_color(&a.value),
                "align" => match a.value.text.as_str() {
                    "left" => style.align = Some(Align::Left),
                    "center" | "centre" => style.align = Some(Align::Center),
                    "right" => style.align = Some(Align::Right),
                    _ => self.error(
                        "E0113",
                        a.value.span,
                        "unknown alignment",
                        "expected left, center or right",
                    ),
                },
                "rotate" => style.turns = self.parse_turns(&a.value),
                "width" => match a.value.text.parse::<f64>() {
                    Ok(w) if w >= 40.0 => width = Some(w),
                    _ => self.error(
                        "E0113",
                        a.value.span,
                        "invalid width",
                        "expected at least 40 (px)",
                    ),
                },
                _ => self.unknown_attr(
                    a,
                    "attach, leader, bold, italic, size, color, align, rotate, width, fill (tag notes)",
                ),
            }
        }
        let (mut font, mut line_h, pad_x, pad_y) = kind.metrics();
        if let Some(size) = style.size {
            let scale = size / kind.font_size();
            font *= scale;
            line_h *= scale;
        }
        // Text wraps to `width`, or else to the sheet, so a note never runs off the page.
        let limit = width.unwrap_or(self.max_note_w);
        let wrapped: Vec<String> = n
            .text
            .node
            .lines()
            .flat_map(|l| wrap_line(l, font, limit - pad_x))
            .collect();
        let lines: Vec<&str> = wrapped.iter().map(String::as_str).collect();
        let text = lines.join("\n");
        let w = lines
            .iter()
            .map(|l| text_width(l, font))
            .fold(0.0, f64::max);
        let min_w = if pad_x >= 56.0 { 180.0 } else { 20.0 };
        let size = if kind == NoteKind::Tag {
            // A pill hugs its text.
            Size {
                w: crate::geom::round_up((w + pad_x).max(min_w), 2.0),
                h: crate::geom::round_up(lines.len().max(1) as f64 * line_h + 8.0, 2.0),
            }
        } else {
            Size {
                w: crate::geom::round_up(width.unwrap_or((w + pad_x).max(min_w)), 10.0),
                h: crate::geom::round_up(lines.len().max(1) as f64 * line_h + pad_y, 10.0),
            }
        };
        let tag = (kind == NoteKind::Tag).then(|| Tag {
            fill: tag_fill.unwrap_or(Color::Ye),
            ink: style.color,
        });
        let size = if style.turns % 2 == 1 {
            Size {
                w: size.h,
                h: size.w,
            }
        } else {
            size
        };
        if leader.is_some() && attach.is_none() {
            self.error(
                "E0113",
                n.id.span,
                "`leader` without `attach`",
                "add attach=ID",
            );
        }
        if let Some(target) = attach {
            self.attach.push((self.notes.len(), target));
        }
        let place = self.placement(n.at, size.h);
        Some(Note {
            attach: None,
            leader,
            table: None,
            tag,
            legend: None,
            style,
            place,
            id: ElemId::new(id),
            kind,
            text,
            size,
            span: n.span,
        })
    }

    fn lower_table(&mut self, t: &ast::TableDecl) -> Option<Note> {
        let id = self.full(&t.id.node);
        if !self.declare(&id, t.id.span, "table") {
            return None;
        }
        let columns = t.rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            self.error("E0113", t.id.span, "empty table", "add rows of \"cells\"");
            return None;
        }
        let kind = NoteKind::Table;
        let mut style = TextStyle::default();
        let (mut widths, mut min_row, mut header) = (None, 24.0, true);
        for a in &t.attrs {
            let value = a.value.text.as_str();
            match a.key.node.as_str() {
                "widths" => {
                    let list: Option<Vec<f64>> = value
                        .split(',')
                        .map(|v| v.trim().parse().ok().filter(|w| *w > 0.0))
                        .collect();
                    match list.filter(|l| l.len() == columns) {
                        Some(l) => widths = Some(l),
                        None => self.error(
                            "E0113",
                            a.value.span,
                            "invalid widths",
                            format!("expected {columns} widths, e.g. \"80,120\""),
                        ),
                    }
                }
                "row" => match value.parse::<f64>() {
                    Ok(h) if h > 0.0 => min_row = h,
                    _ => self.error("E0113", a.value.span, "invalid row height", "in px"),
                },
                "header" => match value {
                    "true" | "yes" => header = true,
                    "false" | "no" => header = false,
                    _ => self.error("E0113", a.value.span, "expected yes or no", ""),
                },
                "size" => match value.parse::<f64>() {
                    Ok(s) if (6.0..=96.0).contains(&s) => style.size = Some(s),
                    _ => self.error(
                        "E0113",
                        a.value.span,
                        "invalid size",
                        "expected 6 to 96 (px)",
                    ),
                },
                _ => self.unknown_attr(a, "widths, row, header, size"),
            }
        }
        let font = style.size.unwrap_or_else(|| kind.font_size());
        let line = font + 3.0;
        let rows: Vec<Vec<String>> = t
            .rows
            .iter()
            .map(|r| {
                let mut r: Vec<String> = r.iter().map(|c| c.node.clone()).collect();
                r.resize(columns, String::new());
                r
            })
            .collect();
        let widths = widths.unwrap_or_else(|| {
            (0..columns)
                .map(|c| {
                    let widest = rows
                        .iter()
                        .flat_map(|r| r[c].lines())
                        .map(|l| text_width(l, font))
                        .fold(0.0, f64::max);
                    // The heading row is bold, and so a little wider.
                    crate::geom::round_up((widest * 1.08 + 16.0).max(32.0), 8.0)
                })
                .collect()
        });
        let heights: Vec<f64> = rows
            .iter()
            .map(|r| {
                let lines = r
                    .iter()
                    .map(|c| c.lines().count())
                    .max()
                    .unwrap_or(1)
                    .max(1);
                crate::geom::round_up((lines as f64 * line + 10.0).max(min_row), 4.0)
            })
            .collect();
        let size = Size {
            w: widths.iter().sum(),
            h: heights.iter().sum(),
        };
        let place = self.placement(t.at, size.h);
        Some(Note {
            id: ElemId::new(id),
            kind,
            text: String::new(),
            attach: None,
            leader: None,
            tag: None,
            legend: None,
            table: Some(Table {
                rows,
                widths,
                heights,
                header,
            }),
            size,
            style,
            place,
            span: t.span,
        })
    }

    fn lower_frame(&mut self, f: &ast::FrameDecl) {
        let id = self.full(&f.id.node);
        if !self.declare(&id, f.id.span, "frame") {
            return;
        }
        let mut frame = Frame {
            id: ElemId::new(&id),
            title: f.title.as_ref().map_or(String::new(), |t| t.node.clone()),
            nodes: Vec::new(),
            notes: Vec::new(),
            frames: Vec::new(),
            dash: Dash::Dashed,
            fill: None,
            rounded: false,
            title_bottom: false,
            pad: FRAME_PAD,
            span: f.span,
        };
        for a in &f.attrs {
            let value = a.value.text.as_str();
            match a.key.node.as_str() {
                "line" => match value {
                    "solid" => frame.dash = Dash::Solid,
                    "dashed" => frame.dash = Dash::Dashed,
                    "dotted" => frame.dash = Dash::Dotted,
                    _ => self.error(
                        "E0113",
                        a.value.span,
                        "unknown line style",
                        "expected solid, dashed or dotted",
                    ),
                },
                "fill" => frame.fill = self.parse_color(&a.value),
                "corner" => match value {
                    "sharp" => frame.rounded = false,
                    "round" => frame.rounded = true,
                    _ => self.error(
                        "E0113",
                        a.value.span,
                        "unknown corner",
                        "expected `sharp` or `round`",
                    ),
                },
                "title" => match value {
                    "top" => frame.title_bottom = false,
                    "bottom" => frame.title_bottom = true,
                    _ => self.error(
                        "E0113",
                        a.value.span,
                        "unknown title position",
                        "expected `top` or `bottom`",
                    ),
                },
                "pad" => match value.parse::<f64>() {
                    Ok(p) if (0.0..=200.0).contains(&p) => frame.pad = p,
                    _ => self.error("E0113", a.value.span, "invalid pad", "expected 0 to 200"),
                },
                _ => self.unknown_attr(a, "line, fill, corner, title, pad"),
            }
        }
        for m in &f.members {
            let full = self.full(&m.node);
            if let Some(&i) = self.node_index.get(&ElemId::new(&full)) {
                frame.nodes.push(i);
            } else if let Some(i) = self.notes.iter().position(|n| n.id.as_str() == full) {
                frame.notes.push(NoteIdx(i));
            } else if let Some(&i) = self.frame_index.get(&full) {
                frame.frames.push(i);
            } else if self.instances.contains_key(&full) {
                // A module instance stands for all its pieces.
                let prefix = format!("{full}/");
                let inside = |id: &ElemId| id.as_str().starts_with(&prefix);
                frame.nodes.extend(
                    (0..self.nodes.len())
                        .filter(|&i| inside(&self.nodes[i].id))
                        .map(NodeIdx),
                );
                frame.notes.extend(
                    (0..self.notes.len())
                        .filter(|&i| inside(&self.notes[i].id))
                        .map(NoteIdx),
                );
            } else {
                self.unknown_node(m);
            }
        }
        if f.members.is_empty() {
            self.error(
                "E0113",
                f.id.span,
                "frame without members",
                "list what it goes around",
            );
        }
        self.frame_index.insert(id, self.frames.len());
        self.frames.push(frame);
    }

    // ── resolution helpers ──────────────────────────────────────────────────

    fn pin_path(&self, r: PinRef) -> String {
        let node = &self.nodes[r.node.0];
        if node.is_end() {
            return node.id.to_string();
        }
        format!("{}.{}", node.id, node.pins[r.pin.0].name)
    }

    fn resolve_pin(&mut self, r: &ast::PinRef) -> Option<PinRef> {
        let full = self.full(&r.node.node);
        if let Some(&node) = self.node_index.get(&ElemId::new(&full)) {
            if let Some(pin) = self.nodes[node.0].find_pin(&r.pin.node) {
                return Some(PinRef { node, pin });
            }
            let names: Vec<String> = self.nodes[node.0]
                .pins
                .iter()
                .map(|p| p.name.to_string())
                .collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            self.unknown_pin(&full, &r.pin, &names);
            return None;
        }
        // A module instance exposes only its ports.
        if let Some(ports) = self.instances.get(&full) {
            if let Some(pin) = ports.get(&r.pin.node) {
                return Some(*pin);
            }
            let names: Vec<String> = ports.keys().cloned().collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            self.unknown_pin(&full, &r.pin, &names);
            return None;
        }
        self.unknown_node(&r.node);
        None
    }

    fn unknown_node(&mut self, id: &Spanned<String>) {
        let mut d = Diagnostic::error("E0102", format!("unknown component `{}`", id.node))
            .with_primary(
                id.span,
                "no connector, part or module instance with this ID",
            );
        // Only names visible from here: this module's own pieces.
        let candidates: Vec<String> = self
            .node_index
            .keys()
            .map(|k| k.as_str())
            .chain(self.instances.keys().map(String::as_str))
            .filter_map(|k| k.strip_prefix(&self.cx.prefix))
            .filter(|k| !k.contains('/'))
            .map(str::to_string)
            .collect();
        if let Some(s) = suggest(&id.node, candidates.iter().map(String::as_str)) {
            d = d.with_help(format!("did you mean `{s}`?"));
        }
        self.diags.push(d);
    }

    fn unknown_pin(&mut self, node: &str, pin: &Spanned<String>, names: &[&str]) {
        let mut d = Diagnostic::error("E0103", format!("unknown pin `{}` on `{node}`", pin.node))
            .with_primary(
                pin.span,
                format!("{node} has pins {}", summarize_pins(names)),
            );
        if let Some(s) = suggest(&pin.node, names.iter().copied()) {
            d = d.with_help(format!("did you mean `{s}`?"));
        }
        self.diags.push(d);
    }

    fn unknown_attr(&mut self, a: &Attr, allowed: &str) {
        self.error(
            "E0113",
            a.key.span,
            format!("unknown attribute `{}`", a.key.node),
            format!("allowed here: {allowed}"),
        );
    }

    /// Applies `color`, `gauge` and `label` attributes on top of `base`.
    fn wire_style(&mut self, attrs: &[Attr], base: WireStyle) -> Option<WireStyle> {
        let mut st = base;
        let mut ok = true;
        for a in attrs {
            match a.key.node.as_str() {
                "color" | "colour" => match WireColor::parse(&a.value.text) {
                    Some(c) => st.color = Some(c),
                    None => {
                        self.diags.push(
                            Diagnostic::error("E0108", format!("unknown wire colour `{}`", a.value.text))
                                .with_primary(a.value.span, "not a colour")
                                .with_help("use IEC 60757 codes BK BN RD OG YE GN BU VT GY WH PK TQ, BASE/STRIPE (e.g. RD/WH), GNYE or #rrggbb"),
                        );
                        ok = false;
                    }
                },
                "gauge" => match Gauge::parse(&a.value.text) {
                    Some(g) => st.gauge = Some(g),
                    None => {
                        self.error(
                            "E0113",
                            a.value.span,
                            format!("invalid gauge `{}`", a.value.text),
                            "expected e.g. 0.75, 1.5mm2 or 18AWG",
                        );
                        ok = false;
                    }
                },
                "label" => st.label = Some(a.value.text.clone()),
                "label_at" => {
                    let parsed: Option<Vec<f64>> = a
                        .value
                        .text
                        .split(',')
                        .map(|v| v.trim().parse().ok().filter(|f| (0.0..=1.0).contains(f)))
                        .collect();
                    match parsed {
                        Some(f) => st.label_at = f,
                        None => {
                            self.error(
                                "E0113",
                                a.value.span,
                                "invalid label position",
                                "expected fractions from 0 to 1, e.g. \"0.2,0.8\"",
                            );
                            ok = false;
                        }
                    }
                }
                "tag" => match a.value.text.as_str() {
                    "true" | "yes" => st.line.tag = true,
                    "false" | "no" => st.line.tag = false,
                    _ => {
                        self.error("E0113", a.value.span, "expected yes or no", "");
                        ok = false;
                    }
                },
                "arrow" => match a.value.text.as_str() {
                    "none" => st.line.arrows = [false, false],
                    "start" => st.line.arrows = [true, false],
                    "end" => st.line.arrows = [false, true],
                    "both" => st.line.arrows = [true, true],
                    _ => {
                        self.error(
                            "E0113",
                            a.value.span,
                            "unknown arrow",
                            "expected none, start, end or both",
                        );
                        ok = false;
                    }
                },
                "dot" => match a.value.text.as_str() {
                    "none" => st.line.dots = [false, false],
                    "start" => st.line.dots = [true, false],
                    "end" => st.line.dots = [false, true],
                    "both" => st.line.dots = [true, true],
                    _ => {
                        self.error(
                            "E0113",
                            a.value.span,
                            "unknown dot",
                            "expected none, start, end or both",
                        );
                        ok = false;
                    }
                },
                "line" => match a.value.text.as_str() {
                    "solid" => st.line.dash = Dash::Solid,
                    "dashed" => st.line.dash = Dash::Dashed,
                    "dotted" => st.line.dash = Dash::Dotted,
                    _ => {
                        self.error(
                            "E0113",
                            a.value.span,
                            "unknown line style",
                            "expected solid, dashed or dotted",
                        );
                        ok = false;
                    }
                },
                "corner" => match a.value.text.as_str() {
                    "sharp" => st.line.corner = Corner::Sharp,
                    "round" => st.line.corner = Corner::Round,
                    "curve" => st.line.corner = Corner::Curve,
                    _ => {
                        self.error(
                            "E0113",
                            a.value.span,
                            "unknown corner",
                            "expected sharp, round or curve",
                        );
                        ok = false;
                    }
                },
                "width" => match a.value.text.parse::<f64>() {
                    Ok(w) if (0.5..=24.0).contains(&w) => st.line.width = Some(w),
                    _ => {
                        self.error(
                            "E0113",
                            a.value.span,
                            "invalid width",
                            "expected 0.5 to 24 (px)",
                        );
                        ok = false;
                    }
                },
                _ => {
                    self.unknown_attr(
                        a,
                        "color, gauge, label, label_at, arrow, dot, line, corner, width, tag",
                    );
                    ok = false;
                }
            }
        }
        ok.then_some(st)
    }
}

fn dir_word(d: Dir) -> &'static str {
    match d {
        Dir::Left => "left",
        Dir::Right => "right",
        Dir::Up => "up",
        Dir::Down => "down",
    }
}

/// The sides of a block, in the order its pins are stored, with the direction wires leave.
const SIDES: [(&str, Dir); 4] = [
    ("left", Dir::Left),
    ("right", Dir::Right),
    ("top", Dir::Up),
    ("bottom", Dir::Down),
];

fn splice_node(id: &str, span: Span) -> Node {
    let anchors = [Dir::Right, Dir::Left, Dir::Down, Dir::Up]
        .into_iter()
        .map(|dir| Anchor {
            pos: Point::new(SPLICE / 2.0, SPLICE / 2.0),
            dir,
            stub: 0.0,
        })
        .collect();
    Node {
        place: Placement::default(),
        id: ElemId::new(id),
        label: None,
        kind: NodeKind::Splice {
            net: NetIdx(usize::MAX),
        },
        size: Size {
            w: SPLICE,
            h: SPLICE,
        },
        pins: vec![Pin {
            name: SmolStr::new("J"),
            label: None,
            anchors,
        }],
        span,
    }
}

/// Turns a part's box and pins `turns` quarter turns clockwise. Returns the turned size and the
/// box it was turned from. That box is rounded up to the grid, so pins stay on it.
fn turn(size: Size, pins: &mut [Pin], turns: u8) -> (Size, Size) {
    if turns == 0 {
        return (size, size);
    }
    let Size { w, h } = Size {
        w: crate::geom::round_up(size.w, GRID),
        h: crate::geom::round_up(size.h, GRID),
    };
    for a in pins.iter_mut().flat_map(|p| &mut p.anchors) {
        for _ in 0..turns {
            a.dir = match a.dir {
                Dir::Up => Dir::Right,
                Dir::Right => Dir::Down,
                Dir::Down => Dir::Left,
                Dir::Left => Dir::Up,
            };
        }
        let Point { x, y } = a.pos;
        a.pos = match turns {
            1 => Point::new(h - y, x),
            2 => Point::new(w - x, h - y),
            _ => Point::new(y, w - x),
        };
    }
    let turned = if turns == 2 {
        Size { w, h }
    } else {
        Size { w: h, h: w }
    };
    (turned, Size { w, h })
}

fn imports_of(f: &ast::File) -> impl Iterator<Item = (&Spanned<String>, Option<String>)> {
    f.items.iter().filter_map(|i| {
        if let Item::Import { path, alias } = i {
            Some((path, alias.as_ref().map(|a| a.node.clone())))
        } else {
            None
        }
    })
}

#[derive(Default)]
struct TagAttrs {
    on: Option<bool>,
    fill: Option<Color>,
    ink: Option<Color>,
}

impl TagAttrs {
    /// The pill, if one was asked for: `tag`, or a colour for it.
    fn finish(self) -> Option<Tag> {
        let on = self.on.unwrap_or(self.fill.is_some() || self.ink.is_some());
        on.then(|| Tag {
            fill: self
                .fill
                .unwrap_or_else(|| match WireColor::parse(Tag::DEFAULT_FILL) {
                    Some(c) => c.base,
                    None => Color::Ye,
                }),
            ink: self.ink,
        })
    }
}

#[derive(Debug, Clone, Default)]
struct WireStyle {
    color: Option<WireColor>,
    gauge: Option<Gauge>,
    label: Option<String>,
    label_at: Vec<f64>,
    line: LineStyle,
}

// ── nets & connectivity ─────────────────────────────────────────────────────

/// Collects wires and nets, then derives electrical nets with a union-find and checks for shorts.
#[derive(Default)]
struct NetBuilder {
    wires: Vec<PendingWire>,
    named: Vec<NamedNet>,
    /// Which named net each pin was declared in.
    pin_net: HashMap<PinRef, (usize, Span)>,
    pairs: HashMap<(PinRef, PinRef), Span>,
    /// Pins joined inside a cable.
    through: Vec<(PinRef, PinRef)>,
    buses: Vec<PendingBus>,
}

/// A `bus`, before its net is known.
struct PendingBus {
    name: String,
    net_no: usize,
    color: WireColor,
    width: Option<f64>,
    label: Option<String>,
    members: Vec<PinRef>,
    dir: Dir,
    span: Span,
}

struct PendingWire {
    id: ElemId,
    ends: [PinRef; 2],
    style: WireStyle,
    origin: WireOrigin,
    via: Vec<Point>,
    /// The wire this one runs beside, and the distance.
    follow: Option<ElemId>,
    gap: f64,
    group: Option<usize>,
    span: Span,
}

struct NamedNet {
    name: String,
    span: Span,
    /// Real pins; free ends are not listed.
    pins: Vec<PinRef>,
    /// Every pin a leg reaches, free ends included.
    legs: Vec<PinRef>,
    splices: Vec<NodeIdx>,
}

enum MemberEnd<'a> {
    Pin(PinRef),
    Free(&'a ast::EndDecl),
}

/// The members of one splice, and its ID.
struct SpliceMembers<'a> {
    id: String,
    /// The ID older versions gave it, by position in the net.
    legacy: String,
    members: Vec<(MemberEnd<'a>, WireStyle, Span)>,
}

impl NetBuilder {
    fn add_wire(
        &mut self,
        cx: &mut Lowerer<'_>,
        id: Option<String>,
        ends: [PinRef; 2],
        style: WireStyle,
        (via, span): (Vec<Point>, Span),
        (follow, gap): (Option<ElemId>, f64),
    ) -> ElemId {
        let key = if ends[0] <= ends[1] {
            (ends[0], ends[1])
        } else {
            (ends[1], ends[0])
        };
        let (pa, pb) = (cx.pin_path(ends[0]), cx.pin_path(ends[1]));
        if let Some(prev) = self.pairs.get(&key) {
            cx.diags.push(
                Diagnostic::warning("W0202", format!("duplicate wire between `{pa}` and `{pb}`"))
                    .with_primary(span, "second wire here")
                    .with_secondary(*prev, "first wire here"),
            );
        } else {
            self.pairs.insert(key, span);
        }
        let id = id.unwrap_or_else(|| {
            let (x, y) = if pa <= pb { (pa, pb) } else { (pb, pa) };
            let base = format!("{x}--{y}");
            let mut id = base.clone();
            let mut n = 2;
            while self.wires.iter().any(|w| w.id.as_str() == id) {
                id = format!("{base}~{n}");
                n += 1;
            }
            id
        });
        let id = ElemId::new(id);
        self.wires.push(PendingWire {
            id: id.clone(),
            ends,
            style,
            origin: WireOrigin::Explicit,
            via,
            follow,
            gap,
            group: cx.cx.group,
            span,
        });
        id
    }

    /// A bus is a named net with no splice: its pins are joined by the drawn bar.
    fn add_bus(
        &mut self,
        cx: &mut Lowerer<'_>,
        name: String,
        span: Span,
        members: &[(PinRef, Span)],
    ) -> Option<usize> {
        let net_no = self.named.len();
        let mut ok = true;
        for (pin, at) in members {
            if let Some((other, other_span)) = self.pin_net.get(pin) {
                let other_name = &self.named[*other].name;
                cx.diags.push(
                    Diagnostic::error(
                        "E0111",
                        format!(
                            "short circuit: `{}` is in nets `{other_name}` and `{name}`",
                            cx.pin_path(*pin)
                        ),
                    )
                    .with_primary(*at, format!("added to `{name}` here"))
                    .with_secondary(*other_span, format!("already in `{other_name}` here")),
                );
                ok = false;
            }
        }
        if !ok {
            return None;
        }
        let pins: Vec<PinRef> = members.iter().map(|m| m.0).collect();
        for (pin, at) in members {
            self.pin_net.insert(*pin, (net_no, *at));
        }
        self.named.push(NamedNet {
            name,
            span,
            legs: pins.clone(),
            pins,
            splices: Vec::new(),
        });
        Some(net_no)
    }

    fn add_net(
        &mut self,
        cx: &mut Lowerer<'_>,
        n: &ast::NetDecl,
        net_style: &WireStyle,
        splices: Vec<SpliceMembers<'_>>,
    ) {
        let net_no = self.named.len();
        let name = cx.full(&n.name.node);
        let mut ok = true;
        for (target, _, span) in splices.iter().flat_map(|s| &s.members) {
            let MemberEnd::Pin(pin) = target else {
                continue;
            };
            if let Some((other, other_span)) = self.pin_net.get(pin) {
                let other_name = &self.named[*other].name;
                cx.diags.push(
                    Diagnostic::error(
                        "E0111",
                        format!(
                            "short circuit: `{}` is in nets `{other_name}` and `{}`",
                            cx.pin_path(*pin),
                            n.name.node
                        ),
                    )
                    .with_primary(*span, format!("added to `{}` here", n.name.node))
                    .with_secondary(*other_span, format!("already in `{other_name}` here")),
                );
                ok = false;
            }
        }
        if !ok {
            return;
        }

        let (mut pins, mut legs, mut nodes) = (Vec::new(), Vec::new(), Vec::new());
        let mut previous: Option<(String, String, PinRef)> = None;
        for splice in splices {
            if splice.legacy != splice.id {
                cx.aliases
                    .push((ElemId::new(&splice.legacy), ElemId::new(&splice.id)));
            }
            let mut node = splice_node(&splice.id, n.name.span);
            node.place.page = cx.cx.page;
            let node = cx.add_node(node);
            nodes.push(node);
            let splice_pin = PinRef {
                node,
                pin: PinIdx(0),
            };
            // The trunk from the splice before.
            if let Some((prev_id, prev_legacy, prev_pin)) = previous {
                let trunk = format!("{prev_id}--{}", splice.id);
                let old = format!("{prev_legacy}--{}", splice.legacy);
                if old != trunk {
                    cx.aliases.push((ElemId::new(old), ElemId::new(&trunk)));
                }
                self.wires.push(PendingWire {
                    id: ElemId::new(trunk),
                    ends: [prev_pin, splice_pin],
                    style: net_style.clone(),
                    origin: WireOrigin::NetTrunk,
                    via: Vec::new(),
                    follow: None,
                    gap: 0.0,
                    group: cx.cx.group,
                    span: n.name.span,
                });
            }
            for (target, style, span) in splice.members {
                let pin = match target {
                    MemberEnd::Pin(pin) => {
                        self.pin_net.insert(pin, (net_no, span));
                        pins.push(pin);
                        pin
                    }
                    MemberEnd::Free(e) => {
                        let (pin, k) = cx.add_end(e, &format!("{}/end", splice.id));
                        if splice.legacy != splice.id {
                            let sfx = if k > 1 {
                                format!("~{k}")
                            } else {
                                String::new()
                            };
                            let old = format!("{}/end{sfx}", splice.legacy);
                            let new = cx.pin_path(pin);
                            cx.aliases.push((
                                ElemId::new(format!("{name}/{old}")),
                                ElemId::new(format!("{name}/{new}")),
                            ));
                            cx.aliases.push((ElemId::new(old), ElemId::new(new)));
                        }
                        pin
                    }
                };
                legs.push(pin);
                self.wires.push(PendingWire {
                    id: ElemId::new(format!("{name}/{}", cx.pin_path(pin))),
                    ends: [pin, splice_pin],
                    style,
                    origin: WireOrigin::NetLeg,
                    via: Vec::new(),
                    follow: None,
                    gap: 0.0,
                    group: cx.cx.group,
                    span,
                });
            }
            previous = Some((splice.id, splice.legacy, splice_pin));
        }
        self.named.push(NamedNet {
            name,
            span: n.name.span,
            pins,
            legs,
            splices: nodes,
        });
    }

    fn finish(self, cx: &mut Lowerer<'_>, color_names: Option<Language>) -> (Vec<Wire>, Vec<Net>) {
        let mut uf = UnionFind::default();
        // Each component remembers the named net it belongs to, if any.
        let mut comp_net: HashMap<PinRef, usize> = HashMap::new();
        // Cables first, so that the two halves of a core count as one conductor.
        for (a, b) in &self.through {
            uf.union(*a, *b);
        }
        for (i, n) in self.named.iter().enumerate() {
            let splice = |node: &NodeIdx| PinRef {
                node: *node,
                pin: PinIdx(0),
            };
            // A bus has no splice; its first pin stands for it.
            let first = n.splices.first().map_or(n.legs[0], splice);
            let members = || n.legs.iter().copied().chain(n.splices.iter().map(splice));
            // A cable may already join this net to earlier ones. Look before the union: it can
            // change the root that an earlier net is stored under.
            let mut joined: Vec<usize> = Vec::new();
            for p in members() {
                let other = comp_net.get(&uf.find(p)).copied();
                joined.extend(other.filter(|o| !joined.contains(o)));
            }
            for p in members() {
                uf.union(p, first);
            }
            for other in joined {
                cx.diags.push(
                    Diagnostic::error(
                        "E0111",
                        format!(
                            "short circuit: a cable joins nets `{}` and `{}`",
                            self.named[other].name, n.name
                        ),
                    )
                    .with_primary(n.span, "joined to another net")
                    .with_secondary(self.named[other].span, "the other net"),
                );
            }
            comp_net.insert(uf.find(first), i);
        }
        for w in self
            .wires
            .iter()
            .filter(|w| w.origin == WireOrigin::Explicit)
        {
            let (ra, rb) = (uf.find(w.ends[0]), uf.find(w.ends[1]));
            let (na, nb) = (comp_net.get(&ra).copied(), comp_net.get(&rb).copied());
            if let (Some(a), Some(b)) = (na, nb) {
                if a != b {
                    cx.diags.push(
                        Diagnostic::error(
                            "E0111",
                            format!(
                                "short circuit: this wire joins nets `{}` and `{}`",
                                self.named[a].name, self.named[b].name
                            ),
                        )
                        .with_primary(w.span, "wire between two different named nets")
                        .with_secondary(self.named[a].span, format!("net `{}`", self.named[a].name))
                        .with_secondary(
                            self.named[b].span,
                            format!("net `{}`", self.named[b].name),
                        ),
                    );
                    continue;
                }
            }
            uf.union(w.ends[0], w.ends[1]);
            if let Some(n) = na.or(nb) {
                comp_net.insert(uf.find(w.ends[0]), n);
            }
        }

        // Build IR nets: named nets first (in declaration order), then implicit ones.
        let mut nets: Vec<Net> = self
            .named
            .iter()
            .map(|n| Net {
                id: ElemId::new(format!("net:{}", n.name)),
                name: Some(n.name.clone()),
                pins: n.pins.clone(),
                splices: n.splices.clone(),
                wires: Vec::new(),
                span: Some(n.span),
            })
            .collect();
        for (i, n) in self.named.iter().enumerate() {
            for s in &n.splices {
                if let NodeKind::Splice { net } = &mut cx.nodes[s.0].kind {
                    *net = NetIdx(i);
                }
            }
        }
        let mut root_net: HashMap<PinRef, usize> = comp_net
            .iter()
            .map(|(root, n)| (uf.find(*root), *n))
            .collect();

        let mut wires = Vec::with_capacity(self.wires.len());
        for w in self.wires {
            let root = uf.find(w.ends[0]);
            let net = *root_net.entry(root).or_insert_with(|| {
                nets.push(Net {
                    id: ElemId::new(format!("net:{}", cx.pin_path(w.ends[0]))),
                    name: None,
                    pins: Vec::new(),
                    splices: Vec::new(),
                    wires: Vec::new(),
                    span: None,
                });
                nets.len() - 1
            });
            let idx = WireIdx(wires.len());
            nets[net].wires.push(idx);
            if nets[net].name.is_none() {
                for p in w.ends {
                    if !nets[net].pins.contains(&p) {
                        nets[net].pins.push(p);
                    }
                }
            }
            // Only a colour the script writes is named; `label=""` leaves a wire bare.
            let label = w
                .style
                .label
                .or_else(|| w.style.color?.name(color_names?))
                .filter(|l| !l.is_empty());
            wires.push(Wire {
                id: w.id,
                ends: w.ends,
                color: w.style.color.unwrap_or_default(),
                gauge: w.style.gauge,
                label,
                label_at: w.style.label_at,
                line: w.style.line,
                net: NetIdx(net),
                origin: w.origin,
                via: w.via,
                follow: w
                    .follow
                    .and_then(|f| wires.iter().position(|o: &Wire| o.id == f))
                    .map(WireIdx),
                gap: w.gap,
                group: w.group,
                span: w.span,
            });
        }
        (wires, nets)
    }
}

#[derive(Default)]
struct UnionFind {
    parent: BTreeMap<PinRef, PinRef>,
}

impl UnionFind {
    fn find(&mut self, x: PinRef) -> PinRef {
        let p = *self.parent.entry(x).or_insert(x);
        if p == x {
            return x;
        }
        let root = self.find(p);
        self.parent.insert(x, root);
        root
    }

    fn union(&mut self, a: PinRef, b: PinRef) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            // Deterministic: the smaller root wins.
            let (keep, drop) = if ra < rb { (ra, rb) } else { (rb, ra) };
            self.parent.insert(drop, keep);
        }
    }
}

// ── small utilities ─────────────────────────────────────────────────────────

/// Splits `A12` into (`A`, 12, digit count).
fn split_numeric_suffix(s: &str) -> Option<(&str, u64, usize)> {
    let digits = s.chars().rev().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let (prefix, num) = s.split_at(s.len() - digits);
    Some((prefix, num.parse().ok()?, digits))
}

/// Expands `A1..A5` / `1..6` / `IN01..IN12`.
fn expand_range(from: &str, to: &str) -> Result<Vec<String>, String> {
    let (Some((pa, a, wa)), Some((pb, b, _))) =
        (split_numeric_suffix(from), split_numeric_suffix(to))
    else {
        return Err("both ends must end in a number, e.g. A1..A5".into());
    };
    if pa != pb {
        return Err(format!("prefixes differ (`{pa}` vs `{pb}`)"));
    }
    if a > b {
        return Err("range must ascend".into());
    }
    if b - a >= 1000 {
        return Err("range is too large".into());
    }
    let pad = if from[pa.len()..].starts_with('0') && wa > 1 {
        wa
    } else {
        0
    };
    Ok((a..=b).map(|n| format!("{pa}{n:0pad$}")).collect())
}

/// Pin names a connector declaration lists, ranges expanded and holes left out.
fn connector_pin_names(c: &ast::ConnectorDecl) -> Vec<String> {
    let mut out = Vec::new();
    for e in &c.entries {
        if let ConnectorEntry::Pins(items) = e {
            for it in items {
                match it {
                    PinItem::Single(p) => out.push(p.node.clone()),
                    PinItem::Range { from, to, .. } => {
                        out.extend(expand_range(&from.node, &to.node).unwrap_or_default());
                    }
                    PinItem::Hole(_) => {}
                }
            }
        }
    }
    out
}

/// What `parts` shows of a connector besides its pins: grid, fill order, style and cell size.
fn connector_detail(c: &ast::ConnectorDecl) -> String {
    let (mut grid, mut fill, mut style, mut cell) = (None, "rows", "list", None);
    for e in &c.entries {
        match e {
            ConnectorEntry::Grid { rows, cols, .. } => grid = Some((rows.node, cols.node)),
            ConnectorEntry::Fill(f) if f.node == "columns" => fill = "columns",
            ConnectorEntry::Fill(_) => fill = "rows",
            ConnectorEntry::Style(s) => style = s.node.as_str(),
            ConnectorEntry::Cell { w, h, .. } => cell = Some((w.node, h.node)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Some((r, cl)) = grid {
        out.push(format!("grid {r}x{cl}"));
        if fill == "columns" {
            out.push("fill columns".to_string());
        }
    }
    if style != "list" || grid.is_none() {
        out.push(format!("style {style}"));
    }
    let default = match style {
        "pads" => Some((32.0, 32.0)),
        "terminal" => Some((40.0, 88.0)),
        "face" => Some((30.0, 28.0)),
        _ => None,
    };
    if let Some((w, h)) = cell.or(default) {
        out.push(format!("cell {w}x{h}"));
    }
    out.join(", ")
}

/// Margin kept free on each side of the sheet when a note is wrapped to it.
const NOTE_MARGIN: f64 = 20.0;

/// Breaks `line` at spaces so that no piece is wider than `max` px. A word wider than that stays
/// whole. A line that fits, and an empty one, come back unchanged.
fn wrap_line(line: &str, font: f64, max: f64) -> Vec<String> {
    if text_width(line, font) <= max {
        return vec![line.to_string()];
    }
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in line.split_whitespace() {
        let next = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if !cur.is_empty() && text_width(&next, font) > max {
            out.push(std::mem::replace(&mut cur, word.to_string()));
        } else {
            cur = next;
        }
    }
    out.push(cur);
    out
}

/// Compact pin listing for messages: `A1..A5, B1..B5, GND`.
pub fn summarize_pins(names: &[&str]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < names.len() {
        let mut j = i;
        if let Some((p, n, _)) = split_numeric_suffix(names[i]) {
            while j + 1 < names.len()
                && split_numeric_suffix(names[j + 1])
                    .is_some_and(|(q, m, _)| q == p && m == n + (j + 1 - i) as u64)
            {
                j += 1;
            }
        }
        if j - i >= 2 {
            out.push(format!("{}..{}", names[i], names[j]));
        } else {
            out.extend(names[i..=j].iter().map(|s| (*s).to_string()));
        }
        i = j + 1;
    }
    if out.is_empty() {
        "none".into()
    } else {
        out.join(", ")
    }
}

/// Closest candidate by edit distance (case-insensitive), if close enough to be a likely typo.
fn suggest<'s>(word: &str, candidates: impl Iterator<Item = &'s str>) -> Option<&'s str> {
    let w = word.to_lowercase();
    // Tie-break equal edit distances by numeric closeness (`B6` → `B5`, not `B1`).
    let numeric_gap = |c: &str| match (split_numeric_suffix(word), split_numeric_suffix(c)) {
        (Some((p, a, _)), Some((q, b, _))) if p.eq_ignore_ascii_case(q) => a.abs_diff(b),
        _ => u64::MAX,
    };
    candidates
        .map(|c| (levenshtein(&w, &c.to_lowercase()), numeric_gap(c), c))
        .filter(|(d, _, c)| *d <= (c.chars().count() / 3).max(1))
        .min_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(b.2)))
        .map(|(_, _, c)| c)
}

fn levenshtein(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != *cb))
                .min(prev[j + 1] + 1)
                .min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

fn unconnected(id: &str, names: &[&str], span: Span) -> Diagnostic {
    let noun = if names.len() == 1 { "pin" } else { "pins" };
    Diagnostic::warning(
        "W0205",
        format!(
            "`{id}` has {} {noun} with no wire: {}",
            names.len(),
            summarize_pins(names)
        ),
    )
    .with_primary(span, "declared here")
    .with_help(format!(
        "wire them, or list those meant to stay open: `unused {id}.PIN`, or `unused {id}` for all"
    ))
}

/// W0203: a position that is not on the drawing grid, so wires to it cannot run straight.
fn off_grid(span: Span, what: String, at: Point) -> Diagnostic {
    let fmt = |v: f64| format!("{v}");
    Diagnostic::warning(
        "W0203",
        format!(
            "{what} is at {},{}, which is off the {GRID} px grid",
            fmt(at.x),
            fmt(at.y)
        ),
    )
    .with_primary(span, "not on the grid")
    .with_help(format!(
        "use {},{}: pins on the grid line up, so the wires between them run straight",
        fmt(snap(at.x)),
        fmt(snap(at.y))
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_ranges() {
        assert_eq!(expand_range("A1", "A3").unwrap(), ["A1", "A2", "A3"]);
        assert_eq!(expand_range("1", "3").unwrap(), ["1", "2", "3"]);
        assert_eq!(
            expand_range("IN08", "IN10").unwrap(),
            ["IN08", "IN09", "IN10"]
        );
        assert!(expand_range("A1", "B3").is_err());
        assert!(expand_range("A5", "A1").is_err());
        assert!(expand_range("GND", "A1").is_err());
    }

    #[test]
    fn summarizes_pins() {
        assert_eq!(
            summarize_pins(&["A1", "A2", "A3", "B1", "B2", "GND"]),
            "A1..A3, B1, B2, GND"
        );
    }

    #[test]
    fn suggests_close_names() {
        assert_eq!(suggest("B6", ["A1", "B5", "GND"].into_iter()), Some("B5"));
        assert_eq!(
            suggest("sensor_3wir", ["sensor_3wire", "fuse"].into_iter()),
            Some("sensor_3wire")
        );
        assert_eq!(suggest("xyz", ["A1", "B5"].into_iter()), None);
    }
}
