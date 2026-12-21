//! D3D11 attribute addressing and primitive assembly.
use super::program::IO_REGISTERS;
use super::vertex::Format;
use core::ops::Range;

pub(super) const SLOTS: usize = 32;

pub(super) fn slots(start: u32, count: u32) -> Option<Range<usize>> {
    let end = start.checked_add(count)? as usize;
    (end <= SLOTS).then_some(start as usize..end)
}

#[derive(Clone, Copy)]
pub(super) struct Attribute {
    pub slot: usize,
    pub format: Format,
    offset: u32,
    // None selects a vertex. Some(0) holds the starting instance fixed.
    rate: Option<u32>,
}

#[derive(Default)]
pub(super) struct Attributes {
    pub entries: [Option<Attribute>; IO_REGISTERS],
    next: [u32; SLOTS],
}

impl Attributes {
    pub fn insert(
        &mut self,
        register: usize,
        format: Format,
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
        let alignment = format.bytes.min(4);
        let next = if offset == u32::MAX {
            self.next[slot].next_multiple_of(alignment)
        } else {
            offset
        };
        if next > 2048 - format.bytes || next % alignment != 0 {
            return None;
        }
        self.entries[register] = Some(Attribute {
            slot,
            format,
            offset: next,
            rate,
        });
        self.next[slot] = next + format.bytes;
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

#[derive(Clone, Copy)]
pub(super) struct Topology {
    pub vertices: usize,
    pub strip: bool,
}

impl Topology {
    pub fn from_raw(t: u32) -> Option<Self> {
        let vertices = match t {
            1 => 1,
            2 | 3 => 2,
            4 | 5 => 3,
            10 | 11 => 4,
            12 | 13 => 6,
            _ => return None,
        };
        Some(Self {
            vertices,
            strip: matches!(t, 3 | 5 | 11 | 13),
        })
    }

    pub fn interior(self) -> usize {
        match self.vertices {
            4 => 2,
            6 => 3,
            n => n,
        }
    }

    pub fn assemble<T: Copy>(self, empty: T) -> Assembly<T> {
        Assembly {
            topology: self,
            window: [empty; 8],
            used: 0,
            odd: false,
            previous: None,
        }
    }
}

pub(super) struct Assembly<T> {
    topology: Topology,
    window: [T; 8],
    used: usize,
    odd: bool,
    previous: Option<T>,
}

impl<T: Copy> Assembly<T> {
    // None finishes the strip at an index cut or at the end of the draw.
    pub fn push(
        &mut self,
        vertex: Option<T>,
        mut emit: impl FnMut(&[T]) -> Option<()>,
    ) -> Option<()> {
        let Topology { vertices, strip } = self.topology;
        let w = &mut self.window;
        if let Some(v) = vertex {
            w[self.used] = v;
            self.used += 1;
        }
        if strip && vertices == 6 {
            // A complete following pair replaces the far edge's neighbor.
            // At a cut, six or seven vertices give the same final triangle.
            if self.used == 8 || vertex.is_none() && self.used >= 6 {
                let previous = self.previous.unwrap_or(w[1]);
                let next = if self.used == 8 { w[6] } else { w[5] };
                if self.odd {
                    emit(&[w[0], w[3], w[4], next, w[2], previous])?;
                } else {
                    emit(&[w[0], previous, w[2], next, w[4], w[3]])?;
                }
                self.previous = Some(w[0]);
                w.copy_within(2..8, 0);
                self.used = 6;
                self.odd = !self.odd;
            }
        } else if self.used == vertices {
            // Preserve the leading vertex of odd strip triangles.
            if self.odd {
                emit(&[w[0], w[2], w[1]])?;
            } else {
                emit(&w[..vertices])?;
            }
            if strip {
                w.copy_within(1..vertices, 0);
                self.used -= 1;
                if vertices == 3 {
                    self.odd = !self.odd;
                }
            } else {
                self.used = 0;
            }
        }
        if vertex.is_none() {
            self.used = 0;
            self.odd = false;
            self.previous = None;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_strip_waits_for_a_complete_pair_and_forgets_cut_neighbors() {
        let mut strip = Topology::from_raw(13).unwrap().assemble(0);
        let expected = [
            [0, 1, 2, 5, 4, 3],
            [0, 1, 2, 5, 4, 3],
            [0, 1, 2, 6, 4, 3],
            [2, 5, 6, 8, 4, 0],
            [4, 2, 6, 10, 8, 7],
            [6, 9, 10, 11, 8, 4],
            [8, 8, 8, 8, 8, 8],
        ];
        let mut emitted = 0;
        let mut check = |vertices: &[u32]| {
            assert_eq!(vertices, expected[emitted]);
            emitted += 1;
            Some(())
        };
        for n in [5, 6, 0, 7, 13] {
            for i in 0..n {
                strip.push(Some(i), &mut check).unwrap();
            }
            strip.push(None, &mut check).unwrap();
        }
        for _ in 0..6 {
            strip.push(Some(8), &mut check).unwrap();
        }
        strip.push(None, &mut check).unwrap();
        assert_eq!(emitted, expected.len());
    }

    #[test]
    fn adjacency_requires_supported_topologies_and_propagates_draw_failure() {
        for t in [0, 6, 7, 8, 9, 14, 33, u32::MAX] {
            assert!(Topology::from_raw(t).is_none());
        }
        for (t, n, main) in [(10, 4, 2), (11, 4, 2), (12, 6, 3), (13, 6, 3)] {
            let topology = Topology::from_raw(t).unwrap();
            assert_eq!(topology.interior(), main);
            let mut ia = topology.assemble(0);
            for i in 0..n - 1 {
                ia.push(Some(i), |_| unreachable!()).unwrap();
            }
            let result = ia
                .push(Some(n - 1), |_| None)
                .and_then(|_| ia.push(None, |_| None));
            assert!(result.is_none());
        }
    }

    #[test]
    fn slots_and_append_follow_declaration_order() {
        assert_eq!(slots(29, 3), Some(29..32));
        assert_eq!(slots(31, 2), None);
        assert_eq!(slots(u32::MAX, 2), None);
        let mut a = Attributes::default();
        let float4 = Format::from_dxgi(2).unwrap();
        a.insert(3, float4, 30, 48, 1, 2).unwrap();
        a.insert(1, float4, 30, 0, 1, 2).unwrap();
        a.insert(2, float4, 31, u32::MAX, 0, 0).unwrap();
        a.insert(0, float4, 30, u32::MAX, 1, 2).unwrap();
        let pos = a.entries[2].unwrap();
        let color = a.entries[0].unwrap();
        assert_eq!(pos.address(4, 16, 5, 2, 3), Some(84));
        assert_eq!(color.address(12, 64, 5, 2, 3), Some(220));
        assert_eq!(color.address(0, 64, 0, u32::MAX, 2), None);
    }

    #[test]
    fn append_uses_the_next_formats_alignment_and_each_slots_cursor() {
        let mut a = Attributes::default();
        let mut add =
            |reg, format, slot| a.insert(reg, Format::from_dxgi(format)?, slot, u32::MAX, 0, 0);
        add(1, 61, 3).unwrap();
        add(0, 6, 7).unwrap();
        add(3, 54, 3).unwrap();
        add(2, 28, 3).unwrap();
        assert_eq!(
            [0, 1, 2, 3].map(|i| a.entries[i].unwrap().offset),
            [0, 0, 4, 2]
        );
        let mut a = Attributes::default();
        let half = Format::from_dxgi(54).unwrap();
        assert!(a.insert(0, half, 0, 2047, 1, 2).is_none());
        a.insert(0, half, 0, 2046, 1, 2).unwrap();
        assert!(a.insert(1, half, 0, u32::MAX, 1, 2).is_none());
        let end = a.entries[0].unwrap();
        assert_eq!(end.address(4, 2048, 0, 1, 3), Some(6146));
    }

    #[test]
    fn layout_rejects_mixed_slots_and_invalid_ranges() {
        let mut a = Attributes::default();
        let float4 = Format::from_dxgi(2).unwrap();
        a.insert(0, float4, 1, 2032, 1, 0).unwrap();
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
            assert!(a.insert(reg, float4, slot, offset, class, step).is_none());
        }
    }
}
