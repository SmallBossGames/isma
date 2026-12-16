package ru.nstu.isma.e2e

import java.nio.file.Files
import java.nio.file.Path
import java.util.concurrent.TimeUnit

/**
 * Adapter for the standalone LISMA compiler CLI.
 * Protocol (UI contract; Rust implementation: rust/isma-ui/crates/domain/src/external/,
 * JavaFX reference doc: docs/isma-ui/03-external-services.md):
 * LISMA source on stdin; exit 0 puts the compiled `.class` at `--out`;
 * exit 1 puts `row:col:message` diagnostics on stdout/stderr.
 */
class CompilerCli(private val workDir: Path) {
    class Failure(val exitCode: Int, val diagnostics: String) :
        RuntimeException("compiler CLI failed with exit $exitCode:\n$diagnostics")

    /** Compiles [source] into [workDir]/<name>.class; returns the class file path. */
    fun compile(name: String, source: String): Path {
        val out = workDir.resolve("$name.class")
        Files.deleteIfExists(out)
        val proc = ProcessBuilder(CliLocator.compilerCli.toString(), "--out", out.toString())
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
        if (!Files.isRegularFile(out)) throw Failure(code, "exit 0 but no .class written; stdout: $stdout")
        return out
    }
}