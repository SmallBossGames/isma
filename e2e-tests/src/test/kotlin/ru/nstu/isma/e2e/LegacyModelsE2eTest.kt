package ru.nstu.isma.e2e

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.BeforeAll
import org.junit.jupiter.api.Test
import org.junit.jupiter.params.ParameterizedTest
import org.junit.jupiter.params.provider.MethodSource
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths
import java.util.concurrent.ConcurrentHashMap
import java.util.stream.Stream
import kotlin.math.abs
import kotlin.math.max

/**
 * End-to-end verification of the ISMA CLI toolchain on the legacy model
 * corpus: every model is compiled with the bundle's `lisma-compiler-cli` and
 * simulated with EVERY method exposed by `simulation-runner-cli
 * --list-methods`; all methods must complete and agree numerically on the
 * same model (cross-method comparison against the per-column median).
 *
 * See ModelManifest.kt for corpus provenance, run parameters, and tolerance
 * rationale; README.md for how to run.
 */
class LegacyModelsE2eTest {
    companion object {
        private lateinit var workDir: Path
        private lateinit var methods: List<String>
        private lateinit var compiler: CompilerCli
        private val runner = RunnerCli()
        private val compiled = ConcurrentHashMap<String, Path>()

        @JvmStatic
        fun modelCases(): Stream<ModelCase> = ModelCase.ALL.stream()

        @JvmStatic
        @BeforeAll
        fun setUp() {
            val dir = ModelCase.modelsDir()
            ModelCase.validateCorpus(dir)
            workDir = Paths.get(System.getProperty("user.dir")).resolve("build").resolve("e2e-work")
            Files.createDirectories(workDir)
            compiler = CompilerCli(workDir)
            methods = runner.listMethods()
            assertTrue(methods.isNotEmpty(), "runner CLI exposes no integration methods")
            println(
                "e2e matrix: ${ModelCase.ALL.size} models x ${methods.size} methods " +
                    "= ${ModelCase.ALL.size * methods.size} simulation runs; methods: $methods",
            )
        }

        private fun compileModel(case: ModelCase): Path =
            compiled.getOrPut(case.name) {
                val source = Files.readString(dir().resolve("${case.name}.lisma"))
                compiler.compile(case.name, source)
            }

        private fun dir(): Path = ModelCase.modelsDir()
    }

    @Test
    fun corpusMatchesManifest() {
        ModelCase.validateCorpus(ModelCase.modelsDir())
        assertEquals(ModelCase.ALL.size, ModelCase.ALL.map { it.name }.toSet().size)
    }

    @ParameterizedTest(name = "{0}")
    @MethodSource("modelCases")
    fun modelRunsOnAllMethodsWithCrossMethodAgreement(case: ModelCase) {
        val classFile = compileModel(case)
        val finals = mutableListOf<Pair<String, Map<String, Double>>>()
        val problems = mutableListOf<String>()

        for (method in methods) {
            // RK2-3 runs in accuracy mode only — its fixed-step path zeroes the
            // state (Rk23Method.runStep computes yNext only under
            // accuracyEnabled); see ModelManifest KDoc.
            val rk23 = method == ModelCase.RK23_METHOD
            val result = runner.run(
                classFile, method, case.start, case.end, case.step,
                accuracy = if (rk23) ModelCase.RK23_ACCURACY else null,
                accuracyEnabled = rk23,
            )
            if (result.exitCode != 0 || result.timedOut) {
                problems += "$method: exit=${result.exitCode} timedOut=${result.timedOut} stderr=${result.stderr.take(400)}"
                continue
            }
            val parsed = try {
                ResultBinary.parse(result.bytes ?: ByteArray(0))
            } catch (e: Exception) {
                problems += "$method: result parse error: ${e.message}"
                continue
            }
            val firstT = parsed.firstRow[parsed.timeColumn]
            val lastT = parsed.lastRow[parsed.timeColumn]
            if (abs(firstT - case.start) > 1e-9) {
                problems += "$method: first TIME=$firstT, expected ${case.start}"
            }
            if (abs(lastT - case.end) > 1e-6) {
                problems += "$method: last TIME=$lastT, expected end=${case.end} (did not run to completion)"
            }
            val state = parsed.stateOf(parsed.lastRow)
            for ((key, value) in state) {
                // Only non-finite values are per-method defects; large finite
                // values can be genuine dynamics (e.g. e^{100t} growth modes in
                // the 2Ex stiff models reach ~1e43) — explosive disagreement is
                // caught by the cross-method agreement check below.
                if (!value.isFinite()) {
                    problems += "$method: non-finite state $key=$value (diverged)"
                }
            }
            finals += method to state
        }

        assertTrue(
            problems.isEmpty(),
            "model ${case.name} failed on some method(s):\n" + problems.joinToString("\n"),
        )

        // Cross-method agreement: per state column, every method within
        // atol + rtol * max(|median|, |value|) of the column median.
        val columns = finals.flatMap { it.second.keys }.toSortedSet()
        for (column in columns) {
            val values = finals.map { (method, state) ->
                val v = state[column]
                assertNotNull(v, "$method has no column $column")
                method to v!!
            }
            val sorted = values.map { it.second }.sorted()
            val n = sorted.size
            val median = if (n % 2 == 1) sorted[n / 2] else (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
            for ((method, v) in values) {
                val deviation = abs(v - median)
                val bound = case.atol + case.rtol * max(abs(median), abs(v))
                assertTrue(
                    deviation <= bound,
                    "model ${case.name} column $column: method '$method' value $v deviates " +
                        "$deviation from cross-method median $median " +
                        "(bound ${case.atol} + ${case.rtol} * max(|median|, |value|))",
                )
            }
        }
    }
}