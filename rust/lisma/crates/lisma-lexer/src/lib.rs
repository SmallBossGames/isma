//! LISMA tokenizer.
//!
//! The single shared foundation: the compiler's parser and the language
//! server's semantic-token producer both consume this crate. Ports the 62
//! lexer rules of `Lisma.g4`, including its quirks (keyword tie-breaking,
//! hex-literal behavior, block/line comment spans).
//!
//! [`lex`] is a hand-written maximal-munch scanner that reproduces the generated
//! ANTLR `LismaLexer` token-for-token (see [`TokenKind::antlr_type`] for the
//! 1:1 token-type mapping the differential test relies on). It never panics on
//! malformed input: unrecognized characters become [`LexError`]s and are skipped.
//!
//! # Dead tokens
//!
//! A handful of grammar tokens are never referenced by any parser rule —
//! [`TokenKind::Tilde`], [`TokenKind::Question`], [`TokenKind::Inc`],
//! [`TokenKind::Dec`], [`TokenKind::BitAnd`], [`TokenKind::BitOr`],
//! [`TokenKind::Caret`], every `*_Assign` operator, and [`TokenKind::Dot`]. They
//! are **kept for parity**: the ANTLR lexer still emits them when it sees the
//! corresponding characters, so dropping them here would break token-stream
//! equality on inputs that contain them (and the differential test compares the
//! full stream). The parser (task 03) simply never matches these kinds.

mod lexer;
mod token;

pub use lexer::lex;
pub use token::{LexError, LexOutput, Span, Token, TokenKind};

#[cfg(test)]
mod tests {
    use super::*;

    /// Lex and return `(kind, text)` pairs, skipping trivia unless `all` is true.
    fn kinds(src: &str) -> Vec<(TokenKind, String)> {
        let out = lex(src);
        assert!(out.errors.is_empty(), "unexpected errors: {:?}", out.errors);
        out.tokens
            .iter()
            .map(|t| (t.kind, t.text(src).to_string()))
            .collect()
    }

    /// Lex and return just the kinds, skipping trivia.
    fn default_kinds(src: &str) -> Vec<TokenKind> {
        kinds(src)
            .into_iter()
            .filter(|(k, _)| !k.is_trivia())
            .map(|(k, _)| k)
            .collect()
    }

    #[test]
    fn empty_input() {
        let out = lex("");
        assert!(out.tokens.is_empty());
        assert!(out.errors.is_empty());
    }

    #[test]
    fn keywords_beat_identifiers() {
        assert_eq!(default_kinds("var"), vec![TokenKind::Var]);
        assert_eq!(
            default_kinds("start end out set from const pde state if else for macro"),
            vec![
                TokenKind::Start,
                TokenKind::End,
                TokenKind::Out,
                TokenKind::Set,
                TokenKind::From,
                TokenKind::Const,
                TokenKind::Pde,
                TokenKind::State,
                TokenKind::If,
                TokenKind::Else,
                TokenKind::For,
                TokenKind::Macro,
            ]
        );
        // Derivative + logic keywords.
        assert_eq!(
            default_kinds("D DD dx dx2 dy dz and OR not"),
            vec![
                TokenKind::D,
                TokenKind::Dd,
                TokenKind::Dx,
                TokenKind::Dx2,
                TokenKind::Dy,
                TokenKind::Dz,
                TokenKind::And,
                TokenKind::OrUpper,
                TokenKind::Not,
            ]
        );
        // Non-keywords stay identifiers.
        assert_eq!(
            default_kinds("varx Data d x startup"),
            vec![
                TokenKind::Identifier,
                TokenKind::Identifier,
                TokenKind::Identifier,
                TokenKind::Identifier,
                TokenKind::Identifier,
            ]
        );
        // Mixed-case 'Or' is not a keyword.
        assert_eq!(default_kinds("Or"), vec![TokenKind::Identifier]);
    }

    #[test]
    fn numbers() {
        // Bare integers -> DecimalLiteral (tie with FP alt-4, Decimal defined first).
        assert_eq!(default_kinds("5"), vec![TokenKind::DecimalLiteral]);
        assert_eq!(default_kinds("123"), vec![TokenKind::DecimalLiteral]);
        assert_eq!(default_kinds("0"), vec![TokenKind::DecimalLiteral]);
        // Leading-zero integers -> FloatingPointLiteral (FP [0-9]+ is longer).
        assert_eq!(default_kinds("0123"), vec![TokenKind::FloatingPointLiteral]);
        assert_eq!(default_kinds("08"), vec![TokenKind::FloatingPointLiteral]);
        assert_eq!(default_kinds("00"), vec![TokenKind::FloatingPointLiteral]);
        // Dotted / exponent forms -> FloatingPointLiteral.
        assert_eq!(
            default_kinds("1.5 .5 5. 1e3 1E-3"),
            vec![
                TokenKind::FloatingPointLiteral,
                TokenKind::FloatingPointLiteral,
                TokenKind::FloatingPointLiteral,
                TokenKind::FloatingPointLiteral,
                TokenKind::FloatingPointLiteral,
            ]
        );
        // Hex float with exponent -> one token.
        assert_eq!(
            default_kinds("0x1p3"),
            vec![TokenKind::FloatingPointLiteral]
        );
        assert_eq!(
            default_kinds("0X1P3"),
            vec![TokenKind::FloatingPointLiteral]
        );
        // Hex without exponent splits: DecimalLiteral('0') + Identifier('x1F').
        assert_eq!(
            default_kinds("0x1F"),
            vec![TokenKind::DecimalLiteral, TokenKind::Identifier]
        );
        assert_eq!(kinds("0x1F")[1].1, "x1F");
        // '1e' (no exponent digits) splits.
        assert_eq!(
            default_kinds("1e"),
            vec![TokenKind::DecimalLiteral, TokenKind::Identifier]
        );
    }

    #[test]
    fn operators_and_separators() {
        assert_eq!(
            default_kinds("&& || ! == <= >= != ++ -- . ( ) ; ,"),
            vec![
                TokenKind::AndSymbol,
                TokenKind::OrSymbol,
                TokenKind::NotSymbol,
                TokenKind::Equal,
                TokenKind::Le,
                TokenKind::Ge,
                TokenKind::NotEqual,
                TokenKind::Inc,
                TokenKind::Dec,
                TokenKind::Dot,
                TokenKind::LParen,
                TokenKind::RParen,
                TokenKind::Semi,
                TokenKind::Comma,
            ]
        );
        // No plain shift tokens: '<<' is '<' '<'; '<<<=' is '<' '<<='.
        assert_eq!(default_kinds("<<"), vec![TokenKind::Lt, TokenKind::Lt]);
        assert_eq!(
            default_kinds("<<<="),
            vec![TokenKind::Lt, TokenKind::LShiftAssign]
        );
        assert_eq!(default_kinds(">>>= "), vec![TokenKind::URShiftAssign]);
        assert_eq!(default_kinds(">>= "), vec![TokenKind::RShiftAssign]);
        // Compound assigns.
        assert_eq!(
            default_kinds("+= -= *= /= &= |= ^= %= <<= >>="),
            vec![
                TokenKind::AddAssign,
                TokenKind::SubAssign,
                TokenKind::MulAssign,
                TokenKind::DivAssign,
                TokenKind::AndAssign,
                TokenKind::OrAssign,
                TokenKind::XorAssign,
                TokenKind::ModAssign,
                TokenKind::LShiftAssign,
                TokenKind::RShiftAssign,
            ]
        );
    }

    #[test]
    fn comments() {
        // Line comment includes its trailing newline.
        let out = lex("// lc\nx");
        let lc = out
            .tokens
            .iter()
            .find(|t| t.kind == TokenKind::LineComment)
            .unwrap();
        assert_eq!(lc.text("// lc\nx"), "// lc\n");
        // Line comment at EOF without newline.
        let out = lex("// eof");
        assert_eq!(out.tokens[0].text("// eof"), "// eof");

        // Block comment (single line).
        let out = lex("/* bc */ x");
        let bc = out
            .tokens
            .iter()
            .find(|t| t.kind == TokenKind::BlockComment)
            .unwrap();
        assert_eq!(bc.text("/* bc */ x"), "/* bc */");

        // Block comment spanning lines.
        let src = "/* a\nb */ y";
        let out = lex(src);
        let bc = out
            .tokens
            .iter()
            .find(|t| t.kind == TokenKind::BlockComment)
            .unwrap();
        assert_eq!(bc.text(src), "/* a\nb */");
        assert_eq!(bc.span.line, 1);

        // Unterminated block comment falls back to '/' '*' ...
        assert_eq!(
            default_kinds("/* oops"),
            vec![TokenKind::Div, TokenKind::Mul, TokenKind::Identifier,]
        );
    }

    #[test]
    fn trivia_is_emitted_and_marked_hidden() {
        let out = lex("a b");
        // WS between the identifiers is present and marked trivia.
        assert!(
            out.tokens
                .iter()
                .any(|t| t.kind == TokenKind::Whitespace && t.is_trivia())
        );
        let non_trivia: Vec<_> = out.tokens.iter().filter(|t| !t.is_trivia()).collect();
        assert_eq!(non_trivia.len(), 2);
        assert_eq!(non_trivia[0].kind, TokenKind::Identifier);
        assert_eq!(non_trivia[1].kind, TokenKind::Identifier);
    }

    #[test]
    fn quote2_and_quote1() {
        assert_eq!(default_kinds("\u{FFFD}"), vec![TokenKind::Quote2]);
        assert_eq!(default_kinds("'"), vec![TokenKind::Quote1]);
    }

    #[test]
    fn cyrillic_identifiers() {
        assert_eq!(default_kinds("привет"), vec![TokenKind::Identifier]);
        assert_eq!(kinds("привет")[0].1, "привет");
    }

    #[test]
    fn invalid_char_is_diagnostic_and_skipped() {
        let out = lex("@");
        assert_eq!(out.errors.len(), 1);
        assert!(out.errors[0].message.contains('@'));
        assert!(out.tokens.is_empty());

        // Two bad chars -> two diagnostics, skipped one at a time.
        let out = lex("\"\"");
        assert_eq!(out.errors.len(), 2);

        // Bad char between valid tokens does not derail lexing.
        let out = lex("a @ b");
        assert_eq!(out.errors.len(), 1);
        let ids: Vec<_> = out
            .tokens
            .iter()
            .filter(|t| t.kind == TokenKind::Identifier)
            .collect();
        assert_eq!(ids.len(), 2);
    }

    #[test]
    fn never_panics_on_arbitrary_bytes() {
        // A grab-bag of odd inputs must lex without panicking.
        for src in [
            "(",
            "/*",
            "//",
            "'",
            "\u{FFFD}\u{FFFD}",
            "0x",
            "1e",
            ".",
            "..",
            "&&&",
            ">>>>",
            "var\u{FFFD}x",
            "\u{0}",
            "\u{0B}",
            "😀",
        ] {
            let _ = lex(src);
        }
    }

    #[test]
    fn positions_line_and_col() {
        // Second line, after a newline.
        let out = lex("a\nb");
        let b = out.tokens.iter().find(|t| t.text("a\nb") == "b").unwrap();
        assert_eq!(b.span.line, 2);
        assert_eq!(b.span.col, 0);

        // Column advances in code points; Cyrillic counts as 1 col per char.
        let out = lex("привет = 5");
        let eq = out
            .tokens
            .iter()
            .find(|t| t.kind == TokenKind::Assign)
            .unwrap();
        assert_eq!(eq.span.col, 7); // 6 Cyrillic chars + 1 space
        assert_eq!(eq.span.line, 1);
    }

    #[test]
    fn byte_span_slices_text() {
        let src = "var x = 5;";
        let out = lex(src);
        for t in &out.tokens {
            // Slicing by byte span must reproduce the source substring.
            let sliced = &src[t.span.start..t.span.end];
            assert_eq!(sliced, t.text(src));
        }
    }

    #[test]
    fn antlr_type_is_stable_for_key_tokens() {
        assert_eq!(TokenKind::Var.antlr_type(), 2);
        assert_eq!(TokenKind::Start.antlr_type(), 37);
        assert_eq!(TokenKind::Set.antlr_type(), 48);
        assert_eq!(TokenKind::DecimalLiteral.antlr_type(), 49);
        assert_eq!(TokenKind::Identifier.antlr_type(), 51);
        assert_eq!(TokenKind::Whitespace.antlr_type(), 52);
        assert_eq!(TokenKind::Quote2.antlr_type(), 65);
        assert_eq!(TokenKind::URShiftAssign.antlr_type(), 96);
    }
}
