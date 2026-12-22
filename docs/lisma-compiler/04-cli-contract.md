# CLI contract (`lisma-compiler-cli`)

The frozen process contract of the compiler CLI — the surface the Rust UI,
the bundle launcher and the e2e harness depend on. Mirrors the Kotlin
`lisma-compiler/cli` `LismaCompilerCli.kt` exactly (orchestration:
[`crates/lisma-compiler-cli/src/main.rs`](../../rust/lisma/crates/lisma-compiler-cli/src/main.rs),
self-check: [`src/check.rs`](../../rust/lisma/crates/lisma-compiler-cli/src/check.rs)).

> **Frozen means additive-only.** New flags may be added without changing
> existing behavior; existing behavior may not change. `--target` and
> `--check` were added additively (default invocations unchanged); everything
> below the "frozen core" line predates them.

## The frozen core

| aspect | contract |
|---|---|
| input | LISMA source on **stdin** (whole stream, UTF-8 decoded; malformed bytes become U+FFFD, as the JEP 400 default charset does) |
| output | the compiled artifact (`.class` bytes) on **stdout**, binary-safe (no encoding layer), flushed — or to the file named by `--out <path>` |
| diagnostics | one `<row>:<col>:<message>` line per source error on **stdout** (`row` 1-based, `col` 0-based code-point column) |
| internal failures | one `lisma-compiler-cli: <message>` line on **stderr**, nothing on stdout (the Kotlin `fail()` stream) |
| exit codes | `0` success, `1` any error |
| `--validate` | validate mode: parse + translate only — **no FDM, no backend**. Exit `0` with **no output** on success; error lines on stdout and exit `1` on failure. Target-agnostic |
| blank input | `source.isBlank()` → `fail("empty input: expected LISMA source on stdin")` (stderr, exit 1, empty stdout) |

Flag parsing mirrors the Kotlin CLI: `--validate` is a membership test
(`argList.contains`), `--out`/`--target` consume the argument that follows
them (`indexOf` + `get(index + 1)`). A valueless `--out` (nothing follows)
is silently ignored — the artifact goes to stdout, as in the Kotlin CLI; a
valueless `--target` is the usage error below.

## `--target <jvm|native>` (additive)

Selects the backend that renders the artifact after the shared front end.

| value | behavior |
|---|---|
| *(absent)* | `jvm` — the frozen default; the default invocation is unchanged |
| `jvm` | `lisma-backend-jvm`: Java source → `javac` → `.class` bytes ([03-backends.md](03-backends.md#lisma-backend-jvm)) |
| `native` | `lisma-backend-rust`: Rust source → `rustc` → Model-ABI-v1 cdylib ([03-backends.md](03-backends.md#lisma-backend-rust)) |
| unknown value | usage error: `lisma-compiler-cli: unknown --target value: <v> (expected: jvm, native)` on stderr, exit 1 |
| valueless (`--target` last) | usage error: `lisma-compiler-cli: --target requires a value (expected: jvm, native)` on stderr, exit 1 |

The usage error is raised **before stdin is touched** (the frozen
blank-input path still owns the empty-stdin case). `--validate` ignores
`--target` entirely (translation only).

Compile-mode pipeline (both targets): lex/parse → translate → FDM conversion
for PDE-shaped models (`Hsm::is_pde`, the Kotlin `isPDE` gate) → backend
`generate` → artifact bytes to stdout/`--out`. Front-end failures print
`row:col:msg` lines on stdout (exit 1); FDM failure prints
`lisma-compiler-cli: FDM conversion failed: <diagnostic>` on stderr (the
Kotlin `error(...)` → `IllegalStateException` → `fail()` path); backend
failures print one `lisma-compiler-cli: <message>` line per diagnostic on
stderr (exit 1, nothing on stdout). An unwritable `--out` path is the
`fail()` shape too.

## `--check` (additive self-check)

Each backend verifies its own health end to end by compiling an **embedded
probe model** — no stdin read (check mode never touches stdin; the frozen
compile path would fail on blank input, the check does not). The UI's
`--check-config` only runs it and shows the result.

Probe model (the smallest model exercising the full native path — front
end, backend, toolchain, ABI exports; copied verbatim from the UI's
former `native_probe.rs`):

```lisma
const k = 0.5;
x' = -k * x;
x(t0) = 1;
```

| target | steps | verification |
|---|---|---|
| `jvm` (default) | 3 | ① resolve javac with the existing `lisma-backend-jvm` resolution (`ISMA_JAVAC` wins, walk-up calcmodel classpath defaults — `Config::resolve()`, reused, never reimplemented); empty classpath = the no-toolchain state → failed at step 1 with the actionable reason. ② compile the probe through the shared front end + `lisma-backend-jvm`. ③ verify the artifact starts with the `cafebabe` class-file magic |
| `native` | 4 | ① resolve rustc (the backend's internal `ISMA_RUSTC`/`rustc` resolution, reused as-is). ② compile the probe through the shared front end + `lisma-backend-rust`. ③ verify the artifact is a platform shared library (ELF / PE/COFF `MZ` / thin Mach-O magics, both endiannesses — **`cafebabe` is deliberately NOT among them**: it is the JVM class magic, so a `cafebabe` artifact means the JVM path answered the native request). ④ `dlopen` the artifact and require the Model-ABI-v1 export `isma_abi_version() == 1` (scratch file, removed afterwards) |

Output contract (stdout, human-readable — one line per step/result):

```
lisma-compiler-cli: check --target <jvm|native>
[<i>/<N>] <step>: ok (<detail>)
...
check passed: <jvm|native> backend healthy        # exit 0
```

On failure, the failing step's line becomes `[<i>/<N>] <step>: FAILED`,
followed by a `reason: <why>` line and `check failed: <jvm|native> backend
unhealthy` (exit 1). An unknown/valueless `--target` stays the usage error
above (it is parsed before the mode dispatch).

## Environment variables

| variable | consumed by | effect |
|---|---|---|
| `ISMA_JAVAC` | `lisma-backend-jvm` | the javac executable (default `javac` via `PATH`) |
| `ISMA_CALCMODEL_CLASSPATH` | `lisma-backend-jvm` | calcmodel classpath entries (default: walk-up — `lisma-compiler/hsm-jvm-calcmodel/build/classes/java/main`, then `build/bundle/lisma-compiler-cli-app/lib/` calcmodel jars) |
| `ISMA_RUSTC` | `lisma-backend-rust` | the rustc executable (default `rustc` via `PATH`) |
| `ISMA_COMPILER` | UI | the compiler CLI path (UI-side resolution; the bundle sets it) |

Resolution details: [03-backends.md § Configuration](03-backends.md#configuration-javac-and-calcmodel).

## Consumers

| consumer | usage |
|---|---|
| Rust UI (`rust/isma-ui`, `crates/domain/src/external/compiler.rs`) | compile (model ID = local artifact path, per backend) and validate via stdin; `--check-config` runs `--check` and shows the verdict |
| bundle (`.ci-cd/build-bundle.sh`) | ships `lisma-compiler-cli-app/bin/lisma-compiler-cli`; `run-ui.sh` wires `ISMA_COMPILER` (+ the backend toolchain vars) |
| e2e harness (`e2e-tests/`) | compiles every corpus model with the bundle compiler (`ISMA_COMPILER_CLI` overrides the locator) |

## Known cosmetic divergences from the old Kotlin CLI

Exit-code compatible; user-visible diagnostic differences (also recorded in
AGENTS.md «Rust toolchain»):

1. **Syntax-error wording.** The Rust parser reports `expected …, found …`
   phrasing where ANTLR reported `mismatched input … expecting {...}` /
   `no viable alternative at input …` / `missing ';' at '<EOF>'`. The
   `row:col` positions match; only the message text differs. (The CLI
   differential test asserts position-prefix equality for syntax-error
   inputs and documents the wording gap.)
2. **Fatal translation errors.** The Rust CLI emits `-1:-1:<message>` on
   **stdout**; the Kotlin CLI exited 1 with **empty stdout** and a stack
   trace on **stderr**. Same exit code, different diagnostic channel/shape.
   (The Kotlin visitors threw uncaught `RuntimeException`s; the Rust
   translator surfaces them as a single `-1:-1` diagnostic — see
   [02-front-end.md § Diagnostics](02-front-end.md#diagnostics-collected-vs-fatal).)

## Usage examples

```bash
# compile (frozen default): .class bytes on stdout
cat model.lisma | lisma-compiler-cli > model.class

# compile to a file; native artifact
lisma-compiler-cli --target native --out /tmp/model.so < model.lisma

# validate (no artifact, target-agnostic)
lisma-compiler-cli --validate < model.lisma && echo OK

# backend self-checks
lisma-compiler-cli --check                  # jvm: javac + probe + cafebabe
lisma-compiler-cli --check --target native  # native: rustc + probe + magic + ABI dlopen

# diagnostics: source errors on stdout as <row>:<col>:<message>, exit 1
lisma-compiler-cli --validate < broken.lisma
```

## Test suites owning this contract

| suite | covers |
|---|---|
| `tests/cli.rs` | the frozen core: stdin → stdout, `--out`, `--validate`, diagnostics, exit codes, blank input (scenarios 1–5) |
| `tests/differential.rs` | stdout bytes + exit codes vs the Kotlin CLI (scenario 6; `ISMA_KOTLIN_COMPILER_CLI` or walk-up; transition-only) |
| `tests/native.rs` | the additive `--target native` matrix (valid single-state + hybrid, error paths, broken `ISMA_RUSTC`, unwritable `--out`, usage errors) |
| `tests/check.rs` | the additive `--check` matrix (both targets, usage errors, skip-cleanly without toolchains) |

See [05-testing.md](05-testing.md) for the full gate table.
