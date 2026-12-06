package ru.nstu.isma.intg.utils.numerics

/**
 * Newton-Raphson solver for F(y) = 0 with a finite-difference Jacobian.
 *
 * Ported from isma-next-math-common. Iterates until the Newton step
 * `J^-1 * F(y)` has norm (see [zeroSafetyNorm]) under [accuracy].
 */
class NewtonRaphson(private val size: Int) {

    private val jacobiSolver = JacobiMatrixSolver(size)
    private val jacobiMatrix = Matrix2D(size)
    private val vectorBuffer1 = DoubleArray(size)
    private val vectorBuffer2 = DoubleArray(size)

    fun solve(
        startValue: DoubleArray,
        outValue: DoubleArray,
        accuracy: Double,
        equations: (y: DoubleArray, out: DoubleArray) -> Unit,
    ) {
        startValue.copyInto(outValue)
        while (true) {
            equations(outValue, vectorBuffer1)
            jacobiSolver.solve(outValue, jacobiMatrix, equations)
            jacobiMatrix.makeLU()
            jacobiMatrix.solveLU(vectorBuffer1, vectorBuffer2)
            for (i in outValue.indices) {
                outValue[i] -= vectorBuffer2[i]
            }
            if (zeroSafetyNorm(vectorBuffer2, outValue) <= accuracy) return
        }
    }
}
