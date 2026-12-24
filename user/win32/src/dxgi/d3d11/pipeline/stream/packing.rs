//! Resolve Shader Model 4 output signatures and pack whole primitives.
use super::program::{IO_REGISTERS, Registers, Signature};

#[repr(C)]
pub(crate) struct Entry {
    pub stream: u32,
    pub name: *const u8,
    pub index: u32,
    pub start: u8,
    pub count: u8,
    pub slot: u8,
}

const _: () = {
    let p = size_of::<usize>();
    assert!(size_of::<Entry>() == 2 * p + 8 && core::mem::offset_of!(Entry, name) == p);
    assert!(core::mem::offset_of!(Entry, slot) == 2 * p + 6);
};

#[derive(Clone, Copy, Default)]
struct Move {
    slot: u8,
    offset: u8,
    register: u8,
    lane: u8,
}

pub(crate) struct Declaration {
    pub(super) strides: [usize; 4],
    // SM4 stream output is limited to 64 components per vertex.
    moves: [Move; 64],
    count: usize,
    pub passthrough: bool,
}

impl Declaration {
    // SAFETY: every non-null name must be a terminated byte string.
    pub(crate) unsafe fn resolve(
        signature: &Signature,
        entries: &[Entry],
        strides: &[u32],
        passthrough: bool,
    ) -> Option<Self> {
        let mut result = Self {
            passthrough,
            strides: [0; 4],
            moves: [Move::default(); 64],
            count: 0,
        };
        let mut used = [0u8; IO_REGISTERS];
        let mut fields = [0; 4];
        for entry in entries {
            let slot = entry.slot as usize;
            if entry.stream != 0 || slot >= 4 || entry.count == 0 {
                return None;
            }
            fields[slot] += 1;
            let offset = result.strides[slot];
            result.strides[slot] += 4 * entry.count as usize;
            if result.strides[slot] > 256 {
                return None;
            }
            if entry.name.is_null() {
                continue;
            }
            if entry.start as usize + entry.count as usize > 4 {
                return None;
            }
            let mut name = [0u8; 32];
            for (j, b) in name.iter_mut().enumerate() {
                *b = unsafe { entry.name.add(j).read() }.to_ascii_uppercase();
                if *b == 0 {
                    break;
                }
            }
            let (reg, first, width) = signature.stream_field(name, entry.index)?;
            if entry.start + entry.count > width {
                return None;
            }
            for k in 0..entry.count {
                let lane = first + entry.start + k;
                if used[reg] & (1 << lane) != 0 {
                    return None;
                }
                used[reg] |= 1 << lane;
                *result.moves.get_mut(result.count)? = Move {
                    slot: entry.slot,
                    offset: offset as u8 + 4 * k,
                    register: reg as u8,
                    lane,
                };
                result.count += 1;
            }
        }
        let multiple = fields.iter().filter(|&&n| n != 0).count() > 1;
        if result.count == 0 || multiple && (!strides.is_empty() || fields.iter().any(|&n| n > 1)) {
            return None;
        }
        for (i, stride) in result.strides.iter_mut().enumerate() {
            if *stride == 0 {
                continue;
            }
            if let Some(&size) = strides.get(i) {
                if (size as usize) < *stride || size > 2048 || size % 4 != 0 {
                    return None;
                }
                *stride = size as usize;
            }
        }
        Some(result)
    }
}

// One stream may feed several buffers. Only a complete primitive
// updates their contents and filled sizes. An unbound slot acts full.
pub(crate) struct Writer<'a> {
    pub(super) decl: &'a Declaration,
    pub(super) targets: [Option<(&'a mut [u8], &'a mut u32)>; 4],
}
impl<'a> Writer<'a> {
    pub(crate) fn primitive(&mut self, vertices: &[Registers]) -> bool {
        for (target, &stride) in self.targets.iter().zip(&self.decl.strides) {
            if stride == 0 {
                continue;
            }
            let Some((bytes, filled)) = target else {
                return false;
            };
            if **filled as usize + vertices.len() * stride > bytes.len() {
                return false;
            }
        }
        for (i, target) in self.targets.iter_mut().enumerate() {
            let Some((bytes, filled)) = target else {
                continue;
            };
            let stride = self.decl.strides[i];
            for v in vertices {
                for m in &self.decl.moves[..self.decl.count] {
                    if m.slot as usize == i {
                        let at = **filled as usize + m.offset as usize;
                        bytes[at..at + 4].copy_from_slice(
                            &v[m.register as usize][m.lane as usize].to_le_bytes(),
                        );
                    }
                }
                **filled += stride as u32;
            }
        }
        true
    }
}
