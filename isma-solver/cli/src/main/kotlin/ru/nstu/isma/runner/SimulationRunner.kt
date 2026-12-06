package ru.nstu.isma.runner

import ru.nstu.isma.compiler.hsm.core.HSM
import ru.nstu.isma.compiler.hsm.jvm.EquationIndexProvider
import ru.nstu.isma.intg.api.IntegrationMethod
import ru.nstu.isma.intg.api.IntegrationParams
import ru.nstu.isma.intg.core.simulation.HsmSimulationModel
import ru.nstu.isma.lisma.runtime.CompiledLismaModel
import ru.nstu.isma.lisma.runtime.LismaModelRuntime
import ru.nstu.isma.next.integration.services.IntegrationMethodLibraryLoader
import java.io.File
import java.io.OutputStream

/**
 * Runs a numerical simulation of a compiled LISMA model and streams the
 * result to an [OutputStream] in the ISMA exchange binary format.
 *
 * The runner is a thin driver: it loads the model, wraps it in an
 * [HsmSimulationModel], loads the integration method through the service
 * loader, and hands the run over to the method. The method owns the main
 * integration loop (step control, accuracy, stability, events).
 *
 * [params] holds the simulation parameters; [isCancelled] is polled on every
 * integration step so a shutdown (SIGTERM/SIGINT) stops the run promptly.
 *
 * [run] returns an error message on failure, or null on success. A cancelled
 * run is not an error: it returns null.
 */
class SimulationRunner(
    private val params: RunnerParams,
    private val isCancelled: () -> Boolean,
) {
    fun run(modelFile: File, out: OutputStream): String? {
        return try {
            doRun(modelFile, out)
        } catch (e: InterruptedException) {
            if (isCancelled()) null else messageOf(e)
        } catch (e: Throwable) {
            messageOf(e)
        }
    }

    private fun doRun(modelFile: File, out: OutputStream): String? {
        val model = LismaModelRuntime.load(modelFile)
        model.hsm.initTimeEquation(params.start)

        val method = loadMethod()
        val layout = ResultColumnLayout(model.equationIndexProvider)
        val writer = ResultWriter(out, layout.names)
        try {
            val simulationModel = HsmSimulationModel(
                hybridSystem = model.hybridSystem,
                initialY = createOdeInitials(model.equationIndexProvider, model.hsm),
                onPoint = { t, y, f, aeRhs -> writer.write(layout.row(t, y, f, aeRhs)) },
                cancellationCheck = { isCancelled() },
            )
            method.integrate(simulationModel, params.toIntegrationParams())
        } finally {
            writer.close()
        }
        return null
    }

    private fun loadMethod(): IntegrationMethod =
        IntegrationMethodLibraryLoader.load().getIntegrationMethod(params.method).create()

    private fun createOdeInitials(indexProvider: EquationIndexProvider, hsm: HSM): DoubleArray {
        val odeInitials = DoubleArray(hsm.variableTable.odes.size)
        for (ode in hsm.variableTable.odes) {
            val index = requireNotNull(indexProvider.getDifferentialEquationIndex(ode.code)) {
                "No index for differential equation ${ode.code}"
            }
            odeInitials[index] = ode.initialValue
        }
        return odeInitials
    }

    private fun checkNotCancelled() {
        if (isCancelled()) {
            throw InterruptedException("Simulation was cancelled")
        }
    }
}

private fun RunnerParams.toIntegrationParams(): IntegrationParams = IntegrationParams(
    t0 = start,
    tEnd = end,
    initialStep = step,
    accuracy = accuracy,
    accuracyEnabled = accuracyEnabled,
    stabilityEnabled = stabilityEnabled,
    eventGamma = gamma,
    eventStepLowBound = lowBorder,
)

private fun messageOf(error: Throwable): String = error.message ?: error::class.java.name
