//! Front end of the Wireloom compiler: source files, spans, diagnostics, AST and parser.

pub mod ast;
pub mod diag;
mod expand;
mod parser;
pub mod span;

pub use diag::{Diagnostic, Diagnostics, Label, Severity};
pub use expand::{ExpandError, expand, expand_with_lines, source_lines};
pub use parser::parse;
pub use span::{FileId, SourceFile, SourceMap, Span, Spanned};
