# lisma-lexer

Hand-written maximal-munch tokenizer for LISMA, shared by the compiler front end
(`lisma-parser`) and the language server (`lisma-lsp`). It is a faithful port of
the lexer section of `Lisma.g4`, reproducing the generated ANTLR `LismaLexer`
token-for-token — including its quirks.

`lex(src) -> LexOutput` returns the token stream (trivia included, each token
carrying a byte span + line/column) plus a diagnostic for every character no rule
matched. It never panics on malformed input: unrecognized characters are
reported and skipped one at a time, exactly like ANTLR's default error recovery.

## Parity

`cargo test -p lisma-lexer` runs:

* unit tests for the individual quirks below, and
* `tests/differential.rs`, which asserts the token stream equals the ANTLR
  lexer's over the whole `e2e-tests/models/*.lisma` corpus.

The differential goldens in `tests/golden/*.tokens` are frozen ANTLR output
(one token per line: `type<TAB>line<TAB>col<TAB>escaped-text`). Regenerate them
from the generated `LismaLexer` if the grammar or corpus changes; until then they
are the parity reference. `TokenKind::antlr_type` maps each kind to its exact
ANTLR token type (1..=96) so the two streams can be compared unambiguously.

## Replicated quirks

* **Keywords beat identifiers.** A word is matched to its full
  `Letter (Letter|IDDigit)*` extent, then looked up in a case-sensitive keyword
  table. `var`/`start`/`set`/… are keywords; `varx`/`Data`/`startup`/`Or` are
  identifiers. Cyrillic is a `Letter` (U+0400..U+04FF ⊂ U+0100..U+1FFF), so
  Russian identifiers lex.
* **Numbers.** `DecimalLiteral` is `('0' | [1-9][0-9]*)`; `FloatingPointLiteral`
  has five alternatives including `[0-9]+` and the hex-float form. Longest match
  wins, ties go to `DecimalLiteral` (defined first). So `5`/`123`/`0` are
  `DecimalLiteral`, but leading-zero `0123`/`08` are `FloatingPointLiteral`;
  `0x1p3` is one hex float while `0x1F` splits into `DecimalLiteral("0")` +
  `Identifier("x1F")` (no hex exponent).
* **No plain shift tokens.** Only `<<=`, `>>=`, `>>>=` exist, so `<<` lexes as
  `<` `<` and `<<<=` as `<` `<<=`.
* **Trivia.** `WS`, `/* */`, `//` are emitted and marked hidden; a line comment
  includes its trailing `\n`; an unterminated `/*` falls back to `/` `*`.

## QUOTE2 (U+FFFD) — kept

The grammar's `QUOTE2 : ''` literal is a corrupted character: the source file
holds U+FFFD (REPLACEMENT CHARACTER), and the generated lexer emits a `QUOTE2`
token (ANTLR type 65) for it. We **keep** it as `TokenKind::Quote2` for parity —
dropping it would break token-stream equality on any input containing U+FFFD.
It is almost certainly a bug in the grammar (a mangled quote), but fixing the
grammar is out of scope for a parity-preserving port; if `Lisma.g4` is ever
corrected, revisit this token.

## Dead tokens — kept for parity

These grammar tokens are never referenced by any parser rule: `TILDE` (`~`),
`QUESTION` (`?`), `INC` (`++`), `DEC` (`--`), `BITAND` (`&`), `BITOR` (`|`),
`CARET` (`^`), every `*_ASSIGN` compound-assignment operator, and `DOT` (`.`).
They are **kept** (`TokenKind::Tilde`, `Question`, `Inc`, `Dec`, `BitAnd`,
`BitOr`, `Caret`, `*Assign`, `Dot`) because the ANTLR lexer still emits them when
it sees the corresponding characters, so the differential test compares them.
The parser (task 03) simply never matches these kinds. They are marked
`parser-dead` in the `TokenKind` doc comments.