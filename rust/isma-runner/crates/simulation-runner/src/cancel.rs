//! Cancellation — the native mirror of the JVM runner's shutdown-hook flag.
//!
//! The JVM (`SimulationRunnerCli.kt:50-53`) installs a shutdown hook that
//! flips an `AtomicBoolean` when SIGTERM/SIGINT triggers JVM shutdown; the
//! integration loop polls it on every step (`BaseIntegrationMethod.integrate`
//! → `SimulationModel.isCancelled`) and stops cleanly — the run returns null
//! (`SimulationRunner.kt:33-34`) and the process exits 0 with a valid
//! partial stream.
//!
//! The native twin: `sigaction` handlers for SIGTERM and SIGINT set a global
//! `AtomicBool` (one model per process — the ABI's single-threaded
//! assumption); the model loop polls [`is_cancelled`]. `SA_RESTART` keeps
//! interrupted syscalls (the stdout writes) restarting, so the clean stop
//! flushes everything.

use std::sync::atomic::{AtomicBool, Ordering};

/// The cancellation flag — set by the signal handlers, polled by the model.
static CANCELLED: AtomicBool = AtomicBool::new(false);

/// True when a SIGTERM/SIGINT has been received — the model's
/// `is_cancelled` (the JVM `cancelled::get` polling).
pub fn is_cancelled() -> bool {
    CANCELLED.load(Ordering::Relaxed)
}

/// Installs the SIGTERM/SIGINT handlers — the JVM shutdown-hook equivalent.
pub fn install() {
    // Safety: `sigaction` with a zeroed action plus the handler pointer is
    // the documented usage; `sighandler_t` is the raw handler type on glibc.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_signal as *const () as usize;
        action.sa_flags = libc::SA_RESTART;
        for signal in [libc::SIGTERM, libc::SIGINT] {
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

/// The handler: flip the flag and return — the loop stops on its own.
extern "C" fn on_signal(_signal: libc::c_int) {
    CANCELLED.store(true, Ordering::Relaxed);
}
