//! LISMA AST → HSM lowering — the translator phase of the Rust toolchain.
//!
//! Consumes the parser's [`Ast`] and produces a complete [`Hsm`]: variable
//! tables (global + per-state, parent-chained), the state automaton
//! (states, transitions/guards, pseudo states), ODE/algebraic/PDE equations
//! with lowered expressions, initial conditions (including the `TIME`
//! injection), the linear system and constant values. This is a faithful port
//! of the Kotlin `lisma-compiler/lisma-translator-hsm` module
//! (`ASTTreeTranslator` + the `analysis/parser/visitor` package), plus the
//! two hsm-core services the translation needs (`Infix2PolizConverter` →
//! [`expr::to_poliz`], `ConstValueCalculator` → [`const_calc`]).
//!
//! # Entry point
//!
//! ```no_run
//! # fn main() {
//! let ast = lisma_parser::parse("x' = 1;\n").unwrap();
//! let hsm = lisma_translator::translate(ast).unwrap();
//! # }
//! ```
//!
//! # Errors
//!
//! Translation diagnostics are [`Diagnostic`]s rendered `row:col:message`.
//! Every semantic error in the Kotlin compiler is an `IsmaSemanticError`
//! without a source position, and the compiler CLI renders those `-1:-1`
//! (verified against the live `lisma-compiler-cli`); this crate matches that
//! exactly — semantic diagnostics carry `row = col = -1`. The parser owns
//! positioned (syntax) diagnostics; no per-node AST spans are needed.
//!
//! Two error mechanisms exist, mirroring the Kotlin code:
//!
//! - **collected** semantic errors — translation continues, the errors are
//!   returned together at the end (`Err` when the list is non-empty);
//! - **fatal** errors — the Kotlin visitors throw uncaught
//!   `RuntimeException`s (e.g. a PDE referencing an undeclared spatial
//!   variable) that abort the whole compilation with a stack trace and exit
//!   code 1. The port surfaces those as an immediate `Err` with a single
//!   `-1:-1` diagnostic carrying the exception message. (The Kotlin stack
//!   trace on stderr is not part of the stdout contract; `ConstValueCalculator`'s
//!   `e.printStackTrace()` is likewise not reproduced — its semantic error
//!   and `0.0` fallback value are.)
//!
//! # Modules
//!
//! - [`context`] — `ParserContext`, `CycleIndex`, built-in constants, name
//!   resolution (`getVariableNameWithIndex` equivalents).
//! - [`expr`] — `ExpressionVisitor` (AST → token sequence) and the
//!   infix→postfix (POLIZ) conversion.
//! - [`const_calc`] — `ConstValueCalculator` (constant folding with the
//!   legacy quirks preserved).
//! - [`translate`] — the pass pipeline (the `ASTTreeTranslator.parse`
//!   sequence).
//! - [`dump`] — a canonical structural dump of an [`Hsm`], used by the
//!   differential test against the Kotlin translator and reusable by the
//!   backend (Task 07) and parity tooling (Task 10).
//!
//! See the crate `README.md` for the parity notes and known divergences.

mod const_calc;
mod context;
mod dump;
mod expr;
mod translate;

pub use dump::dump_hsm;
pub use translate::translate;

/// A translation diagnostic: `row:col:message`.
///
/// `row` is 1-based and `col` is the 0-based code-point column — the same
/// convention as [`lisma_parser::ParseError`] and the Kotlin CLI. Semantic
/// errors have no source position in the Kotlin model (`IsmaSemanticError`)
/// and render `-1:-1`; see [`translate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// 1-based line number, or `-1` for positionless (semantic) errors.
    pub row: i32,
    /// 0-based code-point column, or `-1` for positionless errors.
    pub col: i32,
    /// The diagnostic message.
    pub message: String,
}

impl Diagnostic {
    /// A semantic diagnostic — no source position (`-1:-1`), matching the
    /// Kotlin `IsmaSemanticError` → CLI rendering.
    pub fn semantic(message: impl Into<String>) -> Self {
        Self {
            row: -1,
            col: -1,
            message: message.into(),
        }
    }

    /// Renders `row:col:message`, the Kotlin CLI's error-line format.
    pub fn render(&self) -> String {
        format!("{}:{}:{}", self.row, self.col, self.message)
    }
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}:{}", self.row, self.col, self.message)
    }
}

impl std::error::Error for Diagnostic {}

/// The collected diagnostic list — mirrors hsm-core's `IsmaErrorList`
/// (a `LinkedList`).
///
/// The Kotlin code mixes two insert operations, and the output order depends
/// on both: `List.push` (`addFirst`) is used by most semantic-error sites
/// and `List.add` (`addLast`) by `ConstValueCalculator`. Both are preserved
/// here so diagnostic ordering matches the Kotlin compiler.
#[derive(Debug, Default)]
pub(crate) struct ErrorList {
    errors: Vec<Diagnostic>,
}

impl ErrorList {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// `LinkedList.push` — insert at the front (most semantic-error sites).
    pub(crate) fn push(&mut self, diagnostic: Diagnostic) {
        self.errors.insert(0, diagnostic);
    }

    /// `LinkedList.add` — append at the end (`ConstValueCalculator`).
    pub(crate) fn add(&mut self, diagnostic: Diagnostic) {
        self.errors.push(diagnostic);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }

    /// The diagnostic messages, in list order (test helper).
    #[cfg(test)]
    pub(crate) fn messages(&self) -> Vec<String> {
        self.errors.iter().map(|d| d.message.clone()).collect()
    }

    pub(crate) fn into_vec(self) -> Vec<Diagnostic> {
        self.errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_renders_row_col_message() {
        let diagnostic = Diagnostic::semantic("boom");
        assert_eq!(diagnostic.render(), "-1:-1:boom");
        let positioned = Diagnostic {
            row: 3,
            col: 7,
            message: "oops".to_owned(),
        };
        assert_eq!(positioned.render(), "3:7:oops");
    }

    #[test]
    fn error_list_mirrors_linked_list_insert_order() {
        let mut list = ErrorList::new();
        list.push(Diagnostic::semantic("first"));
        list.push(Diagnostic::semantic("second"));
        list.add(Diagnostic::semantic("appended"));
        let rendered: Vec<String> = list.into_vec().iter().map(|d| d.message.clone()).collect();
        // push = addFirst (LIFO at the front), add = append at the end.
        assert_eq!(rendered, ["second", "first", "appended"]);
    }
}
