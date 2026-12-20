package ru.nstu.isma.e2e

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions
import org.junit.jupiter.api.BeforeAll
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.condition.EnabledOnOs
import org.junit.jupiter.api.condition.OS
import org.junit.jupiter.params.ParameterizedTest
import org.junit.jupiter.params.provider.MethodSource
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import java.util.stream.Stream
import kotlin.math.abs

/**
 * Native lane of the e2e suite: the same corpus and manifest run parameters
 * as [LegacyModelsE2eTest], driven through the native toolchain —
 * `lisma-compiler-cli --target native` (cdylib artifact) +
 * `simulation-runner-native` (dlopen runner; its CLI contract is mirrored
 * from the JVM runner, so [RunnerCli] drives it unchanged).
 *
 * Gates:
 *  1. **native cross-method agreement** — every model compiled with the
 *     native target and simulated with every method on the native runner;
 *     the JVM lane's per-column median rule ([AgreementRule]) applied to
 *     native streams;
 *  2. **cross-backend agreement** — every model compiled by both backends
 *     and simulated by both runners; JVM and native finals pooled per column
 *     under the same rule (labels "<method> [jvm]" / "<method> [native]").
 *     This is the semantic gate for "no behavior loss"; bit-exactness is not
 *     promised across backends (glibc libm vs JVM `Math` differ at ulp
 *     level), the manifest tolerances are the bar;
 *  3. **cancellation** — SIGTERM mid-run exits 0 with a valid partial
 *     stream (header + complete rows, TIME monotone, run cut short).
 *
 * Hybrid/event cases (sedlo, stickSlip2, 2tanks, ball, 2masses) are covered
 * like the rest of the corpus: transition timing and event columns fall
 * under the per-column rule.
 *
 * The lane skips cleanly (with a message) when the native tools cannot be
 * resolved: [CliLocator.runnerNativeCli] / [CliLocator.nativeCompilerCli]
 * check the `ISMA_RUNNER_NATIVE_CLI` / `ISMA_COMPILER_CLI` env vars, then
 * the bundle, then the local cargo release builds. The JVM lane is
 * unaffected.
 */
class NativeModelsE2eTest {
    companion object {
        private lateinit var workDir: Path
        private lateinit var nativeRunnerCli: Path
        private lateinit var nativeMethods: List<String>
        private lateinit var compiler: CompilerCli
        private lateinit var nativeRunner: RunnerCli
        private val jvmRunner: RunnerCli by lazy { RunnerCli() }
        private val jvmMethods: List<String> by lazy { jvmRunner.listMethods() }
        private val compiledArtifacts = ConcurrentHashMap<String, Path>()
        private val nativeFinals = ConcurrentHashMap<String, List<Pair<String, Map<String, Double>>>>()
        private val jvmFinals = ConcurrentHashMap<String, List<Pair<String, Map<String, Double>>>>()

        @JvmStatic
        fun modelCases(): Stream<ModelCase> = ModelCase.ALL.stream()

        @JvmStatic
        @BeforeAll
        fun setUp() {
            val runner = CliLocator.runnerNativeCli
            val compilerPath = CliLocator.nativeCompilerCli
            if (runner == null || compilerPath == null) {
                val missing = mutableListOf<String>()
                if (runner == null) missing += "simulation-runner-native (env ISMA_RUNNER_NATIVE_CLI)"
                if (compilerPath == null) missing += "lisma-compiler-cli supporting --target native (env ISMA_COMPILER_CLI)"
                val message = "native lane skipped: not found: ${missing.joinToString("; ")} — " +
                    "build them locally (cargo build --release in rust/isma-runner and rust/lisma) " +
                    "or build the bundle (./.ci-cd/build-bundle.sh)"
                println(message)
                Assumptions.assumeTrue(false, message)
            }
            ModelCase.validateCorpus(ModelCase.modelsDir())
            workDir = Paths.get(System.getProperty("user.dir")).resolve("build").resolve("e2e-work")
            Files.createDirectories(workDir)
            // assumeTrue(false) above aborts the lane; the assertions below
            // are unreachable when it fired (Kotlin cannot prove that).
            nativeRunnerCli = runner!!
            compiler = CompilerCli(workDir, compilerPath!!)
            nativeRunner = RunnerCli(runner)
            nativeMethods = nativeRunner.listMethods()
            assertTrue(nativeMethods.isNotEmpty(), "native runner CLI exposes no integration methods")
            println(
                "native e2e matrix: ${ModelCase.ALL.size} models x ${nativeMethods.size} methods " +
                    "= ${ModelCase.ALL.size * nativeMethods.size} native simulation runs; " +
                    "runner: $runner; compiler: $compilerPath",
            )
        }

        private fun dir(): Path = ModelCase.modelsDir()

        private fun artifact(case: ModelCase, target: CompilerCli.Target): Path =
            compiledArtifacts.getOrPut("${case.name}.${target.name}") {
                compiler.compile(case.name, Files.readString(dir().resolve("${case.name}.lisma")), target)
            }

        /**
         * Simulates [case] with every [method] on [runner]; mirrors the JVM
         * lane's per-method checks (completion, TIME span, finite state) and
         * fails on any problem. Finals are labeled "<method><labelSuffix>".
         */
        private fun simulateAll(
            case: ModelCase,
            runner: RunnerCli,
            methods: List<String>,
            artifact: Path,
            labelSuffix: String,
        ): List<Pair<String, Map<String, Double>>> {
            val finals = mutableListOf<Pair<String, Map<String, Double>>>()
            val problems = mutableListOf<String>()
            for (method in methods) {
                val result = runner.run(artifact, method, case.start, case.end, case.step)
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
                    // Same rationale as the JVM lane: only non-finite values
                    // are per-method defects; large finite values can be
                    // genuine dynamics and are caught by the agreement check.
                    if (!value.isFinite()) {
                        problems += "$method: non-finite state $key=$value (diverged)"
                    }
                }
                finals += "$method$labelSuffix" to state
            }
            assertTrue(
                problems.isEmpty(),
                "model ${case.name} failed on some method(s):\n" + problems.joinToString("\n"),
            )
            return finals
        }

        private fun nativeFinalsFor(case: ModelCase): List<Pair<String, Map<String, Double>>> =
            nativeFinals.getOrPut(case.name) {
                simulateAll(case, nativeRunner, nativeMethods, artifact(case, CompilerCli.Target.NATIVE), " [native]")
            }

        private fun jvmFinalsFor(case: ModelCase): List<Pair<String, Map<String, Double>>> =
            jvmFinals.getOrPut(case.name) {
                simulateAll(case, jvmRunner, jvmMethods, artifact(case, CompilerCli.Target.JVM), " [jvm]")
            }
    }

    @ParameterizedTest(name = "{0}")
    @MethodSource("modelCases")
    fun nativeModelRunsOnAllMethodsWithCrossMethodAgreement(case: ModelCase) {
        AgreementRule.checkPerColumnMedian(case.name, nativeFinalsFor(case), case.atol, case.rtol)
    }

    @ParameterizedTest(name = "{0}")
    @MethodSource("modelCases")
    fun crossBackendAgreement(case: ModelCase) {
        assertEquals(
            nativeMethods.sorted(), jvmMethods.sorted(),
            "native runner exposes a different method set than the JVM runner",
        )
        val pooled = jvmFinalsFor(case) + nativeFinalsFor(case)
        AgreementRule.checkPerColumnMedian(case.name, pooled, case.atol, case.rtol)
    }

    /**
     * The cancellation contract: SIGTERM mid-run exits 0 with a valid partial
     * stream — header + complete rows, TIME strictly increasing from the
     * start, run cut short well before the end.
     *
     * The runner's stdout goes to a file, not a pipe: `Process.destroy()`
     * closes the JVM's end of a pipe, so the runner's cancellation flush
     * could race into EPIPE (and the buffered rows would be lost with the
     * closed pipe). A file has no JVM-side end — the child's fd is its own,
     * its flush always succeeds, and the partial stream stays readable.
     * POSIX-only: SIGTERM semantics (Windows `destroy` is TerminateProcess).
     */
    @Test
    @EnabledOnOs(OS.LINUX, OS.MAC)
    fun sigtermMidRunExitsZeroWithValidPartialStream() {
        // Horizon no run completes within the test window: SIGTERM must land
        // mid-integration (mirrors the runner's own cancellation tests).
        val case = ModelCase.ALL.first { it.name == "ball" }
        val outFile = workDir.resolve("cancellation-${case.name}.bin")
        val errFile = workDir.resolve("cancellation-${case.name}.err")
        Files.deleteIfExists(outFile)
        Files.deleteIfExists(errFile)
        val proc = ProcessBuilder(
            nativeRunnerCli.toString(),
            "--model", artifact(case, CompilerCli.Target.NATIVE).toString(),
            "--start", "0",
            "--end", "1e15",
            "--step", "1",
            "--method", "Euler",
        ).redirectOutput(outFile.toFile()).redirectError(errFile.toFile()).start()
        proc.outputStream.close()

        // Wait until the file shows the header and two complete rows (the
        // header flushes first; rows flush as the runner's write buffer
        // fills), then cancel.
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(60)
        var bytes = Files.readAllBytes(outFile)
        var ready = false
        while (!ready) {
            val header = ResultBinary.tryParseHeader(bytes)
            ready = header != null && bytes.size >= header.first + 2 * header.second * 8
            if (!ready) {
                if (System.nanoTime() > deadline) {
                    proc.destroyForcibly()
                    throw AssertionError("runner emitted no header/rows within 60s (stream size ${bytes.size})")
                }
                Thread.sleep(1)
                bytes = Files.readAllBytes(outFile)
            }
        }

        proc.destroy() // SIGTERM on Linux
        val finished = proc.waitFor(120, TimeUnit.SECONDS)
        if (!finished) {
            proc.destroyForcibly()
            throw AssertionError("native runner did not exit within 120s of SIGTERM")
        }

        val exit = proc.exitValue()
        val stderr = String(Files.readAllBytes(errFile), Charsets.UTF_8)
        assertEquals(0, exit, "clean cancellation must exit 0; stderr: ${stderr.take(400)}")
        bytes = Files.readAllBytes(outFile)
        // Shape: well-formed stream — header + whole rows, at least a start and an end row.
        val parsed = ResultBinary.parse(bytes)
        // TIME strictly increasing from the start point...
        val buf = ByteBuffer.wrap(bytes).order(ByteOrder.BIG_ENDIAN)
        buf.position(2 + parsed.columnNames.sumOf { 2 + it.toByteArray(Charsets.UTF_8).size })
        var previous = Double.NEGATIVE_INFINITY
        var first = Double.NaN
        repeat(parsed.rowCount) {
            val t = buf.double
            if (it == 0) first = t
            check(t > previous) { "TIME must increase across rows: $previous -> $t" }
            previous = t
            buf.position(buf.position() + 8 * (parsed.columnNames.size - 1))
        }
        assertEquals(case.start, first, 1e-9)
        // ...and the run was cut short, not completed.
        assertTrue(previous < 1e15, "the run completed instead of being cut short (last TIME=$previous)")
        println(
            "cancellation: exit 0 after SIGTERM with a ${parsed.rowCount}-row partial stream " +
                "(TIME 0 -> $previous, cut short of 1e15)",
        )
    }
}