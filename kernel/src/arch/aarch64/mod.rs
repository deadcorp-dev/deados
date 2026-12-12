//! Experimental QEMU virt boot backend. No NT executive or paging on ARM yet.
use core::{
    arch::{asm, global_asm},
    fmt::{self, Write},
    ptr::{read_volatile, write_volatile},
    sync::atomic::{AtomicUsize, Ordering},
};
use deados_bootinfo::fdt::{self, VirtBoot};
use deados_kernel::memory::{PAGE_BYTES, PhysicalMemory, Range};

global_asm!(include_str!("entry.S"));

unsafe extern "C" {
    static __kernel_start: u8;
    static __kernel_end: u8;
}

const BITMAP_WORDS: usize = 16384;
static UART: AtomicUsize = AtomicUsize::new(0);
static mut BITMAP: [u64; BITMAP_WORDS] = [0; BITMAP_WORDS];

struct Serial(usize);

impl Serial {
    /// Caller owns the validated PL011 MMIO aperture on the boot CPU.
    unsafe fn initialize(base: usize, hz: u32) -> Option<Self> {
        // PL011 DDI0183G: baud divisor = UARTCLK/(16*baud).
        let divisor64 = (u64::from(hz) * 4 + 57600) / 115200;
        if !(64..=(u64::from(u16::MAX) * 64 + 63)).contains(&divisor64) {
            return None;
        }
        let port = Self(base);
        unsafe {
            port.write(0x30, 0); // UARTCR: disable before programming
            port.write(0x38, 0); // No interrupts before a vector table exists.
            port.write(0x44, 0x7ff);
            port.write(0x24, (divisor64 / 64) as u32);
            port.write(0x28, (divisor64 % 64) as u32);
            port.write(0x2c, 0x70); // Eight data bits, FIFO, one stop bit.
            port.write(0x30, 0x101); // Enable UART and transmitter.
        }
        Some(port)
    }

    unsafe fn write(&self, offset: usize, value: u32) {
        // SAFETY: admitted device registers; caller owns configuration.
        unsafe { write_volatile((self.0 + offset) as *mut u32, value) };
    }

    fn byte(&self, byte: u8) -> fmt::Result {
        // No unbounded wait if the diagnostic device is unavailable.
        for _ in 0..1_000_000 {
            // SAFETY: a Serial is constructed only for the admitted aperture.
            if unsafe { read_volatile((self.0 + 0x18) as *const u32) } & (1 << 5) == 0 {
                unsafe { self.write(0, u32::from(byte)) };
                return Ok(());
            }
            core::hint::spin_loop();
        }
        Err(fmt::Error)
    }
}

impl Write for Serial {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for byte in text.bytes() {
            if byte == b'\n' {
                self.byte(b'\r')?;
            }
            self.byte(byte)?;
        }
        Ok(())
    }
}

fn halt() -> ! {
    loop {
        // SAFETY: terminal single-CPU boot state with exceptions masked.
        unsafe { asm!("wfe", options(nomem, nostack)) };
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    let base = UART.load(Ordering::Relaxed);
    if base != 0 {
        let _ = writeln!(Serial(base), "deados: arm64 panic {info}");
    }
    halt()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn arm64_main() -> ! {
    // QEMU virt's ELF boot contract places the DTB at the beginning of RAM.
    // entry.S establishes EL1, the stack and BSS; no secondary CPU is active.
    let dtb_addr = fdt::VIRT_RAM_BASE;
    let header = unsafe { core::slice::from_raw_parts(dtb_addr as *const u8, fdt::HEADER_BYTES) };
    let Ok(len) = fdt::total_bytes(header) else {
        halt()
    };
    // SAFETY: QEMU owns this firmware handoff and guarantees its backing
    // extent. The 2 MiB cap keeps it disjoint from the linked kernel.
    let bytes = unsafe { core::slice::from_raw_parts(dtb_addr as *const u8, len) };
    let Ok(boot) = VirtBoot::parse(bytes) else {
        halt()
    };
    let kernel = Range {
        start: &raw const __kernel_start as u64,
        end: &raw const __kernel_end as u64,
    };
    let dtb = Range {
        start: dtb_addr,
        end: dtb_addr + len as u64,
    };
    if kernel.start < dtb.end
        || kernel.end > boot.ram.end()
        || boot
            .regions()
            .any(|r| !r.usable() && r.overlaps(kernel.start, kernel.end))
    {
        halt();
    }
    // SAFETY: verified QEMU virt profile, PL011 direct root resource outside RAM.
    let Some(mut serial) = (unsafe { Serial::initialize(boot.uart.base as usize, boot.uart_hz) })
    else {
        halt()
    };
    UART.store(serial.0, Ordering::Relaxed);
    let _ = writeln!(
        serial,
        "DeadOS {} ARM64 early boot (QEMU virt)",
        env!("CARGO_PKG_VERSION")
    );
    let _ = writeln!(
        serial,
        "deados: arm64 EL1 dtb={:#x}+{:#x} uart={:#x} clock={}",
        dtb.start, len, boot.uart.base, boot.uart_hz
    );
    let _ = writeln!(
        serial,
        "deados: arm64 ram={:#x}..{:#x} kernel={:#x}..{:#x}",
        boot.ram.base,
        boot.ram.end(),
        kernel.start,
        kernel.end
    );

    let retained = [kernel, dtb];
    // SAFETY: boot CPU exclusively owns this BSS bitmap until halt.
    let bits = unsafe { &mut *(&raw mut BITMAP) };
    let mut memory =
        PhysicalMemory::from_regions(|| boot.regions(), bits, || retained.iter().copied())
            .expect("physical memory handoff");
    let before = memory.statistics();
    let frame = memory.allocate().expect("boot frame");
    let address = frame.address();
    assert!(address >= boot.ram.base && address + PAGE_BYTES <= boot.ram.end());
    let reserved = |r: Range| address < r.end && address + PAGE_BYTES > r.start;
    assert!(!retained.into_iter().any(reserved));
    assert!(
        !boot
            .regions()
            .any(|r| !r.usable() && r.overlaps(address, address + PAGE_BYTES))
    );
    // SAFETY: unique frame, identity physical addressing (MMU disabled).
    unsafe {
        write_volatile(address as *mut u64, 0x4445_4144_4f53_3634);
        assert_eq!(read_volatile(address as *const u64), 0x4445_4144_4f53_3634);
        write_volatile(address as *mut u64, 0);
    }
    memory.release(frame).expect("release boot frame");
    let after = memory.statistics();
    assert_eq!(before.free_pages, after.free_pages);
    assert_eq!(before.allocated_pages, after.allocated_pages);
    let _ = writeln!(
        serial,
        "deados: arm64 shared allocator frame={address:#x} free_pages={} released=true",
        after.free_pages
    );
    let _ = writeln!(
        serial,
        "deados: arm64 early boot PASS; executive unavailable"
    );
    halt()
}
