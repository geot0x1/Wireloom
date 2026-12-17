//! `wireloom` command-line interface.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ariadne::{Config, IndexType, Label, Report, ReportKind};
use clap::{Parser, Subcommand};
use wl_core::loader::SourceLoader;
use wl_core::{Compilation, CompileOptions, compile, summarize_pins};
use wl_layout::{
    LayoutFile, LayoutState, MergeReport, OVERRIDDEN, check_layout,
    deny_layout_loss as deny_layout_loss_in, resolve,
};
use wl_render::lint::lint;
use wl_render::{Backend, HtmlBackend, RenderInput, RenderOptions};
use wl_syntax::{Diagnostic, Severity, SourceMap};

#[derive(Parser)]
#[command(
    name = "wireloom",
    version,
    about = "Compile .wl wiring scripts into interactive harness diagrams"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Compile a script into an interactive HTML diagram.
    Build {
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
        /// Also list where every item, label and wire route ended up, one line each.
        #[arg(long)]
        boxes: bool,
    },
    /// List the partdefs and modules a script or library can use, with sizes and pins.
    Parts {
        /// A .wl script or a .wlib library.
        input: PathBuf,
        #[arg(long = "lib", value_name = "DIR")]
        lib_dirs: Vec<PathBuf>,
    },
}

/// Reads imports and assets from disk.
struct FsLoader;

impl SourceLoader for FsLoader {
    fn exists(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        std::fs::read(path)
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Build {
            input,
            layout,
            out,
            lib_dirs,
            deny_layout_loss,
        } => build(&input, layout, out, lib_dirs, deny_layout_loss),
        Command::Check {
            input,
            layout,
            lib_dirs,
            deny_layout_loss,
            boxes,
        } => check(&input, layout, lib_dirs, deny_layout_loss, boxes),
        Command::Parts { input, lib_dirs } => parts(&input, lib_dirs),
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

fn compile_and_report(input: &Path, lib_dirs: Vec<PathBuf>) -> Result<Compilation, String> {
    let opts = CompileOptions {
        lib_dirs: lib_search_path(lib_dirs),
    };
    let c = compile(input, &FsLoader, &opts);
    print_diagnostics(&c.sources, &c.diagnostics);
    let errors = c.diagnostics.iter().filter(|d| d.is_error()).count();
    if errors > 0 {
        return Err(format!(
            "could not compile `{}` due to {errors} error{}",
            input.display(),
            if errors == 1 { "" } else { "s" }
        ));
    }
    Ok(c)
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
    let mut diags = check_layout(d, file, &state, &report);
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
    let c = compile_and_report(input, lib_dirs)?;
    let saved = load_layout(input, layout)?;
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
    let warnings = warning_count(&c) + layout_warnings;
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

/// Prints the catalog of `input`, one line per definition. Errors in the script are only counted.
fn parts(input: &Path, lib_dirs: Vec<PathBuf>) -> Result<(), String> {
    let opts = CompileOptions {
        lib_dirs: lib_search_path(lib_dirs),
    };
    let c = compile(input, &FsLoader, &opts);
    let cat = &c.catalog;
    if cat.parts.is_empty() && cat.modules.is_empty() {
        print_diagnostics(&c.sources, &c.diagnostics);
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

fn build(
    input: &Path,
    layout: Option<PathBuf>,
    out: Option<PathBuf>,
    lib_dirs: Vec<PathBuf>,
    deny_layout_loss: bool,
) -> Result<(), String> {
    let c = compile_and_report(input, lib_dirs)?;
    let saved = load_layout(input, layout)?;
    let (state, report, _, overridden) = merge_and_report(&c, &saved, deny_layout_loss, false)?;
    let d = c.diagram.as_ref().expect("no errors means a diagram");

    let stem = stem(input);
    let out_path =
        out.unwrap_or_else(|| input_dir(input).join(format!("{stem}.{}", HtmlBackend.extension())));
    let opts = RenderOptions {
        layout_file_name: saved.name.clone(),
        fallback_title: stem,
    };
    let mut buf = Vec::new();
    HtmlBackend
        .render(
            &RenderInput {
                diagram: d,
                layout: &state,
                opts: &opts,
            },
            &mut buf,
        )
        .map_err(|e| e.to_string())?;
    std::fs::write(&out_path, buf)
        .map_err(|e| format!("cannot write `{}`: {e}", out_path.display()))?;

    eprintln!(
        "built {} ({} nodes, {} wires)",
        out_path.display(),
        d.nodes.len(),
        d.wires.len()
    );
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

fn print_diagnostics(sources: &SourceMap, diags: &[Diagnostic]) {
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
