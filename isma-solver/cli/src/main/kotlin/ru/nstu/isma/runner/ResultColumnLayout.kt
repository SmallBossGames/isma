package ru.nstu.isma.runner

import ru.nstu.isma.compiler.hsm.jvm.calcmodel.DaeSystem

/**
 * The ordered result-column layout for a model, derived from its [DaeSystem]
 * — equation names and order as baked into the compiled model.
 *
 * The layout is a fixed protocol that the orchestrator and the UI both rely
 * on:
 *   1. `TIME` — the integration time.
 *   2. `DE_<i>[-<code>]` — one per differential equation (state values).
 *   3. `AE_<i>[-<code>]` — one per algebraic equation (algebraic RHS).
 *   4. `f<i>` — one per differential equation (differential RHS).
 *
 * [names] and [row] always agree on this order.
 */
class ResultColumnLayout(daeSystem: DaeSystem) {
    val names: List<String> = buildNames(daeSystem)
    val columnCount: Int = names.size

    /** Builds the result row for the point (t, y) with right-hand sides [f] and [aeRhs]. */
    fun row(t: Double, y: DoubleArray, f: DoubleArray, aeRhs: DoubleArray): DoubleArray {
        val row = DoubleArray(1 + y.size + aeRhs.size + f.size)
        var index = 0
        row[index++] = t
        System.arraycopy(y, 0, row, index, y.size); index += y.size
        System.arraycopy(aeRhs, 0, row, index, aeRhs.size); index += aeRhs.size
        System.arraycopy(f, 0, row, index, f.size)
        return row
    }

    private fun buildNames(daeSystem: DaeSystem): List<String> {
        val differentialEquations = daeSystem.differentialEquations
        val algebraicEquations = daeSystem.algebraicEquations
        val deCount = differentialEquations.size
        val aeCount = algebraicEquations.size

        val names = ArrayList<String>(1 + deCount + aeCount + deCount)
        names.add("TIME")
        for (i in 0 until deCount) {
            names.add("DE_$i-${differentialEquations[i].name}")
        }
        for (i in 0 until aeCount) {
            names.add("AE_$i-${algebraicEquations[i].name}")
        }
        for (i in 0 until deCount) {
            names.add("f$i")
        }
        return names
    }
}
