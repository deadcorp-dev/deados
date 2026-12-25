//! PCI ports. RISC-V has no instructions for them. Instead, the host bridge
//! turns accesses to a part of physical memory into port accesses.
use core::{
    arch::asm,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};
use deados_bootinfo::fdt::platform::Window;

static FIRST: AtomicU64 = AtomicU64::new(0);
static COUNT: AtomicU64 = AtomicU64::new(0);
static ADDRESS: AtomicU64 = AtomicU64::new(0);

/// Use a window that the kernel has mapped at `address`, for good.
pub(super) fn install(window: Window, address: u64) {
    FIRST.store(window.bus, Relaxed);
    ADDRESS.store(address, Relaxed);
    COUNT.store(window.length, Relaxed);
}

/// Where the kernel can access a port, if the window has it.
fn register<T>(port: u16) -> Option<*mut T> {
    let offset = u64::from(port).checked_sub(FIRST.load(Relaxed))?;
    let end = offset + size_of::<T>() as u64;
    (end <= COUNT.load(Relaxed)).then(|| (ADDRESS.load(Relaxed) + offset) as *mut T)
}

/// Accesses to device registers and to memory have no order between them. An
/// AMD64 port instruction waits for all earlier accesses, and later ones wait
/// for it, so drivers count on that.
macro_rules! port {
    ($read:ident $write:ident $value:ty) => {
        /// Reads as all ones if there is no such port, as on AMD64.
        ///
        /// SAFETY: the caller owns the port.
        pub(crate) unsafe fn $read(port: u16) -> $value {
            let Some(register) = register::<$value>(port) else {
                return <$value>::MAX;
            };
            // SAFETY: a mapped device register, which the caller owns.
            unsafe {
                asm!("fence iorw, i", options(nostack));
                let value = register.read_volatile();
                asm!("fence i, iorw", options(nostack));
                value
            }
        }
        /// SAFETY: the caller owns the port, and the device accepts the value.
        pub(crate) unsafe fn $write(port: u16, value: $value) {
            let Some(register) = register::<$value>(port) else {
                return;
            };
            // SAFETY: as above.
            unsafe {
                asm!("fence iorw, o", options(nostack));
                register.write_volatile(value);
                asm!("fence o, iorw", options(nostack));
            }
        }
    };
}
port!(in8 out8 u8);
port!(in16 out16 u16);
port!(in32 out32 u32);
