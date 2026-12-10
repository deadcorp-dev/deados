//! Checked xAPIC interrupt message and PCI capability geometry.
use super::resources::Extent;

pub const FIRST_VECTOR: u8 = 0x50;
pub const VECTOR_COUNT: u8 = 32;
pub const MAX_MSIX_ENTRIES: u16 = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Polarity {
    High,
    Low,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Trigger {
    Edge,
    Level,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GsiRoute {
    pub gsi: u32,
    pub polarity: Polarity,
    pub trigger: Trigger,
}
impl GsiRoute {
    pub fn isa(gsi: u32, flags: u16) -> Option<Self> {
        if flags & !15 != 0 {
            return None;
        }
        let polarity = match flags & 3 {
            0 | 1 => Polarity::High,
            3 => Polarity::Low,
            _ => return None,
        };
        let trigger = match (flags >> 2) & 3 {
            0 | 1 => Trigger::Edge,
            3 => Trigger::Level,
            _ => return None,
        };
        Some(Self {
            gsi,
            polarity,
            trigger,
        })
    }
    /// Fixed delivery, physical destination, initially masked.
    pub fn redirection(self, destination: u8, vector: u8) -> Option<(u32, u32)> {
        let _ = Message::new(destination, vector)?;
        Some((
            u32::from(vector)
                | (1 << 16)
                | if self.polarity == Polarity::Low {
                    1 << 13
                } else {
                    0
                }
                | if self.trigger == Trigger::Level {
                    1 << 15
                } else {
                    0
                },
            u32::from(destination) << 24,
        ))
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Message {
    pub address: u32,
    pub data: u16,
}
impl Message {
    /// xAPIC physical unicast destination, fixed edge-triggered delivery.
    pub fn new(destination: u8, vector: u8) -> Option<Self> {
        if destination == 0xff || !(FIRST_VECTOR..FIRST_VECTOR + VECTOR_COUNT).contains(&vector) {
            return None;
        }
        Some(Self {
            address: 0xfee0_0000 | u32::from(destination) << 12,
            data: u16::from(vector),
        })
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MsiLayout {
    pub control: u16,
    pub address_lo: u16,
    pub address_hi: Option<u16>,
    pub data: u16,
    pub mask: Option<u16>,
}
impl MsiLayout {
    pub fn new(capability: u8, flags: u16) -> Option<Self> {
        let at = u16::from(capability);
        if at < 0x40 || at & 3 != 0 || (flags >> 1) & 7 > 5 {
            return None;
        }
        let wide = flags & (1 << 7) != 0;
        let maskable = flags & (1 << 8) != 0;
        let data = at + if wide { 12 } else { 8 };
        let mask = maskable.then_some(data + 4);
        // Mask and pending registers are dwords, data is a word.
        let end = if maskable { data + 12 } else { data + 2 };
        if end > 256 {
            return None;
        }
        Some(Self {
            control: at + 2,
            address_lo: at + 4,
            address_hi: wide.then_some(at + 8),
            data,
            mask,
        })
    }
    pub fn single_control(flags: u16, enabled: bool) -> u16 {
        (flags & !0x71) | u16::from(enabled)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MsixLayout {
    pub control: u16,
    pub entries: u16,
    pub table_bar: u8,
    pub table: Extent,
    pub pba_bar: u8,
    pub pba: Extent,
}
impl MsixLayout {
    pub fn new(capability: u8, control: u16, table: u32, pba: u32) -> Option<Self> {
        let at = u16::from(capability);
        if at < 0x40 || at & 3 != 0 || at + 12 > 256 {
            return None;
        }
        let entries = (control & 0x7ff) + 1;
        if entries > MAX_MSIX_ENTRIES {
            return None;
        }
        let table_bar = (table & 7) as u8;
        let pba_bar = (pba & 7) as u8;
        if table_bar >= 6 || pba_bar >= 6 {
            return None;
        }
        let table = Extent::new(u64::from(table & !7), u64::from(entries) * 16)?;
        let pba = Extent::new(u64::from(pba & !7), u64::from(entries.div_ceil(64)) * 8)?;
        if table_bar == pba_bar && table.overlaps(pba) {
            return None;
        }
        Some(Self {
            control: at + 2,
            entries,
            table_bar,
            table,
            pba_bar,
            pba,
        })
    }
    pub fn entry(self, index: u16) -> Option<u64> {
        (index < self.entries).then(|| self.table.start + u64::from(index) * 16)
    }
    pub fn pending(self, index: u16) -> Option<(u64, u32)> {
        (index < self.entries).then(|| {
            (
                self.pba.start + u64::from(index / 32) * 4,
                1 << (index % 32),
            )
        })
    }
    pub fn fits(self, table_bytes: u64, pba_bytes: u64) -> bool {
        self.table.end <= table_bytes && self.pba.end <= pba_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_physical_delivery_and_isa_polarity() {
        assert_eq!(
            Message::new(17, 0x51),
            Some(Message {
                address: 0xfee11000,
                data: 0x51
            })
        );
        assert!(Message::new(255, 0x51).is_none());
        assert!(Message::new(1, 0x70).is_none());
        assert_eq!(
            GsiRoute::isa(9, 15).unwrap().redirection(17, 0x51),
            Some((0x1a051, 17 << 24))
        );
        assert_eq!(
            GsiRoute::isa(2, 0).unwrap().redirection(0, 0x50),
            Some((0x10050, 0))
        );
        assert!(GsiRoute::isa(10, 2).is_none());
        assert!(GsiRoute::isa(10, 8).is_none());
    }
    #[test]
    fn msi_layouts_preserve_width_and_bound_capabilities() {
        let narrow = MsiLayout::new(0x40, 0).unwrap();
        assert_eq!(narrow.address_hi, None);
        assert_eq!(narrow.data, 0x48);
        let wide = MsiLayout::new(0x50, 0x180).unwrap();
        assert_eq!(wide.address_hi, Some(0x58));
        assert_eq!(wide.data, 0x5c);
        assert_eq!(wide.mask, Some(0x60));
        assert!(MsiLayout::new(0xf8, 0x180).is_none());
        assert_eq!(MsiLayout::single_control(0x1b6, true), 0x187);
    }
    #[test]
    fn msix_bounds_pba_and_bar_conflicts() {
        let m = MsixLayout::new(0xa0, 4, 0x1001, 0x1801).unwrap();
        assert_eq!(m.entries, 5);
        assert_eq!(m.entry(4), Some(0x1040));
        assert_eq!(m.pending(4), Some((0x1800, 16)));
        assert!(!m.fits(0x104f, 0x2000));
        assert!(m.fits(0x2000, 0x2000));
        assert!(MsixLayout::new(0xa0, 4, 0x1001, 0x1021).is_none());
        assert!(MsixLayout::new(0xa0, 4, 7, 0x1000).is_none());
        assert!(MsixLayout::new(0xa0, 64, 1, 0x1001).is_none());
    }
}
