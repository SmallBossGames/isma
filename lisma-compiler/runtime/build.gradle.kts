plugins {
    alias(libs.plugins.kotlin.jvm)
    alias(libs.plugins.java.modules)
}

dependencies {
    // calcmodel types are exposed through the public API (CompiledLismaModel)
    api(project(":lisma-compiler:hsm-jvm-calcmodel"))
}
