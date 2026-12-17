package ru.nstu.isma.compiler.hsm.jvm

import ru.nstu.isma.compiler.hsm.core.common.HMExpressionBuilder
import ru.nstu.isma.compiler.hsm.core.HSM
import ru.nstu.isma.compiler.hsm.core.events.HSMEventFunctionGroup
import ru.nstu.isma.compiler.hsm.core.events.HSMEventFunctionGroupEvaluator
import ru.nstu.isma.compiler.hsm.core.exp.EXPOperator
import ru.nstu.isma.compiler.hsm.core.exp.HMExpression
import ru.nstu.isma.compiler.hsm.core.hybrid.HMPseudoState
import ru.nstu.isma.compiler.hsm.core.hybrid.HMTransaction
import ru.nstu.isma.compiler.hsm.core.`var`.HMAlgebraicEquation
import ru.nstu.isma.compiler.hsm.core.`var`.HMDerivativeEquation
import ru.nstu.isma.compiler.hsm.jvm.calcmodel.*
import ru.nstu.isma.compiler.hsm.jvm.calcmodel.EventFunctionGroup.StepChoiceRule

/**
 * Generates the source of the compiled model class: a self-contained Java
 * class extending [HybridSystem] and implementing [InitialStateProvider].
 * Everything the model needs at runtime — equations, guards with their event
 * function groups, the state graph and the initial conditions — is rendered
 * directly against calcmodel types, so the generated class links against
 * calcmodel and the JDK only (no compiler-internal module at runtime).
 *
 * @author Maria Nasyrova
 * @since 05.10.2015
 */
class AnalyzedHybridSystemClassBuilder(
    private val hsm: HSM,
    private val packageName: String,
    private val className: String
) {
    val indexProvider = EquationIndexProvider(hsm)

    private val hmExpressionBuilder = HMExpressionBuilder(indexProvider)

    fun buildSourceCode(): String {
        return renderClassTemplate(
            packageName = packageName,
            importStatements = renderImports(),
            className = className,
            initialState = renderInitialState(),
            daeSystem = renderDaeSystem(),
            states = renderStates(),
            pseudoStates = renderPseudoStates(),
        )
    }

    /**
     * Renders the [InitialStateProvider.initialState] method: every ODE initial
     * condition is baked into the generated code as a literal; the TIME
     * variable's initial condition equals the run's start time, preserving the
     * `HSM.initTimeEquation` semantics the runner used to apply to the
     * deserialized HSM.
     */
    private fun renderInitialState(): String {
        val odes = hsm.variableTable.odes
        val assignments = odes.joinToString(separator = "\n") { ode ->
            val index = requireNotNull(indexProvider.getDifferentialEquationIndex(ode.code)) {
                "No differential-equation index for ${ode.code}"
            }
            val value = if (ode.code == HSM.TIME) "startTime" else renderDouble(ode.initialValue)
            "        y[$index] = $value;"
        }

        return "public double[] initialState(double startTime) {\n" +
            "    double[] y = new double[${odes.size}];\n" +
            assignments + "\n" +
            "    return y;\n" +
            "}"
    }

    /** Renders a double as a Java literal (NaN/infinity have no literal form). */
    private fun renderDouble(value: Double): String = when {
        value.isNaN() -> "Double.NaN"
        value == Double.POSITIVE_INFINITY -> "Double.POSITIVE_INFINITY"
        value == Double.NEGATIVE_INFINITY -> "Double.NEGATIVE_INFINITY"
        else -> value.toString()
    }

    /** Renders `buildDaeSystem()`: the main DAE system is the init state's equations. */
    private fun renderDaeSystem(): String {
        val des = renderDifferentialEquations(hsm.variableTable.odes)
        val aes = renderAlgebraicEquations(hsm.variableTable.algs)

        return "private static DaeSystem buildDaeSystem() {\n" +
            "    return new DaeSystem(\n" +
            "        new DifferentialEquation[] {$des},\n" +
            "        new AlgebraicEquation[] {$aes}\n" +
            "    );\n" +
            "}"
    }

    /** Renders `buildStates()`: the init state plus every other automaton state. */
    private fun renderStates(): String {
        val entries = mutableListOf(
            renderStatePut(HSM.INIT_STATE, hsm.variableTable.odes, hsm.variableTable.algs, getTransactions(HSM.INIT_STATE), hsm.variableTable.setters)
        )
        for (state in hsm.automata.states.values) {
            if (HSM.INIT_STATE != state.code) {
                entries.add(
                    renderStatePut(state.code, state.variables.odes, state.variables.algs, getTransactions(state.code), state.variables.setters)
                )
            }
        }

        return "private static Map<String, HybridSystem.State> buildStates() {\n" +
            "    Map<String, HybridSystem.State> states = new HashMap<>();\n" +
            entries.joinToString(separator = "\n") { "    $it" } + "\n" +
            "    return states;\n" +
            "}"
    }

    private fun renderStatePut(
        code: String,
        odes: List<HMDerivativeEquation>,
        algs: List<HMAlgebraicEquation>,
        transactions: Set<HMTransaction>,
        setters: Map<String, HMExpression>,
    ): String {
        return "states.put(\"$code\", new HybridSystem.State(\"$code\",\n" +
            "    List.of(${renderDifferentialEquations(odes)}),\n" +
            "    List.of(${renderAlgebraicEquations(algs)}),\n" +
            "    List.of(${renderGuards(transactions)}),\n" +
            "    List.of(${renderSetters(setters)})));"
    }

    /**
     * Renders `buildPseudoStates()`: the synthetic `initPseudo` state (one
     * guard per pseudo state, checking its condition) plus every pseudo state
     * with its local equations.
     */
    private fun renderPseudoStates(): String {
        val entries = mutableListOf<String>()
        val allPseudoStates = hsm.automata.allPseudoStates
        if (allPseudoStates.isNotEmpty()) {
            val initPseudoCode = HybridSystem.INIT_PSEUDO_STATE
            val guards = allPseudoStates.joinToString(", ") {
                renderGuard(initPseudoCode, it.code, it.condition)
            }
            entries.add(
                "pseudoStates.put(\"$initPseudoCode\", new HybridSystem.State(\"$initPseudoCode\",\n" +
                    "    List.of(),\n" +
                    "    List.of(),\n" +
                    "    List.of($guards),\n" +
                    "    List.of()));"
            )
        }
        for (pseudoState in allPseudoStates) {
            entries.add(renderPseudoStatePut(pseudoState))
        }

        return "private static Map<String, HybridSystem.State> buildPseudoStates() {\n" +
            "    Map<String, HybridSystem.State> pseudoStates = new HashMap<>();\n" +
            entries.joinToString(separator = "\n") { "    $it" } + "\n" +
            "    return pseudoStates;\n" +
            "}"
    }

    private fun renderPseudoStatePut(state: HMPseudoState): String {
        return "pseudoStates.put(\"${state.code}\", new HybridSystem.State(\"${state.code}\",\n" +
            "    List.of(${renderDifferentialEquations(state.variables.odes)}),\n" +
            "    List.of(${renderAlgebraicEquations(state.variables.algs)}),\n" +
            "    List.of(),\n" +
            "    List.of(${renderSetters(state.variables.setters)})));"
    }

    private fun getTransactions(fromStateCode: String): Set<HMTransaction> {
        return hsm.automata.transactions
            .filter { it.source.code == fromStateCode }
            .toSet()
    }

    private fun renderDifferentialEquations(odes: List<HMDerivativeEquation>): String {
        return odes.joinToString(separator = ", ") {
            renderDifferentialEquation(it.code, it.rightPart)
        }
    }

    private fun renderDifferentialEquation(code: String, rightPart: HMExpression): String {
        val index = (indexProvider.getDifferentialEquationIndex(code)!!).toString()
        val de = renderWithRhs(rightPart)

        return "new DifferentialEquation(\"$code\", $index, $de)"
    }

    private fun renderWithRhs(rightPart: HMExpression): String {
        val expression = hmExpressionBuilder.buildExpression(rightPart, false, true)

        return "(y, rhs) -> ($expression), \"$expression\""
    }

    private fun renderAlgebraicEquations(algs: List<HMAlgebraicEquation>): String {
        return algs.joinToString(separator = ", ") { renderAlgebraicEquation(it) }
    }

    private fun renderAlgebraicEquation(ae: HMAlgebraicEquation): String {
        val expression = hmExpressionBuilder.buildExpression(ae.rightPart, true)
        val index = (indexProvider.getAlgebraicEquationIndex(ae.code)!!).toString()

        return "new AlgebraicEquation(\"${ae.code}\", $index, (y) -> ($expression), \"$expression\")"
    }

    private fun renderGuards(transactions: Set<HMTransaction>): String {
        return transactions.joinToString(separator = ", ") {
            renderGuard(it.source.code, it.target.code, it.condition)
        }
    }

    private fun renderGuard(fromState: String, toState: String, rightPart: HMExpression): String {
        return "guard(\"$fromState\", \"$toState\", ${renderWithRhs(rightPart)}, ${renderEventFunctionGroup(rightPart)})"
    }

    private fun renderSetters(setters: Map<String, HMExpression>): String {
        return setters.entries.joinToString(separator = ", ") {
            renderDifferentialEquation(it.key, it.value)
        }
    }

    private fun renderEventFunctionGroup(guard: HMExpression): String {
        val eventFunctionGroup = HSMEventFunctionGroupEvaluator.evaluate(guard)

        return "new EventFunctionGroup(${renderStepChoiceRule(eventFunctionGroup)}, new ArrayList<>(List.of(${renderEventFunctions(eventFunctionGroup)})))"
    }

    private fun renderStepChoiceRule(eventFunctionGroup: HSMEventFunctionGroup): String {
        val ruleValue = when (val operatorCode = eventFunctionGroup.operatorCode) {
            null -> {
                StepChoiceRule.NONE.name
            }
            EXPOperator.Code.AND -> {
                StepChoiceRule.MAX.name
            }
            EXPOperator.Code.OR -> {
                StepChoiceRule.MIN.name
            }
            else -> {
                throw IllegalArgumentException("Unknown operator code \"$operatorCode\"")
            }
        }

        return "${EventFunctionGroup::class.java.simpleName}.${StepChoiceRule::class.java.simpleName}.$ruleValue"
    }

    private fun renderEventFunctions(eventFunctionGroup: HSMEventFunctionGroup): String {
        return eventFunctionGroup.expressions
            .joinToString(separator = ", ") { renderEventFunction(it) }
    }

    private fun renderEventFunction(eventFunctionExpression: HMExpression): String {
        return "new EventFunction(${renderWithRhs(eventFunctionExpression)})"
    }

    private fun renderImports(): String {
        return IMPORT_CLASSES.joinToString(separator = "\n") {
            "import ${it.canonicalName};"
        }
    }

    companion object {
        private val IMPORT_CLASSES = listOf(
            DifferentialEquation::class.java,
            AlgebraicEquation::class.java,
            HybridSystem::class.java,
            DaeSystem::class.java,
            Guard::class.java,
            EventFunctionGroup::class.java,
            EventFunction::class.java,
            InitialStateProvider::class.java,
            java.util.Map::class.java,
            java.util.HashMap::class.java,
            java.util.List::class.java,
            java.util.ArrayList::class.java,
        )

        @JvmStatic
        private fun renderClassTemplate(
            packageName: String,
            importStatements: String,
            className: String,
            initialState: String,
            daeSystem: String,
            states: String,
            pseudoStates: String,
        ) = """
            package $packageName;
            $importStatements

            /**
             * Generated by ISMA
            */

            public class $className extends HybridSystem implements InitialStateProvider {
                public $className() {
                    super(buildDaeSystem(), buildStates(), buildPseudoStates());
                }

            $initialState

            $daeSystem

            $states

            $pseudoStates

                private static Guard guard(String fromStateName, String toStateName, Guard.GuardPredicate predicate, String description, EventFunctionGroup eventFunctionGroup) {
                    Guard guard = new Guard(fromStateName, toStateName, predicate, description);
                    guard.setEventFunctionGroup(eventFunctionGroup);
                    return guard;
                }
            }

            """
    }

}