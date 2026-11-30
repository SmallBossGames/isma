package ru.nstu.isma.intg.rk

/**
 * A stability bound for an explicit Runge-Kutta method.
 *
 * The step is limited by `|h * lambda| <= [interval]`, where [lambdaEstimate]
 * approximates the maximal eigenvalue of the system Jacobian from the stage
 * values. Returns 0.0 when the estimate is not applicable.
 *
 * @param interval the method's absolute stability interval.
 * @param lambdaEstimate (stages, f0, y) -> estimated max eigenvalue;
 *   `stages[i]` = h * f_i, `f0` = f(t, y).
 */
class RkStability(
    val interval: Double,
    val lambdaEstimate: (stages: Array<DoubleArray>, f0: DoubleArray, y: DoubleArray) -> Double,
)
