package ru.nstu.isma.intg.lib.rk23

import ru.nstu.isma.intg.api.BaseIntegrationMethod
import ru.nstu.isma.intg.api.IntegrationMethod
import ru.nstu.isma.intg.api.IntegrationMethodFactory
import ru.nstu.isma.intg.api.IntegrationParams
import ru.nstu.isma.intg.api.StepResult
import ru.nstu.isma.intg.api.SimulationModel
import ru.nstu.isma.intg.rk.RkMethod
import ru.nstu.isma.intg.rk.RkStability
import ru.nstu.isma.intg.rk.RkTableau
import ru.nstu.isma.intg.utils.numerics.zeroSafetyNorm
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow

class IntegrationMethodFactory : IntegrationMethodFactory {
    override val name = "Runge-Kutta 2-3"

    override fun create(): IntegrationMethod = Rk23Method()
}

/**
 * 3rd-order Runge-Kutta method with step control ported from
 * isma-next-math-engine's RK23Integrator: the step is accepted when both the
 * stage-based estimate (q1) and the endpoint-difference estimate (q2) are
 * under the target accuracy; otherwise the step is shrunk by the factor and
 * retried. The 4th stage sits at c = 1 and provides the endpoint derivative.
 */
class Rk23Method : RkMethod() {
    override val name = "Runge-Kutta 2-3"

    override val hasAccuracyControl = true

    override val tableau = RkTableau(
        c = doubleArrayOf(0.0, 1.0 / 3.0, 7.0 / 9.0, 1.0),
        a = arrayOf(
            doubleArrayOf(0.0),
            doubleArrayOf(1.0 / 3.0, 0.0),
            doubleArrayOf(7.0 / 18.0, 7.0 / 18.0, 0.0),
            doubleArrayOf(1.0 / 7.0, 3.0 / 8.0, 27.0 / 56.0, 0.0),
        ),
        b = doubleArrayOf(1.0 / 7.0, 3.0 / 8.0, 27.0 / 56.0, 0.0),
        bError = null,
        order = 3,
        stability = RkStability(STABILITY_INTERVAL) { stages, _, _ ->
            var max = 0.0
            for (i in stages[0].indices) {
                val value = abs((stages[2][i] - stages[1][i] + EPS) / (stages[1][i] - stages[0][i] + EPS))
                if (value > max) max = value
            }
            max
        },
    )

    override fun runStep(
        model: SimulationModel,
        params: IntegrationParams,
        t: Double,
        y: DoubleArray,
        h: Double,
    ): StepResult {
        val n = y.size
        val f0 = DoubleArray(n)
        model.evaluateRhs(t, y, f0)

        val stages = Array(4) { DoubleArray(n) }
        val yStage = DoubleArray(n)
        val yNext = DoubleArray(n)
        val vectorBuffer = DoubleArray(n)

        var step = h
        var q1 = 1.0
        var q2 = 1.0
        var retries = 0
        while (true) {
            computeStages(model, t, y, step, f0, stages, yStage)

            if (params.accuracyEnabled) {
                for (i in vectorBuffer.indices) vectorBuffer[i] = stages[1][i] - stages[0][i]
                q1 = (Q1_COEF * params.accuracy / zeroSafetyNorm(vectorBuffer, y)).pow(1.0 / 3.0)
                if (q1 < 1.0 && canShrink(params, step, retries)) {
                    step = q1 * step / 1.1
                    retries++
                    continue
                }

                // Stage 4 sits at c = 1: f(t + step, yNext) = stages[3] / step.
                for (i in vectorBuffer.indices) vectorBuffer[i] = stages[3][i] / step - f0[i]
                q2 = (Q2_COEF / (step * zeroSafetyNorm(vectorBuffer, y))).pow(1.0 / 3.0)
                if (q2 < 1.0 && canShrink(params, step, retries)) {
                    step = q2 * step / 1.1
                    retries++
                    continue
                }
            }
            break
        }

        // Third-order update from stages 0..2 (stage 4 sits at c = 1 and feeds
        // only the q2 error estimate; b[3] = 0). Computed unconditionally after
        // the retry loop: both the event crossing below and the state copy need
        // it, and in fixed-step mode the accuracy branch is skipped entirely —
        // leaving yNext zero there produced all-zero states (e2e defect, 2026-12).
        for (i in yNext.indices) {
            var v = y[i]
            for (s in 0..2) v += tableau.b[s] * stages[s][i]
            yNext[i] = v
        }

        val crossing = if (model.events.isNotEmpty()) {
            findEventCrossing(model, t, y, step, yNext, params.eventStepLowBound)
        } else {
            null
        }
        if (crossing != null) {
            System.arraycopy(crossing.y, 0, y, 0, y.size)
            return StepResult(crossing.time - t, step)
        }

        System.arraycopy(yNext, 0, y, 0, y.size)
        var nextStep = step
        if (params.accuracyEnabled) nextStep = max(step, min(q1, q2) * step)
        if (params.stabilityEnabled) {
            val stability = tableau.stability!!
            val lambda = stability.lambdaEstimate(stages, f0, y)
            if (lambda > 0.0) nextStep = min(nextStep, stability.interval * step / lambda)
        }
        return StepResult(step, nextStep)
    }

    private fun canShrink(params: IntegrationParams, step: Double, retries: Int): Boolean =
        retries < MAX_RETRIES && step > BaseIntegrationMethod.minStep(params)

    private companion object {
        private const val STABILITY_INTERVAL = 2.0
        private const val EPS = 1e-7
        private const val MAX_RETRIES = 10
        // 6 * |alpha2| / |1 - 6 * g| with alpha2 = 1/3, g = 1/16.
        private const val Q1_COEF = 3.2
        // 6 / |1 - 6 * g|.
        private const val Q2_COEF = 9.6
    }
}
