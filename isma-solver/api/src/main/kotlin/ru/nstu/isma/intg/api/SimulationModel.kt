package ru.nstu.isma.intg.api

/**
 * The simulation as seen by an [IntegrationMethod]: the equations to
 * integrate, the hybrid-system transitions, the event functions, and the
 * output channel.
 *
 * The method owns the [initialY] buffer once [IntegrationMethod.integrate]
 * starts: it may mutate it in place and must pass it to [onResultPoint].
 */
interface SimulationModel {
    /** The initial state y(t0). */
    val initialY: DoubleArray

    /** Evaluates the differential-equation right-hand side f(t, y) into [out]. */
    fun evaluateRhs(t: Double, y: DoubleArray, out: DoubleArray)

    /**
     * Checks and applies hybrid-system transitions at (t, y).
     *
     * Returns true when the system changed: the right-hand side and the
     * event functions may differ now, so the method must discard any cached
     * derivatives (see [BaseIntegrationMethod.onTransition]).
     */
    fun checkTransitions(t: Double, y: DoubleArray): Boolean

    /**
     * Event functions of the current hybrid-system state. A zero crossing of
     * g between two points marks an event. Empty when the model has no events.
     * The list is live: it changes after a transition.
     */
    val events: List<EventFunction>

    /** Emits a result point (t, y) to the output stream. */
    fun onResultPoint(t: Double, y: DoubleArray)

    /** True when the run must stop (cancellation). */
    fun isCancelled(): Boolean
}
