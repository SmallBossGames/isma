plugins {
    alias(libs.plugins.kotlin.jvm)
    alias(libs.plugins.java.modules)
}

// The method API is pure: no compiler, no logging, no coroutines.
