//! Compute address and control dependencies on the CPU. For a supported
//! expression, send the final arithmetic chain and its inputs to the device.
use super::*;

impl Binary {
    fn apply(self, a: u32, b: u32) -> u32 {
        match self {
            Self::Add => a.wrapping_add(b),
            Self::Sub => a.wrapping_sub(b),
            Self::Mul => a.wrapping_mul(b),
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

    // Shared graphics word-transform ABI.
    fn opcode(self) -> Option<u32> {
        Some(match self {
            Self::And => 1,
            Self::Add => 30,
            Self::Shl => 41,
            Self::Or => 60,
            Self::Mul => 82,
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

impl Instance {
    pub(crate) fn plan(&self, device: bool) -> Plan {
        let k = &self.kernel;
        let mut first = k.value;
        let mut second = None;
        let mut ops = [[0; 2]; 8];
        if device {
            let mut count = 0;
            while let Node::Binary(op, a, b) = k.nodes[first] {
                let Some(code) = op.opcode() else {
                    break;
                };
                let shift = matches!(op, Binary::Shl | Binary::Shr);
                let rhs = match k.nodes[b] {
                    Node::Constant(v) => Some(v),
                    Node::Uniform(i) => Some(self.values[i].get()),
                    _ => None,
                };
                ops[count] = match rhs {
                    Some(v) if !shift || v < 32 => [code, v],
                    None if !shift && second.is_none() => {
                        second = Some(b);
                        [code | 512, 0]
                    }
                    _ => break,
                };
                count += 1;
                first = a;
                if count == ops.len() {
                    break;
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
