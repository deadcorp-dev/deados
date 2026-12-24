//! Shader Model 3 structured control flow. Link forward jumps during
//! validation, then use the same path for execution and draw specialization.
use super::{Constants, Error, Instruction, Invalid, Memory, Op, Source, TEMP};
use alloc::vec::Vec;

const LOOP: u32 = 27;
const ENDLOOP: u32 = 29;
const REP: u32 = 38;
const ENDREP: u32 = 39;
const IF: u32 = 40;
const IFC: u32 = 41;
const ELSE: u32 = 42;
const ENDIF: u32 = 43;
const BREAK: u32 = 44;
const BREAKC: u32 = 45;
const DEFB: u32 = 47;
const DEFI: u32 = 48;

pub(super) fn opcode(op: u32) -> bool {
    matches!(op, LOOP | ENDLOOP | REP..=BREAKC | DEFB | DEFI)
}

#[derive(Clone, Copy)]
pub(super) enum Step {
    Boolean {
        index: u8,
        local: Option<bool>,
        invert: bool,
    },
    Compare(u8),
    Jump,
    Repeat {
        index: u8,
        local: Option<[i32; 4]>,
        indexed: bool,
    },
    End,
    Break,
    BreakCompare(u8),
}

impl Step {
    fn cost(self) -> usize {
        match self {
            Self::Jump | Self::Break => 1,
            Self::End => 2,
            _ => 3,
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Writes {
    pub temps: [u8; TEMP],
    pub outputs: [u8; 4],
}

impl Writes {
    fn intersect(&mut self, other: Self) {
        for (dst, src) in self
            .temps
            .iter_mut()
            .chain(&mut self.outputs)
            .zip(other.temps.into_iter().chain(other.outputs))
        {
            *dst &= src;
        }
    }
}

enum Block {
    If { dynamic: bool, yes: Option<Writes> },
    Loop { indexed: bool },
}

struct Frame {
    at: usize,
    before: Writes,
    block: Block,
}

#[derive(Default)]
pub(super) struct Builder {
    stack: Vec<Frame>,
    boolean: [Option<bool>; 16],
    integer: [Option<[i32; 4]>; 16],
    depth: [usize; 2],
    loops: usize,
    pub has_loops: bool,
}

impl Builder {
    pub fn indexed(&self) -> bool {
        self.stack
            .iter()
            .any(|frame| matches!(frame.block, Block::Loop { indexed: true }))
    }

    pub fn complete(&self) -> bool {
        self.stack.is_empty()
    }

    fn push(&mut self, at: usize, before: Writes, block: Block) -> Result<(), Error> {
        self.stack.try_reserve(1).map_err(|_| Memory)?;
        self.stack.push(Frame { at, before, block });
        Ok(())
    }

    pub fn decode(
        &mut self,
        token: u32,
        args: &[u32],
        code: &mut Vec<Instruction>,
        slots: &mut usize,
        writes: &mut Writes,
        source: impl Fn(u32, &[u8; TEMP]) -> Result<Source, Error>,
    ) -> Result<(), Error> {
        let op = token & 0xffff;
        let cmp = ((token >> 16) & 7) as u8;
        let mut inputs = [Source::UNUSED; 3];
        if matches!(op, IFC | BREAKC) {
            if !(1..=6).contains(&cmp) || args.len() != 2 || self.depth[1] >= 24 {
                return Err(Invalid);
            }
            for (dst, &arg) in inputs.iter_mut().zip(args) {
                if !matches!((arg >> 16) as u8, 0 | 0x55 | 0xaa | 0xff) {
                    return Err(Invalid);
                }
                *dst = source(arg, &writes.temps)?;
            }
        } else if cmp != 0 {
            return Err(Invalid);
        }
        let at = code.len();
        let step = match (op, args) {
            (DEFB, [dst, value]) if at == 0 && dst & !15 == 0xe00f0800 && *value <= 1 => {
                let b = &mut self.boolean[(dst & 15) as usize];
                if b.replace(*value != 0).is_some() {
                    return Err(Invalid);
                }
                return Ok(());
            }
            (DEFI, [dst, x, y, z, w]) if at == 0 && dst & !15 == 0xf00f0000 => {
                let i = &mut self.integer[(dst & 15) as usize];
                if i.replace([*x as i32, *y as i32, *z as i32, *w as i32])
                    .is_some()
                {
                    return Err(Invalid);
                }
                return Ok(());
            }
            (IF, [arg]) if matches!(arg & !15, 0xe0e40800 | 0xede40800) => {
                if self.depth[0] >= 24 {
                    return Err(Invalid);
                }
                self.depth[0] += 1;
                self.push(
                    at,
                    *writes,
                    Block::If {
                        dynamic: false,
                        yes: None,
                    },
                )?;
                let index = (arg & 15) as u8;
                Step::Boolean {
                    index,
                    local: self.boolean[index as usize],
                    invert: arg & 0x0f000000 != 0,
                }
            }
            (IFC, _) => {
                self.depth[1] += 1;
                self.push(
                    at,
                    *writes,
                    Block::If {
                        dynamic: true,
                        yes: None,
                    },
                )?;
                Step::Compare(cmp)
            }
            (ELSE, []) => {
                let frame = self.stack.last_mut().ok_or(Invalid)?;
                let Block::If { yes, .. } = &mut frame.block else {
                    return Err(Invalid);
                };
                if yes.replace(*writes).is_some() {
                    return Err(Invalid);
                }
                *writes = frame.before;
                code[frame.at].dest = at + 1;
                frame.at = at;
                Step::Jump
            }
            (ENDIF, []) => {
                let frame = self.stack.pop().ok_or(Invalid)?;
                let Block::If { yes, dynamic } = frame.block else {
                    return Err(Invalid);
                };
                self.depth[dynamic as usize] -= 1;
                // With no ELSE the false path writes nothing.
                writes.intersect(yes.unwrap_or(frame.before));
                code[frame.at].dest = at;
                *slots += 1;
                return Ok(());
            }
            (REP, [arg]) | (LOOP, [0xf0e40800, arg]) if arg & !15 == 0xf0e40000 => {
                if self.loops >= 4 {
                    return Err(Invalid);
                }
                self.has_loops = true;
                self.loops += 1;
                self.push(
                    at,
                    *writes,
                    Block::Loop {
                        indexed: op == LOOP,
                    },
                )?;
                let index = (arg & 15) as u8;
                Step::Repeat {
                    index,
                    local: self.integer[index as usize],
                    indexed: op == LOOP,
                }
            }
            (ENDREP | ENDLOOP, []) => {
                let frame = self.stack.pop().ok_or(Invalid)?;
                let Block::Loop { indexed } = frame.block else {
                    return Err(Invalid);
                };
                if indexed != (op == ENDLOOP) {
                    return Err(Invalid);
                }
                self.loops -= 1;
                // A zero trip count bypasses the body entirely.
                *writes = frame.before;
                code[frame.at].dest = at + 1;
                Step::End
            }
            (BREAK, []) if self.loops != 0 => Step::Break,
            (BREAKC, _) if self.loops != 0 => Step::BreakCompare(cmp),
            _ => return Err(Invalid),
        };
        *slots += step.cost();
        code.try_reserve(1).map_err(|_| Memory)?;
        code.push(Instruction {
            op: Op::Flow(step),
            dest: 0,
            mask: 0,
            saturate: false,
            inputs,
        });
        Ok(())
    }
}

// Bound nested repetition before modifying a target. Count both sides
// of branches and assume that no break fires. This keeps the inner
// interpreter free of watchdog checks or partial-result exits.
pub(super) fn bounded<const N: usize>(code: &[Instruction], bank: &Constants<N>) -> bool {
    let mut stack = [0u32; 4];
    let mut depth = 0;
    let mut multiplier = 1u32;
    let mut total = 0u32;
    for inst in code {
        total = total.saturating_add(multiplier);
        if total > 65535 {
            return false;
        }
        match inst.op {
            Op::Flow(Step::Repeat {
                index,
                local,
                indexed,
            }) => {
                let [count, start, step, _] = local.unwrap_or(bank.integer[index as usize]);
                if !(0..=255).contains(&count)
                    || indexed && (!(0..=255).contains(&start) || !(-128..=127).contains(&step))
                {
                    return false;
                }
                stack[depth] = multiplier;
                depth += 1;
                multiplier = multiplier.saturating_mul(count as u32);
            }
            Op::Flow(Step::End) => {
                depth -= 1;
                multiplier = stack[depth];
            }
            _ => {}
        }
    }
    true
}

#[derive(Default, Clone, Copy)]
struct Iteration {
    start: usize,
    exit: usize,
    remaining: u8,
    outer: i32,
    step: i32,
}

#[derive(Default)]
pub(super) struct Cursor {
    pc: usize,
    pub address: i32,
    depth: usize,
    loops: [Iteration; 4],
}

fn compare(cmp: u8, a: f32, b: f32) -> bool {
    match cmp {
        1 => a > b,
        2 => a == b,
        3 => a >= b,
        4 => a < b,
        5 => a != b,
        6 => a <= b,
        _ => unreachable!(),
    }
}

#[derive(Debug)]
pub(super) struct Varying;

impl Cursor {
    // A branch dependent on a pixel input stops specialization. The
    // scalar interpreter always has the values needed for a decision.
    #[inline]
    pub fn next<'a, const N: usize>(
        &mut self,
        code: &'a [Instruction],
        bank: &Constants<N>,
        scalar: impl Fn(Source) -> Option<f32>,
    ) -> Result<Option<&'a Instruction>, Varying> {
        while let Some(inst) = code.get(self.pc) {
            self.pc += 1;
            let Op::Flow(step) = inst.op else {
                return Ok(Some(inst));
            };
            match step {
                Step::Boolean {
                    index,
                    local,
                    invert,
                } => {
                    let value = local.unwrap_or(bank.boolean[index as usize] != 0);
                    if value == invert {
                        self.pc = inst.dest;
                    }
                }
                Step::Compare(cmp) | Step::BreakCompare(cmp) => {
                    let [a, b, _] = inst.inputs;
                    let pass = compare(cmp, scalar(a).ok_or(Varying)?, scalar(b).ok_or(Varying)?);
                    if matches!(step, Step::Compare(_)) {
                        if !pass {
                            self.pc = inst.dest;
                        }
                    } else if pass {
                        self.leave();
                    }
                }
                Step::Jump => self.pc = inst.dest,
                Step::Repeat {
                    index,
                    local,
                    indexed,
                } => {
                    let [count, start, step, _] = local.unwrap_or(bank.integer[index as usize]);
                    if count == 0 {
                        self.pc = inst.dest;
                    } else {
                        self.loops[self.depth] = Iteration {
                            start: self.pc,
                            exit: inst.dest,
                            remaining: count as u8,
                            outer: self.address,
                            step: if indexed { step } else { 0 },
                        };
                        // REP leaves an enclosing LOOP's aL visible.
                        if indexed {
                            self.address = start;
                        }
                        self.depth += 1;
                    }
                }
                Step::End => {
                    let top = &mut self.loops[self.depth - 1];
                    top.remaining -= 1;
                    if top.remaining != 0 {
                        self.pc = top.start;
                        self.address += top.step;
                    } else {
                        self.leave();
                    }
                }
                Step::Break => self.leave(),
            }
        }
        Ok(None)
    }

    fn leave(&mut self) {
        self.depth -= 1;
        self.pc = self.loops[self.depth].exit;
        self.address = self.loops[self.depth].outer;
    }
}
