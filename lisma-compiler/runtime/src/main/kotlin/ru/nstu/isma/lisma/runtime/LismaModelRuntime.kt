package ru.nstu.isma.lisma.runtime

import ru.nstu.isma.compiler.hsm.jvm.calcmodel.HybridSystem
import ru.nstu.isma.compiler.hsm.jvm.calcmodel.InitialStateProvider
import java.io.File

/**
 * A LISMA model loaded from a compiled `.class` file, ready to be launched.
 *
 * The compiled class is the final model artifact: equations, transitions and
 * initial conditions are all generated Java code — no intermediate
 * representation is embedded. [hybridSystem] is the instantiated analyzed
 * hybrid-system class.
 */
public class CompiledLismaModel internal constructor(
    private val model: InitialStateProvider,
) {
    public val hybridSystem: HybridSystem = model as HybridSystem

    /**
     * The initial state vector for an integration starting at [startTime]:
     * the model's baked-in initial conditions, with the TIME variable set to
     * [startTime].
     */
    public fun initialState(startTime: Double): DoubleArray = model.initialState(startTime)
}

/**
 * Minimal public API for launching a model from a compiled `.class` file
 * (produced by the LISMA compiler).
 *
 * Each [load] defines the class in a fresh class loader (parented to the loader
 * that sees the calcmodel types) because every compiled model produces the same
 * fully-qualified class name.
 */
public object LismaModelRuntime {

    /**
     * Loads a model from the bytes of a compiled `.class` file.
     *
     * @throws IllegalStateException if the class cannot be defined or instantiated.
     */
    public fun load(classBytes: ByteArray): CompiledLismaModel {
        val loader = object : ClassLoader(HybridSystem::class.java.classLoader) {
            fun defineGeneratedClass(): Class<*> =
                defineClass(GENERATED_CLASS_NAME, classBytes, 0, classBytes.size)
        }

        return try {
            val instance = loader.defineGeneratedClass()
                .getDeclaredConstructor()
                .newInstance()
            CompiledLismaModel(instance as InitialStateProvider)
        } catch (e: Exception) {
            throw IllegalStateException("Failed to load compiled hybrid-system class", e)
        }
    }

    /** Loads a model from a compiled `.class` file on disk. */
    public fun load(file: File): CompiledLismaModel = load(file.readBytes())

    private const val GENERATED_CLASS_NAME = "ru.nstu.isma.core.simulation.controller.AnalyzedHybridSystem"
}