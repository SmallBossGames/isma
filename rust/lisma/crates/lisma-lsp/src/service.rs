//! LISMA language features exposed over LSP: full-document semantic tokens
//! computed with the shared `lisma-lexer`. Ports the Kotlin
//! `LismaLanguageService` (which ran the ANTLR `LismaLexer`).

use lisma_lexer::{TokenKind, lex};

use crate::tokens::{LismaTokenType, SemanticTokenData};

/// Maps lexer token kinds to LSP semantic token types; everything else is
/// filtered out (the Kotlin `typeFor` mapping).
fn token_type(kind: TokenKind) -> Option<LismaTokenType> {
    use TokenKind::*;
    match kind {
        Const | For | State | From | If | Else | Macro | Set => Some(LismaTokenType::Keyword),
        BlockComment | LineComment => Some(LismaTokenType::Comment),
        FloatingPointLiteral | DecimalLiteral => Some(LismaTokenType::Number),
        _ => None,
    }
}

/// Semantic tokens for `text`: keyword/comment/number tokens split at line
/// boundaries, in absolute (line, startChar, length, type) coordinates.
///
/// Positions are UTF-16 code units to match the Kotlin server exactly (its
/// `String` offsets are UTF-16); for ASCII — the whole LISMA corpus — that is
/// identical to code-point columns.
pub fn semantic_tokens(text: &str) -> Vec<SemanticTokenData> {
    let output = lex(text);
    let src = text.as_bytes();

    // Byte offsets of line starts (Kotlin's `lineStartOffsets`: 0 plus the
    // offset after every '\n').
    let mut line_starts: Vec<usize> = vec![0];
    line_starts.extend(
        src.iter()
            .enumerate()
            .filter(|(_, b)| **b == b'\n')
            .map(|(i, _)| i + 1),
    );

    let mut result = Vec::new();
    for token in &output.tokens {
        let Some(kind) = token_type(token.kind) else {
            continue;
        };
        let start = token.span.start;
        let end = token.span.end;
        let mut position = start;
        while position < end {
            let line = line_of(position, &line_starts);
            let line_start = line_starts[line];
            let line_end = line_starts.get(line + 1).copied().unwrap_or(src.len());
            let segment_start = utf16_len(&text[line_start..position]);
            let segment_end = utf16_len(&text[line_start..end.min(line_end)]);
            result.push(SemanticTokenData {
                line: line as i64,
                start_char: segment_start as i64,
                length: (segment_end - segment_start) as i64,
                token_type: kind,
            });
            position = line_end;
        }
    }
    result
}

/// UTF-16 code units in `s`.
fn utf16_len(s: &str) -> usize {
    s.chars().map(|c| c.len_utf16()).sum()
}

/// Index of the line containing byte offset `offset` (binary search over
/// line starts; Kotlin's `lineOf`).
fn line_of(offset: usize, line_starts: &[usize]) -> usize {
    let mut low = 0;
    let mut high = line_starts.len() - 1;
    while low < high {
        let mid = (low + high + 1).div_ceil(2);
        if line_starts[mid] <= offset {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    low
}

#[cfg(test)]
mod tests {
    use super::*;
    use LismaTokenType::*;

    fn token(line: i64, start: i64, length: i64, kind: LismaTokenType) -> SemanticTokenData {
        SemanticTokenData {
            line,
            start_char: start,
            length,
            token_type: kind,
        }
    }

    // -- Ported: LismaLanguageServiceTest (7 tests) -------------------------

    #[test]
    fn empty_source_yields_no_tokens() {
        assert!(semantic_tokens("").is_empty());
    }

    #[test]
    fn keyword_and_number_are_tokenized_with_offsets() {
        let tokens = semantic_tokens("const a = 1;");

        assert_eq!(
            tokens,
            vec![token(0, 0, 5, Keyword), token(0, 10, 1, Number)]
        );
    }

    #[test]
    fn all_eight_keywords_are_recognized() {
        let source = "const state for if else from macro set";
        let tokens = semantic_tokens(source);

        assert_eq!(tokens.iter().filter(|t| t.token_type == Keyword).count(), 8);
    }

    #[test]
    fn identifiers_and_operators_are_not_tokenized() {
        let tokens = semantic_tokens("x' = -a * x;");

        assert!(tokens.is_empty());
    }

    #[test]
    fn block_comment_is_split_per_line() {
        let tokens = semantic_tokens("a = 1;\n/* first\nsecond */\nb = 2;");
        let comments: Vec<SemanticTokenData> = tokens
            .iter()
            .filter(|t| t.token_type == Comment)
            .copied()
            .collect();
        assert_eq!(
            comments,
            vec![token(1, 0, 9, Comment), token(2, 0, 9, Comment)]
        );
    }

    #[test]
    fn line_comment_spans_to_end_of_line() {
        let tokens = semantic_tokens("x = 1; // note");

        assert_eq!(
            tokens,
            vec![token(0, 4, 1, Number), token(0, 7, 7, Comment)]
        );
    }

    #[test]
    fn floating_point_and_decimal_literals_are_numbers() {
        let tokens = semantic_tokens("a = 1.5; b = .25; c = 42;");

        assert_eq!(
            tokens,
            vec![
                token(0, 4, 3, Number),
                token(0, 13, 3, Number),
                token(0, 22, 2, Number),
            ]
        );
    }
}
