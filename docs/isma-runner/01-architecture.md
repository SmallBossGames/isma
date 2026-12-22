# Architecture

The run pipeline of `simulation-runner-native`: from argv to the ISMA
exchange stream on stdout. The CLI contract itself (flags, exit codes, error
messages, the 12 ABI exports) is specified in
[06-native-runner.md](../isma-solver/06-native-runner.md) — this doc is the
implementation view.

## Workspace layout

```text
rust/isma-runner/                      cargo workspace (built from this repo)
└── crates/
    ├── simulation-api/                method traits + Model ABI v1 spec
    │   ├── abi.rs                     ABI v1: the 12 exports + calling conventions
    │   ├── method.rs                  IntegrationMethod / factory traits + BaseIntegrationMethod (the loop)
    │   ├── model.rs                   SimulationModel contract
    │   ├── params.rs                  IntegrationParams defaults
    │   ├── event_crossing.rs          shared event-crossing search
    │   ├── features.rs                MethodFeature
    │   └── tests/contract.rs          loop / params / ABI / event-crossing contract tests
    ├── simulation-methods/            shared RK framework + numeric core
    │   ├── rk/                        RK step framework (tableau, workspace, stability)
    │   ├── numerics/                  Newton/Jacobi/matrix/norms
    │   ├── jvm_math.rs                JVM `Math` parity helpers
    │   ├── methods/                   the ten methods + static registry
    │   ├── tests/                     numeric goldens + method ports
    │   └── src/tests/methods/         per-method amplification/order/stiffness suites
    └── simulation-runner/             the binary: simulation-runner-native
        ├── main.rs                    CLI entry, --list-methods, fail()
        ├── params.rs                  RunnerParams (JVM-shaped arg parse)
        ├── cancel.rs                  SIGTERM/SIGINT → cancellation flag
        ├── loader.rs                  dlopen loader over the Model ABI v1
        ├── model.rs                   NativeModel (ABI → SimulationModel) + boundary
        ├── layout.rs                  ResultColumnLayout (column names)
        ├── writer.rs                  ISMA exchange-format stream
        ├── runner.rs                  load → method → drive → stream
        ├── mocks.rs                   mock exports for unit tests (#[cfg(test)])
        └── tests/                     cli.rs + loader_fixtures.rs (rustc-compiled fixtures)
```

The producer side lives in the compiler workspace:
`rust/lisma/crates/lisma-backend-rust/` (HSM → Rust source → `rustc` →
cdylib; sibling of `lisma-backend-jvm`; see
[docs/lisma-compiler/03-backends.md](../lisma-compiler/03-backends.md)).

## Crate boundaries

The dependency direction is enforced by what each crate depends on:

- **`simulation-api`** — std-only by design: traits, the shared main loop,
  the event-crossing search, `IntegrationParams`, `MethodFeatures`, and the
  ABI spec (`abi.rs`). No numeric code, no loader code, no I/O beyond the
  `SimulationModel` trait the runner implements.
- **`simulation-methods`** — sees only `simulation-api`. Pure computation:
  the RK step framework, the numeric core (Newton, Jacobi, 2-D matrices,
  norms), `jvm_math` (JVM `Math` parity), the ten methods, the static
  registry. No `dlopen`, no signals, no stdout.
- **`simulation-runner`** — the only crate that touches the process world:
  `libloading` (`dlopen`/`dlsym`), `libc` (`sigaction`), stdout, and the
  exchange-format writer. It implements `SimulationModel` over the ABI
  exports (`NativeModel`) and links the methods statically (the JVM's
  `ServiceLoader` discovery becomes a `static` array).

## The run, step by step

`simulation-runner/src/main.rs` → `runner.rs::run`. The order of operations
mirrors the JVM `doRun` exactly, because it decides what reaches stdout on
failure:

1. **`--list-methods`** — checked before parsing (JVM `SimulationRunnerCli.kt:33`):
   prints the ten registry names, one per line, exits 0. It wins over every
   other argument.
2. **Parse** — `RunnerParams::parse` reproduces the JVM `CommandLine`
   consumption order and error messages (see
   [06#runner-cli-contract-mirror-of-the-jvm-runner](../isma-solver/06-native-runner.md#runner-cli-contract-mirror-of-the-jvm-runner)).
   The panic hook is silenced first (`set_hook(|_| {})`) so a panic reads as
   the JVM-shaped `fail()` line, never a Rust backtrace.
3. **Load** — `loader::load`: `dlopen` the artifact, resolve the full
   12-export set **once** into an `Exports` value (no per-call `dlsym`),
   then check the ABI invariants in order:
   `isma_abi_version()` must equal `1`; the baked `y_len` must equal
   `de_count` (the backend asserts this with its own ABI smoke test);
   equation codes are read once from the data section. A load failure
   returns before the writer exists — **no header on stdout**.
4. **Method** — `create_method(&params.method)` from the static registry;
   an unknown name fails (`Unknown integration method: <name>`) before any
   stream bytes.
5. **Writer** — column layout (`layout::column_names`: `TIME`, `DE_*`,
   `AE_*`, `f*`) then `NativeModel::new` → `ResultWriter::new`, which writes
   and **flushes** the header immediately (the JVM `ResultWriter`
   constructor), so a reader learns the column layout before the first row.
6. **Panic guard** — `catch_unwind { model.initialize(params.start);
   method.integrate(...) }`. `initialize` is `isma_initial` (the JVM
   evaluates `initialState(params.start)` inside the `try`); `integrate` is
   the method-owned loop below.
7. **Finish** — `model.finish()` flushes the writer (`finally {
   writer.close() }`; the close exception wins over the body's, mirrored by
   reporting the flush error first). A panic payload from step 6 is
   reported as a failed simulation — never a runner crash.

Exit: `None` → exit 0 (success **and** clean cancellation); `Some(message)`
→ `simulation-runner: <message>` on stderr, exit 1.

## The main loop (method-owned)

The loop lives in `simulation-api/src/method.rs::BaseIntegrationMethod`
(the JVM `AbstractIntegrationMethod` counterpart) — the method, not the
runner, owns it (same decision as the JVM solver; see
[01-overview.md](../isma-solver/01-overview.md#loop-placement-method-vs-runner)).
Per iteration:

1. `model.is_cancelled()` → return (clean stop, exit 0).
2. `model.check_transitions(&mut y)` — one `isma_check_transition(y)` call
   with single-call JVM semantics; on a state change: clear pending events,
   `on_transition`.
3. `pending_events.release(model, &y)` — re-check guards the transition may
   have invalidated.
4. `model.on_result_point(t, &y)` — one `isma_rhs` call, one writer row.
5. `h = min(h, t_end - t)`; `attempt_step(...)` (per-method step; explicit
   methods go through the RK framework — see
   [02-methods-internals.md](02-methods-internals.md)).
6. `assert!(advance > 0)` — a zero-advance step is a bug, not a retry.

After the loop: the terminal point at `t_end` is emitted (the loop stops
before emitting it).

## `NativeModel` — the ABI boundary

`simulation-runner/src/model.rs` implements `SimulationModel` over the
resolved exports:

- **Buffers pre-sized at construction** — state `y`, the `[de | ae]` rhs
  scratch, the row buffer `[t | y | ae | f]` (the JVM `row` allocation,
  reused), event scratch. The steady-state loop never allocates.
- **`evaluate_rhs` performs exactly one `isma_rhs` call**, copying only the
  DE part of the two-part output into the row's `f*` columns.
- **`on_result_point` performs exactly one `isma_rhs` call** (the JVM's
  `calculateRhs(y)` at the result point).
- **`check_transitions` is a single `isma_check_transition(y)` call** — the
  library recomputes rhs, evaluates guards, patches the active equation set
  and advances the state internally; the returned index maps to
  `(i, code)`, `-1` → no transition.
- **Events** go through `isma_event_count` / `isma_event` (the library
  recomputes rhs inside `isma_event`, as the JVM does).
- **`boundary(name, call)`** wraps every cross-boundary call in
  `catch_unwind`, converting an unwinding panic into a runner-side panic
  naming the export (`panic_message` formats it for `fail()`).

The runner never violates the ABI's index preconditions and never allocates
across the boundary — both invariants are listed in
[06#model-abi-v1](../isma-solver/06-native-runner.md#model-abi-v1).

## Cancellation

`cancel.rs` installs `sigaction` handlers (with `SA_RESTART`, so I/O is not
interrupted) for SIGTERM and SIGINT that flip a global `AtomicBool` — the
native twin of the JVM shutdown hook's `AtomicBoolean`. `NativeModel` polls
it (`is_cancelled`), the loop checks it per iteration (step 1 above), the
run stops cleanly and **exits 0 with a valid partial stream** (header +
complete rows, TIME monotone, run cut short). One model per process — the
ABI's single-threaded assumption — so a single static flag suffices.

## Performance invariants

The native chain exists for these (06 «Purpose»); they are enforced by
structure, not luck:

- **One FFI call per RHS evaluation** — `evaluate_rhs` /
  `on_result_point` each make exactly one `isma_rhs` call; exports are
  resolved once at load (no per-call `dlsym`).
- **Zero steady-state allocation** — all buffers pre-sized at construction;
  the RK framework reuses a caller-owned `RkWorkspace` (stage buffers,
  `y_next`, `f0`); the event-crossing interpolation scratch is allocated
  once per `find` call, not per bisection iteration.
- **No per-step overhead beyond the FFI call** — the loop does no I/O except
  the writer's buffered rows; cancellation is one relaxed atomic load.

## Test seams

- **`run_with_artifact`** — the driver over already-loaded artifact
  metadata; unit tests drive it with mock exports (`mocks.rs`,
  `#[cfg(test)]`) — no `dlopen`, no compiled artifacts.
- **Fixture artifacts** — the integration tests compile small LISMA-free
  Rust sources with `rustc` at test time (`tests/support/`; the pattern
  `lisma-backend-rust`'s ABI smoke test uses): varied ABI versions, counts,
  codes, bodies, missing exports. See [03-testing.md](03-testing.md).