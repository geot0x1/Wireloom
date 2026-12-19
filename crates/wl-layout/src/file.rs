//! The `.layout.json` sidecar, schema 1 (docs/design.md §5.1).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use wl_core::ir::ElemId;

pub const SCHEMA: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutFile {
    pub schema: u32,
    /// Top-left corner of every connector, part and splice.
    #[serde(default)]
    pub nodes: BTreeMap<ElemId, Pos>,
    /// Hand-routed wires only; wires absent here are auto-routed.
    #[serde(default)]
    pub wires: BTreeMap<ElemId, WireRoute>,
    #[serde(default)]
    pub notes: BTreeMap<ElemId, Pos>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_block: Option<Pos>,
    /// Labels a person moved along their wire, by wire ID: one entry per label of the wire, in
    /// the order the wire writes them; `null` leaves that label where the script puts it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub label_pos: BTreeMap<ElemId, Vec<Option<LabelPos>>>,
}

impl Default for LayoutFile {
    fn default() -> Self {
        LayoutFile {
            schema: SCHEMA,
            nodes: BTreeMap::new(),
            wires: BTreeMap::new(),
            notes: BTreeMap::new(),
            title_block: None,
            label_pos: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pos {
    pub x: f64,
    pub y: f64,
}

/// Where one wire label sits: a fraction of the route length, and the side of the wire.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LabelPos {
    /// Fraction (0..1) of the route length, counted from the wire's first end.
    pub at: f64,
    /// The label is on the other side of the wire than usual: below a horizontal run, right of a
    /// rotated vertical one, left of an upright vertical one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flip: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireRoute {
    /// Pin paths (`X1.A3`) the route was drawn for; the route is discarded if they change.
    pub ends: [String; 2],
    /// Interior bend points `[x, y]`; consecutive points share an x or a y.
    pub bends: Vec<[f64; 2]>,
}

#[derive(Debug)]
pub enum LayoutFileError {
    Json(serde_json::Error),
    Schema(u32),
}

impl std::fmt::Display for LayoutFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LayoutFileError::Json(e) => write!(f, "invalid layout file: {e}"),
            LayoutFileError::Schema(v) => {
                write!(
                    f,
                    "layout file has schema {v}, this compiler understands schema {SCHEMA}"
                )
            }
        }
    }
}

impl std::error::Error for LayoutFileError {}

impl LayoutFile {
    pub fn from_json(text: &str) -> Result<LayoutFile, LayoutFileError> {
        let f: LayoutFile = serde_json::from_str(text).map_err(LayoutFileError::Json)?;
        if f.schema != SCHEMA {
            return Err(LayoutFileError::Schema(f.schema));
        }
        Ok(f)
    }

    /// Reads entries keyed by an old, order-based ID (`d.aliases`) as the stable ID that
    /// replaces it. An entry already under the new ID wins. Only this in-memory copy changes.
    pub fn migrate(&mut self, d: &wl_core::ir::Diagram) {
        fn rename<V>(m: &mut BTreeMap<ElemId, V>, old: &ElemId, new: &ElemId) {
            if !m.contains_key(new) {
                if let Some(v) = m.remove(old) {
                    m.insert(new.clone(), v);
                }
            }
        }
        for (old, new) in &d.aliases {
            rename(&mut self.nodes, old, new);
            rename(&mut self.wires, old, new);
            rename(&mut self.notes, old, new);
            rename(&mut self.label_pos, old, new);
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("layout file serializes")
    }
}
