//! The ten integration methods + the static registry (Task 04).
//!
//! One module per JVM method lib, ported verbatim — tableaus, error
//! estimates, stability specifications, step-control overrides, feature sets,
//! and factories. The JVM discovers the factories through
//! `java.util.ServiceLoader`; the native runner uses the const registry in
//! [`registry`], which declares them in the exact order the JVM
//! `--list-methods` emits (see the module docs there for the verified
//! source).
//!
//! # Module map (Rust ← JVM counterpart)
//!
//! | Rust module | JVM lib | Name (byte-identical) |
//! |---|---|---|
//! | [`euler`] | `lib/euler` | `Euler` |
//! | [`implicit_euler`] | `lib/implicit-euler` | `Implicit Euler` |
//! | [`mk22`] | `lib/mk22` | `MK 2-2` |
//! | [`radau5`] | `lib/radau5` | `Radau 5` |
//! | [`rk2`] | `lib/rk2` | `Runge-Kutta 2` |
//! | [`rk23`] | `lib/rk23` | `Runge-Kutta 2-3` |
//! | [`rk3`] | `lib/rk3` | `Runge-Kutta 3` |
//! | [`rk31`] | `lib/rk31` | `Runge-Kutta 3-1` |
//! | [`rkfehlberg`] | `lib/rkfehlberg` | `Runge-Kutta-Fehlberg` |
//! | [`rkmerson`] | `lib/rkmerson` | `Runge-Kutta-Merson` |
//!
//! The explicit family (euler, rk2, rk3, rk31, rkfehlberg, rkmerson) is the
//! shared [`crate::rk`] step framework over a const tableau; `rk23` overrides
//! the step control (the JVM `Rk23Method.runStep`); the implicit family
//! (implicit_euler, mk22, radau5) solves per-stage Newton systems.
//!
//! Known JVM quirks ported as-is (each documented at its port site):
//! the Merson stage-coupling shift ([`rkmerson`]), the dimensionally
//! inconsistent rk2 stability estimate ([`rk2`]), and the truncated
//! Fehlberg decimal weights ([`rkfehlberg`]).

pub mod registry;

mod euler;
mod implicit_euler;
mod mk22;
mod radau5;
mod rk2;
mod rk23;
mod rk3;
mod rk31;
mod rkfehlberg;
mod rkmerson;

pub use registry::{create_method, method_names};

pub use euler::{EulerMethod, EulerMethodFactory};
pub use implicit_euler::{ImplicitEulerMethod, ImplicitEulerMethodFactory};
pub use mk22::{Mk22Method, Mk22MethodFactory};
pub use radau5::{Radau5Method, Radau5MethodFactory};
pub use rk2::{Rk2Method, Rk2MethodFactory};
pub use rk23::{Rk23Method, Rk23MethodFactory};
pub use rk3::{Rk3Method, Rk3MethodFactory};
pub use rk31::{Rk31Method, Rk31MethodFactory};
pub use rkfehlberg::{RkFehlbergMethod, RkFehlbergMethodFactory};
pub use rkmerson::{RkMersonMethod, RkMersonMethodFactory};
