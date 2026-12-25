//! Experimental RISC-V boot backend. No NT executive or paging yet.
mod sbi;

use core::{
    arch::{asm, global_asm},
    fmt::{self, Write},
    ptr::{read_volatile, write_volatile},
};
use deados_bootinfo::{
    Region,
    fdt::{
        self,
        platform::{Platform, Serial},
    },
};
use deados_kernel::memory::{MANAGED_BYTES, PAGE_BYTES, PhysicalMemory, Range};

global_asm!(include_str!("entry.S"));

unsafe extern "C" {
    static __kernel_start: u8;
    static __kernel_end: u8;
}

const LARGE_PAGE: u64 = 2 << 20;
const BITMAP_WORDS: usize = (MANAGED_BYTES / PAGE_BYTES / 64) as usize;
static mut BITMAP: [u64; BITMAP_WORDS] = [0; BITMAP_WORDS];

/// Terminals expect a carriage return before each line feed.
fn lines(text: &str, mut byte: impl FnMut(u8) -> fmt::Result) -> fmt::Result {
    for value in text.bytes() {
        if value == b'\n' {
            byte(b'\r')?;
        }
        byte(value)?;
    }
    Ok(())
}

/// The console UART. Its line settings belong to the firmware, which has
/// already used it. The K1's variant also keeps its enable bit in the
/// interrupt register, so only the transmit registers are touched.
struct Uart(Serial);

impl Uart {
    fn register(&self, index: u64) -> usize {
        (self.0.base + (index << self.0.shift)) as usize
    }

    fn byte(&self, byte: u8) -> fmt::Result {
        let (data, status) = (self.register(0), self.register(5));
        // No unbounded wait if the device never becomes ready.
        for _ in 0..1_000_000 {
            // SAFETY: the device tree describes these registers, with this
            // spacing and width, and paging is off on the only running hart.
            let ready = unsafe {
                if self.0.width == 4 {
                    read_volatile(status as *const u32)
                } else {
                    u32::from(read_volatile(status as *const u8))
                }
            } & 0x20;
            if ready != 0 {
                // SAFETY: as above.
                unsafe {
                    if self.0.width == 4 {
                        write_volatile(data as *mut u32, u32::from(byte));
                    } else {
                        write_volatile(data as *mut u8, byte);
                    }
                }
                return Ok(());
            }
            core::hint::spin_loop();
        }
        Err(fmt::Error)
    }
}

impl Write for Uart {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        lines(text, |byte| self.byte(byte))
    }
}

/// Use the board's UART, and the firmware's console if it has none we know.
enum Console {
    Uart(Uart),
    Firmware(sbi::Console),
}

impl Write for Console {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        match self {
            Self::Uart(uart) => uart.write_str(text),
            Self::Firmware(console) => console.write_str(text),
        }
    }
}

fn halt() -> ! {
    loop {
        // SAFETY: terminal single-hart boot state with interrupts masked.
        unsafe { asm!("wfi", options(nomem, nostack)) };
    }
}

fn refuse(reason: fmt::Arguments<'_>) -> ! {
    let _ = writeln!(sbi::Console, "deados: riscv64 boot refused: {reason}");
    halt()
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    let _ = writeln!(sbi::Console, "deados: riscv64 panic {info}");
    halt()
}

/// Allocate, write, read and release a page from the given RAM. Returns its
/// address and the free pages, or `None` if nothing there is available.
/// The allocator needs about 4 MiB of stack, so keep its frame out of callers.
#[inline(never)]
fn exercise(
    platform: &Platform<'_>,
    retained: &[Range],
    bank: Option<Region>,
) -> Option<(u64, usize)> {
    const PATTERN: u64 = 0x4445_4144_5256_3634;
    // SAFETY: only the boot hart runs, and the previous borrow has ended.
    let bits = unsafe { &mut *(&raw mut BITMAP) };
    let admitted = |r: &Region| !r.usable() || bank.is_none_or(|bank| *r == bank);
    let mut memory = PhysicalMemory::from_regions(
        || platform.regions().filter(admitted),
        bits,
        || retained.iter().copied(),
    )
    .expect("physical memory handoff");
    let before = memory.statistics();
    // The bitmap lies below the stack, so an overflow would show up here.
    let pages: u64 = platform
        .banks()
        .filter(admitted)
        .map(|r| r.length / PAGE_BYTES)
        .sum();
    assert!(before.free_pages as u64 <= pages);
    if before.free_pages == 0 {
        return None;
    }
    let frame = memory.allocate().expect("boot frame");
    let address = frame.address();
    let end = address + PAGE_BYTES;
    assert!(
        platform
            .banks()
            .any(|r| admitted(&r) && address >= r.base && end <= r.end())
    );
    assert!(!retained.iter().any(|r| address < r.end && end > r.start));
    assert!(
        !platform
            .regions()
            .any(|r| !r.usable() && r.overlaps(address, end))
    );
    // SAFETY: unique frame in RAM, addressed physically because paging is off.
    unsafe {
        write_volatile(address as *mut u64, PATTERN);
        assert_eq!(read_volatile(address as *const u64), PATTERN);
        write_volatile(address as *mut u64, 0);
    }
    memory.release(frame).expect("release boot frame");
    let after = memory.statistics();
    assert_eq!(before.free_pages, after.free_pages);
    assert_eq!(before.allocated_pages, after.allocated_pages);
    Some((address, after.free_pages))
}

#[unsafe(no_mangle)]
extern "C" fn riscv64_main(hart: usize, tree: usize) -> ! {
    // The firmware console comes first, so a refused boot can say why.
    let mut early = sbi::Console;
    let _ = writeln!(
        early,
        "DeadOS {} RISC-V early boot",
        env!("CARGO_PKG_VERSION")
    );
    let _ = sbi::describe(&mut early);
    if tree == 0 || tree % 8 != 0 {
        refuse(format_args!("device tree address {tree:#x}"));
    }
    // SAFETY: the boot contract passes a readable device tree in a1.
    let header = unsafe { core::slice::from_raw_parts(tree as *const u8, fdt::HEADER_BYTES) };
    let length = fdt::total_bytes(header)
        .unwrap_or_else(|error| refuse(format_args!("device tree header {error:?}")));
    // SAFETY: the firmware provides the whole tree its header describes. The
    // kernel is checked against it below and writes to no other memory first.
    let bytes = unsafe { core::slice::from_raw_parts(tree as *const u8, length) };
    let platform = Platform::parse(bytes)
        .unwrap_or_else(|error| refuse(format_args!("device tree {error:?}")));

    let kernel = Range {
        start: &raw const __kernel_start as u64,
        end: &raw const __kernel_end as u64,
    };
    let blob = Range {
        start: tree as u64,
        end: (tree + length) as u64,
    };
    if kernel.start % LARGE_PAGE != 0 {
        refuse(format_args!("kernel at {:#x} is not aligned", kernel.start));
    }
    if !platform
        .banks()
        .any(|r| kernel.start >= r.base && kernel.end <= r.end())
        || platform
            .regions()
            .any(|r| !r.usable() && r.overlaps(kernel.start, kernel.end))
        || blob.start < kernel.end && kernel.start < blob.end
    {
        refuse(format_args!(
            "kernel at {:#x}..{:#x} overlaps other memory",
            kernel.start, kernel.end
        ));
    }

    let mut console = match platform.serial {
        Some(serial) => Console::Uart(Uart(serial)),
        None => Console::Firmware(sbi::Console),
    };
    let _ = writeln!(
        console,
        "deados: riscv64 board=\"{}\" hart={hart} dtb={:#x}+{length:#x} kernel={:#x}..{:#x}",
        platform.model, blob.start, kernel.start, kernel.end
    );
    let _ = match platform.serial {
        Some(s) => writeln!(
            console,
            "deados: riscv64 uart={:#x} stride={} width={}",
            s.base,
            1 << s.shift,
            s.width
        ),
        None => writeln!(console, "deados: riscv64 uart=none"),
    };
    for region in platform.regions().filter(|r| !r.usable()) {
        let _ = writeln!(
            console,
            "deados: riscv64 reserved={:#x}..{:#x}",
            region.base,
            region.end()
        );
    }

    // RAM can start at address zero, where a page would look like a null
    // pointer.
    let retained = [
        kernel,
        blob,
        Range {
            start: 0,
            end: PAGE_BYTES,
        },
    ];
    // Boards have separate low and high banks, so check a page in each.
    for bank in platform.banks() {
        let _ = write!(
            console,
            "deados: riscv64 ram={:#x}..{:#x} ",
            bank.base,
            bank.end()
        );
        let _ = match exercise(&platform, &retained, Some(bank)) {
            Some((frame, free)) => {
                writeln!(console, "frame={frame:#x} free_pages={free} released=true")
            }
            None => writeln!(console, "free_pages=0"),
        };
    }
    let (frame, free) = exercise(&platform, &retained, None).expect("no free memory");
    let _ = writeln!(
        console,
        "deados: riscv64 shared allocator frame={frame:#x} free_pages={free} released=true"
    );
    let _ = writeln!(
        console,
        "deados: riscv64 early boot PASS; executive unavailable"
    );
    halt()
}
