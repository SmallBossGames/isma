package ru.nstu.isma.intg.lib.rkmerson

import ru.nstu.isma.intg.api.IntegrationMethod
import ru.nstu.isma.intg.api.IntegrationMethodFactory
import ru.nstu.isma.intg.rk.RkMethod
import ru.nstu.isma.intg.rk.RkStability
import ru.nstu.isma.intg.rk.RkTableau
import kotlin.math.abs

class IntegrationMethodFactory : IntegrationMethodFactory {
    override val name = "Runge-Kutta-Merson"

    override fun create(): IntegrationMethod = RkMersonMethod()
}

/**
 * Merson's 5-stage 5th-order Runge-Kutta method with an embedded 4th-order
 * error estimate and a stability bound |h * lambda| <= 3.5.
 */
class RkMersonMethod : RkMethod() {
    override val name = "Runge-Kutta-Merson"

    override val tableau = RkTableau(
        c = doubleArrayOf(0.0, 1.0 / 3.0, 1.0 / 3.0, 1.0 / 2.0, 1.0),
        a = arrayOf(
            doubleArrayOf(0.0),
            doubleArrayOf(1.0 / 3.0, 0.0),
            doubleArrayOf(1.0 / 6.0, 1.0 / 6.0, 0.0),
            doubleArrayOf(1.0 / 8.0, 3.0 / 8.0, 0.0, 0.0),
            doubleArrayOf(0.5, -1.5, 2.0, 0.0, 0.0),
        ),
        b = doubleArrayOf(1.0 / 6.0, 0.0, 0.0, 2.0 / 3.0, 1.0 / 6.0),
        // Legacy error estimate (2*k1 - 9*k3 + 8*k4 - k5) / 30 — the weights of
        // the legacy Runge-Kutta-Merson and next-engine RKM4 integrators.
        bError = doubleArrayOf(1.0 / 15.0, 0.0, -3.0 / 10.0, 4.0 / 15.0, -1.0 / 30.0),
        order = 5,
        stability = RkStability(STABILITY_INTERVAL) { stages, _, _ ->
            var max = 0.0
            for (i in stages[0].indices) {
                val k1 = stages[0][i]
                val k2 = stages[1][i]
                val k3 = stages[2][i]
                if (k2 == k1) continue
                val value = 6.0 * abs(k3 - k2) / abs(k2 - k1)
                if (value > max) max = value
            }
            max
        },
    )

    private companion object {
        private const val STABILITY_INTERVAL = 3.5
    }
}
