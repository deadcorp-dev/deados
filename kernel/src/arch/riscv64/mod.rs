//! Experimental RISC-V boot backend. No NT executive yet.
mod checks;
mod image;
mod paging;
mod sbi;
mod timer;
mod trap;

use core::{
    arch::{asm, global_asm},
    fmt::{self, Write},
    ptr::{read_volatile, write_volatile},
};
use deados_bootinfo::fdt::{
    self,
    platform::{Platform, Serial},
};
use deados_kernel::memory::{MANAGED_BYTES, PAGE_BYTES, Range};
use paging::WINDOW;

global_asm!(include_str!("entry.S"));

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
/// interrupt register, so only the transmit registers are touched. The base
/// is where paging.rs mapped the registers.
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
            // spacing and width, and only this hart runs.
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

#[unsafe(no_mangle)]
extern "C" fn riscv64_main(hart: usize, tree: u64, load: u64) -> ! {
    image::loaded_at(load);
    // The firmware console comes first, so a refused boot can say why.
    let mut early = sbi::Console;
    let _ = writeln!(
        early,
        "DeadOS {} RISC-V early boot",
        env!("CARGO_PKG_VERSION")
    );
    let _ = sbi::describe(&mut early);
    let reachable = |bytes: usize| {
        tree.checked_add(bytes as u64)
            .is_some_and(|end| end <= MANAGED_BYTES)
    };
    if tree == 0 || tree % 8 != 0 || !reachable(fdt::HEADER_BYTES) {
        refuse(format_args!("device tree address {tree:#x}"));
    }
    let bytes = (WINDOW + tree) as *const u8;
    // SAFETY: the boot contract passes a readable device tree in a1, and the
    // boot tables map all physical memory that `reachable` accepts.
    let header = unsafe { core::slice::from_raw_parts(bytes, fdt::HEADER_BYTES) };
    let length = fdt::total_bytes(header)
        .unwrap_or_else(|error| refuse(format_args!("device tree header {error:?}")));
    if !reachable(length) {
        refuse(format_args!("device tree of {length:#x} bytes"));
    }
    // SAFETY: the firmware provides the whole tree its header describes. The
    // kernel is checked against it below and writes to no other memory first.
    let bytes = unsafe { core::slice::from_raw_parts(bytes, length) };
    let platform = Platform::parse(bytes)
        .unwrap_or_else(|error| refuse(format_args!("device tree {error:?}")));

    let kernel = image::range();
    let blob = Range {
        start: tree,
        end: tree + length as u64,
    };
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

    // SAFETY: only the boot hart runs, and this is the only call. The tree
    // stays mapped at the same address.
    let space = unsafe { paging::activate(&platform, blob) }
        .unwrap_or_else(|error| refuse(format_args!("kernel page tables {error:?}")));
    let mut console = match (platform.serial, space.serial) {
        (Some(serial), Some(base)) => Console::Uart(Uart(Serial { base, ..serial })),
        _ => Console::Firmware(sbi::Console),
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
    let _ = writeln!(
        console,
        "deados: riscv64 paging=sv39 tables={}",
        space.tables
    );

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
        let _ = match checks::memory(&platform, &retained, Some(bank)) {
            Some((frame, free)) => {
                writeln!(console, "frame={frame:#x} free_pages={free} released=true")
            }
            None => writeln!(console, "free_pages=0"),
        };
    }
    let (frame, free) = checks::memory(&platform, &retained, None).expect("no free memory");
    let _ = writeln!(
        console,
        "deados: riscv64 shared allocator frame={frame:#x} free_pages={free} released=true"
    );

    let faults = checks::kernel_faults(&platform, blob);
    let _ = writeln!(console, "deados: riscv64 faults={faults} recovered=true");
    checks::user_root(&space);
    let _ = writeln!(console, "deados: riscv64 user root checked");

    let Some(frequency) = platform.timebase else {
        refuse(format_args!("device tree without a timebase-frequency"));
    };
    let _ = write!(
        console,
        "deados: riscv64 timer={} frequency={frequency} ",
        timer::detect()
    );
    const TICKS: u64 = 100;
    let interval = (frequency / 1000).max(1);
    let (elapsed, missed) = checks::ticks(interval, TICKS);
    let _ = writeln!(
        console,
        "ticks={TICKS} missed={missed} elapsed_us={}",
        u128::from(elapsed) * 1_000_000 / u128::from(frequency)
    );
    let _ = writeln!(
        console,
        "deados: riscv64 early boot PASS; executive unavailable"
    );
    halt()
}
