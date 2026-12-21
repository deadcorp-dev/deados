//! HDA 1.0a sections 3.3 and 7.3. Probe without opening the microphone.
use super::{
    FORMAT, Profile,
    codec::{Bus, power},
    nodes, pcm_supported,
    playback::RING_FRAMES,
};
use deados_abi::CAPTURE_FRAMES;

pub const TAG: u8 = 2;
type Result<T> = core::result::Result<T, &'static str>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Input {
    cad: u8,
    pub adc: u8,
    pub pin: u8,
    selector: Option<u8>,
    pin_amp: Option<u8>,
    adc_amp: Option<u8>,
    power_adc: bool,
    power_pin: bool,
}

fn input_gain(bus: &mut impl Bus, cad: u8, group: u8, node: u8, caps: u32) -> Result<Option<u8>> {
    if caps & 2 == 0 {
        return Ok(None);
    }
    let source = if caps & 8 == 0 { group } else { node };
    let gain = bus.verb(cad, source, 0xf000d)?;
    let zero = gain & 127;
    if zero > (gain >> 8) & 127 {
        return Err("invalid ADC gain");
    }
    Ok(Some(zero as u8))
}

// configure() has already verified the profile, codec and subsystem.
pub fn discover(bus: &mut impl Bus, profile: Profile, present: u16) -> Result<Input> {
    let hp = profile == Profile::EliteBook;
    let cad = if hp {
        0
    } else {
        present.trailing_zeros() as u8
    };
    if cad >= 15 || present & (1 << cad) == 0 {
        return Err("no capture codec");
    }
    for group in nodes(bus.verb(cad, 0, 0xf0004)?).ok_or("no groups")? {
        if bus.verb(cad, group, 0xf0005)? & 255 != 1 {
            continue;
        }
        let range = nodes(bus.verb(cad, group, 0xf0004)?).ok_or("no widgets")?;
        for adc in range.clone() {
            if hp && adc != 0x15 {
                continue;
            }
            let caps = bus.verb(cad, adc, 0xf0009)?;
            if caps & 0xf00201 != 0x100001 || bus.verb(cad, adc, 0xf000e)? != 1 {
                continue;
            }
            let format = if caps & 0x10 != 0 { adc } else { group };
            if !pcm_supported(
                bus.verb(cad, format, 0xf000a)?,
                bus.verb(cad, format, 0xf000b)?,
            ) {
                continue;
            }
            let source = bus.verb(cad, adc, 0xf0200)? as u8;
            if !range.contains(&source) {
                continue;
            }
            let (selector, pin) = if hp {
                // IDT 92HD81B1X5. Entry four, not the external jack at zero.
                if source != 0x17
                    || bus.verb(cad, source, 0xf0009)? & 0xf00f0d != 0x300d0d
                    || bus.verb(cad, source, 0xf000e)? != 7
                    || bus.verb(cad, source, 0xf0204)? as u8 != 0x11
                    || bus.verb(cad, source, 0xf0012)? != 0x80050f00
                    || bus.verb(cad, group, 0xf000d)? != 0x00270300
                {
                    return Err("unexpected HP microphone selector");
                }
                (Some(source), 0x11)
            } else {
                (None, source)
            };
            if !range.contains(&pin) {
                continue;
            }
            let widget = bus.verb(cad, pin, 0xf0009)?;
            let config = bus.verb(cad, pin, 0xf1c00)?;
            if widget & 0xf00201 != 0x400001
                || bus.verb(cad, pin, 0xf000c)? & 32 == 0
                || config >> 30 == 1
                || !matches!((config >> 20) & 15, 8 | 10)
                || hp && (config != 0x90a60130 || widget & 0x0a != 2)
            {
                continue;
            }
            return Ok(Input {
                cad,
                adc,
                pin,
                selector,
                pin_amp: if hp {
                    Some(3)
                } else {
                    input_gain(bus, cad, group, pin, widget)?
                },
                adc_amp: input_gain(bus, cad, group, adc, caps)?,
                power_adc: caps & 0x400 != 0,
                power_pin: widget & 0x400 != 0,
            });
        }
    }
    Err("no stereo input")
}

impl Input {
    pub fn enable(self, bus: &mut impl Bus) -> Result<()> {
        let c = self.cad;
        if self.power_adc {
            power(bus, c, self.adc)?;
        }
        if self.power_pin {
            power(bus, c, self.pin)?;
        }
        if let Some(node) = self.selector {
            power(bus, c, node)?;
            bus.verb(c, node, 0x70104)?;
            if bus.verb(c, node, 0xf0100)? as u8 != 4 {
                return Err("microphone selector");
            }
            // Observed HP capture settings, both channels unmuted.
            bus.verb(c, node, 0x3b00f)?;
        }
        for (node, gain) in [(self.pin, self.pin_amp), (self.adc, self.adc_amp)] {
            if let Some(gain) = gain {
                bus.verb(c, node, 0x37000 | u32::from(gain))?;
            }
        }
        bus.verb(c, self.pin, 0x70720)?;
        bus.verb(c, self.adc, 0x20000 | u32::from(FORMAT))?;
        bus.verb(c, self.adc, 0x70600 | (u32::from(TAG) << 4))?;
        if bus.verb(c, self.pin, 0xf0700)? & 0xe0 != 0x20
            || bus.verb(c, self.adc, 0xa0000)? as u16 != FORMAT
            || bus.verb(c, self.adc, 0xf0600)? as u8 != TAG << 4
        {
            return Err("microphone readback");
        }
        Ok(())
    }

    pub fn disable(self, bus: &mut impl Bus) -> Result<()> {
        // The virtual codec has a fixed input-only pin. Its disconnect
        // point is the ADC stream tag. The IDT path must also gate the pin.
        let tag = bus.verb(self.cad, self.adc, 0x70600);
        if self.selector.is_some() {
            bus.verb(self.cad, self.pin, 0x70700)?;
        }
        tag?;
        if bus.verb(self.cad, self.adc, 0xf0600)? as u8 != 0
            || self.selector.is_some() && bus.verb(self.cad, self.pin, 0xf0700)? & 0x20 != 0
        {
            return Err("microphone still active");
        }
        Ok(())
    }
}

pub const PACKETS: usize = RING_FRAMES as usize / CAPTURE_FRAMES;
const _: () = assert!(RING_FRAMES as usize % CAPTURE_FRAMES == 0);

// LPIB counts link bytes. Leave the entire FIFO behind the cursor before
// copying a packet. Callers must reject gaps of half a revolution or more.
#[derive(Default)]
pub struct Cursor {
    last: u32,
    pub received: u64,
    pub copied: u64,
}

impl Cursor {
    pub fn advance(&mut self, bytes: u32, fifo: u16) -> Result<usize> {
        let ring = RING_FRAMES * 4;
        if bytes > ring {
            return Err("input cursor");
        }
        let delta = (bytes + ring - self.last) % ring;
        self.last = bytes;
        self.received += u64::from(delta);
        let complete = self.received.saturating_sub(u64::from(fifo) + 1) / 4;
        let packets =
            complete.checked_sub(self.copied).ok_or("input FIFO")? / CAPTURE_FRAMES as u64;
        if packets >= PACKETS as u64 {
            return Err("input overrun");
        }
        Ok(packets as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Codec {
        wrong_source: bool,
        wrong_config: bool,
        stuck_pin: bool,
        writes: usize,
        pin: u32,
        selected: u32,
        tag: u32,
        gains: [u32; 2],
    }

    impl Bus for Codec {
        fn wait_ms(&mut self, _: u64) {}
        fn verb(&mut self, cad: u8, node: u8, payload: u32) -> Result<u32> {
            assert_eq!(cad, 0);
            if payload < 0x80000 {
                self.writes += 1;
            }
            Ok(match (node, payload) {
                (0, 0xf0004) => 0x10001,
                (1, 0xf0005) => 0x101,
                (1, 0xf0004) => 0xa0019,
                (1, 0xf000a) => 0xe05e0,
                (1, 0xf000b) => 1,
                (1, 0xf000d) => 0x00270300,
                (0x15, 0xf0009) => 0x1d0541,
                (0x15, 0xf000e) => 1,
                (0x15, 0xf0200) => 0x17,
                (0x17, 0xf0009) => 0x300d0d,
                (0x17, 0xf000e) => 7,
                (0x17, 0xf0204) if self.wrong_source => 0x0c,
                (0x17, 0xf0204) => 0x0a1211,
                (0x17, 0xf0012) => 0x80050f00,
                (0x11, 0xf0009) => 0x400483,
                (0x11, 0xf1c00) if self.wrong_config => 0x04a11020,
                (0x11, 0xf1c00) => 0x90a60130,
                (0x11, 0xf000c) => 0x24,
                (0x15 | 0x17 | 0x11, 0x70500 | 0xf0500) => 0,
                (0x17, 0x70104) => {
                    self.selected = 4;
                    0
                }
                (0x17, 0xf0100) => self.selected,
                (0x17, 0x3b00f) => {
                    self.gains[0] = 15;
                    0
                }
                (0x11, 0x37003) => {
                    self.gains[1] = 3;
                    0
                }
                (0x11, 0x70720 | 0x70700) => {
                    if !self.stuck_pin {
                        self.pin = payload & 255;
                    }
                    0
                }
                (0x11, 0xf0700) => self.pin,
                (0x15, 0x20011) => 0,
                (0x15, 0xa0000) => 0x11,
                (0x15, 0x70620 | 0x70600) => {
                    self.tag = payload & 255;
                    0
                }
                (0x15, 0xf0600) => self.tag,
                _ => panic!("unexpected codec transaction {node:#x} {payload:#x}"),
            })
        }
    }

    #[test]
    fn elitebook_is_idle_until_start_and_disconnects_on_stop() {
        let mut bus = Codec::default();
        let route = discover(&mut bus, Profile::EliteBook, 0xb).unwrap();
        assert_eq!(bus.writes, 0);
        route.enable(&mut bus).unwrap();
        assert_eq!(
            (bus.selected, bus.gains, bus.pin, bus.tag),
            (4, [15, 3], 32, 32)
        );
        route.disable(&mut bus).unwrap();
        assert_eq!((bus.pin, bus.tag), (0, 0));
        route.enable(&mut bus).unwrap();
        bus.stuck_pin = true;
        assert!(route.disable(&mut bus).is_err());
        assert_eq!(bus.tag, 0);
    }

    #[test]
    fn never_select_an_unrecognized_microphone() {
        for mut bus in [
            Codec {
                wrong_source: true,
                ..Default::default()
            },
            Codec {
                wrong_config: true,
                ..Default::default()
            },
        ] {
            assert!(discover(&mut bus, Profile::EliteBook, 1).is_err());
            assert_eq!(bus.writes, 0);
        }
    }

    #[test]
    fn input_cursor_reserves_fifo_and_counts_each_period_once() {
        let mut cursor = Cursor::default();
        assert_eq!(cursor.advance(1920 + 127, 127), Ok(0));
        assert_eq!(cursor.advance(1920 + 128, 127), Ok(1));
        cursor.copied += 480;
        assert_eq!(cursor.advance(1920 + 128, 127), Ok(0));
        assert_eq!(cursor.advance(RING_FRAMES * 4, 127), Ok(PACKETS - 2));
        cursor.copied = u64::from(RING_FRAMES) - 480;
        assert_eq!(cursor.advance(0, 127), Ok(0));
        assert_eq!(cursor.advance(128, 127), Ok(1));
        assert!(cursor.advance(RING_FRAMES * 4 + 1, 127).is_err());
    }
}
