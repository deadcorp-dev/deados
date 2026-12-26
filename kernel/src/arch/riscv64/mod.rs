//! Experimental RISC-V boot backend. No NT executive yet.
mod checks;
mod float;
mod hart;
mod image;
mod lock;
mod paging;
pub(crate) mod physical;
mod ports;
mod program;
mod sbi;
pub(crate) mod serial;
mod storage;
mod timer;
mod trap;

pub(crate) use ports::{in8, in16, in32, out8, out16, out32};

use core::{
    arch::{asm, global_asm},
    fmt::{self, Write},
};
use deados_bootinfo::fdt::{
    self,
    platform::{self, Platform},
};
use deados_kernel::memory::{MANAGED_BYTES, PAGE_BYTES, PhysicalMemory, Range};
use lock::Lock;
use paging::WINDOW;

global_asm!(include_str!("entry.S"));

const BITMAP_WORDS: usize = (MANAGED_BYTES / PAGE_BYTES / 64) as usize;
static mut BITMAP: [u64; BITMAP_WORDS] = [0; BITMAP_WORDS];
/// All free memory, once the boot checks have finished with it.
static MEMORY: Lock<Option<PhysicalMemory<'static>>> = Lock::new(None);

/// Print one line of the boot log.
macro_rules! log {
    ($($part:tt)*) => {
        $crate::arch::serial::log(format_args!($($part)*))
    };
}
use log;

fn free_pages() -> usize {
    let memory = MEMORY.lock();
    let memory = memory.as_ref().expect("admitted memory");
    memory.statistics().free_pages
}

/// Stop this hart for good.
fn park() -> ! {
    loop {
        // SAFETY: nothing on this hart needs an interrupt any more.
        unsafe { asm!("wfi", options(nomem, nostack)) };
    }
}

fn refuse(reason: fmt::Arguments<'_>) -> ! {
    hart::stop_others();
    let _ = writeln!(sbi::Console, "deados: riscv64 boot refused: {reason}");
    park()
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    hart::stop_others();
    let _ = writeln!(sbi::Console, "deados: riscv64 panic {info}");
    park()
}

#[unsafe(no_mangle)]
extern "C" fn riscv64_main(hart: usize, tree: u64, load: u64) -> ! {
    // SAFETY: entry.S calls this once, on the boot stack.
    unsafe { hart::adopt(hart) };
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
    let mut space = unsafe { paging::activate(&platform, blob) }
        .unwrap_or_else(|error| refuse(format_args!("kernel page tables {error:?}")));
    if let Some(uart) = platform.serial {
        let base = space
            .device(uart.base, 8 << uart.shift)
            .unwrap_or_else(|error| refuse(format_args!("console mapping {error:?}")));
        serial::use_uart(platform::Serial { base, ..uart });
    }
    log!(
        "board=\"{}\" hart={hart} dtb={:#x}+{length:#x} kernel={:#x}..{:#x}",
        platform.model,
        blob.start,
        kernel.start,
        kernel.end
    );
    match platform.serial {
        Some(s) => log!(
            "uart={:#x} stride={} width={}",
            s.base,
            1 << s.shift,
            s.width
        ),
        None => log!("uart=none"),
    }
    for region in platform.regions().filter(|r| !r.usable()) {
        log!("reserved={:#x}..{:#x}", region.base, region.end());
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
        let (start, end) = (bank.base, bank.end());
        match checks::memory(&platform, &retained, Some(bank)) {
            Some((frame, free)) => {
                log!("ram={start:#x}..{end:#x} frame={frame:#x} free_pages={free} released=true")
            }
            None => log!("ram={start:#x}..{end:#x} free_pages=0"),
        }
    }
    let (frame, free) = checks::memory(&platform, &retained, None).expect("no free memory");
    log!("shared allocator frame={frame:#x} free_pages={free} released=true");
    let faults = checks::kernel_faults(&platform, blob);
    log!("faults={faults} recovered=true");
    admit(&platform, &retained);

    let Some(frequency) = platform.timebase else {
        refuse(format_args!("device tree without a timebase-frequency"));
    };
    let timer = timer::detect();
    let others = hart::prepare(
        platform.harts(),
        MEMORY.lock().as_mut().expect("admitted memory"),
        &mut space,
    )
    .expect("hart stacks");
    let devices = storage::discover(&platform, &mut space)
        .unwrap_or_else(|error| refuse(format_args!("PCI mapping {error:?}")));
    let kernel = space.finish();
    log!("paging=sv39 tables={}", kernel.tables);
    checks::user_root(&kernel);
    log!("user root checked");
    let online = hart::start(others, frequency);
    hart::everywhere(checks::overflow);
    log!(
        "harts={online} listed={} stacks checked",
        platform.harts().len()
    );
    let (floats, vector_bytes) = float::detect();
    log!("floats={floats} vector_bytes={vector_bytes}");
    checks::ticks(timer, frequency);
    // Writing to a disk that may be somebody's needs a request.
    let write = platform
        .command
        .split_ascii_whitespace()
        .any(|option| option == "verify-storage");
    let volume = devices.as_ref().and_then(storage::mount);
    if volume.is_none() {
        log!("volume=none");
    }
    let file = volume.map(|volume| checks::volume(volume, write));
    let mut volume = checks::services::run(&kernel, frequency, file);
    // The rest of the command line, or up to the next `run=`, is for a program.
    for line in platform.command.split("run=").skip(1).map(str::trim) {
        match &mut volume {
            Some(volume) => program::run(&kernel, volume, line, frequency),
            None => log!("program=\"{line}\" not started: no volume"),
        }
    }
    log!("early boot PASS; executive unavailable");
    park()
}

/// Take charge of all memory. The owner is built on the stack and takes about
/// 4 MiB there, so keep its frame out of callers.
#[inline(never)]
fn admit(platform: &Platform<'_>, retained: &[Range]) {
    // SAFETY: only the boot hart runs, and the checks no longer borrow this.
    let bits = unsafe { &mut *(&raw mut BITMAP) };
    let memory =
        PhysicalMemory::from_regions(|| platform.regions(), bits, || retained.iter().copied())
            .expect("physical memory handoff");
    *MEMORY.lock() = Some(memory);
}
