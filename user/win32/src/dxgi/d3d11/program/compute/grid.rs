//! Address analysis for independent compute invocations. Each physical
//! tile runs in dispatch row order, even when the buffers use group order.
use super::Value;

#[derive(Clone, Copy)]
pub(super) struct Grid {
    pub size: [u32; 2],
    pub group: [u32; 2],
}

/// Coefficients of local X, local Y, group X and group Y, in that order.
/// Use the declared group shape even for a partially active group.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Index {
    step: [u32; 4],
    pub bias: u32,
}

impl Grid {
    pub fn coordinate(self, value: Value, axis: usize) -> Option<Index> {
        let mut step = [0; 4];
        match value {
            Value::Lane => step = [1, self.group[0], 0, 0],
            Value::Thread | Value::Local | Value::Group if axis == 2 => {}
            _ if axis >= 2 => return None,
            Value::Thread => {
                step[axis] = 1;
                step[axis + 2] = self.group[axis];
            }
            Value::Local => step[axis] = 1,
            Value::Group => step[axis + 2] = 1,
            _ => return None,
        }
        Some(Index { step, bias: 0 })
    }
}

impl Index {
    pub fn constant(bias: u32) -> Self {
        Self { step: [0; 4], bias }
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
    fn axes(self, grid: Grid) -> [(u32, u32); 4] {
        let mut axes = [(0, 1); 4];
        for i in 0..2 {
            let count = grid.size[i];
            let width = grid.group[i];
            let local = self.step[i];
            let group = self.step[i + 2];
            if local.checked_mul(width) == Some(group) {
                axes[i] = (local, count);
            } else {
                axes[i] = (local, count.min(width));
                axes[i + 2] = (group, count.div_ceil(width));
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
        let y = lane / grid.size[0];
        let [w, h] = grid.group;
        let [lx, ly, gx, gy] = self.step;
        (self.bias + lx * (x % w) + ly * (y % h) + gx * (x / w) + gy * (y / h)) as usize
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
        let [w, h] = grid.group;
        let [width, height] = grid.size;
        let [lx, ly, gx, gy] = self.step;
        (w == 1 || width == 1 || lx == stride)
            && (h == 1 || height == 1 || ly == stride * width)
            && (width <= w || gx == stride * w)
            && (height <= h || gy == stride * width * h)
    }
}

/// A groupshared index that identifies the unique writer in this group.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Writer(Index);

impl Writer {
    pub fn new(index: Index, grid: Grid) -> Option<Self> {
        let [w, h] = grid.group;
        if grid.size[0] % w != 0 || grid.size[1] % h != 0 || index.maximum(grid)? >= w * h {
            return None;
        }
        Some(Self(index))
    }

    pub fn lane(self, grid: Grid, consumer: usize) -> usize {
        let n = self.0.at(grid, consumer);
        let width = grid.size[0] as usize;
        let [w, h] = grid.group.map(|v| v as usize);
        let x = consumer % width;
        let y = consumer / width;
        (y / h * h + n / w) * width + (x / w * w + n % w)
    }
}

#[cfg(test)]
#[test]
fn accepted_layouts_have_no_collisions_and_linear_indices_match_every_lane() {
    let strides = [0, 1, 2, 3, 6, 9, 12, 24];
    for (group, size) in [
        ([3, 2], [8, 5]),
        ([2, 3], [6, 6]),
        ([1, 3], [4, 5]),
        ([4, 1], [7, 4]),
        ([3, 2], [1, 1]),
    ] {
        let grid = Grid { group, size };
        for bits in 0..4096usize {
            let step = core::array::from_fn(|i| strides[(bits >> (3 * i)) & 7]);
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
                for lane in 0..(size[0] * size[1]) as usize {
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
