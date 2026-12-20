//! Model ABI v1 — the contract between native artifacts (lisma-backend-rust
//! cdylibs) and the native runner (Task 07). Finalized here; Tasks 05/06
//! emit, Task 07 consumes.
//!
//! # Export set
//!
//! ```text
//! u32         isma_abi_version()                          # returns ABI_VERSION
//! usize       isma_y_len()                                # state dimension (TIME slot included)
//! usize       isma_de_count()
//! usize       isma_ae_count()
//! const char* isma_de_code(usize i)                       # baked NUL-terminated name, i < de_count
//! const char* isma_ae_code(usize i)                       # baked NUL-terminated name, i < ae_count
//! void        isma_initial(f64 t_start, *mut f64 out)     # InitialStateProvider.initialState; TIME = t_start
//! void        isma_rhs(*const f64 y, *mut f64 rhs_out)    # rhs_out = [de(n_de) | ae(n_ae)]; AE part first,
//!                                                         # then DE part with rhs visibility (calculateRhs order)
//! i32         isma_check_transition(*mut f64 y)           # single-call JVM semantics (see below);
//!                                                         # returns the new state index, or -1 when none fired
//! usize       isma_event_count()                          # current state's guards × event functions
//! f64         isma_event(usize i, *const f64 y)           # event value; the library recomputes rhs internally
//! i32         isma_event_rule(usize i)                    # StepChoiceRule of the owning guard
//! ```
//!
//! `isma_check_transition` performs everything `HsmSimulationModel.checkTransitions`
//! does in one call: recompute the rhs from `y`, evaluate the current state's
//! guards, apply the transitions' initial-value setters to `y`, patch the
//! active equation set (calcmodel's `DaeSystemChangeSet.apply` slot semantics,
//! declaration-order indices→slots), and advance the current state. There is
//! no separate apply export and no change-set struct: nothing but the state
//! buffer crosses the boundary, exactly like the JVM runner's usage.
//!
//! # Calling conventions
//!
//! - Flat C ABI only: fixed-width integers, `usize` for sizes/indices,
//!   NUL-terminated `const char*` for baked strings. No structs or Rust types
//!   cross the boundary; artifacts must not panic across it.
//! - Runner-owned buffers: `y`, `out`, `rhs_out` point into runner-allocated
//!   memory; nothing is allocated across the boundary. `isma_de_code` /
//!   `isma_ae_code` return pointers into the artifact's data section
//!   (static lifetime).
//! - The rhs is recomputed *inside* `isma_check_transition` and `isma_event`
//!   because the JVM does (`calculateRhs(y)` at both points) and the
//!   runner-side rhs is stale by then — `y` has advanced since the last
//!   `isma_rhs`.
//! - One model per process; integration is single-threaded. The library may
//!   keep the active equation set, the current state and rhs scratch
//!   internally (documented as its private business).
//! - `abi_version` is checked by the runner at load; a mismatch is a hard
//!   error.
//! - All metadata (column names, counts) is baked into data sections — no
//!   serialized-HSM blob.
//! - Precondition: indices passed to `isma_de_code` / `isma_ae_code` /
//!   `isma_event` / `isma_event_rule` are below the corresponding counts.
//!   Violating it is undefined behavior (the runner never does).

/// The ABI version this crate describes. Artifacts export
/// `isma_abi_version()` returning this value; the runner rejects mismatches.
pub const ABI_VERSION: u32 = 1;

/// Right-hand-side layout — mirrors calcmodel's `DaeSystem` constants.
pub mod rhs {
    /// Number of right-hand-side fragments (differential, algebraic).
    pub const PART_COUNT: usize = 2;
    /// Index of the differential fragment.
    pub const DE_PART_IDX: usize = 0;
    /// Index of the algebraic fragment.
    pub const AE_PART_IDX: usize = 1;
}

/// A guard's step-choice rule — mirrors calcmodel's `StepChoiceRule`.
///
/// Known gap (documented): the JVM runner drops the rules — its events getter
/// flattens the current state's guards into one list and
/// [`EventCrossing`](crate::event_crossing::EventCrossing) picks the earliest
/// crossing. The native port keeps that behavior for parity; the export
/// exists so artifacts expose the model's actual rules (fidelity tests, and a
/// future exact `MAX` handling).
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum StepChoiceRule {
    /// No step choice.
    #[default]
    None = 0,
    /// Choose the minimum step among the group's events.
    Min = 1,
    /// Choose the maximum step among the group's events.
    Max = 2,
}
