extern crate std;
mod digital;

use super::*;
use deados_abi::ProjectionStatus::*;
use std::{collections::BTreeMap, vec::Vec};

const BUS: u32 = 0xc5108;
const DAC: u32 = 0xe1100;
const SELECT: u32 = 0xc7000;

struct Device<'a> {
    panel: &'a Model,
    regs: BTreeMap<u32, u32>,
    writes: Vec<(u32, u32)>,
    edid: [u8; 128],
    sink: digital::Sink,
    offset: Cell<usize>,
    acquired: Cell<bool>,
    line: Cell<u32>,
    reply: u32,
    locks: u32,
    stuck: Option<u32>,
}

impl<'a> Device<'a> {
    fn new(panel: &'a Model) -> Self {
        let mut d = Self {
            panel,
            regs: BTreeMap::from([
                (0xc5100, 3),
                (0xc4030, 0x101010),
                (0xc6200, 0x400),
                (SELECT, 8),
                (0xf0008, RUNNING),
                (0xf000c, ENABLE | 0x2010),
                (0xf1018, 0xffff),
                (0xf1014, 0x300),
                (0xc6048, 0x1234),
                (0x61000, 15),
                (0xe1000, 30),
                (DAC, 0x880000),
            ]),
            writes: Vec::new(),
            edid: [0; 128],
            sink: digital::Sink::default(),
            offset: Cell::new(0),
            acquired: Cell::new(false),
            line: Cell::new(0),
            reply: 1 << 11,
            locks: 0x300,
            stuck: None,
        };
        d.edid[1..7].fill(255);
        d.edid[18] = 1;
        d.edid[19] = 3;
        d.edid[20] = 8;
        d.edid[36] = 8;
        d.checksum();
        d
    }
    fn checksum(&mut self) {
        self.edid[127] = self.edid[..127].iter().copied().fold(0u8, u8::wrapping_sub);
    }
    fn probe(self) -> Panel<Self> {
        let mut p = Panel::probe(self, firmware(), STOLEN, 1_000_000).unwrap();
        p.allow_mirror();
        p
    }
    fn restored(&self) {
        assert_eq!(self.read(DAC), 0x880000);
        assert_eq!(self.read(SELECT), 8);
        assert_eq!(self.read(0xf1018), 0xffff);
        assert_eq!(self.read(0xc6048), 0x1234);
        assert_eq!(self.read(0x61000), 15);
        assert_eq!(self.read(0xe1000), 30);
        assert_eq!(self.read(0xc5100), 3);
        assert!(!self.acquired.get());
        for reg in [0x71008, 0x71180, 0x61100, 0xf100c, 0xf1008, 0xc6018] {
            assert_eq!(self.read(reg), 0);
        }
    }
}

impl Registers for Device<'_> {
    fn ticks(&self) -> u64 {
        self.panel.ticks()
    }
    fn read(&self, reg: u32) -> u32 {
        if reg == BUS {
            let mine = u32::from(self.acquired.replace(true)) << 15;
            return mine
                | if self.read(0xc5104) != 0 && self.offset.get() < 128 {
                    self.reply | 1 << 9
                } else {
                    0
                };
        }
        if reg == 0xc510c {
            let i = self.offset.get();
            self.offset.set(i + 4);
            let block = if self.read(0xc5104) & 0x8000 != 0 {
                &self.sink.extension
            } else {
                &self.edid
            };
            return u32::from_le_bytes(block[i..i + 4].try_into().unwrap());
        }
        if reg == 0x71000 && self.stuck != Some(reg) {
            self.line.set((self.line.get() + 1) % 806);
            return self.line.get();
        }
        self.regs
            .get(&reg)
            .copied()
            .unwrap_or_else(|| self.panel.read(reg))
    }
    fn write(&mut self, reg: u32, mut value: u32) {
        if matches!(reg, CPU_DUTY | PCH_PERIOD_DUTY) {
            self.panel.write(reg, value);
            return;
        }
        assert!(super::super::mirror::writable(reg));
        assert!(!matches!(
            reg,
            LVDS | PIPE | PLANE | SURFACE | PITCH | SOURCE | 0xf0008 | 0xc6014 | 0xf000c
        ));
        self.writes.push((reg, value));
        if self.stuck == Some(reg) {
            return;
        }
        match reg {
            BUS => {
                assert_eq!(value, 1 << 15);
                assert!(self.acquired.replace(false));
                return;
            }
            0xc5104 if value & (1 << 30) != 0 => {
                assert_eq!(self.read(0xc5100), self.sink.pins);
                assert_eq!(value & !0x8000, 0x6e80_00a1);
                self.offset.set(0);
            }
            0xe4110 | 0xe4210 | 0xe4310 if value & ENABLE != 0 => {
                value = self.reply_aux(reg, value);
            }
            0xf1014 => value = self.read(reg) & !value,
            0xf100c if value & ENABLE != 0 => {
                let pattern = value >> 8 & 3;
                assert_eq!(self.read(0x61100) >> 28 & 3, pattern);
                if pattern < 2 {
                    let lock = (0x100 << pattern) & self.locks & !self.read(0xf1018);
                    self.regs.insert(0xf1014, lock);
                }
            }
            0x71008 | 0xf1008 if value & ENABLE != 0 => value |= RUNNING,
            DAC if value & ENABLE != 0 => {
                assert_eq!(self.read(0xf1008), RUNNING);
                assert_eq!(self.read(0x71008), RUNNING);
                assert_eq!(self.read(SELECT), 0x98);
            }
            _ => {}
        }
        self.regs.insert(reg, value);
    }
}

#[test]
fn no_monitor_bad_edid_and_busy_bus_never_start_scanout() {
    for case in 0..8 {
        let model = Model::new(0);
        let mut d = Device::new(&model);
        let expected = match case {
            0 => {
                d.reply = 1 << 10;
                NoMonitor
            }
            1 => {
                d.edid[127] ^= 1;
                ReadFailed
            }
            2 => {
                d.edid[36] = 0;
                d.checksum();
                UnsupportedTiming
            }
            3 => {
                d.edid[20] = 128;
                d.checksum();
                UnsupportedTiming
            }
            4 => {
                d.reply = 0;
                ReadFailed
            }
            5 => {
                d.acquired.set(true);
                Busy
            }
            6 => {
                d.edid[20] = 0;
                d.checksum();
                UnsupportedTiming
            }
            _ => {
                d.regs.insert(0xc5110, 1);
                Busy
            }
        };
        let mut p = d.probe();
        assert_eq!(p.mirror(Some(true)), expected);
        assert_eq!(p.mirror(None), Off);
        assert!(
            p.regs
                .writes
                .iter()
                .all(|&(reg, _)| (0xc5100..=BUS).contains(&reg))
        );
        if case == 5 {
            assert!(p.regs.writes.is_empty() && p.regs.acquired.get());
        } else {
            p.regs.restored();
        }
    }
}

#[test]
fn refuse_an_owned_path_or_a_different_pitch_before_ddc() {
    let model = Model::new(0);
    for (reg, value) in [
        (0xc6018, ENABLE),
        (SELECT, 9),
        (DAC, ENABLE),
        (0xc6200, 0),
        (0x71180, ENABLE),
    ] {
        let mut p = Device::new(&model).probe();
        p.regs.regs.insert(reg, value);
        assert_eq!(p.mirror(Some(true)), Busy);
        assert!(p.regs.writes.is_empty());
    }
    let mut p = Device::new(&model).probe();
    p.confirmed = None;
    assert_eq!(p.mirror(Some(true)), WrongMode);
    assert!(p.regs.writes.is_empty());
    let other = Model::new(0x1000);
    let mut second = other.probe().unwrap();
    second.allow_mirror();
    assert_eq!(second.mirror(Some(true)), Unavailable);
    assert_eq!(other.writes.get(), 0);
}

#[test]
fn mirror_shares_the_boot_plane_and_stops_on_blank_or_shutdown() {
    let model = Model::new(0);
    let mut p = Device::new(&model).probe();
    assert_eq!(p.mirror(None), Off);
    assert!(p.regs.writes.is_empty());
    assert_eq!(p.mirror(Some(true)), Mirroring);
    assert_eq!(p.regs.read(DAC), 0xa0880000);
    assert_eq!(p.regs.read(0x71188), 4096);
    assert_eq!(p.regs.read(0x7119c), 0);
    assert_eq!(p.regs.read(0x61000), 1343 << 16 | 1023);
    assert_eq!(p.regs.read(0xe100c), 805 << 16 | 767);
    assert_eq!(p.regs.read(0xc6048), 0x31206);
    assert_eq!(p.set_blank(true), Some(true));
    p.regs.restored();
    assert_eq!(p.set_blank(false), Some(true));
    assert_eq!(p.mirror(None), Off);
    let mut head = Head::start(p, firmware()).unwrap();
    assert_eq!(head.mirror(Some(true)), Mirroring);
    assert!(!head.switch(PANEL));
    assert_eq!(head.mirror(None), Mirroring);
    assert!(head.stop());
    assert_eq!(head.mirror(None), Unavailable);
}

#[test]
fn missing_lock_ignored_writes_and_stopped_scanline_roll_back() {
    for (locks, stuck) in [
        (0, None),
        (0x100, None),
        (0x300, Some(0xc6018)),
        (0x300, Some(0xe1000)),
        (0x300, Some(0xf1008)),
        (0x300, Some(0x71000)),
    ] {
        let model = Model::new(0);
        let mut p = Device::new(&model).probe();
        p.regs.locks = locks;
        p.regs.stuck = stuck;
        assert_eq!(p.mirror(Some(true)), LinkFailed);
        p.regs.restored();
        p.regs.stuck = None;
        p.regs.locks = 0x300;
        assert_eq!(p.mirror(Some(true)), Mirroring);
        assert_eq!(p.mirror(Some(false)), Off);
        p.regs.restored();
    }
}

#[test]
fn failed_stop_keeps_ownership_until_retry() {
    let model = Model::new(0);
    let mut p = Device::new(&model).probe();
    assert_eq!(p.mirror(Some(true)), Mirroring);
    p.regs.stuck = Some(0x71008);
    assert_eq!(p.mirror(Some(false)), StopFailed);
    assert_eq!(p.regs.read(DAC) & ENABLE, 0);
    assert_eq!(p.mirror(None), StopFailed);
    p.regs.stuck = None;
    assert_eq!(p.mirror(Some(false)), Off);
    p.regs.restored();
}
