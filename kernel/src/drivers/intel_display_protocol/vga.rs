//! HP 161C, Sandy Bridge rev 09 and Cougar Point. Keep LVDS on A and use
//! a separate clock, link, transcoder and DAC on B. No second framebuffer.
//! SNB PRM vol. 3 pt. 2 section 1.1.2 and pt. 3 (GMBUS, DPLL, DAC, FDI RX).
use super::{ENABLE, Panel, RUNNING, Registers, VgaStatus};
mod ddc;

const CPU: u32 = 0x61000;
const PCH: u32 = 0xe1000;
const SRC: u32 = 0x6101c;
const WM: u32 = 0x45104;
const PIPE: u32 = 0x71008;
const PLANE: u32 = 0x71180;
const OFFSET: u32 = 0x71184;
const PITCH: u32 = 0x71188;
const SURFACE: u32 = 0x7119c;
const TX: u32 = 0x61100;
const RX: u32 = 0xf100c;
const IIR: u32 = 0xf1014;
const IMR: u32 = 0xf1018;
const RX_TU: u32 = 0xf1030;
const TRANS: u32 = 0xf1008;
const CLOCK: u32 = 0xc6018;
const FP0: u32 = 0xc6048;
const FP1: u32 = 0xc604c;
const SELECT: u32 = 0xc7000;
const DAC: u32 = 0xe1100;
const ROUTE: u32 = 0x90;
const BIT_LOCK: u32 = 1 << 8;
const SYMBOL_LOCK: u32 = 1 << 9;
const TU: u32 = 63 << 25;
const LINEAR: u32 = ENABLE | 6 << 26;

// Both timing generators use VESA DMT 10h (negative H and V sync).
// 120 MHz * (5*(18+2)+(6+2))/(3+2) = 2592 MHz VCO, P1=4, P2=10.
// 64.8 MHz (-0.31% from nominal). Two 270 MHz lanes, three bytes/pixel.
const DIVISORS: u32 = 3 << 16 | 18 << 8 | 6;
const PLL: u32 = 1 << 26 | 8 << 16 | 8;
const N: u32 = 1 << 23;
const TIMINGS: [(u32, u32); 11] = [
    (0, 1343 << 16 | 1023),
    (4, 1343 << 16 | 1023),
    (8, 1183 << 16 | 1047),
    (12, 805 << 16 | 767),
    (16, 805 << 16 | 767),
    (20, 776 << 16 | 770),
    (0x28, 0),
    (0x30, TU | (N * 9 / 25)),
    (0x34, N),
    (0x40, N * 6 / 25),
    (0x44, N),
];

const CONFIG: &[u32] = &[
    WM, SRC, OFFSET, PITCH, PLANE, SURFACE, PIPE, RX_TU, IMR, FP0, FP1, CLOCK, SELECT, TRANS, DAC,
    TX, RX,
];

pub fn writable(reg: u32) -> bool {
    reg == IIR
        || ddc::writable(reg)
        || CONFIG.contains(&reg)
        || TIMINGS
            .iter()
            .any(|&(offset, _)| reg == CPU + offset || reg == PCH + offset)
}

struct Saved {
    config: [u32; CONFIG.len()],
    cpu: [u32; TIMINGS.len()],
    pch: [u32; TIMINGS.len()],
}

impl Saved {
    fn capture(r: &impl Registers) -> Self {
        Self {
            config: core::array::from_fn(|i| r.read(CONFIG[i])),
            cpu: TIMINGS.map(|(offset, _)| r.read(CPU + offset)),
            pch: TIMINGS.map(|(offset, _)| r.read(PCH + offset)),
        }
    }

    fn restore(&self, r: &mut impl Registers) {
        for (i, (offset, _)) in TIMINGS.iter().enumerate() {
            r.write(CPU + offset, self.cpu[i]);
            r.write(PCH + offset, self.pch[i]);
        }
        for (&reg, &value) in CONFIG.iter().zip(&self.config) {
            r.write(reg, value);
        }
    }
}

#[derive(Default)]
pub(super) struct Mirror {
    available: bool,
    saved: Option<Saved>,
    active: bool,
}

impl Mirror {
    pub(super) fn owns_pipe(&self) -> bool {
        self.saved.is_some()
    }
}

impl<R: Registers> Panel<R> {
    /// Called only after checking the board, GPU stepping and PCH identity.
    pub fn allow_vga(&mut self) {
        self.mirror.available =
            self.pipe == 0 && self.boot.dimensions() == (1024, 768) && self.boot.pitch() == 4096;
    }

    fn free_path(&self) -> bool {
        let r = |reg| self.regs.read(reg);
        // Keep A's reference, DPLL and shared receiver clock running.
        self.dimmed.is_none() && self.validate().is_ok() && !self.fault()
            && self.matches(self.saved)
            && r(0x44040) & 2 == 0
            && matches!((r(0xc6200) >> 9) & 3, 1 | 2)
            && r(SELECT) & 0x889 == 8
            && r(0xf0008) & RUNNING == RUNNING
            && r(0xf000c) & (ENABLE | 1 << 13 | 1 << 4) == ENABLE | 1 << 13 | 1 << 4
            && r(TRANS) & RUNNING == 0
            && r(DAC) & (ENABLE | 1 << 16) == 0
            && r(0x700c0) & 0x3f == 0 // cursor B
            && [CLOCK, PLANE, TX, RX, 0x73180, 0x68880, 0xe1300, 0x64000,
                0xe1140, 0xe1150, 0xe1160, 0xe4100, 0xe4200, 0xe4300]
                .iter().all(|&reg| r(reg) & ENABLE == 0)
    }

    pub(super) fn project(&mut self, enable: Option<bool>) -> VgaStatus {
        use VgaStatus::*;
        if !self.mirror.available {
            return Unavailable;
        }
        if self.mirror.owns_pipe() {
            if enable == Some(false) {
                return if self.stop_vga() { Off } else { StopFailed };
            }
            return if self.mirror.active {
                Mirroring
            } else {
                StopFailed
            };
        }
        if enable != Some(true) {
            return Off;
        }
        if self.confirmed != Some(self.saved) {
            return WrongMode;
        }
        if !self.free_path() {
            return Busy;
        }
        if let Err(status) = ddc::check(&mut self.regs, self.timeout) {
            return status;
        }
        if !self.free_path() {
            return Busy;
        }
        self.mirror.saved = Some(Saved::capture(&self.regs));
        if self.start_vga() {
            self.mirror.active = true;
            Mirroring
        } else if self.stop_vga() {
            LinkFailed
        } else {
            StopFailed
        }
    }

    fn poll_b(&self, check: impl Fn(&R) -> bool) -> bool {
        let start = self.regs.ticks();
        for _ in 0..2_000_000 {
            if check(&self.regs) {
                return true;
            }
            if self.regs.ticks().wrapping_sub(start) >= self.timeout {
                break;
            }
            core::hint::spin_loop();
        }
        false
    }

    fn delay(&self, us: u64) -> bool {
        let start = self.regs.ticks();
        let ticks = self.timeout.saturating_mul(us).div_ceil(50_000);
        self.poll_b(|r| r.ticks().wrapping_sub(start) >= ticks)
    }

    fn locked(&mut self, bit: u32) -> bool {
        for _ in 0..8 {
            if !self.delay(50) {
                return false;
            }
            if self.regs.read(IIR) & bit != 0 {
                self.regs.write(IIR, bit);
                return true;
            }
        }
        false
    }

    fn train(&mut self, tx: u32, rx: u32) -> bool {
        // Unmask just the two lock events, discard stale W1C indications.
        let mask = self.regs.read(IMR);
        let locks = BIT_LOCK | SYMBOL_LOCK;
        self.regs.write(IMR, mask & !locks);
        let mut ok = false;
        // SNB B-stepping 400 mV/0 dB through 800 mV/0 dB.
        for level in [0, 0x3a, 0x39, 0x38] {
            self.regs.write(IIR, locks);
            let drive = tx | ENABLE | level << 22;
            self.regs.write(TX, drive);
            self.regs.write(RX, rx | ENABLE);
            self.regs.read(RX);
            if self.locked(BIT_LOCK) {
                self.regs.write(IIR, SYMBOL_LOCK);
                self.regs.write(TX, drive | 1 << 28);
                self.regs.write(RX, rx | ENABLE | 1 << 8);
                self.regs.read(RX);
                if self.locked(SYMBOL_LOCK) {
                    self.regs.write(TX, drive | 3 << 28);
                    self.regs.write(RX, rx | ENABLE | 3 << 8);
                    self.regs.read(RX);
                    ok = self.delay(100);
                    break;
                }
            }
            self.regs.write(TX, tx);
            self.regs.write(RX, rx);
            self.regs.read(RX);
        }
        self.regs.write(IMR, mask);
        ok
    }

    fn start_vga(&mut self) -> bool {
        // Preserve the link reversal strap. Use 8 bpc and enhanced framing.
        let rx = self.regs.read(RX) & (1 << 15) | 1 << 19 | 1 << 13 | 1 << 6;
        self.regs.write(RX, rx);
        if self.regs.read(RX) & (1 << 13) == 0 || !self.delay(250) {
            return false;
        }
        let rx = rx | 1 << 4;
        self.regs.write(RX, rx);
        let tx = 1 << 19 | 1 << 18 | 1 << 14;
        self.regs.write(TX, tx);
        if self.regs.read(TX) & (1 << 14) == 0 || !self.delay(100) {
            return false;
        }

        for (offset, value) in TIMINGS {
            self.regs.write(CPU + offset, value);
        }
        self.regs.write(SRC, super::source((1024, 768)));
        self.regs.write(WM, 0x00783818); // documented multi-pipe default
        self.regs.write(PIPE, ENABLE);
        self.regs.write(OFFSET, 0);
        self.regs.write(PITCH, 4096);
        self.regs.write(PLANE, LINEAR);
        self.regs.write(SURFACE, 0);
        self.regs.write(RX_TU, TU);
        if !self.train(tx, rx) {
            return false;
        }

        self.regs.write(FP0, DIVISORS);
        self.regs.write(FP1, DIVISORS);
        self.regs.write(CLOCK, PLL);
        self.regs.read(CLOCK);
        self.regs.write(CLOCK, PLL | ENABLE);
        if self.regs.read(CLOCK) & ENABLE == 0 || !self.delay(250) {
            return false;
        }
        let select = self.regs.read(SELECT) | ROUTE;
        self.regs.write(SELECT, select);
        if self.regs.read(SELECT) != select {
            return false;
        }
        self.regs.write(CLOCK, PLL | ENABLE); // multiplier one after routing
        for (offset, value) in TIMINGS {
            self.regs.write(PCH + offset, value);
        }
        if !self.poll_b(|r| r.read(PIPE) & RUNNING == RUNNING) || !self.confirm_timing() {
            return false;
        }
        self.regs.write(TRANS, ENABLE);
        if !self.poll_b(|r| r.read(TRANS) & RUNNING == RUNNING) {
            return false;
        }
        let dac = self.regs.read(DAC) & 0x00fe_0000 | ENABLE | 1 << 29;
        self.regs.write(DAC, dac);
        self.regs.read(DAC) & (7 << 29 | 0x18) == ENABLE | 1 << 29
            && self.poll_b(|r| (400..750).contains(&(r.read(0x71000) & 0x1fff)))
            && self.poll_b(|r| (1..160).contains(&(r.read(0x71000) & 0x1fff)))
            && self.regs.read(0x711ac) == 0
            && self.regs.read(0x44040) & 3 == 0
            && self.matches(self.saved)
    }

    fn confirm_timing(&self) -> bool {
        let r = |reg| self.regs.read(reg);
        r(FP0) == DIVISORS
            && r(FP1) == DIVISORS
            && r(CLOCK) == PLL | ENABLE
            && r(SRC) == self.saved.source
            && r(PLANE) == LINEAR
            && r(PITCH) == self.saved.pitch
            && r(OFFSET) == 0
            && r(SURFACE) == 0
            && TIMINGS
                .iter()
                .all(|&(offset, value)| r(CPU + offset) == value && r(PCH + offset) == value)
    }

    fn stop_vga(&mut self) -> bool {
        self.mirror.active = false;
        self.regs.write(PLANE, 0);
        self.regs.write(SURFACE, 0);
        self.regs.write(PIPE, 0);
        if !self.poll_b(|r| r.read(PIPE) & RUNNING == 0) {
            // Even if the pipe stalls, suppress external syncs. Retain
            // the clocks and snapshot for a later explicit cleanup retry.
            self.regs.write(DAC, self.regs.read(DAC) & !ENABLE);
            return false;
        }
        for reg in [TX, RX, DAC] {
            self.regs.write(reg, self.regs.read(reg) & !ENABLE);
        }
        if [TX, RX, DAC]
            .iter()
            .any(|&reg| self.regs.read(reg) & ENABLE != 0)
        {
            return false;
        }
        self.regs.write(TRANS, 0);
        if !self.poll_b(|r| r.read(TRANS) & RUNNING == 0) {
            return false;
        }
        self.regs.write(SELECT, self.regs.read(SELECT) & !(1 << 7));
        if self.regs.read(SELECT) & (1 << 7) != 0 {
            return false;
        }
        self.regs.write(CLOCK, self.regs.read(CLOCK) & !ENABLE);
        if self.regs.read(CLOCK) & ENABLE != 0 {
            return false;
        }
        let saved = self.mirror.saved.as_ref().unwrap();
        saved.restore(&mut self.regs);
        if self.regs.read(DAC) & ENABLE != 0
            || self.regs.read(PLANE) & ENABLE != 0
            || self.regs.read(SELECT) & 0x889 != 8
        {
            return false;
        }
        self.mirror.saved = None;
        true
    }
}
