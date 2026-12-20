//! Method feature flags — port of `MethodFeature` (isma-solver/api).
//!
//! The JVM models features as a `Set<MethodFeature>`; std-only Rust gets a
//! minimal bitflag struct (no external crate). Informational only: the JVM
//! runner does not gate on features — ported for fidelity.

/// The optional features an integration method may expose to the simulation
/// runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct MethodFeatures(u8);

impl MethodFeatures {
    /// The method adapts its step size to keep the local error under the
    /// target accuracy.
    pub const ACCURACY_CONTROL: Self = Self(1);
    /// The method limits its step size by a stability bound of the method.
    pub const STABILITY_CONTROL: Self = Self(2);
    /// The method detects event-function zero crossings within a step.
    pub const EVENT_DETECTION: Self = Self(4);

    /// The empty set.
    pub const fn empty() -> Self {
        Self(0)
    }

    /// The raw flag bits (diagnostics only).
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether `flag` is contained in this set.
    pub const fn contains(self, flag: Self) -> bool {
        self.0 & flag.0 == flag.0
    }

    /// Set union.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}
