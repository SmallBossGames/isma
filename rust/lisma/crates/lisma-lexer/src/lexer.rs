//! The LISMA scanner: a hand-written maximal-munch lexer mirroring `Lisma.g4`.
//!
//! Design notes (all verified empirically against the generated ANTLR lexer):
//!
//! * **Keywords beat identifiers.** A word is matched to its full
//!   `Letter (Letter|IDDigit)*` extent, then looked up in the keyword table; a hit
//!   yields the keyword token, a miss yields [`TokenKind::Identifier`]. This
//!   reproduces ANTLR ordering implicit-literal keywords before `Identifier` on
//!   equal-length matches, and keeps `varx`/`Data`/`startup` identifiers.
//! * **Numbers.** `DecimalLiteral` is `('0' | [1-9][0-9]*)`; `FloatingPointLiteral`
//!   has five alternatives including `[0-9]+` and the hex-float form. The longest
//!   match wins, ties go to `DecimalLiteral` (defined first). Consequences: bare
//!   `5`/`123` are `DecimalLiteral`, but leading-zero `0123`/`08` are
//!   `FloatingPointLiteral` (the `[0-9]+` alternative is longer than `0`); `0x1p3`
//!   is one hex float while `0x1F` splits into `DecimalLiteral("0")` +
//!   `Identifier("x1F")` (no hex exponent).
//! * **No plain shift tokens.** The grammar defines only `<<=`, `>>=`, `>>>=`, so
//!   `<<` lexes as `<` `<` and `<<<<=` as `<` `<<=`.
//! * **Trivia** (`WS`, `/* */`, `//`) is emitted and marked hidden; a line comment
//!   includes its trailing `\n`, an unterminated `/*` falls back to `/` `*`.
//! * **Error recovery.** A character no rule matches produces a diagnostic and is
//!   skipped one character at a time, exactly like ANTLR — the lexer never panics.

use crate::token::{LexError, LexOutput, Span, Token, TokenKind};

/// Lex `src` into a token stream (trivia included) plus diagnostics.
///
/// Never panics: unrecognized characters become [`LexError`]s and are skipped.
pub fn lex(src: &str) -> LexOutput {
    let chars: Vec<char> = src.chars().collect();
    let n = chars.len();

    // byte_of[j] = UTF-8 byte offset of char j; byte_of[n] = src.len().
    let mut byte_of = Vec::with_capacity(n + 1);
    let mut off = 0usize;
    for &c in &chars {
        byte_of.push(off);
        off += c.len_utf8();
    }
    byte_of.push(off);

    let mut out = LexOutput::default();
    let mut i = 0usize; // char index
    let mut line = 1u32; // 1-based
    let mut col = 0u32; // 0-based code-point column

    // Convenience: byte span + position for a token starting at char `i`.
    macro_rules! span_at {
        ($end:expr) => {
            Span {
                start: byte_of[i],
                end: byte_of[$end],
                line,
                col,
            }
        };
    }
    // Advance line/col across chars[from..to].
    macro_rules! consume {
        ($to:expr) => {{
            let to = $to;
            for &c in &chars[i..to] {
                if c == '\n' {
                    line += 1;
                    col = 0;
                } else {
                    col += 1;
                }
            }
            i = to;
        }};
    }

    while i < n {
        let c = chars[i];
        let at = |k: usize| chars.get(i + k).copied();

        // 1. Whitespace run.
        if is_ws(c) {
            let mut j = i;
            while j < n && is_ws(chars[j]) {
                j += 1;
            }
            out.tokens.push(Token {
                kind: TokenKind::Whitespace,
                span: span_at!(j),
            });
            consume!(j);
            continue;
        }

        // 2. Block comment '/*' ... '*/' (may span lines). Unterminated => fall
        //    through so '/' lexes as DIV (ANTLR backtracks the failed rule).
        if c == '/'
            && at(1) == Some('*')
            && let Some(end) = block_comment_end(&chars, i)
        {
            out.tokens.push(Token {
                kind: TokenKind::BlockComment,
                span: span_at!(end),
            });
            consume!(end);
            continue;
        }

        // 3. Line comment '//' ... ('\n' | EOF), including the trailing newline.
        if c == '/' && at(1) == Some('/') {
            let mut j = i + 2;
            while j < n && chars[j] != '\n' {
                j += 1;
            }
            let end = if j < n { j + 1 } else { n };
            out.tokens.push(Token {
                kind: TokenKind::LineComment,
                span: span_at!(end),
            });
            consume!(end);
            continue;
        }

        // 4. Numbers: digit or '.' start. Longest of Decimal/Floating wins; ties
        //    go to Decimal. A bare '.' that matches nothing falls through to DOT.
        if c.is_ascii_digit() || c == '.' {
            let dec_end = decimal_end(&chars, i);
            let fp_end = floating_point_end(&chars, i);
            let dec_len = dec_end - i;
            let fp_len = fp_end - i;

            if fp_len > dec_len {
                out.tokens.push(Token {
                    kind: TokenKind::FloatingPointLiteral,
                    span: span_at!(fp_end),
                });
                consume!(fp_end);
                continue;
            } else if dec_len > 0 {
                out.tokens.push(Token {
                    kind: TokenKind::DecimalLiteral,
                    span: span_at!(dec_end),
                });
                consume!(dec_end);
                continue;
            }
            // else: no number match (e.g. '.' before a non-digit) -> fall through.
        }

        // 5. Identifier / keyword: Letter then (Letter|IDDigit)*, then keyword table.
        if is_letter(c) {
            let mut j = i + 1;
            while j < n && (is_letter(chars[j]) || is_iddigit(chars[j])) {
                j += 1;
            }
            let word: String = chars[i..j].iter().collect();
            let kind = keyword(&word).unwrap_or(TokenKind::Identifier);
            out.tokens.push(Token {
                kind,
                span: span_at!(j),
            });
            consume!(j);
            continue;
        }

        // 6. QUOTE2 (U+FFFD) — the grammar's corrupted quote literal.
        if c == '\u{FFFD}' {
            out.tokens.push(Token {
                kind: TokenKind::Quote2,
                span: span_at!(i + 1),
            });
            consume!(i + 1);
            continue;
        }

        // 7. Operators / separators (maximal munch, encoded per leading char).
        if let Some((kind, end)) = operator(&chars, i) {
            out.tokens.push(Token {
                kind,
                span: span_at!(end),
            });
            consume!(end);
            continue;
        }

        // 8. Unrecognized character: diagnostic + skip one char (ANTLR recovery).
        out.errors.push(LexError {
            line,
            col,
            message: format!("token recognition error at: '{c}'"),
        });
        consume!(i + 1);
    }

    out
}

/// `true` for the whitespace characters of the `WS` rule.
#[inline]
fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\r' | '\t' | '\u{000C}' | '\n')
}

/// The `Letter` fragment of `Lisma.g4` (includes `$`, `_`, Latin-1 letters, and
/// the CJK/Cyrillic/Kana ranges — Cyrillic U+0400..U+04FF falls inside
/// U+0100..U+1FFF, so Russian identifiers lex).
#[inline]
fn is_letter(c: char) -> bool {
    c == '$'
        || c.is_ascii_uppercase()
        || c == '_'
        || c.is_ascii_lowercase()
        || ('\u{00C0}'..='\u{00D6}').contains(&c)
        || ('\u{00D8}'..='\u{00F6}').contains(&c)
        || ('\u{00F8}'..='\u{00FF}').contains(&c)
        || ('\u{0100}'..='\u{1FFF}').contains(&c)
        || ('\u{3040}'..='\u{318F}').contains(&c)
        || ('\u{3300}'..='\u{337F}').contains(&c)
        || ('\u{3400}'..='\u{3D2D}').contains(&c)
        || ('\u{4E00}'..='\u{9FFF}').contains(&c)
        || ('\u{F900}'..='\u{FAFF}').contains(&c)
}

/// The `IDDigit` fragment of `Lisma.g4` (ASCII plus the Unicode digit ranges).
#[inline]
fn is_iddigit(c: char) -> bool {
    c.is_ascii_digit()
        || ('\u{0660}'..='\u{0669}').contains(&c)
        || ('\u{06F0}'..='\u{06F9}').contains(&c)
        || ('\u{0966}'..='\u{096F}').contains(&c)
        || ('\u{09E6}'..='\u{09EF}').contains(&c)
        || ('\u{0A66}'..='\u{0A6F}').contains(&c)
        || ('\u{0AE6}'..='\u{0AEF}').contains(&c)
        || ('\u{0B66}'..='\u{0B6F}').contains(&c)
        || ('\u{0BE7}'..='\u{0BEF}').contains(&c)
        || ('\u{0C66}'..='\u{0C6F}').contains(&c)
        || ('\u{0CE6}'..='\u{0CEF}').contains(&c)
        || ('\u{0D66}'..='\u{0D6F}').contains(&c)
        || ('\u{0E50}'..='\u{0E59}').contains(&c)
        || ('\u{0ED0}'..='\u{0ED9}').contains(&c)
        || ('\u{1040}'..='\u{1049}').contains(&c)
}

/// Number of consecutive ASCII digits starting at `i`.
#[inline]
fn digit_run(chars: &[char], i: usize) -> usize {
    let mut j = i;
    while j < chars.len() && chars[j].is_ascii_digit() {
        j += 1;
    }
    j - i
}

#[inline]
fn is_hexdigit(c: char) -> bool {
    c.is_ascii_digit() || ('a'..='f').contains(&c) || ('A'..='F').contains(&c)
}

#[inline]
fn hexdigit_run(chars: &[char], i: usize) -> usize {
    let mut j = i;
    while j < chars.len() && is_hexdigit(chars[j]) {
        j += 1;
    }
    j - i
}

/// `Exponent` fragment: `[eE] [+-]? [0-9]+`. Returns the end index or `None`.
fn exponent_end(chars: &[char], i: usize) -> Option<usize> {
    let c = *chars.get(i)?;
    if c != 'e' && c != 'E' {
        return None;
    }
    let mut j = i + 1;
    if matches!(chars.get(j), Some('+') | Some('-')) {
        j += 1;
    }
    let d = digit_run(chars, j);
    if d == 0 {
        return None;
    }
    Some(j + d)
}

/// `HexExponent` fragment: `[pP] [+-]? [0-9]+`. Returns the end index or `None`.
fn hex_exponent_end(chars: &[char], i: usize) -> Option<usize> {
    let c = *chars.get(i)?;
    if c != 'p' && c != 'P' {
        return None;
    }
    let mut j = i + 1;
    if matches!(chars.get(j), Some('+') | Some('-')) {
        j += 1;
    }
    let d = digit_run(chars, j);
    if d == 0 {
        return None;
    }
    Some(j + d)
}

/// End index of the `DecimalLiteral` match at `i` (`('0' | [1-9][0-9]*)`), or `i`
/// if it does not match. Note a leading `0` matches only that single character.
fn decimal_end(chars: &[char], i: usize) -> usize {
    match chars.get(i) {
        Some('0') => i + 1,
        Some(c) if c.is_ascii_digit() => i + digit_run(chars, i),
        _ => i,
    }
}

/// End index of the longest `FloatingPointLiteral` match at `i`, or `i` if no
/// alternative matches. Takes the maximum over the grammar's five alternatives.
fn floating_point_end(chars: &[char], i: usize) -> usize {
    let mut best = i;

    // Alt 1: [0-9]+ '.' [0-9]* Exponent?
    let d = digit_run(chars, i);
    if d > 0 {
        let mut j = i + d;
        if chars.get(j) == Some(&'.') {
            j += 1;
            j += digit_run(chars, j);
            if let Some(e) = exponent_end(chars, j) {
                j = e;
            }
            best = best.max(j);
        }
    }

    // Alt 2: '.' [0-9]+ Exponent?
    if chars.get(i) == Some(&'.') {
        let mut j = i + 1;
        let d2 = digit_run(chars, j);
        if d2 > 0 {
            j += d2;
            if let Some(e) = exponent_end(chars, j) {
                j = e;
            }
            best = best.max(j);
        }
    }

    // Alt 3: [0-9]+ Exponent  (exponent required)
    if d > 0
        && let Some(e) = exponent_end(chars, i + d)
    {
        best = best.max(e);
    }

    // Alt 4: [0-9]+
    if d > 0 {
        best = best.max(i + d);
    }

    // Alt 5: '0' [xX] ( HexDigit+ ('.' HexDigit*)? HexExponent
    //                 | '.' HexDigit+ HexExponent )
    if chars.get(i) == Some(&'0') && matches!(chars.get(i + 1), Some('x') | Some('X')) {
        let k = i + 2;
        // Branch A: HexDigit+ ('.' HexDigit*)? HexExponent
        let hd = hexdigit_run(chars, k);
        if hd > 0 {
            let mut m = k + hd;
            if chars.get(m) == Some(&'.') {
                m += 1;
                m += hexdigit_run(chars, m);
            }
            if let Some(e) = hex_exponent_end(chars, m) {
                best = best.max(e);
            }
        }
        // Branch B: '.' HexDigit+ HexExponent
        if chars.get(k) == Some(&'.') {
            let mut m = k + 1;
            let hd2 = hexdigit_run(chars, m);
            if hd2 > 0 {
                m += hd2;
                if let Some(e) = hex_exponent_end(chars, m) {
                    best = best.max(e);
                }
            }
        }
    }

    best
}

/// End index (exclusive) just past the closing `*/` of the block comment that
/// starts at `i`, or `None` if it is unterminated.
fn block_comment_end(chars: &[char], i: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = i + 2;
    while j + 1 < n {
        if chars[j] == '*' && chars[j + 1] == '/' {
            return Some(j + 2);
        }
        j += 1;
    }
    None
}

/// Reserved-word lookup (the 45 word-shaped keywords; `'||'`, `'&&'`, `'!'` are
/// matched as symbols in [`operator`], not here). Case-sensitive.
fn keyword(word: &str) -> Option<TokenKind> {
    use TokenKind::*;
    Some(match word {
        "def" => Def,
        "var" => Var,
        "apx" => Apx,
        "step" => Step,
        "D" => D,
        "DD" => Dd,
        "dx" => Dx,
        "dy" => Dy,
        "dz" => Dz,
        "dx2" => Dx2,
        "dy2" => Dy2,
        "dz2" => Dz2,
        "dx3" => Dx3,
        "dy3" => Dy3,
        "dz3" => Dz3,
        "dx4" => Dx4,
        "dy4" => Dy4,
        "dz4" => Dz4,
        "edge" => Edge,
        "on" => On,
        "left" => Left,
        "right" => Right,
        "both" => Both,
        "ic" => Ic,
        "init" => Init,
        "der" => Der,
        "or" => Or,
        "OR" => OrUpper,
        "and" => And,
        "AND" => AndUpper,
        "not" => Not,
        "NOT" => NotUpper,
        "ls" => Ls,
        "start" => Start,
        "end" => End,
        "out" => Out,
        "const" => Const,
        "pde" => Pde,
        "for" => For,
        "state" => State,
        "from" => From,
        "if" => If,
        "else" => Else,
        "macro" => Macro,
        "set" => Set,
        _ => return None,
    })
}

/// Maximal-munch operator/separator match at `i`, encoded per leading character
/// (longest first within each branch). Returns `(kind, end_char_index)`.
fn operator(chars: &[char], i: usize) -> Option<(TokenKind, usize)> {
    use TokenKind::*;
    let c = *chars.get(i)?;
    let at = |k: usize| chars.get(i + k).copied();
    let r = |kind, len| (kind, i + len);
    Some(match c {
        '(' => r(LParen, 1),
        ')' => r(RParen, 1),
        '{' => r(LBrace, 1),
        '}' => r(RBrace, 1),
        '[' => r(LBrack, 1),
        ']' => r(RBrack, 1),
        ';' => r(Semi, 1),
        ',' => r(Comma, 1),
        '.' => r(Dot, 1),
        '\'' => r(Quote1, 1),
        '~' => r(Tilde, 1),
        '?' => r(Question, 1),
        ':' => r(Colon, 1),
        '=' => {
            if at(1) == Some('=') {
                r(Equal, 2)
            } else {
                r(Assign, 1)
            }
        }
        '!' => {
            if at(1) == Some('=') {
                r(NotEqual, 2)
            } else {
                r(NotSymbol, 1)
            }
        }
        '>' => {
            if at(1) == Some('>') && at(2) == Some('>') && at(3) == Some('=') {
                r(URShiftAssign, 4)
            } else if at(1) == Some('>') && at(2) == Some('=') {
                r(RShiftAssign, 3)
            } else if at(1) == Some('=') {
                r(Ge, 2)
            } else {
                r(Gt, 1)
            }
        }
        '<' => {
            if at(1) == Some('<') && at(2) == Some('=') {
                r(LShiftAssign, 3)
            } else if at(1) == Some('=') {
                r(Le, 2)
            } else {
                r(Lt, 1)
            }
        }
        '+' => {
            if at(1) == Some('+') {
                r(Inc, 2)
            } else if at(1) == Some('=') {
                r(AddAssign, 2)
            } else {
                r(Add, 1)
            }
        }
        '-' => {
            if at(1) == Some('-') {
                r(Dec, 2)
            } else if at(1) == Some('=') {
                r(SubAssign, 2)
            } else {
                r(Sub, 1)
            }
        }
        '*' => {
            if at(1) == Some('=') {
                r(MulAssign, 2)
            } else {
                r(Mul, 1)
            }
        }
        '/' => {
            if at(1) == Some('=') {
                r(DivAssign, 2)
            } else {
                r(Div, 1)
            }
        }
        '&' => {
            if at(1) == Some('=') {
                r(AndAssign, 2)
            } else if at(1) == Some('&') {
                r(AndSymbol, 2)
            } else {
                r(BitAnd, 1)
            }
        }
        '|' => {
            if at(1) == Some('=') {
                r(OrAssign, 2)
            } else if at(1) == Some('|') {
                r(OrSymbol, 2)
            } else {
                r(BitOr, 1)
            }
        }
        '^' => {
            if at(1) == Some('=') {
                r(XorAssign, 2)
            } else {
                r(Caret, 1)
            }
        }
        '%' => {
            if at(1) == Some('=') {
                r(ModAssign, 2)
            } else {
                r(Mod, 1)
            }
        }
        _ => return None,
    })
}
