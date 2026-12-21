//! Standard Intel HDA codec verbs. Only issue routing writes after checking
//! the function group, pin capability, direct DAC and supported PCM format.
use super::{self as wire, Profile, Route};

type Result<T> = core::result::Result<T, &'static str>;

pub trait Bus {
    fn verb(&mut self, cad: u8, node: u8, payload: u32) -> Result<u32>;
    fn wait_ms(&mut self, ms: u64);
}

pub(super) fn power(bus: &mut impl Bus, cad: u8, node: u8) -> Result<()> {
    bus.verb(cad, node, 0x70500)?;
    for _ in 0..100 {
        if bus.verb(cad, node, 0xf0500)? & 0x1ff == 0 {
            return Ok(());
        }
        bus.wait_ms(1);
    }
    Err("codec D0")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Outputs {
    pub active: Route,
    alternate: Option<Route>,
}

// HDA 7.3.3, Pin Widget Control. Verify the old output is disconnected
// before enabling the other pin. Never fall back to speakers on a fault.
fn set_pin(bus: &mut impl Bus, cad: u8, route: Route, on: bool) -> Result<()> {
    let bits = if !on {
        0
    } else if route.headphone {
        0xc0
    } else {
        0x40
    };
    bus.verb(cad, route.pin, 0x70700 | bits)?;
    if bus.verb(cad, route.pin, 0xf0700)? & 0xc0 != bits {
        return Err("pin enable readback");
    }
    Ok(())
}

fn plugged(bus: &mut impl Bus) -> Result<bool> {
    // The EliteBook codec debounces Presence Detect. No impedance trigger.
    Ok(bus.verb(0, 0x0b, 0xf0900)? & (1 << 31) != 0)
}

impl Outputs {
    pub fn switchable(&self) -> bool {
        self.alternate.is_some()
    }

    pub fn poll(&mut self, bus: &mut impl Bus) -> Result<bool> {
        let Some(next) = self.alternate else {
            return Ok(false);
        };
        if plugged(bus)? == self.active.headphone {
            return Ok(false);
        }
        set_pin(bus, 0, self.active, false)?;
        set_pin(bus, 0, next, true)?;
        self.alternate = Some(self.active);
        self.active = next;
        Ok(true)
    }
}

pub fn configure(bus: &mut impl Bus, profile: Profile, present: u16) -> Result<Outputs> {
    if present & 0x7fff == 0 {
        return Err("no codec");
    }
    let cad = match profile {
        Profile::EliteBook if present & 1 == 0 => return Err("analog codec missing"),
        Profile::EliteBook => 0,
        Profile::Virtual => present.trailing_zeros() as u8,
    };
    let vendor = bus.verb(cad, 0, 0xf0000)?;
    if vendor == 0
        || vendor == u32::MAX
        || profile == Profile::EliteBook && vendor != wire::IDT_CODEC
    {
        return Err("codec identity");
    }
    let groups = wire::nodes(bus.verb(cad, 0, 0xf0004)?).ok_or("codec groups")?;
    for group in groups {
        if bus.verb(cad, group, 0xf0005)? & 255 != 1 {
            continue;
        }
        if profile == Profile::EliteBook {
            if bus.verb(cad, group, 0xf2000)? != wire::HP_CODEC {
                return Err("codec subsystem");
            }
            power(bus, cad, group)?;
        }
        let nodes = wire::nodes(bus.verb(cad, group, 0xf0004)?).ok_or("codec nodes")?;
        let mut headphone = None;
        for pin in nodes.clone() {
            if profile == Profile::EliteBook && !matches!(pin, 0x0b | 0x0d) {
                continue;
            }
            let widget = bus.verb(cad, pin, 0xf0009)?;
            if widget >> 20 & 15 != 4 || widget & 0x201 != 1 {
                continue;
            }
            let caps = bus.verb(cad, pin, 0xf000c)?;
            let config = bus.verb(cad, pin, 0xf1c00)?;
            let count = bus.verb(cad, pin, 0xf000e)?;
            if !(1..=4).contains(&count) {
                continue;
            }
            let list = bus.verb(cad, pin, 0xf0200)?.to_le_bytes();
            let Some(route) = wire::route(profile, pin, config, caps, &list[..count as usize])
            else {
                continue;
            };
            let dac = route.dac;
            if !nodes.contains(&dac) {
                return Err("DAC outside group");
            }
            let output = bus.verb(cad, dac, 0xf0009)?;
            if output >> 20 & 15 != 0 || output & 0x201 != 1 {
                return Err("not an analog stereo DAC");
            }
            let format_node = if output & 0x10 != 0 { dac } else { group };
            let pcm = bus.verb(cad, format_node, 0xf000a)?;
            let formats = bus.verb(cad, format_node, 0xf000b)?;
            if !wire::pcm_supported(pcm, formats) {
                return Err("48 kHz stereo PCM unavailable");
            }
            if output & 0x400 != 0 {
                power(bus, cad, dac)?;
            }
            if widget & 0x400 != 0 {
                power(bus, cad, pin)?;
            }
            if profile == Profile::EliteBook {
                set_pin(bus, cad, route, false)?;
            }
            if count > 1 {
                bus.verb(cad, pin, 0x70100 | u32::from(route.select))?;
                if bus.verb(cad, pin, 0xf0100)? as u8 != route.select {
                    return Err("connection select");
                }
            }
            bus.verb(cad, dac, 0x20000 | u32::from(wire::FORMAT))?;
            bus.verb(cad, dac, 0x70600 | (u32::from(wire::TAG) << 4))?;
            for (id, bits) in [(dac, output), (pin, widget)] {
                if bits & 4 != 0 {
                    let amp = if bits & 8 != 0 { id } else { group };
                    let gain = wire::gain(bus.verb(cad, amp, 0xf0012)?).ok_or("output gain")?;
                    bus.verb(cad, id, 0x3b000 | u32::from(gain))?;
                }
            }
            if caps & 0x10000 != 0 {
                let old = bus.verb(cad, pin, 0xf0c00)? & 7;
                bus.verb(cad, pin, 0x70c02 | old)?;
                if bus.verb(cad, pin, 0xf0c00)? & 2 == 0 {
                    return Err("EAPD disabled");
                }
            }
            if bus.verb(cad, dac, 0xa0000)? as u16 != wire::FORMAT
                || bus.verb(cad, dac, 0xf0600)? as u8 != wire::TAG << 4
            {
                return Err("codec route readback");
            }
            // Both HP DACs consume the same stereo stream. Switching only
            // changes pin gates, so queued frames and the DMA cursor survive.
            if route.headphone {
                headphone = Some(route);
                continue;
            }
            let mut outputs = Outputs {
                active: route,
                alternate: headphone,
            };
            if profile == Profile::EliteBook {
                let jack = headphone.ok_or("HP headphone route")?;
                if plugged(bus)? {
                    outputs.active = jack;
                    outputs.alternate = Some(route);
                }
            }
            set_pin(bus, cad, outputs.active, true)?;
            return Ok(outputs);
        }
    }
    Err("no direct output route")
}

#[cfg(test)]
mod tests {
    use super::*;
    // HP 8460p observed node descriptors. Emulate the standard control
    // responses and check destination IDs, ordering and written values.
    #[derive(Default)]
    struct EliteBook {
        plugged: bool,
        wrong_board: bool,
        asleep: bool,
        bad_gain: bool,
        writes: u32,
        pins: [u32; 2],
        eapd: [u32; 2],
        setup: [usize; 2],
        stuck: bool,
        sense_error: bool,
        bad_headphone: bool,
        waits: u32,
    }
    impl Bus for EliteBook {
        fn wait_ms(&mut self, ms: u64) {
            self.waits += ms as u32;
        }
        fn verb(&mut self, cad: u8, node: u8, payload: u32) -> Result<u32> {
            assert_eq!(cad, 0, "modem and HDMI must remain untouched");
            let index = usize::from(matches!(node, 0xb | 0x14));
            let (pin, dac, selector) = [(0x0d, 0x13, 0), (0x0b, 0x14, 1)][index];
            Ok(match (node, payload) {
                (0, 0xf0000) => 0x111d7605,
                (0, 0xf0004) => 0x10001,
                (1, 0xf0005) => 0x101,
                (1, 0xf2000) => {
                    if self.wrong_board {
                        0
                    } else {
                        0x103c3587
                    }
                }
                (1, 0xf0004) => 0xa0019,
                (1, 0xf000a) => 0xe05e0,
                (1, 0xf000b) => 1,
                (1, 0xf0012) => {
                    if self.bad_gain {
                        0x8002017f
                    } else {
                        0x80027f7f
                    }
                }
                (0xb, 0xf0900) if self.sense_error => return Err("sense failed"),
                (0xb, 0xf0900) => u32::from(self.plugged) << 31,
                (0xa..=0xd, 0xf0009) => {
                    [0x400583, 0x400581, 0x400583, 0x400501][node as usize - 10]
                }
                (0xa..=0xd, 0xf000c) => [0x1173c, 0x1001c, 0x11734, 0x10050][node as usize - 10],
                (0xa..=0xd, 0xf1c00) => {
                    [0x40f000f0, 0x0421401f, 0x04a11020, 0x90170110][node as usize - 10]
                }
                (0xa..=0xd, 0xf000e) => 3,
                (0xb, 0xf0200) if self.bad_headphone => 0x001c1513,
                (0xa..=0xd, 0xf0200) => 0x001c1413,
                (n, 0xf0009) if n == dac => 0xd0c05,
                (n, 0xf0500) if n == 1 || n == pin || n == dac => {
                    if self.asleep {
                        0x30
                    } else {
                        0
                    }
                }
                (n, 0xf0100) if n == pin => selector,
                (n, 0xf0c00) if n == pin => self.eapd[index],
                (n, 0xf0700) if n == pin => self.pins[index],
                (n, 0xa0000) if n == dac => 0x11,
                (n, 0xf0600) if n == dac => 0x10,
                (1, 0x70500) => {
                    assert_eq!(self.writes, 0);
                    self.writes += 1;
                    0
                }
                (n, 0x70700 | 0x70740 | 0x707c0) if n == pin => {
                    let bits = payload & 255;
                    if bits != 0 {
                        assert_eq!(bits, [0x40, 0xc0][index]);
                        assert_eq!(self.pins[1 - index], 0);
                        assert_eq!(self.eapd, [2, 2]);
                    } else {
                        assert!(matches!(self.setup[index], 2 | 7));
                    }
                    if !self.stuck {
                        self.pins[index] = bits;
                    }
                    self.writes += 1;
                    0
                }
                write => {
                    let expected = [
                        (dac, 0x70500),
                        (pin, 0x70500),
                        (pin, 0x70100 | selector),
                        (dac, 0x20011),
                        (dac, 0x70610),
                        (dac, 0x3b06f),
                        (pin, 0x70c02),
                    ];
                    assert_eq!(expected[self.setup[index]], write);
                    self.setup[index] += 1;
                    if payload == 0x70c02 {
                        self.eapd[index] = 2;
                    }
                    self.writes += 1;
                    0
                }
            })
        }
    }

    #[test]
    fn hp_speaker_and_inserted_jack_follow_distinct_paths() {
        for plugged in [false, true] {
            let mut device = EliteBook {
                plugged,
                ..Default::default()
            };
            let mut outputs = configure(&mut device, Profile::EliteBook, 0xb).unwrap();
            assert_eq!(device.writes, 18);
            for present in [plugged, !plugged, !plugged, plugged] {
                let changed = device.plugged != present;
                let before = device.writes;
                device.plugged = present;
                assert_eq!(outputs.poll(&mut device), Ok(changed));
                assert_eq!(device.writes - before, if changed { 2 } else { 0 });
                assert_eq!(outputs.active.headphone, present);
                assert_eq!(device.pins, if present { [0, 0xc0] } else { [0x40, 0] });
            }
        }
    }

    #[test]
    fn no_second_output_if_sense_or_pin_control_fails() {
        let mut device = EliteBook {
            plugged: true,
            ..Default::default()
        };
        let mut outputs = configure(&mut device, Profile::EliteBook, 1).unwrap();
        device.plugged = false;
        device.sense_error = true;
        assert_eq!(outputs.poll(&mut device), Err("sense failed"));
        assert_eq!(device.writes, 18);
        device.sense_error = false;
        device.stuck = true;
        assert_eq!(outputs.poll(&mut device), Err("pin enable readback"));
        assert_eq!(device.pins, [0, 0xc0]);
        assert_eq!(device.writes, 19);
        let mut device = EliteBook {
            bad_headphone: true,
            ..Default::default()
        };
        assert_eq!(
            configure(&mut device, Profile::EliteBook, 1),
            Err("HP headphone route")
        );
        assert_eq!(device.pins, [0, 0]);
    }

    #[test]
    fn reject_other_board_stuck_power_and_invalid_gain_before_enabling_output() {
        let mut device = EliteBook {
            wrong_board: true,
            ..Default::default()
        };
        assert_eq!(
            configure(&mut device, Profile::EliteBook, 0xa),
            Err("analog codec missing")
        );
        assert_eq!(
            configure(&mut device, Profile::EliteBook, 0xb),
            Err("codec subsystem")
        );
        assert_eq!(device.writes, 0);
        let mut device = EliteBook {
            asleep: true,
            ..Default::default()
        };
        assert_eq!(
            configure(&mut device, Profile::EliteBook, 0xb),
            Err("codec D0")
        );
        assert_eq!((device.writes, device.waits), (1, 100));
        let mut device = EliteBook {
            bad_gain: true,
            ..Default::default()
        };
        assert_eq!(
            configure(&mut device, Profile::EliteBook, 0xb),
            Err("output gain")
        );
        assert_eq!(device.writes, 7);
    }
}
