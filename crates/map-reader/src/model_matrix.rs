//! Local client matrix builder 00784ac0, compared to original emulated instructions.
//! The output row convention is native; downstream renderer parity is unvalidated.
#[derive(Debug)]
pub struct Matrix {
    pub rows: [[f32; 4]; 3],
    pub state_flags: u32,
}
fn compose(parent: [[f32; 4]; 3], basis: [[f32; 4]; 3]) -> [[f32; 4]; 3] {
    let mut result = [[0.; 4]; 3];
    for row in 0..3 {
        let order = if row == 1 { [2, 1, 0] } else { [2, 0, 1] };
        for col in 0..4 {
            let product = |i: usize| f64::from(parent[row][i]) * f64::from(basis[i][col]);
            let mut value = (product(order[0]) + product(order[1])) + product(order[2]);
            if col == 3 {
                value += f64::from(parent[row][3]);
            }
            result[row][col] = value as f32;
        }
    }
    result
}
pub fn build(
    position: [f32; 3],
    forward: [f32; 3],
    up: [f32; 3],
    scale: f32,
    oriented: bool,
) -> Result<Matrix, &'static str> {
    if !position
        .iter()
        .chain(forward.iter())
        .chain(up.iter())
        .all(|v| v.is_finite())
        || !scale.is_finite()
        || scale <= 0.
        || scale >= 10000.
    {
        return Err("Invalid finite model matrix input/scale");
    }
    let [fx, fy, fz] = forward.map(f64::from);
    let [ux, uy, uz] = up.map(f64::from);
    // x87 products/subtraction then a stored f32, before matrix-stack scaling.
    // No vector normalization: synthetic nonunit fixtures cover that behavior.
    let identity = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];
    let mut rows = if oriented {
        compose(
            identity,
            [
                [
                    (uy * fz - uz * fy) as f32,
                    (ux * fz - uz * fx) as f32,
                    (ux * fy - uy * fx) as f32,
                    position[0],
                ],
                [-forward[0], forward[1], -forward[2], position[1]],
                [-up[0], up[1], -up[2], position[2]],
            ],
        )
    } else {
        let mut result = identity;
        for row in 0..3 {
            result[row][3] = ((f64::from(identity[row][2]) * f64::from(position[2])
                + f64::from(identity[row][0]) * f64::from(position[0]))
                + f64::from(identity[row][1]) * f64::from(position[1])
                + f64::from(identity[row][3])) as f32;
        }
        result
    };
    if scale != 1. {
        rows = compose(
            rows,
            [
                [scale, 0., 0., 0.],
                [0., scale, 0., 0.],
                [0., 0., scale, 0.],
            ],
        );
    }
    if !rows.iter().flatten().all(|v| v.is_finite()) {
        return Err("Model matrix output overflow");
    }
    Ok(Matrix {
        rows,
        state_flags: u32::from(oriented) | (u32::from(scale != 1.) << 1),
    })
}
impl Matrix {
    /// Algebraic change of basis B * native * inverse(B), B(x,y,z)=(x,-z,y).
    /// This preserves the native local matrix; complete GPU conventions are pending.
    pub fn offline_rows(&self) -> [[f32; 4]; 4] {
        let n = &self.rows;
        [
            [n[0][0], -n[0][2], n[0][1], n[0][3]],
            [-n[2][0], n[2][2], -n[2][1], -n[2][3]],
            [n[1][0], -n[1][2], n[1][1], n[1][3]],
            [0., 0., 0., 1.],
        ]
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn change_of_basis_preserves_native_point_transform() {
        let m = Matrix {
            rows: [[2., 3., 5., 7.], [11., 13., 17., 19.], [23., 29., 31., 37.]],
            state_flags: 0,
        };
        let v = [1., -3., 2., 1.];
        let result = m
            .offline_rows()
            .map(|r| r.iter().zip(v).map(|(a, b)| a * b).sum::<f32>());
        assert_eq!(result, [30., -211., 107., 1.]);
    }
    #[test]
    fn rejects_nonfinite_and_scale_domain() {
        for scale in [0., -1., 10000., f32::NAN, f32::INFINITY] {
            assert!(build([0.; 3], [0., 1., 0.], [0., 0., -1.], scale, true).is_err());
        }
        assert!(build([f32::NAN, 0., 0.], [0.; 3], [0.; 3], 1., true).is_err());
        assert!(build([0.; 3], [f32::MAX; 3], [-f32::MAX, 0., f32::MAX], 1., true).is_err());
    }
}
