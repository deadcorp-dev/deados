//! What the boot checkpoint proves before it reports success.
use super::{
    BITMAP, image,
    paging::{Pages, Space, WINDOW, switch, usable},
    timer,
    trap::{Action, Fault, attempt},
};
use core::{
    arch::asm,
    ptr::{read_volatile, write_volatile},
};
use deados_bootinfo::{Region, fdt::platform::Platform};
use deados_kernel::memory::{
    MANAGED_BYTES, PAGE_BYTES, PhysicalMemory, Protection, Range, UserLayout,
};
use deados_paging::{Builder, SYSTEM_DATA};

const ILLEGAL: usize = 2;
const BREAKPOINT: usize = 3;
const FETCH: usize = 12;
const LOAD: usize = 13;
const STORE: usize = 15;

unsafe extern "C" {
    fn probe_load(address: usize) -> usize;
    fn probe_store(address: usize) -> usize;
    fn probe_execute(address: usize) -> usize;
    fn probe_illegal(unused: usize) -> usize;
    fn probe_breakpoint(unused: usize) -> usize;
    fn probe_overflow(unused: usize) -> usize;
    fn probe_push(unused: usize) -> usize;
}

/// Allocate, write, read and release a page from the given RAM. Returns its
/// address and the free pages, or `None` if nothing there is available.
/// The allocator needs about 4 MiB of stack, so keep its frame out of callers.
#[inline(never)]
pub(super) fn memory(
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
    let page = (WINDOW + address) as *mut u64;
    // SAFETY: unique frame in RAM, which the window maps.
    unsafe {
        write_volatile(page, PATTERN);
        assert_eq!(read_volatile(page), PATTERN);
        write_volatile(page, 0);
    }
    memory.release(frame).expect("release boot frame");
    let after = memory.statistics();
    assert_eq!(before.free_pages, after.free_pages);
    assert_eq!(before.allocated_pages, after.allocated_pages);
    Some((address, after.free_pages))
}

/// Compare with the numbers in hexadecimal, since most are addresses.
#[track_caller]
fn expect(result: Result<usize, Fault>, expected: Result<usize, Fault>) {
    assert!(result == expected, "{result:x?} instead of {expected:x?}");
}

/// Require one fault with the right cause, address and program counter.
#[track_caller]
fn faults(action: Action, argument: u64, cause: usize) {
    // SAFETY: the action must fault before it changes anything.
    let result = unsafe { attempt(action, argument as usize) };
    let pc = if cause == FETCH {
        argument as usize
    } else {
        action as usize
    };
    let expected = Fault {
        cause,
        value: argument as usize,
        pc,
    };
    expect(result, Err(expected));
}

#[track_caller]
fn loads(address: u64, value: u64) {
    // SAFETY: a read of ordinary memory.
    let result = unsafe { attempt(probe_load, address as usize) };
    expect(result, Ok(value as usize));
}

/// Break the kernel's own rules. Returns the number of faults.
pub(super) fn kernel_faults(platform: &Platform<'_>, tree: Range) -> usize {
    static mut DATA: u64 = 0;
    let data = &raw mut DATA as u64;
    let guard = image::guard();
    let code = probe_load as Action as usize as u64;
    let mut count = 0;
    let mut check = |action: Action, argument: u64, cause: usize| {
        faults(action, argument, cause);
        count += 1;
    };
    check(probe_load, 0, LOAD);
    check(probe_store, code & !7, STORE);
    check(probe_store, image::constants(), STORE);
    check(probe_execute, data, FETCH);
    check(probe_load, guard.start, LOAD);
    // The image has no second, writable mapping.
    check(probe_load, WINDOW + image::range().start, LOAD);
    check(probe_store, WINDOW + (tree.start & !7), STORE);
    let free = usable(platform, tree).next().expect("free memory");
    check(probe_execute, WINDOW + free.start, FETCH);
    // Firmware memory, if the device tree reserves any. Boot loaders may also
    // reserve the tree itself, which stays readable.
    let reserved = platform.regions().find(|r| {
        !r.usable()
            && r.length >= PAGE_BYTES
            && r.end() <= MANAGED_BYTES
            && !r.overlaps(tree.start & !4095, tree.end.next_multiple_of(4096))
    });
    if let Some(region) = reserved {
        check(probe_load, WINDOW + region.base.next_multiple_of(8), LOAD);
    }
    // The handler must not need the stack that overflowed.
    // SAFETY: restores the stack pointer if the push does not fault.
    let overflow = unsafe { attempt(probe_overflow, 0) };
    let expected = Fault {
        cause: STORE,
        value: guard.end as usize - 8,
        pc: probe_push as Action as usize,
    };
    expect(overflow, Err(expected));
    count += 1;
    // For these, the processor chooses whether to supply a value.
    for (action, cause) in [
        (probe_illegal as Action, ILLEGAL),
        (probe_breakpoint, BREAKPOINT),
    ] {
        let pc = action as usize;
        // SAFETY: neither instruction has another effect.
        let result = unsafe { attempt(action, 0) };
        let value = result.map_or_else(|fault| fault.value, |_| 0);
        expect(result, Err(Fault { cause, value, pc }));
        count += 1;
    }
    count
}

/// Allow or forbid supervisor access to user pages.
fn user_access(allowed: bool) {
    const SUM: usize = 1 << 18;
    // SAFETY: only the checks below use user addresses.
    unsafe {
        if allowed {
            asm!("csrs sstatus, {}", in(reg) SUM, options(nostack));
        } else {
            asm!("csrc sstatus, {}", in(reg) SUM, options(nostack));
        }
    }
}

/// Activate a root made by the shared builder and compare what each kind of
/// page allows. Called once.
pub(super) fn user_root(space: &Space) {
    static mut TABLES: Pages<8> = Pages([[0; 512]; 8]);
    static mut MEMORY: Pages<5> = Pages([[0; 512]; 5]);
    const BASE: u64 = 0x1_4000_0000;
    const PAGES: [(u64, Protection); 5] = [
        (BASE, Protection::Read),
        (BASE + 0x1000, Protection::ReadWrite),
        (BASE + 0x2000, Protection::WriteCopy),
        (BASE + 0x3000, Protection::Execute),
        (BASE + 0x4000, Protection::NoAccess),
    ];
    const LAST: u64 = UserLayout::Native64.end() - PAGE_BYTES;
    let memory = &raw mut MEMORY as *mut [u64; 512];
    let page = |index: usize| memory.wrapping_add(index) as *mut u64;
    // Each page starts with its own physical address.
    for index in 0..PAGES.len() {
        // SAFETY: a page of the static above, accessed only through pointers.
        unsafe { write_volatile(page(index), image::physical(page(index))) };
    }
    let value = |index: usize| image::physical(page(index));
    let physical = image::physical(&raw const TABLES);
    // SAFETY: the only references to these tables. Each ends before the
    // processor uses them.
    let words = || unsafe { &mut (*(&raw mut TABLES)).0 };
    let mut builder = Builder::new(words(), physical, space.links).expect("user root");
    for (index, (address, protection)) in PAGES.into_iter().enumerate() {
        builder
            .map(address, value(index), protection)
            .expect("user page");
    }
    builder
        .map(LAST, value(1), Protection::Read)
        .expect("last user page");
    builder.map_system_data(value(0)).expect("facts page");
    let mut root = builder.seal();
    // SAFETY: the builder linked the kernel's half.
    unsafe { switch(root.physical()) };

    faults(probe_load, BASE, LOAD);
    user_access(true);
    for (index, (address, protection)) in PAGES.into_iter().enumerate() {
        if protection.readable() {
            loads(address, value(index));
        } else {
            faults(probe_load, address, LOAD);
        }
        if protection.writable() {
            // SAFETY: stores the address in the test page.
            let result = unsafe { attempt(probe_store, address as usize) };
            expect(result, Ok(address as usize));
            // SAFETY: the same page through the kernel's mapping.
            assert_eq!(unsafe { read_volatile(page(index)) }, address);
            loads(LAST, address);
        } else {
            faults(probe_store, address, STORE);
        }
        // The kernel never runs user code.
        faults(probe_execute, address, FETCH);
    }
    loads(SYSTEM_DATA, value(0));
    faults(probe_store, SYSTEM_DATA, STORE);
    faults(probe_load, BASE + 0x5000, LOAD);
    faults(probe_load, LAST + PAGE_BYTES, LOAD);

    // No old translation may survive a change or a switch.
    // SAFETY: the kernel's own root.
    unsafe { switch(space.root) };
    faults(probe_load, BASE, LOAD);
    root.edit(words(), physical, |tables| {
        tables.protect(BASE + 0x1000, Protection::Read)?;
        tables.unmap(BASE)
    })
    .and_then(|result| result)
    .expect("edit user root");
    // SAFETY: as above.
    unsafe { switch(root.physical()) };
    faults(probe_load, BASE, LOAD);
    loads(BASE + 0x1000, BASE + 0x1000);
    faults(probe_store, BASE + 0x1000, STORE);
    user_access(false);
    // SAFETY: as above.
    unsafe { switch(space.root) };
}

/// Take periodic interrupts. Returns the counts that passed and the ticks
/// that came too late to be taken separately.
pub(super) fn ticks(interval: u64, count: u64) -> (u64, u64) {
    let began = timer::now();
    timer::start(interval);
    let missed = timer::wait(count);
    let elapsed = timer::now() - began;
    timer::stop();
    assert!(elapsed >= (count + missed) * interval);
    (elapsed, missed)
}
