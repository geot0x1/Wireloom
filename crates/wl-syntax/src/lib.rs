//! Front end of the Wireloom compiler: source files, spans, diagnostics, AST and parser.

pub mod ast;
pub mod diag;
mod parser;
pub mod span;

pub use diag::{Diagnostic, Diagnostics, Label, Severity};
pub use parser::parse;
pub use span::{FileId, SourceFile, SourceMap, Span, Spanned};
