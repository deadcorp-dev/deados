//! Extrude the two arms from branding/chevron.svg. Both APIs receive the
//! same orthographic projection and depth, including the bevels at each rim.
pub const TRIANGLES: usize = 44;
pub const BACKGROUND: [u8; 3] = [18, 30, 48];
#[derive(Clone, Copy, Default)]
pub struct Vertex {
    pub x: f32,
    pub y: f32,
    pub depth: f32,
    pub rgb: [u8; 3],
}

pub type Mesh = [Vertex; TRIANGLES * 3];

// Each pair of triangles emitted by quad() shares two vertices.
pub const INDICES: [u16; TRIANGLES * 3] = {
    let mut result = [0; TRIANGLES * 3];
    let mut i = 0;
    while i < result.len() {
        result[i] = ((i / 6) * 4 + [0, 1, 2, 0, 2, 3][i % 6]) as u16;
        i += 1;
    }
    result
};

pub fn indexed<T: Copy>(vertices: &[T; TRIANGLES * 3]) -> [T; TRIANGLES * 2] {
    core::array::from_fn(|i| vertices[(i / 4) * 6 + [0, 1, 2, 5][i % 4]])
}

// Use a square viewport with a half-width divisible by 32. Defining the
// mesh in 1/8192 units then gives both APIs exact 1/256-pixel positions,
// which the Gen6 coverage path requires. The offset is from bottom left.
pub fn viewport([w, h]: [i32; 2]) -> [i32; 3] {
    let side = w.min(h) / 64 * 64;
    [(w - side) / 2, (h - side) / 2, side]
}

fn grid(n: f32) -> f32 {
    (n * 8192.) as i32 as f32 / 8192.
}

// Fold a turn into [-pi/2, pi/2] before the seventh-order sine expansion.
// The freestanding application has no host math library.
fn sine(phase: f32) -> f32 {
    let t = if phase > 0.75 {
        phase - 1.0
    } else if phase > 0.25 {
        0.5 - phase
    } else {
        phase
    };
    let x = t * core::f32::consts::TAU;
    let x2 = x * x;
    x * (1.0 - x2 * (1.0 / 6.0 - x2 * (1.0 / 120.0 - x2 / 5040.0)))
}

pub fn mesh(phase: f32) -> Mesh {
    let (s, c) = (sine(phase), sine(phase + 0.25));
    let outer = [
        [0., 0.],
        [14., 0.],
        [29., 21.],
        [14., 42.],
        [0., 42.],
        [15., 21.],
    ];
    let inset = [
        [2., 1.],
        [13.5, 1.],
        [27.8, 21.],
        [13.5, 41.],
        [2., 41.],
        [16.2, 21.],
    ];
    let rotate = |[x, y]: [f32; 2], z: f32| {
        let x = x - 14.5;
        let y = 21. - y;
        let toward = c * z - s * x;
        Vertex {
            x: grid((c * x + s * z) / 26.),
            y: grid((0.975 * y - 0.222 * toward) / 26.),
            depth: 0.5 - (0.222 * y + 0.975 * toward) / 52.,
            rgb: [0; 3],
        }
    };
    let mut mesh = [Vertex::default(); TRIANGLES * 3];
    let mut output = mesh.chunks_exact_mut(3);
    let mut quad = |points: [Vertex; 4], brightness: f32| {
        for indices in [[0, 1, 2], [0, 2, 3]] {
            let face = indices.map(|i| {
                let mut v = points[i];
                let level = brightness * (1.0 + 0.18 * v.y);
                v.rgb = [202., 42., 53.].map(|n| (n * level) as u8);
                v
            });
            output.next().unwrap().copy_from_slice(&face);
        }
    };
    // X and Y components of the six outward edge normals.
    let normals = [
        [0., 1.],
        [0.814, 0.581],
        [0.814, -0.581],
        [0., -1.],
        [-0.814, 0.581],
        [-0.814, -0.581],
    ];
    let light = |i: usize| {
        let [nx, ny] = normals[i];
        nx * (-0.42 * c - 0.68 * s) + 0.55 * ny
    };
    let edge = |sign: f32| outer.map(|p| rotate(p, sign * 3.2));
    let front = edge(1.);
    let back = edge(-1.);
    for i in 0..6 {
        let j = (i + 1) % 6;
        quad(
            [front[i], front[j], back[j], back[i]],
            0.46 + 0.49 * light(i).max(0.),
        );
    }
    for (sign, rim) in [(1., front), (-1., back)] {
        let cap = inset.map(|p| rotate(p, sign * 4.2));
        let facing = sign * (0.68 * c - 0.42 * s);
        for i in 0..6 {
            let j = (i + 1) % 6;
            quad(
                [rim[i], rim[j], cap[j], cap[i]],
                0.56 + 0.75 * (0.71 * (light(i) + facing)).max(0.),
            );
        }
        let color = 0.64 + 0.52 * facing.max(0.);
        quad([cap[0], cap[1], cap[2], cap[5]], color);
        quad([cap[5], cap[2], cap[3], cap[4]], color);
    }
    mesh
}

// Front and back views exchange the lit body and the empty notch.
pub fn samples(width: i32, height: i32, back: bool) -> [(i32, i32); 2] {
    let dx = if back { -width / 8 } else { width / 8 };
    [(width / 2 + dx, height / 2), (width / 2 - dx, height / 2)]
}
pub fn matches([body, empty]: [[u8; 3]; 2]) -> bool {
    body[0] > 100
        && body[1] < 85
        && body[2] < 95
        && empty
            .into_iter()
            .zip(BACKGROUND)
            .all(|(a, b)| a.abs_diff(b) <= 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn indices_reconstruct_every_vertex_and_color() {
        for i in 0..128 {
            let original = mesh(i as f32 / 128.);
            let compact = indexed(&original);
            for (v, index) in original.iter().zip(INDICES) {
                let u = compact[index as usize];
                assert_eq!((v.x, v.y, v.depth, v.rgb), (u.x, u.y, u.depth, u.rgb));
            }
        }
    }
    #[test]
    fn projected_coordinates_are_exact_for_tiled_coverage() {
        let [x, y, side] = viewport([324, 323]);
        assert_eq!([x, y, side], [2, 1, 320]);
        for i in 0..360 {
            for v in mesh(i as f32 / 360.) {
                for n in [v.x, v.y] {
                    let p = (n + 1.) * side as f32 * 0.5 * 256.;
                    assert_eq!(p, p as i32 as f32);
                }
            }
        }
    }
    #[test]
    fn full_turn_stays_in_clip_volume() {
        for i in 0..=360 {
            let frame = mesh(i as f32 / 360.);
            assert!(frame.iter().all(|v| v.x.abs() < 1.
                && v.y.abs() < 1.
                && (0.0..1.0).contains(&v.depth)
                && v.rgb[0] > 0));
        }
    }
    #[test]
    fn sample_points_exchange_sides() {
        for back in [false, true] {
            let frame = mesh(if back { 0.5 } else { 0. });
            let actual = samples(324, 323, back).map(|(x, y)| {
                let (x, y) = (x as f32 / 162. - 1., 1. - y as f32 / 161.5);
                frame.chunks_exact(3).any(|tri| {
                    let edges = [0, 1, 2].map(|i| {
                        let (a, b) = (tri[i], tri[(i + 1) % 3]);
                        (x - a.x) * (b.y - a.y) - (y - a.y) * (b.x - a.x)
                    });
                    edges.iter().all(|&e| e >= 0.) || edges.iter().all(|&e| e <= 0.)
                })
            });
            assert_eq!(actual, [true, false]);
        }
        assert!(!matches([BACKGROUND; 2]));
        assert!(!matches([[220, 40, 44]; 2]));
    }
}
