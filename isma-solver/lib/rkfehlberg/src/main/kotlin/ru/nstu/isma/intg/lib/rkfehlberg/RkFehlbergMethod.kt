package ru.nstu.isma.intg.lib.rkfehlberg

import ru.nstu.isma.intg.api.IntegrationMethod
import ru.nstu.isma.intg.api.IntegrationMethodFactory
import ru.nstu.isma.intg.rk.RkMethod
import ru.nstu.isma.intg.rk.RkStability
import ru.nstu.isma.intg.rk.RkTableau
import kotlin.math.abs

class IntegrationMethodFactory : IntegrationMethodFactory {
    override val name = "Runge-Kutta-Fehlberg"

    override fun create(): IntegrationMethod = RkFehlbergMethod()
}

/**
 * Runge-Kutta-Fehlberg 4(5) method: the 5th-order solution is used, the
 * embedded 4th-order solution gives the error estimate, and the 4th-order
 * solution drives the step-size controller. Stability bound
 * |h * lambda| <= 3.6.
 */
class RkFehlbergMethod : RkMethod() {
    override val name = "Runge-Kutta-Fehlberg"

    override val tableau = RkTableau(
        c = doubleArrayOf(0.0, 0.25, 0.375, 12.0 / 13.0, 1.0, 0.5),
        a = arrayOf(
            doubleArrayOf(0.0),
            doubleArrayOf(0.25, 0.0),
            doubleArrayOf(0.09375, 0.28125, 0.0),
            doubleArrayOf(0.87938097, -3.2771961766, 3.320892126, 0.0),
            doubleArrayOf(2.032407407, -8.0, 7.1734892788, -0.2058966862, 0.0),
            doubleArrayOf(-0.2962962962, 2.0, -1.3816764133, 0.4529727096, -0.275, 0.0),
        ),
        b = B5,
        bError = B_ERROR,
        order = 4,
        stability = RkStability(STABILITY_INTERVAL) { stages, _, _ ->
            var max = 0.0
            for (i in stages[0].indices) {
                val k1 = stages[0][i]
                val k2 = stages[1][i]
                val k3 = stages[2][i]
                if (k2 == k1) continue
                val value = abs(32.0 * k3 - 48.0 * k2 + 16.0 * k1) / abs(k2 - k1)
                if (value > max) max = value
            }
            max / 9.0
        },
    )

    private companion object {
        private const val STABILITY_INTERVAL = 3.6

        // 5th-order solution weights.
        private val B5 = doubleArrayOf(0.1185185185, 0.0, 0.5189863548, 0.5061314903, -0.18, 0.0363636363)

        // Embedded 4th-order solution weights (standard RKF45 b4; the legacy
        // library had 1.5625 = 25/16 here — a digit-drop of 25/216, which broke
        // the embedded pair since sum(B4) must be 1).
        private val B4 = doubleArrayOf(25.0 / 216.0, 0.0, 0.5489278752, 0.5353313840, -0.2, 0.0)

        // Error weights: 17/24 * (B5 - B4).
        private val B_ERROR = B5.indices.map { 17.0 / 24.0 * (B5[it] - B4[it]) }.toDoubleArray()
    }
}
