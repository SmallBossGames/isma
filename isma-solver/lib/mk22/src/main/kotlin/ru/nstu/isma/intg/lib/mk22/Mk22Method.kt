package ru.nstu.isma.intg.lib.mk22

import ru.nstu.isma.intg.api.BaseIntegrationMethod
import ru.nstu.isma.intg.api.IntegrationMethod
import ru.nstu.isma.intg.api.IntegrationMethodFactory
import ru.nstu.isma.intg.api.IntegrationParams
import ru.nstu.isma.intg.api.MethodFeature
import ru.nstu.isma.intg.api.StepResult
import ru.nstu.isma.intg.api.SimulationModel
import ru.nstu.isma.intg.utils.numerics.JacobiMatrixSolver
import ru.nstu.isma.intg.utils.numerics.Matrix2D
import ru.nstu.isma.intg.utils.numerics.zeroSafetyNorm
import kotlin.math.min
import kotlin.math.sqrt

class IntegrationMethodFactory : IntegrationMethodFactory {
    override val name = "MK 2-2"

    override fun create(): IntegrationMethod = Mk22Method()
}

/**
 * Two-stage implicit Runge-Kutta method (MK 2-2): the stages solve
 * `k = (I - a*h*J)^-1 * h*f` with a finite-difference Jacobian, the
 * solution is `y + p1*k1 + p2*k2`, and the step is controlled by the
 * embedded error estimates e1/e2. Ported from isma-next-math-engine's
 * MK22Integrator with Jacobian freezing disabled (the Jacobian is
 * recomputed on every step).
 */
class Mk22Method : BaseIntegrationMethod() {
    override val name = "MK 2-2"

    override val features = setOf(MethodFeature.ACCURACY_CONTROL, MethodFeature.EVENT_DETECTION)

    override fun attemptStep(
        model: SimulationModel,
        params: IntegrationParams,
        t: Double,
        y: DoubleArray,
        h: Double,
    ): StepResult {
        val n = y.size
        val jacobiSolver = JacobiMatrixSolver(n)
        val jacobiMatrix = Matrix2D(n)
        val dMatrix = Matrix2D(n)
        val matrixBuffer = Matrix2D(n)
        val k1 = DoubleArray(n)
        val k2 = DoubleArray(n)
        val fBuffer = DoubleArray(n)
        val yStage = DoubleArray(n)
        val vectorBuffer1 = DoubleArray(n)
        val vectorBuffer2 = DoubleArray(n)
        val yNext = DoubleArray(n)

        var step = h
        var needJacobi = true
        var q1 = 1.0
        var q2 = 1.0
        var retries = 0
        while (true) {
            if (needJacobi) {
                jacobiSolver.solve(t, y, jacobiMatrix) { tt, yn, out -> model.evaluateRhs(tt, yn, out) }
                needJacobi = false
            }
            for (i in dMatrix.indices) {
                for (j in dMatrix.indices) {
                    dMatrix[i, j] = (if (i == j) 1.0 else 0.0) - A * step * jacobiMatrix[i, j]
                }
            }
            dMatrix.makeLU()

            model.evaluateRhs(t, y, fBuffer)
            for (i in fBuffer.indices) fBuffer[i] *= step
            dMatrix.solveLU(fBuffer, k1)

            for (i in yStage.indices) yStage[i] = y[i] + BETA * k1[i]
            model.evaluateRhs(t, yStage, fBuffer)
            for (i in fBuffer.indices) fBuffer[i] = step * fBuffer[i] + ALPHA * k1[i]
            dMatrix.solveLU(fBuffer, k2)

            for (i in vectorBuffer1.indices) vectorBuffer1[i] = k2[i] + (2.0 * A - 1.0) * k1[i]
            val e1 = zeroSafetyNorm(vectorBuffer1, y)
            q1 = sqrt(accuracy(params) / e1)

            if (q1 < 1.0) {
                dMatrix.inverseLU(matrixBuffer)
                matrixBuffer.multiply(vectorBuffer1, vectorBuffer2)
                val e2 = zeroSafetyNorm(vectorBuffer2, y)
                q2 = sqrt(accuracy(params) / e2)
            } else {
                q2 = q1
            }

            if (q2 < 1.0 && params.accuracyEnabled &&
                retries < MAX_RETRIES && step > BaseIntegrationMethod.minStep(params)
            ) {
                step *= q2
                retries++
                continue
            }
            break
        }

        for (i in yNext.indices) yNext[i] = y[i] + P1 * k1[i] + P2 * k2[i]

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
        val nextStep = if (params.accuracyEnabled) min(q1, q2) * step else step
        return StepResult(step, nextStep)
    }

    private fun accuracy(params: IntegrationParams): Double =
        if (params.accuracyEnabled) params.accuracy else 1.0

    private companion object {
        private const val A = 0.29289321881
        private const val P1 = A
        private const val P2 = 0.5 / A
        private const val BETA = A
        private const val ALPHA = -2.0 * A
        private const val MAX_RETRIES = 10
    }
}
