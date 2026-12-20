//! Semantic token model, legend, and the LSP "relative" wire format. Ports
//! the Kotlin `lsp/SemanticTokens.kt`.

/// Semantic token types advertised in the LSP legend.
///
/// Legend order: the discriminant is the wire `tokenType` value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum LismaTokenType {
    Keyword = 0,
    Comment = 1,
    Number = 2,
}

/// Legend order: index in this list is the wire `tokenType` value — derived
/// from the enum's [`LismaTokenType::legend_name`], mirroring the Kotlin
/// `LSP_TOKEN_LEGEND = LismaTokenType.entries.map { it.legendName }`.
pub const LSP_TOKEN_LEGEND: [&str; 3] = [
    LismaTokenType::Keyword.legend_name(),
    LismaTokenType::Comment.legend_name(),
    LismaTokenType::Number.legend_name(),
];

impl LismaTokenType {
    /// Legend name of the type — the single source of [`LSP_TOKEN_LEGEND`],
    /// mirroring the Kotlin enum's `legendName` property.
    pub const fn legend_name(self) -> &'static str {
        match self {
            Self::Keyword => "keyword",
            Self::Comment => "comment",
            Self::Number => "number",
        }
    }

    pub const fn index(self) -> i64 {
        self as i64
    }
}

/// A semantic token in absolute document coordinates (0-based line and
/// character; character counts UTF-16 code units, matching the Kotlin
/// server's `String` offsets).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticTokenData {
    pub line: i64,
    pub start_char: i64,
    pub length: i64,
    pub token_type: LismaTokenType,
}

/// LSP "relative" token format: 5 integers per token
/// `[deltaLine, deltaStart, length, tokenType, tokenModifiers]`.
///
/// `deltaLine` is cumulative (line += deltaLine); `deltaStart` is relative to
/// the previous token's start when on the same line, absolute otherwise.
/// See LSP 3.16 spec, "Integer Encoding for Tokens".
pub fn encode(tokens: &[SemanticTokenData]) -> Vec<i64> {
    // Stable sort by (line, startChar), mirroring Kotlin's `sortedWith`.
    let mut sorted = tokens.to_vec();
    sorted.sort_by_key(|t| (t.line, t.start_char));

    let mut data = Vec::with_capacity(sorted.len() * 5);
    let mut prev_line = 0i64;
    let mut prev_start = 0i64;
    for token in &sorted {
        let delta_line = token.line - prev_line;
        let delta_start = if delta_line == 0 {
            token.start_char - prev_start
        } else {
            token.start_char
        };
        data.push(delta_line);
        data.push(delta_start);
        data.push(token.length);
        data.push(token.token_type.index());
        data.push(0);
        prev_line = token.line;
        prev_start = token.start_char;
    }
    data
}

/// Reference decoder result type. Kept for parity with the Kotlin
/// `DecodedSemanticToken`, the reference for UI client implementations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub struct DecodedSemanticToken {
    pub line: i64,
    pub start_char: i64,
    pub length: i64,
    pub type_index: i64,
}

/// Reference decoder for [`encode`]; UI clients implement the same logic.
/// Kept for parity with the Kotlin `SemanticTokensDecoder` (used by tests).
#[allow(dead_code)]
pub fn decode(data: &[i64]) -> Vec<DecodedSemanticToken> {
    let mut result = Vec::with_capacity(data.len() / 5);
    let mut line = 0i64;
    let mut start = 0i64;
    let mut i = 0;
    while i + 4 < data.len() {
        let delta_line = data[i];
        let delta_start = data[i + 1];
        let length = data[i + 2];
        let token_type = data[i + 3];
        if delta_line == 0 {
            start += delta_start;
        } else {
            line += delta_line;
            start = delta_start;
        }
        result.push(DecodedSemanticToken {
            line,
            start_char: start,
            length,
            type_index: token_type,
        });
        i += 5;
    }
    result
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

    // -- Ported: SemanticTokensCodecTest (4 tests) --------------------------

    #[test]
    fn spec_example_encodes_to_spec_array() {
        // Example from the LSP 3.16 spec, "Integer Encoding for Tokens".
        let tokens = vec![
            token(2, 5, 3, Keyword),
            token(2, 10, 4, Comment),
            token(5, 2, 7, Number),
        ];

        let data = encode(&tokens);

        assert_eq!(data, vec![2, 5, 3, 0, 0, 0, 5, 4, 1, 0, 3, 2, 7, 2, 0]);
    }

    #[test]
    fn decode_round_trips_absolute_coordinates() {
        let tokens = vec![
            token(0, 0, 5, Keyword),
            token(0, 8, 3, Number),
            token(3, 4, 8, Comment),
            token(4, 7, 10, Comment),
            token(6, 0, 15, Comment),
        ];

        let decoded = decode(&encode(&tokens));

        let expected: Vec<DecodedSemanticToken> = tokens
            .iter()
            .map(|t| DecodedSemanticToken {
                line: t.line,
                start_char: t.start_char,
                length: t.length,
                type_index: t.token_type.index(),
            })
            .collect();
        assert_eq!(expected, decoded);
    }

    #[test]
    fn empty_input_encodes_to_empty_array() {
        assert!(encode(&[]).is_empty());
        assert!(decode(&[]).is_empty());
    }

    #[test]
    fn unsorted_input_is_sorted_before_encoding() {
        let tokens = vec![token(1, 0, 2, Number), token(0, 4, 3, Keyword)];

        let data = encode(&tokens);

        assert_eq!(data, vec![0, 4, 3, 0, 0, 1, 0, 2, 2, 0]);
    }
}
