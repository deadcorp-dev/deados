//! Row storage with OpenGL column-vector, post-multiply semantics.
pub type Matrix = [[f32; 4]; 4];
pub const ID: Matrix = [
    [1., 0., 0., 0.],
    [0., 1., 0., 0.],
    [0., 0., 1., 0.],
    [0., 0., 0., 1.],
];
pub fn transform(m: Matrix, p: [f32; 4]) -> [f32; 4] {
    m.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3] * p[3])
}
/// Inverse transpose of the linear part, for normals under nonuniform scales.
pub fn normal(m: Matrix, n: [f32; 3]) -> [f32; 3] {
    let cross = |a: [f32; 4], b: [f32; 4]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let rows = [cross(m[1], m[2]), cross(m[2], m[0]), cross(m[0], m[1])];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let det = dot(rows[0], [m[0][0], m[0][1], m[0][2]]);
    if det == 0. {
        return [0.; 3];
    }
    rows.map(|r| dot(r, n) / det)
}
pub fn mul(a: Matrix, b: Matrix) -> Matrix {
    a.map(|r| {
        core::array::from_fn(|i| r[0] * b[0][i] + r[1] * b[1][i] + r[2] * b[2][i] + r[3] * b[3][i])
    })
}
pub fn length([x, y, z]: [f32; 3]) -> f32 {
    let d = x * x + y * y + z * z;
    let len: f32;
    // SAFETY: SSE is available on both DeadOS PE targets. Register-only sqrt.
    unsafe {
        core::arch::asm!("sqrtss {0}, {1}",out(xmm_reg) len,in(xmm_reg) d,options(pure,nomem,nostack))
    }
    len
}
pub fn unit(v: [f32; 3]) -> [f32; 3] {
    let len = length(v);
    if len == 0. {
        [0.; 3]
    } else {
        v.map(|x| x / len)
    }
}
pub(super) fn sin(mut x: f32) -> f32 {
    use core::f32::consts::{FRAC_PI_2, PI, TAU};
    if x > PI {
        x -= TAU
    }
    if x < -PI {
        x += TAU
    }
    if x > FRAC_PI_2 {
        x = PI - x
    }
    if x < -FRAC_PI_2 {
        x = -PI - x
    }
    let t = x * x;
    x * (1.
        - t * (1. / 6. - t * (1. / 120. - t * (1. / 5040. - t * (1. / 362880. - t / 39916800.)))))
}
pub fn rotation(degrees: f32, axis: [f32; 3]) -> Matrix {
    let [x, y, z] = unit(axis);
    if [x, y, z] == [0.; 3] {
        return ID;
    }
    let a = (degrees - ((degrees / 360.) as i32 as f32) * 360.).to_radians();
    let (s, c) = (sin(a), sin(a + core::f32::consts::FRAC_PI_2));
    let t = 1. - c;
    [
        [x * x * t + c, x * y * t - z * s, x * z * t + y * s, 0.],
        [y * x * t + z * s, y * y * t + c, y * z * t - x * s, 0.],
        [z * x * t - y * s, z * y * t + x * s, z * z * t + c, 0.],
        ID[3],
    ]
}
pub fn frustum([l, r, b, t, n, f]: [f64; 6]) -> Option<Matrix> {
    if l == r || t == b || n == f || n <= 0. || f <= 0. {
        return None;
    }
    Some(
        [
            [2. * n / (r - l), 0., (r + l) / (r - l), 0.],
            [0., 2. * n / (t - b), (t + b) / (t - b), 0.],
            [0., 0., -(f + n) / (f - n), -2. * f * n / (f - n)],
            [0., 0., -1., 0.],
        ]
        .map(|r| r.map(|v| v as f32)),
    )
}

// Solve transpose(modelview) * eye_plane = supplied_plane.
pub fn plane(m: Matrix, mut b: [f64; 4]) -> Option<[f32; 4]> {
    let mut a: [[f64; 4]; 4] = core::array::from_fn(|r| core::array::from_fn(|c| m[c][r] as f64));
    for k in 0..4 {
        let mut pivot = k;
        for i in k + 1..4 {
            if a[i][k].abs() > a[pivot][k].abs() {
                pivot = i
            }
        }
        a.swap(k, pivot);
        b.swap(k, pivot);
        let d = a[k][k];
        if d == 0. {
            return None;
        }
        for j in k..4 {
            a[k][j] /= d
        }
        b[k] /= d;
        for i in 0..4 {
            if i == k {
                continue;
            }
            let f = a[i][k];
            for j in k..4 {
                a[i][j] -= f * a[k][j]
            }
            b[i] -= f * b[k];
        }
    }
    Some(b.map(|x| x as f32))
}
pub fn ortho([l, r, b, t, n, f]: [f64; 6]) -> Option<Matrix> {
    if l == r || b == t || n == f {
        return None;
    }
    Some(
        [
            [2. / (r - l), 0., 0., -(r + l) / (r - l)],
            [0., 2. / (t - b), 0., -(t + b) / (t - b)],
            [0., 0., -2. / (f - n), -(f + n) / (f - n)],
            [0., 0., 0., 1.],
        ]
        .map(|r| r.map(|x| x as f32)),
    )
}
