package ru.nstu.isma.intg.api

import kotlin.math.abs
import kotlin.math.max

/**
 * Finds event-function zero crossings inside a step.
 *
 * [find] checks every event of [model] for a sign change between (t, y) and
 * (t + h, yNext) and refines the earliest crossing by bisection with linear
 * interpolation of y. Returns null when no crossing is found.
 */
object EventCrossing {

    /** A crossing of event [index] at [time]; [y] is the interpolated state there. */
    data class Crossing(val index: Int, val time: Double, val y: DoubleArray)

    private const val MAX_BISECTIONS = 50

    /**
     * Crossings closer than this to the current time are degenerate: the event
     * function is numerically zero at [t] and flips within the first ulps of
     * the step. Truncating there yields ~zero advance and deadlocks chattering
     * guards (stickSlip2 "Integration method made no progress", 2026-12).
     * Scale-aware: at least a few ulps of [t] so `t + progress > t` always.
     */
    private fun degenerateEpsilon(t: Double): Double =
        max(1e-12, 4.0 * abs(Math.nextUp(t) - t))

    fun find(
        model: SimulationModel,
        t: Double,
        y: DoubleArray,
        h: Double,
        yNext: DoubleArray,
        lowBound: Double? = null,
        isPending: (Int) -> Boolean = { false },
    ): Crossing? {
        val events = model.events
        if (events.isEmpty() || h <= 0.0) return null

        var best: Crossing? = null
        for ((index, event) in events.withIndex()) {
            if (isPending(index)) continue
            val g0 = event.value(t, y)
            if (g0 == 0.0) continue
            val g1 = event.value(t + h, yNext)
            if (g0 * g1 > 0.0) continue

            var lo = 0.0
            var hi = h
            repeat(MAX_BISECTIONS) {
                val mid = (lo + hi) / 2.0
                val gMid = event.value(t + mid, interpolate(y, yNext, mid / h))
                if (g0 * gMid <= 0.0) hi = mid else lo = mid
            }
            var time = t + (lo + hi) / 2.0
            if (lowBound != null && time - t < lowBound) time = t + lowBound
            val progress = time - t
            if (progress < degenerateEpsilon(t)) {
                // Degenerate crossing at the current point: do not truncate
                // (zero advance deadlocks); the transition check at the top of
                // the next loop iteration and pending-event release handle it.
                continue
            }
            val crossing = Crossing(index, time, interpolate(y, yNext, progress / h))
            if (best == null || crossing.time < best.time) best = crossing
        }
        return best
    }

    private fun interpolate(y: DoubleArray, yNext: DoubleArray, ratio: Double): DoubleArray =
        DoubleArray(y.size) { y[it] + (yNext[it] - y[it]) * ratio }
}
