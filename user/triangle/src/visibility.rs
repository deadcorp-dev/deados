//! Select the winning faces for one tile of the private Gen6 batch format.
//! Shared by the diagnostic window and the development DLL.

type Face = [u16; 8];

fn edge(ax: i32, ay: i32, bx: i32, by: i32, x: i32, y: i32) -> i32 {
    (bx - ax) * (y - ay) - (by - ay) * (x - ax)
}

// Bit x denotes the sample at (8*x + 4, y). The signed edge function is
// linear across a row. Divide only when it crosses zero between the two
// endpoints. Opposite signs bound the shift to 1..=63 and exclude dy=0.
fn inside(ax: i32, ay: i32, bx: i32, by: i32, y: i32) -> u64 {
    let left = edge(ax, ay, bx, by, 4, y);
    let stride = (ay - by) * 8;
    let Some(step) = core::num::NonZeroU32::new(stride.unsigned_abs()) else {
        return if left > 0 { u64::MAX } else { 0 };
    };
    let right = left + 63 * stride;
    match (left > 0, right > 0) {
        (true, true) => u64::MAX,
        (false, false) => 0,
        (false, true) => u64::MAX << (1 + left.unsigned_abs() / step),
        (true, false) => u64::MAX >> (1 + right.unsigned_abs() / step),
    }
}

/// One mask per quadrant, ordered left to right then top to bottom.
pub fn masks(faces: &[Face]) -> Option<[u32; 4]> {
    if !(1..=20).contains(&faces.len()) {
        return None;
    }
    for f in faces {
        if f[..6].iter().any(|&v| !(1..512).contains(&v)) || f[7] > 511 {
            return None;
        }
        let [ax, ay, bx, by, cx, cy, _, _] = f.map(i32::from);
        if edge(ax, ay, bx, by, cx, cy) <= 0
            || edge(ax, ay, bx, by, 4, 4) % 8 == 0
            || edge(bx, by, cx, cy, 4, 4) % 8 == 0
            || edge(cx, cy, ax, ay, 4, 4) % 8 == 0
        {
            return None;
        }
    }
    let mut masks = [0; 4];
    // Opaque LESS: traverse near faces first and preserve input order
    // within each layer. Only previously uncovered samples can win.
    let mut covered = [0u64; 64];
    for layer in [0, 1] {
        for (index, f) in faces.iter().enumerate() {
            if f[7] >> 8 != layer {
                continue;
            }
            let [ax, ay, bx, by, cx, cy, _, _] = f.map(i32::from);
            // Rows whose centers lie inside the vertical bounds, inclusive.
            let first = (ay.min(by).min(cy) as usize + 3) / 8;
            let end = (ay.max(by).max(cy) as usize + 4) / 8;
            for (row, occupied) in covered.iter_mut().enumerate().take(end).skip(first) {
                let y = row as i32 * 8 + 4;
                let base = if row < 32 { 0 } else { 2 };
                let fresh = !*occupied
                    & inside(ax, ay, bx, by, y)
                    & inside(bx, by, cx, cy, y)
                    & inside(cx, cy, ax, ay, y);
                if fresh as u32 != 0 {
                    masks[base] |= 1 << index;
                }
                if fresh >> 32 != 0 {
                    masks[base + 1] |= 1 << index;
                }
                *occupied |= fresh;
            }
        }
    }
    Some(masks)
}

pub fn mask(tile: u32, faces: &[Face]) -> Option<u32> {
    masks(faces)?.get(tile as usize).copied()
}
