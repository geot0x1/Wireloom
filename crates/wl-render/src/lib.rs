//! Back ends: turn a validated [`Diagram`] plus resolved [`LayoutState`] into output files.

pub mod boxes;
pub mod decor;
mod html;
pub mod lint;
pub mod svg;

use wl_core::ir::Diagram;
use wl_layout::LayoutState;

pub use html::{HtmlBackend, model_json};

pub struct RenderInput<'a> {
    pub diagram: &'a Diagram,
    pub layout: &'a LayoutState,
    pub opts: &'a RenderOptions,
}

#[derive(Debug, Clone)]
pub struct RenderOptions {
    /// File name the viewer's "Save layout" suggests, e.g. `pump_station.layout.json`.
    pub layout_file_name: String,
    /// Page title used when the diagram has no title block.
    pub fallback_title: String,
}

#[derive(Debug)]
pub enum RenderError {
    Io(std::io::Error),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::Io(e) => write!(f, "write failed: {e}"),
        }
    }
}

impl std::error::Error for RenderError {}

impl From<std::io::Error> for RenderError {
    fn from(e: std::io::Error) -> Self {
        RenderError::Io(e)
    }
}

/// An output format. New formats (static SVG, draw.io XML, wire lists) implement this.
pub trait Backend {
    /// Short name used on the command line: `html`, `svg`, `drawio`.
    fn id(&self) -> &'static str;
    /// File extension of the output, without the dot.
    fn extension(&self) -> &'static str;
    fn render(
        &self,
        input: &RenderInput<'_>,
        out: &mut dyn std::io::Write,
    ) -> Result<(), RenderError>;
}
