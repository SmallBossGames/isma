package ru.nstu.isma.intg.utils.numerics

import kotlin.math.abs
import kotlin.math.max
import kotlin.math.sqrt

/**
 * Vector norms ported from isma-next-math-engine.
 */

/** Max over components of |vector[i]| / (|yVector[i]| + r). */
fun zeroSafetyNorm(vector: DoubleArray, yVector: DoubleArray, r: Double = 1.0): Double {
    var value = 0.0
    for (i in vector.indices) {
        value = max(abs(vector[i]) / (abs(yVector[i]) + r), value)
    }
    return value
}

/** RMS of (error[i] / (absTol + max(|yCur|, |yNext|) * relTol)) over components. */
fun radauErrorNorm(
    yCurrent: DoubleArray,
    yNext: DoubleArray,
    error: DoubleArray,
    relativeTolerance: Double,
    absoluteTolerance: Double,
): Double {
    var result = 0.0
    for (i in error.indices) {
        val sc = absoluteTolerance + max(abs(yCurrent[i]), abs(yNext[i])) * relativeTolerance
        val div = error[i] / sc
        result += div * div
    }
    return sqrt(result / error.size)
}
