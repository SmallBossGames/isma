//! Golden test: the converter's output dumps vs the frozen goldens.
//!
//! # What this proves
//!
//! For each PDE fixture (see [`fixtures`]), the input and converted HSM —
//! dumped in the canonical format of [`lisma_fdm::dump`] — match the frozen
//! goldens byte-for-byte: the discretization (stencil shapes, grid indexing,
//! boundary substitution, `___apx` naming, computed initial values) cannot
//! drift without a golden diff. Five fixtures are hand-built (mirroring the
//! reference driver's `Fixtures.java`); `ozone` is the corpus model itself,
//! run through the real front-end chain.
//!
//! The goldens originally froze the Kotlin reference converter's output; the
//! reference modules were deleted in the cutover, so they are now regression
//! pins of this converter. Approximated variables are collected in the IR's
//! declaration order (byte-parity with the old toolchain's `HashMap` order
//! was dropped by decision) — the fixtures declare in corpus order (`z`
//! before `x` for the two-spatial-variable cases).
//!
//! # Regenerating the goldens
//!
//! Set `LISMA_UPDATE_GOLDEN=1` and run this test; the `.in.txt`/`.out.txt`
//! files under `tests/golden/` are rewritten from the live conversion.

#[path = "fixtures/mod.rs"]
mod fixtures;

use lisma_fdm::dump::dump;

fn golden_path(stage: &str, name: &str) -> String {
    format!(
        "{}/tests/golden/{name}.{stage}.txt",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn golden(stage: &str, name: &str) -> String {
    std::fs::read_to_string(golden_path(stage, name))
        .unwrap_or_else(|e| panic!("golden {name}.{stage}.txt unreadable: {e}"))
}

#[test]
fn converted_models_match_the_goldens() {
    let update = std::env::var("LISMA_UPDATE_GOLDEN").is_ok();
    for name in fixtures::FIXTURES {
        if name == "ozone" && !fixtures::has_corpus() {
            eprintln!("corpus models not found; skipping the ozone fixture");
            continue;
        }
        let model = fixtures::build(name);
        let input = dump(&model.variable_table().borrow());
        if update {
            std::fs::write(golden_path("in", name), &input)
                .unwrap_or_else(|e| panic!("write golden: {e}"));
        } else {
            assert_eq!(
                input,
                golden("in", name),
                "fixture {name}: input dump differs from the golden"
            );
        }

        let converted = lisma_fdm::convert(model)
            .unwrap_or_else(|e| panic!("fixture {name}: conversion failed: {e}"));
        let output = dump(&converted.variable_table().borrow());
        if update {
            std::fs::write(golden_path("out", name), &output)
                .unwrap_or_else(|e| panic!("write golden: {e}"));
        } else {
            assert_eq!(
                output,
                golden("out", name),
                "fixture {name}: converted dump differs from the golden"
            );
        }
    }
}

// ----------------------------------------------------------------------
// Task-doc scenarios (asserted on live conversion output, not the goldens,
// so they keep meaning even if the goldens are regenerated).
// ----------------------------------------------------------------------

/// Scenario 1: a known small PDE reduces to the expected ODE stencils —
/// the interior point of the 1-D heat equation carries the second-order
/// central stencil `(T[i-1] - 2*T[i] + T[i+1]) / step^2`.
#[test]
fn heat_equation_reduces_to_central_difference_stencils() {
    let converted = lisma_fdm::convert(fixtures::build("heat_dirichlet")).unwrap();
    let output = dump(&converted.variable_table().borrow());

    // step = (1 - 0) / 5 = 0.2, step^2 = 0.04000000000000001 (float artifact
    // of the reference, kept verbatim).
    let interior = "VAR T___apx_3\nkind: derivative\nrp: poliz v:a v:T___apx_2 c:2 v:T___apx_3 op:* op:- v:T___apx_4 op:+ c:0.04000000000000001 op:/ op:* v:pxc op:/";
    assert!(
        output.contains(interior),
        "interior stencil missing:\n{output}"
    );

    // First order (advection fixture): (u[i+1] - u[i-1]) / (2 * step).
    let converted = lisma_fdm::convert(fixtures::build("advection")).unwrap();
    let output = dump(&converted.variable_table().borrow());
    let interior = "VAR u___apx_2\nkind: derivative\nrp: poliz v:c v:u___apx_3 v:u___apx_1 op:- c:2 c:0.25 op:* op:/ op:*";
    assert!(
        output.contains(interior),
        "advection stencil missing:\n{output}"
    );
}

/// Scenario 2: boundary conditions are encoded correctly — the Dirichlet
/// value replaces the missing neighbour at the first grid point, and a
/// Neumann condition (derivative order > 0) replaces the whole derivative at
/// the last grid point.
#[test]
fn boundary_conditions_are_encoded() {
    let converted = lisma_fdm::convert(fixtures::build("heat_neumann")).unwrap();
    let output = dump(&converted.variable_table().borrow());

    // First point: LEFT Dirichlet (323) stands in for T[i-1].
    let first = "VAR T___apx_1\nkind: derivative\nrp: poliz v:a v:three_twenty_three c:2 v:T___apx_1 op:* op:- v:T___apx_2 op:+ c:0.0625 op:/ op:* v:pxc op:/";
    assert!(
        output.contains(first),
        "Dirichlet boundary substitution missing:\n{output}"
    );

    // Last point: RIGHT Neumann (D(T,x) = 5, der order 1) replaces the whole
    // derivative: T'[max] = a * 5 / pxc.
    let last = "VAR T___apx_4\nkind: derivative\nrp: poliz v:a c:5 op:* v:pxc op:/";
    assert!(
        output.contains(last),
        "Neumann boundary replacement missing:\n{output}"
    );
}

/// Scenario 3: grid replication yields the expected variable counts and
/// indexing — 5 ByNumberOfPieces points give 5 equation copies + 5 point
/// constants; the two-spatial-variable fixture replicates over the 4x4
/// Cartesian product with two-component names.
#[test]
fn grid_replication_counts_and_indexing() {
    let converted = lisma_fdm::convert(fixtures::build("heat_dirichlet")).unwrap();
    let table = converted.variable_table();
    let codes: Vec<String> = table
        .borrow()
        .variables()
        .iter()
        .map(|v| v.borrow().code().to_owned())
        .collect();
    for index in 1..=5 {
        assert!(
            codes.contains(&format!("T___apx_{index}")),
            "missing T___apx_{index}"
        );
        assert!(
            codes.contains(&format!("x___apx_{index}")),
            "missing x___apx_{index}"
        );
    }
    assert!(!codes.contains(&"T".to_owned()), "source PDE not removed");
    assert!(
        !codes.contains(&"x".to_owned()),
        "sampled spatial not removed"
    );

    let converted = lisma_fdm::convert(fixtures::build("ozone2d")).unwrap();
    let output = dump(&converted.variable_table().borrow());
    for x in 1..=4 {
        for z in 1..=4 {
            for base in ["C1", "C2", "R1", "R2"] {
                assert!(
                    output.contains(&format!("VAR {base}___apx_{x}_{z}\n")),
                    "missing {base}___apx_{x}_{z}"
                );
            }
            assert!(
                output.contains(&format!("VAR x___apx_{x}\n")),
                "missing x___apx_{x}"
            );
            assert!(
                output.contains(&format!("VAR z___apx_{z}\n")),
                "missing z___apx_{z}"
            );
        }
    }
}
