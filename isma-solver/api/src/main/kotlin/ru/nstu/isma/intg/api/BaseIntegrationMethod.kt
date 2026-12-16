package ru.nstu.isma.intg.api

import kotlin.math.min

/**
 * Base class that runs the standard main loop for an [IntegrationMethod].
 *
 * The loop: at each iteration it checks for cancellation and hybrid-system
 * transitions, emits the current point, clamps the step to the end of the
 * interval, and performs one step via [attemptStep].
 *
 * A subclass implements [attemptStep]: it advances from (t, y) by at most h,
 * updates [y] in place, and returns the actual advance and the next step size.
 * It may retry internally with a smaller step (accuracy control) and must
 * return a positive [StepResult.advance].
 *
 * Event handling: a subclass detects an in-step crossing through
 * [findEventCrossing] and truncates the step at the crossing. The transition
 * itself is applied by [SimulationModel.checkTransitions] at the top of the
 * next iteration. Because a guard may be a strict inequality that is not yet
 * true exactly at the crossing (e.g. `x > 1` at `x = 1`), the crossed event
 * is marked *pending* and is not re-detected until the transition fires or
 * the event function moves into the guard region (value > 0). This prevents
 * re-triggering the same crossing on every micro-step.
 */
abstract class BaseIntegrationMethod : IntegrationMethod {

    /** Event indices truncated but not yet transitioned. */
    private val pendingEvents = mutableSetOf<Int>()

    final override fun integrate(model: SimulationModel, params: IntegrationParams) {
        val y = model.initialY.copyOf()
        var t = params.t0
        var h = params.initialStep

        while (t < params.tEnd) {
            if (model.isCancelled()) return
            if (model.checkTransitions(t, y)) {
                pendingEvents.clear()
                onTransition(model, params, t, y)
            }
            releasePendingEvents(model, t, y)
            model.onResultPoint(t, y)
            h = min(h, params.tEnd - t)
            val result = attemptStep(model, params, t, y, h)
            require(result.advance > 0.0) { "Integration method made no progress at t=$t" }
            t += result.advance
            h = result.nextStep
        }

        // The terminal point at tEnd (the loop stops before emitting it).
        if (t > params.t0) model.onResultPoint(t, y)
    }

    /**
     * Performs one step from (t, y) with size at most [h].
     *
     * On return [y] holds the new state (when [StepResult.advance] > 0).
     */
    protected abstract fun attemptStep(
        model: SimulationModel,
        params: IntegrationParams,
        t: Double,
        y: DoubleArray,
        h: Double,
    ): StepResult

    /**
     * Finds an event crossing inside the step [t, t + step]; a found crossing
     * is marked pending (see the class documentation). Pending events are
     * skipped. Returns null when no (non-pending) crossing is found.
     */
    protected fun findEventCrossing(
        model: SimulationModel,
        t: Double,
        y: DoubleArray,
        step: Double,
        yNext: DoubleArray,
        lowBound: Double?,
    ): EventCrossing.Crossing? {
        val crossing = EventCrossing.find(model, t, y, step, yNext, lowBound) { index ->
            pendingEvents.contains(index)
        }
        if (crossing != null) pendingEvents.add(crossing.index)
        return crossing
    }

    /** Releases pending events whose value is in the guard region (value > 0). */
    private fun releasePendingEvents(model: SimulationModel, t: Double, y: DoubleArray) {
        if (pendingEvents.isEmpty()) return
        val events = model.events
        pendingEvents.retainAll { index -> index < events.size && events[index].value(t, y) <= 0.0 }
    }

    /** Called when a hybrid-system transition was applied; discard cached state. */
    protected open fun onTransition(
        model: SimulationModel,
        params: IntegrationParams,
        t: Double,
        y: DoubleArray,
    ) {}

    companion object {
        /** Below this step (relative to the initial one) accuracy retries stop. */
        fun minStep(params: IntegrationParams): Double = params.initialStep * 1e-6
    }
}
