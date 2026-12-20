package ru.nstu.isma.e2e

import java.nio.file.Path
import java.util.concurrent.TimeUnit

/**
 * Adapter for the standalone simulation runner CLI
 * (isma-solver/cli; flags are a UI contract, see docs/isma-solver/05-cli-and-verification.md).
 * The result binary goes to stdout; stderr carries failure messages only.
 *
 * [cli] selects the binary: the JVM `simulation-runner-cli` by default, or
 * `simulation-runner-native` — its CLI contract is mirrored exactly, so the
 * same flags and stream format apply.
 */
class RunnerCli(private val cli: Path = CliLocator.runnerCli) {
    class Result(
        val exitCode: Int,
        val bytes: ByteArray?,
        val stderr: String,
        val timedOut: Boolean,
    )

    /** Runs [modelClass] with the given integration parameters. */
    fun run(
        modelClass: Path,
        method: String,
        start: Double,
        end: Double,
        step: Double,
        accuracy: Double? = null,
        accuracyEnabled: Boolean = false,
        stabilityEnabled: Boolean = false,
        timeoutSeconds: Long = 300,
    ): Result {
        val cmd = mutableListOf(
            cli.toString(),
            "--model", modelClass.toString(),
            "--start", start.toString(),
            "--end", end.toString(),
            "--step", step.toString(),
            "--method", method,
        )
        if (accuracy != null) {
            cmd += listOf("--accuracy", accuracy.toString())
        }
        if (accuracyEnabled) cmd += "--accuracy-enabled"
        if (stabilityEnabled) cmd += "--stability-enabled"

        val proc = ProcessBuilder(cmd).start()
        val stderr = StringBuilder()
        val errThread = Thread {
            proc.errorStream.bufferedReader().forEachLine { stderr.append(it).append('\n') }
        }
        errThread.isDaemon = true
        errThread.start()
        proc.outputStream.close()

        val bytes = proc.inputStream.use { it.readBytes() }
        val finished = proc.waitFor(timeoutSeconds, TimeUnit.SECONDS)
        if (!finished) {
            proc.destroyForcibly()
            errThread.join(2_000)
            return Result(-1, bytes, stderr.toString() + " (timed out after ${timeoutSeconds}s)", true)
        }
        errThread.join(5_000)
        return Result(proc.exitValue(), bytes, stderr.toString(), false)
    }

    /** Method names exposed by the runner (`--list-methods`, one per line). */
    fun listMethods(): List<String> {
        val proc = ProcessBuilder(cli.toString(), "--list-methods").start()
        val out = proc.inputStream.bufferedReader().readText()
        proc.errorStream.close()
        val exit = proc.waitFor(60, TimeUnit.SECONDS)
        if (!exit) {
            proc.destroyForcibly()
            throw RuntimeException("runner CLI --list-methods timed out")
        }
        check(proc.exitValue() == 0) { "runner CLI --list-methods exited ${proc.exitValue()}" }
        return out.lines().map { it.trim() }.filter { it.isNotEmpty() }
    }
}