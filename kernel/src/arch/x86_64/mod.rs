//! CPU and hardware primitives; no process, registry or GUI policy.
use core::arch::{asm, global_asm};
pub(crate) mod compatibility;
pub(crate) mod faults;
pub(crate) mod interrupts;
pub(crate) mod apic_irq;
pub(crate) mod mmio;
pub(crate) mod physical;
pub(crate) mod snapshot;
pub(crate) mod power;
pub(crate) mod smp;
pub(crate) mod user;
global_asm!(include_str!("entry.S"));

/// Called once on the sole boot CPU, with interrupts disabled and permanent
/// kernel storage mapped in the upper half. No other CPU or descriptor writer exists.
pub(crate) unsafe fn initialize() {
    let control0: u64;
    let control4: u64;
    unsafe {
        asm!("mov {}, cr0",out(reg)control0,options(nomem,nostack,preserves_flags));
        asm!("mov {}, cr4",out(reg)control4,options(nomem,nostack,preserves_flags));
    }
    assert!(control0 & (1 << 16) != 0, "supervisor write protection");
    assert_eq!(
        control4 & ((1 << 12) | (1 << 16) | (1 << 17)),
        0,
        "four-level, fixed GS, non-PCID profile"
    );
    use core::fmt::Write;
    let _ = writeln!(
        crate::drivers::serial::Serial::emergency(),
        "deados: cpu supervisor_wp={} user_fsgsbase={}",
        control0 & (1 << 16) != 0,
        control4 & (1 << 16) != 0
    );
    unsafe {
        faults::install();
        physical::retire_boot_identity();
        interrupts::initialize();
    }
}
pub(crate) fn fault_probe() -> ! {
    // SAFETY: this explicit verification mode deliberately enters the fatal #UD path.
    unsafe {
        asm!("ud2", options(noreturn));
    }
}

pub(crate) unsafe fn in8(port: u16) -> u8 {
    let value: u8;
    // SAFETY: caller owns this hardware port on the boot processor.
    unsafe {
        asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack, preserves_flags));
    }
    value
}
pub(crate) unsafe fn out8(port: u16, value: u8) {
    // SAFETY: caller owns this hardware port on the boot processor.
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags));
    }
}
pub(crate) unsafe fn in16(port: u16) -> u16 {
    let value: u16;
    unsafe {
        asm!("in ax, dx", in("dx") port, out("ax") value, options(nomem, nostack, preserves_flags));
    }
    value
}
/// Caller owns the word-wide device port and has established transfer readiness.
pub(crate) unsafe fn read_words(port: u16, data: &mut [u8]) {
    assert!(data.len().is_multiple_of(2));
    // SAFETY: the kernel ABI enters with DF clear. The count covers exactly
    // this exclusively borrowed slice. x86 string I/O permits unaligned words.
    unsafe {
        asm!("rep insw", in("dx") port, inout("rdi") data.as_mut_ptr() => _,
            inout("rcx") data.len() / 2 => _, options(nostack, preserves_flags));
    }
}
/// Caller owns the word-wide device port and has established transfer readiness.
pub(crate) unsafe fn write_words(port: u16, data: &[u8]) {
    assert!(data.len().is_multiple_of(2));
    // SAFETY: DF is clear and all source bytes are initialized and in bounds.
    unsafe {
        asm!("rep outsw", in("dx") port, inout("rsi") data.as_ptr() => _,
            inout("rcx") data.len() / 2 => _, options(nostack, preserves_flags));
    }
}
pub(crate) unsafe fn out16(port: u16, value: u16) {
    unsafe {
        asm!("out dx, ax", in("dx") port, in("ax") value, options(nomem, nostack, preserves_flags));
    }
}
pub(crate) unsafe fn in32(port: u16) -> u32 {
    let value: u32;
    unsafe {
        asm!("in eax, dx", in("dx") port, out("eax") value, options(nomem, nostack, preserves_flags));
    }
    value
}
pub(crate) unsafe fn out32(port: u16, value: u32) {
    unsafe {
        asm!("out dx, eax", in("dx") port, in("eax") value, options(nomem, nostack, preserves_flags));
    }
}
pub(crate) fn stop(code: u32) -> ! {
    use core::fmt::Write;
    let _ = writeln!(
        crate::drivers::serial::Serial::emergency(),
        "deados: stop code={code:#x}"
    );
    // SAFETY: the configured debug-exit port has no memory effects.
    unsafe {
        asm!("out dx, eax", in("dx") 0xf4u16, in("eax") code, options(nomem, nostack));
    }
    loop {
        // A terminal stop must also work before the idle timer is initialized.
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}
pub(crate) use interrupts::timer_period;

pub(crate) fn idle() {
    interrupts::idle();
}

/// Turn the boot directory entries for a device aperture into UC/NX pages.
/// The directories back the kernel physical-memory window.
/// The caller grants sole table ownership and an MMIO interval disjoint from
/// executable code and ordinary RAM. No user mapping or active AP exists yet.
pub(crate) unsafe fn map_mmio(start: u64, end: u64) {
    unsafe extern "C" {
        static mut boot_directories: [u64; 2048];
    }
    let first = (start >> 21) as usize;
    let last = ((end - 1) >> 21) as usize;
    let entries = (&raw mut boot_directories).cast::<u64>();
    for index in first..=last {
        // SAFETY: the admitted interval is below 4 GiB; the boot CPU owns tables.
        unsafe {
            let slot = entries.add(index);
            slot.write(slot.read() | (1 << 63) | 0x18);
            asm!(
                "invlpg [{}]",
                in(reg) physical::window::<u8>((index as u64) << 21),
                options(nostack, preserves_flags)
            );
        }
    }
}

/// Borrow the bootloader's permanent, immutable information block through
/// the kernel window, which covers the entire bounded interval.
pub(crate) unsafe fn boot_bytes(address: u32) -> Result<&'static [u8], &'static str> {
    let start = u64::from(address);
    if start < 0x1000 || start & 7 != 0 || start >= (1 << 32) - 8 {
        return Err("boot pointer");
    }
    // SAFETY: the trusted loader handoff grants initialized header bytes.
    let size = unsafe { physical::window::<u32>(start).read() } as u64;
    if !(16..=1 << 20).contains(&size) || start.checked_add(size).is_none_or(|end| end > 1 << 32) {
        return Err("boot extent");
    }
    // SAFETY: the loader retains the complete declared block; only this boot owner borrows it.
    Ok(unsafe { core::slice::from_raw_parts(physical::window::<u8>(start), size as usize) })
}
