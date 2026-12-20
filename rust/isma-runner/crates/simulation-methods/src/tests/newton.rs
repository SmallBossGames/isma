//! Test scenarios 4 + 5: Newton-Raphson convergence and the finite-
//! difference Jacobi solver.
//!
//! On the iteration cap: the JVM's shared `NewtonRaphson` has **no** cap and
//! no divergence signal — it loops until the Newton step's zero-safety norm
//! is under `accuracy` (see the `numerics::newton` module docs). The cap +
//! divergence detection the task doc refers to lives in Radau 5's *inline*
//! Newton loop (`Radau5Method.kt`), which operates on Radau's extended stage
//! system and ports with the method in Task 04. These tests pin the shared
//! solver's convergence; the far-start case below additionally pins that the
//! solver keeps iterating however long convergence takes.

use super::*;

/// F(y) = A·y — a linear system whose finite-difference Jacobian is A itself
/// (up to rounding).
fn linear_equations(a: &[f64]) -> impl Fn(&[f64], &mut [f64]) + Copy {
    move |y: &[f64], out: &mut [f64]| {
        for i in 0..out.len() {
            let mut sum = 0.0;
            for j in 0..y.len() {
                sum += a[i * y.len() + j] * y[j];
            }
            out[i] = sum;
        }
    }
}

#[test]
fn jacobi_linear_2x2_at_origin_is_machine_exact() {
    // At y = 0 the perturbation floor r = 1e-14 applies and the difference
    // quotient cancels the scaling: the Jacobian comes out at machine
    // precision (task doc: "solves known small systems to machine precision").
    let a = [2.0, 3.0, 4.0, 5.0];
    let mut solver = JacobiMatrixSolver::new(2);
    let mut out = Matrix2D::new(2);
    solver.solve(&[0.0, 0.0], &mut out, linear_equations(&a));
    for i in 0..2 {
        for j in 0..2 {
            let expected = a[i * 2 + j];
            assert!(
                (out.get(i, j) - expected).abs() < 1e-12,
                "J[{i}][{j}] = {} != {expected}",
                out.get(i, j)
            );
        }
    }
}

#[test]
fn jacobi_linear_2x2() {
    // At y = [1, 1] the per-component perturbation is r = 1e-7; the forward
    // difference carries ~1e-9 relative rounding on the entries.
    let a = [2.0, 3.0, 4.0, 5.0];
    let mut solver = JacobiMatrixSolver::new(2);
    let mut out = Matrix2D::new(2);
    solver.solve(&[1.0, 1.0], &mut out, linear_equations(&a));
    for i in 0..2 {
        for j in 0..2 {
            let expected = a[i * 2 + j];
            assert!(
                (out.get(i, j) - expected).abs() < 1e-6,
                "J[{i}][{j}] = {} != {expected}",
                out.get(i, j)
            );
        }
    }
}

#[test]
fn jacobi_nonlinear_2x2() {
    // F(y) = [y0² + y1, y0·y1] at y = [1, 2]: true Jacobian [[2, 1], [2, 1]].
    // Column 0 comes out as [2 + r, 2] with r = 1e-7 (exact forward-difference
    // expansion); column 1 as [1, 1].
    let f = |y: &[f64], out: &mut [f64]| {
        out[0] = y[0] * y[0] + y[1];
        out[1] = y[0] * y[1];
    };
    let mut solver = JacobiMatrixSolver::new(2);
    let mut out = Matrix2D::new(2);
    solver.solve(&[1.0, 2.0], &mut out, f);
    let expected = [[2.0, 1.0], [2.0, 1.0]];
    for i in 0..2 {
        for j in 0..2 {
            assert!(
                (out.get(i, j) - expected[i][j]).abs() < 1e-6,
                "J[{i}][{j}] = {} != {}",
                out.get(i, j),
                expected[i][j]
            );
        }
    }
}

#[test]
fn jacobi_3x3_at_origin_is_machine_exact() {
    let a = [1.0, 2.0, 3.0, 0.0, 1.0, 4.0, 5.0, 6.0, 0.0];
    let mut solver = JacobiMatrixSolver::new(3);
    let mut out = Matrix2D::new(3);
    solver.solve(&[0.0; 3], &mut out, linear_equations(&a));
    for i in 0..3 {
        for j in 0..3 {
            let expected = a[i * 3 + j];
            assert!(
                (out.get(i, j) - expected).abs() < 1e-12,
                "J[{i}][{j}] = {} != {expected}",
                out.get(i, j)
            );
        }
    }
}

#[test]
fn jacobi_solve_t_threads_t_through() {
    // The (t, y) overload: F(t, y) = t·y has Jacobian t·I; t must reach the
    // equations (the JVM threads it through identically).
    let mut solver = JacobiMatrixSolver::new(2);
    let mut out = Matrix2D::new(2);
    solver.solve_t(3.0, &[1.0, 1.0], &mut out, |t, y, out| {
        out[0] = t * y[0];
        out[1] = t * y[1];
    });
    for i in 0..2 {
        for j in 0..2 {
            let expected = if i == j { 3.0 } else { 0.0 };
            assert!(
                (out.get(i, j) - expected).abs() < 1e-6,
                "J[{i}][{j}] = {} != {expected}",
                out.get(i, j)
            );
        }
    }
}

#[test]
fn newton_converges_1d() {
    // F(y) = y² − 4: root y = 2. Quadratic convergence to machine precision.
    let mut solver = NewtonRaphson::new(1);
    let mut out = [0.0; 1];
    solver.solve(&[1.0], &mut out, 1e-12, |y, out| {
        out[0] = y[0] * y[0] - 4.0;
    });
    assert!((out[0] - 2.0).abs() < 1e-10, "y = {}", out[0]);
}

#[test]
fn newton_converges_2d_decoupled() {
    // F(y) = [y0² − 1, y1² − 4]: root [1, 2]; the 2×2 LU path with a
    // diagonal Jacobian.
    let mut solver = NewtonRaphson::new(2);
    let mut out = [0.0; 2];
    solver.solve(&[1.5, 3.0], &mut out, 1e-12, |y, out| {
        out[0] = y[0] * y[0] - 1.0;
        out[1] = y[1] * y[1] - 4.0;
    });
    assert!((out[0] - 1.0).abs() < 1e-10, "y0 = {}", out[0]);
    assert!((out[1] - 2.0).abs() < 1e-10, "y1 = {}", out[1]);
}

#[test]
fn newton_converges_2d_coupled() {
    // F(y) = [y0² − 4, y0 + y1 − 3]: root [2, 1]; the coupled 2×2 path with
    // a non-trivial Jacobian [[2y0, 0], [1, 1]].
    let mut solver = NewtonRaphson::new(2);
    let mut out = [0.0; 2];
    solver.solve(&[1.0, 2.0], &mut out, 1e-12, |y, out| {
        out[0] = y[0] * y[0] - 4.0;
        out[1] = y[0] + y[1] - 3.0;
    });
    assert!((out[0] - 2.0).abs() < 1e-9, "y0 = {}", out[0]);
    assert!((out[1] - 1.0).abs() < 1e-9, "y1 = {}", out[1]);
}

#[test]
fn newton_converges_3d() {
    // F(y) = [y0² − 4, y1² − 9, y2² − 16]: root [2, 3, 4]; the 3×3 LU path.
    let mut solver = NewtonRaphson::new(3);
    let mut out = [0.0; 3];
    solver.solve(&[1.0, 1.0, 1.0], &mut out, 1e-12, |y, out| {
        out[0] = y[0] * y[0] - 4.0;
        out[1] = y[1] * y[1] - 9.0;
        out[2] = y[2] * y[2] - 16.0;
    });
    for (i, expected) in [2.0, 3.0, 4.0].into_iter().enumerate() {
        assert!(
            (out[i] - expected).abs() < 1e-10,
            "y{i} = {} != {expected}",
            out[i]
        );
    }
}

#[test]
fn newton_converges_through_a_pivoted_solve() {
    // F(y) = [y1 − 2, y0² − 4]: the Jacobian [[0, 1], [2y0, 0]] has a zero
    // (0, 0) entry — every solve needs the partial pivot. Root [2, 2].
    let mut solver = NewtonRaphson::new(2);
    let mut out = [0.0; 2];
    solver.solve(&[1.0, 3.0], &mut out, 1e-12, |y, out| {
        out[0] = y[1] - 2.0;
        out[1] = y[0] * y[0] - 4.0;
    });
    assert!((out[0] - 2.0).abs() < 1e-10, "y0 = {}", out[0]);
    assert!((out[1] - 2.0).abs() < 1e-10, "y1 = {}", out[1]);
}

#[test]
fn newton_iterates_until_converged_from_a_far_start() {
    // No iteration cap (the JVM has none): from y0 = 1000 the Newton map for
    // y² − 4 needs ~15 halvings plus the quadratic tail — the solver keeps
    // going until the step norm is under `accuracy`, however long that takes.
    let mut solver = NewtonRaphson::new(1);
    let mut out = [0.0; 1];
    solver.solve(&[1000.0], &mut out, 1e-12, |y, out| {
        out[0] = y[0] * y[0] - 4.0;
    });
    assert!((out[0] - 2.0).abs() < 1e-10, "y = {}", out[0]);
}
