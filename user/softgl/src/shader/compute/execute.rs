//! Compute address and control dependencies on the CPU. For a supported
//! expression, send the final arithmetic chain and its inputs to the device.
use super::*;

impl Binary {
    fn apply(self, a: u32, b: u32) -> u32 {
        match self {
            Self::Add => a.wrapping_add(b),
            Self::Sub => a.wrapping_sub(b),
            Self::Mul => a.wrapping_mul(b),
            Self::Mask(test) => u32::from(test.test(a, b)).wrapping_neg(),
            Self::Min => a.min(b),
            Self::Max => a.max(b),
            Self::And => a & b,
            Self::Or => a | b,
            Self::Xor => a ^ b,
            Self::Shl => a.wrapping_shl(b),
            Self::Shr => a.wrapping_shr(b),
            Self::FloatAdd => (f32::from_bits(a) + f32::from_bits(b)).to_bits(),
            Self::FloatSub => (f32::from_bits(a) - f32::from_bits(b)).to_bits(),
            Self::FloatMul => (f32::from_bits(a) * f32::from_bits(b)).to_bits(),
        }
    }

    fn folded(self, x: u32, y: u32) -> Option<u32> {
        match self {
            Self::FloatAdd | Self::FloatSub | Self::FloatMul => None,
            Self::Shl | Self::Shr if y >= 32 => None,
            _ => Some(self.apply(x, y)),
        }
    }

    fn immediate(self, v: u32) -> Option<[u32; 2]> {
        // Unsigned subtraction of a constant is modular addition.
        match self {
            Self::Sub => Some([30, v.wrapping_neg()]),
            Self::Shl | Self::Shr if v >= 32 => None,
            _ => Some([self.opcode()?, v]),
        }
    }

    // Shared graphics word-transform ABI.
    fn opcode(self) -> Option<u32> {
        Some(match self {
            Self::Mask(Comparison::Eq) => 32,
            Self::Mask(Comparison::Ne) => 39,
            Self::Mask(Comparison::Lt) => 79,
            Self::Mask(Comparison::Ge) => 80,
            Self::Mask(Comparison::Gt | Comparison::Le) => return None,
            Self::And => 1,
            Self::Add => 30,
            Self::Shl => 41,
            Self::Or => 60,
            Self::Mul => 82,
            Self::Max => 83,
            Self::Min => 84,
            Self::Shr => 85,
            Self::Xor => 87,
            Self::FloatAdd => 128,
            Self::FloatMul => 184,
            Self::FloatSub | Self::Sub => return None,
        })
    }
}
impl Comparison {
    fn test(self, a: u32, b: u32) -> bool {
        match self {
            Self::Lt => a < b,
            Self::Le => a <= b,
            Self::Eq => a == b,
            Self::Ne => a != b,
            Self::Ge => a >= b,
            Self::Gt => a > b,
        }
    }
}

pub(crate) struct Plan {
    pub(crate) ops: [[u32; 2]; 8],
    first: usize,
    second: Option<usize>,
    required: u128,
}

impl Plan {
    pub(crate) fn paired(&self) -> bool {
        self.second.is_some()
    }
    pub(crate) fn device(&self) -> bool {
        self.ops[0][0] != 0
    }
}

pub(crate) struct Dense {
    pub source: usize,
    pub second: Option<(usize, u32)>,
    pub first: u32,
    pub destination: u32,
    pub count: u32,
    pub ops: crate::stream::Program,
}

impl Instance {
    /// Prove both addresses equal x + width*(y + height*z) over the
    /// entire grid. Coefficients wrap like GLSL uint arithmetic. An axis
    /// of length one always contributes zero, regardless of its pitch.
    pub(crate) fn dense_stream(&self, plan: &Plan, groups: [u32; 3], lanes: u32) -> Option<Dense> {
        let k = &self.kernel;
        if k.floating || !plan.device() {
            return None;
        }
        let Node::Load(binding, index) = k.nodes[plan.first] else {
            return None;
        };
        let mut affine: [Option<[u32; 4]>; NODES] = [None; NODES];
        for (i, &node) in k.nodes.iter().enumerate() {
            if plan.required & (1u128 << i) == 0 {
                continue;
            }
            let literal = |v| Some([v, 0u32, 0, 0]);
            affine[i] = match node {
                Node::Constant(v) => literal(v),
                Node::Uniform(j) => literal(self.values[j].get()),
                Node::Input(Input::Global, d) => {
                    let mut a = [0u32; 4];
                    a[1 + d] = 1;
                    Some(a)
                }
                Node::Input(Input::Size, d) => literal(self.local[d]),
                Node::Input(Input::Groups, d) => literal(groups[d]),
                Node::Binary(op, a, b) => {
                    let (a, b) = (affine[a]?, affine[b]?);
                    match op {
                        _ if a[1..] == [0; 3] && b[1..] == [0; 3] => {
                            literal(op.folded(a[0], b[0])?)
                        }
                        Binary::Add | Binary::Sub => {
                            Some(core::array::from_fn(|j| op.apply(a[j], b[j])))
                        }
                        Binary::Mul if a[1..] == [0; 3] => Some(b.map(|v| op.apply(a[0], v))),
                        Binary::Mul if b[1..] == [0; 3] => Some(a.map(|v| op.apply(v, b[0]))),
                        _ => None,
                    }
                }
                _ => None,
            };
        }
        let linear = |i: usize| {
            let a = affine[i]?;
            let mut pitch = 1;
            for d in 0..3 {
                let n = groups[d] * self.local[d];
                if n > 1 && a[d + 1] != pitch {
                    return None;
                }
                pitch *= n;
            }
            Some(a[0])
        };
        // Prove the early return cuts off a suffix of the flattened grid.
        // Never elide loads executed before that test, or reinterpret a
        // varying bound as a dispatch constant.
        let mut count = lanes;
        if let Some(g) = &k.guard {
            if k.nodes[..g.end].iter().any(|n| matches!(n, Node::Load(..))) {
                return None;
            }
            let (lane, bound, inclusive) = match g.test {
                Comparison::Ge => (g.lhs, g.rhs, false),
                Comparison::Gt => (g.lhs, g.rhs, true),
                Comparison::Le => (g.rhs, g.lhs, false),
                Comparison::Lt => (g.rhs, g.lhs, true),
                _ => return None,
            };
            let [limit, 0, 0, 0] = affine[bound]? else {
                return None;
            };
            if linear(lane)? != 0 {
                return None;
            }
            count = count.min(limit.saturating_add(u32::from(inclusive)));
        }
        let first = linear(index)?;
        let destination = linear(k.index)?;
        let mut ops = plan.ops;
        let mut input = None;
        if let Some(second) = plan.second {
            if let Node::Load(slot, at) = k.nodes[second] {
                input = Some((slot, linear(at)?));
            } else {
                if linear(second)? != 0 {
                    return None;
                }
                for [op, _] in &mut ops {
                    if *op & deados_abi::WORD_WRITE_SECOND != 0 {
                        return None;
                    }
                    if *op & 512 != 0 {
                        *op = (*op & !512) | 256;
                    }
                }
            }
        }
        Some(Dense {
            second: input,
            source: binding,
            first,
            destination,
            count,
            ops,
        })
    }

    // Uniforms and group counts may change between calls on the same
    // executable. Fold integer expressions once per dispatch. A load or
    // varying input always remains a dependency, even in a zero product.
    fn constants(&self, groups: [u32; 3]) -> [Option<u32>; NODES] {
        let mut values = [None; NODES];
        for (i, &node) in self.kernel.nodes.iter().enumerate() {
            values[i] = match node {
                Node::Constant(v) => Some(v),
                Node::Uniform(j) => Some(self.values[j].get()),
                Node::Input(Input::Size, d) => Some(self.local[d]),
                Node::Input(Input::Groups, d) => Some(groups[d]),
                Node::Binary(op, a, b) => match (values[a], values[b]) {
                    (Some(x), Some(y)) => op.folded(x, y),
                    _ => None,
                },
                _ => None,
            };
        }
        values
    }

    pub(crate) fn plan(&self, groups: [u32; 3], device: bool, fuse: bool) -> Plan {
        let k = &self.kernel;
        let mut first = k.value;
        let mut second = None;
        let mut ops = [[0; 2]; 8];
        if device {
            let mut count = 0;
            let constants = self.constants(groups);
            // Put a constant on the literal input of either chain when
            // operand order is immaterial. Never reorder floating point.
            let operands = |op: Binary, a: usize, b: usize| {
                if constants[a].is_some()
                    && constants[b].is_none()
                    && matches!(
                        op,
                        Binary::Add
                            | Binary::Mul
                            | Binary::And
                            | Binary::Or
                            | Binary::Xor
                            | Binary::Max
                            | Binary::Min
                            | Binary::Mask(Comparison::Eq | Comparison::Ne)
                    )
                {
                    (b, a)
                } else {
                    (a, b)
                }
            };
            let mut negate_second = false;
            while let Node::Binary(op, a, b) = k.nodes[first] {
                let (a, b) = operands(op, a, b);
                ops[count] = if let Some(v) = constants[b] {
                    let Some(pair) = op.immediate(v) else { break };
                    pair
                } else if second.is_none()
                    && matches!(op, Binary::Sub)
                    && fuse
                    && count + 2 <= ops.len()
                {
                    // Reserve an extra B instruction for modular A - B.
                    // It must follow B's own operations and precede A's.
                    negate_second = true;
                    second = Some(b);
                    [30 | 512, 0]
                } else if second.is_none() {
                    let Some(code) = op.opcode() else { break };
                    second = Some(b);
                    [code | 512, 0]
                } else {
                    break;
                };
                count += 1;
                first = a;
                if count + usize::from(negate_second) == ops.len() {
                    break;
                }
            }
            if negate_second {
                let [op, constant] = crate::stream::NEGATE;
                ops[count] = [op | deados_abi::WORD_WRITE_SECOND, constant];
                count += 1;
            }
            // Still in reverse order. Peel the independent B chain
            // before computing the remaining CPU data dependencies.
            if fuse {
                while let Some(i) = second
                    && count < ops.len()
                {
                    let Node::Binary(op, a, b) = k.nodes[i] else {
                        break;
                    };
                    let (a, b) = operands(op, a, b);
                    let Some([code, v]) = constants[b].and_then(|v| op.immediate(v)) else {
                        break;
                    };
                    ops[count] = [code | deados_abi::WORD_WRITE_SECOND, v];
                    count += 1;
                    second = Some(a);
                }
            }
            ops[..count].reverse();
        }

        // Every node refers only to earlier nodes. Walk backwards once to
        // exclude offloaded arithmetic but retain any shared dependencies.
        let mut required = 1u128 << first | 1u128 << k.index;
        if let Some(i) = second {
            required |= 1u128 << i;
        }
        if let Some(g) = &k.guard {
            required |= 1u128 << g.lhs | 1u128 << g.rhs;
        }
        for (i, node) in k.nodes.iter().enumerate().rev() {
            if required & (1u128 << i) != 0 {
                required |= match *node {
                    Node::Load(_, i) => 1u128 << i,
                    Node::Binary(_, a, b) => 1u128 << a | 1u128 << b,
                    _ => 0,
                };
            }
        }
        Plan {
            ops,
            first,
            second,
            required,
        }
    }

    pub(crate) fn lane(
        &self,
        plan: &Plan,
        groups: [u32; 3],
        lane: u32,
        load: impl Fn(usize, u32) -> Gl<u32>,
    ) -> Gl<Option<(u32, [u32; 2])>> {
        let k = &self.kernel;
        let size = self.local;
        let group_size = size.iter().product::<u32>();
        let coords = |i: u32, d: [u32; 3]| [i % d[0], (i / d[0]) % d[1], i / d[0] / d[1]];
        let group = coords(lane / group_size, groups);
        let local = coords(lane % group_size, size);
        let mut r = [0; NODES];
        for (i, &node) in k.nodes.iter().enumerate() {
            if plan.required & (1u128 << i) != 0 {
                r[i] = match node {
                    Node::Constant(v) => v,
                    Node::Uniform(i) => self.values[i].get(),
                    Node::Load(binding, index) => load(binding, r[index])?,
                    Node::Binary(op, a, b) => op.apply(r[a], r[b]),
                    Node::Input(input, d) => match input {
                        Input::Global => group[d] * size[d] + local[d],
                        Input::Local => local[d],
                        Input::Group => group[d],
                        Input::Size => size[d],
                        Input::Groups => groups[d],
                        Input::Index => lane % group_size,
                    },
                };
            }
            if let Some(g) = &k.guard
                && i + 1 == g.end
                && g.test.test(r[g.lhs], r[g.rhs])
            {
                return Ok(None);
            }
        }
        Ok(Some((
            r[k.index],
            [r[plan.first], plan.second.map_or(0, |i| r[i])],
        )))
    }
}
