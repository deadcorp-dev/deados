//! Orthographic icosahedron. Share the projected vertices across all faces
//! so that snapping a point cannot introduce a crack in the mesh.
use crate::geometry::sin;
use deados_softgl::{Command::*, Context, Surface};

pub const SIDE: usize = 88;
const PHI: f32 = 1.618034;
const POINTS: [[f32; 3]; 12] = [
    [0., -1., -PHI],
    [0., -1., PHI],
    [0., 1., -PHI],
    [0., 1., PHI],
    [-1., -PHI, 0.],
    [-1., PHI, 0.],
    [1., -PHI, 0.],
    [1., PHI, 0.],
    [-PHI, 0., -1.],
    [PHI, 0., -1.],
    [-PHI, 0., 1.],
    [PHI, 0., 1.],
];
// Outward winding in object space.
const FACES: [[usize; 3]; 20] = [
    [0, 8, 2],
    [0, 2, 9],
    [0, 6, 4],
    [0, 4, 8],
    [0, 9, 6],
    [1, 3, 10],
    [1, 11, 3],
    [1, 4, 6],
    [1, 10, 4],
    [1, 6, 11],
    [2, 5, 7],
    [2, 8, 5],
    [2, 7, 9],
    [3, 7, 5],
    [3, 5, 10],
    [3, 11, 7],
    [4, 10, 8],
    [5, 8, 10],
    [6, 9, 11],
    [7, 11, 9],
];
// Each edge joins different Y residues. Together with X = 1 mod 4
// this excludes pixel centers on any edge, as required by the lab ABI.
const RESIDUE: [i32; 12] = [0, 0, 1, 2, 1, 0, 3, 3, 2, 2, 3, 1];
pub const TRIANGLES: u64 = FACES.len() as u64;

fn rotate(x: f32, y: f32, step: usize) -> (f32, f32) {
    let c = sin(step + 32) as f32 / 4096.;
    let s = sin(step) as f32 / 4096.;
    (x * c - y * s, x * s + y * c)
}

fn snap(x: f32, residue: i32) -> f32 {
    let q = (x * 8. + (2 - residue) as f32) as i32;
    ((q / 4) * 4 + residue) as f32 / 8.
}

struct Face {
    positions: [[f32; 3]; 3],
    color: [f32; 3],
}

fn faces(step: usize) -> [Face; 20] {
    // Power-of-two viewport makes the pixel grid exact in clip space.
    let step = step % 128;
    let points = POINTS.map(|[x, y, z]| {
        let (x, z) = rotate(x, z, step);
        let (y, z) = rotate(y, z, step * 2 + 9);
        [x, y, z]
    });
    let vertices: [[f32; 3]; 12] = core::array::from_fn(|i| {
        let [x, y, z] = points[i];
        let u = snap(44. + x * 15., 1);
        let v = snap(44. - y * 15., RESIDUE[i]);
        [(u - 44.) / 64., (44. - v) / 64., z * 0.5]
    });
    // The centroid of each regular face points along its outward normal.
    FACES.map(|[a, b, c]| {
        let [x, y, z]: [f32; 3] =
            core::array::from_fn(|i| (points[a][i] + points[b][i] + points[c][i]) / 4.535);
        let light = (-0.45 * x + 0.65 * y - 0.61 * z).max(0.);
        Face {
            positions: [vertices[a], vertices[b], vertices[c]],
            color: [
                0.07 + 0.55 * light * light,
                0.26 + 0.72 * light,
                0.57 + 0.43 * light,
            ],
        }
    })
}

/// The mesh is convex. Use a constant front/back depth per face so the
/// two layers are resolved by the hardware LESS test in submission order.
/// A tile has the same vertices as the other three, including across seams.
pub fn batch(step: usize) -> [[u16; 8]; 20] {
    faces(step).map(|face| {
        let [a, mut b, mut c] = face
            .positions
            .map(|[x, y, _]| [((32. + 64. * x) * 8.) as i32, ((32. - 64. * y) * 8.) as i32]);
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        let far = area < 0;
        if far {
            core::mem::swap(&mut b, &mut c);
        }
        let [r, g, blue] = face.color.map(|v| (v.clamp(0., 1.) * 255. + 0.5) as u8);
        [
            a[0] as u16,
            a[1] as u16,
            b[0] as u16,
            b[1] as u16,
            c[0] as u16,
            c[1] as u16,
            u16::from_be_bytes([r, g]),
            u16::from_be_bytes([far as u8, blue]),
        ]
    })
}

/// Compact in place, keeping the original order at equal depth. Only this
/// closed convex mesh guarantees that every back sample has a front sample.
pub fn cull(faces: &mut [[u16; 8]]) -> &[[u16; 8]] {
    let mut count = 0;
    for i in 0..faces.len() {
        if faces[i][7] >> 8 == 0 {
            faces[count] = faces[i];
            count += 1;
        }
    }
    &faces[..count]
}

pub fn draw(ctx: &mut Context, surface: &mut Surface, step: usize) -> bool {
    if !surface.resize(SIDE, SIDE) {
        return false;
    }
    for cmd in [
        Viewport([-20, -20, 128, 128]),
        ClearColor([0.04, 0.08, 0.145]),
        Clear(0x4100),
        Enable(0xb71, true),
        Shade(0x1d00),
        Begin(4),
    ] {
        ctx.submit(surface, cmd);
    }
    for face in faces(step) {
        ctx.submit(surface, Color(face.color));
        for v in face.positions {
            ctx.submit(surface, Vertex(v));
        }
    }
    ctx.submit(surface, End);
    ctx.take_error() == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicU32, Ordering};
    use deados_softgl::Coverage;

    fn coverage(points: [[u16; 2]; 3]) -> Option<Coverage> {
        // This diagnostic deliberately exercises only the 32x32 engine.
        if points.iter().flatten().any(|&v| v > 255) {
            return None;
        }
        let points = points.map(|p| p.map(|v| v as u8));
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let mut pixels = [0; 3072];
        crate::geometry::reference(points, &mut pixels);
        let mut rows = [0; 64];
        for (i, p) in pixels.chunks_exact(3).enumerate() {
            if p[0] == 255 {
                rows[i / 32] |= 1 << (i % 32);
            }
        }
        Some(Coverage {
            sequence: NEXT.fetch_add(1, Ordering::Relaxed),
            rows,
        })
    }

    #[test]
    fn all_faces_use_tiles_and_match_software() {
        let mut a = Surface::default();
        let mut b = Surface::default();
        b.set_coverage_source(Some(coverage));
        let mut cpu = Context::new(SIDE, SIDE);
        let mut hybrid = Context::new(SIDE, SIDE);
        for step in 0..128 {
            let before = b.coverage_stats().0;
            assert!(draw(&mut cpu, &mut a, step));
            assert!(draw(&mut hybrid, &mut b, step));
            assert_eq!(b.coverage_stats().0 - before, TRIANGLES, "pose {step}");
            assert!(a.pixels() == b.pixels(), "pose {step}");
            assert!(a.pixels().iter().filter(|&&c| c != a.pixels()[0]).count() > 1500);
        }
    }
}
