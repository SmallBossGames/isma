//! ABI smoke — the native artifact contract, end to end.
//!
//! Every corpus model (all 36, single-state and hybrid alike) is compiled
//! through the full Rust chain (parse → translate → FDM-if-PDE → backend →
//! `rustc`) and the emitted cdylib is `dlopen`ed (libloading — the test-only
//! loader boundary; the native runner owns the production one). Each artifact
//! must satisfy the Model ABI v1 (`simulation-api/src/abi.rs`):
//!
//! - `isma_abi_version()` == 1;
//! - the export set resolves (all 12 symbols);
//! - `isma_y_len` / `isma_de_count` / `isma_ae_count` match the IR;
//! - `isma_de_code` / `isma_ae_code` return the baked codes in declaration
//!   order (the `DE_<i>-<code>` / `AE_<i>-<code>` column layout);
//! - `isma_initial(t0)` matches the IR's initial conditions (TIME = t0);
//! - `isma_rhs` bakes `TIME' = 1` (the TIME slot of the rhs is 1 for any y);
//! - single-state models (the trivial automaton) keep the inert behavior:
//!   `check_transition` → −1, zero events.
//!
//! The hybrid machinery gets dedicated hand-driven smokes below: a synthetic
//! `y` crossing a guard (state advance + in-place setters + swapped rhs), the
//! per-state event counts/rules/values (current-state semantics), and the
//! setter-application order the JVM runner uses (setter writes a value a
//! swapped equation then reads; multi-setter iteration order).
//!
//! Hand-computed numerics (the task doc's linear-ODE scenario, the AE /
//! rhs-visibility case, and the hybrid transition/event/order cases) pin the
//! values, not just the shape.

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
/// `lib` keeps the mapping alive (never read). `event`/`event_rule` are
/// driven by the dedicated hybrid event smoke below; the single-state corpus
/// loop only observes the trivial automaton's empty event list.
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

/// Whether the model is the trivial automaton: the initial state alone — no
/// other states, no transitions, no pseudo states (the single-state case the
/// hybrid machinery emits inertly).
fn is_trivial_automaton(hsm: &lisma_hsm::Hsm) -> bool {
    let automata = hsm.automata();
    automata
        .states()
        .values()
        .all(|state| state.code() == lisma_hsm::INIT_STATE)
        && automata.transactions().is_empty()
        && automata.get_all_pseudo_states().is_empty()
}

/// The IR-derived expectations of a model's initial (global) equation set:
/// DE codes, AE codes (declaration order) and the initial conditions
/// (TIME → `t_start`, the rest → the IR's baked values).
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

/// Every corpus model (all 36, single-state and hybrid alike) compiles
/// through `rustc` and passes the ABI smoke.
#[test]
fn corpus_models_pass_the_abi_smoke() {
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
    let total = paths.len();

    let mut checked = 0;
    for path in paths {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let source = std::fs::read_to_string(&path).unwrap();
        let hsm = common::compile_to_hsm(&source)
            .unwrap_or_else(|e| panic!("{name}: full chain failed: {e}"));
        let trivial = is_trivial_automaton(&hsm);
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

        // check_transition must be well-defined (no panic). The trivial
        // automaton (single state, no guards/events) fires nothing: -1 and
        // zero events. For a hybrid model, whether a guard holds at y = 1.0
        // is model-dependent — the dedicated transition smoke below pins the
        // value, so only the call itself is required here.
        let new_state = unsafe { (abi.check_transition)(y.as_mut_ptr()) };
        if trivial {
            assert_eq!(new_state, -1, "{name}: check_transition");
            assert_eq!(unsafe { (abi.event_count)() }, 0, "{name}: event_count");
        }

        std::fs::remove_file(&artifact).ok();
        checked += 1;
    }
    assert_eq!(
        checked, total,
        "not every corpus model passed the ABI smoke"
    );
    eprintln!("ABI smoke passed for {checked} corpus models");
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

/// The index of the DE whose baked code is `code` (queried from the
/// artifact, so the tests do not depend on the declaration-order layout).
fn de_index(abi: &Abi, code: &str) -> usize {
    for index in 0..unsafe { (abi.de_count)() } {
        if abi.code(abi.de_code, index) == code {
            return index;
        }
    }
    panic!("no DE with code {code}");
}

/// Transition smoke (dlopen-driven): a synthetic `y` crosses a guard →
/// `check_transition` returns the new state's index, the initial-value
/// setter is applied to `y` in place, and `isma_rhs` afterwards reflects the
/// swapped equation set.
///
/// Model: `v' = -9.81; y' = v;` (init), state `flip` (guard `v > 0`) with
/// the overrides `v' = 100.0; y' = v;` and the setter `set v = -v`. The
/// setter writes `v = -5.0`; the swapped equation `y' = v` then reads it.
#[test]
fn transition_smoke_setters_and_swapped_equations() {
    let source = "v' = -9.81;\ny' = v;\n\nstate flip (v > 0){\n  v' = 100.0;\n  y' = v;\n  set v = -v;\n} from init;\n";
    let artifact = compile_artifact(source, "transition-smoke");
    let abi = Abi::open(&artifact).expect("dlopen");

    let v = de_index(&abi, "v");
    let y = de_index(&abi, "y");
    let time = de_index(&abi, lisma_hsm::TIME);

    // Synthetic state: v = 5.0 (the guard `v > 0` holds), y = 10.0.
    let mut y_buf = vec![0.0; unsafe { (abi.y_len)() }];
    y_buf[v] = 5.0;
    y_buf[y] = 10.0;

    // The guard fires: init → flip (state 1). The setter `set v = -v` is
    // applied to the caller's buffer in place (v: 5.0 → -5.0); the equation
    // set is patched.
    let new_state = unsafe { (abi.check_transition)(y_buf.as_mut_ptr()) };
    assert_eq!(new_state, 1, "check_transition returns the new state index");
    assert_eq!(y_buf[v], -5.0, "setter `set v = -v` applied to y in place");

    // isma_rhs now reflects the swapped equation set: v' = 100.0 (the flip
    // state's override, not init's -9.81) and y' = v = -5.0 (the swapped
    // equation reads the setter-written v — it would be 5.0 had the setter
    // not been applied). TIME' = 1.
    let mut rhs = vec![f64::NAN; unsafe { (abi.de_count)() } + unsafe { (abi.ae_count)() }];
    unsafe { (abi.rhs)(y_buf.as_ptr(), rhs.as_mut_ptr()) };
    assert_eq!(rhs[v], 100.0, "v' = 100.0 (the swapped equation)");
    assert_eq!(rhs[y], -5.0, "y' = v reads the setter-written v");
    assert_eq!(rhs[time], 1.0, "TIME' = 1");

    std::fs::remove_file(&artifact).ok();
}

/// Event smoke: per-state event counts/rules/functions and event values at
/// hand-computed points; after a transition the current state's events
/// change — exactly as `hybridSystem.currentState.guards` does.
///
/// Model: `x' = 1.0; z' = 1.0;` (init), state `st1` (guard `x < 2.0 &&
/// z < 3.0`) from init. The init state owns the guard's two event functions
/// (`2.0 - x` and `3.0 - z`; the `&&` guard's group operator is the De
/// Morgan OR → the MIN rule = 1). st1 has no outgoing transitions → zero
/// events.
#[test]
fn event_smoke_per_state_counts_rules_and_values() {
    let source = "x' = 1.0;\nz' = 1.0;\n\nstate st1 (x < 2.0 && z < 3.0){\n} from init;\n";
    let artifact = compile_artifact(source, "event-smoke");
    let abi = Abi::open(&artifact).expect("dlopen");

    let x = de_index(&abi, "x");
    let z = de_index(&abi, "z");

    // The initial state (init) owns the guard's two event functions.
    assert_eq!(
        unsafe { (abi.event_count)() },
        2,
        "init has 2 event functions"
    );
    // The `&&` guard's group operator is the De Morgan OR → MIN = 1.
    assert_eq!(unsafe { (abi.event_rule)(0) }, 1, "event 0 rule = MIN");
    assert_eq!(unsafe { (abi.event_rule)(1) }, 1, "event 1 rule = MIN");

    // Hand-computed event values at x = 0.5, z = 1.0:
    //   event 0 = 2.0 - x = 1.5   (the guard atom `x < 2.0`)
    //   event 1 = 3.0 - z = 2.0   (the guard atom `z < 3.0`)
    let mut y = vec![0.0; unsafe { (abi.y_len)() }];
    y[x] = 0.5;
    y[z] = 1.0;
    assert_eq!(
        unsafe { (abi.event)(0, y.as_ptr()) },
        1.5,
        "event 0 = 2.0 - x"
    );
    assert_eq!(
        unsafe { (abi.event)(1, y.as_ptr()) },
        2.0,
        "event 1 = 3.0 - z"
    );

    // The guard holds (x = 0.5 < 2.0 && z = 1.0 < 3.0) → init → st1. st1
    // has no outgoing transitions, so its (empty) guard list is now the
    // current state's: zero events.
    let new_state = unsafe { (abi.check_transition)(y.as_mut_ptr()) };
    assert_eq!(new_state, 1, "the guard fires: init → st1");
    assert_eq!(
        unsafe { (abi.event_count)() },
        0,
        "st1 has no events (current-state semantics)"
    );

    std::fs::remove_file(&artifact).ok();
}

/// Setter-application order — the JVM's order, not the intuitive one.
///
/// Part 1 (a setter writes a value a swapped equation then reads) is pinned
/// by the transition smoke above: `HsmSimulationModel.checkTransitions`
/// applies the setters to `y` in place, *then* patches the equation set, so
/// the newly active `y' = v` observes the setter's `-5.0`.
///
/// Part 2 (multi-setter iteration order): the JVM runner iterates
/// `changeSet.initialValueSetters` — a `HashMap<Integer, _>` — which for the
/// small, dense y indices of a real model is ascending by index. The
/// lower-indexed setter runs first and sees the *old* value of the
/// higher-indexed variable; the "intuitive" dependency order would run the
/// writer first and see the new value.
///
/// Model: `x' = 1.0; z' = 1.0;` (z(t0) = 3.0), state `swap` (guard `z >
/// -100`, always true) with the setters `set x = z * 2.0` and `set z = 7.0`
/// (x has the lower y index). The JVM order runs `set x` first (x = 3.0 *
/// 2.0 = 6.0, reading the old z), then `set z` (z = 7.0). The dependency
/// order would give x = 14.0.
#[test]
fn setter_application_order_matches_jvm() {
    let source = "x' = 1.0;\nz' = 1.0;\nz(t0) = 3.0;\n\nstate swap (z > -100){\n  set x = z * 2.0;\n  set z = 7.0;\n} from init;\n";
    let artifact = compile_artifact(source, "setter-order");
    let abi = Abi::open(&artifact).expect("dlopen");

    let x = de_index(&abi, "x");
    let z = de_index(&abi, "z");
    assert!(x < z, "x has the lower y index than z");

    let mut y = vec![0.0; unsafe { (abi.y_len)() }];
    y[x] = 0.0;
    y[z] = 3.0;

    let new_state = unsafe { (abi.check_transition)(y.as_mut_ptr()) };
    assert_eq!(new_state, 1, "the guard fires: init → swap");

    // The JVM's ascending-index order: `set x` (the lower y index) runs
    // first and reads the OLD z = 3.0 → x = 6.0; then `set z` → z = 7.0.
    // The intuitive dependency order would run `set z` first and give
    // x = 7.0 * 2.0 = 14.0.
    assert_eq!(y[x], 6.0, "set x reads the old z (the JVM ascending order)");
    assert_eq!(y[z], 7.0, "set z applied");

    std::fs::remove_file(&artifact).ok();
}
