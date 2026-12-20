//! Newton-Raphson solver — port of `NewtonRaphson.kt`
//! (isma-solver/lib-utils), itself ported from isma-next-math-common.
//!
//! Iterates `y ← y - J(y)^{-1} F(y)` with a finite-difference Jacobian until
//! the Newton step has [`zero_safety_norm`](super::norms::zero_safety_norm)
//! (default scale `r = 1.0`) at most `accuracy`.
//!
//! # Quirk: no iteration cap
//!
//! The JVM's `NewtonRaphson` has **no** iteration cap and no divergence
//! detection — it loops until the step norm is under `accuracy` (its consumer,
//! Implicit Euler, relies on that). The iteration cap + divergence signal the
//! task doc refers to lives in Radau 5's *inline* Newton loop
//! (`Radau5Method.kt`: `MAX_NEWTON_ITERATIONS = 10`, divergence when the
//! step-norm ratio `theta >= 1.0`, step-halving retry up to
//! `MAX_RETRIES = 10`, then `IllegalStateException`); that loop operates on
//! Radau's extended stage system and is ported together with the method in
//! Task 04, not here.

use super::jacobi::JacobiMatrixSolver;
use super::matrix2d::Matrix2D;
use super::norms::zero_safety_norm;

/// Newton-Raphson solver for F(y) = 0 with a finite-difference Jacobian.
#[derive(Debug)]
pub struct NewtonRaphson {
    size: usize,
    jacobi_solver: JacobiMatrixSolver,
    jacobi_matrix: Matrix2D,
    vector_buffer1: Vec<f64>,
    vector_buffer2: Vec<f64>,
}

impl NewtonRaphson {
    /// Solver for a system of dimension [size].
    pub fn new(size: usize) -> Self {
        Self {
            size,
            jacobi_solver: JacobiMatrixSolver::new(size),
            jacobi_matrix: Matrix2D::new(size),
            vector_buffer1: vec![0.0; size],
            vector_buffer2: vec![0.0; size],
        }
    }

    /// The system dimension.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Solves F(y) = 0 from [start_value] into [out_value], iterating until
    /// the Newton step's [`zero_safety_norm`](super::norms::zero_safety_norm)
    /// is at most [accuracy].
    ///
    /// [equations] computes the residual F — note the JVM passes the *same*
    /// function to the residual evaluation and to the finite-difference
    /// Jacobian (the Jacobian perturbs F itself), so [equations] must be the
    /// system residual, not its derivative.
    ///
    /// There is no iteration cap — see the module docs.
    pub fn solve(
        &mut self,
        start_value: &[f64],
        out_value: &mut [f64],
        accuracy: f64,
        mut equations: impl FnMut(&[f64], &mut [f64]),
    ) {
        out_value.copy_from_slice(start_value);
        loop {
            equations(out_value, &mut self.vector_buffer1);
            self.jacobi_solver
                .solve(out_value, &mut self.jacobi_matrix, &mut equations);
            self.jacobi_matrix.make_lu();
            self.jacobi_matrix
                .solve_lu(&self.vector_buffer1, &mut self.vector_buffer2);
            for i in 0..self.size {
                out_value[i] -= self.vector_buffer2[i];
            }
            if zero_safety_norm(&self.vector_buffer2, out_value) <= accuracy {
                return;
            }
        }
    }
}
