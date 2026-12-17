//! A turn in 128 steps. The input to the driver is six coordinates,
//! independent of the window scale, GPU state and screen resolution.
const QUARTER: [i32; 33] = [
    0, 201, 401, 601, 799, 995, 1189, 1380, 1567, 1751, 1931, 2106, 2276, 2440, 2598, 2751, 2896,
    3035, 3166, 3290, 3406, 3513, 3612, 3703, 3784, 3857, 3920, 3973, 4017, 4052, 4076, 4091, 4096,
];

pub(super) fn sin(step: usize) -> i32 {
    let i = step % 32;
    match (step / 32) % 4 {
        0 => QUARTER[i],
        1 => QUARTER[32 - i],
        2 => -QUARTER[i],
        _ => -QUARTER[32 - i],
    }
}

pub fn vertices(step: usize) -> [[u8; 2]; 3] {
    let (s, c) = (sin(step % 128), sin(step % 128 + 32));
    let mut points = [[0; 2]; 3];
    for (i, (x, y)) in [(0, -110), (84, 64), (-84, 64)].into_iter().enumerate() {
        // Quantize X to 1 mod 4 and Y to three different residues mod 4
        // in eighth-pixel units. No edge can touch a sample center.
        let snap = |value: i32, residue: i32| {
            let n = 128 * 4096 + value + (2 - residue) * 4096;
            (4 * (n / 16384) + residue) as u8
        };
        points[i] = [snap(x * c - y * s, 1), snap(x * s + y * c, i as i32)];
    }
    points
}

pub fn packed(points: [[u8; 2]; 3]) -> u64 {
    let [[a, b], [c, d], [e, f]] = points;
    u64::from_le_bytes([a, b, c, d, e, f, 0, 0])
}

/// Explicit CPU reference mode for checking the window on standard VGA.
pub fn reference(points: [[u8; 2]; 3], rgb: &mut [u8; 3072]) {
    for (pixel, dst) in rgb.chunks_exact_mut(3).enumerate() {
        let x = (pixel % 32) as i32 * 8 + 4;
        let y = (pixel / 32) as i32 * 8 + 4;
        let red = (0..3).all(|i| {
            let [a, b] = points[i].map(i32::from);
            let [c, d] = points[(i + 1) % 3].map(i32::from);
            (x - a) * (d - b) < (y - b) * (c - a)
        });
        let green = x > 64 && y > 72 && (x - 64) * 16 + (y - 72) * 20 < 2560;
        dst.copy_from_slice(if red {
            &[255, 0, 0]
        } else if green {
            &[0, 255, 0]
        } else {
            &[17, 34, 51]
        });
    }
}
