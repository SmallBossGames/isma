# Legacy Documentation

Converted and actualized versions of the original ISMA documents
(Word `.doc`/`.docx`, 2015–2016, НГТУ). The original files are kept
alongside; the markdown versions are the maintained copies.

| Document | Source file | Status |
| --- | --- | --- |
| [User Manual](user-manual.md) | `Руководство пользователя ИСМА_2015.doc` | actualized |
| [HSM Internal Representation](hsm-internal-representation.md) | `Внутреннее представление модели гибридной системы (HSM).doc` | actualized |
| [Model Examples — Hybrid Systems](model-examples-gs.md) | `Модели ГС.docx` + `examples/` | actualized, compiler-verified |
| [Model Examples — PDE](model-examples-pde.md) | `Модели ДУЧП.docx` + `examples/` | actualized, compiler-verified |
| [Distribution Build](distribution-build.md) | `Сборка дистрибутива.docx` | rewritten (Maven/MPJ → Gradle) |
| [`examples/`](examples/) | model files from the 2016 distribution | reference (mostly pre-`t0` init form) |

## What changed since 2015/2016

- **Build:** Maven + MPJ + `isma-distrib` assembly → Gradle (Kotlin DSL) +
  JPMS, JDK 26, `.ci-cd/build-bundle.sh` → `build/bundle/` + `run-ui.sh`.
- **Architecture:** single JVM app → out-of-process (UI + compiler CLI +
  runner CLI + LSP + Grin, stdio protocols).
- **Language:** LISMA_PDE → current LISMA grammar (`Lisma.g4`):
  - initial conditions: `x(0) = e;` → **`x(t0) = e;`** (old form no longer parses);
  - macros: `macro #S1 = …` → `macro S1 = …` (referenced by plain name);
  - `TIME` is injected automatically (`TIME' = 1`);
  - boundary-condition RHS may be any expression (was: literal only);
  - added: `ic`, `def const`, `ls` linear systems, `start/end/step/out`
    (parsed, currently ignored — params come from UI/runner CLI), `%` operator;
  - built-ins: constants `pi`/`e`/`g`, functions `abs sin cos tg exp sqrt pow max min sign`.
- **HSM model:** `HMImput`/`HMFunction` removed; `HMApproximateVariable` →
  `HMSpatialVariable`+`HMSampledSpatialVariable`; `HMPDEBound` →
  `HMBoundaryCondition`; added pseudo-states, event function groups, linear
  systems, math functions.
- **Solver:** the runner now ships 10 integration methods (Euler, RK2/3/3-1,
  Merson, Fehlberg, RK23, Implicit Euler, MK 2-2, Radau 5).

## Current documentation

The legacy docs cover the environment as a whole; module-level documentation
lives elsewhere:

| Area | Docs |
| --- | --- |
| UI (Rust app; JavaFX reference docs) | `rust/isma-ui/docs/README.md` (inside the submodule) |
| Solver (methods, events, CLI, verification) | [`docs/isma-solver/`](../isma-solver/README.md) |
| LISMA compiler (Rust workspace: front end, backends, CLI contract) | [`docs/lisma-compiler/`](../lisma-compiler/README.md) |
| Language server (LSP protocol) | [`docs/isma-lsp/`](../isma-lsp/README.md) |
| Grin (function visualization; Rust + JavaFX reference docs) | `rust/grin/docs/README.md` (inside the submodule) |

## Verification notes (2026-12-04)

Re-verified against the current compiler (`lisma-compiler-cli`, rebuilt from
HEAD; supersedes the 2026-11-30 pass):

- all example models referenced in the docs pass `--validate`:
  `2tanks`, `2equations`, `redplot`, `stickSlip2`, `shassi`, and all 31
  `Novikov_tests/` files after substituting `(0)` → `(t0)`;
- `examples/models-isma-2016/2equations.txt` was still in the old `y1 (0)=`
  form (failing to parse) — fixed to the `t0` form;
- all models in `isma-solver/tests/models/` pass `--validate`;
- known issues, still present:
  - legacy models in `x(0) = e;` form fail to parse (need `x(t0) = e;`);
  - a syntax error inside an initial condition prints an
    `NullPointerException` stack trace from `ConstValueCalculator` after the
    parse diagnostics instead of a clean message;
  - full compilation of the PDE ozone model fails in `FDMConverter.addSubst`
    (NPE casting to `HMEquation`) while validation passes.
