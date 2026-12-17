//! Link structured jumps at shader creation. A temporary component can
//! be read after a merge only if both incoming paths have written it.
use super::{Compute, Declarations, Step, Tokens, Written};

#[derive(Clone, Copy)]
enum Block {
    If {
        start: usize,
        entry: Written,
        alternative: Option<(usize, Written)>,
    },
    Loop {
        start: usize,
        entry: Written,
    },
}

#[derive(Default)]
pub(super) struct Control {
    blocks: [Option<Block>; 8],
    depth: usize,
}

impl Control {
    pub fn empty(&self) -> bool {
        self.depth == 0
    }

    fn push(&mut self, block: Block) -> Option<()> {
        *self.blocks.get_mut(self.depth)? = Some(block);
        self.depth += 1;
        Some(())
    }

    fn pop(&mut self) -> Option<Block> {
        self.depth = self.depth.checked_sub(1)?;
        self.blocks[self.depth].take()
    }

    pub fn decode(
        &mut self,
        p: &mut Compute,
        d: &mut Declarations,
        step: &mut Step,
        args: &mut Tokens,
    ) -> Option<()> {
        if matches!(step.opcode, 3 | 31) {
            step.args[0] = d.operand(args, &p.constants, 1, true, super::SourceKind::Bits)?;
        }
        let here = p.steps.len();
        match step.opcode {
            31 => self.push(Block::If {
                start: here,
                entry: d.written,
                alternative: None,
            })?,
            18 => {
                let Block::If {
                    start,
                    entry,
                    alternative: None,
                } = self.pop()?
                else {
                    return None;
                };
                p.steps[start].target = here + 1;
                self.push(Block::If {
                    start,
                    entry,
                    alternative: Some((here, d.written)),
                })?;
                d.written = entry;
            }
            21 => {
                let Block::If {
                    start,
                    entry,
                    alternative,
                } = self.pop()?
                else {
                    return None;
                };
                let (jump, other) = alternative.unwrap_or((start, entry));
                p.steps[jump].target = here + 1;
                for (mask, incoming) in d.written.iter_mut().zip(other) {
                    *mask &= incoming;
                }
            }
            48 => self.push(Block::Loop {
                start: here,
                entry: d.written,
            })?,
            2 | 3 => {
                // Mark the enclosing loop. ENDLOOP patches each of its
                // breaks, leaving breaks in already linked inner loops alone.
                step.target =
                    self.blocks[..self.depth]
                        .iter()
                        .rev()
                        .find_map(|block| match block {
                            Some(Block::Loop { start, .. }) => Some(*start),
                            _ => None,
                        })?;
            }
            22 => {
                let Block::Loop { start, entry } = self.pop()? else {
                    return None;
                };
                let mut exit = false;
                for instr in &mut p.steps[start + 1..here] {
                    if matches!(instr.opcode, 2 | 3) && instr.target == start {
                        instr.target = here + 1;
                        exit = true;
                    }
                }
                if !exit {
                    return None;
                }
                step.target = start + 1;
                // A break can bypass writes anywhere in the body.
                d.written = entry;
            }
            // Only top-level rendezvous are supported. Each phase must
            // finish for all lanes before any enter the following phase.
            190 if self.empty() => {}
            _ => return None,
        }
        Some(())
    }
}
