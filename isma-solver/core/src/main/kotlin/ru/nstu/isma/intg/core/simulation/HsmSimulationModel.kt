package ru.nstu.isma.intg.core.simulation

import ru.nstu.isma.compiler.hsm.jvm.calcmodel.AlgebraicEquation
import ru.nstu.isma.compiler.hsm.jvm.calcmodel.DaeSystem
import ru.nstu.isma.compiler.hsm.jvm.calcmodel.DifferentialEquation
import ru.nstu.isma.compiler.hsm.jvm.calcmodel.HybridSystem
import ru.nstu.isma.intg.api.EventFunction
import ru.nstu.isma.intg.api.SimulationModel

/**
 * A [SimulationModel] backed by a compiled hybrid system (HSM).
 *
 * Wraps the DaeSystem right-hand side, the hybrid-system transitions, and the
 * current state's guards (as event functions) behind the runner's model
 * contract. Result points are delivered to [onPoint] as (t, y, f, aeRhs),
 * where f is the differential right-hand side and aeRhs the algebraic one.
 */
class HsmSimulationModel(
    private val hybridSystem: HybridSystem,
    override val initialY: DoubleArray,
    private val onPoint: (t: Double, y: DoubleArray, f: DoubleArray, aeRhs: DoubleArray) -> Unit,
    private val cancellationCheck: () -> Boolean,
) : SimulationModel {

    private var daeSystem: DaeSystem = hybridSystem.daeSystem
    private var differentialEquations: Array<DifferentialEquation> = daeSystem.differentialEquations
    private var algebraicEquations: Array<AlgebraicEquation> = daeSystem.algebraicEquations
    private val rhs: Array<DoubleArray> = daeSystem.createEmptyRhs()

    override fun evaluateRhs(t: Double, y: DoubleArray, out: DoubleArray) {
        calculateRhs(y)
        rhs[DaeSystem.RHS_DE_PART_IDX].copyInto(out)
    }

    override fun checkTransitions(t: Double, y: DoubleArray): Boolean {
        calculateRhs(y)
        val changeSet = hybridSystem.checkTransitions(y, rhs)
        if (changeSet.isEmpty) return false

        for ((index, change) in changeSet.initialValueSetters) {
            y[index] = change.value.apply(y, emptyArray())
        }
        daeSystem = changeSet.apply(daeSystem)
        differentialEquations = daeSystem.differentialEquations
        algebraicEquations = daeSystem.algebraicEquations
        return true
    }

    override val events: List<EventFunction>
        get() = hybridSystem.currentState.guards.flatMap { guard ->
            guard.eventFunctionGroup.eventFunctions.map { eventFunction ->
                EventFunction { _, y -> eventFunction.apply(y, calculateRhs(y)) }
            }
        }

    override fun onResultPoint(t: Double, y: DoubleArray) {
        val fullRhs = calculateRhs(y)
        onPoint(t, y, fullRhs[DaeSystem.RHS_DE_PART_IDX], fullRhs[DaeSystem.RHS_AE_PART_IDX])
    }

    override fun isCancelled(): Boolean = cancellationCheck()

    private fun calculateRhs(y: DoubleArray): Array<DoubleArray> {
        val aePart = DoubleArray(algebraicEquations.size)
        for (i in algebraicEquations.indices) {
            aePart[i] = algebraicEquations[i].apply(y)
        }
        rhs[DaeSystem.RHS_AE_PART_IDX] = aePart

        val dePart = DoubleArray(differentialEquations.size)
        for (i in differentialEquations.indices) {
            dePart[i] = differentialEquations[i].apply(y, rhs)
        }
        rhs[DaeSystem.RHS_DE_PART_IDX] = dePart
        return rhs
    }
}
