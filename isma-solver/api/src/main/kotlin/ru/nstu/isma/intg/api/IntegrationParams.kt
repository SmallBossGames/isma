package ru.nstu.isma.intg.api

/** Simulation parameters passed to [IntegrationMethod.integrate]. */
data class IntegrationParams(
    val t0: Double,
    val tEnd: Double,
    /** Initial integration step. */
    val initialStep: Double,
    /** Target local error norm; used by methods with [MethodFeature.ACCURACY_CONTROL]. */
    val accuracy: Double,
    /** Whether accuracy control is active. */
    val accuracyEnabled: Boolean,
    /** Whether stability control is active. */
    val stabilityEnabled: Boolean,
    /** Reserved for event-detection tuning (linear-prediction gamma). */
    val eventGamma: Double?,
    /** Minimum step size near events; null disables the bound. */
    val eventStepLowBound: Double?,
)
