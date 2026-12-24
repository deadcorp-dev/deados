//! D3D11.3 sections 7.18.7 and 7.18.12. Face numbers are the array
//! slices +X, -X, +Y, -Y, +Z, -Z, in that order.
use super::{TextureKind, Vector};

fn face([x, y, z]: [f32; 3]) -> usize {
    let axis = if z.abs() >= y.abs().max(x.abs()) {
        2
    } else if y.abs() >= x.abs() {
        1
    } else {
        0
    };
    2 * axis + usize::from([x, y, z][axis] < 0.)
}

// Orient both directions and their derivatives in the selected face's
// coordinate system. The third result is the signed distance along its normal.
fn orient(face: usize, [x, y, z]: [f32; 3]) -> [f32; 3] {
    match face {
        0 => [-z, -y, x],
        1 => [z, -y, -x],
        2 => [x, z, y],
        3 => [x, -z, -y],
        4 => [x, -y, z],
        _ => [-x, -y, -z],
    }
}

pub struct Location {
    pub uv: [f32; 2],
    pub slice: f32,
    pub face: usize,
    projection: Option<[f32; 3]>,
    kind: TextureKind,
}

impl Location {
    pub fn new(kind: TextureKind, read: impl Fn(usize) -> f32) -> Self {
        let x = read(0);
        // A 1D image occupies one row in the common filter. Its center
        // leaves no weight on the border, even with linear filtering.
        let y = if kind.is_line() { 0.5 } else { read(1) };
        if !kind.is_cube() {
            return Self {
                uv: [x, y],
                slice: match kind {
                    TextureKind::LineArray => read(1),
                    TextureKind::Array | TextureKind::Volume => read(2),
                    _ => 0.,
                },
                face: 0,
                projection: None,
                kind,
            };
        }
        let direction = [x, y, read(2)];
        let side = face(direction);
        let [u, v, major] = orient(side, direction);
        let (s, t) = (u / major, v / major);
        Self {
            uv: [0.5 * s + 0.5, 0.5 * t + 0.5],
            slice: if kind == TextureKind::CubeArray {
                read(3)
            } else {
                0.
            },
            face: side,
            projection: Some([s, t, major]),
            kind,
        }
    }

    pub fn gradient(&self, read: impl Fn(usize) -> f32) -> [f32; 3] {
        if self.kind.is_line() {
            return [read(0), 0., 0.];
        }
        let (x, y) = (read(0), read(1));
        let Some([s, t, major]) = self.projection else {
            return [
                x,
                y,
                if self.kind == TextureKind::Volume {
                    read(2)
                } else {
                    0.
                },
            ];
        };
        // Differentiate the quotient on this face even when another lane
        // of the quad selects a different face.
        let [du, dv, dm] = orient(self.face, [x, y, read(2)]);
        [0.5 * (du - s * dm) / major, 0.5 * (dv - t * dm) / major, 0.]
    }
}

// Cross one edge. Doubled texel centers run from -(n-1) to n-1.
// The outside coordinate has magnitude n+1 and selects the neighbor.
// Rotating the remaining axes preserves the exact integer texel index.
fn adjacent(side: usize, n: i32, x: i32, y: i32) -> (usize, usize) {
    let u = (2 * x + 1 - n) as f32;
    let v = (2 * y + 1 - n) as f32;
    let m = (n - 1) as f32;
    let direction = match side {
        0 => [m, -v, -u],
        1 => [-m, -v, u],
        2 => [u, m, v],
        3 => [u, -m, -v],
        4 => [u, -v, m],
        _ => [-u, -v, -m],
    };
    let next = face(direction);
    let [s, t, _] = orient(next, direction);
    let index = (s + m) as i32 / 2 + (t + m) as i32 / 2 * n;
    (next, index as usize)
}

pub fn filter(
    slice: usize,
    size: u32,
    uv: [f32; 2],
    linear: bool,
    read: impl Fn(usize, usize) -> Vector,
) -> Vector {
    // The view may start at any resource face. Rotate relative to the
    // selected group of six within the view, even on a seam.
    let side = slice % 6;
    let base = slice - side;
    let read = |face, at| read(base + face, at);
    let n = size as i32;
    if !uv.iter().all(|v| (0.0..=1.0).contains(v)) {
        return [0.; 4];
    }
    let [u, v] = uv.map(|c| c * size as f32);
    if !linear {
        return read(
            side,
            ((v as i32).min(n - 1) * n + (u as i32).min(n - 1)) as usize,
        );
    }
    let axis = |c: f32| {
        let p = c - 0.5;
        let base = p as i32 - i32::from(p < 0.);
        (base, ((p - base as f32) * 256.) as u32 as f32 / 256.)
    };
    let (x, fx) = axis(u);
    let (y, fy) = axis(v);
    let edge = |x, y| {
        let (face, at) = adjacent(side, n, x, y);
        read(face, at)
    };
    let tap = |x: i32, y: i32| {
        let (a, b) = (x.clamp(0, n - 1), y.clamp(0, n - 1));
        if x == a && y == b {
            read(side, (y * n + x) as usize)
        } else if x == a || y == b {
            edge(x, y)
        } else {
            // There are only three faces at a corner. Supply their mean
            // for the fourth tap, after any per-texel depth comparison.
            let center = read(side, (b * n + a) as usize);
            let left = edge(x, b);
            let top = edge(a, y);
            core::array::from_fn(|i| (center[i] + left[i] + top[i]) / 3.)
        }
    };
    let mix = |a: Vector, b: Vector, f: f32| core::array::from_fn(|i| a[i] + (b[i] - a[i]) * f);
    mix(
        mix(tap(x, y), tap(x + 1, y), fx),
        mix(tap(x, y + 1), tap(x + 1, y + 1), fx),
        fy,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_edges_share_texels_in_both_directions() {
        // Left, right, top, bottom of each face in SDK slice order.
        let neighbors = [
            [4, 5, 2, 3],
            [5, 4, 2, 3],
            [1, 0, 5, 4],
            [1, 0, 4, 5],
            [1, 0, 2, 3],
            [0, 1, 2, 3],
        ];
        for n in [1, 2, 5, 16, 8192] {
            for (side, sides) in neighbors.iter().enumerate() {
                for i in 0..n {
                    let outside = [(-1, i), (n, i), (i, -1), (i, n)];
                    for (&other, (x, y)) in sides.iter().zip(outside) {
                        let (next, at) = adjacent(side, n, x, y);
                        assert_eq!(next, other);
                        let (u, v) = (at as i32 % n, at as i32 / n);
                        let back = neighbors[next].iter().position(|&s| s == side).unwrap();
                        let (dx, dy) = [(-1, 0), (1, 0), (0, -1), (0, 1)][back];
                        let (x2, y2) = (u + dx, v + dy);
                        assert!(!(0..n).contains(&x2) || !(0..n).contains(&y2));
                        let inside = y.clamp(0, n - 1) * n + x.clamp(0, n - 1);
                        assert_eq!(adjacent(next, n, x2, y2), (side, inside as usize));
                    }
                }
            }
        }
    }

    #[test]
    fn corners_average_three_faces_even_at_the_last_mip() {
        for x in [-1., 1.] {
            for y in [-1., 1.] {
                for z in [-1., 1.] {
                    let p = Location::new(TextureKind::Cube, |i| [x, y, z][i]);
                    assert_eq!(p.face, if z > 0. { 4 } else { 5 });
                    for size in [1, 3, 8] {
                        let v = filter(p.face, size, p.uv, true, |side, at| {
                            assert!(at < (size * size) as usize);
                            let mut rgb = [0.; 4];
                            rgb[side / 2] = if side % 2 == 0 { 3. } else { -3. };
                            rgb
                        });
                        assert_eq!(v, [x, y, z, 0.]);
                    }
                }
            }
        }
    }

    #[test]
    fn projected_derivatives_remove_radial_motion() {
        for side in 0..6 {
            let mut d = [1., -2., 3.];
            d[side / 2] = if side % 2 == 0 { 4. } else { -4. };
            let p = Location::new(TextureKind::Cube, |i| d[i]);
            assert_eq!(p.face, side);
            assert_eq!(p.gradient(|i| d[i] * 2.), [0.; 3]);
        }
        let p = Location::new(TextureKind::Cube, |i| [1., -1., 0.][i]);
        assert_eq!((p.face, p.uv), (3, [1., 0.5]));
        assert_eq!(filter(3, 4, p.uv, false, |_, at| [at as f32; 4]), [11.; 4]);
        let zero = Location::new(TextureKind::Cube, |_| 0.);
        assert_eq!(filter(4, 4, zero.uv, true, |_, _| panic!()), [0.; 4]);
    }
}
