# Testing & verification

The acceptance bar for the Rust toolchain is the **artifact contract** —
every emitted artifact loads through the unchanged runner and simulates
correctly — plus behavioural verification of the frozen process surfaces.
Byte-parity with the old Kotlin toolchain was dropped by decision
(2026-12; declaration order wins — see
[01-architecture.md](01-architecture.md#byte-parity-dropped-by-decision-2026-12-declaration-order-wins)),
so the gates compare *observable contracts*, not bytes of old artifacts.

Two conventions run through everything below:

- **Skip cleanly.** Every gate that needs an external reference (a pre-built
  bundle, the Kotlin CLI, a toolchain) skips with a message instead of
  failing when the reference is absent — the crates stay headlessly testable.
- **Goldens are frozen references.** Each differential gate pins its expected
  output in `tests/golden/` (or drives a reference binary); the golden files
  carry their provenance and regeneration steps in their test headers.

## The gates

Run from the repo root (cargo gates from `rust/lisma/`). The table expands
AGENTS.md «Rust toolchain» — the two describe the same suite.

| # | Gate | Command | Reference side / notes |
|---|---|---|---|
| 1 | **Corpus loadability** — all 36 `e2e-tests/models/*.lisma` compiled through the full Rust chain (parse → translate → FDM-if-PDE → backend → `javac`), each emitted `.class` loaded + instantiated through the **unchanged** `LismaModelRuntime` | `(cd rust/lisma && cargo test --release -p lisma-backend-jvm --test differential)` | needs `build/bundle/` (both bundle CLIs); **skips cleanly without it**. `ISMA_RUNNER_CLI` overrides the runner locator (its `../lib` jars provide the runtime/calcmodel classpath). The old byte-for-byte stream comparison vs the Kotlin artifact is retired (byte-parity dropped by decision); whole-corpus behaviour is gate 8 |
| 2 | **Emitted-source goldens (JVM)** — the generated Java source matches the frozen golden (declaration order) for representative models (`Ex1`, `ball`, `sedlo`, `2equations`, `ozone`) | `(cd rust/lisma && cargo test --release -p lisma-backend-jvm --test golden_source)` | frozen goldens in `tests/golden/*.golden.java` (no Kotlin needed); `LISMA_UPDATE_GOLDEN=1` regenerates |
| 3 | **Emitted-source goldens (native)** — same for the emitted Rust module (11 corpus models + a `literal_roundtrip` fixture) | `(cd rust/lisma && cargo test --release -p lisma-backend-rust --test golden_source)` | frozen goldens in `tests/golden/*.golden.rs`; `LISMA_UPDATE_GOLDEN=1` regenerates |
| 4 | **Native ABI smoke** — all 36 corpus models compiled to cdylibs and `dlopen`ed: ABI version 1, all 12 exports resolve, counts/codes/initials match the IR, `TIME' = 1` baked in, single-state models inert; hand-driven hybrid smokes (guard crossing, event counts/rules/values, setter order) with hand-computed numerics | `(cd rust/lisma && cargo test --release -p lisma-backend-rust --test abi_smoke)` | the Model ABI v1 spec (`rust/isma-runner/crates/simulation-api/src/abi.rs`) is the reference; `libloading` is the test-only loader boundary |
| 5 | **LSP token parity** — `semanticTokens/full` over the whole corpus equals the frozen Kotlin server's output | `(cd rust/lisma && cargo test --release -p lisma-lsp --test differential)` | frozen golden `crates/lisma-lsp/tests/golden/corpus.semtokens.json` — frozen output of the Kotlin server, verified identical between the Kotlin and Rust servers over all 36 models on 2026-12-19 (no Kotlin needed; regenerate from the Kotlin server if grammar/corpus change). Protocol details: [docs/isma-lsp/](../isma-lsp/README.md) |
| 6 | **UI wire lifecycle** — the UI client's exact `initialize → initialized → didOpen → semanticTokens/full → didClose → shutdown → exit` frames, byte-identical to the Kotlin server's replies, plus exit-code behaviour | `(cd rust/lisma && cargo test --release -p lisma-lsp --test lifecycle)` | frozen frames (no Kotlin needed); drives the real `isma-lsp` binary over stdio |
| 7 | **CLI contract** — frozen process surface (scenarios 1–5) + the additive `--target native` / `--check` matrices | `(cd rust/lisma && cargo test --release -p lisma-compiler-cli)` | `tests/cli.rs` (frozen core), `tests/native.rs`, `tests/check.rs` — no external reference; the check tests skip cleanly without the calcmodel classpath / rustc |
| 8 | **CLI differential vs the Kotlin CLI** — stdout bytes + exit codes for a fixed input set (valid model, `--validate`, semantic errors, blank input, syntax-error positions) | `(cd rust/lisma && cargo test --release -p lisma-compiler-cli --test differential)` | `ISMA_KOTLIN_COMPILER_CLI` wins, else walk-up `lisma-compiler/cli/build/install/...` then `build/bundle/lisma-compiler-cli-app`; **skips cleanly without either**. **Transition-only**: after the Kotlin CLI is deleted the walk-up finds the Rust CLI itself (degenerate Rust-vs-Rust compare) — point `ISMA_KOTLIN_COMPILER_CLI` at a real Kotlin CLI to keep it meaningful. Syntax-error inputs compare the `row:col` position prefix only (wording divergence, [04-cli-contract.md](04-cli-contract.md#known-cosmetic-divergences-from-the-old-kotlin-cli)); the `ozone` PDE model is deliberately absent (FDM grid-coordinate parity was owned by a sibling task) |
| 9 | **Front-end differentials** — lexer token streams vs frozen ANTLR goldens; parser corpus acceptance + frozen Kotlin-CLI verdicts (first-error `row:col`); translator HSM dumps vs frozen Kotlin goldens (36 corpus models) + 7 synthetic models; FDM conversion dumps vs frozen goldens (5 fixtures + `ozone`) | `(cd rust/lisma && cargo test --release)` | frozen goldens per crate (`lisma-lexer/tests/golden/*.tokens`, `lisma-parser/tests/differential.rs` cases, `lisma-translator/tests/golden/*.dump` + `golden-synthetic/`, `lisma-fdm/tests/golden/`); the Kotlin reference modules are deleted — the goldens are the reference (regeneration steps in each test header; the translator's Kotlin-side dumper lives in `crates/lisma-translator/tools/`) |
| 10 | **End-to-end (JVM lane)** — every corpus model compiled with the bundled (Rust) compiler and simulated with every method to **cross-method agreement** (per-column median rule `atol + rtol·max(\|median\|, \|value\|)`) | `./gradlew :e2e-tests:test` | the bundle itself (`ISMA_COMPILER_CLI`/`ISMA_RUNNER_CLI` override the bundle locators); corpus provenance + run parameters: `e2e-tests/src/test/kotlin/ru/nstu/isma/e2e/ModelManifest.kt`; suite README: `e2e-tests/README.md` |
| 11 | **Native lane** — native cross-method agreement (all methods on `simulation-runner-native`) + **cross-backend agreement** (every model compiled by both backends, simulated by both runners, JVM/native finals pooled per column under the same rule) + **SIGTERM cancellation** (exit 0 + valid partial stream: header + complete rows, TIME monotone, run cut short) | `./gradlew :e2e-tests:test --tests "*NativeModelsE2eTest*"` | both backends within the manifest tolerances (`atol + rtol·max`), **not** bit-exact (glibc libm vs JVM `Math` differ at ulp level); locators `ISMA_RUNNER_NATIVE_CLI`/`ISMA_COMPILER_CLI` → local cargo release builds → bundle; **skips cleanly** when the native tools cannot be resolved. Runner contract: [docs/isma-solver/06-native-runner.md](../isma-solver/06-native-runner.md) |

## What each layer proves

```mermaid
flowchart TB
    subgraph unit["unit tests (per crate, no external refs)"]
        U1["lexer quirks + ANTLR-type mapping"]
        U2["parser productions"]
        U3["IR shape / sharing model"]
        U4["translator pass shapes"]
        U5["FDM stencils + error paths"]
        U6["backends: renderer + diagnostics"]
    end
    subgraph differential["differential gates (frozen references)"]
        D1["lexer vs frozen ANTLR goldens"]
        D2["parser vs frozen Kotlin verdicts"]
        D3["translator vs frozen Kotlin dumps"]
        D4["FDM vs frozen conversion dumps"]
        D5["LSP vs frozen Kotlin-server golden"]
        D6["CLI vs Kotlin CLI (transition-only)"]
    end
    subgraph contract["contract gates (observable behavior)"]
        C1["class loadability via LismaModelRuntime"]
        C2["native ABI smoke (dlopen, 12 exports)"]
        C3["CLI process surface (streams, exit codes)"]
        C4["LSP wire lifecycle"]
    end
    subgraph e2e["e2e (bundle toolchain)"]
        E1["cross-method agreement (JVM lane)"]
        E2["cross-backend + cancellation (native lane)"]
    end
    unit --> differential --> contract --> e2e
```

## Environment variables the gates use

| variable | gates | meaning |
|---|---|---|
| `ISMA_RUNNER_CLI` | 1 | override the JVM runner locator (bundle default) |
| `ISMA_KOTLIN_COMPILER_CLI` | 8 | point at a real Kotlin CLI (transition-only gate) |
| `ISMA_COMPILER_CLI` / `ISMA_RUNNER_CLI` / `ISMA_RUNNER_NATIVE_CLI` | 10, 11 | e2e tool locators (env wins over bundle/cargo-build defaults) |
| `ISMA_JAVAC` / `ISMA_CALCMODEL_CLASSPATH` | 1, 7 (check), 10 | the JVM backend's toolchain resolution (also what `--check` exercises) |
| `ISMA_RUSTC` | 4, 7 (check), 11 | the native backend's rustc resolution |
| `LISMA_UPDATE_GOLDEN=1` | 2, 3, 9 | regenerate the frozen goldens from the live output |

## Adding a gate-worthy change

The pattern every parity-sensitive change follows (from the migration
plans, [docs/todo/rust-compiler-lsp/](../todo/rust-compiler-lsp/)):

1. freeze the reference (golden file or reference-binary run) **before**
   changing the Rust side;
2. make the Rust side produce it;
3. if the reference cannot be reproduced, document the divergence where it
   belongs (a crate README, the test header, or
   [04-cli-contract.md](04-cli-contract.md#known-cosmetic-divergences-from-the-old-kotlin-cli))
   — never silently narrow the gate.
