package ru.nstu.isma.intg.lib.implicitEuler

import ru.nstu.isma.intg.api.BaseIntegrationMethod
import ru.nstu.isma.intg.api.IntegrationMethod
import ru.nstu.isma.intg.api.IntegrationMethodFactory
import ru.nstu.isma.intg.api.IntegrationParams
import ru.nstu.isma.intg.api.MethodFeature
import ru.nstu.isma.intg.api.StepResult
import ru.nstu.isma.intg.api.SimulationModel
import ru.nstu.isma.intg.utils.numerics.NewtonRaphson
import ru.nstu.isma.intg.utils.numerics.zeroSafetyNorm
import kotlin.math.sqrt

class IntegrationMethodFactory : IntegrationMethodFactory {
    override val name = "Implicit Euler"

    override fun create(): IntegrationMethod = ImplicitEulerMethod()
}

/**
 * Backward (implicit) Euler method: each step solves
 * `y(t+h) - h * f(t, y(t+h)) = y(t)` with Newton-Raphson and a
 * finite-difference Jacobian. Step-size control uses the estimate
 * `e = 0.5 * h * ||f(y_new) - f(y)||`. Ported from isma-next-math-engine's
 * ImplicitEulerIntegrator.
 */
class ImplicitEulerMethod : BaseIntegrationMethod() {
    override val name = "Implicit Euler"

    override val features = setOf(MethodFeature.ACCURACY_CONTROL, MethodFeature.EVENT_DETECTION)

    override fun attemptStep(
        model: SimulationModel,
        params: IntegrationParams,
        t: Double,
        y: DoubleArray,
        h: Double,
    ): StepResult {
        val n = y.size
        val f0 = DoubleArray(n)
        model.evaluateRhs(t, y, f0)

        val newton = NewtonRaphson(n)
        val yNext = DoubleArray(n)
        val fNext = DoubleArray(n)
        val residual = DoubleArray(n)
        val newtonTolerance = if (params.accuracyEnabled) params.accuracy else DEFAULT_NEWTON_TOLERANCE

        var step = h
        var errNorm = 0.0
        var retries = 0
        while (true) {
            newton.solve(y, yNext, newtonTolerance) { yn, out ->
                model.evaluateRhs(t, yn, fNext)
                for (i in out.indices) out[i] = y[i] + step * fNext[i] - yn[i]
            }
            model.evaluateRhs(t, yNext, fNext)
            for (i in residual.indices) residual[i] = fNext[i] - f0[i]
            errNorm = 0.5 * step * zeroSafetyNorm(residual, y)
            if (params.accuracyEnabled && errNorm > params.accuracy &&
                retries < MAX_RETRIES && step > BaseIntegrationMethod.minStep(params)
            ) {
                step = sqrt(params.accuracy / errNorm) * step / 1.1
                retries++
                continue
            }
            break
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
        val nextStep = if (params.accuracyEnabled) sqrt(params.accuracy / errNorm) * step / 1.1 else step
        return StepResult(step, nextStep)
    }

    private companion object {
        private const val MAX_RETRIES = 10
        private const val DEFAULT_NEWTON_TOLERANCE = 1e-10
    }
}
