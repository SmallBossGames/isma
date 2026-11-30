package ru.nstu.isma.intg.utils.numerics

import kotlin.math.abs
import kotlin.math.max

/**
 * Finite-difference Jacobian of a system function F(y).
 *
 * Ported from isma-next-math-common.
 */
class JacobiMatrixSolver(private val size: Int) {

    private val vectorBuffer1 = DoubleArray(size)
    private val vectorBuffer2 = DoubleArray(size)

    /** Computes the Jacobian of [equations] at [y] into [outJacobiMatrix]. */
    fun solve(y: DoubleArray, outJacobiMatrix: Matrix2D, equations: (y: DoubleArray, out: DoubleArray) -> Unit) {
        equations(y, vectorBuffer1)
        y.copyInto(vectorBuffer2)
        for (i in vectorBuffer2.indices) {
            val r = max(1e-14, 1e-7 * abs(y[i]))
            val jacobiColumn = outJacobiMatrix.columns[i]
            vectorBuffer2[i] += r
            equations(vectorBuffer2, jacobiColumn)
            for (j in jacobiColumn.indices) {
                jacobiColumn[j] = (jacobiColumn[j] - vectorBuffer1[j]) / r
            }
            vectorBuffer2[i] = y[i]
        }
    }

    /** Computes the Jacobian of F(t, y) at (t, y) into [outJacobiMatrix]. */
    fun solve(t: Double, y: DoubleArray, outJacobiMatrix: Matrix2D, equations: (t: Double, y: DoubleArray, out: DoubleArray) -> Unit) {
        equations(t, y, vectorBuffer1)
        y.copyInto(vectorBuffer2)
        for (i in vectorBuffer2.indices) {
            val r = max(1e-14, 1e-7 * abs(y[i]))
            val jacobiColumn = outJacobiMatrix.columns[i]
            vectorBuffer2[i] += r
            equations(t, vectorBuffer2, jacobiColumn)
            for (j in jacobiColumn.indices) {
                jacobiColumn[j] = (jacobiColumn[j] - vectorBuffer1[j]) / r
            }
            vectorBuffer2[i] = y[i]
        }
    }
}
