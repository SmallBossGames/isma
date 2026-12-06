# CLI and Verification

## Runner CLI contract

`simulation-runner-cli` (module `isma-solver:cli`). Flags are a UI contract —
do not rename or remove:

| Option | Required | Meaning |
|---|---|---|
| `--model <file>` | yes | compiled `.class` model |
| `--start <t>` | yes | initial time |
| `--end <t>` | yes | final time |
| `--step <h>` | yes | initial step (must be > 0) |
| `--method <name>` | yes | method name (see [03-methods.md](03-methods.md)) |
| `--accuracy <a>` | no | target local error norm (default 0) |
| `--accuracy-enabled` | no | flag: accuracy control on |
| `--stability-enabled` | no | flag: stability control on |
| `--gamma <g>` | no | reserved (event-detection tuning) |
| `--low-border <b>` | no | minimum step near events |
| `--list-methods` | — | print method names, one per line, and exit |

Exit codes: `0` on success (and on a clean cancellation), `1` on failure
(error message on stderr: `simulation-runner: <message>`). The result binary
goes to stdout.

## Result binary format

ISMA exchange format (a UI contract):

```
header:  short columnCount
         per column: short nameLen + nameLen UTF-8 bytes
rows:    columnCount big-endian doubles per row
```

Column layout (`ResultColumnLayout`, derived from the model's
`EquationIndexProvider`):

1. `TIME`
2. `DE_<i>[-<code>]` — one per differential equation (state values). Note: the
   compiler adds a `TIME` differential equation to the system, so the DE
   count is one more than the model's variables.
3. `AE_<i>[-<code>]` — one per algebraic equation
4. `f<i>` — one per differential equation (differential RHS)

The header is flushed before the first row; rows are buffered and flushed as
the buffer fills, so a reader consumes rows incrementally and derives
progress from the TIME column.

## Build

```bash
./gradlew build -x test                                        # all modules
./gradlew :lisma-compiler:cli:installDist \
          :isma-solver:cli:installDist                         # CLI distributions
```

Distributions:
- `lisma-compiler/cli/build/install/lisma-compiler-cli/`
- `isma-solver/cli/build/install/simulation-runner-cli/`

## Verification: `tests/legacy_models.py`

Compiles the converted legacy models (`tests/models/*.lisma` — the legacy
`.txt` syntax `y (0)=1.0` is rewritten to the current `y(t0) = 1.0`), runs
the runner CLI, parses the binary, and checks:

| Criterion | Check |
|---|---|
| C5 — completion | ≥ 3 of {Ex1, Ex2, Ex3, ball, 2masses, sedlo} run to tEnd with exit 0 and rows (actual: 6/6) |
| C6 — accuracy | Ex2 with Fehlberg at 1e-3 vs 1e-6: the tighter run takes more steps (1222 > 44) and has a smaller error of y1(1) vs e (2.8e-10 < 4.5e-10) |
| C7 — stability | Ex1 (y′ = −100y): Euler h=0.1 is unstable (|y(1)| ≈ 3.5e9 — garbage, the unstable setup is not hidden); Fehlberg h=0.1 with `--stability-enabled` shrinks the step (124 rows vs 10) and lands at y(1) ≈ 3.1e-44 (ref e⁻¹⁰⁰ ≈ 3.72e-44) |
| C8 — events (last) | ball / 2masses / sedlo: event point within 0.01 of the expected time, state change visible in a later row |

```bash
python3 isma-solver/tests/legacy_models.py
```

Skipped legacy models: `ozone` (PDE, known parse problem in the current
compiler), `redplot` (no initial conditions), `shassi` (unverified).

## Known gaps

- `eventGamma` is accepted but unused (bisection instead of linear
  prediction).
- `||`-guarded transitions (event group rule `MAX`) are approximated by the
  earliest atomic crossing; no test model uses them.
- Radau 5 Newton divergence throws after 10 step-halving retries instead of
  running forever (the source had no cap).
