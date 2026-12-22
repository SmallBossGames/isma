# isma-runner

The native simulation runner: a cargo workspace at
[`rust/isma-runner/`](../../rust/isma-runner/) shipping one binary —
`simulation-runner-native`, the native twin of the JVM simulation runner
([`simulation-runner-cli`](../isma-solver/05-cli-and-verification.md)). It
loads a compiled model artifact — a Model-ABI-v1 cdylib produced by
`lisma-compiler-cli --target native`
([`rust/lisma/crates/lisma-backend-rust`](../../rust/lisma/crates/lisma-backend-rust/)
— see [docs/lisma-compiler/03-backends.md](../lisma-compiler/03-backends.md)) —
runs the numerical simulation through statically registered integration
methods, and streams the result to stdout in the ISMA exchange binary format.

The CLI contract mirrors the JVM runner's: same flags, same stdout format,
same exit codes; only `--model` differs (a native cdylib instead of a
`.class`). The frozen contract reference — flags table, exchange format,
error mapping, the 12 ABI exports, cancellation semantics — is
[docs/isma-solver/06-native-runner.md](../isma-solver/06-native-runner.md);
this directory documents the workspace itself and never restates that
contract. The motivation is per-step overhead and process-start cost: one
FFI call per RHS evaluation (vs one virtual call per equation on the JVM
side), runner-owned state buffers, zero steady-state allocation in the loop,
no JIT warmup and no GC pauses for short runs.

```bash
(cd rust/isma-runner && cargo build --release)   # -> target/release/simulation-runner-native
(cd rust/isma-runner && cargo test --release)    # contract + numeric + method + CLI tests
```

The workspace is **not** a git submodule and is **not** built by the root
Gradle build. The bundle (`.ci-cd/build-bundle.sh` / `.ps1`) cargo-builds it
and stages `build/bundle/simulation-runner-native-app/bin/simulation-runner-native`;
the launchers wire `ISMA_RUNNER_NATIVE` (the tool name the UI resolves) and
`ISMA_RUNNER_NATIVE_CLI` (the e2e native-lane locator). See `AGENTS.md`
«Bundle».

## Workspace

| Crate | Role | Depends on |
|---|---|---|
| `simulation-api` | Method traits + the shared main loop (`BaseIntegrationMethod`) + event-crossing search + the Model ABI v1 spec (`src/abi.rs`); std-only by design — no numeric code, no loader code | — |
| `simulation-methods` | Shared RK step framework, numeric core (Newton/Jacobi/matrix/norms), JVM `Math` parity helpers, the ten integration methods + the static registry | `simulation-api` |
| `simulation-runner` | The binary: dlopen loader over the model cdylib, `NativeModel`, ISMA exchange writer, CLI, SIGTERM/SIGINT cancellation | `simulation-api`, `simulation-methods`, `libloading`, `libc` |

The dependency direction is the layering enforcement: the contract crate
depends on nothing; the methods crate sees only the contract; the loader
boundary (`libloading`) and signal interception (`libc`) live in the runner
bin only, so `simulation-api` and `simulation-methods` stay pure computation.

```mermaid
flowchart TD
    RUN["simulation-runner<br/>bin: simulation-runner-native"]
    M["simulation-methods<br/>RK framework + ten methods + registry"]
    A["simulation-api<br/>traits + main loop + ABI spec"]
    LD["libloading / libc"]
    RUN --> M
    RUN --> A
    RUN --> LD
    M --> A
```

## How a run works

```mermaid
flowchart TD
    CLI["argv"] --> LM{"--list-methods?"}
    LM -->|yes| LIST["print the ten registry names, exit 0"]
    LM -->|no| PARSE["RunnerParams::parse<br/>JVM-shaped errors"]
    PARSE --> LOAD["dlopen + resolve the 12 ABI exports<br/>version / y_len checks"]
    LOAD --> METHOD["create_method (static registry)"]
    METHOD --> WRITER["ResultWriter — header flushed to stdout"]
    WRITER --> LOOP["BaseIntegrationMethod.integrate<br/>owns the loop"]
    LOOP --> CANCEL{"cancelled?"}
    CANCEL -->|yes| FIN["flush, exit 0"]
    CANCEL -->|no| STEP["transitions -> result point -> attempt_step<br/>(stages, accuracy retry, event search)"]
    STEP --> ROWS["writer rows (BufWriter 8 KiB)"]
    ROWS --> CANCEL
    FIN --> OK["exit 0"]
```

1. **CLI** — `--list-methods` is intercepted before parsing (it wins over
   every other argument and over `--help`); otherwise `RunnerParams::parse`
   reproduces the JVM's `CommandLine` consumption order and error messages.
2. **Load** — `dlopen` the artifact, resolve the twelve `Isma_*` exports
   once, then check the ABI: version must equal `1`, and the baked `Y_LEN`
   must equal `de_count` (the backend asserts this with its own smoke test).
   A failure exits `1` with `simulation-runner: <message>` on stderr and
   **no** bytes on stdout.
3. **Method** — `create_method` looks the name up in the static registry
   (byte-identical to the JVM `--list-methods` order); an unknown name fails
   before any stream bytes are emitted.
4. **Main loop** — the method owns the loop (same decision as the JVM
   solver, [01-overview.md](../isma-solver/01-overview.md#how-a-run-is-structured)):
   cancellation check -> guard transitions -> result point ->
   `attempt_step` (Runge-Kutta stages, accuracy retry, in-step event
   crossing search). `--step` is the initial step; the method controls it
   from there (see [02-methods-internals.md](02-methods-internals.md)).
5. **Stream** — every emitted row goes through the writer: header flushed
   first, rows buffered in a `BufWriter` (8 KiB, matching the JVM's
   `BufferedOutputStream`), `TIME` first, then `DE_*`, `AE_*`, `f*` columns.
6. **Finish** — flush, exit `0`. A SIGTERM/SIGINT flips an atomic flag the
   loop polls per step; cancellation exits `0` with a valid partial stream.

Details — the file tree, the loader's checks in order, `NativeModel`'s
buffers and the one-FFI-call-per-RHS invariant, panic safety, test seams —
in [01-architecture.md](01-architecture.md).

## The method framework

Ten statically registered integration methods (Euler, implicit Euler, MK
2-2, Radau 5, RK2, RK2-3, RK3, RK31, RK Fehlberg, RK Merson). The explicit
family shares one RK step framework over a const tableau — accuracy control
(embedded error estimate, step retry, step clamping) and stability control
(`|h·lambda|` bound per method) live in the framework, not per method; the
implicit family solves per-stage Newton systems. The methods port the JVM
solver faithfully — reproduced quirks included (the `rk2` step-bound
dimensional quirk, `rk23`'s measured order 2 despite declared order 3,
Merson's stage-coupling shift, Fehlberg's truncated decimals). Full
tableaus, quirks, constants, and the registry in
[02-methods-internals.md](02-methods-internals.md); the JVM-side method
math and event semantics in
[docs/isma-solver/03-methods.md](../isma-solver/03-methods.md) and
[04-events.md](../isma-solver/04-events.md).

## Testing

| Suite | What it pins |
|---|---|
| `simulation-api` (`tests/contract.rs`) | The shared main loop, params/feature flags, ABI constants, event bisection |
| `simulation-methods` (`src/tests/`, `src/tests/methods/`) | Tableau goldens vs published tables, step control, stability limits, Newton convergence; per-method amplification goldens, measured orders, stiff survival, Newton-cap exhaustion, registry order |
| `simulation-runner` (unit) | `--list-methods` output, CLI parse messages, writer golden bytes, loader error messages, `NativeModel` row layout |
| `simulation-runner` (`tests/cli.rs`, `tests/loader_fixtures.rs`) | Fixture cdylibs compiled at test time with `rustc`: full Euler run, Radau 5 divergence handoff, SIGTERM/SIGINT cancellation, every loader error path |
| e2e native lane (`e2e-tests`, Gradle) | Cross-method agreement vs the JVM lane + ABI conformance on the 36-model corpus — see [06-native-runner.md#verification](../isma-solver/06-native-runner.md#verification) |

Suite-by-suite detail in [03-testing.md](03-testing.md).

## Documents

| Document | Contents |
|---|---|
| [01-architecture.md](01-architecture.md) | Workspace file tree, crate boundaries, the run pipeline step by step, `NativeModel` buffers, the result stream, cancellation, panic safety, performance invariants, test seams |
| [02-methods-internals.md](02-methods-internals.md) | The `simulation-api` contract, the shared main loop, event crossing, the RK step framework (accuracy/stability control), the numeric core, the ten methods (declared vs measured orders, quirks), the static registry |
| [03-testing.md](03-testing.md) | What each suite pins: contract tests, numeric goldens, method ports, registry order, runner unit tests, CLI integration tests with fixture artifacts |

## Where the details live

- **CLI contract + Model ABI v1 reference** —
  [06-native-runner.md](../isma-solver/06-native-runner.md): flags table,
  stdout exchange format, exit codes and error mapping, the 12 ABI exports,
  cancellation semantics, dual-backend selection, e2e verification, known
  gaps. The authoritative contract doc; this directory never restates it.
- **Producer side** —
  [03-backends.md](../lisma-compiler/03-backends.md): `lisma-backend-rust`
  (emitted module, `rustc` invocation, ABI exports from the producer's
  perspective) and the JVM backend it mirrors.
- **JVM runner** —
  [05-cli-and-verification.md](../isma-solver/05-cli-and-verification.md)
  (the contract the native runner mirrors) and
  [01-overview.md](../isma-solver/01-overview.md) (loop placement: why the
  method, not the runner, owns the loop).
- **Working agreement** — `AGENTS.md` «Native simulation runner»: crate
  roles, contract summary, ABI summary, build commands, e2e lane wiring.

## Key files

| File | Purpose |
|---|---|
| `rust/isma-runner/Cargo.toml` | Workspace manifest (3 members, edition 2024; shared `libloading`/`libc` deps) |
| `crates/simulation-api/src/abi.rs` | The Model ABI v1 spec: the 12 exports, calling conventions, invariants |
| `crates/simulation-api/src/method.rs` | Method traits + `BaseIntegrationMethod` (the shared main loop) |
| `crates/simulation-api/src/event_crossing.rs` | Event-crossing search (bisection + interpolation) |
| `crates/simulation-methods/src/rk/framework.rs` | The explicit RK step: stages, accuracy retry, stability bound |
| `crates/simulation-methods/src/methods/registry.rs` | The static registry — `--list-methods` order |
| `crates/simulation-methods/src/methods/radau5.rs` | Radau 5 — the only method that can fail (Newton divergence -> panic) |
| `crates/simulation-runner/src/main.rs` | CLI entry: `--list-methods` intercept, `fail()` shape, run orchestration |
| `crates/simulation-runner/src/loader.rs` | `dlopen` loader + ABI checks |
| `crates/simulation-runner/src/model.rs` | `NativeModel` (ABI -> `SimulationModel`) + the panic boundary |
| `crates/simulation-runner/src/writer.rs` | The ISMA exchange-format stream |
| `crates/simulation-runner/src/cancel.rs` | SIGTERM/SIGINT -> cancellation flag |