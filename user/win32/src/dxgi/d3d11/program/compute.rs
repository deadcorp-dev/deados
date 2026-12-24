//! CS 4.x and 5.0 compute interpreter. Decode structured control flow and all
//! register, resource and component indices before accepting a shader.
use super::arithmetic::{Modifier, dot_mask};
use super::{
    BufferKind, CBUFFERS, IMMEDIATE_BUFFER, ResourceType, ShaderError, TextureKind, Tokens, Vector,
    container,
};
use alloc::vec::Vec;

#[path = "compute/execute.rs"]
mod execute;
#[path = "compute/flow.rs"]
mod flow;
#[path = "compute/words.rs"]
mod words;

pub(in super::super) const INPUTS: usize = super::GRAPHICS_SLOTS;
const MAX_STEPS: usize = 256;
const TEMPS: usize = 16;
const SHARED: usize = TEMPS;

#[derive(Clone, Copy, Default)]
enum Value {
    #[default]
    Lane,
    Thread,
    Group,
    Local,
    Temp(usize),
    Constant(usize, usize),
    IndexedImmediate {
        base: u32,
        temp: usize,
    },
    Literal([u32; 4]),
}

#[derive(Clone, Copy)]
enum SourceKind {
    Bits,
    Float,
    Signed,
}

#[derive(Clone, Copy, Default)]
struct Operand {
    modifier: Modifier,
    value: Value,
    swizzle: u8,
}

#[derive(Clone, Copy, Default)]
struct Step {
    opcode: u32,
    dest: usize,
    second: Option<usize>,
    discard_first: bool,
    mask: u8,
    shared: bool,
    texel_offset: [i8; 3],
    info_mode: u8,
    sampler: usize,
    stride: u8,
    offset: u8,
    swizzle: u8,
    slot: usize,
    args: [Operand; 3],
    target: usize,
    nonzero: bool,
    saturate: bool,
}

pub(in super::super) struct Compute {
    width: u32,
    height: u32,
    depth: u32,
    steps: Vec<Step>,
    immediate: Vec<Vector>,
    pub constants: [usize; CBUFFERS],
    // Strides in words, zero for byte-addressed raw views.
    pub inputs: [Option<u8>; INPUTS],
    // A texture occupies the same t register as a buffer. True for arrays.
    pub textures: [Option<TextureKind>; INPUTS],
    pub samplers: u16,
    pub output: Option<u8>,
    shared_stride: u8,
}

impl Default for Compute {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            depth: 0,
            steps: Vec::new(),
            immediate: Vec::new(),
            constants: [0; CBUFFERS],
            inputs: [None; INPUTS],
            textures: [None; INPUTS],
            samplers: 0,
            output: None,
            shared_stride: 0,
        }
    }
}

// One initialized-component mask per temporary, plus the shared record.
type Written = [u8; TEMPS + 1];

#[derive(Default)]
struct Declarations {
    thread_mask: [u8; 3],
    lane: bool,
    temps: usize,
    written: Written,
    shared_count: u32,
    stored: bool,
}

pub(super) fn components(mask: u8, swizzle: u8) -> u8 {
    let mut used = 0;
    for i in 0..4 {
        if mask & (1 << i) != 0 {
            used |= 1 << ((swizzle >> (2 * i)) & 3);
        }
    }
    used
}

fn stride(args: &mut Tokens) -> Option<u8> {
    let bytes = args.next()?;
    matches!(bytes, 4 | 8 | 12 | 16).then_some((bytes / 4) as u8)
}

impl Declarations {
    fn operand(
        &self,
        args: &mut Tokens,
        p: &Compute,
        mask: u8,
        scalar: bool,
        kind: SourceKind,
    ) -> Option<Operand> {
        let mut token = args.next()?;
        let mut modifier = Modifier::None;
        if token & 0x80000000 != 0 {
            token &= 0x7fffffff;
            // Accept a single extended operand with the modifier field
            // only. Other extensions may require different precision.
            modifier = match (kind, args.next()?) {
                (SourceKind::Signed, 0x41) => Modifier::IntegerNeg,
                (SourceKind::Float, token) => Modifier::float(token)?,
                _ => return None,
            };
        }
        if token == 0x4001 {
            return Some(Operand {
                modifier,
                value: Value::Literal([args.next()?; 4]),
                swizzle: 0,
            });
        }
        if token == 0x4002 && !scalar {
            return Some(Operand {
                modifier,
                value: Value::Literal([args.next()?, args.next()?, args.next()?, args.next()?]),
                swizzle: 0xe4,
            });
        }
        let (file, swizzle) = match token & 15 {
            10 if token & 0xfc0 == 0 => (token & !0xfff, ((token >> 4) as u8 & 3) * 0x55),
            6 if !scalar => (token & !0xfff, (token >> 4) as u8),
            _ => return None,
        };
        let used = components(mask, swizzle);
        let value = match file {
            0x20000 if self.thread_mask[0] & used == used => Value::Thread,
            0x21000 if self.thread_mask[1] & used == used => Value::Group,
            0x22000 if self.thread_mask[2] & used == used => Value::Local,
            0x24000 if self.lane && used == 1 => Value::Lane,
            0x100000 => {
                let r = args.next()? as usize;
                if r >= self.temps || self.written[r] & used != used {
                    return None;
                }
                Value::Temp(r)
            }
            0x208000 => {
                let slot = args.next()? as usize;
                let r = args.next()? as usize;
                if r >= *p.constants.get(slot)? {
                    return None;
                }
                Value::Constant(slot, r)
            }
            0x109000 | 0x909000 | 0xd09000 => {
                let (base, selector) =
                    args.vector_index(p.immediate.len(), file >> 22, &self.written[..self.temps])?;
                match selector {
                    Some(channel) => Value::IndexedImmediate {
                        base: base as u32,
                        temp: 4 * usize::from(channel.reg) + usize::from(channel.lane),
                    },
                    None => Value::Literal(p.immediate[base].map(f32::to_bits)),
                }
            }
            _ => return None,
        };
        Some(Operand {
            modifier,
            value,
            swizzle,
        })
    }

    fn declaration(
        &mut self,
        p: &mut Compute,
        token: u32,
        args: &mut Tokens,
        model: u32,
    ) -> Option<()> {
        let opcode = token & 0x7ff;
        let max_threads = if model == 0x50 { 1024 } else { 768 };
        match opcode {
            106 => {}
            88 => {
                let dimension = (token >> 11) & 0x1fff;
                let kind = match dimension {
                    2 => TextureKind::Line,
                    7 => TextureKind::LineArray,
                    3 => TextureKind::Flat,
                    5 => TextureKind::Volume,
                    6 => TextureKind::Cube,
                    10 => TextureKind::CubeArray,
                    8 => TextureKind::Array,
                    _ => return None,
                };
                if args.next()? != 0x107000 {
                    return None;
                }
                let slot = args.next()? as usize;
                if args.next()? != 0x5555
                    || p.inputs.get(slot)?.is_some()
                    || p.textures[slot].replace(kind).is_some()
                {
                    return None;
                }
            }
            90 => {
                if args.next()? != 0x106000 {
                    return None;
                }
                let bit = 1u16.checked_shl(args.next()?)?;
                if p.samplers & bit != 0 {
                    return None;
                }
                p.samplers |= bit;
            }
            89 => {
                args.declare_constants(&mut p.constants)?;
            }
            157 | 158 | 161 | 162 => {
                let token = args.next()?;
                let slot = args.next()? as usize;
                let entry = match (token, opcode) {
                    (0x107000, 161 | 162) if p.textures.get(slot)?.is_none() => &mut p.inputs[slot],
                    (0x11e000, 157 | 158) if slot == 0 => &mut p.output,
                    _ => return None,
                };
                let words = if matches!(opcode, 157 | 161) {
                    0
                } else {
                    stride(args)?
                };
                if entry.replace(words).is_some() {
                    return None;
                }
            }
            160 if self.shared_count == 0 => {
                if args.next()? != 0x11f000 || args.next()? != 0 {
                    return None;
                }
                p.shared_stride = stride(args)?;
                self.shared_count = args.next()?;
                if !(1..=max_threads).contains(&self.shared_count) {
                    return None;
                }
            }
            95 => match args.next()? {
                0x24000 if !self.lane => self.lane = true,
                v if v & 0x70 != 0 => {
                    let i = match v & !0x70 {
                        0x20002 => 0, // SV_DispatchThreadID
                        0x21002 => 1, // SV_GroupID
                        0x22002 => 2, // SV_GroupThreadID
                        _ => return None,
                    };
                    if self.thread_mask[i] != 0 {
                        return None;
                    }
                    self.thread_mask[i] = ((v >> 4) & 7) as u8;
                }
                _ => return None,
            },
            104 if self.temps == 0 => {
                self.temps = args.next()? as usize;
                if !(1..=TEMPS).contains(&self.temps) {
                    return None;
                }
            }
            155 if p.width == 0 => {
                p.width = args.next()?;
                p.height = args.next()?;
                p.depth = args.next()?;
                if p.depth > if model == 0x50 { 64 } else { 1 }
                    || !(1..=max_threads)
                        .contains(&p.width.checked_mul(p.height)?.checked_mul(p.depth)?)
                {
                    return None;
                }
            }
            _ => return None,
        }
        Some(())
    }

    fn address(&self, p: &Compute, step: &mut Step, args: &mut Tokens) -> Option<()> {
        step.args[0] = self.operand(args, p, 1, true, SourceKind::Bits)?;
        if matches!(step.opcode, 167 | 168) {
            if args.next()? != 0x4001 {
                return None;
            }
            let bytes = args.next()?;
            if !matches!(bytes, 0 | 4 | 8 | 12) {
                return None;
            }
            step.offset = (bytes / 4) as u8;
        }
        Some(())
    }

    fn texture(&self, p: &Compute, step: &mut Step, args: &mut Tokens) -> Option<()> {
        // Recheck the full address after the view dimension is known.
        let mut address = Tokens(args.0);
        let (mask, kind) = match step.opcode {
            45 => (0x9, SourceKind::Bits),
            61 => (1, SourceKind::Bits),
            _ => (1, SourceKind::Float),
        };
        step.args[0] = self.operand(args, p, mask, false, kind)?;
        let resource = args.next()?;
        if resource & !0xff0 != 0x107006 {
            return None;
        }
        step.swizzle = (resource >> 4) as u8;
        step.slot = args.next()? as usize;
        let texture = (*p.textures.get(step.slot)?)?;
        if step.texel_offset[2] != 0 && texture != TextureKind::Volume {
            return None;
        }
        if texture.is_line() {
            step.texel_offset[1] = 0;
        }
        if texture != TextureKind::Line && step.opcode != 61 {
            self.operand(
                &mut address,
                p,
                mask | texture.coordinate_mask(),
                false,
                kind,
            )?;
        }
        if matches!(step.opcode, 72 | 73) {
            if args.next()? != 0x106000 {
                return None;
            }
            let sampler = args.next()?;
            if p.samplers & 1u16.checked_shl(sampler)? == 0 {
                return None;
            }
            step.sampler = sampler as usize;
            if step.opcode == 72 {
                step.args[1] = self.operand(args, p, 1, true, SourceKind::Float)?;
            } else {
                for grad in &mut step.args[1..] {
                    let mask = texture.gradient_mask();
                    *grad = self.operand(args, p, mask, false, SourceKind::Float)?;
                }
            }
        }
        Some(())
    }

    fn instruction(&mut self, p: &Compute, step: &mut Step, args: &mut Tokens) -> Option<()> {
        // IMUL, SINCOS, UDIV and UMUL can discard either result. Keep the
        // first live register in dest and reject two null outputs.
        let dual = matches!(step.opcode, 38 | 77 | 78 | 81);
        let mut dest = args.next()?;
        if dual && dest == 0xd000 {
            step.discard_first = true;
            dest = args.next()?;
        }
        step.mask = ((dest >> 4) & 15) as u8;
        if step.mask == 0 {
            return None;
        }
        if matches!(step.opcode, 166 | 168) {
            if !matches!(step.mask, 1 | 3 | 7 | 15) || args.next()? != 0 {
                return None;
            }
            self.address(p, step, args)?;
            match dest & !0xf0 {
                0x11f002 if p.shared_stride != 0 && matches!(step.args[0].value, Value::Lane) => {
                    step.shared = true;
                    step.stride = p.shared_stride;
                    self.written[SHARED] |= step.mask << step.offset;
                }
                0x11e002 => {
                    step.stride = p.output?;
                    self.stored = true;
                }
                _ => return None,
            }
            step.args[1] = self.operand(args, p, step.mask, false, SourceKind::Bits)?;
            return step.check_access(step.mask);
        }
        step.dest = args.next()? as usize;
        if dest & !0xf0 != 0x100002 || step.dest >= self.temps {
            return None;
        }
        if dual && !step.discard_first {
            let other = args.next()?;
            if other != 0xd000 {
                let index = args.next()? as usize;
                if other != dest || index == step.dest || index >= self.temps {
                    return None;
                }
                step.second = Some(index);
            }
        }
        if matches!(step.opcode, 45 | 61 | 72 | 73) {
            self.texture(p, step, args)?;
        } else if matches!(step.opcode, 165 | 167) {
            self.address(p, step, args)?;
            let src = args.next()?;
            step.swizzle = (src >> 4) as u8;
            step.slot = args.next()? as usize;
            let used = components(step.mask, step.swizzle);
            match src & !0xff0 {
                0x11f006 if step.slot == 0 && p.shared_stride != 0 => {
                    step.shared = true;
                    step.stride = p.shared_stride;
                    if self.written[SHARED] & (used << step.offset) != used << step.offset {
                        return None;
                    }
                }
                0x107006 => step.stride = (*p.inputs.get(step.slot)?)?,
                _ => return None,
            }
            step.check_access(used)?;
        } else {
            let count = match step.opcode {
                25..=28 | 40 | 43 | 47 | 54 | 59 | 64..=68 | 75 | 77 | 86 => 1,
                35 | 50 | 55 | 82 => 3,
                0
                | 1
                | 14..=17
                | 24
                | 29
                | 30
                | 32..=34
                | 36..=39
                | 41
                | 42
                | 49
                | 51
                | 52
                | 56
                | 57
                | 60
                | 78..=81
                | 83..=85
                | 87 => 2,
                _ => return None,
            };
            let mask = dot_mask(step.opcode, step.mask);
            for (i, v) in step.args[..count].iter_mut().enumerate() {
                let kind = match step.opcode {
                    0 | 14..=17 | 24..=29 | 47 | 49..=52 | 54 | 56 | 57 | 64..=68 | 75 | 77 => {
                        SourceKind::Float
                    }
                    55 if i != 0 => SourceKind::Float,
                    30 | 33..=38 | 40 => SourceKind::Signed,
                    42 if i == 0 => SourceKind::Signed,
                    _ => SourceKind::Bits,
                };
                *v = self.operand(args, p, mask, false, kind)?;
            }
        }
        self.written[step.dest] |= step.mask;
        if let Some(second) = step.second {
            self.written[second] |= step.mask;
        }
        Some(())
    }
}

impl Step {
    fn check_access(&self, used: u8) -> Option<()> {
        if matches!(self.opcode, 165 | 166) {
            (self.stride == 0).then_some(())
        } else {
            (self.stride != 0 && used << self.offset < 1u8 << self.stride).then_some(())
        }
    }
}

impl Compute {
    #[cfg(test)]
    pub fn parse(blob: &[u8]) -> Result<Self, ShaderError> {
        Self::parse_for_level(blob, 0xa100)
    }

    pub fn parse_for_level(blob: &[u8], level: u32) -> Result<Self, ShaderError> {
        use ShaderError::{Invalid, Memory};
        let mut error = Invalid;
        let (inputs, outputs, mut stream, model) =
            container(blob, 5, level, &mut error).ok_or(error)?;
        if inputs != Default::default() || outputs != Default::default() {
            return Err(Invalid);
        }
        // Count token boundaries first. Include declarations in this upper
        // bound so that decoding a valid instruction never reallocates.
        let mut scan = Tokens(stream.0);
        let mut capacity = 0;
        while !scan.0.is_empty() && capacity < MAX_STEPS {
            scan.instruction().ok_or(Invalid)?;
            capacity += 1;
        }
        let mut p = Self::default();
        p.steps.try_reserve_exact(capacity).map_err(|_| Memory)?;
        let mut error = Invalid;
        p.decode(&mut stream, &mut error, model).ok_or(error)
    }

    fn decode(self, stream: &mut Tokens, error: &mut ShaderError, model: u32) -> Option<Self> {
        let mut p = self;
        let mut d = Declarations::default();
        let mut control = flow::Control::default();
        loop {
            let (token, mut args) = stream.instruction()?;
            if token == IMMEDIATE_BUFFER {
                if !p.steps.is_empty() || !p.immediate.is_empty() {
                    return None;
                }
                p.immediate = args.immediate_data(error)?;
                continue;
            }
            let opcode = token & 0x7ff;
            let (texel_offset, resource) = args.graphics_extensions(token, model)?;
            // FXC propagates SM5 precise components back through loads
            // and integer address arithmetic. These steps run in order
            // and never contract an explicit multiply and add.
            let mut flags = token & 0xfff800;
            let mut precise = 0;
            if model == 0x50 && matches!(opcode, 0 | 30 | 35 | 41 | 50 | 54 | 56 | 82 | 165 | 167) {
                precise = ((flags >> 19) & 15) as u8;
                flags &= !0x0078_0000;
            }
            match (opcode, flags) {
                // declaration() checks the full dimension. Cube arrays
                // additionally require SM4.1.
                (88, 0x5000) if model != 0x41 => return None,
                (88, _) | (61, 0x800 | 0x1000) => {}
                (190, 0x1800) | (106, 0x800) | (3 | 31, 0x40000) => {}
                (0 | 14..=17 | 25 | 26 | 47 | 50..=52 | 54..=56 | 64..=68 | 75 | 77, 0x2000) => {}
                (190, _) => return None,
                (_, 0) => {}
                _ => return None,
            }
            match opcode {
                62 if d.stored && stream.0.is_empty() && args.0.is_empty() && control.empty() => {
                    return Some(p);
                }
                88..=90 | 95 | 104 | 106 | 155 | 157 | 158 | 160 | 161 | 162
                    if p.steps.is_empty() =>
                {
                    d.declaration(&mut p, token, &mut args, model)?;
                }
                _ => {
                    if p.width == 0
                        || d.shared_count != 0 && d.shared_count != p.width * p.height * p.depth
                    {
                        return None;
                    }
                    let mut step = Step {
                        opcode,
                        texel_offset,
                        info_mode: ((token >> 11) & 3) as u8,
                        nonzero: token & 0x40000 != 0,
                        saturate: token & 0x2000 != 0,
                        ..Step::default()
                    };
                    match opcode {
                        // Conditional returns terminate one invocation. A
                        // later group rendezvous would require that lane.
                        62 if !control.empty() => {}
                        190 if p.steps.iter().any(|op| op.opcode == 62) => return None,
                        2 | 3 | 18 | 21 | 22 | 31 | 48 | 190 => {
                            control.decode(&mut p, &mut d, &mut step, &mut args)?
                        }
                        _ => d.instruction(&p, &mut step, &mut args)?,
                    }
                    if precise & !step.mask != 0 {
                        return None;
                    }
                    // SM5 indexable loads describe the resource twice.
                    // Never let an instruction override the bound stride.
                    match resource {
                        None => {}
                        Some(ResourceType::Buffer(kind))
                            if matches!(opcode, 165 | 167) && !step.shared =>
                        {
                            let declared = match step.stride {
                                0 => BufferKind::Raw,
                                n => BufferKind::Structured(u16::from(n) * 4),
                            };
                            if kind != declared {
                                return None;
                            }
                        }
                        Some(ResourceType::Texture(kind))
                            if p.textures.get(step.slot) == Some(&Some(kind)) => {}
                        _ => return None,
                    }
                    if matches!(opcode, 45 | 72 | 73)
                        && (opcode == 45 || token >> 31 != 0)
                        && p.textures[step.slot]?.is_cube()
                    {
                        return None;
                    }
                    if p.steps.len() == MAX_STEPS {
                        return None;
                    }
                    p.steps.push(step);
                }
            }
            if !args.0.is_empty() {
                return None;
            }
        }
    }
}
