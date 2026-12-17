//! Middle end of the Wireloom compiler: the validated netlist IR, AST→IR lowering, library
//! imports and electrical rule checks (ERC).

pub mod color;
pub mod geom;
pub mod ir;
pub mod loader;
mod lower;

pub use lower::{
    Catalog, Compilation, CompileOptions, ModuleInfo, PartInfo, compile, summarize_pins,
};
