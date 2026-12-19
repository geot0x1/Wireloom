//! `wireloom` command-line interface.

use std::cell::RefCell;
use wl_illustrated as illustrated;
mod netlist;
mod output;

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ariadne::{Config, IndexType, Label, Report, ReportKind};
use clap::{Parser, Subcommand};
use wl_core::{Compilation, CompileOptions, compile, summarize_pins};
use wl_layout::{
    LayoutFile, LayoutState, MergeReport, OVERRIDDEN, check_layout,
    deny_layout_loss as deny_layout_loss_in, layout_status, resolve,
};
use wl_render::lint::lint;
use wl_render::{RenderInput, RenderOptions};
use wl_syntax::{Diagnostic, Severity, SourceMap};

mod explain;

#[derive(Parser)]
#[command(
    name = "wireloom",
    version,
    about = "Compile .wl wiring scripts into interactive harness diagrams"
)]
struct Cli {
    /// One line per diagnostic (`file:line:col: error[E0104] message. help`) instead of the
    /// boxed report. Far fewer tokens for an agent to read.
    #[arg(long, global = true)]
    brief: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List top-side PCB connectors and their pad nets.
    Inspect {
        input: PathBuf,
        #[arg(long)]
        connectors: bool,
    },
    /// Create a board view with editable connector labels.
    Init {
        #[arg(long)]
        kicad: PathBuf,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Render a small PNG for visual review.
    Preview {
        input: PathBuf,
        #[arg(long,default_value_t=1200,value_parser=clap::value_parser!(u32).range(1..=32768))]
        width: u32,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Generate an automatically spaced board diagram without applying saved positions.
    Arrange {
        input: PathBuf,
        #[arg(long)]
        optimize: bool,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Compile to interactive HTML or standalone SVG, PNG and PDF.
    Build {
        #[command(flatten)]
        output: output::Output,
        #[arg(long, value_enum)]
        view: Option<illustrated::View>,
        /// The .wl script.
        input: PathBuf,
        /// Saved layout to merge. Default: <input stem>.layout.json next to the input, if present.
        #[arg(long)]
        layout: Option<PathBuf>,
        /// Output file. Default: <input stem>.html next to the input.
        #[arg(long, short)]
        out: Option<PathBuf>,
        /// Library directory searched by `import` (repeatable).
        #[arg(long = "lib", value_name = "DIR")]
        lib_dirs: Vec<PathBuf>,
        /// Fail, writing nothing, if the build would drop saved positions or hand-drawn routes.
        #[arg(long)]
        deny_layout_loss: bool,
    },
    /// Validate a script, and its saved layout, without writing anything.
    Check {
        input: PathBuf,
        /// Saved layout to check against. Default: <input stem>.layout.json next to the input.
        #[arg(long)]
        layout: Option<PathBuf>,
        #[arg(long = "lib", value_name = "DIR")]
        lib_dirs: Vec<PathBuf>,
        /// Fail if building would drop saved positions or hand-drawn routes.
        #[arg(long)]
        deny_layout_loss: bool,
        /// Print a compact validation summary.
        #[arg(long,conflicts_with_all=["json","boxes"])]
        summary: bool,
        /// Also list where every item, label and wire route ended up, one line each.
        #[arg(long)]
        boxes: bool,
        /// Print every diagnostic as one JSON document on stdout, and nothing else.
        #[arg(long)]
        json: bool,
    },
    /// Long-form help for a diagnostic code such as E0103.
    Explain {
        /// The code, or `all` to list every code.
        code: String,
    },
    /// Print the script after `let`, `repeat`, `${..}` and wire ranges are expanded. Writes nothing.
    Expand { input: PathBuf },
    /// Inspect a saved layout without changing it.
    Layout {
        #[command(subcommand)]
        action: LayoutAction,
    },
    /// Write the wire list (from, to, colour, gauge, label) to stdout, in a fixed order.
    Export {
        input: PathBuf,
        /// Output format.
        #[arg(long, value_enum, default_value = "csv")]
        format: ExportFormat,
        #[arg(long = "lib", value_name = "DIR")]
        lib_dirs: Vec<PathBuf>,
    },
    /// Compare the connections of two scripts, ignoring layout. Exits 1 if they differ.
    Diff {
        old: PathBuf,
        new: PathBuf,
        #[arg(long = "lib", value_name = "DIR")]
        lib_dirs: Vec<PathBuf>,
    },
    /// List the partdefs and modules a script or library can use, with sizes and pins.
    Parts {
        /// A .wl script or a .wlib library.
        input: PathBuf,
        #[arg(long = "lib", value_name = "DIR")]
        lib_dirs: Vec<PathBuf>,
    },
}

#[derive(Subcommand)]
enum LayoutAction {
    /// List saved positions the script no longer has, elements without one, and script
    /// positions the saved layout overrides. Writes nothing.
    Status {
        input: PathBuf,
        /// Saved layout. Default: <input stem>.layout.json next to the input.
        #[arg(long)]
        layout: Option<PathBuf>,
        #[arg(long = "lib", value_name = "DIR")]
        lib_dirs: Vec<PathBuf>,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum ExportFormat {
    Csv,
    Json,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    BRIEF.store(cli.brief, std::sync::atomic::Ordering::Relaxed);
    let result = match cli.command {
        Command::Inspect { input, connectors } => illustrated::inspect(&input, connectors),
        Command::Init { kicad, out } => illustrated::init(&kicad, out),
        Command::Preview { input, width, out } => build(
            &input,
            None,
            out.or_else(|| Some(input.with_extension("preview.png"))),
            vec![],
            false,
            output::Output {
                format: vec![output::Format::Png],
                png_width: Some(width),
                pdf_size: None,
            },
            Default::default(),
        ),
        Command::Arrange {
            input,
            optimize,
            out,
        } => build(
            &input,
            None,
            out.or_else(|| Some(input.with_extension("arranged.html"))),
            vec![],
            false,
            output::Output {
                format: vec![output::Format::Html],
                png_width: None,
                pdf_size: None,
            },
            illustrated::Settings {
                automatic: true,
                optimize,
                ..Default::default()
            },
        ),
        Command::Build {
            output,
            view,
            input,
            layout,
            out,
            lib_dirs,
            deny_layout_loss,
        } => build(
            &input,
            layout,
            out,
            lib_dirs,
            deny_layout_loss,
            output,
            illustrated::Settings {
                view,
                ..Default::default()
            },
        ),
        Command::Check {
            input,
            layout,
            lib_dirs,
            deny_layout_loss,
            boxes,
            summary,
            json,
        } => {
            if summary {
                SUMMARY.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            if json {
                check_json(&input, layout, lib_dirs, deny_layout_loss)
            } else {
                check(&input, layout, lib_dirs, deny_layout_loss, boxes)
            }
        }
        Command::Explain { code } => explain_cmd(&code),
        Command::Layout {
            action:
                LayoutAction::Status {
                    input,
                    layout,
                    lib_dirs,
                },
        } => layout_status_cmd(&input, layout, lib_dirs),
        Command::Parts { input, lib_dirs } => parts(&input, lib_dirs),
        Command::Expand { input } => expand(&input),
        Command::Export {
            input,
            format,
            lib_dirs,
        } => export(&input, format, lib_dirs),
        Command::Diff { old, new, lib_dirs } => diff(&old, &new, lib_dirs),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            if !msg.is_empty() {
                eprintln!("error: {msg}");
            }
            ExitCode::FAILURE
        }
    }
}

/// `--lib` dirs, then `$WIRELOOM_LIB` (path-list), then `./lib` if it exists.
fn lib_search_path(mut dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    if let Some(env) = std::env::var_os("WIRELOOM_LIB") {
        dirs.extend(std::env::split_paths(&env));
    }
    let local = PathBuf::from("lib");
    if local.is_dir() && !dirs.contains(&local) {
        dirs.push(local);
    }
    dirs
}

fn compile_and_report(
    input: &Path,
    lib_dirs: Vec<PathBuf>,
) -> Result<(Compilation, PathBuf), String> {
    compile_with(input, lib_dirs, Default::default())
}
fn compile_with(
    input: &Path,
    lib_dirs: Vec<PathBuf>,
    settings: illustrated::Settings,
) -> Result<(Compilation, PathBuf), String> {
    let opts = CompileOptions {
        lib_dirs: lib_search_path(lib_dirs),
    };
    let loader = illustrated::prepare(input, settings)?;
    let c = compile(input, &loader, &opts);
    loader.report(input, &c.sources, &c.diagnostics, print_diagnostics);
    let errors = c.diagnostics.iter().filter(|d| d.is_error()).count();
    if errors > 0 {
        return Err(format!(
            "could not compile `{}` due to {errors} error{}",
            input.display(),
            if errors == 1 { "" } else { "s" }
        ));
    }
    Ok((c, loader.view.base(input)))
}

/// The saved layout of `input`: `--layout`, or `<stem>.layout.json` next to it if present.
struct SavedLayout {
    path: PathBuf,
    /// File name the viewer saves to.
    name: String,
    file: Option<LayoutFile>,
}

fn load_layout(input: &Path, layout: Option<PathBuf>) -> Result<SavedLayout, String> {
    let stem = stem(input);
    let name = format!("{stem}.layout.json");
    let (path, explicit) = match layout {
        Some(p) => (p, true),
        None => (input_dir(input).join(&name), false),
    };
    let file = if path.is_file() {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
        Some(LayoutFile::from_json(&text).map_err(|e| format!("`{}`: {e}", path.display()))?)
    } else if explicit {
        return Err(format!("layout file `{}` not found", path.display()));
    } else {
        None
    };
    Ok(SavedLayout { path, name, file })
}

fn stem(input: &Path) -> String {
    input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("diagram")
        .to_string()
}

fn input_dir(input: &Path) -> PathBuf {
    input.parent().map(Path::to_path_buf).unwrap_or_default()
}

/// Merges the saved layout and checks it against the script (docs/design.md §5.5).
/// `notes` keeps the N0301 notes; otherwise only their count is returned.
fn merge_and_report(
    c: &Compilation,
    saved: &SavedLayout,
    deny_layout_loss: bool,
    notes: bool,
) -> Result<(LayoutState, MergeReport, usize, usize), String> {
    let d = c.diagram.as_ref().expect("no errors means a diagram");
    let (state, report) = resolve(d, saved.file.as_ref());
    let Some(file) = &saved.file else {
        return Ok((state, report, 0, 0));
    };
    let mut file = file.clone();
    file.migrate(d);
    let mut diags = check_layout(d, &file, &state, &report);
    if deny_layout_loss {
        deny_layout_loss_in(&mut diags);
    }
    let overridden = diags.iter().filter(|d| d.code == OVERRIDDEN).count();
    if !notes {
        diags.retain(|d| d.code != OVERRIDDEN);
    }
    print_diagnostics(&c.sources, &diags);
    let errors = diags.iter().filter(|d| d.is_error()).count();
    if errors > 0 {
        return Err(format!(
            "`{}` would lose {errors} saved position{} or hand-drawn route{} \
             (--deny-layout-loss)",
            saved.path.display(),
            if errors == 1 { "" } else { "s" },
            if errors == 1 { "" } else { "s" },
        ));
    }
    let warnings = diags
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count();
    Ok((state, report, warnings, overridden))
}

fn layout_status_cmd(
    input: &Path,
    layout: Option<PathBuf>,
    lib_dirs: Vec<PathBuf>,
) -> Result<(), String> {
    let (c, base) = compile_and_report(input, lib_dirs)?;
    let saved = load_layout(&base, layout)?;
    let Some(file) = &saved.file else {
        println!(
            "no saved layout ({}): everything is placed automatically",
            saved.path.display()
        );
        return Ok(());
    };
    let d = c.diagram.as_ref().expect("no errors means a diagram");
    let s = layout_status(d, file);
    println!("layout: {}", saved.path.display());
    println!(
        "orphaned ({}): saved but not in the script, dropped on build",
        s.orphaned.len()
    );
    for o in &s.orphaned {
        println!("  {}  [{}]", o.id, o.what);
    }
    println!(
        "unplaced ({}): in the script, no saved position, placed automatically",
        s.unplaced.len()
    );
    for id in &s.unplaced {
        println!("  {id}");
    }
    if !s.rerouted.is_empty() {
        println!(
            "rerouted ({}): hand-drawn route no longer fits, auto-routed",
            s.rerouted.len()
        );
        for id in &s.rerouted {
            println!("  {id}");
        }
    }
    println!(
        "shadowed ({}): script position overridden by the saved layout (N0301)",
        s.shadowed.len()
    );
    for m in &s.shadowed {
        println!("  {m}");
    }
    Ok(())
}

fn warning_count(c: &Compilation) -> usize {
    c.diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count()
}

/// Readability warnings listed by `check`; the rest are only counted.
const SHOWN: usize = 20;

fn check(
    input: &Path,
    layout: Option<PathBuf>,
    lib_dirs: Vec<PathBuf>,
    deny_layout_loss: bool,
    boxes: bool,
) -> Result<(), String> {
    let (c, base) = compile_and_report(input, lib_dirs)?;
    print_diagnostics(&c.sources, &c.unconnected);
    let saved = load_layout(&base, layout)?;
    let (state, report, layout_warnings, _) = merge_and_report(&c, &saved, deny_layout_loss, true)?;
    let d = c.diagram.as_ref().expect("no errors means a diagram");
    if boxes {
        print!("{}", wl_render::boxes::boxes(d, &state));
    }
    let drawing = lint(d, &state);
    print_diagnostics(&c.sources, &drawing[..drawing.len().min(SHOWN)]);
    if drawing.len() > SHOWN {
        eprintln!(
            "… and {} more readability warning(s)",
            drawing.len() - SHOWN
        );
    }
    let warnings = warning_count(&c) + c.unconnected.len() + layout_warnings;
    eprintln!(
        "ok: {} nodes, {} wires, {} nets{}{}",
        d.nodes.len(),
        d.wires.len(),
        d.nets.len(),
        if warnings > 0 {
            format!(", {warnings} warning(s)")
        } else {
            String::new()
        },
        if drawing.is_empty() {
            String::new()
        } else {
            format!(", {} drawing warning(s)", drawing.len())
        }
    );
    if saved.file.is_some() {
        eprintln!(
            "layout: checked {}{}",
            saved.path.display(),
            summarize_merge(&report)
        );
    }
    Ok(())
}

fn export(input: &Path, format: ExportFormat, lib_dirs: Vec<PathBuf>) -> Result<(), String> {
    let (c, _) = compile_and_report(input, lib_dirs)?;
    let rows = netlist::rows(c.diagram.as_ref().expect("no errors means a diagram"));
    print!(
        "{}",
        match format {
            ExportFormat::Csv => netlist::to_csv(&rows),
            ExportFormat::Json => netlist::to_json(&rows),
        }
    );
    Ok(())
}

fn diff(old: &Path, new: &Path, lib_dirs: Vec<PathBuf>) -> Result<(), String> {
    let (a, _) = compile_and_report(old, lib_dirs.clone())?;
    let (b, _) = compile_and_report(new, lib_dirs)?;
    let d = netlist::diff(
        &netlist::rows(a.diagram.as_ref().expect("diagram")),
        &netlist::rows(b.diagram.as_ref().expect("diagram")),
    );
    if d.is_empty() {
        println!("no difference in connections");
        return Ok(());
    }
    print!("{}", d.render());
    // The listing is the result; the exit code alone says they differ.
    Err(String::new())
}

/// Prints the catalog of `input`, one line per definition. Errors in the script are only counted.
fn parts(input: &Path, lib_dirs: Vec<PathBuf>) -> Result<(), String> {
    let opts = CompileOptions {
        lib_dirs: lib_search_path(lib_dirs),
    };
    let loader = illustrated::prepare(input, Default::default())?;
    let c = compile(input, &loader, &opts);
    let cat = &c.catalog;
    if cat.parts.is_empty() && cat.modules.is_empty() {
        loader.report(input, &c.sources, &c.diagnostics, print_diagnostics);
        return Err(format!("`{}` defines and imports nothing", input.display()));
    }
    for p in &cat.parts {
        let pins: Vec<String> = p
            .pins
            .iter()
            .map(|(name, a)| {
                format!(
                    "{name} {},{} {}",
                    a.pos.x,
                    a.pos.y,
                    format!("{:?}", a.dir).to_lowercase()
                )
            })
            .collect();
        println!(
            "partdef {} {}x{}{}{}: {}",
            p.name,
            p.size.w,
            p.size.h,
            if p.back { " back" } else { "" },
            p.svg
                .as_ref()
                .map(|s| format!(" svg {s}"))
                .unwrap_or_default(),
            if pins.is_empty() {
                "no pins".to_string()
            } else {
                pins.join(" | ")
            }
        );
    }
    for m in &cat.modules {
        let names: Vec<&str> = m.pins.iter().map(String::as_str).collect();
        let detail = if m.detail.is_empty() {
            String::new()
        } else {
            format!(" [{}]", m.detail)
        };
        println!(
            "{} {}: {}{detail}",
            if m.connector { "connector" } else { "module" },
            m.name,
            summarize_pins(&names)
        );
    }
    let errors = c.diagnostics.iter().filter(|d| d.is_error()).count();
    if errors > 0 {
        eprintln!("note: the script has {errors} error(s); `wireloom check` lists them");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build(
    input: &Path,
    layout: Option<PathBuf>,
    out: Option<PathBuf>,
    lib_dirs: Vec<PathBuf>,
    deny_layout_loss: bool,
    output: output::Output,
    settings: illustrated::Settings,
) -> Result<(), String> {
    let (c, base) = compile_with(input, lib_dirs, settings)?;
    let saved = if settings.automatic {
        SavedLayout {
            path: base.with_extension("arranged.layout.json"),
            file: None,
            name: format!("{}.arranged.layout.json", stem(&base)),
        }
    } else {
        load_layout(&base, layout)?
    };
    let (state, report, _, overridden) = merge_and_report(&c, &saved, deny_layout_loss, false)?;
    let d = c.diagram.as_ref().expect("no errors means a diagram");

    let stem = stem(input);
    if out.is_some() && output.format.len() > 1 {
        return Err("--out requires a single format".into());
    }
    let opts = RenderOptions {
        layout_file_name: saved.name.clone(),
        fallback_title: stem,
    };
    let files = output::render(
        &RenderInput {
            diagram: d,
            layout: &state,
            opts: &opts,
        },
        &output,
    )?;
    for (format, buf) in output.format.iter().zip(files) {
        let out_path = out
            .clone()
            .unwrap_or_else(|| base.with_extension(format.extension()));
        std::fs::write(&out_path, buf)
            .map_err(|e| format!("cannot write `{}`: {e}", out_path.display()))?;

        eprintln!(
            "built {} ({} nodes, {} wires)",
            out_path.display(),
            d.nodes.len(),
            d.wires.len()
        );
    }
    let unclear = lint(d, &state).len();
    if unclear > 0 {
        eprintln!("drawing: {unclear} readability warning(s) (`wireloom check` lists them)");
    }
    if saved.file.is_some() {
        eprintln!(
            "layout: merged {}{}",
            saved.path.display(),
            summarize_merge(&report)
        );
        if overridden > 0 {
            eprintln!(
                "layout: the saved layout overrides {overridden} position(s) written in the \
                 script (`wireloom check` lists them)"
            );
        }
    } else {
        eprintln!(
            "layout: automatic (save one from the viewer as {})",
            saved.path.display()
        );
    }
    Ok(())
}

fn summarize_merge(r: &MergeReport) -> String {
    let mut parts = Vec::new();
    let list = |ids: &[wl_core::ir::ElemId]| {
        let mut s: Vec<String> = ids.iter().take(5).map(ToString::to_string).collect();
        if ids.len() > 5 {
            s.push(format!("+{} more", ids.len() - 5));
        }
        s.join(", ")
    };
    if !r.new.is_empty() {
        parts.push(format!(
            "{} new auto-placed ({})",
            r.new.len(),
            list(&r.new)
        ));
    }
    if !r.rerouted.is_empty() {
        parts.push(format!(
            "{} hand-drawn route(s) no longer fit and were auto-routed ({})",
            r.rerouted.len(),
            list(&r.rerouted)
        ));
    }
    if !r.stale.is_empty() {
        parts.push(format!(
            "{} stale entr{} ignored ({})",
            r.stale.len(),
            if r.stale.len() == 1 { "y" } else { "ies" },
            list(&r.stale)
        ));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(": {}", parts.join("; "))
    }
}

static SUMMARY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static BRIEF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `wireloom expand`: the script as the compiler parses it.
fn expand(input: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(input)
        .map_err(|e| format!("cannot read `{}`: {e}", input.display()))?;
    let loader = illustrated::prepare(input, Default::default())?;
    if let Some(script) = loader.generated.get(&wl_core::loader::normalize(input)) {
        print!("{}", String::from_utf8_lossy(script));
        return Ok(());
    }
    match wl_syntax::expand(&text) {
        Ok(out) => {
            print!("{out}");
            Ok(())
        }
        Err(e) => {
            let (line, col) = line_col(&text, e.offset);
            Err(format!(
                "{}:{line}:{col}: error[E0010] {}{}",
                input.display(),
                e.message,
                e.help.map(|h| format!(". help: {h}")).unwrap_or_default()
            ))
        }
    }
}

/// 1-based line and column of a byte offset.
fn line_col(text: &str, offset: usize) -> (usize, usize) {
    let head = &text[..offset.min(text.len())];
    let line = head.matches('\n').count() + 1;
    let col = head.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, col)
}

/// One line per diagnostic, for `--brief`.
fn print_brief(sources: &SourceMap, diags: &[Diagnostic]) {
    for d in diags {
        let kind = match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
        };
        let place = match d
            .primary_span()
            .or_else(|| d.labels.first().map(|l| l.span))
        {
            Some(s) => {
                let f = sources.get(s.file);
                let (line, col) = line_col(&f.text, s.start);
                format!("{}:{line}:{col}: ", f.path.display())
            }
            None => String::new(),
        };
        let label = d
            .primary_span()
            .and_then(|_| d.labels.iter().find(|l| l.primary))
            .filter(|l| !l.message.is_empty() && l.message != d.message)
            .map(|l| format!(" ({})", l.message))
            .unwrap_or_default();
        let help = d
            .help
            .as_ref()
            .map(|h| format!(". help: {h}"))
            .unwrap_or_default();
        eprintln!("{place}{kind}[{}] {}{label}{help}", d.code, d.message);
    }
}

thread_local! {
    /// While `check --json` runs, diagnostics are collected here instead of printed.
    static COLLECTED: RefCell<Option<Vec<serde_json::Value>>> = const { RefCell::new(None) };
}

fn explain_cmd(code: &str) -> Result<(), String> {
    if code.eq_ignore_ascii_case("all") {
        for e in explain::ENTRIES {
            println!("{}  {}", e.code, e.title);
        }
        return Ok(());
    }
    match explain::lookup(code) {
        Some(e) => {
            print!("{}", explain::render(e));
            Ok(())
        }
        None => Err(format!(
            "unknown diagnostic code `{code}`; `wireloom explain all` lists them"
        )),
    }
}

/// `check --json`: one document on stdout, exit code 1 if it holds an error.
fn check_json(
    input: &Path,
    layout: Option<PathBuf>,
    lib_dirs: Vec<PathBuf>,
    deny_layout_loss: bool,
) -> Result<(), String> {
    COLLECTED.with(|c| *c.borrow_mut() = Some(Vec::new()));
    let result = check_collect(input, layout, lib_dirs, deny_layout_loss);
    let items = COLLECTED
        .with(|c| c.borrow_mut().take())
        .unwrap_or_default();
    let count = |sev: &str| items.iter().filter(|d| d["severity"] == sev).count();
    let (errors, warnings, notes) = (count("error"), count("warning"), count("note"));
    let doc = serde_json::json!({
        "schema": 1,
        "input": input.display().to_string(),
        "ok": result.is_ok(),
        "error": result.as_ref().err().filter(|m| !m.is_empty()),
        "counts": { "errors": errors, "warnings": warnings, "notes": notes },
        "diagnostics": items,
    });
    println!("{}", serde_json::to_string_pretty(&doc).expect("json"));
    result.map_err(|_| String::new())
}

fn check_collect(
    input: &Path,
    layout: Option<PathBuf>,
    lib_dirs: Vec<PathBuf>,
    deny_layout_loss: bool,
) -> Result<(), String> {
    let (c, base) = compile_and_report(input, lib_dirs)?;
    print_diagnostics(&c.sources, &c.unconnected);
    let saved = load_layout(&base, layout)?;
    let (state, _, _, _) = merge_and_report(&c, &saved, deny_layout_loss, true)?;
    let d = c.diagram.as_ref().expect("no errors means a diagram");
    print_diagnostics(&c.sources, &lint(d, &state));
    Ok(())
}

/// The name in a `did you mean `X`?` help line.
fn suggestion(d: &Diagnostic) -> Option<String> {
    let help = d.help.as_deref()?;
    let rest = help.strip_prefix("did you mean `")?;
    Some(rest[..rest.find('`')?].to_string())
}

fn json_span(sources: &SourceMap, s: wl_syntax::Span) -> serde_json::Value {
    let file = sources.get(s.file);
    let pos = |off: usize| {
        let off = off.min(file.text.len());
        let before = &file.text[..off];
        let line = before.matches('\n').count() + 1;
        let col = before[before.rfind('\n').map_or(0, |i| i + 1)..]
            .chars()
            .count()
            + 1;
        (line, col)
    };
    let (line, col) = pos(s.start);
    let (end_line, end_col) = pos(s.end);
    serde_json::json!({
        "file": file.path.display().to_string(),
        "start": s.start, "end": s.end,
        "line": line, "col": col, "end_line": end_line, "end_col": end_col,
    })
}

fn diagnostic_json(sources: &SourceMap, d: &Diagnostic) -> serde_json::Value {
    let severity = match d.severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Note => "note",
    };
    let span = d
        .primary_span()
        .or_else(|| d.labels.first().map(|l| l.span));
    let fix = match (suggestion(d), span) {
        (Some(with), Some(s)) => {
            serde_json::json!({ "replace": json_span(sources, s), "with": with })
        }
        _ => serde_json::Value::Null,
    };
    serde_json::json!({
        "code": d.code,
        "severity": severity,
        "message": d.message,
        "span": span.map(|s| json_span(sources, s)),
        "labels": d.labels.iter().map(|l| {
            let mut v = json_span(sources, l.span);
            v["message"] = l.message.clone().into();
            v["primary"] = l.primary.into();
            v
        }).collect::<Vec<_>>(),
        "help": d.help,
        "notes": d.notes,
        "suggestion": suggestion(d),
        "fix": fix,
        "explain": format!("wireloom explain {}", d.code),
    })
}

fn print_diagnostics(sources: &SourceMap, diags: &[Diagnostic]) {
    let collected = COLLECTED.with(|c| {
        c.borrow_mut().as_mut().map(|v| {
            v.extend(diags.iter().map(|d| diagnostic_json(sources, d)));
        })
    });
    if collected.is_some() {
        return;
    }
    if SUMMARY.load(std::sync::atomic::Ordering::Relaxed) {
        for d in diags.iter().filter(|d| d.is_error()) {
            print_brief(sources, std::slice::from_ref(d));
        }
        return;
    }
    if BRIEF.load(std::sync::atomic::Ordering::Relaxed) {
        return print_brief(sources, diags);
    }
    let color = std::io::stderr().is_terminal();
    let config = Config::default()
        .with_index_type(IndexType::Byte)
        .with_color(color);
    let mut cache = ariadne::sources(
        sources
            .iter()
            .map(|(_, f)| (f.path.display().to_string(), f.text.clone()))
            .collect::<Vec<_>>(),
    );
    for d in diags {
        let kind = match d.severity {
            Severity::Error => ReportKind::Error,
            Severity::Warning => ReportKind::Warning,
            Severity::Note => ReportKind::Advice,
        };
        let name_of = |s: wl_syntax::Span| sources.get(s.file).path.display().to_string();
        let anchor = match d
            .primary_span()
            .or_else(|| d.labels.first().map(|l| l.span))
        {
            Some(s) => (name_of(s), s.start..s.end),
            None => {
                // No location: plain message.
                let tag = match d.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                    Severity::Note => "note",
                };
                eprintln!("{tag}[{}]: {}", d.code, d.message);
                for n in &d.notes {
                    eprintln!("  = note: {n}");
                }
                if let Some(h) = &d.help {
                    eprintln!("  = help: {h}");
                }
                continue;
            }
        };
        let mut report = Report::build(kind, anchor)
            .with_config(config)
            .with_code(d.code)
            .with_message(&d.message);
        for (i, l) in d.labels.iter().enumerate() {
            let mut label = Label::new((name_of(l.span), l.span.start..l.span.end))
                .with_message(&l.message)
                .with_order(i as i32);
            if !l.primary {
                label = label.with_priority(-1);
            }
            report = report.with_label(label);
        }
        for n in &d.notes {
            report = report.with_note(n);
        }
        if let Some(h) = &d.help {
            report = report.with_help(h);
        }
        let _ = report.finish().eprint(&mut cache);
    }
}
