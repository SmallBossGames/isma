# lisma-fdm

Finite-difference PDE → ODE conversion over the HSM IR — a faithful port of
`lisma-compiler/hsm-fdm` (`FDMConverter`, `FDMIndexIterator`, `FDMIndexedApxVar`,
`FDMStatic`) plus hsm-core's `PDEInitialValueCalculator` service.

`convert(hsm) -> Result<Hsm, Diagnostic>` rewrites the model's global variable
table in place: every partial-derivative equation is replicated over the spatial
grid as ODE/algebraic equations with finite-difference stencils, sampled spatial
variables become per-grid-point constant variables (`<code>___apx_<i>…`),
boundary conditions are substituted at the grid edges, and the initial values of
the new ODEs are evaluated to numbers. Downstream backends (Task 07) always see
a plain ODE/algebraic system. The crate is IR-only — no parser, translator, or
backend references; its only dependency is `lisma-hsm`.

Like the Kotlin front end, the caller gates the pass on `Hsm::is_pde`
(`LismaCompiler` runs the converter only for PDE models); running `convert` on a
non-PDE model degenerates to computing constant values.

## Module map

| Kotlin source                             | module            | contents                                        |
|-------------------------------------------|-------------------|-------------------------------------------------|
| `fdm/FDMConverter`                        | `converter`       | the phase pipeline + stencils                   |
| `fdm/FDMIndexIterator`, `fdm/FDMIndexedApxVar` | `grid`       | grid-point enumeration, per-point constants     |
| `core/service/PDEInitialValueCalculator`  | `initial_value`   | compile-time constant/initial evaluation        |
| `fdm/FDMStatic` (`APX_PREFIX`)            | `converter`       | the `___apx` name prefix                        |
| — (Java `HashMap` key-set order)          | `java_hash_order` | the reference's iteration-order emulation       |
| (differential tooling)                    | `dump`            | canonical structural dump of a variable table   |

`fdm/FDMContext` is deliberately **not** ported: it is legacy scaffolding with
no consumers (`FDMConverter` carries its own approximation lists and name
mapping).

The conversion phases (identical order to the reference): heal (re-point
operands onto table objects) → prepare (approximated equations = PDEs plus the
transitive closure of equations referencing them or sampled spatial variables;
grid iterator) → generate object (per grid point: point constants + equation
copies) → correct right parts (substitute grid-point names, expand PDE operands
into stencils, re-map initial conditions) → initial condition phase (empty in
the reference) → bounds phase (empty in the reference) → finish (remove the
source PDEs/spatial variables, evaluate the new ODEs' initial values).

## Parity with the Kotlin reference

`cargo test -p lisma-fdm` runs:

* unit tests for the stencils, the initial-value calculator (degree-based
  `sin`/`cos`, the unary-plus fall-through bug), and the error paths;
* `tests/differential.rs`, which converts the PDE fixtures — five hand-built
  (mirroring the driver's `Fixtures.java`) plus the corpus `ozone` model
  through the real front-end chain (parse → translate) — with this crate and
  the reference `FDMConverter` (separate Java driver), and compares the
  canonical dumps (input and converted stages) byte-for-byte.

The goldens in `tests/golden/` freeze the reference discretization (stencil
shapes, grid indexing, boundary substitution, `___apx` naming, computed initial
values). The driver and the regeneration procedure are documented in the header
of `tests/differential.rs`; `dump.rs` is the Rust side of the dump format.

### Reference quirks preserved on purpose

* **Postfix token order.** Stencils are built in the reference's token order
  (e.g. second-order: `[i-1, 2, i, *, -, i+1, +, step², /]`) while the
  expression keeps its original `type`; the JVM backend consumes them as-is.
* **`Math.pow(step, 2.0)`** stencil denominator and float artifacts
  (`0.2 * 0.2 = 0.04000000000000001`) — reproduced exactly, including in the
  generated grid-point constant values.
* **Degree-based `sin`/`cos`** in `initial_value` (the calculator converts
  degrees to radians internally).
* **Unary-plus switch fall-through** in `initial_value` (a reference bug,
  ported as-is, pinned by a unit test).
* **Neumann BCs replace the whole derivative** at the boundary grid point
  (`derOrder > 0` branches in `addSubst`); Dirichlet conditions replace only
  the missing stencil neighbour.
* **`HashMap` key-set iteration order.** The reference's `preparePhase`
  iterates its `HashMap`-backed variable table, so the approximated-variable
  order — which fixes which `___apx` name component belongs to which spatial
  variable and which grid axis the odometer counts fastest — is hash-based,
  not declaration-based. The converter replays the IR's insertion-ordered keys
  through a faithful model of `java.util.HashMap` (`java_hash_order`, a
  replica of the backend's canonical copy) and collects in that order: the
  conversion is independent of the model's declaration order and matches the
  reference for any order. The `ozone2d` fixture declares `z` before `x` (the
  corpus order) while the reference driver declares `x` before `z` — the
  frozen goldens match either way, pinning this.
* **`BY_NUMBER_OF_PIECES n`** yields `n` grid points at `from + (i-1)·step`
  with `step = (to - from)/n` — the domain endpoint is *not* a grid point.

### Documented divergences

* **Error policy.** Kotlin's `convert()` wraps every phase in `try/catch`,
  prints the stack trace, and returns the half-converted model. This port
  surfaces failures as `Diagnostic` (reference messages kept verbatim, typos
  included: `Calculator don't undastand …`, `Cant find mapped variable`) and
  aborts on the first malformed input.
* **Constant loop detection.** The reference's `avoidLoopCheck` never inserts
  codes into its path set (dead check), so a self-referencing constant recurses
  until the JVM stack dies. The port implements the check's evident intent
  (path-based detection) and returns `Diagnostic("Const contain loop!")`.
  Path-based (not visited-based) insertion keeps repeated references to the
  same constant in sibling positions false-positive-free.
* **Shared right parts.** Java shares the original right-part expression object
  between the source equation and all its grid copies; the port clones per
  copy. `correctRightParts` never mutates the old expression in place (it
  builds a fresh one), so the two are equivalent.
* **Iteration order.** hsm-core's table is a `HashMap` (unspecified iteration
  order); the IR port is insertion-ordered. With one spatial variable this is
  invisible; with several, the declaration order fixes which `___apx` name
  component belongs to which spatial variable. The fixtures pin the reference
  driver's observed order (see `tests/fixtures/mod.rs`); if a JDK change ever
  flips it, regenerate the goldens and swap the declaration order.

## PDE corpus for Task 10

Of the 36 `e2e-tests/models/*.lisma` models, exactly **one** is a PDE model:

* **`ozone.lisma`** — the only corpus model with sampled spatial variables
  (`var z[30, 50] step 5; var x[0, 20] step 5;`) and `D(...)` operands
  (`C1' = Kh* D(C1, x, 2) + R1;`, `C2' = Kh* D(C2, x, 2) + R2;`).

Notes for the end-to-end verification (Task 10):

* Ozone declares `z` **before** `x`, but only differentiates over `x`; `z` is
  still replicated (it is a sampled spatial variable), so the grid is the 4×4
  Cartesian product and generated names carry two index components. The name
  components follow the reference's `HashMap` key order (`x` before `z` for
  ozone's keys), replayed by the converter — verified byte-identical against
  the live Kotlin chain: both the translated and converted dumps are frozen as
  the `ozone` fixture's goldens, and the corpus model itself is a fixture.
* Ozone has boundary edges on **both** `x` and `z` (`edge C1=0 on z both;`
  etc.), but `z` boundaries are inert for the conversion: `addSubst` only
  queries boundaries of the operand's own spatial variable (`x`).
* `Kv = pow(10, -8) * exp(z/5)` is an algebraic equation referencing a sampled
  variable — it joins the approximation via the passive closure and gets grid
  copies (exercised by the `coupled` fixture).
* The legacy 1-D heat model (`docs/legacy/model-examples-pde.md`,
  `T' = (a*D(T,x,2))/pxc`) is **not** in the corpus; the `heat_dirichlet`,
  `heat_neumann`, and `advection` fixtures mirror it and the first-order
  stencil shape.