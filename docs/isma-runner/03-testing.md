# Testing

What the cargo suites pin, suite by suite. Run everything with:

```bash
(cd rust/isma-runner && cargo test --release)
```

The cross-method / cross-backend agreement gates live in the Gradle
`e2e-tests` module (native lane `NativeModelsE2eTest`) and are documented
in [06-native-runner.md#verification](../isma-solver/06-native-runner.md#verification)
— not here. The unit-test seams (`run_with_artifact` + mock exports;
rustc-compiled fixture artifacts) are described in
[01-architecture.md#test-seams](01-architecture.md#test-seams).

## `simulation-api` — `tests/contract.rs`

The contract every method and the runner rely on, against a mock model and
a mock step:

| Test | Pins |
|---|---|
| `params_defaults_mirror_runner_params` | `IntegrationParams` defaults match the runner's CLI defaults |
| `method_feature_flags_behave_like_sets` | `MethodFeatures` bit-flag semantics |
| `abi_constants_are_pinned` | `ABI_VERSION = 1`, `StepChoiceRule` discriminants (NONE=0, MIN=1, MAX=2) |
| `loop_emits_points_with_terminal_and_clamps_to_end` | Main-loop emission order, terminal point at `t_end`, `h` clamp |
| `cancellation_stops_without_terminal_point` | Cancellation returns without emitting the terminal point |
| `transition_applies_setters_before_first_point_and_notifies_once` | Transition applies before the first result point; `on_transition` fires once |
| `crossing_is_refined_by_bisection` | Event bisection precision |
| `degenerate_crossing_is_not_reported` | The epsilon skip (the `stickSlip2` deadlock fix) |
| `pending_events_are_marked_skipped_and_released` | Pending-event lifecycle: mark → transition clear → release re-check |
| `min_step_scales_with_initial_step` | `min_step` = initial step · 1e-6 |
| `factory_smoke_and_object_safety` | `dyn IntegrationMethod` / `dyn SimulationModel` object safety; factory smoke |

## `simulation-methods` — numeric core (`src/tests/`)

| Suite | Pins |
|---|---|
| `tableau.rs` | One-step amplification goldens vs independently transcribed published tables (RK4, Merson JVM tableau R(0.5) = `1.640046296296296` vs published `1.6486545138888888`, Fehlberg); tableau shape consistency; global-error log₂ orders (RK4 order 4; Merson JVM tableau order 2) |
| `step_control.rs` | Accuracy shrink formula, growth clamp `[0.2, 5.0]`, disabled-control pass-through, feature derivation from tableau, **workspace reuse without reallocation**, full integration to end + event truncation |
| `stability.rs` | Stability bound limits the next step; zero estimate leaves it unlimited; the flag gates the bound; **the `rk2` estimate formula matches the JVM and crushes the step end-to-end** (the dimensional quirk, pinned) |
| `newton.rs` | FD Jacobian machine-exactness on linear systems (2×2, 3×3), nonlinear 2×2, `t` threading; Newton convergence 1-D/2-D/3-D, pivoted solve, far start (the shared solver has no iteration cap) |
| `norms.rs` | `zero_safety_norm` scaled max + custom scale |
| `matrix2d.rs` | LU solve, inverse, Kronecker product |

## `simulation-methods` — method ports (`src/tests/methods/`)

One suite per family, all against hand-computed references:

- **`explicit.rs`** — one-step amplification goldens for all seven explicit
  methods (Euler, RK2, RK3, RK31, Fehlberg, Merson, RK2-3); measured
  convergence orders pinning the quirks: Euler 1, RK2 2, RK3 3, RK31 3,
  Fehlberg 4–5, **Merson order 2 (not 5), RK2-3 order 2 despite declared 3**;
  RK2-3 truncates at the event.
- **`implicit.rs`** — Implicit Euler + MK 2-2: amplification goldens,
  orders 1/2, **stiff-linear survival** (the methods that justify their
  existence), event truncation.
- **`radau5.rs`** — amplification golden, **order ~5 convergence**, stiff
  survival (fixed-step) + adaptive stiff run, event truncation, and
  **Newton-cap exhaustion panics** with the JVM's exact message (the
  designed failure handoff).
- **`registry.rs`** — the ten names in JVM `--list-methods` order; every
  factory creates a working method; unknown names rejected (case-sensitive);
  feature sets match the JVM declarations.

## `simulation-runner` — unit tests

| Module | Pins |
|---|---|
| `params.rs` | JVM defaults, all options/flags, **missing-required reported in JVM set order**, unknown option / unexpected argument, trailing-option missing value, value-option consumes the next argument unconditionally, non-positive step (incl. NaN) rejected, numeric errors carry the JVM message and order, repeated option keeps the last value, `IntegrationParams` mapping |
| `writer.rs` | **Golden header/row bytes** (hand-computed big-endian), header flushed before the first row, rows buffer until the 8 KiB fills, NaN/−0.0 keep their bits, empty row writes nothing |
| `layout.rs` | Column names follow the frozen layout (`TIME`, `DE_*`, `AE_*`, `f*`); no-AE case; column count = row width |
| `model.rs` | `initialize` fills the initial state; `evaluate_rhs` is **exactly one `isma_rhs` call** copying only the DE part; `check_transitions` maps the returned index; events pass through; result point writes the frozen row layout; **`boundary` converts a panicking cross-boundary call** |
| `loader.rs` | Garbage file is a `dlopen` failure |
| `runner.rs` | Euler run streams the exact hand-computed rows; **unknown method fails before any stream bytes**; nonexistent model fails with the `dlopen` message — all via mock exports (`run_with_artifact`, no `dlopen`) |

## `simulation-runner` — integration tests (`tests/`)

Fixture artifacts are small Rust sources compiled at test time with `rustc`
(`tests/support/`; the pattern `lisma-backend-rust`'s ABI smoke test uses):
varied ABI versions, counts, equation codes, RHS bodies, missing exports.
The harness parses the exchange stream (`parse_stream`) and drives signals
(`send_signal`).

| Suite | Pins |
|---|---|
| `cli.rs::list_methods_prints_the_frozen_ten_names` | Byte-identical JVM `--list-methods` output |
| `cli.rs::list_methods_wins_over_every_other_argument` | The pre-parse intercept |
| `cli.rs::euler_fixture_streams_the_hand_computed_run` | A full run end-to-end: header + rows, float accumulation of `TIME` pinned exactly |
| `cli.rs::unknown_method_fails_with_the_jvm_message_and_no_stream` | `simulation-runner: Unknown integration method: …`, empty stdout |
| `cli.rs::argument_errors_mirror_the_jvm_fail_shape` | Usage errors → `fail()` shape, no stream bytes |
| `cli.rs::radau_newton_divergence_is_a_failed_simulation_not_a_crash` | The Radau 5 panic handoff: exit 1, JVM-shaped stderr, **valid partial stream** (header + first result point) |
| `cli.rs::sigterm_mid_run_exits_zero_with_a_valid_partial_stream` / `sigint_…` | Cancellation mid-run: exit 0, valid partial stream (header + complete rows, TIME monotone, cut short) |
| `loader_fixtures.rs::garbage_file_is_a_dlopen_failure` | `dlopen <path>: <os error>` |
| `loader_fixtures.rs::abi_version_mismatch_is_a_clear_error` | Fixture reports ABI 2 → `ABI version mismatch: artifact reports 2, expected 1` |
| `loader_fixtures.rs::missing_export_is_a_dlsym_error` | Fixture missing `isma_event_rule` → `dlsym …` message |
| `loader_fixtures.rs::y_len_de_count_mismatch_is_rejected` | `artifact y_len <n> does not match de_count <m>` |

Every loader-error fixture asserts exit 1 and **no stdout bytes** — the
writer does not exist yet at failure time.

## What is not here

The agreement gates — 36-model corpus × 10 methods cross-method agreement,
JVM↔native cross-backend pooling under the median rule, and the e2e
cancellation gate — live in `e2e-tests` (`NativeModelsE2eTest`, Gradle) and
are specified in
[06-native-runner.md#verification](../isma-solver/06-native-runner.md#verification).