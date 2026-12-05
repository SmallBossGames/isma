package ru.nstu.isma.e2e

import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths

/**
 * Curated run parameters for the legacy model corpus (the `models/` directory,
 * `*.lisma` files).
 *
 * ## Corpus provenance
 *
 * `docs/legacy/examples/models-isma-2016/` (legacy ISMA 2015–2016 `.txt`
 * model sources). Each file was copied verbatim except one mechanical rewrite
 * of the initial-condition syntax required by the current compiler grammar:
 *
 * ```
 * <var> (0) = <value>   →   <var>(t0) = <value>
 * ```
 *
 * No semantic edits. [ALL] is the authoritative list; the test suite fails if
 * the directory and the manifest disagree in either direction.
 *
 * ## Excluded legacy models
 *
 * Pre-existing toolchain defects or mathematical impossibilities (evidence
 * collected 2026-12 by the e2e scan; see README.md):
 *
 * | Model | Reason |
 * |---|---|
 * | `ozone` | PDE model, known parse problem in the current compiler |
 * | `redplot` | no initial conditions; also hits a compiler codegen bug |
 * | `2tanks` | compiler codegen bug: algebraic equations depending on other algebraic equations emit `a.getValue(..)` into a generated `AnalyzedHybridSystem` that has no `a` symbol |
 * | `shassi` | same codegen bug |
 * | `Ex11` | Robertson-type chemistry, |lambda|~1e8: explicit methods need h <= 1e-8 (~1e8 steps/run, GB-scale streams); only 3/10 methods complete at any feasible step |
 * | `2Ex4` | y4/y5 block has a positive real eigenvalue ~ +1e7 -> growth e^(1e7*t), overflows IEEE double at t ~ 7e-5; unsimulatable at any meaningful horizon |
 * | `stickSlip2` | event deadlock: 3-6 methods abort with "Integration method made no progress" at every step and configuration tried |
 * | `2Ex5` | Radau 5 fails at every step (Newton divergence at h=0.01, hang at h=0.001, rc=1 at h=1e-4); 9/10 at best |
 *
 * ## Runge-Kutta 2-3 special mode
 *
 * [RK23_METHOD] runs with `--accuracy-enabled` (its designed, step-controlled
 * mode) while every other method runs fixed-step. Reason: `Rk23Method.runStep`
 * (isma-solver/lib/rk23) computes the next state `yNext` only inside the
 * `if (params.accuracyEnabled)` branch — with the flag off the retry loop
 * breaks immediately and the all-zero `yNext` is copied into the state, so
 * fixed-step runs emit zeros for every model (confirmed 2026-12; solver fix
 * is outside this project's scope). In accuracy mode RK2-3 is correct
 * (Ex2 -> y1(1) = e) and matches the event-model consensus (ball/2masses/sedlo).
 * Once the fixed-step path is fixed, drop the special case here and in
 * `LegacyModelsE2eTest`.
 *
 * ## Run parameters and tolerances
 *
 * `start`/`end` come from each model's legacy header comments (`// t_k = ..`)
 * where present; models without comments use the horizons of the legacy
 * verification suite (the former `isma-solver/tests/legacy_models.py` Python
 * harness, since removed; its horizons are preserved here). Exception: `2Ex3`
 * overflows IEEE double at t~0.3 (1e434 > DBL_MAX); at t=0.2 all ten methods
 * complete.
 *
 * Steps are FIXED (accuracy control off on purpose — see README.md): with
 * step adaptation, methods whose steps grow can jump over short-lived event
 * horizons, which would compare different trajectories instead of different
 * truncation errors. Per-model steps were calibrated empirically (probe
 * 2026-12): at the chosen step the worst cross-method deviation — over all
 * ten methods including RK2-3 in accuracy mode — fits the default tolerance
 * below; no per-model tolerance overrides are needed.
 *
 * Tolerances: cross-method agreement is checked against the per-column
 * median of all methods, `|v - median| <= atol + rtol * max(|median|, |v|)`.
 * Rationale: the median is robust to a single outlier method; the mixed
 * absolute/relative form covers decaying solutions (values -> ~0, where
 * relative error is meaningless but absolute error is bounded) and
 * oscillatory phase drift (relative term).
 */
data class ModelCase(
    val name: String,
    val start: Double,
    val end: Double,
    val step: Double,
    val atol: Double = DEFAULT_ATOL,
    val rtol: Double = DEFAULT_RTOL,
    val note: String = "",
) {
    companion object {
        // Empirically calibrated defaults (README.md "Tolerance calibration"):
        // every corpus model's worst cross-method deviation at its chosen step
        // fits these bounds; headroom included.
        const val DEFAULT_ATOL = 1e-3
        const val DEFAULT_RTOL = 5e-2

        /** RK2-3 runs in accuracy mode only — see class KDoc "Runge-Kutta 2-3 special mode". */
        const val RK23_METHOD = "Runge-Kutta 2-3"
        const val RK23_ACCURACY = 1e-6

        val ALL: List<ModelCase> = listOf(
            // --- Novikov test problems: horizons from legacy hints, steps calibrated ---
            ModelCase("Ex1", 0.0, 1.0, 0.01,
                note = "stiff decay y'=-100y; values decay to ~0, absolute tolerance governs"),
            ModelCase("Ex2", 0.0, 1.0, 0.01),
            ModelCase("Ex3", 0.0, 1.0, 0.001),
            ModelCase("Ex4", 0.0, 50.0, 0.00029),
            ModelCase("Ex5", 0.0, 20.0, 1e-5),
            ModelCase("Ex6", 0.0, 200.0, 0.017),
            ModelCase("Ex7", 0.0, 100.0, 1e-4),
            ModelCase("Ex8", 0.0, 500.0, 0.02),
            ModelCase("Ex9", 0.0, 20.0, 0.05),
            ModelCase("Ex10", 0.0, 20.0, 0.0005),
            ModelCase("Ex12", 0.0, 10.0, 0.01),
            ModelCase("Ex13", 0.0, 20.0, 0.0002),
            ModelCase("Ex14", 0.0, 1.0, 0.0068),
            ModelCase("Ex15", 0.0, 0.1, 0.001),
            ModelCase("Ex16", 0.0, 20.0, 0.01),
            ModelCase("Ex17", 0.0, 20.0, 0.01),
            ModelCase("Ex18", 0.0, 20.0, 1e-5,
                note = "Kepler orbit (e=0.1), ~3.2 revolutions; first-order methods accumulate phase error, step calibrated"),
            ModelCase("Ex19", 0.0, 20.0, 0.004),
            ModelCase("Ex20", 0.0, 20.0, 0.0001),
            ModelCase("Ex21", 0.0, 0.5, 1e-5,
                note = "exponential growth modes (e^{60t}); Implicit Euler amplitude error forces a small step"),
            ModelCase("Ex22", 0.0, 1.0, 1e-5),
            ModelCase("Ex23", 0.0, 20.0, 0.01),
            ModelCase("Ex24", 0.0, 20.0, 0.01),
            ModelCase("Ex25", 0.0, 4.0, 0.0005),
            ModelCase("2Ex1", 0.0, 1.0, 1e-6,
                note = "stiff with growing oscillatory modes e^{100t} (~1e43 at t=1); step calibrated for phase agreement"),
            ModelCase("2Ex2", 0.0, 1.0, 1e-4),
            // 2Ex3: shortened horizon (legacy t_k=1 overflows IEEE double — e^{1000t})
            ModelCase("2Ex3", 0.0, 0.2, 1e-7,
                note = "legacy t_k=1 unsimulatable in double (e^{1000t} overflow); t=0.2 keeps values <= ~1e87; step calibrated for y4/y5 phase agreement"),
            ModelCase("2Ex6", 0.0, 1.0, 1e-4),
            // --- Hybrid/event models ---
            ModelCase("ball", 0.0, 4.0, 0.002,
                note = "bounce event at t~1.43; step calibrated for event-timing agreement"),
            ModelCase("2masses", 0.0, 6.0, 0.002,
                note = "spring collision event at t~1.77"),
            ModelCase("sedlo", 0.0, 12.0, 0.001,
                note = "saddle transition events; at legacy h=0.01 Euler misses the first transition entirely"),
            // --- ODE models without legacy hints ---
            ModelCase("2equations", 0.0, 200.0, 0.0003,
                note = "van der Pol (mu=100) relaxation oscillation; step calibrated for phase agreement"),
        )

        fun modelsDir(): Path =
            Paths.get(System.getProperty("e2e.modelsDir", "models")).toAbsolutePath()

        /** Fails if the corpus on disk and the manifest disagree in either direction. */
        fun validateCorpus(dir: Path) {
            val onDisk = Files.list(dir).use { stream ->
                stream.map { it.fileName.toString() }.filter { it.endsWith(".lisma") }.sorted().toList()
            }
            val manifest = ALL.map { "${it.name}.lisma" }.sorted()
            val missing = manifest.filterNot { it in onDisk }
            val unexpected = onDisk.filterNot { it in manifest }
            check(missing.isEmpty()) { "manifest lists models absent from $dir: $missing" }
            check(unexpected.isEmpty()) { "models on disk without manifest entry: $unexpected" }
        }
    }
}