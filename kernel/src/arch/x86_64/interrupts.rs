//! Legacy PIC routing and deferred device IRQ ownership. PCI INT_LINE is
//! only a firmware hint; no driver may arm it without a proven route.
//! Timer IRQ0 and cascade IRQ2 are reserved, other lines are exclusive.
use super::{in8, out8};
use core::{
    arch::asm,
    sync::atomic::{AtomicU8, AtomicU32, Ordering},
};

#[unsafe(no_mangle)]
static legacy_irq_pending: AtomicU32 = AtomicU32::new(0);
static CLAIMED: AtomicU32 = AtomicU32::new(5);
/// Nonzero while the PIC passes the timer. `user_restore` opens the line for
/// the scheduling tick, and then it stays open: the kernel runs with IF clear
/// outside `idle`. Port accesses are slow, above all in a virtual machine.
#[unsafe(no_mangle)]
static timer_line_open: AtomicU8 = AtomicU8::new(0);

pub(super) unsafe fn initialize() {
    unsafe {
        for (port, value) in [
            (0x20, 0x11),
            (0xa0, 0x11),
            // ICW2: IRQ0-7 at 0x30, IRQ8-15 at 0x38. 0x20-0x2f stays clear
            // for the NT user-callable vectors (see faults.S).
            (0x21, 0x30),
            (0xa1, 0x38),
            (0x21, 4),
            (0xa1, 2),
            (0x21, 1),
            (0xa1, 1),
        ] {
            out8(port, value);
            out8(0x80, 0);
        }
        out8(0x21, 0xff);
        out8(0xa1, 0xff);
        timer_line_open.store(0, Ordering::Relaxed);
        timer_period(10);
    }
}

/// Only the stopped BSP programs PIT channel 0. Channel 2 remains independent.
pub(crate) fn timer_period(ms: u32) {
    program_timer(ms.clamp(1, 10));
}

/// The BSP still polls fixed events in S0. Use a longer period during
/// sleep and restore the active timer request before dispatching users.
pub(crate) fn sleep_timer() {
    program_timer(50);
}

fn program_timer(ms: u32) {
    let divisor = ((1_193_182 * ms + 500) / 1000) as u16;
    unsafe {
        out8(0x43, 0x34);
        out8(0x40, divisor as u8);
        out8(0x40, (divisor >> 8) as u8);
    }
}
unsafe fn mask(line: u8, masked: bool) {
    let (port, bit) = if line < 8 {
        (0x21, line)
    } else {
        (0xa1, line - 8)
    };
    unsafe {
        let value = in8(port);
        out8(
            port,
            if masked {
                value | 1 << bit
            } else {
                value & !(1 << bit)
            },
        );
    }
}
pub(super) fn idle() {
    // The timer is the only source this operation changes. Other established
    // IRQ routes remain armed across user return and idle.
    unsafe {
        if timer_line_open.load(Ordering::Relaxed) == 0 {
            mask(0, false);
            timer_line_open.store(1, Ordering::Relaxed);
        }
        asm!("sti", "hlt", "cli", options(nomem, nostack));
        // User mode has no handler for the tick until it is installed.
        if !super::user::timer_enabled() {
            mask(0, true);
            timer_line_open.store(0, Ordering::Relaxed);
        }
    }
}

pub(crate) struct LegacyIrq {
    line: u8,
}
impl LegacyIrq {
    /// SAFETY: stopped BSP with IF clear, caller owns a verified physical
    /// PIC route and the device's interrupt source is masked. This is not
    /// a PCI routing/ACPI interpreter; unknown lines must remain polled.
    pub(crate) unsafe fn claim(line: u8) -> Option<Self> {
        if line >= 16 || matches!(line, 0 | 2) {
            return None;
        }
        let bit = 1u32 << line;
        CLAIMED
            .try_update(Ordering::AcqRel, Ordering::Acquire, |v| {
                (v & bit == 0).then_some(v | bit)
            })
            .ok()?;
        unsafe { mask(line, true) };
        legacy_irq_pending.fetch_and(!bit, Ordering::AcqRel);
        Some(Self { line })
    }

    /// SAFETY: BSP, IF clear; device has acknowledged/cleared its interrupt
    /// cause. The ISR masks this line until its deferred owner rearms it.
    pub(crate) unsafe fn arm(&self) {
        unsafe {
            if self.line >= 8 {
                mask(2, false);
            }
            mask(self.line, false);
        }
    }
    pub(crate) fn take(&self) -> bool {
        let bit = 1u32 << self.line;
        legacy_irq_pending.fetch_and(!bit, Ordering::AcqRel) & bit != 0
    }

    /// SAFETY: device source is disabled, BSP stopped with IF clear.
    pub(crate) unsafe fn retire(self) {
        let bit = 1u32 << self.line;
        unsafe { mask(self.line, true) };
        legacy_irq_pending.fetch_and(!bit, Ordering::AcqRel);
        let left = CLAIMED.fetch_and(!bit, Ordering::AcqRel) & !bit;
        if left & 0xff00 == 0 {
            unsafe { mask(2, true) };
        }
    }
}

/// Temporary periodic RTC source shared by the PIC and I/O APIC probes.
struct RtcSource {
    a: u8,
    b: u8,
}
impl RtcSource {
    unsafe fn read(reg: u8) -> u8 {
        unsafe {
            out8(0x70, 0x80 | reg);
            in8(0x71)
        }
    }
    unsafe fn write(reg: u8, value: u8) {
        unsafe {
            out8(0x70, 0x80 | reg);
            out8(0x71, value);
        }
    }
    unsafe fn start() -> Self {
        unsafe {
            let a = Self::read(0x0a);
            let b = Self::read(0x0b);
            Self::write(0x0b, b & !0x40);
            Self::write(0x0a, (a & 0x70) | 0x0a);
            let _ = Self::read(0x0c);
            Self::write(0x0b, b | 0x40);
            Self { a, b }
        }
    }
    unsafe fn acknowledge(&self) -> bool {
        unsafe { Self::read(0x0c) & 0x40 != 0 }
    }
    unsafe fn disable(&self) {
        unsafe {
            Self::write(0x0b, self.b & !0x40);
            let _ = Self::read(0x0c);
        }
    }
    unsafe fn restore(self) {
        unsafe {
            Self::write(0x0a, self.a & 0x7f);
            Self::write(0x0b, self.b);
            out8(0x70, 0x0d);
        }
    }
}

/// Explicit boot verification of the existing slave PIC route.
pub(crate) unsafe fn verify_rtc() -> bool {
    unsafe {
        let Some(irq) = LegacyIrq::claim(8) else {
            return false;
        };
        assert!(LegacyIrq::claim(8).is_none());
        assert!(LegacyIrq::claim(0).is_none());
        let rtc = RtcSource::start();
        let mut ok = true;
        for _ in 0..2 {
            irq.arm();
            let mut delivered = false;
            for _ in 0..150 {
                if irq.take() {
                    delivered = rtc.acknowledge();
                    break;
                }
                idle();
            }
            if !delivered {
                ok = false;
                break;
            }
        }
        rtc.disable();
        irq.retire();
        rtc.restore();
        ok
    }
}

/// Exercise actual MADT-translated RTC IRQ8 on an exclusive I/O APIC
/// route while the existing virtual-wire PIC timer remains operational.
pub(crate) unsafe fn verify_ioapic_rtc(
    fabric: &mut super::apic_irq::Fabric,
) -> Result<(), &'static str> {
    use core::fmt::Write;
    let route = unsafe { fabric.claim_isa(8) }?;
    let vector = route.number();
    let duplicate = unsafe { fabric.claim_isa(8) }.is_err();
    let reserved = unsafe { fabric.claim_isa(0) }.is_err();
    let rtc = unsafe { RtcSource::start() };
    let mut passed = duplicate && reserved;
    for _ in 0..2 {
        if unsafe { route.arm(fabric) }.is_err()
            || !route.wait()
            || !route.masked(fabric)
            || !unsafe { rtc.acknowledge() }
        {
            passed = false;
            break;
        }
    }
    unsafe { rtc.disable() };
    let retired = unsafe { route.retire(fabric) };
    unsafe { rtc.restore() };
    retired?;
    if !passed {
        return Err("IOAPIC RTC delivery/mask/rearm");
    }
    let _ = writeln!(
        crate::drivers::serial::Serial::emergency(),
        "deados: HAL IOAPIC RTC IRQ8 vector={vector:#x} two deliveries passed"
    );
    Ok(())
}
