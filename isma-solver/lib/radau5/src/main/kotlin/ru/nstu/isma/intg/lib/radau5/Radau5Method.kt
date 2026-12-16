package ru.nstu.isma.intg.lib.radau5

import ru.nstu.isma.intg.api.BaseIntegrationMethod
import ru.nstu.isma.intg.api.IntegrationMethod
import ru.nstu.isma.intg.api.IntegrationMethodFactory
import ru.nstu.isma.intg.api.IntegrationParams
import ru.nstu.isma.intg.api.MethodFeature
import ru.nstu.isma.intg.api.StepResult
import ru.nstu.isma.intg.api.SimulationModel
import ru.nstu.isma.intg.utils.numerics.JacobiMatrixSolver
import ru.nstu.isma.intg.utils.numerics.Matrix2D
import ru.nstu.isma.intg.utils.numerics.radauErrorNorm
import ru.nstu.isma.intg.utils.numerics.zeroSafetyNorm
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.sqrt

class IntegrationMethodFactory : IntegrationMethodFactory {
    override val name = "Radau 5"

    override fun create(): IntegrationMethod = Radau5Method()
}

/**
 * 3-stage Radau IIA method (order 3, L-stable): Newton iteration on the
 * extended stage system `(I - h*(A ⊗ J)) z = h*(A ⊗ f) - z`, the solution
 * is `y + z3`, the error is the 2-stage/3-stage difference measured with a
 * relative/absolute norm, and the step follows a PI-type controller.
 * Ported from isma-next-math-engine's Radau5Order3Integrator.
 */
class Radau5Method : BaseIntegrationMethod() {
    override val name = "Radau 5"

    override val features = setOf(MethodFeature.ACCURACY_CONTROL, MethodFeature.EVENT_DETECTION)

    // PI controller memory across steps.
    private var faccon = 1.0
    private var err1Old = 0.0
    private var stepOld = 0.0
    private var iterations = 0

    override fun attemptStep(
        model: SimulationModel,
        params: IntegrationParams,
        t: Double,
        y: DoubleArray,
        h: Double,
    ): StepResult {
        val n = y.size
        val m = 3 * n

        val jacobiSolver = JacobiMatrixSolver(n)
        val jacobiMatrix = Matrix2D(n)
        val gMatrix = Matrix2D(m)
        val wMatrix = Matrix2D(n)
        val matrixBuffer = Matrix2D(n)
        val aIdentityBuffer = Matrix2D(m)
        A.kroneckerMultiply(Matrix2D.createUnitMatrix2D(n), aIdentityBuffer)

        val fBuffer = DoubleArray(n)
        val vectorBuffer1 = DoubleArray(n)
        val vectorBuffer2 = DoubleArray(n)
        val zVector = DoubleArray(m)
        val extBuffer1 = DoubleArray(m)
        val extBuffer2 = DoubleArray(m)
        val yStage = DoubleArray(n)
        val yNext = DoubleArray(n)

        val relTol = if (params.accuracyEnabled) params.accuracy else 1.0

        var step = h
        var retries = 0
        var newFaccon = 1.0
        while (true) {
            jacobiSolver.solve(t, y, jacobiMatrix) { tt, yn, out -> model.evaluateRhs(tt, yn, out) }
            A.kroneckerMultiply(jacobiMatrix, gMatrix)
            for (i in gMatrix.indices) {
                for (j in gMatrix.indices) {
                    gMatrix[i, j] = (if (i == j) 1.0 else 0.0) - step * gMatrix[i, j]
                }
            }
            for (i in wMatrix.indices) {
                for (j in wMatrix.indices) {
                    wMatrix[i, j] = (if (i == j) 1.0 else 0.0) - step * GAMMA * jacobiMatrix[i, j]
                }
            }
            wMatrix.makeLU()
            gMatrix.makeLU()
            zVector.fill(0.0)

            var newtonIterations = 0
            var deltaZNormOld = 0.0
            newFaccon = max(faccon, UROUND).pow(0.8)
            var diverged = false
            while (true) {
                for (i in 0 until 3) {
                    for (j in yStage.indices) yStage[j] = y[j] + zVector[i * n + j]
                    model.evaluateRhs(C[i] + t, yStage, fBuffer)
                    for (j in fBuffer.indices) extBuffer1[i * n + j] = step * fBuffer[j]
                }

                aIdentityBuffer.multiply(extBuffer1, extBuffer2)
                for (i in extBuffer2.indices) extBuffer2[i] -= zVector[i]
                gMatrix.solveLU(extBuffer2, extBuffer1)
                for (i in zVector.indices) zVector[i] += extBuffer1[i]

                val deltaZNorm = zeroSafetyNorm(extBuffer1, zVector, UROUND)

                if (newtonIterations > 0) {
                    val theta = deltaZNorm / deltaZNormOld
                    if (theta >= 1.0) {
                        diverged = true
                        break
                    }
                    newFaccon = theta / (1.0 - theta)
                }
                newtonIterations++
                if (newFaccon * deltaZNorm <= relTol * 1e-2) break
                if (newtonIterations > MAX_NEWTON_ITERATIONS) {
                    diverged = true
                    break
                }
                deltaZNormOld = deltaZNorm
            }

            if (diverged) {
                step /= 2.0
                if (step > BaseIntegrationMethod.minStep(params) && retries < MAX_RETRIES) {
                    retries++
                    continue
                }
                throw IllegalStateException("Radau 5: Newton iteration diverged at t=$t")
            }
            break
        }

        wMatrix.inverseLU(matrixBuffer)
        model.evaluateRhs(t, y, fBuffer)
        for (i in fBuffer.indices) {
            fBuffer[i] = GAMMA * step * fBuffer[i] + E1 * zVector[i] + E2 * zVector[n + i] + E3 * zVector[2 * n + i]
        }
        matrixBuffer.multiply(fBuffer, vectorBuffer1)
        for (i in vectorBuffer1.indices) vectorBuffer1[i] += y[i]
        model.evaluateRhs(t, vectorBuffer1, fBuffer)
        for (i in fBuffer.indices) {
            fBuffer[i] = GAMMA * step * fBuffer[i] + E1 * zVector[i] + E2 * zVector[n + i] + E3 * zVector[2 * n + i]
        }
        matrixBuffer.multiply(fBuffer, vectorBuffer1)

        // y_new = y + z3 (D = (0, 0, 1) selects the third stage block).
        // Note: the source integrator computes this with `yNext[i % n] += D[i % 3] * z[i]`,
        // which is only correct for n = 1; the block form below is the intended Radau IIA update.
        for (i in yNext.indices) yNext[i] = y[i] + zVector[2 * n + i]

        val err1 = radauErrorNorm(y, yNext, vectorBuffer1, relTol, ABS_TOLERANCE)
        val hNew1 = (FAC * step) / err1.pow(1.0 / 4.0)
        val hNew2 = if (iterations > 0) {
            FAC * step * (1.0 / err1).pow(1.0 / 4.0) * (step / stepOld) * (err1Old / err1).pow(1.0 / 4.0)
        } else {
            hNew1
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
        stepOld = step
        err1Old = err1
        faccon = newFaccon
        iterations++

        val nextStep = if (params.accuracyEnabled) min(hNew1, hNew2) else step
        return StepResult(step, nextStep)
    }

    private companion object {
        private const val GAMMA = 3.63783
        private const val UROUND = 1e-16
        private const val FAC = 0.9
        private const val ABS_TOLERANCE = 1e-10
        private const val MAX_NEWTON_ITERATIONS = 10
        private const val MAX_RETRIES = 10

        private val A = Matrix2D(3).apply {
            this[0, 0] = 0.19681547722
            this[0, 1] = -0.06553542585
            this[0, 2] = 0.02377097434
            this[1, 0] = 0.39442431473
            this[1, 1] = 0.29207341166
            this[1, 2] = -0.04154875212
            this[2, 0] = 0.3764030627
            this[2, 1] = 0.51248582618
            this[2, 2] = 0.11111111111
        }

        private val C = doubleArrayOf(0.15505102572, 0.64494897427, 1.0)
        private val E1 = GAMMA / 3.0 * (-13.0 - 7.0 * sqrt(6.0))
        private val E2 = GAMMA / 3.0 * (-13.0 + 7.0 * sqrt(6.0))
        private val E3 = -GAMMA / 3.0
    }
}
