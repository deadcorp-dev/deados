use super::*;

pub(super) struct Sink {
    pub(super) extension: [u8; 128],
    pub(super) pins: u32,
    lanes: u8,
    native: bool,
    pattern: u8,
    defer: bool,
    short: bool,
    fail: u8,
    adjusted: bool,
    stopped: bool,
}
impl Default for Sink {
    fn default() -> Self {
        Self {
            extension: [0; 128],
            pins: 2,
            lanes: 4,
            native: true,
            pattern: 0,
            defer: false,
            short: false,
            fail: 0,
            adjusted: false,
            stopped: false,
        }
    }
}
impl<'a> Device<'a> {
    fn digital(panel: &'a Model, port: u32, native: bool) -> Self {
        let mut d = Device::new(panel);
        d.regs.insert(0xc4000, 1 << (21 + port));
        d.regs.insert(0xc4030, 0x040408);
        d.regs.insert(0xe4f00, 0x1234);
        d.regs.insert(0xe1300, 3 << 29);
        d.sink.native = native;
        d.sink.pins = [5, 4, 6][port as usize];
        d.edid[20] = 128;
        if !native {
            d.edid[126] = 1;
            let block = &mut d.sink.extension;
            block[..10].copy_from_slice(&[2, 3, 10, 0, 0x65, 3, 12, 0, 1, 0]);
            block[127] = block[..127].iter().copied().fold(0u8, u8::wrapping_sub);
        }
        d.checksum();
        d
    }

    pub(super) fn reply_aux(&mut self, reg: u32, control: u32) -> u32 {
        assert_eq!(
            reg,
            0xe4110 + self.read(0xc4000).trailing_zeros().saturating_sub(21) * 256
        );
        assert_eq!(control & 0xfffff, 0x5003f);
        if !self.sink.native {
            return 1 << 28;
        }
        let mut request = [0; 20];
        for (i, word) in request.chunks_exact_mut(4).enumerate() {
            word.copy_from_slice(&self.read(reg + 4 + i as u32 * 4).to_be_bytes());
        }
        let length = ((control >> 20) & 31) as usize;
        let mut response = [0; 20];
        let mut size = 1;
        match &request[..length] {
            [0x90, 0, 0, 15] => {
                if self.sink.defer {
                    self.sink.defer = false;
                    response[0] = 0x20;
                } else {
                    size = 17;
                    response[1..4].copy_from_slice(&[0x12, 10, 0x80 | self.sink.lanes]);
                }
            }
            [0x80, 6, 0, 0, 1] => {}
            [0x40, 0, 0x50] | [0x50, 0, 0x50] => {}
            [0x40, 0, 0x50, 0, 0] => {
                self.offset.set(0);
                response[0] = 0x80; // I2C DEFER, then a status update
            }
            [0x60, 0, 0x50, 0] => {}
            [0x50, 0, 0x50, 15] => {
                let i = self.offset.get();
                response[1..17].copy_from_slice(&self.edid[i..i + 16]);
                self.offset.set(i + 16);
                size = if self.sink.short { 16 } else { 17 };
            }
            [0x10, 0, 0x50] => self.sink.stopped = true,
            [0x80, 1, 0, 1, 6, 0x82] => assert!(self.sink.stopped),
            [0x80, 1, 2, 2, pat, a, b] => {
                assert_eq!(a, b);
                assert!(matches!(pat, 0x21 | 0x22));
                self.sink.pattern = pat & 3;
                let port = self.read(reg - 0x10);
                assert_eq!((port >> 8) & 7, u32::from(self.sink.pattern - 1));
                assert_eq!((port >> 25) & 7, u32::from(a & 3));
                assert_eq!((port >> 22) & 7, u32::from((a >> 3) & 3));
                self.sink.adjusted = *a == 9;
            }
            [0x90, 2, 2, 2] => {
                assert_eq!(self.sink.pattern, 0);
                assert_eq!(self.read(reg - 0x10) >> 8 & 7, 3);
                size = 4;
                if self.sink.fail != 5 {
                    response[1] = 0x77;
                    response[3] = 1;
                }
            }
            [0x90, 2, 2, 5] => {
                size = 7;
                if self.sink.pattern == 1 && !self.sink.adjusted {
                    response[5] = 0x41; // lane 0 requests swing 1, lane 1 pre-emphasis 1
                } else if self.sink.fail != 1 {
                    response[1] = 0x11;
                    if self.sink.pattern == 2 && self.sink.fail != 2 {
                        response[1] = 0x77;
                        response[3] = 1;
                    }
                }
            }
            [0x80, 1, 2, 0, 0] => self.sink.pattern = 0,
            bytes => panic!("unexpected AUX request {bytes:?}"),
        }
        for (i, word) in response.chunks_exact(4).enumerate() {
            self.regs.insert(
                reg + 4 + i as u32 * 4,
                u32::from_be_bytes(word.try_into().unwrap()),
            );
        }
        1 << 30 | size << 20
    }

    fn digital_restored(&self) {
        self.restored();
        assert_eq!(self.read(0xc4030), 0x040408);
        assert_eq!(self.read(0xe1300), 3 << 29);
        assert_eq!(self.read(0xe4f00), 0x1234);
        for reg in [0xe4100, 0xe4200, 0xe4300, 0xe1140, 0xe1150, 0xe1160] {
            assert_eq!(self.read(reg), 0);
        }
        assert!(!self.writes.iter().any(|&(reg, _)| reg == DAC));
        assert_eq!(self.sink.pattern, 0);
    }
}

#[test]
fn native_routes_train_two_lanes_and_restore_after_blanking() {
    let model = Model::new(0);
    for port in 0..3 {
        let mut d = Device::digital(&model, port, true);
        d.sink.defer = true;
        let mut p = d.probe();
        assert_eq!(p.mirror(Some(true)), DisplayPort);
        assert_eq!(p.mirror(None), DisplayPort);
        assert!(p.regs.sink.adjusted);
        assert_eq!(
            p.regs.read(0xe4100 + port * 256),
            ENABLE | 1 << 25 | 1 << 22 | 1 << 19 | 3 << 8
        );
        assert_eq!(p.regs.read(0xe1300), ENABLE | port << 29 | 1 << 18);
        assert_eq!(p.regs.read(0xc6018), 0xc4020002);
        assert_eq!(p.regs.read(0xe1040), (1 << 23) * 2 / 5);
        assert_eq!(p.regs.read(0x61040), (1 << 23) * 6 / 25);
        assert_eq!(p.regs.read(0x71188), 4096);
        assert!(p.regs.writes.iter().all(|&(reg, _)| reg != 0xc5104));
        assert_eq!(p.set_blank(true), Some(true));
        p.regs.digital_restored();
        assert_eq!(p.set_blank(false), Some(true));
        assert_eq!(p.mirror(None), Off);
    }
}

#[test]
fn hdmi_requires_vendor_block_and_uses_matching_ddc_pins() {
    let model = Model::new(0);
    for port in 0..3 {
        for hdmi in [true, false] {
            let mut d = Device::digital(&model, port, false);
            if !hdmi {
                d.edid[126] = 0;
                d.checksum();
            }
            let mut p = d.probe();
            assert_eq!(p.mirror(Some(true)), if hdmi { Hdmi } else { Dvi });
            let expected = 0xa0000800 | u32::from(hdmi) << 9;
            assert_eq!(p.regs.read(0xe1140 + port * 16), expected);
            assert_eq!(p.regs.read(0xc6018), 0xc4080008);
            assert_eq!(p.regs.read(0xe4f00), 0x1234);
            assert_eq!(p.mirror(Some(false)), Off);
            p.regs.digital_restored();
        }
    }
}

#[test]
fn unsafe_digital_probes_leave_both_pipes_alone() {
    let model = Model::new(0);
    for case in 0..6 {
        let mut d = Device::digital(&model, 0, case < 4);
        let reason = match case {
            0 => {
                d.sink.short = true;
                ReadFailed
            }
            1 => {
                d.sink.lanes = 1;
                UnsupportedLink
            }
            2 => {
                d.regs.insert(0xe4110, ENABLE);
                Busy
            }
            3 => {
                d.edid[20] = 8;
                d.checksum();
                UnsupportedTiming
            }
            4 => {
                d.sink.extension[127] ^= 1;
                ReadFailed
            }
            _ => {
                d.sink.extension[2] = 9;
                d.sink.extension[127] = d.sink.extension[127].wrapping_add(1);
                ReadFailed
            }
        };
        let mut p = d.probe();
        assert_eq!(p.mirror(Some(true)), reason);
        if case == 0 {
            assert!(p.regs.sink.stopped);
        }
        assert!(p.regs.writes.iter().all(|&(reg, _)| reg != 0x71008));
        p.regs.digital_restored();
    }
}

#[test]
fn failed_training_or_output_enable_unwinds_and_allows_retry() {
    let model = Model::new(0);
    for case in 1..=5 {
        let mut d = Device::digital(&model, 1, case != 4);
        d.sink.fail = case;
        d.stuck = match case {
            3 => Some(0xe1300),
            4 => Some(0xe1150),
            _ => None,
        };
        let mut p = d.probe();
        assert_eq!(p.mirror(Some(true)), LinkFailed);
        p.regs.digital_restored();
        p.regs.stuck = None;
        p.regs.sink.fail = 0;
        assert_eq!(
            p.mirror(Some(true)),
            if case == 4 { Hdmi } else { DisplayPort }
        );
        assert_eq!(p.mirror(Some(false)), Off);
        p.regs.digital_restored();
    }
}
