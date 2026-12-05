package ru.nstu.isma.compiler.hsm.core.common;

import ru.nstu.isma.compiler.hsm.core.exp.*;
import ru.nstu.isma.compiler.hsm.core.linear.HMLinearVar;
import ru.nstu.isma.compiler.hsm.core.service.Poliz2InfixConverter;
import ru.nstu.isma.compiler.hsm.core.var.HMAlgebraicEquation;
import ru.nstu.isma.compiler.hsm.core.var.HMConst;
import ru.nstu.isma.compiler.hsm.core.var.HMDerivativeEquation;
import ru.nstu.isma.compiler.hsm.core.var.HMVariable;

import java.util.HashSet;
import java.util.LinkedList;
import java.util.List;
import java.util.Set;

/**
 * @author Maria Nasyrova
 * @since 05.10.2015
 */
public class HMExpressionBuilder {

    private final IndexProvider context;

    /** AE right parts currently being inlined (cycle detection for AE-to-AE references). */
    private final Set<String> inlining = new HashSet<>();

    public HMExpressionBuilder(IndexProvider context) {
        this.context = context;
    }

    public String buildExpression(HMExpression exp) {
        return buildExpression(exp, false, false);
    }

    public String buildExpression(HMExpression exp, boolean needDeepAlgCalc) {
        return buildExpression(exp, needDeepAlgCalc, false);
    }

    public String buildExpression(HMExpression exp, boolean needDeepAlgCalc, boolean forOde) {
        StringBuilder str = new StringBuilder();
        if (exp.getType() == HMExpression.Type.POLIZ) {
            Poliz2InfixConverter converter = new Poliz2InfixConverter(exp);
            exp = converter.convert();
        }
        exp.getTokens().stream().forEach(t -> {
            if (t instanceof EXPOperator) {
                doOperator(str, (EXPOperator) t);
            } else if (t instanceof EXPParenthesis) {
                str.append(t.toString());
            } else if (t instanceof EXPFunctionOperand) {
                doFunction(str, (EXPFunctionOperand) t, needDeepAlgCalc, forOde);
            } else if (t instanceof EXPOperand) {
                HMVariable var = ((EXPOperand) t).getVariable();
                if (var instanceof HMConst) {
                    str.append(((HMConst) var).getValue()); // todo формат double
                } else if (var instanceof HMAlgebraicEquation && needDeepAlgCalc) {
                    // Deep algebraic calc: inline the referenced AE's right part so the
                    // generated AE lambda is self-contained. The runtime feeds AE functions
                    // only the DE state `y` (HsmSimulationModel.calculateRhs) and there is
                    // no algebraic-value provider in the generated scope — the former
                    // `a.getValue(idx)` emission never compiled (e2e defect 2026-12:
                    // 2tanks/shassi/redplot).
                    HMAlgebraicEquation referenced = (HMAlgebraicEquation) var;
                    if (!inlining.add(referenced.getCode())) {
                        throw new IllegalArgumentException(
                                "Cyclic algebraic equation reference while inlining: " + referenced.getCode());
                    }
                    try {
                        if (referenced.getRightPart() == null) {
                            throw new IllegalStateException(
                                    "Algebraic equation has no right-hand side: " + referenced.getCode());
                        }
                        str.append("(").append(buildExpression(referenced.getRightPart(), true, forOde)).append(")");
                    } finally {
                        inlining.remove(referenced.getCode());
                    }
                } else if (var instanceof HMDerivativeEquation) {
                    str.append(context.getDifferentialArrayCode(var.getCode()));
                } else if (var instanceof HMLinearVar || (var instanceof HMAlgebraicEquation && !needDeepAlgCalc)) {
                    if (forOde) {
                        str.append(context.getAlgebraicArrayCodeForDifferentialEquation(var.getCode()));
                    } else {
                        str.append(context.getAlgebraicArrayCode(var.getCode()));
                    }
                } /*else if (var instanceof HMAlgebraicEquation) {
                    str.append("(").append(buildExpression(((HMAlgebraicEquation) var).getRightPart())).append(")");
                }*/
            }
            str.append(" ");
        });
        return str.toString();
    }

    private void doOperator(StringBuilder sb, EXPOperator o) {
        switch (o.getCode()) {
            case AND:
                sb.append("&&");
                break;
            case OR:
                sb.append("||");
                break;
            default:
                sb.append(o.toString());
                break;
        }
    }

    private void doFunction(StringBuilder sb, EXPFunctionOperand funct, boolean needDeepAlgCalc, boolean forOde) {
        String name = funct.getName();
        String javaName = null;
        List<String> args = new LinkedList<>();

        switch (name) {
            case "abs":
                javaName = doOneArgFunct(name, "Math.abs", funct, args, needDeepAlgCalc, forOde);
                break;
            case "sin":
                javaName = doOneArgFunct(name, "Math.sin", funct, args, needDeepAlgCalc, forOde);
                break;
            case "cos":
                javaName = doOneArgFunct(name, "Math.cos", funct, args, needDeepAlgCalc, forOde);
                break;
            case "tg":
                javaName = doOneArgFunct(name, "Math.tan", funct, args, needDeepAlgCalc, forOde);
                break;

            case "exp":
                javaName = doOneArgFunct(name, "Math.exp", funct, args, needDeepAlgCalc, forOde);
                break;

            case "sqrt":
                javaName = doOneArgFunct(name, "Math.sqrt", funct, args, needDeepAlgCalc, forOde);
                break;

            case "pow":
                javaName = doTwoArgFunct(name, "Math.pow", funct, args, needDeepAlgCalc, forOde);
                break;

            case "max":
                javaName = doTwoArgFunct(name, "Math.max", funct, args, needDeepAlgCalc, forOde);
                break;

            case "min":
                javaName = doTwoArgFunct(name, "Math.min", funct, args, needDeepAlgCalc, forOde);
                break;

            case "sign":
                javaName = doOneArgFunct(name, "Math.signum", funct, args, needDeepAlgCalc, forOde);
                break;
        }

        sb.append(" ").append(javaName).append("(");
        args.stream().forEach(e -> {
            if (!e.equals(args.get(0))) sb.append(", ");
            sb.append(e);
        });
        sb.append(") ");
    }

    private String doOneArgFunct(String name, String javaName, EXPFunctionOperand funct, List<String> args, boolean needDeepAlgCalc, boolean forOde) {
        int argSize = funct.getArgs().size();
        assertTrue(argSize == 1, name);
        args.add(buildExpression(funct.getArgs().get(0), needDeepAlgCalc, forOde));
        return javaName;
    }

    private String doTwoArgFunct(String name, String javaName, EXPFunctionOperand funct, List<String> args, boolean needDeepAlgCalc, boolean forOde) {
        int argSize = funct.getArgs().size();
        assertTrue(argSize == 2, name);
        args.add(buildExpression(funct.getArgs().get(0), needDeepAlgCalc, forOde));
        args.add(buildExpression(funct.getArgs().get(1), needDeepAlgCalc, forOde));
        return javaName;
    }

    private void assertTrue(boolean cond, String name) {
        if (!cond) {
            throw new RuntimeException("Incorrect arg count for function: " + name);
        }
    }

}
