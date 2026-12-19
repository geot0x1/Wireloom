//! Read-only summary of how a saved layout and a script fit together (`wireloom layout status`).

use wl_core::ir::{Diagram, ElemId};

use crate::{LayoutFile, OVERRIDDEN, check_layout, resolve};

/// A saved entry whose element is no longer in the script.
#[derive(Debug, Clone, PartialEq)]
pub struct Orphan {
    pub id: ElemId,
    /// `position`, `hand-drawn route`, `label position`, or both of the last two.
    pub what: &'static str,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LayoutStatus {
    /// Saved entries the script no longer has: they would be dropped.
    pub orphaned: Vec<Orphan>,
    /// Elements without a saved position or route: they are placed automatically.
    pub unplaced: Vec<ElemId>,
    /// Hand-drawn routes whose pins changed; they would be auto-routed.
    pub rerouted: Vec<ElemId>,
    /// Script positions (`at`, `via`, `label_at`) the saved layout overrides (N0301).
    pub shadowed: Vec<String>,
}

impl LayoutStatus {
    pub fn is_clean(&self) -> bool {
        self.orphaned.is_empty() && self.unplaced.is_empty() && self.rerouted.is_empty()
    }
}

/// Compares `saved` with `d` without changing anything.
pub fn layout_status(d: &Diagram, saved: &LayoutFile) -> LayoutStatus {
    let mut file = saved.clone();
    file.migrate(d);
    let (state, report) = resolve(d, Some(&file));
    let orphaned = report
        .stale
        .iter()
        .map(|id| Orphan {
            id: id.clone(),
            what: match (file.wires.contains_key(id), file.label_pos.contains_key(id)) {
                (true, true) => "hand-drawn route and label position",
                (true, false) => "hand-drawn route",
                (false, true) => "label position",
                _ => "position",
            },
        })
        .collect();
    let shadowed = check_layout(d, &file, &state, &report)
        .into_iter()
        .filter(|x| x.code == OVERRIDDEN)
        .map(|x| x.message)
        .collect();
    LayoutStatus {
        orphaned,
        unplaced: report.new,
        rerouted: report.rerouted,
        shadowed,
    }
}
