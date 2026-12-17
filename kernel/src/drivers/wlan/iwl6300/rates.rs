//! Legacy mandatory rates from Supported Rates and Extended Supported Rates.
//! DVM indexes CCK first, then OFDM. IEEE values are in 500 kb/s units.
//! See Intel dvm/rs.h and dvm/commands.h in DESIGN-REFERENCES.txt.
use super::auth::IEEE;
const PLCP: [u8; 12] = [10, 20, 55, 110, 13, 15, 5, 7, 9, 11, 1, 3];

#[derive(Default, Debug, Clone, Copy, Eq, PartialEq)]
pub(super) struct Rates {
    pub(super) supported: u16,
    basic: u16,
    incompatible: bool,
}

impl Rates {
    pub(super) fn add(&mut self, values: &[u8], five: bool) {
        for &encoded in values {
            let basic = encoded & 128 != 0;
            let rate = encoded & 127;
            let valid = IEEE
                .iter()
                .position(|&n| n == rate)
                .filter(|&i| !five || i >= 4);
            let Some(index) = valid else {
                // In particular, do not treat mandatory HT/VHT membership
                // selectors as usable legacy rates.
                self.incompatible |= basic || rate == 0;
                continue;
            };
            let mask = 1 << index;
            if self.supported & mask != 0 && (self.basic & mask != 0) != basic {
                self.incompatible = true;
            }
            self.supported |= mask;
            if basic {
                self.basic |= mask;
            }
        }
    }

    // A control reply uses the highest basic rate no faster than the
    // received frame in its modulation class. Below the first basic
    // rate, permit the mandatory fallbacks (CCK and 6/12/24 Mbps OFDM).
    pub(super) fn ack_masks(self) -> [u8; 2] {
        fn mask(basic: u8, mandatory: u8) -> u8 {
            let below_first = !basic & basic.wrapping_sub(1);
            basic | (mandatory & below_first)
        }
        [
            mask((self.basic >> 4) as u8, 0x15),
            mask(self.basic as u8 & 15, 15),
        ]
    }

    pub(super) fn initial(self) -> Option<Rate> {
        if self.incompatible {
            return None;
        }
        (0..IEEE.len())
            .filter(|&i| self.basic & (1 << i) != 0)
            .min_by_key(|&i| IEEE[i])
            .map(Rate)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Rate(usize);

impl Rate {
    pub(super) fn units(self) -> u8 {
        IEEE[self.0]
    }

    pub(super) fn single_chain(self) -> u32 {
        u32::from(PLCP[self.0]) | if self.0 < 4 { 1 << 9 } else { 0 } | (1 << 14)
    }

    // One conservative initial basic rate, no aggregation, no HT.
    // The transmit policy checks the enhanced power limit for chain A.
    // Keep every data retry on that chain when sending key replies.
    pub(super) fn quality(self, slot: u8, chain_a: bool) -> [u8; 88] {
        let mut body = [0; 88];
        body[0] = slot;
        body[6..8].copy_from_slice(&[1, 3]);
        body[12..14].copy_from_slice(&4000u16.to_le_bytes());
        body[14] = 3;
        let rate = u32::from(PLCP[self.0]) | if self.0 < 4 { 1 << 9 } else { 0 };
        for (i, dst) in body[20..84].chunks_exact_mut(4).enumerate() {
            let antenna = 1u32 << (14 + if chain_a { 0 } else { i % 3 });
            dst.copy_from_slice(&(rate | antenna).to_le_bytes());
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ack_rates_preserve_basic_rates_and_fill_only_lower_fallbacks() {
        for (basic, expected) in [
            (&[0x82][..], [0x15, 1]),
            (&[0x8c][..], [1, 15]),
            (&[0x8b, 0xb0][..], [0x15, 7]),
            (&[0x84, 0x96, 0x92, 0xec][..], [0x83, 11]),
        ] {
            let mut r = Rates::default();
            r.add(basic, false);
            assert_eq!(r.ack_masks(), expected);
        }
    }

    #[test]
    fn basic_rate_selection_checks_both_elements_and_the_band() {
        let mut r = Rates::default();
        r.add(&[0x96, 18, 0x98, 0x7e], false);
        assert_eq!(r.initial().unwrap().units(), 22);
        r.add(&[0x8c], false);
        assert_eq!(r.initial().unwrap().units(), 12);
        for bad in [0, 0xff, 0xfe, 0x81, 12] {
            let mut other = r;
            other.add(&[bad], false);
            assert!(other.initial().is_none());
        }
        let mut five = Rates::default();
        five.add(&[0x82, 0x8c], true);
        assert!(five.initial().is_none());
        let mut optional = Rates::default();
        optional.add(&[2, 4, 11], false);
        assert!(optional.initial().is_none());
    }

    #[test]
    fn link_tables_use_only_one_chain_and_the_selected_basic_rate() {
        for (basic, five, word) in [(0x82, false, 0x20au32), (0x8c, true, 13), (0x98, true, 5)] {
            let mut r = Rates::default();
            r.add(&[basic], five);
            for slot in [0, 15] {
                let body = r.initial().unwrap().quality(slot, false);
                assert_eq!(
                    &body[..20],
                    &[
                        slot, 0, 0, 0, 0, 0, 1, 3, 0, 0, 0, 0, 160, 15, 3, 0, 0, 0, 0, 0
                    ]
                );
                for (n, field) in body[20..84].chunks_exact(4).enumerate() {
                    assert_eq!(
                        field,
                        (word | [0x4000, 0x8000, 0x10000][n % 3]).to_le_bytes()
                    );
                }
                assert_eq!(&body[84..], &[0; 4]);
            }
        }
    }
}
