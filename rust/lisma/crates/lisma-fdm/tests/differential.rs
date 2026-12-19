//! Differential test: the Rust converter vs the Kotlin `FDMConverter`.
//!
//! # What this proves
//!
//! For each PDE fixture (see [`fixtures`]), the converted HSM — dumped in the
//! canonical format of [`lisma_fdm::dump`] — is byte-identical to the dump
//! produced by the reference Kotlin pipeline
//! (`hsm-fdm`'s `FDMConverter` + `hsm-core`'s `PDEInitialValueCalculator`)
//! for the same fixture. The goldens freeze the reference discretization:
//! stencil shapes, grid indexing, boundary substitution, `___apx` naming and
//! the computed initial values. Five fixtures are hand-built (mirroring the
//! driver's `Fixtures.java`); `ozone` is the corpus model itself, run through
//! the real front-end chain against the reference driver's dumps of both
//! stages.
//!
//! # Regenerating the goldens
//!
//! The Kotlin driver lives outside the repo (scratch tooling, `/tmp`):
//!
//! 1. Build the reference modules:
//!    `./gradlew :lisma-compiler:hsm-core:classes :lisma-compiler:hsm-fdm:classes`
//! 2. Recreate the driver (`/tmp/fdm-driver/`) with three Java files —
//!    `Dump.java` (the canonical dumper, format mirrored by
//!    [`lisma_fdm::dump`]), `Fixtures.java` (mirrors [`fixtures`]), and
//!    `FdmDump.java` (main: build fixture -> dump input -> `convert()` ->
//!    dump output). Compile with `javac -cp
//!    hsm-core/build/classes/merged:hsm-fdm/build/classes/kotlin/main:<kotlin-stdlib.jar>`.
//! 3. Run `java FdmDump <fixture> <dir>` for each hand-built fixture name in
//!    [`fixtures::FIXTURES`] and copy the `.in.txt`/`.out.txt` files over
//!    `tests/golden/`.
//! 4. For the corpus `ozone` fixture, run `/tmp/t07/driver/OzoneFdmDump.java`
//!    (`java OzoneFdmDump <e2e-tests/models/ozone.lisma> <in.txt> <out.txt>`,
//!    classpath: `hsm-core` + `hsm-fdm` + `lisma-translator-hsm` merged
//!    classes + antlr4-runtime + kotlin-stdlib) and copy the two dumps over
//!    `tests/golden/ozone.in.txt` / `ozone.out.txt`.
//!
//! Declaration order is not part of the contract: the reference collects its
//! approximated variables in its `HashMap` key order and the converter
//! replays that order, so the two-spatial-variable fixture intentionally
//! declares `z` before `x` (the corpus `ozone` order) while the reference
//! driver declares `x` before `z` — the frozen goldens must match either way.
//! If a JDK change ever flips the reference's iteration order, regenerate the
//! goldens (no declaration-order swap needed).

#[path = "fixtures/mod.rs"]
mod fixtures;

use lisma_fdm::dump::dump;

fn golden(stage: &str, name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/golden/{name}.{stage}.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap_or_else(|e| panic!("golden {name}.{stage}.txt unreadable: {e}"))
}

#[test]
fn converted_models_match_the_kotlin_converter() {
    for name in fixtures::FIXTURES {
        if name == "ozone" && !fixtures::has_corpus() {
            eprintln!("corpus models not found; skipping the ozone fixture");
            continue;
        }
        let model = fixtures::build(name);
        let input = dump(&model.variable_table().borrow());
        assert_eq!(
            input,
            golden("in", name),
            "fixture {name}: input dump differs from the reference"
        );

        let converted = lisma_fdm::convert(model)
            .unwrap_or_else(|e| panic!("fixture {name}: conversion failed: {e}"));
        let output = dump(&converted.variable_table().borrow());
        assert_eq!(
            output,
            golden("out", name),
            "fixture {name}: converted dump differs from the reference"
        );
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
