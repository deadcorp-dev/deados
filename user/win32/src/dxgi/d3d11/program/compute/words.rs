//! Lower structured and raw buffer components to the private word
//! sampler. Each output is a chain with at most two input columns.
use super::{Compute, Modifier, Operand, Step, TEMPS, Value};
use alloc::vec::Vec;

#[path = "grid.rs"]
mod grid;
use grid::{Grid, Index, Writer};

pub struct Dense {
    pub first: usize,
    pub second: Option<usize>,
    pub count: usize,
    pub ops: [[u32; 2]; 8],
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Column {
    // A computed coordinate can occupy the second input when the
    // packet's implicit linear lane ID would give the wrong row.
    slot: Option<usize>,
    index: Index,
    writer: Option<Writer>,
    modifier: Modifier,
}

impl Column {
    fn gather(self, inputs: &[&[u32]], grid: Grid, base: usize, dst: &mut [u32]) {
        let src = self
            .slot
            .map(|slot| inputs.get(slot).copied().unwrap_or(&[]));
        for (i, v) in dst.iter_mut().enumerate() {
            let lane = self
                .writer
                .map_or(base + i, |writer| writer.lane(grid, base + i));
            let at = self.index.at(grid, lane);
            let bits = match src {
                Some(buffer) => buffer.get(at).copied().unwrap_or(0),
                None => at as u32,
            };
            *v = self.modifier.apply(bits);
        }
    }
}

#[derive(Clone, Copy)]
struct Chain {
    first: Column,
    second: Option<Column>,
    ops: [[u32; 2]; 8],
    // The first prefix operations compute the read-only column B.
    // The rest operate on A and may read the completed B repeatedly.
    prefix: usize,
    count: usize,
}

#[derive(Clone, Copy)]
enum Expr {
    Constant(u32),
    Thread,
    Address(Index),
    Exchange(Writer),
    Bounds { extent: [u32; 3], inside: bool },
    Data(Chain),
}

type Registers = [[Option<Expr>; 4]; TEMPS];

impl Operand {
    fn read(self, c: usize, temps: &Registers, cb: &[&[u32]], grid: Grid) -> Option<Expr> {
        let index = ((self.swizzle >> (2 * c)) & 3) as usize;
        let value = match self.value {
            Value::Thread | Value::Local | Value::Group if index == 2 && grid.size[2] == 1 => {
                Expr::Constant(0)
            }
            v @ (Value::Thread | Value::Local | Value::Group | Value::Lane) => {
                Expr::Address(grid.coordinate(v, index)?)
            }
            Value::Temp(r) => temps[r][index]?,
            Value::Literal(v) => Expr::Constant(v[index]),
            // A lane-dependent lookup needs the interpreter.
            Value::IndexedImmediate { .. } => return None,
            Value::Constant(slot, r) => Expr::Constant(
                cb.get(slot)
                    .and_then(|words| words.get(4 * r + index))
                    .copied()
                    .unwrap_or(0),
            ),
        };
        match (self.modifier, value) {
            (Modifier::None, v) => Some(v),
            (modifier, Expr::Constant(k)) => Some(Expr::Constant(modifier.apply(k))),
            // Fold a modifier into gathering only for a direct, unmodified
            // load. A modifier on an intermediate must follow its operation.
            (modifier, Expr::Data(mut chain))
                if chain.count == 0 && chain.first.modifier == Modifier::None =>
            {
                chain.first.modifier = modifier;
                Some(Expr::Data(chain))
            }
            _ => None,
        }
    }
}

impl Chain {
    /// A tiled dispatch can gather modified columns on the CPU. Move
    /// integer signs into the program for immutable GPU-only views.
    fn resident_ops(self) -> Option<[[u32; 2]; 8]> {
        use deados_softgl::stream::NEGATE;
        let sign = |column: Column| match column.modifier {
            Modifier::None => Some(false),
            Modifier::IntegerNeg => Some(true),
            _ => None,
        };
        let a = usize::from(sign(self.first)?);
        let b = usize::from(match self.second {
            Some(column) => sign(column)?,
            None => false,
        });
        if self.count + a + b > self.ops.len() || self.ops[0][0] & 128 != 0 {
            return None;
        }
        let mut ops = self.ops;
        if a + b != 0 {
            // B is the prefix. Each sign applies to the original load,
            // before any arithmetic on that column.
            ops.copy_within(self.prefix..self.count, self.prefix + a + b);
            ops.copy_within(..self.prefix, b);
            if b != 0 {
                ops[0] = NEGATE;
            }
            if a != 0 {
                ops[self.prefix + b] = NEGATE;
            }
        }
        Some(deados_softgl::WordStages::new(ops, self.prefix + b, true).main)
    }

    /// Substitute the writer's inputs into the expression seen by a
    /// reader after synchronization. All source buffers are immutable
    /// during the dispatch. The packet's implicit lane ID belongs to
    /// the reader, so it cannot appear in the writer's arithmetic.
    fn forwarded(mut self, writer: Writer) -> Option<Self> {
        if self.ops[..self.count].iter().any(|op| op[0] & 256 != 0) {
            return None;
        }
        self.first.writer = Some(writer);
        if let Some(column) = &mut self.second {
            column.writer = Some(writer);
        }
        Some(self)
    }

    fn push(&mut self, op: u32, rhs: Expr) -> Option<()> {
        // The private packet reserves zero for padding. Mark every
        // float step with bit 7 and keep integer reinterpretations on
        // the general path.
        if self.count > 0 && (self.ops[0][0] ^ op) & 128 != 0 {
            return None;
        }
        let pair = match rhs {
            Expr::Constant(k) => [
                op,
                if matches!(op, 41 | 42 | 85) {
                    k & 31
                } else {
                    k
                },
            ],
            Expr::Thread if matches!(op, 1 | 30 | 32..=34 | 36 | 37 | 39 | 41 | 42 | 60 | 79 | 80 | 82..=85 | 87) => {
                [op | 256, 0]
            }
            Expr::Data(other)
                if matches!(
                    op,
                    1 | 30 | 32..=34 | 36 | 37 | 39 | 41 | 42 | 60 | 79 | 80 | 82..=85 | 87 | 128 | 184
                ) =>
            {
                if other.second.is_some() {
                    return None;
                }
                if let Some(column) = self.second {
                    // Gathering B again without its transform (or with
                    // a different one) would silently change the result.
                    if column != other.first || self.ops[..self.prefix] != other.ops[..other.count]
                    {
                        return None;
                    }
                } else {
                    if self.count + other.count >= self.ops.len()
                        || (other.count != 0 && (other.ops[0][0] ^ op) & 128 != 0)
                    {
                        return None;
                    }
                    if other.count != 0 {
                        self.ops.copy_within(..self.count, other.count);
                        self.ops[..other.count].copy_from_slice(&other.ops[..other.count]);
                        self.prefix = other.count;
                        self.count += other.count;
                    }
                    self.second = Some(other.first);
                }
                [op | 512, 0]
            }
            _ => return None,
        };
        *self.ops.get_mut(self.count)? = pair;
        self.count += 1;
        Some(())
    }
}

impl Expr {
    fn column(slot: Option<usize>, index: Index) -> Self {
        Self::Data(Chain {
            first: Column {
                slot,
                index,
                writer: None,
                modifier: Modifier::None,
            },
            second: None,
            ops: [[0; 2]; 8],
            prefix: 0,
            count: 0,
        })
    }

    fn index(self) -> Option<Index> {
        match self {
            Self::Address(index) => Some(index),
            Self::Constant(bias) => Some(Index::constant(bias)),
            _ => None,
        }
    }

    fn operand(self, grid: Grid) -> Option<Self> {
        let Self::Address(index) = self else {
            return Some(self);
        };
        let index = index.bounded(grid)?;
        if index.bias == 0 && index.dense(grid, 1) {
            Some(Self::Thread)
        } else {
            Some(Self::column(None, index))
        }
    }

    fn select(self, yes: Self, no: Self) -> Option<Self> {
        let Self::Data(mut test) = self else {
            return None;
        };
        // MOVC tests every bit. Normalize arbitrary conditions to a mask,
        // unless the last instruction already produced zero or all ones.
        if test.count == 0 || !matches!(test.ops[test.count - 1][0] & 255, 32..=34 | 39 | 79 | 80) {
            test.push(39, Self::Constant(0))?;
        }
        // For a full mask m, (m & (x ^ k)) ^ k selects x on true,
        // k on false. OR selects !k on true and x on false. This
        // needs only one use of B even if B itself is transformed.
        let (op, input, key) = match (yes, no) {
            (x, Self::Constant(k)) => (1, x, k),
            (Self::Constant(k), x) => (60, x, !k),
            _ => return None,
        };
        match input {
            Self::Constant(x) => {
                let delta = x ^ key;
                if delta != u32::MAX {
                    test.push(op, Self::Constant(delta))?;
                }
            }
            Self::Data(mut column) => {
                if key != 0 {
                    column.push(87, Self::Constant(key))?;
                }
                test.push(op, Self::Data(column))?;
            }
            _ => return None,
        }
        if key != 0 {
            test.push(87, Self::Constant(key))?;
        }
        Some(Self::Data(test))
    }

    fn binary(self, opcode: u32, rhs: Self, grid: Grid) -> Option<Self> {
        // Never use a buffer load as an address. Combine the coordinate
        // coefficients before resolving byte or structured indexing.
        if let (Some(a), Some(b)) = (self.index(), rhs.index()) {
            let index = match (opcode, self, rhs) {
                (87, Self::Address(index), Self::Constant(mask))
                | (87, Self::Constant(mask), Self::Address(index)) => {
                    return Some(Self::Exchange(Writer::exchange(index, mask, grid)?));
                }
                (30, _, _) => a.add(b)?,
                (41, _, Self::Constant(k)) => a.scale(1 << (k & 31))?,
                (82, _, Self::Constant(k)) => a.scale(k)?,
                (82, Self::Constant(k), _) => b.scale(k)?,
                _ => return None,
            };
            return Some(Self::Address(index.bounded(grid)?));
        }
        let left = self.operand(grid)?;
        let rhs = rhs.operand(grid)?;
        // Keep an existing pair in the accumulator. For two independent
        // branches, leave a direct load in B to avoid an extra request.
        // Preserve the operand order of signed and unsigned comparisons.
        let commutes = !matches!(opcode, 33 | 34 | 41 | 42 | 79 | 80 | 85);
        let (mut chain, other) = match (left, rhs) {
            (Self::Data(a), Self::Data(b))
                if (a.count == 0 || b.second.is_some()) && b.count > 0 && commutes =>
            {
                (b, left)
            }
            (Self::Data(a), b) => (a, b),
            (a, Self::Data(b)) if commutes => (b, a),
            _ => return None,
        };
        chain.push(opcode, other)?;
        Some(Self::Data(chain))
    }
}

impl Compute {
    /// Recognize a leading bounds check whose only effect is to skip
    /// invocations outside a box starting at the origin. Packed lanes
    /// retain the original dispatch, group and local coordinates.
    fn active_grid(&self, cb: &[&[u32]], size: [u32; 3]) -> Option<([u32; 3], &[Step])> {
        let grid = Grid {
            size,
            group: [self.width, self.height, self.depth],
        };
        let steps = &self.steps;
        let Some(branch) = steps.iter().position(|s| s.opcode == 31) else {
            return Some((size, steps));
        };
        let mut regs: Registers = [[None; 4]; TEMPS];
        for step in &steps[..branch] {
            if !matches!(step.opcode, 79 | 80 | 1 | 60) || step.saturate {
                return None;
            }
            let mut dst = regs[step.dest];
            let [a, b, _] = step.args;
            for (c, out) in dst.iter_mut().enumerate() {
                if step.mask & (1 << c) == 0 {
                    continue;
                }
                let (extent, inside) = match (
                    step.opcode,
                    a.read(c, &regs, cb, grid)?,
                    b.read(c, &regs, cb, grid)?,
                ) {
                    (79 | 80, Expr::Address(index), Expr::Constant(bound)) => {
                        let axis = (0..3)
                            .find(|&axis| grid.coordinate(Value::Thread, axis) == Some(index))?;
                        let mut extent = size;
                        extent[axis] = extent[axis].min(bound);
                        (extent, step.opcode == 79)
                    }
                    // Intersect two inside tests, or union two exclusions.
                    (
                        op,
                        Expr::Bounds {
                            extent: x,
                            inside: a,
                        },
                        Expr::Bounds {
                            extent: y,
                            inside: b,
                        },
                    ) if a == b && (op == 1) == a => (core::array::from_fn(|i| x[i].min(y[i])), a),
                    _ => return None,
                };
                *out = Some(Expr::Bounds { extent, inside });
            }
            regs[step.dest] = dst;
        }
        let guard = &steps[branch];
        let Expr::Bounds { extent, inside } = guard.args[0].read(0, &regs, cb, grid)? else {
            return None;
        };
        // An ELSE targets the first instruction after the ELSE rather
        // than the instruction after ENDIF. Reject all other control flow.
        let end = guard.target.checked_sub(1)?;
        if steps.get(end)?.opcode != 21 || extent.contains(&0) {
            return None;
        }
        let body = if guard.nonzero == inside && guard.target == steps.len() {
            &steps[branch + 1..end]
        } else if guard.nonzero != inside && end == branch + 2 && steps[branch + 1].opcode == 62 {
            &steps[guard.target..]
        } else {
            return None;
        };
        // Start the body with empty temporaries. Any dependence on a
        // register from the removed condition must use the interpreter.
        Some((extent, body))
    }

    fn transform(
        &self,
        steps: &[Step],
        cb: &[&[u32]],
        grid: Grid,
    ) -> Option<(Index, usize, [Option<Chain>; 4])> {
        if !matches!(self.output, Some(0..=4))
            || self.shared_stride != 0 && steps.len() != self.steps.len()
        {
            return None;
        }
        let mut registers: Registers = [[None; 4]; TEMPS];
        let mut stores = [None; 4];
        let mut layout = None;
        // The decoder requires a full record per lane and restricts
        // shared stores to SV_GroupIndex. Support a write phase followed
        // by a single barrier and a read-only phase, without divergence.
        let mut shared: [Option<Chain>; 4] = [None; 4];
        let mut synced = false;
        for step in steps {
            if step.opcode == 190 {
                if synced || shared.iter().all(Option::is_none) {
                    return None;
                }
                synced = true;
                continue;
            }
            if step.mask == 0 || step.saturate || step.second.is_some() {
                return None;
            }
            let [a, b, d] = step.args;
            if step.shared {
                let offset = usize::from(step.offset);
                match step.opcode {
                    168 if !synced && matches!(a.value, Value::Lane) => {
                        for c in 0..step.mask.count_ones() as usize {
                            let Expr::Data(chain) = b.read(c, &registers, cb, grid)? else {
                                return None;
                            };
                            *shared.get_mut(offset + c)? = Some(chain);
                        }
                    }
                    167 if synced => {
                        let writer = match a.read(0, &registers, cb, grid)? {
                            Expr::Exchange(writer) => writer,
                            other => Writer::new(other.index()?, grid)?,
                        };
                        for (c, out) in registers[step.dest].iter_mut().enumerate() {
                            if step.mask & (1 << c) != 0 {
                                let field = offset + ((step.swizzle >> (2 * c)) & 3) as usize;
                                let chain = (*shared.get(field)?)?;
                                *out = Some(Expr::Data(chain.forwarded(writer)?));
                            }
                        }
                    }
                    _ => return None,
                }
                continue;
            }
            let location = if matches!(step.opcode, 165..=168) {
                Some(
                    a.read(0, &registers, cb, grid)?
                        .index()?
                        .words(step.stride, grid)?,
                )
            } else {
                None
            };
            if matches!(step.opcode, 166 | 168) {
                let mut index = location?;
                let (stride, offset) = if step.stride == 0 {
                    // Raw writes must stay within the addressed record.
                    let stride = index.record_width(grid)?;
                    (stride, core::mem::take(&mut index.bias))
                } else {
                    (u32::from(step.stride), u32::from(step.offset))
                };
                if !(1..=4).contains(&stride)
                    || offset.checked_add(step.mask.count_ones())? > stride
                    || !index.disjoint(grid, stride)
                    || layout.is_some_and(|pair| pair != (index, stride))
                {
                    return None;
                }
                layout = Some((index, stride));
                let offset = offset as usize;
                for c in 0..step.mask.count_ones() as usize {
                    let Expr::Data(mut value) = b.read(c, &registers, cb, grid)? else {
                        return None;
                    };
                    if value.count == 0 {
                        value.push(30, Expr::Constant(0))?;
                    }
                    stores[offset + c] = Some(value);
                }
                continue;
            }
            // Snapshot the destination. An in-place swizzle must read all its
            // source components before any masked writes become visible.
            let mut dst = registers[step.dest];
            for (c, out) in dst.iter_mut().enumerate() {
                if step.mask & (1 << c) == 0 {
                    continue;
                }
                *out = Some(match step.opcode {
                    165 | 167 => {
                        let mut index = location?;
                        let channel = u32::from((step.swizzle >> (2 * c)) & 3);
                        index.bias = index.bias.checked_add(u32::from(step.offset) + channel)?;
                        Expr::column(Some(step.slot), index.bounded(grid)?)
                    }
                    40 | 59 => {
                        // INEG and NOT both fit the existing word operations.
                        let [opcode, literal] = if step.opcode == 40 {
                            deados_softgl::stream::NEGATE
                        } else {
                            [87, u32::MAX]
                        };
                        let Expr::Data(mut value) = a.read(c, &registers, cb, grid)? else {
                            return None;
                        };
                        value.push(opcode, Expr::Constant(literal))?;
                        Expr::Data(value)
                    }
                    54 => a.read(c, &registers, cb, grid)?,
                    55 => a.read(c, &registers, cb, grid)?.select(
                        b.read(c, &registers, cb, grid)?,
                        d.read(c, &registers, cb, grid)?,
                    )?,
                    opcode => {
                        let op = match opcode {
                            1
                            | 30
                            | 32..=34
                            | 36
                            | 37
                            | 39
                            | 41
                            | 42
                            | 60
                            | 79
                            | 80
                            | 83..=85
                            | 87 => opcode,
                            35 | 82 => 82,
                            0 => 128,
                            50 | 56 => 184,
                            38 | 81 if step.discard_first => 82,
                            _ => return None,
                        };
                        let value = a.read(c, &registers, cb, grid)?.binary(
                            op,
                            b.read(c, &registers, cb, grid)?,
                            grid,
                        )?;
                        if matches!(opcode, 35 | 50 | 82) {
                            // Match the interpreter's two separately rounded
                            // operations for MAD.
                            let add = if opcode == 50 { 128 } else { 30 };
                            value.binary(add, d.read(c, &registers, cb, grid)?, grid)?
                        } else {
                            value
                        }
                    }
                });
            }
            registers[step.dest] = dst;
        }
        if self.shared_stride != 0 && !synced {
            return None;
        }
        let (index, stride) = layout?;
        Some((index, stride as usize, stores))
    }

    /// All active views must cover the entire active rectangle in linear
    /// order. Preserve the dispatch cost bound before clipping.
    pub fn dense_stream(&self, groups: [u32; 2], cb: &[&[u32]]) -> Option<Dense> {
        let [x, y] = groups;
        if x == 0
            || y == 0
            || !self.valid_grid([x, y, 1])
            || self.shared_stride != 0
            || self.inputs.iter().flatten().count() > 2
            || self.textures.iter().any(Option::is_some)
            || !matches!(self.output, Some(0 | 1))
        {
            return None;
        }
        let size = [x * self.width, y * self.height, self.depth];
        let lanes = size.iter().product::<u32>() as usize;
        if lanes == 0 || lanes.checked_mul(self.steps.len())? > 1 << 25 {
            return None;
        }
        let (size, steps) = self.active_grid(cb, size)?;
        let n = size.iter().product::<u32>() as usize;
        if n > deados_softgl::stream::MAX_WORDS {
            return None;
        }
        let grid = Grid {
            size,
            group: [self.width, self.height, self.depth],
        };
        let (index, stride, stores) = self.transform(steps, cb, grid)?;
        let chain = stores[0]?;
        let input = |column: Column| {
            let slot = column.slot?;
            (column.index.bias == 0
                && column.index.dense(grid, 1)
                && column.writer.is_none()
                && matches!(self.inputs[slot], Some(0 | 1)))
            .then_some(slot)
        };
        let slot = input(chain.first)?;
        let second = match chain.second {
            Some(column) => Some(input(column)?),
            None => None,
        };
        if stride != 1 || index.bias != 0 || !index.dense(grid, 1) || chain.count == 0 {
            return None;
        }
        let ops = chain.resident_ops()?;
        Some(Dense {
            first: slot,
            second,
            count: n,
            ops,
        })
    }

    /// Standalone diagnostics also run against older DevLink transports.
    #[allow(dead_code)]
    pub fn map_words<const N: usize, const D: usize>(
        &self,
        groups: [u32; D],
        cb: &[&[u32]],
        inputs: [&[u32]; N],
        output: &mut [u32],
        submit: impl FnMut(
            u32,
            &[[u32; 2]; 8],
            &[u32; 256],
            Option<&[u32; 256]>,
            &mut [u32; 256],
        ) -> Option<()>,
    ) -> Option<()> {
        self.map_word_stages(groups, cb, inputs, output, false, submit)
    }

    pub fn map_word_stages<const N: usize, const D: usize>(
        &self,
        groups: [u32; D],
        cb: &[&[u32]],
        inputs: [&[u32]; N],
        output: &mut [u32],
        fuse: bool,
        mut submit: impl FnMut(
            u32,
            &[[u32; 2]; 8],
            &[u32; 256],
            Option<&[u32; 256]>,
            &mut [u32; 256],
        ) -> Option<()>,
    ) -> Option<()> {
        let groups = match groups.as_slice() {
            &[x, y] => [x, y, 1],
            &[x, y, z] => [x, y, z],
            _ => return None,
        };
        if groups.contains(&0)
            || !self.valid_grid(groups)
            || self.textures.iter().any(Option::is_some)
        {
            return None;
        }
        // valid_grid bounded the product of all six dimensions.
        let [nx, ny, nz] = groups;
        let size = [nx * self.width, ny * self.height, nz * self.depth];
        let lanes = size.iter().product::<u32>() as usize;
        if lanes == 0 || lanes.checked_mul(self.steps.len())? > 1 << 25 {
            return None;
        }
        let (size, steps) = self.active_grid(cb, size)?;
        let lanes = size.iter().product::<u32>() as usize;
        let grid = Grid {
            size,
            group: [self.width, self.height, self.depth],
        };
        let (index, stride, stores) = self.transform(steps, cb, grid)?;
        // Stage only dispatched records. Pitches and transposes affect the
        // final scatter, never the number of words reserved for padding.
        let dense = index.dense(grid, stride as u32);
        let available = output.len().checked_sub(index.bias as usize)?;
        let count = if dense {
            available.min(lanes * stride)
        } else {
            lanes * stride
        };
        if !stores.iter().take(available).any(Option::is_some) {
            return None;
        }
        let mut pending = Vec::new();
        pending.try_reserve_exact(count).ok()?;
        pending.resize(count, 0);
        for (c, store) in stores.iter().enumerate() {
            let Some(chain) = store else {
                continue;
            };
            let records = count.saturating_sub(c).div_ceil(stride);
            let stages = deados_softgl::WordStages::new(chain.ops, chain.prefix, fuse);
            for base in (0..records).step_by(256) {
                let n = (records - base).min(256);
                let mut values = [0; 256];
                let mut other = [0; 256];
                chain.first.gather(&inputs, grid, base, &mut values[..n]);
                if let Some(column) = chain.second {
                    column.gather(&inputs, grid, base, &mut other[..n]);
                }
                if chain.ops[0][0] & 128 != 0 {
                    let eligible = |&v: &u32| v & 0x7fff_ffff == 0 || f32::from_bits(v).is_normal();
                    if !values[..n].iter().all(eligible)
                        || (chain.second.is_some() && !other[..n].iter().all(eligible))
                        || chain.ops[..chain.count].iter().any(|op| !eligible(&op[1]))
                    {
                        return None;
                    }
                }
                let mut result = [0; 256];
                if let Some(pre) = &stages.pre {
                    submit(base as u32, pre, &other, None, &mut result)?;
                    // Preserve exact word bits and leave padding zero even
                    // when the first stage added a nonzero constant.
                    other[..n].copy_from_slice(&result[..n]);
                }
                submit(
                    base as u32,
                    &stages.main,
                    &values,
                    chain.second.map(|_| &other),
                    &mut result,
                )?;
                for (i, &word) in result[..n].iter().enumerate() {
                    pending[(base + i) * stride + c] = word;
                }
            }
        }
        // The entire dispatch succeeded. A short view drops individual
        // out-of-range stores, preserving padding and unwritten components.
        for (lane, record) in pending.chunks(stride).enumerate() {
            let at = index.at(grid, lane);
            if let Some(dst) = output.get_mut(at..) {
                for ((word, &value), store) in dst.iter_mut().zip(record).zip(&stores) {
                    if store.is_some() {
                        *word = value;
                    }
                }
            }
        }
        Some(())
    }
}

#[cfg(test)]
#[test]
fn conditional_move_checks_all_bits_and_respects_the_operation_budget() {
    let source = Expr::column(Some(0), Index::constant(0));
    let yes = Expr::Constant(0x80000000);
    let no = Expr::Constant(7);
    let Expr::Data(chain) = source.select(yes, no).unwrap() else {
        panic!()
    };
    assert_eq!(&chain.ops[..3], &[[39, 0], [1, 0x80000007], [87, 7]]);
    let Expr::Data(choose) = source.select(source, no).unwrap() else {
        panic!()
    };
    assert_eq!(&choose.ops[..4], &[[87, 7], [39, 0], [1 | 512, 0], [87, 7]]);
    assert_eq!(choose.prefix, 1);
    assert!(source.select(source, source).is_none());
    let mut full = chain;
    for _ in 3..8 {
        full.push(30, Expr::Constant(1)).unwrap();
    }
    assert!(Expr::Data(full).select(yes, no).is_none());
    full.ops[7] = [32, 0];
    assert!(
        Expr::Data(full)
            .select(Expr::Constant(u32::MAX), Expr::Constant(0))
            .is_some()
    );
}

#[cfg(test)]
#[test]
fn independently_transformed_columns_reuse_only_identical_results() {
    let grid = Grid {
        size: [4, 1, 1],
        group: [2, 1, 1],
    };
    let source = Column {
        slot: Some(0),
        index: grid.coordinate(Value::Thread, 0).unwrap(),
        writer: None,
        modifier: Modifier::None,
    };
    let load = Chain {
        first: source,
        second: None,
        ops: [[0; 2]; 8],
        prefix: 0,
        count: 0,
    };
    let mut left = load;
    let mut right = load;
    left.push(30, Expr::Constant(5)).unwrap();
    right.push(87, Expr::Thread).unwrap();
    let mut floating = load;
    floating
        .push(184, Expr::Constant(0.5f32.to_bits()))
        .unwrap();
    assert!(left.push(30, Expr::Data(floating)).is_none());
    assert!(floating.push(128, Expr::Data(right)).is_none());
    left.push(82, Expr::Data(right)).unwrap();
    assert_eq!(left.ops[..3], [[87 | 256, 0], [30, 5], [82 | 512, 0]]);
    assert!(left.push(30, Expr::Data(load)).is_none());
    let mut changed = right;
    changed.push(30, Expr::Constant(1)).unwrap();
    assert!(left.push(30, Expr::Data(changed)).is_none());
    assert!(left.push(30, Expr::Data(left)).is_none());
    for _ in 3..8 {
        left.push(30, Expr::Data(right)).unwrap();
    }
    assert_eq!(left.prefix, 1);
    assert!(left.push(30, Expr::Data(right)).is_none());
    for _ in 2..7 {
        changed.push(30, Expr::Constant(7)).unwrap();
    }
    assert!(changed.push(30, Expr::Data(right)).is_none());
}

#[cfg(test)]
#[test]
fn signed_sources_and_column_reuse() {
    let grid = Grid {
        size: [4, 1, 1],
        group: [2, 1, 1],
    };
    let source = Column {
        slot: Some(0),
        index: grid.coordinate(Value::Thread, 0).unwrap(),
        writer: None,
        modifier: Modifier::None,
    };
    let load = Chain {
        first: source,
        second: None,
        ops: [[0; 2]; 8],
        prefix: 0,
        count: 0,
    };
    let mut temps = [[None; 4]; TEMPS];
    temps[0][0] = Some(Expr::Data(load));
    let neg = Operand {
        value: Value::Temp(0),
        modifier: Modifier::IntegerNeg,
        swizzle: 0,
    };
    let Some(Expr::Data(negative)) = neg.read(0, &temps, &[], grid) else {
        panic!("direct negated load");
    };
    let mut words = [0; 4];
    negative
        .first
        .gather(&[&[1, 0x80000000, u32::MAX]], grid, 0, &mut words);
    assert_eq!(words, [u32::MAX, 0x80000000, 1, 0]);

    let mut both = negative;
    let mut rhs = negative;
    rhs.push(87, Expr::Constant(9)).unwrap();
    both.push(30, Expr::Constant(17)).unwrap();
    both.push(30, Expr::Data(rhs)).unwrap();
    assert_eq!(
        &both.resident_ops().unwrap()[..6],
        &[
            [82 | 1024, u32::MAX],
            [87 | 1024, 9],
            [82, u32::MAX],
            [30, 17],
            [30 | 512, 0],
            [0, 0],
        ]
    );
    for _ in 0..3 {
        both.push(1, Expr::Constant(0xf0)).unwrap();
    }
    assert!(both.resident_ops().is_some());
    both.push(1, Expr::Constant(0xff)).unwrap();
    assert!(both.resident_ops().is_none());

    let mut chain = load;
    chain.push(30, Expr::Data(negative)).unwrap();
    chain.push(30, Expr::Data(negative)).unwrap();
    // A single read-only column cannot represent both x and -x.
    assert!(chain.push(30, Expr::Data(load)).is_none());
    for intermediate in [negative, chain] {
        temps[0][0] = Some(Expr::Data(intermediate));
        assert!(neg.read(0, &temps, &[], grid).is_none());
    }
    assert_eq!(Modifier::NegAbs.apply(0x7fc01234), 0xffc01234);
}
