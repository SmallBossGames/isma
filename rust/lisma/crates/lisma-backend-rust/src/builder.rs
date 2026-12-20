//! The compiled-model source builder — the native sibling of
//! `lisma-backend-jvm`'s `ClassBuilder`.
//!
//! Renders a single-state (non-hybrid) analyzed HSM as a std-only Rust file
//! implementing the Model ABI v1 exports (`simulation-api/src/abi.rs`):
//! baked metadata (counts, equation codes in declaration order), the initial
//! conditions, the rhs (AE part first, then the DE part with rhs visibility —
//! the `HsmSimulationModel.calculateRhs` order over the flat
//! `[de(n_de) | ae(n_ae)]` buffer), and the hybrid exports stubbed to the
//! ABI's trivial cases (`check_transition` → −1, zero events).
//!
//! The emission semantics mirror `lisma-backend-jvm` exactly where the two
//! meet: equation order follows the IR's declaration order (the `y[idx]` /
//! column layout the JVM backend bakes), the expressions render through the
//! same ported expression builder, and the literals use the same
//! shortest-round-trip formatting. Differences are structural: no calcmodel
//! types (the artifact is std-only), no state graph (single-state scope), no
//! description strings (the ABI has no description export).
//!
//! The rendering is deterministic — stable ordering, no timestamps or
//! run-varying codes — so the emitted source is golden-stable.

use std::cell::RefCell;
use std::rc::Rc;

use lisma_hsm::HmVariable;
use lisma_hsm::Hsm;
use lisma_hsm::TIME;

/// A shared variable handle (the IR's sharing model).
type VarHandle = Rc<RefCell<HmVariable>>;

use crate::double::rust_literal;
use crate::expression_builder::build_expression_for;
use crate::index_provider::EquationIndexProvider;

/// `SourceBuilder` — renders the single-state model's Rust source.
pub struct SourceBuilder<'a> {
    hsm: &'a Hsm,
    indices: EquationIndexProvider,
}

impl<'a> SourceBuilder<'a> {
    pub fn new(hsm: &'a Hsm) -> Self {
        let indices = EquationIndexProvider::new(hsm);
        Self { hsm, indices }
    }

    /// The full module source.
    pub fn build_source_code(&self) -> Result<String, String> {
        let table_handle = self.hsm.variable_table();
        let table = table_handle.borrow();
        let odes = table.get_odes();
        let algs = table.get_algs();

        let mut out = String::new();
        out.push_str(&render_header());
        out.push_str(&render_constants(&odes, &algs));
        out.push_str(&render_codes(&odes, &algs));
        out.push_str(EXPORTS_PROLOGUE);
        out.push_str(&self.render_initial(&odes)?);
        out.push_str(&self.render_rhs(&odes, &algs)?);
        out.push_str(HYBRID_STUBS);
        Ok(out)
    }

    /// `renderInitialState()` — every ODE initial condition baked as a
    /// literal; the TIME variable's initial condition is the run's start
    /// time (the `HSM.initTimeEquation` semantics the runner used to apply).
    fn render_initial(&self, odes: &[VarHandle]) -> Result<String, String> {
        let mut assignments = Vec::with_capacity(odes.len());
        for ode in odes {
            let code = ode.borrow().code().to_owned();
            let index = self
                .indices
                .get_differential_equation_index(&code)
                .ok_or_else(|| format!("No differential-equation index for {code}"))?;
            let value = if code == TIME {
                "t_start".to_owned()
            } else {
                rust_literal(ode.borrow().initial_value())
            };
            assignments.push(format!("    y[{index}] = {value};"));
        }

        Ok(format!(
            "#[no_mangle]\npub extern \"C\" fn isma_initial(t_start: f64, out: *mut f64) {{\n    let y = unsafe {{ std::slice::from_raw_parts_mut(out, Y_LEN) }};\n    // TIME is the run's start time (the InitialStateProvider semantics).\n{}\n}}\n\n",
            assignments.join("\n")
        ))
    }

    /// `isma_rhs` — the AE part first, then the DE part with rhs visibility,
    /// mirroring `HsmSimulationModel.calculateRhs` exactly. The flat buffer
    /// layout is `[de(n_de) | ae(n_ae)]`: DE fragment at offset 0, AE
    /// fragment at offset `DE_COUNT` (calcmodel's `RHS_AE_PART_IDX = 1`
    /// fragment of the two-fragment rhs, flattened).
    fn render_rhs(&self, odes: &[VarHandle], algs: &[VarHandle]) -> Result<String, String> {
        let mut statements = Vec::with_capacity(odes.len() + algs.len());

        // AE part first (calculateRhs computes it before the DE part).
        for (index, ae) in algs.iter().enumerate() {
            let code = ae.borrow().code().to_owned();
            let right_part = ae
                .borrow()
                .right_part()
                .cloned()
                .ok_or_else(|| format!("Algebraic equation {code} has no right part"))?;
            // Deep algebraic calc: the AE expression is self-contained.
            let expression = build_expression_for(&self.indices, &right_part, true, false)?;
            statements.push(format!("    rhs[DE_COUNT + {index}] = {expression};"));
        }

        // DE part with rhs visibility: algebraic references read the AE
        // fragment computed above.
        for ode in odes {
            let code = ode.borrow().code().to_owned();
            let index = self
                .indices
                .get_differential_equation_index(&code)
                .ok_or_else(|| format!("No differential-equation index for {code}"))?;
            let right_part = ode
                .borrow()
                .right_part()
                .cloned()
                .ok_or_else(|| format!("Differential equation {code} has no right part"))?;
            let expression = build_expression_for(&self.indices, &right_part, false, true)?;
            statements.push(format!("    rhs[{index}] = {expression};"));
        }

        Ok(format!(
            "#[no_mangle]\npub extern \"C\" fn isma_rhs(y: *const f64, rhs_out: *mut f64) {{\n    let y = unsafe {{ std::slice::from_raw_parts(y, Y_LEN) }};\n    let rhs = unsafe {{ std::slice::from_raw_parts_mut(rhs_out, RHS_LEN) }};\n    // AE part first, then the DE part with rhs visibility — the\n    // calculateRhs order. rhs layout: [de(n_de) | ae(n_ae)].\n{}\n}}\n\n",
            statements.join("\n")
        ))
    }
}

/// The file header — deterministic content only (no timestamps, no model
/// name: the source is a pure function of the IR).
fn render_header() -> String {
    "// Generated by ISMA — lisma-backend-rust.\n//\n// Single-state model implementing Model ABI v1: baked metadata, equations\n// as pure functions of the state. DO NOT EDIT — the emitted source is a\n// deterministic function of the model IR (golden tests pin it).\n\n".to_owned()
}

/// The baked shape constants: state dimension, equation counts, rhs buffer
/// length.
fn render_constants(odes: &[VarHandle], algs: &[VarHandle]) -> String {
    format!(
        "const ABI_VERSION: u32 = 1;\nconst Y_LEN: usize = {};\nconst DE_COUNT: usize = {};\nconst AE_COUNT: usize = {};\nconst RHS_LEN: usize = DE_COUNT + AE_COUNT;\n\n",
        odes.len(),
        odes.len(),
        algs.len(),
    )
}

/// The baked equation codes — NUL-terminated byte strings, in the IR's
/// declaration order (the `DE_<i>-<code>` / `AE_<i>-<code>` column order the
/// JVM backend's `DaeSystem` bakes).
fn render_codes(odes: &[VarHandle], algs: &[VarHandle]) -> String {
    let de_codes: Vec<String> = odes
        .iter()
        .map(|ode| render_byte_string(ode.borrow().code()))
        .collect();
    let ae_codes: Vec<String> = algs
        .iter()
        .map(|ae| render_byte_string(ae.borrow().code()))
        .collect();
    format!(
        "static DE_CODES: [&[u8]; {}] = {};\n\nstatic AE_CODES: [&[u8]; {}] = {};\n\n",
        de_codes.len(),
        render_byte_array(&de_codes),
        ae_codes.len(),
        render_byte_array(&ae_codes),
    )
}

/// A `[&[u8]; n]` array literal — one entry per line, or `[]` when empty.
fn render_byte_array(entries: &[String]) -> String {
    if entries.is_empty() {
        return "[]".to_owned();
    }
    format!(
        "[\n{}\n]",
        entries
            .iter()
            .map(|entry| format!("    {entry},"))
            .collect::<Vec<_>>()
            .join("\n")
    )
}

/// The ABI exports whose bodies do not depend on the model's equations:
/// the version/counts and the code accessors.
const EXPORTS_PROLOGUE: &str = "#[no_mangle]\npub extern \"C\" fn isma_abi_version() -> u32 {\n    ABI_VERSION\n}\n\n#[no_mangle]\npub extern \"C\" fn isma_y_len() -> usize {\n    Y_LEN\n}\n\n#[no_mangle]\npub extern \"C\" fn isma_de_count() -> usize {\n    DE_COUNT\n}\n\n#[no_mangle]\npub extern \"C\" fn isma_ae_count() -> usize {\n    AE_COUNT\n}\n\n#[no_mangle]\npub extern \"C\" fn isma_de_code(index: usize) -> *const std::os::raw::c_char {\n    DE_CODES[index].as_ptr() as *const std::os::raw::c_char\n}\n\n#[no_mangle]\npub extern \"C\" fn isma_ae_code(index: usize) -> *const std::os::raw::c_char {\n    AE_CODES[index].as_ptr() as *const std::os::raw::c_char\n}\n\n";

/// The hybrid exports, stubbed to the ABI's trivial cases for a single-state
/// model: no transitions fire, no guards, no event functions (the hybrid
/// machinery lands with task 06).
const HYBRID_STUBS: &str = "#[no_mangle]\npub extern \"C\" fn isma_check_transition(_y: *mut f64) -> i32 {\n    // Single-state model: no transitions are declared.\n    -1\n}\n\n#[no_mangle]\npub extern \"C\" fn isma_event_count() -> usize {\n    // Single-state model: no guards, hence no event functions.\n    0\n}\n\n#[no_mangle]\npub extern \"C\" fn isma_event(_index: usize, _y: *const f64) -> f64 {\n    // Unreachable: the event count is 0.\n    0.0\n}\n\n#[no_mangle]\npub extern \"C\" fn isma_event_rule(_index: usize) -> i32 {\n    // StepChoiceRule::None — no guards.\n    0\n}\n";

/// A baked equation code as a NUL-terminated Rust byte-string literal:
/// printable ASCII verbatim (quotes and backslashes escaped), everything
/// else (control characters, non-ASCII) as `\xNN`.
fn render_byte_string(code: &str) -> String {
    let mut out = String::with_capacity(code.len() + 3);
    out.push_str("b\"");
    for byte in code.as_bytes() {
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(*byte as char),
            other => out.push_str(&format!("\\x{other:02x}")),
        }
    }
    out.push_str("\\0\"");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lisma_hsm::{ExpOperator, ExpToken, HmExpression};

    /// A model with only the TIME injection: the simplest shape.
    #[test]
    fn empty_model_renders_a_valid_skeleton() {
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        let source = SourceBuilder::new(&hsm).build_source_code().unwrap();
        assert!(source.contains("const Y_LEN: usize = 1;"));
        assert!(source.contains("b\"TIME\\0\""));
        assert!(source.contains("y[0] = t_start;"));
        assert!(source.contains("rhs[0] = 1.0 ;"));
        assert!(source.contains("fn isma_check_transition"));
        assert!(source.contains("static AE_CODES: [&[u8]; 0] = [];"));
    }

    #[test]
    fn byte_string_escaping() {
        assert_eq!(render_byte_string("TIME"), "b\"TIME\\0\"");
        assert_eq!(render_byte_string("a\"b"), "b\"a\\\"b\\0\"");
        assert_eq!(render_byte_string("a\\b"), "b\"a\\\\b\\0\"");
        assert_eq!(render_byte_string("t "), "b\"t \\0\"");
        // Non-ASCII and control bytes escape as \xNN (Ж = U+0436 = UTF-8
        // D0 B6).
        assert_eq!(render_byte_string("\u{436}"), "b\"\\xd0\\xb6\\0\"");
        assert_eq!(render_byte_string("\n"), "b\"\\n\\0\"");
    }

    #[test]
    fn initial_conditions_and_rhs_render_in_declaration_order() {
        // TIME' = 1 (injected); x' = -2*x + a; a = 3.
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        {
            let table_handle = hsm.variable_table();
            let mut table = table_handle.borrow_mut();
            // x' = -2*x + a — POLIZ: -2.0 x * a +
            let mut right = HmExpression::new();
            right.add_unnamed_const(-2.0);
            right.add_operand(Rc::new(RefCell::new(HmVariable::derivative("x"))));
            right.add(ExpToken::Operator(ExpOperator::mult()));
            right.add_operand(Rc::new(RefCell::new(HmVariable::algebraic("a"))));
            right.add(ExpToken::Operator(ExpOperator::add()));
            // The IR stores right parts in POLIZ form.
            right.set_kind(lisma_hsm::ExpressionKind::Poliz);
            let mut x = HmVariable::derivative("x");
            x.set_right_part(right);
            table.add(Rc::new(RefCell::new(x)));
            let mut a = HmVariable::algebraic("a");
            a.set_right_part(HmExpression::const_expr(3.0));
            table.add(Rc::new(RefCell::new(a)));
        }
        let source = SourceBuilder::new(&hsm).build_source_code().unwrap();
        // Declaration order: TIME (injected first), x, then the AE a.
        let time_pos = source.find("b\"TIME\\0\"").expect("TIME baked");
        let x_pos = source.find("b\"x\\0\"").expect("x baked");
        let a_pos = source.find("b\"a\\0\"").expect("a baked");
        assert!(time_pos < x_pos && x_pos < a_pos);
        // Initial conditions: TIME takes t_start, x the default 0.0.
        assert!(source.contains("y[0] = t_start;"));
        assert!(source.contains("y[1] = 0.0;"));
        // The AE part is computed into the rhs fragment slot …
        assert!(source.contains("rhs[DE_COUNT + 0] = 3.0 ;"));
        // … and the DE part reads it through rhs visibility.
        assert!(source.contains("rhs[1] = -2.0"));
        assert!(source.contains("+ rhs[DE_COUNT + 0] ;"));
    }
}
