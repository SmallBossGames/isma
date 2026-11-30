package ru.nstu.isma.intg.rk

import ru.nstu.isma.intg.api.BaseIntegrationMethod
import ru.nstu.isma.intg.api.IntegrationParams
import ru.nstu.isma.intg.api.MethodFeature
import ru.nstu.isma.intg.api.StepResult
import ru.nstu.isma.intg.api.SimulationModel
import kotlin.math.abs
import kotlin.math.min
import kotlin.math.pow

/**
 * Base class for explicit Runge-Kutta methods.
 *
 * Implements the standard step: stage evaluation, embedded error estimation
 * with step-size retry (accuracy control), stability-bound limiting of the
 * next step, and event detection. A subclass provides the [tableau] and may
 * override [runStep] for non-standard step control.
 */
abstract class RkMethod : BaseIntegrationMethod() {

    /** The method's Butcher tableau. */
    abstract val tableau: RkTableau

    override val features: Set<MethodFeature>
        get() = buildSet {
            if (hasAccuracyControl) add(MethodFeature.ACCURACY_CONTROL)
            if (tableau.stability != null) add(MethodFeature.STABILITY_CONTROL)
            add(MethodFeature.EVENT_DETECTION)
        }

    /** Whether the method performs accuracy control. */
    protected open val hasAccuracyControl: Boolean
        get() = tableau.bError != null

    final override fun attemptStep(
        model: SimulationModel,
        params: IntegrationParams,
        t: Double,
        y: DoubleArray,
        h: Double,
    ): StepResult = runStep(model, params, t, y, h)

    /**
     * Performs one step from (t, y) with size at most [h]. Updates [y] in
     * place and returns the advance and the next step size.
     */
    protected open fun runStep(
        model: SimulationModel,
        params: IntegrationParams,
        t: Double,
        y: DoubleArray,
        h: Double,
    ): StepResult {
        val tb = tableau
        val n = y.size
        val f0 = DoubleArray(n)
        model.evaluateRhs(t, y, f0)

        val stages = Array(tb.c.size) { DoubleArray(n) }
        val yStage = DoubleArray(n)
        val yNext = DoubleArray(n)

        var step = h
        var errNorm = 0.0
        var retries = 0
        while (true) {
            computeStages(model, t, y, step, f0, stages, yStage)
            for (i in 0 until n) {
                var v = y[i]
                for (s in tb.b.indices) v += tb.b[s] * stages[s][i]
                yNext[i] = v
            }
            errNorm = 0.0
            if (params.accuracyEnabled && tb.bError != null) {
                errNorm = errorNorm(step, y, stages)
                if (errNorm > params.accuracy && retries < MAX_ACCURACY_RETRIES && step > BaseIntegrationMethod.minStep(params)) {
                    step *= 0.9 * (params.accuracy / errNorm).pow(1.0 / tb.order)
                    retries++
                    continue
                }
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

        var nextStep = step
        if (params.accuracyEnabled && tb.bError != null) {
            val q = 0.9 * (params.accuracy / errNorm).pow(1.0 / tb.order)
            nextStep = step * q.coerceIn(MIN_STEP_FACTOR, MAX_STEP_FACTOR)
        }
        if (params.stabilityEnabled) {
            val stability = tb.stability
            if (stability != null) {
                val lambda = stability.lambdaEstimate(stages, f0, y)
                if (lambda > 0.0) nextStep = min(nextStep, stability.interval * step / lambda)
            }
        }

        System.arraycopy(yNext, 0, y, 0, y.size)
        return StepResult(step, nextStep)
    }

    /** Evaluates all stages for the step [step]; `stages[i]` = step * f_i. */
    protected fun computeStages(
        model: SimulationModel,
        t: Double,
        y: DoubleArray,
        step: Double,
        f0: DoubleArray,
        stages: Array<DoubleArray>,
        yStage: DoubleArray,
    ) {
        val tb = tableau
        for (s in tb.c.indices) {
            for (i in yStage.indices) yStage[i] = y[i]
            for (j in 0 until s) {
                val a = tb.a[s][j]
                if (a != 0.0) for (i in yStage.indices) yStage[i] += a * stages[j][i]
            }
            // The first stage at c = 0 reuses f0.
            if (s == 0 && tb.c[0] == 0.0) {
                for (i in stages[0].indices) stages[0][i] = step * f0[i]
            } else {
                val f = DoubleArray(y.size)
                model.evaluateRhs(t + tb.c[s] * step, yStage, f)
                for (i in stages[s].indices) stages[s][i] = step * f[i]
            }
        }
    }

    /** The local error norm: max over components of |h * sum(bError f)| / (|y| + R). */
    protected fun errorNorm(step: Double, y: DoubleArray, stages: Array<DoubleArray>): Double {
        val bError = tableau.bError!!
        var norm = 0.0
        for (i in y.indices) {
            var e = 0.0
            for (s in bError.indices) e += bError[s] * stages[s][i]
            e = step * e
            val value = abs(e) / (abs(y[i]) + R)
            if (value > norm) norm = value
        }
        return norm
    }

    companion object {
        private const val MAX_ACCURACY_RETRIES = 10
        private const val MIN_STEP_FACTOR = 0.2
        private const val MAX_STEP_FACTOR = 5.0
        private const val R = 1.0
    }
}
