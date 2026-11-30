package ru.nstu.isma.intg.lib.rk3

import ru.nstu.isma.intg.api.IntegrationMethod
import ru.nstu.isma.intg.api.IntegrationMethodFactory
import ru.nstu.isma.intg.rk.RkMethod
import ru.nstu.isma.intg.rk.RkStability
import ru.nstu.isma.intg.rk.RkTableau
import kotlin.math.abs

class IntegrationMethodFactory : IntegrationMethodFactory {
    override val name = "Runge-Kutta 3"

    override fun create(): IntegrationMethod = Rk3Method()
}

/**
 * 3-stage Runge-Kutta method with an embedded error estimate and a
 * stability bound |h * lambda| <= 2.5.
 */
class Rk3Method : RkMethod() {
    override val name = "Runge-Kutta 3"

    override val tableau = RkTableau(
        c = doubleArrayOf(0.0, 0.5, 1.0),
        a = arrayOf(
            doubleArrayOf(0.0),
            doubleArrayOf(0.5, 0.0),
            doubleArrayOf(-1.0, 2.0, 0.0),
        ),
        b = doubleArrayOf(1.0 / 6.0, 2.0 / 3.0, 1.0 / 6.0),
        bError = doubleArrayOf(1.0 / 6.0, -2.0 / 3.0, 1.0 / 6.0),
        order = 3,
        stability = RkStability(STABILITY_INTERVAL) { stages, _, _ ->
            var max = 0.0
            for (i in stages[0].indices) {
                val k1 = stages[0][i]
                val k2 = stages[1][i]
                val k3 = stages[2][i]
                if (k2 == k1) continue
                val value = 0.5 * abs(k1 - 2.0 * k2 + k3) / abs(k2 - k1)
                if (value > max) max = value
            }
            max
        },
    )

    private companion object {
        private const val STABILITY_INTERVAL = 2.5
    }
}
