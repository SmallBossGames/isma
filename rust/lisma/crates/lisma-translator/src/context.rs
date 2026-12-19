//! Translation support context — port of the Kotlin translator's helper
//! classes: `ParserContext` (for-cycle index bindings, macros, the default
//! constant initial value), `CycleIndex` (for-cycle interval set) and
//! `InternalConstUtil` (built-in constants and spatial-bound parsing).
//!
//! hsm-core's `ConstValueCalculator` and `Infix2PolizConverter` are
//! deliberately not part of the IR crate; the passes that need them live in
//! [`crate::expr`] and [`crate::const_calc`].

use std::collections::{BTreeSet, HashMap};

use lisma_hsm::HmExpression;
use lisma_parser::{CycleIndexPostfix, Literal, PrimaryId, VarIdent};

use crate::ErrorList;

/// Built-in constant names (hsm-core `InternalConstUtil.getConst`,
/// case-insensitive via uppercasing).
pub fn get_const(name: &str) -> Option<f64> {
    match name.to_uppercase().as_str() {
        "PI" => Some(std::f64::consts::PI),
        "E" => Some(std::f64::consts::E),
        "G" => Some(9.80665),
        _ => None,
    }
}

/// `InternalConstUtil.getSpatialBound` — a spatial domain bound: a built-in
/// constant name or a numeric literal (the raw text, sign included).
///
/// hsm-core falls back to `Double.valueOf(text)`, so an unparseable bound is
/// a `NumberFormatException` — a fatal translation error.
pub fn get_spatial_bound(text: &str) -> Result<f64, String> {
    if let Some(value) = get_const(text) {
        return Ok(value);
    }
    parse_double(text).ok_or_else(|| format!("For input string: \"{}\"", text))
}

/// `Double.valueOf` equivalent for the literal shapes the LISMA grammar
/// produces: decimal, float, exponent, and the grammar's hexadecimal-float
/// form (`0x1p3`), which Java's `Double.parseDouble` accepts but Rust's
/// `f64::from_str` does not.
pub fn parse_double(text: &str) -> Option<f64> {
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return parse_hex_float(hex);
    }
    text.parse::<f64>().ok()
}

/// Parses the mantissa of a `0x…` float (without the prefix): hex digits with
/// an optional `.` fraction and a required `p`/`P` exponent
/// (the grammar's `FloatingPointLiteral` hex form). Java computes the value
/// exactly (hex is binary); this port keeps the mantissa in `f64` — exact for
/// the ≤ 53-bit mantissas LISMA models use — and scales by a power of two.
fn parse_hex_float(mantissa: &str) -> Option<f64> {
    let (mantissa, exponent) = mantissa.split_once(['p', 'P'])?;
    let exponent: i32 = exponent.parse().ok()?;
    let (int_part, frac_part) = match mantissa.split_once('.') {
        Some((i, f)) => (i, f),
        None => (mantissa, ""),
    };
    let mut value: f64 = 0.0;
    for c in int_part.chars() {
        value = value * 16.0 + c.to_digit(16)? as f64;
    }
    let mut scale = 1.0;
    for c in frac_part.chars() {
        scale /= 16.0;
        value += scale * c.to_digit(16)? as f64;
    }
    Some(value * 2f64.powi(exponent))
}

/// `Integer.valueOf` equivalent for for-cycle intervals and cycle-index
/// offsets: decimal integer text; anything else (including floats and
/// overflow) is a `NumberFormatException` — a fatal translation error.
pub fn parse_int(text: &str) -> Result<i32, String> {
    text.parse::<i32>()
        .map_err(|_| format!("For input string: \"{}\"", text))
}

/// Raw text of a literal as written in the source (the AST keeps it verbatim).
pub fn literal_text(literal: &Literal) -> &str {
    match literal {
        Literal::Decimal(text) | Literal::Float(text) => text,
    }
}

/// `CycleIndex` — the set of values a for-cycle binds its index to.
///
/// hsm-core stores the values in a `HashSet<Integer>` and iterates in hash
/// order; for the non-negative integer values LISMA intervals produce that
/// order is ascending in every realistic case (contiguous ranges iterate
/// ascending once the set resizes past 12 entries). The port iterates a
/// sorted set: the same values, deterministically ascending. Interval
/// endpoints are inclusive on both ends and the iteration order is the only
/// observable effect, so the divergence is unobservable for well-formed
/// models (see the crate README).
pub struct CycleIndex {
    indexes: BTreeSet<i32>,
}

impl CycleIndex {
    pub fn new() -> Self {
        Self {
            indexes: BTreeSet::new(),
        }
    }

    /// `addInterval(from, to)` — both endpoints inclusive, any order.
    pub fn add_interval(&mut self, from: i32, to: i32) {
        for i in from.min(to)..=from.max(to) {
            self.indexes.insert(i);
        }
    }

    /// `addInterval(point)` — a single value.
    pub fn add_point(&mut self, point: i32) {
        self.indexes.insert(point);
    }

    pub fn iter(&self) -> impl Iterator<Item = i32> + '_ {
        self.indexes.iter().copied()
    }
}

impl Default for CycleIndex {
    fn default() -> Self {
        Self::new()
    }
}

/// `ParserContext` — per-translation state: for-cycle index bindings, macro
/// definitions and the default constant initial value (`def const`).
pub struct ParserContext {
    index_map: HashMap<String, i32>,
    macros: HashMap<String, HmExpression>,
    default_const_initial_value: f64,
}

impl ParserContext {
    pub fn new() -> Self {
        Self {
            index_map: HashMap::new(),
            macros: HashMap::new(),
            default_const_initial_value: 0.0,
        }
    }

    pub fn set_idx_value(&mut self, name: &str, value: i32) {
        self.index_map.insert(name.to_owned(), value);
    }

    /// `getIdxValue` — `None` when the index has no binding (hsm-core reports
    /// a semantic error and returns `null`; the callers decide what a `null`
    /// index means — see [`resolve_name_with_index`]).
    pub fn get_idx_value(&self, name: &str) -> Option<i32> {
        self.index_map.get(name).copied()
    }

    pub fn remove_idx_value(&mut self, name: &str) {
        self.index_map.remove(name);
    }

    pub fn default_const_initial_value(&self) -> f64 {
        self.default_const_initial_value
    }

    pub fn set_default_const_initial_value(&mut self, value: f64) {
        self.default_const_initial_value = value;
    }

    /// `addMacro` — the macro body is stored wrapped in parentheses so its
    /// expansion keeps its precedence when spliced into an expression.
    pub fn add_macro(&mut self, key: &str, expression: HmExpression) {
        use lisma_hsm::{ExpToken, ParenthesisSide};
        let mut wrapped = HmExpression::new();
        wrapped.add(ExpToken::Parenthesis(ParenthesisSide::Open));
        for token in expression.tokens() {
            wrapped.add(token.clone());
        }
        wrapped.add(ExpToken::Parenthesis(ParenthesisSide::Close));
        self.macros.insert(key.to_owned(), wrapped);
    }

    pub fn get_macro(&self, key: &str) -> Option<&HmExpression> {
        self.macros.get(key)
    }

    pub fn contain_macro(&self, key: &str) -> bool {
        self.macros.contains_key(key)
    }
}

impl Default for ParserContext {
    fn default() -> Self {
        Self::new()
    }
}

/// `VisitorUtil.getVariableNameWithIndex` — the resolved variable code for a
/// `var_ident`: the base name with the for-cycle index value substituted for
/// a cycle index (plus optional `+ n` / `- n` offset and postfix).
///
/// On a missing index binding hsm-core pushes the semantic error
/// "The index <name> does not have the for part." and returns `null`:
/// - with no offset, the string `null` is appended to the name (Java string
///   concatenation of `null`);
/// - with an offset, the null unboxing is a `NullPointerException` — a fatal
///   translation error.
///
/// Returns the resolved name, or `Err` for the fatal NPE case; the missing
/// index semantic error is pushed (front) onto `errors`, as in hsm-core.
pub fn resolve_name_with_index(
    base_name: &str,
    cycle: Option<&lisma_parser::CycleIndex>,
    context: &ParserContext,
    errors: &mut ErrorList,
) -> Result<String, String> {
    let Some(cycle) = cycle else {
        return Ok(base_name.to_owned());
    };
    let idx_name = &cycle.idx.name;
    let mut idx = match context.get_idx_value(idx_name) {
        Some(value) => Some(value),
        None => {
            errors.push(crate::Diagnostic::semantic(format!(
                "The index {} does not have the for part.",
                idx_name
            )));
            None
        }
    };
    if let Some(offset) = &cycle.idx.offset {
        let delta = parse_int(literal_text(&offset.value))
            .map_err(|message| format!("NumberFormatException: {}", message))?;
        match idx {
            Some(current) => {
                idx = Some(if offset.positive {
                    current + delta
                } else {
                    current - delta
                });
            }
            // Java: `idx += …` on a null Integer — NullPointerException.
            None => return Err("NullPointerException".to_owned()),
        }
    }
    let mut name = match idx {
        Some(value) => format!("{}{}", base_name, value),
        None => format!("{}null", base_name),
    };
    if let Some(postfix) = &cycle.postfix {
        match postfix {
            CycleIndexPostfix::Ident(text) => name.push_str(text),
            CycleIndexPostfix::Literal(literal) => name.push_str(literal_text(literal)),
        }
    }
    Ok(name)
}

/// Resolves a [`VarIdent`] (the same substitution as
/// [`resolve_name_with_index`]).
pub fn resolve_var_ident(
    var: &VarIdent,
    context: &ParserContext,
    errors: &mut ErrorList,
) -> Result<String, String> {
    resolve_name_with_index(&var.name, var.cycle_index.as_ref(), context, errors)
}

/// Resolves a [`PrimaryId`] (macro names are primary ids).
pub fn resolve_primary_id(
    id: &PrimaryId,
    context: &ParserContext,
    errors: &mut ErrorList,
) -> Result<String, String> {
    resolve_name_with_index(&id.name, id.cycle_index.as_ref(), context, errors)
}

/// The raw ANTLR `getText()` of a `var_ident` — the identifier followed by
/// the cycle index exactly as written (no index resolution). hsm-core uses
/// this raw text for `set` statement keys and linear-system variable names.
pub fn var_ident_raw_text(var: &VarIdent) -> String {
    let mut text = var.name.clone();
    if let Some(cycle) = &var.cycle_index {
        text.push('[');
        text.push_str(&cycle.idx.name);
        if let Some(offset) = &cycle.idx.offset {
            text.push(if offset.positive { '+' } else { '-' });
            text.push_str(literal_text(&offset.value));
        }
        text.push(']');
        if let Some(postfix) = &cycle.postfix {
            match postfix {
                CycleIndexPostfix::Ident(id) => text.push_str(id),
                CycleIndexPostfix::Literal(literal) => text.push_str(literal_text(literal)),
            }
        }
    }
    text
}

/// The raw ANTLR `getText()` of a `state_name` (identifier or `init`).
pub fn state_name_text(name: &lisma_parser::StateName) -> String {
    match name {
        lisma_parser::StateName::Ident(text) => text.clone(),
        lisma_parser::StateName::Init => "init".to_owned(),
    }
}
