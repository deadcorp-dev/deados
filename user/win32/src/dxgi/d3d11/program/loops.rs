//! Prove a finite execution bound before accepting graphics loops.
//! Track only exact 32-bit words. Draw inputs and floating-point results
//! are unknown, so a varying exit can shorten a loop but cannot bound it.
use super::{BRANCH_LIMIT, BlockKind, Destination, Instruction, Modifier, Program, Source};

const STEP_LIMIT: usize = 4096;

pub(super) fn integer(op: u8, a: u32, b: u32) -> u32 {
    match op {
        30 => a.wrapping_add(b),
        33 => u32::from(a as i32 >= b as i32).wrapping_neg(),
        80 => u32::from(a >= b).wrapping_neg(),
        _ => unreachable!(),
    }
}

#[derive(Clone, Copy, Default)]
struct State {
    temps: [[Option<u32>; 4]; 4],
    emitted: u32,
}

// A missing state means no invocation reaches this path. At a join,
// keep a word only if every incoming path agrees on its exact value.
fn merge(dst: &mut Option<State>, src: Option<State>) {
    let Some(src) = src else { return };
    let Some(old) = dst else {
        *dst = Some(src);
        return;
    };
    for (a, b) in old
        .temps
        .iter_mut()
        .flatten()
        .zip(src.temps.iter().flatten())
    {
        if a != b {
            *a = None;
        }
    }
    old.emitted = old.emitted.max(src.emitted);
}

impl State {
    fn read(&self, p: &Program, src: Source, lane: usize) -> Option<u32> {
        if src.modifier != Modifier::None {
            return None;
        }
        let reg = src.index as usize;
        let component = ((src.swizzle >> (2 * lane)) & 3) as usize;
        match src.kind {
            0 => self.temps[reg][component],
            6 => Some(p.literals[reg][component].to_bits()),
            _ => None,
        }
    }

    fn write(&mut self, p: &Program, ins: &Instruction) {
        let reg = ins.index as usize;
        let mut next = self.temps[reg];
        for (i, dst) in next.iter_mut().enumerate() {
            if ins.mask & (1 << i) == 0 {
                continue;
            }
            let read = |s| self.read(p, s, i);
            *dst = match ins.op {
                54 => read(ins.src[0]),
                30 | 33 | 80 => read(ins.src[0])
                    .zip(read(ins.src[1]))
                    .map(|(a, b)| integer(ins.op, a, b)),
                _ => None,
            };
        }
        self.temps[reg] = next;
    }
}

#[derive(Clone, Copy, Default)]
struct Block {
    kind: BlockKind,
    // The other arm of an IF, paths waiting at CONTINUE or the
    // switch entry state before any case overwrites the selector.
    pending: Option<State>,
    labels: u32,
    exits: Option<State>,
}

// The decoder has already checked block nesting, operands and writes.
// Follow the same instruction order as the quad interpreter, including
// the last pass through the loop header that breaks out of a counted loop.
pub(super) fn validate(p: &Program, vertex_limit: u32) -> Option<()> {
    let mut blocks = [Block::default(); BRANCH_LIMIT];
    let mut depth = 0;
    let mut live = Some(State::default());
    let mut pc = 0;
    for _ in 0..STEP_LIMIT {
        if pc == p.length {
            return Some(());
        }
        let ins = &p.code[pc];
        pc += 1;
        let test = || {
            if matches!(ins.op, 2 | 7) {
                Some(true)
            } else {
                live?
                    .read(p, ins.src[0], 0)
                    .map(|v| (v != 0) == ins.test_nonzero)
            }
        };
        match ins.op {
            31 => {
                let pass = test();
                blocks[depth] = Block {
                    pending: if pass == Some(true) { None } else { live },
                    ..Block::default()
                };
                depth += 1;
                if pass == Some(false) {
                    live = None;
                }
            }
            18 => core::mem::swap(&mut live, &mut blocks[depth - 1].pending),
            21 => {
                depth -= 1;
                merge(&mut live, blocks[depth].pending);
            }
            48 => {
                blocks[depth] = Block {
                    kind: BlockKind::Loop { body: pc },
                    ..Block::default()
                };
                depth += 1;
            }
            76 => {
                let fallback = p.label(ins.switch_data, None);
                let key = live.and_then(|s| s.read(p, ins.src[0], 0));
                // A draw-dependent selector can reach any label. Without
                // DEFAULT it can also bypass the switch body entirely.
                let (labels, bypass) = if let Some(key) = key {
                    let target = p.label(ins.switch_data, Some(key)).or(fallback);
                    (target.map_or(0, |i| 1u32 << i), target.is_none())
                } else {
                    (ins.switch_data, fallback.is_none())
                };
                blocks[depth] = Block {
                    kind: BlockKind::Switch { start: pc - 1 },
                    pending: live,
                    labels,
                    exits: if bypass { live } else { None },
                };
                live = None;
                depth += 1;
            }
            6 | 10 => {
                let block = &blocks[depth - 1];
                if block.labels & (1u32 << (pc - 1)) != 0 {
                    merge(&mut live, block.pending);
                }
            }
            23 => {
                depth -= 1;
                merge(&mut live, blocks[depth].exits);
            }
            2 | 3 | 7 | 8 => {
                let pass = test();
                let block = blocks[..depth]
                    .iter_mut()
                    .rfind(|b| b.kind.accepts_jump(ins.op <= 3))?;
                if pass != Some(false) {
                    let dst = if ins.op <= 3 {
                        &mut block.exits
                    } else {
                        &mut block.pending
                    };
                    merge(dst, live);
                }
                if pass == Some(true) {
                    live = None;
                }
            }
            22 => {
                let block = &mut blocks[depth - 1];
                merge(&mut live, block.pending.take());
                if live.is_some() {
                    let BlockKind::Loop { body } = block.kind else {
                        return None;
                    };
                    pc = body;
                } else {
                    live = block.exits;
                    depth -= 1;
                }
            }
            62 => live = None,
            63 if test() == Some(true) => live = None,
            _ => {
                let Some(state) = &mut live else { continue };
                if let Some(c) = ins.vertex_index {
                    if state.temps[c.reg as usize][c.lane as usize]? >= 3 {
                        return None;
                    }
                }
                if matches!(ins.op, 19 | 20) {
                    state.emitted += 1;
                    if state.emitted > vertex_limit {
                        return None;
                    }
                }
                if ins.destination == Destination::Temp && ins.mask != 0 {
                    state.write(p, ins);
                }
            }
        }
    }
    (pc == p.length).then_some(())
}
