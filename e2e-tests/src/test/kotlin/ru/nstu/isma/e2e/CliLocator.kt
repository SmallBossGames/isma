package ru.nstu.isma.e2e

import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths

/**
 * Resolves the two CLI launch scripts of the built bundle, following the
 * repo convention: `ISMA_COMPILER_CLI` / `ISMA_RUNNER_CLI` env vars win,
 * otherwise the bundle under the repository root (`build/bundle/...`).
 */
object CliLocator {
    val compilerCli: Path by lazy { locate("ISMA_COMPILER_CLI", "build/bundle/lisma-compiler-cli-app/bin/lisma-compiler-cli") }
    val runnerCli: Path by lazy { locate("ISMA_RUNNER_CLI", "build/bundle/simulation-runner-cli-app/bin/simulation-runner-cli") }

    private fun locate(envVar: String, relative: String): Path {
        System.getenv(envVar)?.takeIf { it.isNotBlank() }?.let {
            val p = Paths.get(it)
            require(Files.isExecutable(p)) { "$envVar points to a non-executable file: $p" }
            return p
        }
        // Gradle runs tests with the working dir set to the project dir
        // (e2e-tests/); walk up until the bundle is found.
        var dir: Path? = Paths.get(System.getProperty("user.dir")).toAbsolutePath()
        while (dir != null) {
            val candidate = dir.resolve(relative)
            if (Files.isExecutable(candidate)) return candidate
            dir = dir.parent
        }
        error(
            "Cannot find $relative (searched up from ${System.getProperty("user.dir")}). " +
                "Build the bundle first (./.ci-cd/build-bundle.sh) or set $envVar.",
        )
    }
}