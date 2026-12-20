//! Finite-difference Jacobian — port of `JacobiMatrixSolver.kt`
//! (isma-solver/lib-utils), itself ported from isma-next-math-common.
//!
//! Forward differences with per-component perturbation
//! `r = max(1e-14, 1e-7 * |y[i]|)`: column `i` of the Jacobian is
//! `(F(y + r e_i) - F(y)) / r`.

use crate::jvm_math;

use super::matrix2d::Matrix2D;

/// Finite-difference Jacobian of a system function F(y).
///
/// Owns the two perturbation buffers the JVM solver allocates once per
/// instance; method libraries (Task 04) hold one per simulation run.
#[derive(Debug)]
pub struct JacobiMatrixSolver {
    size: usize,
    vector_buffer1: Vec<f64>,
    vector_buffer2: Vec<f64>,
}

impl JacobiMatrixSolver {
    /// Solver for a system of dimension [size].
    pub fn new(size: usize) -> Self {
        Self {
            size,
            vector_buffer1: vec![0.0; size],
            vector_buffer2: vec![0.0; size],
        }
    }

    /// The system dimension.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Computes the Jacobian of F(y) at [y] into [out] — the JVM's first
    /// `solve` overload. [equations] computes F; it is called once at [y]
    /// and once per perturbed component.
    pub fn solve(
        &mut self,
        y: &[f64],
        out: &mut Matrix2D,
        mut equations: impl FnMut(&[f64], &mut [f64]),
    ) {
        equations(y, &mut self.vector_buffer1);
        self.vector_buffer2.copy_from_slice(y);
        for i in 0..self.size {
            let r = jvm_math::max(1e-14, 1e-7 * y[i].abs());
            let jacobi_column = out.column_mut(i);
            self.vector_buffer2[i] += r;
            equations(&self.vector_buffer2, &mut *jacobi_column);
            for j in 0..self.size {
                jacobi_column[j] = (jacobi_column[j] - self.vector_buffer1[j]) / r;
            }
            self.vector_buffer2[i] = y[i];
        }
    }

    /// Computes the Jacobian of F(t, y) at (t, y) into [out] — the JVM's
    /// second `solve` overload. Note: the Rust [`SimulationModel`] contract
    /// is time-independent (the JVM's `HsmSimulationModel` ignores `t` in
    /// `calculateRhs` too), so [t] is only threaded through to [equations],
    /// exactly like the JVM.
    ///
    /// [`SimulationModel`]: simulation_api::SimulationModel
    pub fn solve_t(
        &mut self,
        t: f64,
        y: &[f64],
        out: &mut Matrix2D,
        mut equations: impl FnMut(f64, &[f64], &mut [f64]),
    ) {
        equations(t, y, &mut self.vector_buffer1);
        self.vector_buffer2.copy_from_slice(y);
        for i in 0..self.size {
            let r = jvm_math::max(1e-14, 1e-7 * y[i].abs());
            let jacobi_column = out.column_mut(i);
            self.vector_buffer2[i] += r;
            equations(t, &self.vector_buffer2, &mut *jacobi_column);
            for j in 0..self.size {
                jacobi_column[j] = (jacobi_column[j] - self.vector_buffer1[j]) / r;
            }
            self.vector_buffer2[i] = y[i];
        }
    }
}
