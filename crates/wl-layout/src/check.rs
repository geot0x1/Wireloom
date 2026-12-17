//! Checks a saved layout against the script it is merged with (docs/design.md §5.5).
//!
//! The layout file belongs to the people who arrange the sheet in the viewer. These diagnostics
//! tell whoever edits the script when that arrangement overrides the script (N0301) or when a
//! script change throws part of it away (W0302).

use wl_core::geom::Point;
use wl_core::ir::{Diagram, ElemId};
use wl_syntax::{Diagnostic, Severity};

use crate::{LayoutFile, LayoutState, MergeReport, Source};

/// Script position overridden by the saved layout.
pub const OVERRIDDEN: &str = "N0301";
/// Saved positions or hand-drawn routes the merge drops.
pub const LAYOUT_LOSS: &str = "W0302";

const OWNER_HELP: &str = "the saved layout is the arrangement made in the viewer: \
    move it there, or ask the person who arranged the sheet";

/// Diagnostics for merging `saved` into `d`, given the result of [`crate::resolve`].
pub fn check_layout(
    d: &Diagram,
    saved: &LayoutFile,
    state: &LayoutState,
    report: &MergeReport,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    overridden(d, saved, state, &mut out);
    lost(d, saved, report, &mut out);
    out
}

/// Turns every [`LAYOUT_LOSS`] warning into an error.
pub fn deny_layout_loss(diags: &mut [Diagnostic]) {
    for d in diags.iter_mut().filter(|d| d.code == LAYOUT_LOSS) {
        d.severity = Severity::Error;
    }
}

fn differs(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() > 0.5 || (a.y - b.y).abs() > 0.5
}

fn fmt(p: Point) -> String {
    format!("{},{}", p.x, p.y)
}

fn overridden(d: &Diagram, saved: &LayoutFile, state: &LayoutState, out: &mut Vec<Diagnostic>) {
    // Pieces placed on their own.
    for node in &d.nodes {
        let (None, Some(at), Some(p)) =
            (node.place.group, node.place.at, saved.nodes.get(&node.id))
        else {
            continue;
        };
        let p = Point::new(p.x, p.y);
        if differs(p, at) {
            out.push(
                Diagnostic::note(
                    OVERRIDDEN,
                    format!(
                        "`{}` is at {} in the saved layout; this `at {}` has no effect",
                        node.id,
                        fmt(p),
                        fmt(at)
                    ),
                )
                .with_primary(node.span, "overridden by the saved layout")
                .with_help(OWNER_HELP),
            );
        }
    }
    // Module instances: the first saved piece fixes the origin, as in `resolve`.
    for (g, group) in d.groups.iter().enumerate() {
        let Some(at) = group.at else { continue };
        let first = d.nodes.iter().find_map(|n| {
            let (Some(local), Some(p)) = (n.place.at, saved.nodes.get(&n.id)) else {
                return None;
            };
            (n.place.group == Some(g)).then(|| Point::new(p.x - local.x, p.y - local.y))
        });
        if let Some(origin) = first.filter(|o| differs(*o, at)) {
            out.push(
                Diagnostic::note(
                    OVERRIDDEN,
                    format!(
                        "module instance `{}` is at {} in the saved layout; this `at {}` has no effect",
                        group.name,
                        fmt(origin),
                        fmt(at)
                    ),
                )
                .with_primary(group.span, "overridden by the saved layout")
                .with_help(OWNER_HELP),
            );
        }
    }
    // Notes placed on their own.
    for note in &d.notes {
        let (None, Some(at), Some(p)) =
            (note.place.group, note.place.at, saved.notes.get(&note.id))
        else {
            continue;
        };
        if differs(Point::new(p.x, p.y), at) {
            out.push(
                Diagnostic::note(
                    OVERRIDDEN,
                    format!(
                        "note `{}` is at {} in the saved layout; its `at {}` has no effect",
                        note.id,
                        fmt(Point::new(p.x, p.y)),
                        fmt(at)
                    ),
                )
                .with_primary(note.span, "overridden by the saved layout")
                .with_help(OWNER_HELP),
            );
        }
    }
    // `via` on wires that were drawn by hand.
    for (i, w) in d.wires.iter().enumerate() {
        let kept = matches!(state.wires[i].source, Source::Saved | Source::Adjusted);
        if kept && !w.via.is_empty() {
            out.push(
                Diagnostic::note(
                    OVERRIDDEN,
                    format!(
                        "wire `{}` was drawn by hand in the saved layout; its `via` has no effect",
                        w.id
                    ),
                )
                .with_primary(w.span, "overridden by the saved layout")
                .with_help(OWNER_HELP),
            );
        }
    }
    // `label_at` on labels that were moved by hand.
    for w in &d.wires {
        let Some(saved_labels) = saved.label_pos.get(&w.id) else {
            continue;
        };
        for (k, (script, saved)) in w.label_at.iter().zip(saved_labels).enumerate() {
            let Some(p) = saved else { continue };
            if (p.at - script).abs() > 0.005 {
                out.push(
                    Diagnostic::note(
                        OVERRIDDEN,
                        format!(
                            "label {} of wire `{}` is at {} in the saved layout; its `label_at {}` has no effect",
                            k + 1,
                            w.id,
                            p.at,
                            script
                        ),
                    )
                    .with_primary(w.span, "overridden by the saved layout")
                    .with_help(OWNER_HELP),
                );
            }
        }
    }
}

fn lost(d: &Diagram, saved: &LayoutFile, report: &MergeReport, out: &mut Vec<Diagnostic>) {
    for id in &report.rerouted {
        let Some(r) = saved.wires.get(id) else {
            continue; // a `via` that does not fit: the script's own route, not a person's
        };
        let Some(w) = d.wires.iter().find(|w| &w.id == id) else {
            continue;
        };
        let now = [d.pin_path(w.ends[0]), d.pin_path(w.ends[1])];
        let mut diag = Diagnostic::warning(
            LAYOUT_LOSS,
            format!("the hand-drawn route of wire `{id}` no longer fits and will be auto-routed"),
        )
        .with_primary(w.span, "its hand-drawn route is dropped");
        diag = if r.ends == now {
            diag.with_note("a pin it ends on moved or now faces another way")
        } else {
            diag.with_note(format!(
                "it was drawn for {} -- {}; the script now has {} -- {}",
                r.ends[0], r.ends[1], now[0], now[1]
            ))
        };
        out.push(diag.with_help(
            "keep the wire's ends unchanged, or tell the person who arranged the sheet \
             to redraw it",
        ));
    }
    for id in &report.stale {
        let what = match (
            saved.wires.contains_key(id),
            saved.label_pos.contains_key(id),
        ) {
            (true, true) => "hand-drawn route and label position",
            (true, false) => "hand-drawn route",
            (false, true) => "label position",
            _ => "position",
        };
        out.push(
            Diagnostic::warning(
                LAYOUT_LOSS,
                format!(
                    "the saved layout has a {what} for `{id}`, which is no longer in the script; \
                     it will be dropped"
                ),
            )
            .with_help(rename_help(id)),
        );
    }
}

fn rename_help(id: &ElemId) -> String {
    format!(
        "if `{id}` was renamed or its pins changed, restore its old ID to keep the arrangement; \
         otherwise tell the person who arranged the sheet"
    )
}
