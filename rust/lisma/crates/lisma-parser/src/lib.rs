//! LISMA AST and parser.
//!
//! Turns a `lisma-lexer` token stream into a typed AST covering every statement
//! kind. Pure: tokens in, AST or positioned errors out — no HSM or codegen
//! knowledge.
//!
//! # Entry points
//!
//! * [`parse`] lexes a source string and parses it, converting lexer
//!   diagnostics ([`lisma_lexer::LexError`]) into [`ParseError`]s.
//! * [`parse_tokens`] parses an already-lexed token stream (trivia is skipped
//!   automatically); `src` is required to recover identifier / literal text from
//!   token spans.
//!
//! # Errors
//!
//! Parsing is fail-fast: the first syntax error aborts the parse. Errors are
//! returned as a `Vec<ParseError>` (lex diagnostics first, then the syntax
//! error) so callers always get a list. Each error carries a 1-based `row` and
//! a 0-based code-point `col`, matching the Kotlin `lisma-compiler-cli`'s
//! `row:col:message` output.
//!
//! # Grammar coverage
//!
//! The ANTLR grammar in `lisma-compiler/lisma-translator-hsm/.../Lisma.g4` is
//! authoritative; every parser production maps to a parser method or AST type.
//! See the crate `README.md` for the full rule → code checklist.

mod ast;
mod error;
mod parser;

pub use ast::*;
pub use error::ParseError;

use lisma_lexer::{LexOutput, Token, lex};
use parser::Parser;

/// Lex `src` and parse it into an [`Ast`].
///
/// Lexer diagnostics (unrecognized characters) are converted to [`ParseError`]s
/// and reported alongside any syntax error. Returns `Ok(ast)` only when the
/// whole source parsed with no errors at all.
pub fn parse(src: &str) -> Result<Ast, Vec<ParseError>> {
    let LexOutput { tokens, errors } = lex(src);
    let mut errors: Vec<ParseError> = errors.into_iter().map(ParseError::from).collect();
    match parse_tokens_impl(&tokens, src) {
        Ok(ast) if errors.is_empty() => Ok(ast),
        // Lexer diagnostics were emitted even though the (post-skip) token
        // stream parsed: the source still contained an invalid character, so
        // the parse is not clean. Surface the diagnostics rather than drop them.
        Ok(_) => Err(errors),
        Err(err) => {
            errors.push(err);
            Err(errors)
        }
    }
}

/// Parse an already-lexed token stream. Trivia tokens (whitespace / comments)
/// are skipped. `src` is used to recover identifier and literal text from token
/// spans.
///
/// This entry point has no access to lexer diagnostics (the caller already
/// lexed); use [`parse`] to lex and parse in one step with diagnostics wired in.
pub fn parse_tokens(tokens: &[Token], src: &str) -> Result<Ast, Vec<ParseError>> {
    match parse_tokens_impl(tokens, src) {
        Ok(ast) => Ok(ast),
        Err(err) => Err(vec![err]),
    }
}

/// Shared implementation: filter trivia and run the recursive-descent parser.
fn parse_tokens_impl(tokens: &[Token], src: &str) -> Result<Ast, ParseError> {
    let filtered: Vec<Token> = tokens
        .iter()
        .copied()
        .filter(|t| !t.kind.is_trivia())
        .collect();
    let mut parser = Parser::new(filtered, src);
    parser.parse_lisma()
}
