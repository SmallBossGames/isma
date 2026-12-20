//! `simulation-runner-native` — the native twin of the JVM simulation
//! runner (`isma-solver/cli`'s `SimulationRunnerCli`).
//!
//! Accepts a compiled-model artifact (a Model ABI v1 cdylib produced by
//! lisma-backend-rust) and simulation parameters, runs the numerical
//! simulation through the statically registered methods, and streams the
//! result to stdout in the ISMA exchange binary format. The process stops on
//! SIGTERM/SIGINT (clean cancellation, exit 0).
//!
//! # Module map (Rust ← JVM counterpart)
//!
//! | Module | Counterpart |
//! |---|---|
//! | [`params`] | `RunnerParams` (arg parse, validation, defaults) |
//! | [`loader`] | — (new: the dlopen loader over the Model ABI v1) |
//! | [`layout`] | `ResultColumnLayout` (column names) |
//! | [`writer`] | `ResultWriter` (the exchange-format stream) |
//! | [`model`] | `HsmSimulationModel` over the ABI (`NativeModel`) |
//! | [`cancel`] | the shutdown-hook cancellation flag (signals) |
//! | [`runner`] | `SimulationRunner` (load → method → drive → stream) |
//!
//! # Contract notes (the JVM sources are the reference)
//!
//! - `--list-methods` is checked before parsing (`SimulationRunnerCli.kt:33`)
//!   and wins over every other argument; it prints the registry names, one
//!   per line, and exits 0.
//! - Failures print `simulation-runner: <message>` on stderr and exit 1
//!   (`SimulationRunnerCli.kt:68-71`).
//! - Success — and clean cancellation — exit 0 (`SimulationRunnerCli.kt:59`;
//!   the JVM's null-result path, `SimulationRunner.kt:33-34`).
//! - The JVM's slf4j "Running simulation: …" info log
//!   (`SimulationRunnerCli.kt:44-48`) is not mirrored: it is not part of the
//!   frozen stdout/stderr contract.

mod cancel;
mod layout;
mod loader;
mod model;
mod params;
mod runner;
mod writer;

#[cfg(test)]
mod mocks;

use params::RunnerParams;

fn main() {
    // Silence the default panic hook: every panic path in the runner is
    // wrapped (the per-export `boundary` and the outer `catch_unwind`), and
    // the caught payload is reported as the JVM-shaped `fail()` line — the
    // hook's location dump would pollute the frozen stderr contract.
    std::panic::set_hook(Box::new(|_| {}));

    let args: Vec<String> = std::env::args().skip(1).collect();

    // The JVM checks `--list-methods` before parsing (SimulationRunnerCli.kt:33-36):
    // it wins over any other argument and the run exits 0.
    if args.iter().any(|arg| arg == "--list-methods") {
        for name in simulation_methods::method_names() {
            println!("{name}");
        }
        return;
    }

    let params = match RunnerParams::parse(&args) {
        Ok(params) => params,
        Err(message) => fail(&message),
    };

    // Cancellation (the JVM shutdown hook, SimulationRunnerCli.kt:50-53):
    // SIGTERM/SIGINT flip the flag; the integration loop polls it per step,
    // stops cleanly, and the run exits 0 with a valid partial stream.
    cancel::install();

    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    if let Some(message) = runner::run(&params, &mut out) {
        fail(&message);
    }
    std::process::exit(0);
}

/// The JVM `fail()` (SimulationRunnerCli.kt:68-71): `simulation-runner:
/// <message>` on stderr, exit 1.
fn fail(message: &str) -> ! {
    eprintln!("simulation-runner: {message}");
    std::process::exit(1);
}
