# GrIn

Interactive cartesian chart viewer: plot functions over imported data or
expressions, with axes, transformation chains, and wavelet / derivative /
integral analysis. Built in Rust on
[gpui-kit](https://crates.io/crates/gpui-kit) (GPUI-based UI framework).

## Purpose

GrIn is the third generation of the same application: a Kotlin/JavaFX
original, then a C# port (`Grin.Domain` / `Grin.App`), then this Rust rewrite.
Behavioral parity with the JavaFX original is the spec: every feature has a
Rust counterpart plus a test, or a documented deviation — see
[`rust/grin/docs/FEATURES.md`](../../rust/grin/docs/FEATURES.md). Window
shell design: [`rust/grin/docs/UI-DESIGN.md`](../../rust/grin/docs/UI-DESIGN.md).
The numbered document in this directory describes the JavaFX implementation
and is kept as the reference (see [JavaFX Reference Documentation](#javafx-reference-documentation)).

The viewer lives in the git submodule [`rust/grin`](../../rust/grin/README.md)
(https://github.com/SmallBossGames/grin-rs) — a standalone cargo workspace,
deliberately kept out of the root Gradle build. The ISMA UI launches GrIn as a
separate process (`ISMA_GRIN` / config key `grin`, see
[../isma-ui/README.md](../isma-ui/README.md#tool-resolution)); GrIn also runs
standalone from the command line.

## Features

- **Functions** from expressions (custom parser: implicit multiplication, no
  brackets/unary minus — original quirks preserved) or imported CSV / XLSX
  columns.
- **Cartesian spaces** with independent axes per space: linear/log scales,
  colors, names, rotation, per-axis tick marks.
- **Transformation chains** (transactional: a failure rolls the chain back),
  including wavelet, derivative and integral analysis over plotted points.
- **Data exchange**: ISMA binary result files (`--result-file`) and project
  snapshots (`*.chart.json`) save/load.
- **Canvas interaction**: edit modes (select / pan / zoom / trace), context
  menus, toolbar tabs (Chart / Modes / Math / Transform), keyboard shortcuts.

## Module Structure

```
rust/grin/
├── Cargo.toml                  workspace: crates/domain + crates/app
├── crates/
│   ├── domain/                 grin-domain — all logic, zero UI dependencies
│   │   ├── expression.rs       expression parser/evaluator
│   │   ├── analysis/           derivatives, integration, intersection search
│   │   ├── transforms.rs       transformation chains (Transformer/TransformerKind)
│   │   ├── wavelets/           wavelet analysis
│   │   ├── canvas/             canvas model + services
│   │   │   └── services/       AxisCanvasService, CartesianCanvasService,
│   │   │                       DescriptionCanvasService, FunctionCanvasService
│   │   ├── exchange/           ISMA binary exchange (result files, *.chart.json)
│   │   ├── files/              CSV/XLSX readers (csv_reader, xlsx_reader, file_recognizer)
│   │   ├── models.rs           domain models
│   │   ├── points.rs           plotted points
│   │   ├── points_builder.rs
│   │   └── launcher/           process launcher helpers
│   └── app/                    grin-app — gpui-kit UI, binary `grin`
│       ├── main.rs
│       ├── state.rs            window state
│       ├── canvas/             canvas painting + gestures
│       ├── dialogs/            modal dialogs
│       ├── menus.rs, toolbar.rs, panel.rs, actions.rs
│       └── launcher.rs         CLI argument handling / launch
```

All model mutations go through the four canvas services in
`crates/domain/src/canvas/services/`; the UI never touches the model directly.
Services borrow the model mutably and locate target elements by value equality
(the C# `First` calls throw on no-match; a Rust no-match is a no-op).

## Command Line

Without arguments the app starts with an empty canvas. With arguments it
charts a binary result file immediately:

```bash
grin --result-file simulation.bin --x-axis TIME --charts TIME,DE_0-v,DE_1-y
```

| Flag | Short | Meaning |
| --- | --- | --- |
| `--result-file` | `-r` | ISMA binary chart data; the first positional argument is accepted as a fallback |
| `--x-axis` | `-x` | Column used as the x axis |
| `--charts` | `-c` | Comma-separated columns to chart |

Invalid arguments print an error and exit with status 1.

## Build & Run

Rust ≥ 1.85 (edition 2024). No toolchain pin, no feature flags.

```bash
cd rust/grin
cargo build          # debug build → target/debug/grin
cargo build --release
cargo test           # whole workspace: 129 tests, headless (no display server needed)
```

The binary is GPU-accelerated (gpui), so running it needs a graphics stack;
the test suite does not. Test fixtures (CSV samples staged from the JavaFX
original) live in `tests/fixtures/`.

The bundle scripts (`.ci-cd/build-bundle.sh` / `.ci-cd/build-bundle.ps1`)
build GrIn with `cargo build --release` and copy the binary to
`build/bundle/grin-app/bin/grin`; `run-ui.sh` exports it to the ISMA UI as
`ISMA_GRIN`.

## JavaFX Reference Documentation

| Document | Description |
| --- | --- |
| [01-overview.md](01-overview.md) | JavaFX GrIn architecture and module structure — reference for the Rust port |

Feature-by-feature parity status lives in the submodule:
[`rust/grin/docs/FEATURES.md`](../../rust/grin/docs/FEATURES.md).
