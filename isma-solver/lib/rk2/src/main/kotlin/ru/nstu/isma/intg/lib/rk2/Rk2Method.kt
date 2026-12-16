package ru.nstu.isma.intg.lib.rk2

import ru.nstu.isma.intg.api.IntegrationMethod
import ru.nstu.isma.intg.api.IntegrationMethodFactory
import ru.nstu.isma.intg.rk.RkMethod
import ru.nstu.isma.intg.rk.RkStability
import ru.nstu.isma.intg.rk.RkTableau
import kotlin.math.abs

class IntegrationMethodFactory : IntegrationMethodFactory {
    override val name = "Runge-Kutta 2"

    override fun create(): IntegrationMethod = Rk2Method()
}

/**
 * Explicit midpoint Runge-Kutta method (2 stages) with an embedded error
 * estimate and a stability bound |h * lambda| <= 2.
 */
class Rk2Method : RkMethod() {
    override val name = "Runge-Kutta 2"

    override val tableau = RkTableau(
        c = doubleArrayOf(0.0, 1.0),
        a = arrayOf(
            doubleArrayOf(0.0),
            doubleArrayOf(1.0, 0.0),
        ),
        b = doubleArrayOf(0.5, 0.5),
        bError = doubleArrayOf(-0.5, 0.5),
        order = 2,
        stability = RkStability(STABILITY_INTERVAL) { stages, f0, _ ->
            var max = 0.0
            for (i in f0.indices) {
                val k1 = stages[0][i]
                val k2 = stages[1][i]
                if (k2 == k1) continue
                val value = 2.0 * abs(f0[i] - k2) / abs(k2 - k1)
                if (value > max) max = value
            }
            max
        },
    )

    private companion object {
        private const val STABILITY_INTERVAL = 2.0
    }
}
