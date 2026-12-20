//! The dlopen loader over the Model ABI v1 — the loader boundary of
//! `simulation-runner-native`. `libloading` lives in this crate only
//! (simulation-api/simulation-methods stay pure computation).
//!
//! The artifact is `dlopen`ed, the full 12-export set is resolved once into
//! an [`Exports`] value (no per-call `dlsym`), and the ABI invariants are
//! checked at load:
//!
//! - `isma_abi_version()` must return [`ABI_VERSION`](simulation_api::abi::ABI_VERSION)
//!   (a mismatch is a hard error — the ABI spec's calling conventions);
//! - every required export must resolve (a missing symbol is a hard error);
//! - `y_len` must equal `de_count`: the state vector is indexed by the
//!   differential equations (the TIME slot included — the backend bakes
//!   `Y_LEN = DE_COUNT`, asserted by lisma-backend-rust's ABI smoke).
//!
//! The baked metadata (`de_code`/`ae_code` names) is read once here into
//! plain strings — the runner's only view of the artifact beyond the exports.

use std::ffi::CStr;
use std::os::raw::c_char;
use std::path::Path;

use libloading::Library;
use simulation_api::abi::ABI_VERSION;

/// The resolved Model ABI v1 export set — the signatures are the frozen ones
/// (simulation-api `abi.rs`). Stored as plain (`Copy`, `'static`) function
/// pointers, dereferenced out of their `Symbol`s, so no borrow ties them to
/// the `Library`; every call site is `unsafe` per the ABI.
#[derive(Clone, Copy)]
pub struct Exports {
    /// `u32 isma_abi_version()`.
    pub abi_version: unsafe extern "C" fn() -> u32,
    /// `usize isma_y_len()`.
    pub y_len: unsafe extern "C" fn() -> usize,
    /// `usize isma_de_count()`.
    pub de_count: unsafe extern "C" fn() -> usize,
    /// `usize isma_ae_count()`.
    pub ae_count: unsafe extern "C" fn() -> usize,
    /// `const char* isma_de_code(usize)` — baked NUL-terminated, `i < de_count`.
    pub de_code: unsafe extern "C" fn(usize) -> *const c_char,
    /// `const char* isma_ae_code(usize)` — baked NUL-terminated, `i < ae_count`.
    pub ae_code: unsafe extern "C" fn(usize) -> *const c_char,
    /// `void isma_initial(f64 t_start, *mut f64 out)`.
    pub initial: unsafe extern "C" fn(f64, *mut f64),
    /// `void isma_rhs(*const f64 y, *mut f64 rhs_out)`.
    pub rhs: unsafe extern "C" fn(*const f64, *mut f64),
    /// `i32 isma_check_transition(*mut f64 y)`.
    pub check_transition: unsafe extern "C" fn(*mut f64) -> i32,
    /// `usize isma_event_count()`.
    pub event_count: unsafe extern "C" fn() -> usize,
    /// `f64 isma_event(usize i, *const f64 y)`.
    pub event: unsafe extern "C" fn(usize, *const f64) -> f64,
    /// `i32 isma_event_rule(usize i)`.
    ///
    /// Resolved because the export set is frozen, but never called: the JVM
    /// runner drops the step-choice rules (its events getter flattens the
    /// guards into one list — the [`EventCrossing`](simulation_api::event_crossing::EventCrossing)
    /// parity note in `abi.rs`), and the native port keeps that behavior.
    #[allow(dead_code)]
    pub event_rule: unsafe extern "C" fn(usize) -> i32,
}

/// The artifact's baked metadata — everything the runner uses beyond the
/// exports (column names derive from the codes).
pub struct ArtifactInfo {
    /// The resolved export set.
    pub exports: Exports,
    /// The differential-equation count (== `y_len`, the state dimension).
    pub de_count: usize,
    /// The algebraic-equation count.
    pub ae_count: usize,
    /// The baked DE codes, declaration order (the `DE_<i>-<code>` columns).
    pub de_codes: Vec<String>,
    /// The baked AE codes, declaration order (the `AE_<i>-<code>` columns).
    pub ae_codes: Vec<String>,
}

/// A loaded artifact: the metadata plus the `Library` keeping the mappings
/// alive (never read — the function pointers outlive it independently).
pub struct LoadedArtifact {
    /// The resolved metadata.
    pub info: ArtifactInfo,
    _lib: Library,
}

/// Loads `path` and resolves the full export set — a missing export, an ABI
/// mismatch, or a `y_len`/`de_count` inconsistency is a hard error (the
/// caller turns it into `simulation-runner: <message>` + exit 1).
pub fn load(path: &Path) -> Result<LoadedArtifact, String> {
    // Safety: the signatures in `Exports` are the frozen Model ABI v1 ones;
    // the artifact must be a cdylib compiled against them (the backend's
    // emitted source). Every dereferenced symbol is called only with the
    // ABI's preconditions (index bounds, runner-owned buffers).
    unsafe {
        let lib = Library::new(path).map_err(|e| format!("dlopen {}: {e}", path.display()))?;
        macro_rules! resolve {
            ($name:literal) => {
                *lib.get($name)
                    .map_err(|e| format!("dlsym {} from {}: {e}", $name, path.display()))?
            };
        }
        let exports = Exports {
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
        };

        let version = (exports.abi_version)();
        if version != ABI_VERSION {
            return Err(format!(
                "ABI version mismatch: artifact reports {version}, expected {ABI_VERSION}"
            ));
        }

        let de_count = (exports.de_count)();
        let ae_count = (exports.ae_count)();
        let y_len = (exports.y_len)();
        if y_len != de_count {
            return Err(format!(
                "artifact y_len {y_len} does not match de_count {de_count}"
            ));
        }

        let de_codes = read_codes(exports.de_code, de_count, path)?;
        let ae_codes = read_codes(exports.ae_code, ae_count, path)?;
        Ok(LoadedArtifact {
            info: ArtifactInfo {
                exports,
                de_count,
                ae_count,
                de_codes,
                ae_codes,
            },
            _lib: lib,
        })
    }
}

/// Reads the `count` baked NUL-terminated codes of one list.
fn read_codes(
    which: unsafe extern "C" fn(usize) -> *const c_char,
    count: usize,
    path: &Path,
) -> Result<Vec<String>, String> {
    (0..count)
        .map(|index| {
            // Safety: the index is below the count (the loop bound) and the
            // returned pointer is a baked NUL-terminated static string.
            unsafe { CStr::from_ptr(which(index)) }
                .to_str()
                .map_err(|e| {
                    format!(
                        "{}: baked code {index} is not valid UTF-8: {e}",
                        path.display()
                    )
                })
                .map(str::to_owned)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::load;

    #[test]
    fn garbage_file_is_a_dlopen_failure() {
        static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "simulation-runner-loader-test-{}-{}.bin",
            std::process::id(),
            COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::write(&path, b"not an elf").expect("write temp file");
        let result = load(&path);
        std::fs::remove_file(&path).ok();
        let Err(message) = result else {
            panic!("garbage is not a loadable artifact");
        };
        assert!(message.starts_with("dlopen "), "{message}");
        assert!(message.contains(&path.display().to_string()), "{message}");
    }
}
