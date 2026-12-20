//! The static method registry — the Rust-side replacement of the JVM's
//! `java.util.ServiceLoader` discovery (the native runner links the methods
//! statically; no dynamic loading in this crate).
//!
//! # Order: the JVM `--list-methods` emission order
//!
//! The JVM runner's `--list-methods` (cli `SimulationRunnerCli.kt:64`) prints
//! `IntegrationMethodLibraryLoader.load().getIntegrationMethodNames()`, and
//! `IntegrationMethodsLibrary.getIntegrationMethodNames()`
//! (lib-utils `IntegrationMethodsLibrary.kt:11`) returns
//! `methods.keys.sorted()` — the factory names in **lexicographic order**,
//! not ServiceLoader discovery order. This registry is therefore declared in
//! exactly that order, so the native `--list-methods` output is
//! byte-identical to the JVM's (the task doc leaves the order to the native
//! registry; matching the JVM's emission order is the stricter choice).
//!
//! Verified against (2026-12-20):
//! - `isma-solver/cli/src/main/kotlin/ru/nstu/isma/runner/SimulationRunnerCli.kt:63-65`
//! - `isma-solver/lib-utils/src/main/kotlin/ru/nstu/isma/next/integration/services/IntegrationMethodsLibrary.kt:11`
//! - the ten factory `name` strings (e.g. `lib/radau5/.../Radau5Method.kt:20`
//!   `override val name = "Radau 5"`).

use simulation_api::{IntegrationMethod, IntegrationMethodFactory};

use super::{
    EulerMethodFactory, ImplicitEulerMethodFactory, Mk22MethodFactory, Radau5MethodFactory,
    Rk23MethodFactory, Rk2MethodFactory, Rk31MethodFactory, Rk3MethodFactory,
    RkFehlbergMethodFactory, RkMersonMethodFactory,
};

/// The ten factories in the exact order the JVM `--list-methods` emits them
/// (lexicographic — see the module docs).
static FACTORIES: [&(dyn IntegrationMethodFactory + Sync); 10] = [
    &EulerMethodFactory,
    &ImplicitEulerMethodFactory,
    &Mk22MethodFactory,
    &Radau5MethodFactory,
    &Rk2MethodFactory,
    &Rk23MethodFactory,
    &Rk3MethodFactory,
    &Rk31MethodFactory,
    &RkFehlbergMethodFactory,
    &RkMersonMethodFactory,
];

/// The registered method names, in the exact order the JVM `--list-methods`
/// emits them (one per line on stdout).
pub fn method_names() -> impl Iterator<Item = &'static str> {
    FACTORIES.iter().map(|factory| factory.name())
}

/// Creates a fresh method instance for [name] — the JVM
/// `IntegrationMethodsLibrary.getIntegrationMethod(name)`; `None` for an
/// unknown name (the JVM throws `IllegalArgumentException("Unknown
/// integration method: $name")` — the caller formats the message).
pub fn create_method(name: &str) -> Option<Box<dyn IntegrationMethod>> {
    FACTORIES
        .iter()
        .find(|factory| factory.name() == name)
        .map(|factory| factory.create())
}
