rootProject.name = "isma"

//JAVA 11+ projects

// rust/isma-ui and rust/grin are git submodules (standalone Rust/cargo projects),
// deliberately kept out of this Gradle build; built separately by .ci-cd/build-bundle.sh

// The seven Kotlin compiler front-end + language-server modules were
// rewritten in Rust (the rust/lisma/ cargo workspace) and deleted here after
// differential parity (see docs/todo/rust-compiler-lsp/). The JVM runtime
// side stays: calcmodel (types the emitted .class links against) + runtime
// (LismaModelRuntime the runner loads models with).
include("lisma-compiler:hsm-jvm-calcmodel")
include("lisma-compiler:runtime")

include("isma-solver:api")
include("isma-solver:core")
include("isma-solver:lib-utils")
include("isma-solver:lib-meta")
include("isma-solver:lib-rk")
include("isma-solver:lib:euler")
include("isma-solver:lib:rk2")
include("isma-solver:lib:rk3")
include("isma-solver:lib:rk31")
include("isma-solver:lib:rkmerson")
include("isma-solver:lib:rkfehlberg")
include("isma-solver:lib:rk23")
include("isma-solver:lib:implicit-euler")
include("isma-solver:lib:mk22")
include("isma-solver:lib:radau5")
include("isma-solver:cli")

//Java 8 projects


// Java 8 legacy
//include "grin:gui:simple"
//include("isma-app")
//include("isma-ui")
//include("isma-ui-graph")
//include("isma-distrib")
//include("isma-intg-demo")
//include("isma-core")
//include("isma-tools")
//include("state-chart")

// Legacy
//include("isma-intg-server:isma-intg-server-common")
//include("isma-intg-server:isma-intg-server-api")
//include("isma-intg-server:isma-intg-server-client")
//include("isma-intg-server:isma-intg-server-tests")
//include("isma-intg-core-solvers-parallel")
//include("isma-intg-parallel-ignite")
//include("isma-intg-demo-problems")

// CLI end-to-end tests (compiles legacy models with the bundle CLIs and
// verifies cross-method agreement; requires build/bundle/ — see e2e-tests/README.md)
include("e2e-tests")
include("isma-jvm-lib:exchange-format")

