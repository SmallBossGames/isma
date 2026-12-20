//! Test scenario: Matrix2D — partial-pivoted LU, solve, inverse, multiply,
//! Kronecker product (port of `Matrix2D.kt`).

use super::*;

#[test]
fn construction_and_accessors() {
    let mut m = Matrix2D::new(2);
    assert_eq!(m.size(), 2);
    assert_eq!(m.get(0, 0), 0.0);
    assert_eq!(m.get(1, 0), 0.0);
    m.set(1, 0, 3.5);
    assert_eq!(m.get(1, 0), 3.5); // x = row, y = column
    assert_eq!(m.get(0, 0), 0.0);

    let unit = Matrix2D::create_unit_matrix(3);
    for i in 0..3 {
        for j in 0..3 {
            assert_eq!(unit.get(i, j), f64::from(i == j));
        }
    }
}

#[test]
fn multiply_matches_manual_dot_products() {
    // Column-major get(i, j): [[1, 2], [3, 4]] · [5, 6] = [17, 39].
    let mut m = Matrix2D::new(2);
    m.set(0, 0, 1.0);
    m.set(0, 1, 2.0);
    m.set(1, 0, 3.0);
    m.set(1, 1, 4.0);
    let mut out = [0.0; 2];
    m.multiply(&[5.0, 6.0], &mut out);
    assert_eq!(out, [17.0, 39.0]);

    // 3×3: I + reversal matrix (anti-diagonal ones).
    let mut m3 = Matrix2D::new(3);
    for i in 0..3 {
        for j in 0..3 {
            m3.set(i, j, f64::from(i == j) + f64::from(i + j == 2));
        }
    }
    let mut out3 = [0.0; 3];
    m3.multiply(&[1.0, 2.0, 3.0], &mut out3);
    // (I + R) · [1, 2, 3] = [1, 2, 3] + [3, 2, 1] = [4, 4, 4].
    assert_eq!(out3, [4.0, 4.0, 4.0]);
}

#[test]
#[should_panic(expected = "dimension mismatch")]
fn multiply_rejects_dimension_mismatch() {
    let m = Matrix2D::new(2);
    let mut out = [0.0; 3];
    m.multiply(&[1.0, 2.0], &mut out);
}

#[test]
fn make_lu_stores_the_factors() {
    // [[2, 1], [1, 3]]: no pivot; multiplier 1/2 = 0.5, U[1][1] = 3 − 0.5·1.
    let mut m = Matrix2D::new(2);
    m.set(0, 0, 2.0);
    m.set(0, 1, 1.0);
    m.set(1, 0, 1.0);
    m.set(1, 1, 3.0);
    m.make_lu();
    assert_eq!(m.get(0, 0), 2.0);
    assert_eq!(m.get(0, 1), 1.0);
    assert_eq!(m.get(1, 0), 0.5);
    assert_eq!(m.get(1, 1), 2.5);

    // [[0, 2], [1, 0]]: pivot swaps rows 0 and 1 first.
    let mut p = Matrix2D::new(2);
    p.set(0, 0, 0.0);
    p.set(0, 1, 2.0);
    p.set(1, 0, 1.0);
    p.set(1, 1, 0.0);
    p.make_lu();
    assert_eq!(p.get(0, 0), 1.0);
    assert_eq!(p.get(0, 1), 0.0);
    assert_eq!(p.get(1, 0), 0.0);
    assert_eq!(p.get(1, 1), 2.0);
}

#[test]
fn solve_lu_2x2_with_pivoting() {
    // [[0, 2], [1, 0]] · x = [2, 3] → x = [3, 1]: exercises the recorded row
    // permutation (the (0, 0) entry is zero — partial pivoting must swap).
    let mut m = Matrix2D::new(2);
    m.set(0, 0, 0.0);
    m.set(0, 1, 2.0);
    m.set(1, 0, 1.0);
    m.set(1, 1, 0.0);
    m.make_lu();
    let mut x = [0.0; 2];
    m.solve_lu(&[2.0, 3.0], &mut x);
    assert!((x[0] - 3.0).abs() < 1e-12, "x0 = {}", x[0]);
    assert!((x[1] - 1.0).abs() < 1e-12, "x1 = {}", x[1]);
    // Verify against the original matrix.
    let mut check = [0.0; 2];
    let original = {
        let mut o = Matrix2D::new(2);
        o.set(0, 0, 0.0);
        o.set(0, 1, 2.0);
        o.set(1, 0, 1.0);
        o.set(1, 1, 0.0);
        o
    };
    original.multiply(&x, &mut check);
    assert!((check[0] - 2.0).abs() < 1e-12 && (check[1] - 3.0).abs() < 1e-12);
}

#[test]
fn solve_lu_3x3() {
    // A = [[2, 1, 1], [1, 3, 2], [1, 0, 3]], x_true = [1, 2, 3] → b = [7, 13, 10].
    let mut m = Matrix2D::new(3);
    let a = [[2.0, 1.0, 1.0], [1.0, 3.0, 2.0], [1.0, 0.0, 3.0]];
    for i in 0..3 {
        for j in 0..3 {
            m.set(i, j, a[i][j]);
        }
    }
    m.make_lu();
    let mut x = [0.0; 3];
    m.solve_lu(&[7.0, 13.0, 10.0], &mut x);
    for (i, expected) in [1.0, 2.0, 3.0].into_iter().enumerate() {
        assert!((x[i] - expected).abs() < 1e-12, "x{i} = {}", x[i]);
    }
}

#[test]
#[should_panic(expected = "dimension mismatch")]
fn solve_lu_rejects_dimension_mismatch() {
    let m = Matrix2D::new(2);
    let mut x = [0.0; 3];
    m.solve_lu(&[1.0, 2.0], &mut x);
}

#[test]
fn inverse_lu_2x2_with_pivoting() {
    // Inverse of [[0, 2], [1, 0]] is [[0, 1], [0.5, 0]] — the aliased
    // per-column in-place solve path with a non-trivial permutation.
    let mut m = Matrix2D::new(2);
    m.set(0, 0, 0.0);
    m.set(0, 1, 2.0);
    m.set(1, 0, 1.0);
    m.set(1, 1, 0.0);
    m.make_lu();
    let mut inv = Matrix2D::new(2);
    m.inverse_lu(&mut inv);
    let expected = [[0.0, 1.0], [0.5, 0.0]];
    for i in 0..2 {
        for j in 0..2 {
            assert!(
                (inv.get(i, j) - expected[i][j]).abs() < 1e-12,
                "inv[{i}][{j}] = {} != {}",
                inv.get(i, j),
                expected[i][j]
            );
        }
    }
}

#[test]
fn inverse_lu_3x3() {
    // A = [[2, 1, 1], [1, 3, 2], [1, 0, 3]]: det = 14,
    // A⁻¹ = adj(A)/14 = [[9, −3, −1], [−1, 5, −3], [−3, 1, 5]] / 14.
    let mut m = Matrix2D::new(3);
    let a = [[2.0, 1.0, 1.0], [1.0, 3.0, 2.0], [1.0, 0.0, 3.0]];
    for i in 0..3 {
        for j in 0..3 {
            m.set(i, j, a[i][j]);
        }
    }
    m.make_lu();
    let mut inv = Matrix2D::new(3);
    m.inverse_lu(&mut inv);
    let adj = [[9.0, -3.0, -1.0], [-1.0, 5.0, -3.0], [-3.0, 1.0, 5.0]];
    for i in 0..3 {
        for j in 0..3 {
            let expected = adj[i][j] / 14.0;
            assert!(
                (inv.get(i, j) - expected).abs() < 1e-12,
                "inv[{i}][{j}] = {} != {expected}",
                inv.get(i, j)
            );
        }
    }
}

#[test]
fn kronecker_forms_block_structure() {
    // A ⊗ I₂ with A = [[1, 2], [0, 1]] is the block-scalar matrix
    // [[1·I, 2·I], [0·I, 1·I]].
    let mut a = Matrix2D::new(2);
    a.set(0, 0, 1.0);
    a.set(0, 1, 2.0);
    a.set(1, 0, 0.0);
    a.set(1, 1, 1.0);
    let identity = Matrix2D::create_unit_matrix(2);
    let mut out = Matrix2D::new(4);
    a.kronecker_multiply(&identity, &mut out);
    let expected = [
        [1.0, 0.0, 2.0, 0.0],
        [0.0, 1.0, 0.0, 2.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    for i in 0..4 {
        for j in 0..4 {
            assert_eq!(out.get(i, j), expected[i][j], "out[{i}][{j}]");
        }
    }
}
