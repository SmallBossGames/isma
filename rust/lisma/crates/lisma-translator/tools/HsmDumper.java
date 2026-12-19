import ru.nstu.isma.compiler.hsm.core.HSM;
import ru.nstu.isma.compiler.hsm.core.exp.EXPPDEOperand;
import ru.nstu.isma.compiler.hsm.core.exp.EXPOperand;
import ru.nstu.isma.compiler.hsm.core.exp.EXPOperator;
import ru.nstu.isma.compiler.hsm.core.exp.EXPParenthesis;
import ru.nstu.isma.compiler.hsm.core.exp.EXPFunctionOperand;
import ru.nstu.isma.compiler.hsm.core.exp.EXPToken;
import ru.nstu.isma.compiler.hsm.core.exp.HMExpression;
import ru.nstu.isma.compiler.hsm.core.hybrid.HMPseudoState;
import ru.nstu.isma.compiler.hsm.core.hybrid.HMState;
import ru.nstu.isma.compiler.hsm.core.hybrid.HMTransaction;
import ru.nstu.isma.compiler.hsm.core.linear.HMLinearEquation;
import ru.nstu.isma.compiler.hsm.core.linear.HMLinearSystem;
import ru.nstu.isma.compiler.hsm.core.linear.HMLinearVar;
import ru.nstu.isma.compiler.hsm.core.var.HMAlgebraicEquation;
import ru.nstu.isma.compiler.hsm.core.var.HMConst;
import ru.nstu.isma.compiler.hsm.core.var.HMDerivativeEquation;
import ru.nstu.isma.compiler.hsm.core.var.HMEquation;
import ru.nstu.isma.compiler.hsm.core.var.HMUnnamedConst;
import ru.nstu.isma.compiler.hsm.core.var.HMVariable;
import ru.nstu.isma.compiler.hsm.core.var.HMVariableTable;
import ru.nstu.isma.compiler.hsm.core.var.pde.HMBoundaryCondition;
import ru.nstu.isma.compiler.hsm.core.var.pde.HMPartialDerivativeEquation;
import ru.nstu.isma.compiler.hsm.core.var.pde.HMSampledSpatialVariable;
import ru.nstu.isma.compiler.hsm.core.var.pde.HMSpatialVariable;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.Map;

/**
 * The canonical structural dump of an HSM — the exact mirror of the Rust
 * side (`rust/lisma/crates/lisma-translator/src/dump.rs`). Both sides:
 *
 * - sort map-backed collections by key (hsm-core uses `HashMap`s with
 *   arbitrary iteration order) and keep list-backed ones in declaration
 *   order;
 * - normalize opaque codes: unnamed constants render by value
 *   (`uconst@<hex>`), pseudo states by declaration index (`pseudo:N`);
 * - render `f64` values as 16-digit hex bit patterns (`NaN` for NaN);
 * - render expressions in POLIZ form, token by token.
 */
final class HsmDumper {
    private final HSM hsm;

    HsmDumper(HSM hsm) {
        this.hsm = hsm;
    }

    String dump() {
        StringBuilder out = new StringBuilder();
        out.append("HSM-DUMP v1\n");
        out.append("isPDE: ").append(hsm.isPDE()).append('\n');
        HMState init = hsm.getAutomata().getInit();
        out.append("initState: ").append(init != null ? init.getCode() : "-").append('\n');
        out.append('\n');

        // Output column list.
        out.append("[out]\n");
        if (hsm.getOut().isEmpty()) {
            out.append("(none)\n");
        } else {
            out.append(String.join(", ", hsm.getOut())).append('\n');
        }
        out.append('\n');

        // Global variable table.
        dumpTable(out, "table global", hsm.getVariableTable());

        // States (declaration order — LinkedHashMap on both sides).
        for (Map.Entry<String, HMState> entry : hsm.getAutomata().getStates().entrySet()) {
            out.append("[state ").append(entry.getKey()).append("]\n");
            dumpTable(out, "  vars", entry.getValue().getVariables());
        }

        // Transitions (LinkedHashSet order — deduplicated by (source, target)).
        out.append("[transitions]\n");
        if (hsm.getAutomata().getTransactions().isEmpty()) {
            out.append("(none)\n");
        }
        for (HMTransaction transaction : hsm.getAutomata().getTransactions()) {
            out.append(transaction.getSource().getCode())
                    .append(" -> ")
                    .append(transaction.getTarget().getCode())
                    .append(" guard: ")
                    .append(transaction.getCondition() != null
                            ? renderExpression(transaction.getCondition())
                            : "null")
                    .append('\n');
        }
        out.append('\n');

        // Pseudo states (LinkedHashSet order; codes replaced by index).
        List<HMPseudoState> pseudoStates = hsm.getAutomata().getAllPseudoStates();
        out.append("[pseudo states]\n");
        if (pseudoStates.isEmpty()) {
            out.append("(none)\n");
        }
        for (int index = 0; index < pseudoStates.size(); index++) {
            HMPseudoState pseudo = pseudoStates.get(index);
            out.append("pseudo:").append(index).append(" condition: ")
                    .append(pseudo.getCondition() != null
                            ? renderExpression(pseudo.getCondition())
                            : "null")
                    .append('\n');
            dumpTable(out, "  vars", pseudo.getVariables());
        }
        out.append('\n');

        // Linear system (vars sorted by name — HashMap; equations in order).
        out.append("[linear]\n");
        HMLinearSystem linear = hsm.getLinearSystem();
        // hsm-core leaves `equations` null until the first addVar/createEquation.
        List<HMLinearEquation> equations = linear.getEquations();
        if (equations == null) {
            equations = Collections.emptyList();
        }
        if (linear.getVars().isEmpty() && equations.isEmpty()) {
            out.append("(none)\n");
        }
        List<String> names = new ArrayList<>(linear.getVars().keySet());
        Collections.sort(names);
        for (String name : names) {
            HMLinearVar variable = linear.getVars().get(name);
            out.append("var ").append(name).append(" col: ")
                    .append(variable.getColumnIndex() != null
                            ? variable.getColumnIndex().toString()
                            : "-")
                    .append('\n');
        }
        for (int index = 0; index < equations.size(); index++) {
            HMLinearEquation equation = equations.get(index);
            List<String> left = new ArrayList<>();
            for (HMExpression expression : equation.getLeftPart()) {
                left.add(renderExpression(expression));
            }
            out.append("eq ").append(index).append(": lhs [")
                    .append(String.join(", ", left))
                    .append("] rhs ")
                    .append(equation.getRightPart() != null
                            ? renderExpression(equation.getRightPart())
                            : "null")
                    .append('\n');
        }
        return out.toString();
    }

    // ------------------------------------------------------------------
    // Tables
    // ------------------------------------------------------------------

    void dumpTable(StringBuilder out, String header, HMVariableTable table) {
        out.append('[').append(header).append("]\n");
        List<HMVariable> variables = new ArrayList<>(table.variables());
        variables.sort(Comparator.comparing(this::normalizedKey)
                .thenComparing(this::renderVariable));
        if (variables.isEmpty()) {
            out.append("  (none)\n");
        }
        for (HMVariable variable : variables) {
            out.append("  var ").append(normalizedKey(variable))
                    .append(' ').append(renderVariable(variable)).append('\n');
        }
        // Setters (sorted by key — HashMap on both sides).
        Map<String, HMExpression> setters = table.getSetters();
        List<String> keys = new ArrayList<>(setters.keySet());
        Collections.sort(keys);
        for (String key : keys) {
            out.append("  setter ").append(key).append(" = ")
                    .append(renderExpression(setters.get(key))).append('\n');
        }
    }

    /** The dump key: the code, or `uconst@<hex>` for unnamed constants. */
    String normalizedKey(HMVariable variable) {
        if (variable instanceof HMUnnamedConst) {
            return "uconst@" + fmtF64(((HMUnnamedConst) variable).getValue());
        }
        return variable.getCode();
    }

    // ------------------------------------------------------------------
    // Variables
    // ------------------------------------------------------------------

    String renderVariable(HMVariable variable) {
        // instanceof chain, most derived first (the Java class hierarchy).
        if (variable instanceof HMSampledSpatialVariable) {
            HMSampledSpatialVariable sampled = (HMSampledSpatialVariable) variable;
            return "sspatial from=" + renderBoundConst(sampled.getValFrom())
                    + " to=" + renderBoundConst(sampled.getValTo())
                    + " apxType=" + renderApxType(sampled.getType())
                    + " apxVal=" + renderBoundConst(sampled.getApxVal());
        }
        if (variable instanceof HMSpatialVariable) {
            HMSpatialVariable spatial = (HMSpatialVariable) variable;
            return "spatial from=" + renderBoundConst(spatial.getValFrom())
                    + " to=" + renderBoundConst(spatial.getValTo());
        }
        if (variable instanceof HMLinearVar) {
            HMLinearVar linear = (HMLinearVar) variable;
            return "linear col=" + (linear.getColumnIndex() != null
                    ? linear.getColumnIndex().toString()
                    : "-");
        }
        if (variable instanceof HMPartialDerivativeEquation) {
            return renderPde((HMPartialDerivativeEquation) variable);
        }
        if (variable instanceof HMDerivativeEquation) {
            HMDerivativeEquation equation = (HMDerivativeEquation) variable;
            return "ode right=" + renderRightPart(equation)
                    + " initial=" + renderInitial(equation.getInitial());
        }
        if (variable instanceof HMUnnamedConst) {
            HMConst constant = (HMConst) variable;
            return "uconst value=" + fmtF64(constant.getValue());
        }
        if (variable instanceof HMConst) {
            HMConst constant = (HMConst) variable;
            return "const value=" + (constant.getValue() != null
                            ? fmtF64(constant.getValue())
                            : "-")
                    + " right=" + (constant.getRightPart() != null
                            ? renderExpression(constant.getRightPart())
                            : "-");
        }
        if (variable instanceof HMAlgebraicEquation || variable instanceof HMEquation) {
            return "alg right=" + renderRightPart((HMEquation) variable);
        }
        return "plain";
    }

    String renderPde(HMPartialDerivativeEquation pde) {
        StringBuilder out = new StringBuilder();
        out.append("pde right=").append(renderRightPart(pde))
                .append(" initial=").append(renderInitial(pde.getInitial()));
        // Spatial variables (HashMap-keyed in hsm-core — sorted by code).
        List<HMSpatialVariable> spatial = new ArrayList<>(pde.getVariables());
        spatial.sort(Comparator.comparing(HMVariable::getCode));
        List<String> spatialParts = new ArrayList<>();
        for (HMSpatialVariable variable : spatial) {
            spatialParts.add(variable.getCode() + ":" + pde.getVariableOrder(variable));
        }
        out.append(" spatial=[").append(String.join(",", spatialParts)).append(']');
        // Parameters (HashMap-keyed — sorted by spatial code).
        List<Map.Entry<HMSpatialVariable, HMConst>> params =
                new ArrayList<>(pde.getParams().entrySet());
        params.sort(Comparator.comparing(entry -> entry.getKey().getCode()));
        List<String> paramParts = new ArrayList<>();
        for (Map.Entry<HMSpatialVariable, HMConst> entry : params) {
            HMConst param = entry.getValue();
            paramParts.add(entry.getKey().getCode()
                    + "[right=" + (param.getRightPart() != null
                            ? renderExpression(param.getRightPart())
                            : "-")
                    + ",value=" + (param.getValue() != null
                            ? fmtF64(param.getValue())
                            : "-")
                    + "]");
        }
        out.append(" params=[").append(String.join(",", paramParts)).append(']');
        // Boundaries (list order on both sides).
        List<String> bounds = new ArrayList<>();
        for (HMBoundaryCondition boundary : pde.getBoundaries()) {
            bounds.add(renderBoundary(boundary));
        }
        out.append(" bounds=[").append(String.join(",", bounds)).append(']');
        return out.toString();
    }

    String renderApxType(HMSampledSpatialVariable.ApproximateType type) {
        if (type == null) {
            return "-";
        }
        switch (type) {
            case BY_STEP:
                return "byStep";
            case BY_NUMBER_OF_PIECES:
                return "byPieces";
            default:
                return "-";
        }
    }

    String renderRightPart(HMEquation equation) {
        return equation.getRightPart() != null
                ? renderExpression(equation.getRightPart())
                : "null";
    }

    String renderInitial(HMConst initial) {
        if (initial == null) {
            return "null";
        }
        if (initial instanceof HMUnnamedConst) {
            return "value=" + (initial.getValue() != null
                    ? fmtF64(initial.getValue())
                    : "-");
        }
        return "code=" + initial.getCode()
                + " right=" + (initial.getRightPart() != null
                        ? renderExpression(initial.getRightPart())
                        : "-")
                + " value=" + (initial.getValue() != null
                        ? fmtF64(initial.getValue())
                        : "-");
    }

    String renderBoundConst(HMConst constant) {
        if (constant == null) {
            return "-";
        }
        return constant.getValue() != null ? fmtF64(constant.getValue()) : "-";
    }

    String renderBoundary(HMBoundaryCondition boundary) {
        String type = boundary.getType() != null ? boundary.getType().name() : "-";
        String side = boundary.getSide() != null ? sideName(boundary.getSide()) : "-";
        String spatial = boundary.getSpatialVar() != null
                ? boundary.getSpatialVar().getCode()
                : "-";
        String equation = boundary.getEquation() != null
                ? boundary.getEquation().getCode()
                : "-";
        return "[type=" + type
                + " der=" + boundary.getDerOrder()
                + " side=" + side
                + " spatial=" + spatial
                + " eq=" + equation
                + " value=" + (boundary.getValue() != null
                        ? renderExpression(boundary.getValue())
                        : "-")
                + "]";
    }

    String sideName(HMBoundaryCondition.SideType side) {
        switch (side) {
            case LEFT:
                return "left";
            case RIGHT:
                return "right";
            case BOTH:
                return "both";
            default:
                return "-";
        }
    }

    // ------------------------------------------------------------------
    // Expressions (POLIZ, token by token)
    // ------------------------------------------------------------------

    String renderExpression(HMExpression expression) {
        StringBuilder out = new StringBuilder();
        boolean first = true;
        for (EXPToken token : expression.getTokens()) {
            if (!first) {
                out.append(' ');
            }
            first = false;
            renderToken(out, token);
        }
        return out.toString();
    }

    void renderToken(StringBuilder out, EXPToken token) {
        // EXPPDEOperand and EXPFunctionOperand extend EXPOperand — check
        // them first.
        if (token instanceof EXPPDEOperand) {
            out.append(renderPdeOperand((EXPPDEOperand) token));
        } else if (token instanceof EXPFunctionOperand) {
            EXPFunctionOperand function = (EXPFunctionOperand) token;
            out.append(function.getName()).append('(');
            List<HMExpression> args = function.getArgs();
            for (int index = 0; index < args.size(); index++) {
                if (index > 0) {
                    out.append(',');
                }
                out.append(renderExpression(args.get(index)));
            }
            out.append(')');
        } else if (token instanceof EXPOperand) {
            HMVariable variable = ((EXPOperand) token).getVariable();
            if (variable == null) {
                out.append("null");
            } else if (variable instanceof HMUnnamedConst) {
                out.append(fmtF64(((HMUnnamedConst) variable).getValue()));
            } else {
                out.append(variable.getCode());
            }
        } else if (token instanceof EXPOperator) {
            EXPOperator operator = (EXPOperator) token;
            String symbol = symbol(operator.getCode());
            if (operator.getArity() == EXPOperator.ArityType.UNARY) {
                out.append("un").append(symbol);
            } else {
                out.append(symbol);
            }
        } else if (token instanceof EXPParenthesis) {
            out.append(((EXPParenthesis) token).getType()
                    == EXPParenthesis.Type.OPEN ? "(" : ")");
        }
    }

    String symbol(EXPOperator.Code code) {
        switch (code) {
            case ADDITION:
                return "+";
            case SUBTRACTION:
                return "-";
            case MULTIPLICATION:
                return "*";
            case DIVISION:
                return "/";
            case INVOLUTION:
                return "^";
            case GREATER_THAN:
                return ">";
            case LESS_THAN:
                return "<";
            case GREATER_OR_EQUAL:
                return ">=";
            case LESS_OR_EQUAL:
                return "<=";
            case EQUAL:
                return "==";
            case NOT_EQUAL:
                return "!=";
            case AND:
                return "and";
            case OR:
                return "or";
            case NOT:
                return "!";
            default:
                return "?";
        }
    }

    String renderPdeOperand(EXPPDEOperand operand) {
        String unknown = operand.getVariable().getCode();
        HMSpatialVariable first = operand.getFirstSpatialVariable();
        HMSpatialVariable second = operand.getSecondSpatialVariable();
        int order = operand.getOrder() != null ? operand.getOrder().getI() : 1;
        StringBuilder out = new StringBuilder();
        if (first != null && second != null) {
            out.append("DD(").append(unknown).append(',')
                    .append(first.getCode()).append(',')
                    .append(second.getCode()).append(')');
        } else if (first != null) {
            out.append("D(").append(unknown).append(',')
                    .append(first.getCode()).append(')');
        } else {
            out.append(unknown);
        }
        if (order != 1) {
            out.append(',').append(order);
        }
        // Sampled spatial variables (FDM-stage data; absent after
        // translation) — the Rust side renders them the same way.
        if (first instanceof HMSampledSpatialVariable) {
            out.append(",s(").append(first.getCode()).append(')');
        }
        if (second instanceof HMSampledSpatialVariable) {
            out.append(",s(").append(second.getCode()).append(')');
        }
        return out.toString();
    }

    // ------------------------------------------------------------------
    // Numbers
    // ------------------------------------------------------------------

    /**
     * The exact, implementation-independent rendering of a double: the
     * 16-digit hex bit pattern (or `NaN`) — mirrors the Rust side's
     * `format!("{:016x}", value.to_bits())`.
     */
    static String fmtF64(double value) {
        if (Double.isNaN(value)) {
            return "NaN";
        }
        String hex = Long.toHexString(Double.doubleToLongBits(value));
        while (hex.length() < 16) {
            hex = "0" + hex;
        }
        return hex;
    }
}