//! Prove a finite execution bound before accepting graphics loops.
//! Track only exact 32-bit words. Draw inputs and floating-point results
//! are unknown, so a varying exit can shorten a loop but cannot bound it.
use super::arithmetic::{integer, integer_mad, integer_pair, saturate};
use super::{
    BlockKind, Destination, Instruction, Modifier, Program, ShaderError, Source, TEMP_LIMIT,
};
use alloc::vec::Vec;

const STEP_LIMIT: usize = 4096;

#[derive(Clone, Copy, Default)]
struct State {
    temps: [[Option<u32>; 4]; TEMP_LIMIT],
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
        if !matches!(src.modifier, Modifier::None | Modifier::IntegerNeg) {
            return None;
        }
        let reg = src.index as usize;
        let component = ((src.swizzle >> (2 * lane)) & 3) as usize;
        let bits = match src.kind {
            0 => self.temps[reg][component],
            6 => Some(p.literals[reg][component].to_bits()),
            _ => None,
        }?;
        Some(src.modifier.apply(bits))
    }

    fn write(&mut self, p: &Program, ins: &Instruction) {
        // A swizzled read can alias either destination. Use the same
        // snapshot for every component of both results.
        let before = *self;
        for (slot, (kind, reg)) in ins.targets().enumerate() {
            if kind != Destination::Temp {
                continue;
            }
            for (i, dst) in self.temps[reg].iter_mut().enumerate() {
                if ins.mask & (1 << i) == 0 {
                    continue;
                }
                let read = |s| before.read(p, s, i);
                *dst = match ins.op {
                    35 | 82 => read(ins.src[0])
                        .zip(read(ins.src[1]))
                        .zip(read(ins.src[2]))
                        .map(|((a, b), c)| integer_mad(a, b, c)),
                    38 | 78 | 81 => read(ins.src[0]).zip(read(ins.src[1])).map(|(a, b)| {
                        let (first, second) = integer_pair(u32::from(ins.op), a, b);
                        if slot == 1 || ins.discard_first {
                            second
                        } else {
                            first
                        }
                    }),
                    40 => read(ins.src[0]).map(u32::wrapping_neg),
                    54 => read(ins.src[0]).map(|a| if ins.saturate { saturate(a) } else { a }),
                    59 => read(ins.src[0]).map(|a| !a),
                    1 | 30 | 32..=34 | 36 | 37 | 39 | 41 | 42 | 60 | 79 | 80 | 83..=85 | 87 => {
                        read(ins.src[0])
                            .zip(read(ins.src[1]))
                            .map(|(a, b)| integer(u32::from(ins.op), a, b))
                    }
                    _ => None,
                };
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Block {
    kind: BlockKind,
    // The other arm of an IF, paths waiting at CONTINUE or the
    // switch entry state before any case overwrites the selector.
    pending: Option<State>,
    // Unknown selectors merge the entry state at every label.
    target: Option<usize>,
    exits: Option<State>,
}

// The decoder has already checked block nesting, operands and writes.
// Follow the same instruction order as the quad interpreter, including
// the last pass through the loop header that breaks out of a counted loop.
pub(super) fn validate(
    p: &Program,
    vertex_limit: u32,
    max_depth: usize,
    error: &mut ShaderError,
) -> Option<()> {
    // Each pending path tracks all temporary words. Allocate only the
    // nesting depth observed by the decoder, outside the draw path.
    let mut blocks = Vec::new();
    if blocks.try_reserve_exact(max_depth).is_err() {
        *error = ShaderError::Memory;
        return None;
    }
    blocks.resize(max_depth, Block::default());
    let mut depth = 0;
    let mut live = Some(State::default());
    let mut pc = 0;
    for _ in 0..STEP_LIMIT {
        if pc == p.code.len() {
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
                let fallback = p.label(ins.next_label, None);
                let key = live.and_then(|s| s.read(p, ins.src[0], 0));
                // A draw-dependent selector can reach any label. Without
                // DEFAULT it can also bypass the switch body entirely.
                let target = key.and_then(|k| p.label(ins.next_label, Some(k)).or(fallback));
                let bypass = target.is_none() && fallback.is_none();
                blocks[depth] = Block {
                    kind: BlockKind::Switch { start: pc - 1 },
                    pending: if key.is_some() && bypass { None } else { live },
                    target,
                    exits: if bypass { live } else { None },
                };
                live = None;
                depth += 1;
            }
            6 | 10 => {
                let block = &blocks[depth - 1];
                if block.target.is_none_or(|target| target == pc - 1) {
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
                    if state.temps[c.reg as usize][c.lane as usize]? as usize >= p.input_vertices {
                        return None;
                    }
                }
                if matches!(ins.op, 19 | 20) {
                    state.emitted += 1;
                    if state.emitted > vertex_limit {
                        return None;
                    }
                }
                if ins.mask != 0 {
                    state.write(p, ins);
                }
            }
        }
    }
    (pc == p.code.len()).then_some(())
}
