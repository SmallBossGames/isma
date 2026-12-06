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
 * | `Ex11` | Robertson-type chemistry, |lambda|~1e8: explicit methods need h <= 1e-8 (~1e8 steps/run, GB-scale streams); only 3/10 methods complete at any feasible step |
 * | `2Ex4` | y4/y5 block has a positive real eigenvalue ~ +1e7 -> growth e^(1e7*t), overflows IEEE double at t ~ 7e-5; unsimulatable at any meaningful horizon |
 * | `2Ex5` | y4/y5 block has a growing oscillatory mode e^(1000t) -> overflows IEEE double at t ~ 0.7 (legacy t_k=1.0 unsimulatable in double); Radau 5's Newton iteration reports divergence near the overflow horizon |
 * | `shassi` | model defect, not a toolchain defect: the stroke s passes the pressure singularity s = Omega01/F (~0.0605) -> p = p01/pow(1 - s*F/Omega01, 1.2) becomes pow(negative, 1.2) = NaN at t ~ 0.169; no state guard fires to prevent the over-compression (state-machine gap at the legacy parameters). Its original exclusion reason (compiler AE codegen) is fixed — shassi compiles and integrates correctly up to the model's own singularity, and the AE chain's ~7x phase amplification near it defeats cross-method agreement even before the NaN |
 *
 * ## Runge-Kutta 2-3 fixed-step note
 *
 * RK2-3 used to compute its next state only under `accuracyEnabled`, so
 * fixed-step runs emitted zeros (defect found by this suite, 2026-12). Fixed
 * in `Rk23Method.runStep` (third-order update hoisted out of the accuracy
 * branch); all ten methods now run fixed-step like every other method.
 *
 * ## Run parameters and tolerances
 *
 * `start`/`end` come from each model's legacy header comments (`// t_k = ..`)
 * where present; models without comments use the horizons of the legacy
 * verification suite (the former `isma-solver/tests/legacy_models.py` Python
 * harness, since removed; its horizons are preserved here). Exception: `2Ex3`
 * overflows IEEE double at t~0.3 (1e434 > DBL_MAX); at t=0.2 all ten methods
 * complete. Models added after the 2026-12 toolchain fixes (2tanks,
 * redplot, stickSlip2, ozone) have no legacy horizon hints; their horizons
 * were chosen to cover the models' own event/transition structure and
 * calibrated empirically (per-entry notes).
 *
 * Steps are FIXED (accuracy control off on purpose — see README.md): with
 * step adaptation, methods whose steps grow can jump over short-lived event
 * horizons, which would compare different trajectories instead of different
 * truncation errors. Per-model steps were calibrated empirically (probe
 * 2026-12): at the chosen step the worst cross-method deviation — over
 * all ten methods — fits the default tolerance below; no per-model tolerance
 * overrides are needed.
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
            ModelCase("stickSlip2", 0.0, 10.0, 0.001,
                note = "stick-slip chattering guard; h=0.001 for event-timing agreement (h=0.01 deviates ~0.15)"),
            ModelCase("2tanks", 0.0, 100.0, 0.01,
                note = "valve switches at TIME=60/85; horizon covers both transitions"),
            // --- ODE models without legacy hints ---
            ModelCase("2equations", 0.0, 200.0, 0.0003,
                note = "van der Pol (mu=100) relaxation oscillation; step calibrated for phase agreement"),
            ModelCase("redplot", 0.0, 10.0, 0.001,
                note = "no initial conditions (all default 0); rub-rotor dynamics; h=0.001 for phase agreement (h=0.01 deviates ~0.13)"),
            ModelCase("ozone", 0.0, 100.0, 0.05,
                note = "PDE (FDM 5x5 grid, 120 state columns); explicit methods unstable above h~0.25 (diffusion stability limit) -> h=0.05; full 12h horizon (t_k=43200) exceeds the per-run timeout"),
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