package ru.nstu.isma.intg.rk

/**
 * A Butcher tableau describing an explicit Runge-Kutta method.
 *
 * @property c stage abscissas.
 * @property a stage coefficients: `a[i][j]` multiplies stage j in stage i (j &lt; i).
 * @property b solution weights: y(t+h) = y(t) + h * sum(b[i] * f_i).
 * @property bError error weights (b - b*): the local error estimate is
 *   h * sum(bError[i] * f_i). Null when the method has no embedded estimate.
 * @property order order of the solution (exponent of the step-size controller).
 * @property stability optional stability bound.
 */
class RkTableau(
    val c: DoubleArray,
    val a: Array<DoubleArray>,
    val b: DoubleArray,
    val bError: DoubleArray?,
    val order: Int,
    val stability: RkStability? = null,
)
