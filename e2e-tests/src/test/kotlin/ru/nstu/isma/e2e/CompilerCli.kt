package ru.nstu.isma.e2e

import java.nio.file.Files
import java.nio.file.Path
import java.util.concurrent.TimeUnit

/**
 * Adapter for the standalone LISMA compiler CLI.
 * Protocol (UI contract; Rust implementation: rust/isma-ui/crates/domain/src/external/,
 * JavaFX reference doc: docs/isma-ui/03-external-services.md):
 * LISMA source on stdin; exit 0 puts the compiled artifact at `--out`;
 * exit 1 puts `row:col:message` diagnostics on stdout/stderr.
 *
 * [Target.JVM] (the default) is the frozen contract — no extra flag, `.class`
 * artifact. [Target.NATIVE] is purely additive: `--target native`, cdylib
 * artifact loaded by `simulation-runner-native`.
 */
class CompilerCli(
    private val workDir: Path,
    private val cli: Path = CliLocator.compilerCli,
) {
    /** Compiler targets: the frozen JVM default and the additive native target. */
    enum class Target(val cliFlag: String?, val artifactExtension: String) {
        JVM(null, "class"),
        NATIVE("native", "so"),
    }

    class Failure(val exitCode: Int, val diagnostics: String) :
        RuntimeException("compiler CLI failed with exit $exitCode:\n$diagnostics")

    /** Compiles [source] into [workDir]/<name>.<target artifact extension>; returns the artifact path. */
    fun compile(name: String, source: String, target: Target = Target.JVM): Path {
        val out = workDir.resolve("$name.${target.artifactExtension}")
        Files.deleteIfExists(out)
        val command = mutableListOf(cli.toString())
        if (target.cliFlag != null) command += listOf("--target", target.cliFlag)
        command += listOf("--out", out.toString())
        val proc = ProcessBuilder(command)
            .redirectErrorStream(false)
            .start()
        val stderr = StringBuilder()
        val errThread = Thread {
            proc.errorStream.bufferedReader().forEachLine { stderr.append(it).append('\n') }
        }
        errThread.isDaemon = true
        errThread.start()
        proc.outputStream.use { it.write(source.toByteArray()) }
        val stdout = proc.inputStream.bufferedReader().readText()
        errThread.join(5_000)
        val exit = proc.waitFor(120, TimeUnit.SECONDS)
        if (!exit) {
            proc.destroyForcibly()
            throw RuntimeException("compiler CLI timed out for model $name")
        }
        val code = proc.exitValue()
        if (code != 0) throw Failure(code, (stdout + stderr).trim())
        if (!Files.isRegularFile(out)) throw Failure(code, "exit 0 but no artifact written; stdout: $stdout")
        if (target == Target.NATIVE) {
            // A compiler CLI predating --target native ignores the flag and
            // silently writes a .class (CAFEBABE magic) — catch it here instead
            // of as an opaque dlopen failure in the runner.
            val magic = Files.newInputStream(out).use { it.readNBytes(4) }
            if (magic.contentEquals(byteArrayOf(0xCA.toByte(), 0xFE.toByte(), 0xBA.toByte(), 0xBE.toByte()))) {
                throw Failure(
                    code,
                    "compiler ignored --target native and wrote a Java class artifact — the compiler " +
                        "CLI predates the native target; rebuild rust/lisma or restage the bundle",
                )
            }
        }
        return out
    }
}