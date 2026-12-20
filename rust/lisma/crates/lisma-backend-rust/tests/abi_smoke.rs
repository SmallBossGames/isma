//! ABI smoke — the native artifact contract, end to end.
//!
//! Every single-state corpus model is compiled through the full Rust chain
//! (parse → translate → FDM-if-PDE → backend → `rustc`) and the emitted
//! cdylib is `dlopen`ed (libloading — the test-only loader boundary; the
//! native runner owns the production one). Each artifact must satisfy the
//! Model ABI v1 (`simulation-api/src/abi.rs`):
//!
//! - `isma_abi_version()` == 1;
//! - the export set resolves (all 12 symbols);
//! - `isma_y_len` / `isma_de_count` / `isma_ae_count` match the IR;
//! - `isma_de_code` / `isma_ae_code` return the baked codes in declaration
//!   order (the `DE_<i>-<code>` / `AE_<i>-<code>` column layout);
//! - `isma_initial(t0)` matches the IR's initial conditions (TIME = t0);
//! - `isma_rhs` bakes `TIME' = 1` (the TIME slot of the rhs is 1 for any y);
//! - the hybrid stubs behave per the single-state contract
//!   (`check_transition` → −1, zero events).
//!
//! Hand-computed numerics (the task doc's linear-ODE scenario and the AE /
//! rhs-visibility case) pin the values, not just the shape.

mod common;

use std::ffi::CStr;
use std::path::Path;

use libloading::Library;

/// The resolved Model ABI v1 export set of one compiled artifact. The
/// `Library` keeps the mapping alive; the exports are stored as plain
/// (Copy, `'static`) function pointers — dereferenced out of their
/// `Symbol`s, so no borrow ties them to the library. Every call is
/// `unsafe` per the ABI (raw-pointer calling convention).
///
/// `lib` keeps the mapping alive (never read); `event`/`event_rule` are
/// resolved to prove the export exists (the single-state stubs have nothing
/// to observe beyond that).
#[allow(dead_code)]
struct Abi {
    lib: Library,
    abi_version: unsafe extern "C" fn() -> u32,
    y_len: unsafe extern "C" fn() -> usize,
    de_count: unsafe extern "C" fn() -> usize,
    ae_count: unsafe extern "C" fn() -> usize,
    de_code: unsafe extern "C" fn(usize) -> *const std::os::raw::c_char,
    ae_code: unsafe extern "C" fn(usize) -> *const std::os::raw::c_char,
    initial: unsafe extern "C" fn(f64, *mut f64),
    rhs: unsafe extern "C" fn(*const f64, *mut f64),
    check_transition: unsafe extern "C" fn(*mut f64) -> i32,
    event_count: unsafe extern "C" fn() -> usize,
    event: unsafe extern "C" fn(usize, *const f64) -> f64,
    event_rule: unsafe extern "C" fn(usize) -> i32,
}

impl Abi {
    /// Loads `path` and resolves the full export set (a missing export is a
    /// hard failure — the ABI's export list is frozen).
    ///
    /// # Safety
    ///
    /// The artifact must be a cdylib compiled by this backend's `rustc` run
    /// from emitted source; the signatures below are the frozen Model ABI v1
    /// ones.
    fn open(path: &Path) -> Result<Self, String> {
        // Safety: see the method doc.
        unsafe {
            let lib = Library::new(path).map_err(|e| format!("dlopen {}: {e}", path.display()))?;
            // The field types drive the symbol type inference; the deref
            // copies the function pointer out (no borrow of `lib` remains).
            macro_rules! resolve {
                ($name:literal) => {
                    *lib.get($name)
                        .map_err(|e| format!("dlsym {} from {}: {e}", $name, path.display()))?
                };
            }
            Ok(Self {
                abi_version: resolve!("isma_abi_version"),
                y_len: resolve!("isma_y_len"),
                de_count: resolve!("isma_de_count"),
                ae_count: resolve!("isma_ae_count"),
                de_code: resolve!("isma_de_code"),
                ae_code: resolve!("isma_ae_code"),
                initial: resolve!("isma_initial"),
                rhs: resolve!("isma_rhs"),
                check_transition: resolve!("isma_check_transition"),
                event_count: resolve!("isma_event_count"),
                event: resolve!("isma_event"),
                event_rule: resolve!("isma_event_rule"),
                lib,
            })
        }
    }

    /// The baked NUL-terminated code at `index` of the DE/AE list.
    fn code(
        &self,
        which: unsafe extern "C" fn(usize) -> *const std::os::raw::c_char,
        index: usize,
    ) -> String {
        // Safety: the index is below the count (the callers check) and the
        // returned pointer is a baked NUL-terminated static string.
        unsafe { CStr::from_ptr(which(index)) }
            .to_str()
            .expect("baked code is UTF-8")
            .to_owned()
    }
}

/// The IR-derived expectations of a single-state model: DE codes, AE codes
/// (declaration order) and the initial conditions (TIME → `t_start`, the
/// rest → the IR's baked values).
struct Expectations {
    de_codes: Vec<String>,
    ae_codes: Vec<String>,
    initials: Vec<Option<f64>>,
    time_index: Option<usize>,
}

fn expectations(hsm: &lisma_hsm::Hsm) -> Expectations {
    let table = hsm.variable_table();
    let table = table.borrow();
    let odes = table.get_odes();
    let algs = table.get_algs();
    let de_codes: Vec<String> = odes
        .iter()
        .map(|ode| ode.borrow().code().to_owned())
        .collect();
    let ae_codes: Vec<String> = algs
        .iter()
        .map(|ae| ae.borrow().code().to_owned())
        .collect();
    let initials: Vec<Option<f64>> = odes
        .iter()
        .map(|ode| {
            let ode = ode.borrow();
            if ode.code() == lisma_hsm::TIME {
                None // TIME takes t_start.
            } else {
                Some(ode.initial_value())
            }
        })
        .collect();
    let time_index = de_codes.iter().position(|code| code == lisma_hsm::TIME);
    Expectations {
        de_codes,
        ae_codes,
        initials,
        time_index,
    }
}

/// Compiles the LISMA source to a cdylib, writes it to a scratch file and
/// returns the path (the caller removes it).
fn compile_artifact(source: &str, name: &str) -> std::path::PathBuf {
    let config = lisma_backend_rust::Config::resolve();
    let bytes = common::compile_to_cdylib(source, &config)
        .unwrap_or_else(|e| panic!("{name}: rustc compile failed: {e}"));
    let path = common::temp_artifact_path(name);
    std::fs::write(&path, &bytes).expect("write artifact");
    path
}

/// Every single-state corpus model compiles through `rustc` and passes the
/// ABI smoke; hybrid models are skipped (task 06 scope).
#[test]
fn single_state_corpus_models_pass_the_abi_smoke() {
    let models = match common::models_dir() {
        Some(m) => m,
        None => {
            eprintln!("corpus models not found; skipping ABI smoke");
            return;
        }
    };

    let mut paths: Vec<_> = std::fs::read_dir(&models)
        .expect("read models dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "lisma"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no corpus models found");

    let mut checked = 0;
    for path in paths {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let source = std::fs::read_to_string(&path).unwrap();
        let hsm = common::compile_to_hsm(&source)
            .unwrap_or_else(|e| panic!("{name}: full chain failed: {e}"));
        if !lisma_backend_rust::is_single_state(&hsm) {
            continue;
        }
        let expect = expectations(&hsm);

        let artifact = compile_artifact(&source, &name);
        let abi = Abi::open(&artifact).unwrap_or_else(|e| panic!("{name}: {e}"));

        // ABI version + counts.
        assert_eq!(unsafe { (abi.abi_version)() }, 1, "{name}: ABI version");
        assert_eq!(
            unsafe { (abi.y_len)() },
            expect.de_codes.len(),
            "{name}: y_len"
        );
        assert_eq!(
            unsafe { (abi.de_count)() },
            expect.de_codes.len(),
            "{name}: de_count"
        );
        assert_eq!(
            unsafe { (abi.ae_count)() },
            expect.ae_codes.len(),
            "{name}: ae_count"
        );

        // Baked codes, declaration order.
        for (index, code) in expect.de_codes.iter().enumerate() {
            assert_eq!(
                abi.code(abi.de_code, index),
                *code,
                "{name}: de_code({index})"
            );
        }
        for (index, code) in expect.ae_codes.iter().enumerate() {
            assert_eq!(
                abi.code(abi.ae_code, index),
                *code,
                "{name}: ae_code({index})"
            );
        }

        // Initial conditions: TIME = t_start, the rest the IR's values.
        let t_start = 3.5;
        let mut out = vec![f64::NAN; expect.de_codes.len()];
        unsafe { (abi.initial)(t_start, out.as_mut_ptr()) };
        for (index, expected) in expect.initials.iter().enumerate() {
            let expected = expected.unwrap_or(t_start);
            assert_eq!(
                out[index], expected,
                "{name}: initial({index}) ({}): expected {expected}, got {}",
                expect.de_codes[index], out[index]
            );
        }

        // The rhs bakes TIME' = 1 (the TIME differential is IR data: for any
        // y the TIME slot of the rhs is 1).
        let mut y = vec![1.0; expect.de_codes.len()];
        let mut rhs = vec![f64::NAN; expect.de_codes.len() + expect.ae_codes.len()];
        unsafe { (abi.rhs)(y.as_ptr(), rhs.as_mut_ptr()) };
        if let Some(time_index) = expect.time_index {
            assert_eq!(
                rhs[time_index], 1.0,
                "{}: TIME' must be 1 (got {})",
                name, rhs[time_index]
            );
        }

        // The single-state hybrid stubs.
        assert_eq!(
            unsafe { (abi.check_transition)(y.as_mut_ptr()) },
            -1,
            "{name}: check_transition"
        );
        assert_eq!(unsafe { (abi.event_count)() }, 0, "{name}: event_count");
        // isma_event / isma_event_rule: resolved above; called only with an
        // index below the event count (the ABI's precondition) — the count
        // is 0, so no call is legal here.

        std::fs::remove_file(&artifact).ok();
        checked += 1;
    }
    assert!(checked > 0, "no single-state corpus models found");
    eprintln!("ABI smoke passed for {checked} single-state corpus models");
}

/// Hand-computed linear ODE (the task doc's scenario): Ex1 is
/// `y' = -100*y; y(t0) = 1.0` — layout `[y, TIME]`, no algebraic equations.
#[test]
fn ex1_linear_ode_matches_hand_computation() {
    let models = match common::models_dir() {
        Some(m) => m,
        None => {
            eprintln!("corpus models not found; skipping");
            return;
        }
    };
    let path = models.join("Ex1.lisma");
    if !path.exists() {
        eprintln!("Ex1.lisma not found; skipping");
        return;
    }

    let artifact = compile_artifact(&std::fs::read_to_string(&path).unwrap(), "Ex1-hand");
    let abi = Abi::open(&artifact).expect("dlopen");

    // isma_initial(2.0): y(t0) = 1.0, TIME = t_start.
    let mut out = [f64::NAN; 2];
    unsafe { (abi.initial)(2.0, out.as_mut_ptr()) };
    assert_eq!(out[0], 1.0, "y(t0)");
    assert_eq!(out[1], 2.0, "TIME = t_start");

    // isma_rhs at TIME = 7.5, y = 2.0: y' = -100 * 2.0 = -200.0, TIME' = 1.
    let y = [2.0f64, 7.5];
    let mut rhs = [f64::NAN; 2];
    unsafe { (abi.rhs)(y.as_ptr(), rhs.as_mut_ptr()) };
    assert_eq!(rhs[0], -200.0, "y' = -100*y");
    assert_eq!(rhs[1], 1.0, "TIME' = 1");

    std::fs::remove_file(&artifact).ok();
}

/// The AE part and the DE's rhs visibility: `x' = a * 2.0; a = 3.0;` —
/// layout DEs `[x, TIME]`, AEs `[a]`; the flat rhs buffer is
/// `[de(2) | ae(1)]`. The AE part is computed first (calculateRhs order),
/// the DE reads it through the rhs fragment.
#[test]
fn ae_part_computed_first_and_de_sees_rhs_visibility() {
    let source = "x' = a * 2.0;\na = 3.0;\nx(t0) = 1.0;\n";
    let artifact = compile_artifact(source, "rhs-visibility");
    let abi = Abi::open(&artifact).expect("dlopen");

    assert_eq!(unsafe { (abi.de_count)() }, 2);
    assert_eq!(unsafe { (abi.ae_count)() }, 1);
    assert_eq!(abi.code(abi.de_code, 0), "x");
    assert_eq!(abi.code(abi.de_code, 1), lisma_hsm::TIME);
    assert_eq!(abi.code(abi.ae_code, 0), "a");

    // isma_rhs at any y: AE first → rhs[2] = 3.0; then the DE part →
    // rhs[0] = a * 2.0 = 6.0 (read through rhs visibility), rhs[1] = 1.0.
    let y = [5.0f64, 0.0];
    let mut rhs = [f64::NAN; 3];
    unsafe { (abi.rhs)(y.as_ptr(), rhs.as_mut_ptr()) };
    assert_eq!(rhs[0], 6.0, "x' = a * 2.0");
    assert_eq!(rhs[1], 1.0, "TIME' = 1");
    assert_eq!(rhs[2], 3.0, "a = 3.0");

    std::fs::remove_file(&artifact).ok();
}
