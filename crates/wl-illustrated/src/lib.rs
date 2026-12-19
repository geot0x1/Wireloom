//! Front end for board projects. Lower into ordinary parts and in-memory SVG assets.
mod art;
mod connection;
mod layout;
mod parser;
mod shorthand;
use regex::Regex;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use wl_core::loader::SourceLoader;
use wl_core::loader::normalize;
use wl_kicad::{Board, Footprint, Point};
use wl_render::svg::esc;

#[derive(Default, Clone, Copy, clap::ValueEnum, PartialEq, Eq)]
pub enum View {
    #[default]
    Illustrated,
    Harness,
    Schematic,
}
#[derive(Default, Clone, Copy)]
pub struct Settings {
    pub view: Option<View>,
    pub automatic: bool,
    pub optimize: bool,
}

/// Reads imports and assets from disk.
#[derive(Default)]
pub struct FsLoader {
    pub view: View,
    original: Option<(String, Vec<usize>)>,
    pub generated: std::collections::HashMap<PathBuf, Vec<u8>>,
}

impl FsLoader {
    /// Report lowered statements at the original declaration, preserving exact
    /// offsets for lines passed through unchanged. Leave IR spans untouched.
    pub fn report(
        &self,
        input: &Path,
        sources: &wl_syntax::SourceMap,
        diagnostics: &[wl_syntax::Diagnostic],
        print: impl FnOnce(&wl_syntax::SourceMap, &[wl_syntax::Diagnostic]),
    ) {
        let Some((original, lines)) = &self.original else {
            return print(sources, diagnostics);
        };
        if diagnostics.is_empty() {
            return;
        }
        let Some(root) = sources.find(&normalize(input)) else {
            return print(sources, diagnostics);
        };
        let generated = &sources.get(root).text;
        let offsets = |text: &str| {
            std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                .collect::<Vec<_>>()
        };
        let output = offsets(generated);
        let source = offsets(original);
        let mut mapped = diagnostics.to_vec();
        for label in mapped.iter_mut().flat_map(|d| &mut d.labels) {
            let span = &mut label.span;
            if span.file != root {
                continue;
            }
            let i = output.partition_point(|&pos| pos <= span.start) - 1;
            let number = lines.get(i).or_else(|| lines.last()).copied().unwrap_or(1);
            let start = source[number - 1];
            let line = original[start..].lines().next().unwrap_or_default();
            if generated[output[i]..].lines().next() == Some(line)
                && span.end <= output[i] + line.len()
            {
                span.start = start + (span.start - output[i]);
                span.end = start + (span.end - output[i]);
            } else {
                span.start = start;
                span.end = start + line.len();
            }
        }
        let mut display = sources.clone();
        display.set_text(root, original.clone());
        print(&display, &mapped);
    }
}

impl SourceLoader for FsLoader {
    fn already_expanded(&self, path: &Path) -> bool {
        self.generated.contains_key(&normalize(path))
    }
    fn exists(&self, path: &Path) -> bool {
        self.generated
            .contains_key(&wl_core::loader::normalize(path))
            || path.is_file()
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        if let Some(data) = self.generated.get(&wl_core::loader::normalize(path)) {
            return Ok(data.clone());
        }
        std::fs::read(path)
    }
}

impl View {
    pub fn base(self, input: &Path) -> PathBuf {
        match self {
            Self::Schematic => input.with_extension("schematic.wl"),
            Self::Harness => input.with_extension("harness.wl"),
            Self::Illustrated => input.to_owned(),
        }
    }
}

fn read(path: &Path) -> Result<Board, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    wl_kicad::parse(&text)
}
pub fn inspect(path: &Path, connectors: bool) -> Result<(), String> {
    let b = read(path)?;
    println!(
        "{:.2} x {:.2} mm | {} front footprints | {} connectors",
        b.size.x,
        b.size.y,
        b.footprints.len(),
        b.footprints.iter().filter(|p| p.connector()).count()
    );
    for f in &b.footprints {
        if !f.connector() {
            if !connectors {
                println!("{} {}", f.reference, f.name)
            }
            continue;
        }
        let nets = f
            .pins()
            .map(|p| format!("{}={}", p.number, p.net))
            .collect::<Vec<_>>()
            .join(" ");
        println!("{} {} {nets}", f.reference, layout::side(&b, f));
    }
    Ok(())
}
pub fn init(path: &Path, out: Option<PathBuf>) -> Result<(), String> {
    let b = read(path)?;
    let out = out.unwrap_or_else(|| path.with_extension("wl"));
    let absolute = std::path::absolute(path).map_err(|e| e.to_string())?;
    let source = if absolute.parent()
        == std::path::absolute(&out)
            .map_err(|e| e.to_string())?
            .parent()
    {
        Path::new(absolute.file_name().ok_or("missing filename")?)
    } else {
        &absolute
    };
    let mut script = format!(
        "board PCB \"{}\"\n",
        source.display().to_string().replace('\\', "/")
    );
    for f in b.footprints.iter().filter(|p| p.connector()) {
        let r = &f.reference;
        let kind = connection::connector_kind(f);
        let edge = layout::side(&b, f);
        let mut seen = std::collections::HashSet::new();
        let multiple_rows = f.pins().any(|pad| {
            let v = pad.at.transform(f.at, f.angle);
            !seen.insert(
                ((if matches!(edge, "up" | "down") {
                    v.x - b.origin.x
                } else {
                    v.y - b.origin.y
                }) * 2.5)
                    .round() as i32,
            )
        });
        if edge == "internal" || (multiple_rows && kind == "terminal") {
            script += &format!("annotate PCB.{r} \"Service\"\n")
        } else {
            script += &format!("attach D{r}: {kind} to PCB.{r} \"{r}\"\n")
        }
    }
    use std::io::Write;
    std::fs::File::create_new(&out)
        .and_then(|mut file| file.write_all(script.as_bytes()))
        .map_err(|e| format!("{}: {e}", out.display()))?;
    println!("created {}", out.display());
    Ok(())
}

#[derive(Default)]
struct Project {
    lines: Vec<usize>,
    board_line: usize,
    wire_lines: Vec<usize>,
    source: String,
    assets: HashMap<String, String>,
    colors: HashMap<String, String>,
    interfaces: HashMap<String, String>,
    attachments: BTreeMap<String, Device>,
    annotations: BTreeMap<String, (String, usize)>,
    device_lines: HashMap<String, usize>,
    board: Option<(String, String)>,
    view: View,
    scale: f64,
    gap: i32,
    tracks: bool,
    silk: bool,
    styles: Vec<(String, String)>,
    title: String,
}
struct Device {
    id: String,
    kind: String,
    icon: String,
    line: usize,
    label: String,
    mapping: String,
    side: String,
}
impl Project {
    fn svg(&mut self, name: &str, w: i32, h: i32, body: String) {
        self.assets.insert(format!("__wl_{name}.svg"),format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{body}</svg>"#));
    }
    fn part(&mut self, name: &str, w: i32, h: i32, at: (i32, i32), body: String, pins: &str) {
        let origin = self
            .device_lines
            .get(name)
            .copied()
            .unwrap_or(self.board_line);
        self.lines.extend([origin, origin]);
        self.svg(name, w, h, body);
        self.source += &format!(
            "partdef WL_{name} {{ svg \"__wl_{name}.svg\" size {w} x {h} {pins} }}\npart {name}: WL_{name} at {},{}\n",
            at.0, at.1
        );
    }
}
fn valid_color(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
}
pub fn prepare(input: &Path, settings: Settings) -> Result<FsLoader, String> {
    let mut loader = FsLoader::default();
    let Ok(text) = std::fs::read_to_string(input) else {
        return Ok(loader);
    };
    let text = text.trim_start_matches('\u{feff}');
    if !wl_syntax::source_lines(text).any(|(_, l)| {
        matches!(
            l.split_whitespace().next(),
            Some(
                "board"
                    | "connect"
                    | "artwork"
                    | "template"
                    | "interface"
                    | "palette"
                    | "distribute"
            )
        )
    }) {
        if settings.view.is_some() {
            return Err("--view requires a board declaration".into());
        }
        return Ok(loader);
    }
    let (expanded, origins) = wl_syntax::expand_with_lines(text).map_err(|e| {
        format!(
            "{}:{}: {}",
            input.display(),
            text[..e.offset].lines().count() + 1,
            e.message
        )
    })?;
    let mut project = Project {
        scale: 10.,
        gap: 96,
        tracks: true,
        silk: true,
        ..Default::default()
    };
    let located = |e: String| format!("{}:{e}", input.display());
    let (src, lines) = shorthand::expand(&expanded, &mut project, &origins).map_err(located)?;
    project.parse(&src, &lines).map_err(located)?;
    let root = input.parent().unwrap_or(Path::new("."));
    if let Some((id, file)) = project.board.take() {
        let board =
            read(&root.join(&file)).map_err(|e| located(format!("{}: {e}", project.board_line)))?;
        if project.title.is_empty() {
            project.title = Path::new(&file)
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        }
        if settings.optimize {
            project.gap = project.gap.min(64);
        }
        if let Some(view) = settings.view {
            project.view = view
        }
        loader.view = project.view;
        layout::draw(&mut project, &board, &id, settings.optimize).map_err(located)?;
        project.lines.splice(0..0, [project.board_line; 2]);
        project.lines.append(&mut project.wire_lines);
        debug_assert_eq!(project.lines.len(), project.source.lines().count());
    } else if settings.view.is_some() {
        return Err("--view requires a board declaration".into());
    }
    loader.original = Some((text.to_owned(), project.lines));
    for (name, svg) in project.assets {
        loader
            .generated
            .insert(normalize(&root.join(name)), svg.into_bytes());
    }
    loader
        .generated
        .insert(normalize(input), project.source.into_bytes());
    Ok(loader)
}
