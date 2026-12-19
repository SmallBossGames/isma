//! Parser diagnostics.
//!
//! A [`ParseError`] is a single syntax diagnostic with a source position. The
//! position convention matches the Kotlin compiler CLI and ANTLR: `row` is the
//! 1-based line and `col` is the 0-based code-point column (ANTLR's
//! `charPositionInLine`), so `row:col` is directly comparable with the
//! `row:col:message` lines the Kotlin `lisma-compiler-cli` prints.

use lisma_lexer::LexError;

/// A syntax error at a source position.
///
/// `row` is 1-based (the line number); `col` is 0-based (the code-point column,
/// matching ANTLR's `charPositionInLine`). This is exactly the `row:col` the
/// Kotlin compiler emits, so positions are comparable across the two parsers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// 1-based line number.
    pub row: u32,
    /// 0-based code-point column.
    pub col: u32,
    /// Human-readable message.
    pub message: String,
}

impl ParseError {
    /// Build an error at a 1-based `row` / 0-based `col`.
    pub fn new(row: u32, col: u32, message: impl Into<String>) -> Self {
        Self {
            row,
            col,
            message: message.into(),
        }
    }

    /// Render as `row:col:message`, the Kotlin CLI's error-line format.
    pub fn render(&self) -> String {
        format!("{}:{}:{}", self.row, self.col, self.message)
    }
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}:{}", self.row, self.col, self.message)
    }
}

impl std::error::Error for ParseError {}

impl From<LexError> for ParseError {
    /// Convert a lexer diagnostic (unrecognized character) into a parse error.
    /// The lexer reports 1-based `line` and 0-based code-point `col`, so the
    /// position is carried over unchanged.
    fn from(err: LexError) -> Self {
        ParseError {
            row: err.line,
            col: err.col,
            message: err.message,
        }
    }
}
