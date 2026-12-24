//! Address analysis for independent compute invocations. Each physical
//! tile runs in dispatch row order, even when the buffers use group order.
use super::Value;

#[derive(Clone, Copy)]
pub(super) struct Grid {
    pub size: [u32; 3],
    pub group: [u32; 3],
}

/// Coefficients of local XYZ followed by group XYZ.
/// Use the declared group shape even for a partially active group.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Index {
    step: [u32; 6],
    pub bias: u32,
}

impl Grid {
    pub fn coordinate(self, value: Value, axis: usize) -> Option<Index> {
        let mut step = [0; 6];
        match value {
            Value::Lane => step = [1, self.group[0], self.group[0] * self.group[1], 0, 0, 0],
            _ if axis >= 3 => return None,
            Value::Thread => {
                step[axis] = 1;
                step[axis + 3] = self.group[axis];
            }
            Value::Local => step[axis] = 1,
            Value::Group => step[axis + 3] = 1,
            _ => return None,
        }
        Some(Index { step, bias: 0 })
    }
}

impl Index {
    pub fn constant(bias: u32) -> Self {
        Self { step: [0; 6], bias }
    }

    pub fn add(mut self, rhs: Self) -> Option<Self> {
        for (a, b) in self.step.iter_mut().zip(rhs.step) {
            *a = a.checked_add(b)?;
        }
        self.bias = self.bias.checked_add(rhs.bias)?;
        Some(self)
    }

    pub fn scale(mut self, factor: u32) -> Option<Self> {
        for step in &mut self.step {
            *step = step.checked_mul(factor)?;
        }
        self.bias = self.bias.checked_mul(factor)?;
        Some(self)
    }

    /// Return (stride, count) for each independent axis. Merge group
    /// and local terms that reconstruct a global coordinate. Otherwise
    /// include the complete last group as a conservative upper bound.
    fn axes(self, grid: Grid) -> [(u32, u32); 6] {
        let mut axes = [(0, 1); 6];
        for i in 0..3 {
            let count = grid.size[i];
            let width = grid.group[i];
            let local = self.step[i];
            let group = self.step[i + 3];
            if local.checked_mul(width) == Some(group) {
                axes[i] = (local, count);
            } else {
                axes[i] = (local, count.min(width));
                axes[i + 3] = (group, count.div_ceil(width));
            }
        }
        axes
    }

    fn maximum(self, grid: Grid) -> Option<u32> {
        let mut end = self.bias;
        for (step, count) in self.axes(grid) {
            end = end.checked_add(step.checked_mul(count - 1)?)?;
        }
        Some(end)
    }

    pub fn bounded(self, grid: Grid) -> Option<Self> {
        self.maximum(grid)?;
        Some(self)
    }

    /// Only evaluate a bounded expression at an active lane.
    pub fn at(self, grid: Grid, lane: usize) -> usize {
        let lane = lane as u32;
        let x = lane % grid.size[0];
        let row = lane / grid.size[0];
        let y = row % grid.size[1];
        let z = row / grid.size[1];
        let [w, h, d] = grid.group;
        let [lx, ly, lz, gx, gy, gz] = self.step;
        (self.bias
            + lx * (x % w)
            + ly * (y % h)
            + lz * (z % d)
            + gx * (x / w)
            + gy * (y / h)
            + gz * (z / d)) as usize
    }

    pub fn words(mut self, stride: u8, grid: Grid) -> Option<Self> {
        if stride != 0 {
            return self.scale(stride.into())?.bounded(grid);
        }
        // Raw byte addresses must be aligned before conversion to DWORDs.
        self.bounded(grid)?;
        if self.bias & 3 != 0 || self.step.iter().any(|s| s & 3 != 0) {
            return None;
        }
        self.step = self.step.map(|s| s / 4);
        self.bias /= 4;
        Some(self)
    }

    pub fn record_width(self, grid: Grid) -> Option<u32> {
        self.axes(grid)
            .into_iter()
            .filter_map(|(step, count)| (count > 1).then_some(step))
            .min()
            .or_else(|| self.step.into_iter().filter(|&v| v != 0).min())
    }

    /// Check that each new axis advances past the entire address span
    /// of all preceding axes. Sorting permits transposes and tiled output.
    pub fn disjoint(self, grid: Grid, stride: u32) -> bool {
        let mut axes = self.axes(grid);
        axes.sort_unstable_by_key(|&(step, _)| step);
        let mut span = u64::from(stride);
        for (step, count) in axes {
            if count > 1 {
                if u64::from(step) < span {
                    return false;
                }
                span += u64::from(step) * u64::from(count - 1);
            }
        }
        true
    }

    /// The implicit device lane is the row-major dispatch index. Never
    /// substitute it for a local index that resets in the next group.
    pub fn dense(self, grid: Grid, stride: u32) -> bool {
        let mut pitch = u64::from(stride);
        for i in 0..3 {
            let n = grid.size[i];
            let local = grid.group[i];
            if n > 1 && local > 1 && u64::from(self.step[i]) != pitch
                || n > local && u64::from(self.step[i + 3]) != pitch * u64::from(local)
            {
                return false;
            }
            pitch *= u64::from(n);
        }
        true
    }
}

/// A groupshared index that identifies the unique writer in this group.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Writer {
    index: Index,
    xor: u32,
}

impl Writer {
    pub fn new(index: Index, grid: Grid) -> Option<Self> {
        if (0..3).any(|i| grid.size[i] % grid.group[i] != 0)
            || index.maximum(grid)? >= grid.group.iter().product::<u32>()
        {
            return None;
        }
        Some(Self { index, xor: 0 })
    }

    /// XOR permutes the flattened local lanes of a power-of-two group.
    /// No bit in the mask may select a lane outside the group.
    pub fn exchange(index: Index, mask: u32, grid: Grid) -> Option<Self> {
        let count = grid.group.iter().product::<u32>();
        if index != grid.coordinate(Value::Lane, 0)? || !count.is_power_of_two() || mask >= count {
            return None;
        }
        let mut writer = Self::new(index, grid)?;
        writer.xor = mask;
        Some(writer)
    }

    pub fn lane(self, grid: Grid, consumer: usize) -> usize {
        let n = self.index.at(grid, consumer) ^ self.xor as usize;
        let [width, height, _] = grid.size.map(|v| v as usize);
        let [w, h, d] = grid.group.map(|v| v as usize);
        let x = consumer % width;
        let y = consumer / width % height;
        let z = consumer / width / height;
        let source_x = x / w * w + n % w;
        let source_y = y / h * h + n / w % h;
        let source_z = z / d * d + n / w / h;
        (source_z * height + source_y) * width + source_x
    }
}

#[cfg(test)]
#[test]
fn accepted_layouts_have_no_collisions_and_linear_indices_match_every_lane() {
    let strides = [0, 1, 2, 3, 6, 9, 12, 24];
    for (group, size) in [
        ([3, 2, 1], [8, 5, 1]),
        ([2, 3, 1], [6, 6, 1]),
        ([1, 3, 1], [4, 5, 1]),
        ([4, 1, 1], [7, 4, 1]),
        ([3, 2, 1], [1, 1, 1]),
        ([2, 2, 2], [4, 4, 4]),
        ([1, 2, 3], [3, 3, 5]),
    ] {
        let grid = Grid { group, size };
        for bits in 0..4096usize {
            let step = if size[2] == 1 {
                let [lx, ly, gx, gy] = core::array::from_fn(|i| strides[(bits >> (3 * i)) & 7]);
                [lx, ly, 0, gx, gy, 0]
            } else {
                core::array::from_fn(|i| [0, 1, 4, 16][(bits >> (2 * i)) & 3])
            };
            let index = Index { step, bias: 3 };
            let limit = index.maximum(grid).unwrap() as usize;
            for stride in [1, 2, 4] {
                let dense = index.dense(grid, stride);
                let safe = index.disjoint(grid, stride);
                assert!(!dense || safe);
                if !safe {
                    continue;
                }
                let mut used = [false; 512];
                for lane in 0..size.iter().product::<u32>() as usize {
                    let at = index.at(grid, lane);
                    assert!(at <= limit);
                    if dense {
                        assert_eq!(at, 3 + lane * stride as usize);
                    }
                    for word in &mut used[at..at + stride as usize] {
                        assert!(!*word);
                        *word = true;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn shared_exchange_never_crosses_group_planes() {
    let grid = Grid {
        size: [12, 6, 6],
        group: [4, 2, 2],
    };
    let index = grid.coordinate(Value::Lane, 0).unwrap();
    assert!(Writer::exchange(index, 16, grid).is_none());
    assert!(
        Writer::exchange(
            index,
            1,
            Grid {
                size: [11, 6, 6],
                ..grid
            }
        )
        .is_none()
    );
    for mask in 0..16 {
        let writer = Writer::exchange(index, mask, grid).unwrap();
        for i in 0..432usize {
            let [x, y, z] = [i % 12, i / 12 % 6, i / 72];
            let m = mask as usize;
            let source = (x ^ (m & 3)) + 12 * (y ^ ((m >> 2) & 1)) + 72 * (z ^ (m >> 3));
            assert_eq!(writer.lane(grid, i), source);
        }
    }
}
