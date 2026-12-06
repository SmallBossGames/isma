package ru.nstu.isma.intg.api

/**
 * Outcome of one [BaseIntegrationMethod.attemptStep].
 *
 * @property advance actual time advance (positive; the step may be truncated,
 *   e.g. by an event or the end of the interval).
 * @property nextStep suggested step size for the next iteration.
 */
data class StepResult(val advance: Double, val nextStep: Double)
