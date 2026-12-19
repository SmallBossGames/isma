//! Token kinds, spans, and diagnostics for the LISMA lexer.
//!
//! The variant set mirrors the ANTLR `Lisma.g4` lexer 1:1 (token types 1..=96;
//! type 0 is an ANTLR placeholder and has no counterpart). [`TokenKind::antlr_type`]
//! returns the exact ANTLR token type so a differential test can compare token
//! streams produced by this lexer and the generated `LismaLexer`.

/// A source range: byte offsets plus a 1-based line / 0-based code-point column.
///
/// `start`/`end` are UTF-8 byte offsets (`end` exclusive) so a [`Token`]'s text can
/// be sliced out of the source without copying. `line`/`col` are recorded for
/// diagnostics and LSP positions; `col` counts code points (matching ANTLR's
/// `charPositionInLine`), from which UTF-16 columns are derived by the LSP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub line: u32,
    pub col: u32,
}

/// A lexical token: its [`TokenKind`] and source [`Span`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

impl Token {
    /// The token's source text, sliced from `src` using the byte span.
    #[inline]
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.span.start..self.span.end]
    }

    /// `true` for trivia (whitespace / comments) that the parser skips but the LSP
    /// highlights. Mirrors ANTLR's `channel(HIDDEN)`.
    #[inline]
    pub fn is_trivia(&self) -> bool {
        self.kind.is_trivia()
    }
}

/// A lexer diagnostic for a character no rule matched. The lexer skips the
/// offending character and continues, exactly like ANTLR's default error
/// recovery, so it never panics on malformed input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    pub line: u32,
    pub col: u32,
    pub message: String,
}

/// The result of lexing a source: the token stream (trivia included) plus any
/// unrecognized-character diagnostics.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LexOutput {
    pub tokens: Vec<Token>,
    pub errors: Vec<LexError>,
}

/// Every LISMA token kind, mirroring `Lisma.g4`'s lexer rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TokenKind {
    // -- Implicit-literal keywords (ANTLR T__0..T__38, types 1..=39) ----------
    /// `'def'`
    Def,
    /// `'var'`
    Var,
    /// `'apx'`
    Apx,
    /// `'step'`
    Step,
    /// `'D'`
    D,
    /// `'DD'`
    Dd,
    /// `'dx'`
    Dx,
    /// `'dy'`
    Dy,
    /// `'dz'`
    Dz,
    /// `'dx2'`
    Dx2,
    /// `'dy2'`
    Dy2,
    /// `'dz2'`
    Dz2,
    /// `'dx3'`
    Dx3,
    /// `'dy3'`
    Dy3,
    /// `'dz3'`
    Dz3,
    /// `'dx4'`
    Dx4,
    /// `'dy4'`
    Dy4,
    /// `'dz4'`
    Dz4,
    /// `'edge'`
    Edge,
    /// `'on'`
    On,
    /// `'left'`
    Left,
    /// `'right'`
    Right,
    /// `'both'`
    Both,
    /// `'ic'`
    Ic,
    /// `'init'`
    Init,
    /// `'der'`
    Der,
    /// `'||'` (logical-or keyword written as a symbol)
    OrSymbol,
    /// `'or'`
    Or,
    /// `'OR'`
    OrUpper,
    /// `'&&'` (logical-and keyword written as a symbol)
    AndSymbol,
    /// `'and'`
    And,
    /// `'AND'`
    AndUpper,
    /// `'!'` (logical-not keyword written as a symbol)
    NotSymbol,
    /// `'not'`
    Not,
    /// `'NOT'`
    NotUpper,
    /// `'ls'`
    Ls,
    /// `'start'`
    Start,
    /// `'end'`
    End,
    /// `'out'`
    Out,

    // -- Named keyword tokens (types 40..=48) --------------------------------
    /// `'const'` (`CONST_KEYWORD`)
    Const,
    /// `'pde'` (`PDE`)
    Pde,
    /// `'for'` (`FOR_KEYWORD`)
    For,
    /// `'state'` (`STATE_KEYWORD`)
    State,
    /// `'from'` (`FROM_KEYWORD`)
    From,
    /// `'if'` (`IF_KEYWORD`)
    If,
    /// `'else'` (`ELSE_KEYWORD`)
    Else,
    /// `'macro'` (`MACRO_KEYWORD`)
    Macro,
    /// `'set'` (`SET_KEYWORD`)
    Set,

    // -- Literals & identifiers ----------------------------------------------
    /// Integer-ish literal (`DecimalLiteral`, type 49).
    DecimalLiteral,
    /// Float / hex-float / leading-zero integer literal (`FloatingPointLiteral`, type 50).
    FloatingPointLiteral,
    /// Identifier or keyword-shaped word that is not a reserved keyword (type 51).
    Identifier,

    // -- Trivia (hidden channel, types 52..=54) ------------------------------
    /// Whitespace run (`WS`, type 52).
    Whitespace,
    /// `/* ... */` block comment (`COMMENT`, type 53).
    BlockComment,
    /// `// ...` line comment, including its trailing newline (`SL_COMMENT`, type 54).
    LineComment,

    // -- Separators (types 55..=63) ------------------------------------------
    /// `'('`
    LParen,
    /// `')'`
    RParen,
    /// `'{'`
    LBrace,
    /// `'}'`
    RBrace,
    /// `'['`
    LBrack,
    /// `']'`
    RBrack,
    /// `';'`
    Semi,
    /// `','`
    Comma,
    /// `'.'` (`DOT`)
    Dot,

    // -- Operators (types 64..=96) -------------------------------------------
    /// `'\''` (`QUOTE1`)
    Quote1,
    /// U+FFFD (`QUOTE2` — the grammar's corrupted quote literal)
    Quote2,
    /// `'='`
    Assign,
    /// `'>'`
    Gt,
    /// `'<'`
    Lt,
    /// `'~'` (`TILDE`, parser-dead)
    Tilde,
    /// `'?'` (`QUESTION`, parser-dead)
    Question,
    /// `':'`
    Colon,
    /// `'=='`
    Equal,
    /// `'<='`
    Le,
    /// `'>='`
    Ge,
    /// `'!='`
    NotEqual,
    /// `'++'` (`INC`, parser-dead)
    Inc,
    /// `'--'` (`DEC`, parser-dead)
    Dec,
    /// `'+'`
    Add,
    /// `'-'`
    Sub,
    /// `'*'`
    Mul,
    /// `'/'`
    Div,
    /// `'&'` (`BITAND`, parser-dead)
    BitAnd,
    /// `'|'` (`BITOR`, parser-dead)
    BitOr,
    /// `'^'` (`CARET`, parser-dead)
    Caret,
    /// `'%'`
    Mod,
    /// `'+='` (`ADD_ASSIGN`, parser-dead)
    AddAssign,
    /// `'-='` (`SUB_ASSIGN`, parser-dead)
    SubAssign,
    /// `'*='` (`MUL_ASSIGN`, parser-dead)
    MulAssign,
    /// `'/='` (`DIV_ASSIGN`, parser-dead)
    DivAssign,
    /// `'&='` (`AND_ASSIGN`, parser-dead)
    AndAssign,
    /// `'|='` (`OR_ASSIGN`, parser-dead)
    OrAssign,
    /// `'^='` (`XOR_ASSIGN`, parser-dead)
    XorAssign,
    /// `'%='` (`MOD_ASSIGN`, parser-dead)
    ModAssign,
    /// `'<<='` (`LSHIFT_ASSIGN`, parser-dead)
    LShiftAssign,
    /// `'>>='` (`RSHIFT_ASSIGN`, parser-dead)
    RShiftAssign,
    /// `'>>>='` (`URSHIFT_ASSIGN`, parser-dead)
    URShiftAssign,
}

impl TokenKind {
    /// `true` for the hidden-channel trivia kinds the parser skips.
    #[inline]
    pub fn is_trivia(&self) -> bool {
        matches!(
            self,
            TokenKind::Whitespace | TokenKind::BlockComment | TokenKind::LineComment
        )
    }

    /// The exact ANTLR token type number for this kind (types 1..=96). Used by the
    /// differential test to compare this lexer's stream against the generated
    /// `LismaLexer`. Kept explicit (not derived from the discriminant) so the
    /// mapping is auditable against `Lisma.g4` and immune to variant reordering.
    #[inline]
    pub const fn antlr_type(&self) -> u16 {
        use TokenKind::*;
        match self {
            Def => 1,
            Var => 2,
            Apx => 3,
            Step => 4,
            D => 5,
            Dd => 6,
            Dx => 7,
            Dy => 8,
            Dz => 9,
            Dx2 => 10,
            Dy2 => 11,
            Dz2 => 12,
            Dx3 => 13,
            Dy3 => 14,
            Dz3 => 15,
            Dx4 => 16,
            Dy4 => 17,
            Dz4 => 18,
            Edge => 19,
            On => 20,
            Left => 21,
            Right => 22,
            Both => 23,
            Ic => 24,
            Init => 25,
            Der => 26,
            OrSymbol => 27,
            Or => 28,
            OrUpper => 29,
            AndSymbol => 30,
            And => 31,
            AndUpper => 32,
            NotSymbol => 33,
            Not => 34,
            NotUpper => 35,
            Ls => 36,
            Start => 37,
            End => 38,
            Out => 39,
            Const => 40,
            Pde => 41,
            For => 42,
            State => 43,
            From => 44,
            If => 45,
            Else => 46,
            Macro => 47,
            Set => 48,
            DecimalLiteral => 49,
            FloatingPointLiteral => 50,
            Identifier => 51,
            Whitespace => 52,
            BlockComment => 53,
            LineComment => 54,
            LParen => 55,
            RParen => 56,
            LBrace => 57,
            RBrace => 58,
            LBrack => 59,
            RBrack => 60,
            Semi => 61,
            Comma => 62,
            Dot => 63,
            Quote1 => 64,
            Quote2 => 65,
            Assign => 66,
            Gt => 67,
            Lt => 68,
            Tilde => 69,
            Question => 70,
            Colon => 71,
            Equal => 72,
            Le => 73,
            Ge => 74,
            NotEqual => 75,
            Inc => 76,
            Dec => 77,
            Add => 78,
            Sub => 79,
            Mul => 80,
            Div => 81,
            BitAnd => 82,
            BitOr => 83,
            Caret => 84,
            Mod => 85,
            AddAssign => 86,
            SubAssign => 87,
            MulAssign => 88,
            DivAssign => 89,
            AndAssign => 90,
            OrAssign => 91,
            XorAssign => 92,
            ModAssign => 93,
            LShiftAssign => 94,
            RShiftAssign => 95,
            URShiftAssign => 96,
        }
    }
}
