package ru.nstu.isma.intg.api

/**
 * An integration method for the simulation runner.
 *
 * A method owns its main integration loop: it steps the system, adapts the
 * step size, detects events, and emits result points through [SimulationModel].
 * The runner only provides the model and the parameters, so methods may be
 * explicit, implicit, or hybrid (switching algorithms dynamically) without
 * any runner-side support.
 */
interface IntegrationMethod {
    /** Unique method name (the runner CLI `--method` option value). */
    val name: String

    /** Features this method exposes to the runner. */
    val features: Set<MethodFeature>

    /** Runs the whole integration from [IntegrationParams.t0] to [IntegrationParams.tEnd]. */
    fun integrate(model: SimulationModel, params: IntegrationParams)
}
