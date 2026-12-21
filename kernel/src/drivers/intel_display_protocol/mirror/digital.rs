//! Cougar Point digital output selection and DP 1.1a link training.
use super::{ENABLE, Panel, ProjectionStatus, Registers, ddc};
use ProjectionStatus::{Busy, NoMonitor, ReadFailed, UnsupportedLink};

const HOTPLUG: u32 = 0xc4030;
const DETECT: u32 = 0x101010;
const EVENTS: u32 = 0x030303;
const ISR: u32 = 0xc4000;
pub(super) const TRANS_DP: u32 = 0xe1300;
pub(super) const BUFFER: u32 = 0xe4f00;
// SNB PRM vol. 3 part 3 pp. 92-93, required DP drive table. Shared by
// all PCH digital ports. Save and restore only for a native DP link.
pub(super) const DRIVE: [u32; 10] = [
    0x0100030c, 0x00b8230c, 0x06f8930c, 0x05f8e38e, 0x00b8030c, 0x0b78830c, 0x09f8d3cf, 0x01e8030c,
    0x09f863cf, 0x0ff803cf,
];

#[derive(Clone, Copy)]
pub(super) struct Port(u32);
const PORTS: [Port; 3] = [Port(0), Port(1), Port(2)];

impl Port {
    pub(super) fn dp(self) -> u32 {
        0xe4100 + self.0 * 0x100
    }
    fn tmds(self) -> u32 {
        0xe1140 + self.0 * 0x10
    }
    fn pins(self) -> u32 {
        [5, 4, 6][self.0 as usize]
    }
}

pub(super) fn writable(reg: u32) -> bool {
    reg == HOTPLUG
        || reg == TRANS_DP
        || (BUFFER..BUFFER + 40).contains(&reg) && reg % 4 == 0
        || PORTS.iter().any(|p| {
            reg == p.tmds()
                || reg == p.dp()
                || (p.dp() + 0x10..=p.dp() + 0x24).contains(&reg) && reg % 4 == 0
        })
}

#[derive(Clone, Copy)]
pub(super) enum Output {
    Vga,
    Tmds(Port, bool),
    Dp {
        port: Port,
        enhanced: bool,
        interval: u8,
    },
}

impl Output {
    pub(super) fn reg(self) -> u32 {
        match self {
            Self::Vga => super::DAC,
            Self::Tmds(port, _) => port.tmds(),
            Self::Dp { port, .. } => port.dp(),
        }
    }
    pub(super) fn status(self) -> ProjectionStatus {
        match self {
            Self::Vga => ProjectionStatus::Mirroring,
            Self::Tmds(_, true) => ProjectionStatus::Hdmi,
            Self::Tmds(_, false) => ProjectionStatus::Dvi,
            Self::Dp { .. } => ProjectionStatus::DisplayPort,
        }
    }
    pub(super) fn dp(self) -> bool {
        matches!(self, Self::Dp { .. })
    }

    pub(super) fn setup(self, r: &mut impl Registers) -> bool {
        if let Self::Dp { port, enhanced, .. } = self {
            for (i, value) in DRIVE.iter().enumerate() {
                let reg = BUFFER + i as u32 * 4;
                r.write(reg, *value);
                if r.read(reg) != *value {
                    return false;
                }
            }
            // Transcoder B, 8 bpc RGB, both syncs negative.
            let value = ENABLE | port.0 << 29 | u32::from(enhanced) << 18;
            r.write(TRANS_DP, value);
            return r.read(TRANS_DP) == value;
        }
        true
    }
}

impl<R: Registers> Panel<R> {
    fn connected(&mut self) -> Result<u32, ProjectionStatus> {
        // Sample live levels, not the boot-only Port_Detected bits. Never
        // acknowledge a pending hotplug pulse in the W1C fields.
        let old = self.regs.read(HOTPLUG) & !EVENTS;
        if old & DETECT != DETECT {
            self.regs.write(HOTPLUG, old | DETECT);
            self.regs.read(HOTPLUG);
            if !self.delay(2000) {
                self.regs.write(HOTPLUG, old);
                return Err(ReadFailed);
            }
        }
        let levels = self.regs.read(ISR) >> 21 & 7;
        if old & DETECT != DETECT {
            self.regs.write(HOTPLUG, old);
            if self.regs.read(HOTPLUG) & DETECT != old & DETECT {
                return Err(Busy);
            }
        }
        Ok(levels)
    }

    // Once the first frame has scanned out, check HPD again and make sure
    // both DP lanes stayed synchronized after leaving the training patterns.
    pub(super) fn check_link(&mut self, output: Output) -> bool {
        let port = match output {
            Output::Vga => return true,
            Output::Tmds(port, _) | Output::Dp { port, .. } => port,
        };
        if !self
            .connected()
            .is_ok_and(|levels| levels & (1 << port.0) != 0)
        {
            return false;
        }
        let mut status = [0; 3];
        !output.dp()
            || (self.dpcd_read(port, 0x202, &mut status).is_ok()
                && status[0] & 0x77 == 0x77
                && status[2] & 1 != 0)
    }

    pub(super) fn select_output(&mut self) -> Result<Output, ProjectionStatus> {
        let levels = self.connected()?;
        // A dual-mode adapter shares the port pins with native AUX. Only a
        // missing AUX responder permits the TMDS DDC probe on that port.
        for port in PORTS {
            if levels & (1 << port.0) == 0 {
                continue;
            }
            if self.regs.read(0xe1200) & ENABLE != 0 {
                return Err(Busy);
            }
            let mut caps = [0; 16];
            match self.dpcd_read(port, 0, &mut caps) {
                Err(NoMonitor) => match ddc::check(&mut self.regs, self.timeout, port.pins()) {
                    Ok(hdmi) => return Ok(Output::Tmds(port, hdmi)),
                    Err(NoMonitor) => continue,
                    Err(err) => return Err(err),
                },
                Err(error) => return Err(error),
                Ok(()) => {}
            }
            // SST, RBR, two lanes. The minimum aggregate payload is
            // 324 MB/s, comfortably above 64.8 Mpixel/s * 3 bytes.
            let interval = caps[14] & 0x7f;
            if caps[0] < 0x10 || caps[1] < 6 || !matches!(caps[2] & 31, 2 | 4) || interval > 4 {
                return Err(UnsupportedLink);
            }
            if caps[0] >= 0x11 {
                self.dpcd_write(port, 0x600, &[1])?;
                if !self.delay(1000) {
                    return Err(ReadFailed);
                }
            }
            let block = self.aux_edid(port)?;
            ddc::timing(&block, true)?;
            return Ok(Output::Dp {
                port,
                enhanced: caps[2] & 0x80 != 0,
                interval,
            });
        }
        ddc::check(&mut self.regs, self.timeout, 2)?;
        Ok(Output::Vga)
    }

    pub(super) fn enable_port(&mut self, output: Output) -> bool {
        let reg = output.reg();
        let old = self.regs.read(reg);
        let (value, mask) = match output {
            Output::Vga => (old & 0x00fe_0000 | ENABLE | 1 << 29, 7 << 29 | 0x18),
            Output::Tmds(_, hdmi) => {
                // TMDS, 8 bpc, negative syncs, no audio. Preserve lane reversal.
                let mode = 1 << 29 | (old & 0x8000) | 2 << 10 | u32::from(hdmi) << 9;
                self.regs.write(reg, mode);
                self.regs.read(reg);
                (mode | ENABLE, 7 << 29 | 7 << 26 | 0x8e58)
            }
            Output::Dp {
                port,
                enhanced,
                interval,
            } => {
                if self
                    .dpcd_write(port, 0x100, &[6, 2 | u8::from(enhanced) << 7])
                    .is_err()
                {
                    return false;
                }
                let base = ENABLE | old & 0x8000 | 1 << 19;
                let trained = self.train_dp(port, base, interval);
                // Both success and failure must exit the sink's test mode.
                if self.dpcd_write(port, 0x102, &[0]).is_err() {
                    return false;
                }
                let Some(drive) = trained else {
                    return false;
                };
                (drive | 3 << 8, ENABLE | 7 << 19 | 7 << 8 | 0x40)
            }
        };
        self.regs.write(reg, value);
        self.poll_b(|r| r.read(reg) & mask == value & mask)
    }

    fn train_dp(&mut self, port: Port, base: u32, interval: u8) -> Option<u32> {
        // One voltage/pre-emphasis pair drives both lanes. Use the higher
        // requested levels within the 800 mV and +6 dB limits.
        let mut swing = 0u8;
        let mut emphasis = 0u8;
        for pattern in 1..=2u8 {
            let mut locked = false;
            let mut repeats = 0;
            for _ in 0..if pattern == 1 { 15 } else { 6 } {
                let max_emphasis = (3 - swing).min(2);
                let lane = swing
                    | u8::from(swing == 2) << 2
                    | emphasis << 3
                    | u8::from(emphasis == max_emphasis) << 5;
                let drive = base | u32::from(swing) << 25 | u32::from(emphasis) << 22;
                let control = drive | u32::from(pattern - 1) << 8;
                self.regs.write(port.dp(), control);
                if self.regs.read(port.dp()) & (ENABLE | 0x0ff8_0700)
                    != control & (ENABLE | 0x0ff8_0700)
                {
                    return None;
                }
                self.dpcd_write(port, 0x102, &[0x20 | pattern, lane, lane])
                    .ok()?;
                if !self.delay((u64::from(interval) * 4000).max(if pattern == 1 {
                    100
                } else {
                    400
                })) {
                    return None;
                }
                let mut status = [0; 6];
                self.dpcd_read(port, 0x202, &mut status).ok()?;
                let recovered = status[0] & 0x11 == 0x11;
                if pattern == 1 {
                    if recovered {
                        locked = true;
                        break;
                    }
                    repeats += 1;
                    if swing == 2 {
                        return None;
                    }
                } else if !recovered {
                    return None;
                } else if status[0] & 0x77 == 0x77 && status[2] & 1 != 0 {
                    return Some(drive);
                }
                let request = status[4];
                let next = (request & 3).max((request >> 4) & 3).min(2);
                if swing != next {
                    repeats = 0;
                }
                if repeats >= 5 {
                    return None;
                }
                swing = next;
                emphasis = ((request >> 2) & 3).max(request >> 6).min(2).min(3 - swing);
            }
            if !locked {
                return None;
            }
        }
        None
    }
}
