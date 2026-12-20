//! Square matrix with partial-pivoted LU decomposition — port of
//! `Matrix2D.kt` (isma-solver/lib-utils), itself ported from
//! isma-next-math-common.
//!
//! Column-major storage as in the JVM: `columns[j][i]` is the element (i, j)
//! (row i, column j); the accessors keep the JVM's `get(x, y)` /
//! `set(x, y, value)` shape with `x` = row, `y` = column.

/// A square matrix with partial-pivoted LU decomposition.
#[derive(Debug, Clone)]
pub struct Matrix2D {
    size: usize,
    /// Column-major storage: `columns[j][i]` is the element (i, j).
    columns: Vec<Vec<f64>>,
    /// Row permutation recorded by [`Matrix2D::make_lu`] (the JVM's
    /// `transpositionVector`).
    transposition_vector: Vec<usize>,
}

impl Matrix2D {
    /// Zero matrix of the given size.
    pub fn new(size: usize) -> Self {
        Self {
            size,
            columns: vec![vec![0.0; size]; size],
            transposition_vector: (0..size).collect(),
        }
    }

    /// Identity matrix — the JVM's `createUnitMatrix2D`.
    pub fn create_unit_matrix(size: usize) -> Self {
        let mut matrix = Self::new(size);
        for i in 0..size {
            matrix.set(i, i, 1.0);
        }
        matrix
    }

    /// The matrix dimension.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Element (row `row`, column `col`) — the JVM's `get(x, y)` with
    /// `x` = row.
    pub fn get(&self, row: usize, col: usize) -> f64 {
        self.columns[col][row]
    }

    /// Sets the element (row `row`, column `col`) — the JVM's
    /// `set(x, y, value)`.
    pub fn set(&mut self, row: usize, col: usize, value: f64) {
        self.columns[col][row] = value;
    }

    /// Column `col` as a slice. The JVM exposes `columns` directly and the
    /// Jacobi solver writes into columns through it.
    pub fn column(&self, col: usize) -> &[f64] {
        &self.columns[col]
    }

    /// Mutable column `col`.
    pub fn column_mut(&mut self, col: usize) -> &mut [f64] {
        &mut self.columns[col]
    }

    /// `out_vector = self * vector` — the JVM's `multiply`.
    ///
    /// # Panics
    ///
    /// If the dimensions mismatch (the JVM throws `IllegalArgumentException`).
    pub fn multiply(&self, vector: &[f64], out_vector: &mut [f64]) {
        assert!(
            out_vector.len() == vector.len() && vector.len() == self.size,
            "Matrix2D::multiply: dimension mismatch"
        );
        for (i, out) in out_vector.iter_mut().enumerate() {
            let mut sum = 0.0;
            for (j, v) in vector.iter().enumerate() {
                sum += v * self.get(i, j);
            }
            *out = sum;
        }
    }

    /// Kronecker (block) product `out = self ⊗ matrix` — the JVM's
    /// `kroneckerMultiply`. [out] must be pre-sized to
    /// `self.size() * matrix.size()`; as in the JVM there is no dimension
    /// check.
    pub fn kronecker_multiply(&self, matrix: &Matrix2D, out: &mut Matrix2D) {
        for i in 0..self.size {
            for j in 0..self.size {
                for k in 0..matrix.size {
                    for l in 0..matrix.size {
                        out.set(
                            matrix.size * i + k,
                            matrix.size * j + l,
                            self.get(i, j) * matrix.get(k, l),
                        );
                    }
                }
            }
        }
    }

    /// Decomposes in place with partial pivoting, recording the row
    /// permutation for [`Matrix2D::solve_lu`]. As in the JVM there is no
    /// zero-pivot guard (a singular pivot yields infinities/NaNs, same as
    /// the JVM).
    pub fn make_lu(&mut self) {
        for i in 0..self.size {
            self.transposition_vector[i] = i;
        }

        for p in 0..self.size {
            let mut max_index = p;
            for i in (p + 1)..self.size {
                if self.get(i, p).abs() > self.get(max_index, p).abs() {
                    max_index = i;
                }
            }

            if p != max_index {
                self.transposition_vector.swap(p, max_index);
                for i in 0..self.size {
                    let temp = self.get(p, i);
                    self.set(p, i, self.get(max_index, i));
                    self.set(max_index, i, temp);
                }
            }

            for r in (p + 1)..self.size {
                let m = self.get(r, p) / self.get(p, p);
                self.set(r, p, m);
                for c in (p + 1)..self.size {
                    let value = self.get(r, c) - m * self.get(p, c);
                    self.set(r, c, value);
                }
            }
        }
    }

    /// Solves `self * x = right_part` from the [`Matrix2D::make_lu`] factors
    /// into [out_result_vector] — the JVM's `solveLU`.
    ///
    /// Deviation: the JVM routes the permuted right-hand side through a fresh
    /// `temp` array before writing [out_result_vector]; since `right_part` is
    /// only read during the permutation, writing [out_result_vector] directly
    /// is equivalent and avoids a per-call allocation. (The one aliased JVM
    /// call site — `inverseLU`'s in-place column solve — is handled by
    /// [`Matrix2D::inverse_lu`], which reproduces the permutation explicitly.)
    ///
    /// # Panics
    ///
    /// If the dimensions mismatch (the JVM throws `IllegalArgumentException`).
    pub fn solve_lu(&self, right_part: &[f64], out_result_vector: &mut [f64]) {
        assert!(
            right_part.len() == self.size && out_result_vector.len() == self.size,
            "Matrix2D::solve_lu: dimension mismatch"
        );
        for i in 0..self.size {
            out_result_vector[i] = right_part[self.transposition_vector[i]];
        }
        self.substitute(out_result_vector);
    }

    /// Computes the inverse of the [`Matrix2D::make_lu`]-factored matrix into
    /// [out_inverse_matrix] — the JVM's `inverseLU`.
    ///
    /// Deviation: the JVM solves each column in place (`solveLU(col, col)`,
    /// right-hand side aliased with the result). Here the permutation step is
    /// applied explicitly: the identity column `e_c` permutes to the vector
    /// with `1` at the unique index `i` with `perm[i] == c`, so the in-place
    /// solve is reproduced without a temporary array.
    ///
    /// # Panics
    ///
    /// If the dimensions mismatch (the JVM throws `IllegalArgumentException`).
    pub fn inverse_lu(&self, out_inverse_matrix: &mut Matrix2D) {
        assert!(
            out_inverse_matrix.size == self.size,
            "Matrix2D::inverse_lu: dimension mismatch"
        );

        for i in 0..self.size {
            for j in 0..self.size {
                out_inverse_matrix.set(i, j, if i == j { 1.0 } else { 0.0 });
            }
        }

        for col_index in 0..self.size {
            let column = out_inverse_matrix.column_mut(col_index);
            // Permutation of the identity column e_c (the JVM's `temp` copy
            // inside solveLU): x[i] = e_c[perm[i]] = [perm[i] == c].
            for i in 0..self.size {
                column[i] = if self.transposition_vector[i] == col_index {
                    1.0
                } else {
                    0.0
                };
            }
            self.substitute(column);
        }
    }

    /// Forward (unit-lower-triangular factor) and back substitution on the
    /// [`Matrix2D::make_lu`] factors — the elimination half of the JVM's
    /// `solveLU`, shared with [`Matrix2D::inverse_lu`].
    fn substitute(&self, out_result_vector: &mut [f64]) {
        for i in 0..self.size {
            for j in (i + 1)..self.size {
                out_result_vector[j] -= out_result_vector[i] * self.get(j, i);
            }
        }

        for i in (0..self.size).rev() {
            out_result_vector[i] /= self.get(i, i);
            for j in (0..i).rev() {
                out_result_vector[j] -= out_result_vector[i] * self.get(j, i);
            }
        }
    }
}
