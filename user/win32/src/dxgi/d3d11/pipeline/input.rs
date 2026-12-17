//! Addressing of float4 attributes in a D3D11 input layout.
use core::ops::Range;

pub(super) const SLOTS: usize = 32;

pub(super) fn slots(start: u32, count: u32) -> Option<Range<usize>> {
    let end = start.checked_add(count)? as usize;
    (end <= SLOTS).then_some(start as usize..end)
}

#[derive(Clone, Copy)]
pub(super) struct Attribute {
    pub slot: usize,
    offset: u32,
    // None selects a vertex. Some(0) holds the starting instance fixed.
    rate: Option<u32>,
}

#[derive(Default)]
pub(super) struct Attributes {
    pub entries: [Option<Attribute>; 4],
    next: [u32; SLOTS],
}

impl Attributes {
    pub fn insert(
        &mut self,
        register: usize,
        slot: u32,
        offset: u32,
        class: u32,
        step: u32,
    ) -> Option<()> {
        let slot = slot as usize;
        if slot >= SLOTS || self.entries.get(register)?.is_some() {
            return None;
        }
        let rate = match class {
            0 if step == 0 => None,
            1 => Some(step),
            _ => return None,
        };
        // Descriptors need not be in shader register order. Append follows
        // the most recently declared attribute in this particular stream.
        for previous in self.entries.iter().flatten().filter(|a| a.slot == slot) {
            if previous.rate != rate {
                return None;
            }
        }
        let next = if offset == u32::MAX {
            self.next[slot]
        } else {
            offset
        };
        if next > 2032 || next % 4 != 0 {
            return None;
        }
        self.entries[register] = Some(Attribute {
            slot,
            offset: next,
            rate,
        });
        self.next[slot] = next + 16;
        Some(())
    }
}

impl Attribute {
    pub fn address(
        &self,
        offset: u32,
        stride: u32,
        vertex: usize,
        first: u32,
        instance: u32,
    ) -> Option<usize> {
        let record = match self.rate {
            None => vertex,
            Some(0) => first as usize,
            Some(step) => first.checked_add(instance / step)? as usize,
        };
        record
            .checked_mul(stride as usize)?
            .checked_add(offset as usize)?
            .checked_add(self.offset as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_and_append_follow_declaration_order() {
        assert_eq!(slots(29, 3), Some(29..32));
        assert_eq!(slots(31, 2), None);
        assert_eq!(slots(u32::MAX, 2), None);
        let mut a = Attributes::default();
        a.insert(3, 30, 48, 1, 2).unwrap();
        a.insert(1, 30, 0, 1, 2).unwrap();
        a.insert(2, 31, u32::MAX, 0, 0).unwrap();
        a.insert(0, 30, u32::MAX, 1, 2).unwrap();
        let pos = a.entries[2].unwrap();
        let color = a.entries[0].unwrap();
        assert_eq!(pos.address(4, 16, 5, 2, 3), Some(84));
        assert_eq!(color.address(12, 64, 5, 2, 3), Some(220));
        assert_eq!(color.address(0, 64, 0, u32::MAX, 2), None);
    }

    #[test]
    fn layout_rejects_mixed_slots_and_invalid_ranges() {
        let mut a = Attributes::default();
        a.insert(0, 1, 2032, 1, 0).unwrap();
        assert_eq!(a.entries[0].unwrap().address(0, 16, 9, 3, 4), Some(2080));
        for (reg, slot, offset, class, step) in [
            (0, 0, 0, 0, 0),
            (1, 1, 0, 0, 0),
            (1, 1, 0, 1, 1),
            (1, 1, u32::MAX, 1, 0),
            (1, 32, 0, 0, 0),
            (1, 2, 0, 0, 1),
            (1, 0, 2, 0, 0),
            (1, 0, 0, 2, 0),
        ] {
            assert!(a.insert(reg, slot, offset, class, step).is_none());
        }
    }
}
