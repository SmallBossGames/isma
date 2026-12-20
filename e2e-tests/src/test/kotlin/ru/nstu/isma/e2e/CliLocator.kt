package ru.nstu.isma.e2e

import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths

/**
 * Resolves the CLI launch scripts of the built bundle, following the repo
 * convention: `ISMA_COMPILER_CLI` / `ISMA_RUNNER_CLI` env vars win,
 * otherwise the bundle under the repository root (`build/bundle/...`).
 *
 * The native-lane locators ([runnerNativeCli], [nativeCompilerCli]) follow
 * the same convention with three changes: the env var still wins, then the
 * local cargo release build (the native lane needs a compiler/runner pair
 * consistent with the current artifact ABI — a bundle snapshot can predate
 * `--target native` until the bundle task restages it), then the bundle
 * path; and a miss yields null instead of an error, so the native lane can
 * skip cleanly while the JVM lane keeps its hard requirement.
 */
object CliLocator {
    val compilerCli: Path by lazy { locate("ISMA_COMPILER_CLI", "build/bundle/lisma-compiler-cli-app/bin/lisma-compiler-cli") }
    val runnerCli: Path by lazy { locate("ISMA_RUNNER_CLI", "build/bundle/simulation-runner-cli-app/bin/simulation-runner-cli") }

    /**
     * `simulation-runner-native` for the e2e native lane: `ISMA_RUNNER_NATIVE_CLI`
     * env var, else the local cargo release build, else the bundle path (the
     * bundle wires it with the bundle task). Null when none is found (the
     * lane skips cleanly).
     */
    val runnerNativeCli: Path? by lazy {
        locateOptional(
            "ISMA_RUNNER_NATIVE_CLI",
            listOf(
                "rust/isma-runner/target/release/simulation-runner-native",
                "build/bundle/simulation-runner-native-app/bin/simulation-runner-native",
            ),
        )
    }

    /**
     * Compiler CLI for the native lane — the same binary as [compilerCli]
     * (`--target` selects the backend): `ISMA_COMPILER_CLI` env var, else
     * the local cargo release build, else the bundle path. The local build
     * precedes the bundle so the lane never pairs a pre-native-target bundle
     * compiler (which ignores `--target` and emits a `.class`) with a
     * current runner. Null when none is found (the lane skips cleanly).
     */
    val nativeCompilerCli: Path? by lazy {
        locateOptional(
            "ISMA_COMPILER_CLI",
            listOf(
                "rust/lisma/target/release/lisma-compiler-cli",
                "build/bundle/lisma-compiler-cli-app/bin/lisma-compiler-cli",
            ),
        )
    }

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

    /**
     * Like [locate], but tries each relative path at every ancestor
     * directory (candidates in the given order at each level) and returns
     * null when nothing is found. A set-but-invalid env var is still a hard
     * error.
     */
    private fun locateOptional(envVar: String, relatives: List<String>): Path? {
        System.getenv(envVar)?.takeIf { it.isNotBlank() }?.let {
            val p = Paths.get(it)
            require(Files.isExecutable(p)) { "$envVar points to a non-executable file: $p" }
            return p
        }
        var dir: Path? = Paths.get(System.getProperty("user.dir")).toAbsolutePath()
        while (dir != null) {
            for (relative in relatives) {
                val candidate = dir.resolve(relative)
                if (Files.isExecutable(candidate)) return candidate
            }
            dir = dir.parent
        }
        return null
    }
}