//! AMD64 secondary-processor startup and scoped kernel work.
//!
//! Bring-up follows the architecture of LiberNT's HAL AMD64 low stub and
//! apicsmp.c (8987d721ced02111ca356d3199dc5979a975d9db), checked against
//! Intel MP 1.4 B.4 and ACPI MADT. No foreign runtime is linked. User address
//! mappings and device owners remain BSP-owned. APs execute either scoped
//! kernel RAM work or admitted CPL3 slices. They answer services that need no
//! shared state, and hold the executive World for dispatcher services. Only
//! the World's holder publishes, stops, joins or switches slices.
use super::{
    faults, physical,
    power::Firmware,
    user::{self, Context},
};
use crate::drivers::{
    clock::{Clock, stamp, ticks},
    serial::Serial,
};
use core::{
    arch::{asm, global_asm, x86_64::__cpuid},
    cell::UnsafeCell,
    fmt::Write,
    sync::atomic::{
        AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize,
        Ordering::{AcqRel, Acquire, Relaxed, Release, SeqCst},
    },
};
use deados_bootinfo::BootInfo;
use deados_kernel::drivers::acpi::{Catalog, madt::Topology};

global_asm!(include_str!("ap_entry.S"), options(raw));
pub(crate) const MAX_CPUS: usize = deados_kernel::drivers::acpi::madt::MAX_PROCESSORS;
const STACK_BYTES: usize = 64 * 1024;
const WORK_VECTOR: u32 = 0xf1;
const STOP_VECTOR: u32 = 0xf2;
const PAGE: u64 = 4096;
const TRAMPOLINE_START: u64 = 0x10000;
const TRAMPOLINE_END: u64 = 0xa0000;
const APIC_MSR: u32 = 0x1b;
const BASE_MASK: u64 = 0x000f_ffff_ffff_f000;
const APIC_ENABLE: u64 = 1 << 11;
const X2APIC: u64 = 1 << 10;
const ICR_LOW: u64 = 0x300;
const ICR_HIGH: u64 = 0x310;
const PENDING: u32 = 1 << 12;
const OFFLINE: u8 = 0;
const STARTING: u8 = 1;
const IDLE: u8 = 2;
const READY: u8 = 3;
const BUSY: u8 = 4;
const DONE: u8 = 5;
const FAILED: u8 = 6;
const STOPPING: u8 = 7;
const PARKED: u8 = 8;
const USER_READY: u8 = 9;
const USER_RUNNING: u8 = 10;
const USER_DONE: u8 = 11;
const COMPARE: u8 = 12;

#[derive(Clone, Copy)]
pub(crate) enum UserReturn {
    Preempted,
    Syscall,
    PageFault(faults::PageFault),
    Fault(faults::UserFault),
}
#[derive(Clone, Copy)]
struct UserSlice {
    root: u64,
    teb: u64,
    context: Context,
    cause: UserReturn,
    elapsed: u64,
}
impl UserSlice {
    const fn empty() -> Self {
        Self {
            root: 0,
            teb: 0,
            context: unsafe { core::mem::zeroed() },
            cause: UserReturn::Preempted,
            elapsed: 0,
        }
    }
}
pub(crate) struct UserResult {
    pub context: Context,
    pub cause: UserReturn,
    pub elapsed: u64,
}

#[repr(C, align(64))]
struct Cpu {
    state: AtomicU8,
    apic_id: AtomicU8,
    value: AtomicU8,
    address: AtomicUsize,
    length: AtomicUsize,
    completed: AtomicU64,
    busy_ticks: AtomicU64,
    user_ticks: AtomicU64,
    user_slices: AtomicU64,
    user_page_faults: AtomicU64,
    user_syscalls: AtomicU64,
    local_services: AtomicU64,
    user_started: AtomicU64,
    // Published with USER_READY; valid while the slice is live.
    user_root: AtomicU64,
    user_launched: AtomicU64,
    // The idle AP checks its mailbox before HLT while this is set.
    polling: AtomicBool,
    // Set by the BSP while the AP is idle, before it launches a slice.
    counter_in_step: AtomicBool,
    // The World's holder wants the live slice back. The AP must not wait for
    // the World any longer.
    stop: AtomicBool,
    user: UnsafeCell<UserSlice>,
}
impl Cpu {
    const fn new() -> Self {
        Self {
            state: AtomicU8::new(OFFLINE),
            apic_id: AtomicU8::new(0),
            value: AtomicU8::new(0),
            address: AtomicUsize::new(0),
            length: AtomicUsize::new(0),
            completed: AtomicU64::new(0),
            busy_ticks: AtomicU64::new(0),
            user_ticks: AtomicU64::new(0),
            user_slices: AtomicU64::new(0),
            user_page_faults: AtomicU64::new(0),
            user_syscalls: AtomicU64::new(0),
            local_services: AtomicU64::new(0),
            user_started: AtomicU64::new(0),
            user_root: AtomicU64::new(0),
            user_launched: AtomicU64::new(0),
            polling: AtomicBool::new(false),
            counter_in_step: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            user: UnsafeCell::new(UserSlice::empty()),
        }
    }
}
// The non-atomic slice is a single-owner mailbox. The World's holder writes
// only in IDLE. The AP consumes USER_READY with acquire and owns the slice
// until it releases USER_DONE, or IDLE while it holds the World itself. The
// holder reads only after DONE acquire; no Rust reference spans publication.
unsafe impl Sync for Cpu {}
static CPUS: [Cpu; MAX_CPUS] = [const { Cpu::new() }; MAX_CPUS];
#[repr(C, align(16))]
struct Stack([u8; STACK_BYTES]);
static mut STACKS: [Stack; MAX_CPUS - 1] = [const { Stack([0; STACK_BYTES]) }; MAX_CPUS - 1];
#[repr(C, align(4096))]
struct StartupTables {
    pml4: [u64; 512],
    pdpt: [u64; 512],
    directory: [u64; 512],
    leaves: [u64; 512],
}
static mut STARTUP_TABLES: StartupTables = StartupTables {
    pml4: [0; 512],
    pdpt: [0; 512],
    directory: [0; 512],
    leaves: [0; 512],
};
static ONLINE: AtomicU32 = AtomicU32::new(1);
static APIC: AtomicU64 = AtomicU64::new(0);
// Supervisor UC mapping of the LAPIC page, published with `APIC`.
static APIC_REGISTERS: AtomicU64 = AtomicU64::new(0);
static TSC_HZ: AtomicU64 = AtomicU64::new(0);
// One BSP/AP counter comparison at a time, owned by `compare_counters`.
static COUNTER_ACTIVE: AtomicBool = AtomicBool::new(false);
static COUNTER_BEHIND: AtomicBool = AtomicBool::new(false);
static COUNTER_LATEST: AtomicU64 = AtomicU64::new(0);
static COUNTER_ROUNDS: AtomicU64 = AtomicU64::new(0);
// Immutable after publish, read by the fixed-vector assembly ISR. A
// spurious interrupt has no EOI; all other PIC paths remain BSP-only.
#[unsafe(no_mangle)]
static apic_eoi_address: AtomicU64 = AtomicU64::new(0);

pub(crate) fn online_count() -> u32 {
    ONLINE.load(Acquire).count_ones()
}
pub(crate) fn online_mask() -> u32 {
    ONLINE.load(Acquire)
}
pub(crate) fn worker_ticks() -> [u64; MAX_CPUS] {
    core::array::from_fn(|i| CPUS[i].busy_ticks.load(Acquire))
}
pub(crate) fn user_ticks() -> [u64; MAX_CPUS] {
    core::array::from_fn(|i| CPUS[i].user_ticks.load(Acquire))
}
pub(crate) fn current_slot() -> usize {
    let id = current_apic_id();
    let mask = online_mask();
    (0..MAX_CPUS)
        .find(|&i| mask & (1 << i) != 0 && CPUS[i].apic_id.load(Relaxed) == id)
        .expect("admitted processor")
}
/// Logical processor numbering is the rank among admitted APIC slots.
pub(crate) fn processor_ids() -> [u8; 16] {
    const _: () = assert!(MAX_CPUS <= 16);
    let mut ids = [0; 16];
    let mask = online_mask();
    let mut next = 0;
    for (i, cpu) in CPUS.iter().enumerate() {
        if mask & (1 << i) != 0 {
            ids[next] = cpu.apic_id.load(Relaxed);
            next += 1;
        }
    }
    ids
}
pub(crate) fn processor_number() -> u32 {
    let slot = current_slot();
    (online_mask() & ((1u32 << slot) - 1)).count_ones()
}
/// The system clock's epoch is a BSP counter value. Only a processor whose
/// counter follows the BSP's may apply it.
pub(crate) fn counter_in_step() -> bool {
    let slot = current_slot();
    slot == 0 || CPUS[slot].counter_in_step.load(Relaxed)
}
pub(crate) fn user_roots_live() -> bool {
    CPUS[1..]
        .iter()
        .any(|cpu| matches!(cpu.state.load(Acquire), USER_READY | USER_RUNNING))
}
/// The slice has returned and waits for the owner to join it.
pub(crate) fn user_done(slot: usize) -> bool {
    CPUS[slot].state.load(Acquire) == USER_DONE
}
/// The live slice has run for at least `us` microseconds since launch.
pub(crate) fn user_slice_exceeds(slot: usize, us: u64) -> bool {
    let cpu = &CPUS[slot];
    matches!(cpu.state.load(Acquire), USER_READY | USER_RUNNING)
        && ticks().wrapping_sub(cpu.user_launched.load(Relaxed)) >= interval(us)
}
/// Stop every live slice that uses `root` (every live slice for `None`) and
/// wait until each has returned to the kernel root. The results stay in the
/// mailboxes for `join_user`; no slice is relaunched by this call.
pub(crate) fn park_users(root: Option<u64>) {
    assert_eq!(current_slot(), 0);
    let mut pending = 0u32;
    for (slot, cpu) in CPUS.iter().enumerate().skip(1) {
        // USER_READY/USER_RUNNING acquire the root published before them.
        if matches!(cpu.state.load(Acquire), USER_READY | USER_RUNNING)
            && root.is_none_or(|root| cpu.user_root.load(Relaxed) == root)
        {
            request_stop(slot);
            pending |= 1 << slot;
        }
    }
    for slot in 1..MAX_CPUS {
        if pending & (1 << slot) != 0
            && !wait(2_000_000, || CPUS[slot].state.load(Acquire) == USER_DONE)
        {
            let _ = writeln!(
                Serial::emergency(),
                "deados: cpu {slot} user root not parked"
            );
            super::stop(0x11);
        }
    }
}
fn current_apic_id() -> u8 {
    (__cpuid(1).ebx >> 24) as u8
}
fn stack_top(slot: usize) -> u64 {
    assert!((1..MAX_CPUS).contains(&slot));
    (&raw mut STACKS).cast::<Stack>() as u64 + slot as u64 * STACK_BYTES as u64
}
pub(super) fn read_msr(index: u32) -> u64 {
    let lo: u32;
    let hi: u32;
    unsafe {
        asm!("rdmsr",in("ecx")index,out("eax")lo,out("edx")hi,options(nomem,nostack));
    }
    (u64::from(hi) << 32) | u64::from(lo)
}
pub(super) unsafe fn write_msr(index: u32, value: u64) {
    unsafe {
        asm!("wrmsr",in("ecx")index,in("eax")value as u32,in("edx")(value>>32) as u32,options(nomem,nostack));
    }
}
fn read_apic(registers: u64, offset: u64) -> u32 {
    // Boot admission granted a UC supervisor mapping of this LAPIC page.
    unsafe { ((registers + offset) as *const u32).read_volatile() }
}
fn write_apic(registers: u64, offset: u64, value: u32) {
    unsafe {
        ((registers + offset) as *mut u32).write_volatile(value);
    }
}
/// Counter ticks in `us` microseconds.
pub(crate) fn interval(us: u64) -> u64 {
    ((u128::from(TSC_HZ.load(Relaxed)) * u128::from(us)) / 1_000_000).min(u128::from(u64::MAX))
        as u64
}
fn wait(us: u64, mut predicate: impl FnMut() -> bool) -> bool {
    let start = ticks();
    let limit = interval(us);
    loop {
        if predicate() {
            return true;
        }
        if ticks().wrapping_sub(start) >= limit {
            return false;
        }
        core::hint::spin_loop();
    }
}
fn delay(us: u64) {
    let _ = wait(us, || false);
}
fn ipi(id: u8, command: u32) -> bool {
    post_ipi(id, command)
        && wait(100_000, || {
            read_apic(APIC_REGISTERS.load(Acquire), ICR_LOW) & PENDING == 0
        })
}
/// Send without waiting for delivery. Every send first waits until the
/// previous one has left the ICR. Each APIC access can be a VM exit.
fn post_ipi(id: u8, command: u32) -> bool {
    let base = APIC_REGISTERS.load(Acquire);
    if base == 0 || !wait(100_000, || read_apic(base, ICR_LOW) & PENDING == 0) {
        return false;
    }
    // The xAPIC ICR belongs to the executing CPU; IF clear serializes
    // the two-register transaction on that CPU.
    write_apic(base, ICR_HIGH, u32::from(id) << 24);
    write_apic(base, ICR_LOW, command);
    true
}
fn start_ipi(id: u8, page: u64) -> bool {
    if !ipi(id, 0x0000_c500) {
        return false;
    } // INIT assert, level trigger
    delay(10_000);
    if !ipi(id, 0x0000_8500) {
        return false;
    } // INIT deassert
    delay(200);
    let sipi = 0x0000_4600 | ((page >> 12) as u32);
    if !ipi(id, sipi) {
        return false;
    }
    delay(200);
    ipi(id, sipi)
}

/// Find low, firmware-usable, page-aligned memory. The physical allocator
/// reserves all RAM below 1 MiB; separate pages are retained for each AP so a
/// late startup cannot consume another slot's bootstrap arguments.
fn low_page(boot: &BootInfo<'_>, info_start: u64, info_end: u64, start: u64) -> Option<u64> {
    (start..TRAMPOLINE_END)
        .step_by(PAGE as usize)
        .find(|&p| {
            let end = p + PAGE;
            boot.regions()
                .any(|r| r.usable() && r.base <= p && end <= r.end())
                && !boot.regions().any(|r| !r.usable() && r.overlaps(p, end))
                && !(p < info_end && info_start < end)
                && !boot.modules().any(|m| p < m.end && m.start < end)
                && !boot
                    .framebuffer()
                    .is_some_and(|f| p < f.end() && f.address < end)
        })
}
/// Build the AP and optional firmware wake root before any SIPI. All selected pages are in the
/// first 2 MiB. Keep the root and pages for a delayed SIPI after a timeout.
fn startup_root(pages: &[u64]) -> u64 {
    let links = physical::kernel_links();
    // SAFETY: this is the sole BSP initialization, before any AP may walk
    // these tables. No subsequent caller modifies the published entries.
    let tables = unsafe { &mut *(&raw mut STARTUP_TABLES) };
    for (index, slot) in deados_paging::KERNEL_SLOTS.into_iter().enumerate() {
        tables.pml4[slot] = links.upper[index] | deados_paging::KERNEL_SLOT_FLAGS[index];
    }
    tables.pml4[0] = physical::image_physical(&raw const tables.pdpt) | 3;
    tables.pdpt[0] = physical::image_physical(&raw const tables.directory) | 3;
    tables.directory[0] = physical::image_physical(&raw const tables.leaves) | 3;
    for &page in pages {
        assert!((TRAMPOLINE_START..TRAMPOLINE_END).contains(&page) && page % PAGE == 0);
        tables.leaves[(page / PAGE) as usize] = page | 1;
    }
    physical::image_physical(&raw const tables.pml4)
}

unsafe fn prepare_trampoline(page: u64, slot: usize, root: u64, entry: u64) -> bool {
    unsafe extern "C" {
        static ap_start: u8;
        static ap_end: u8;
        static ap_jump32: u8;
        static ap_jump64: u8;
        static ap_pm32: u8;
        static ap_lm64: u8;
        static ap_gdtr: u8;
        static ap_gdt: u8;
        static ap_root: u8;
        static ap_stack: u8;
        static ap_slot: u8;
        static ap_entry: u8;
    }
    let source = &raw const ap_start;
    let base = source as usize;
    let size = (&raw const ap_end) as usize - base;
    if size > PAGE as usize
        || size == 0
        || root >= 1 << 32
        || root & 4095 != 0
        || page & 4095 != 0
        || page >= 1 << 20
    {
        return false;
    }
    let off = |p: *const u8| p as usize - base;
    let fields = [
        (off(&raw const ap_jump32), 4),
        (off(&raw const ap_jump64), 4),
        (off(&raw const ap_gdtr) + 2, 4),
        (off(&raw const ap_root), 4),
        (off(&raw const ap_slot), 4),
        (off(&raw const ap_stack), 8),
        (off(&raw const ap_entry), 8),
    ];
    if fields
        .iter()
        .any(|&(at, n)| at.checked_add(n).is_none_or(|end| end > size))
    {
        return false;
    }
    // The boot owner granted this one retained low-RAM page, disjoint from
    // firmware, modules and other APs. No processor can execute it before SIPI.
    let dst = physical::window::<u8>(page);
    unsafe {
        core::ptr::write_bytes(dst, 0, PAGE as usize);
        core::ptr::copy_nonoverlapping(source, dst, size);
        let physical = |p: *const u8| (page + off(p) as u64) as u32;
        for (at, value) in [
            (off(&raw const ap_jump32), physical(&raw const ap_pm32)),
            (off(&raw const ap_jump64), physical(&raw const ap_lm64)),
            (off(&raw const ap_gdtr) + 2, physical(&raw const ap_gdt)),
            (off(&raw const ap_root), root as u32),
            (off(&raw const ap_slot), slot as u32),
        ] {
            dst.add(at).cast::<u32>().write_unaligned(value);
        }
        dst.add(off(&raw const ap_stack))
            .cast::<u64>()
            .write_unaligned(if slot == 0 {
                (&raw mut WAKE_STACK.0).cast::<u8>().add(4096) as u64
            } else {
                stack_top(slot)
            });
        dst.add(off(&raw const ap_entry))
            .cast::<u64>()
            .write_unaligned(entry);
    }
    true
}

pub(crate) struct WakePages {
    pages: [u64; MAX_CPUS],
    count: usize,
    root: u64,
}

// The firmware entry makes just one call before switching to the retained
// kernel stack. Keep it separate from every parked AP's stack.
#[repr(align(16))]
struct WakeStack([u8; 4096]);
static mut WAKE_STACK: WakeStack = WakeStack([0; 4096]);

impl WakePages {
    pub(super) fn ready(&self) -> bool {
        current_apic_id() == 0
            && online_mask() == (1 << self.count) - 1
            && CPUS[1..self.count]
                .iter()
                .all(|c| c.state.load(Acquire) == IDLE)
    }

    pub(super) fn vector(&self) -> u32 {
        self.pages[0] as u32
    }

    /// SAFETY: the boot owner supplies the permanent long mode entry.
    pub(super) unsafe fn prepare(&self, entry: u64) -> bool {
        self.ready() && unsafe { prepare_trampoline(self.pages[0], 0, self.root, entry) }
    }

    // After S3 or a failed SLP_EN write, restart exactly the parked set.
    // The BSP must never dispatch into a mailbox without a live owner.
    pub(super) fn restart(&self) {
        for slot in 1..self.count {
            let cpu = &CPUS[slot];
            assert_eq!(cpu.state.load(Acquire), PARKED);
            cpu.polling.store(false, SeqCst);
            cpu.state.store(STARTING, Release);
            assert!(
                start_ipi(cpu.apic_id.load(Relaxed), self.pages[slot])
                    && wait(1_000_000, || cpu.state.load(Acquire) != STARTING)
                    && cpu.state.load(Acquire) == IDLE,
                "S3 CPU {slot} restart"
            );
            ONLINE.fetch_or(1 << slot, Release);
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: S3 CPUs online={}",
            online_count()
        );
        // The wake can restart each processor's counter separately.
        compare_counters();
    }
}

const WAKE_APIC: [u64; 4] = [0x80, 0xf0, 0x350, 0x360];
pub(super) fn save_lapic() -> [u32; 4] {
    let base = APIC_REGISTERS.load(Acquire);
    WAKE_APIC.map(|reg| read_apic(base, reg))
}

pub(super) fn resume_lapic(saved: [u32; 4]) -> bool {
    let base = APIC_REGISTERS.load(Acquire);
    let status = read_msr(APIC_MSR);
    if status & (X2APIC | BASE_MASK | APIC_ENABLE) != APIC.load(Acquire) | APIC_ENABLE
        || current_apic_id() != 0
    {
        return false;
    }
    for (reg, value) in WAKE_APIC.into_iter().zip(saved) {
        write_apic(base, reg, value);
    }
    read_apic(base, 0xf0) == saved[1]
}

pub(crate) fn initialize(
    boot: &BootInfo<'_>,
    info_start: u64,
    info_end: u64,
    mmio: &mut crate::drivers::hal::BootMmio,
    setup: impl FnOnce(&Topology, &mut crate::drivers::hal::BootMmio),
) -> Option<WakePages> {
    let mut wake = None;
    let mut serial = Serial::emergency();
    let bsp = current_apic_id();
    CPUS[0].apic_id.store(bsp, Relaxed);
    CPUS[0].state.store(IDLE, Release);
    let result = (|| -> Result<(), &'static str> {
        let cpu = __cpuid(1);
        if cpu.edx & (1 << 9) == 0 || cpu.edx & (1 << 5) == 0 {
            return Err("no local APIC/MSR");
        }
        let mut catalog = Catalog::empty();
        let physical = Firmware(boot);
        catalog
            .load(&physical, boot.acpi_rsdp().ok_or("missing RSDP")?)
            .map_err(|_| "ACPI catalog")?;
        let topology = Topology::discover(&catalog, &physical, bsp).map_err(|_| "MADT topology")?;
        let base = topology.local_apic;
        let msr = read_msr(APIC_MSR);
        if msr & X2APIC != 0 || msr & BASE_MASK != base || msr & APIC_ENABLE == 0 {
            return Err("unsupported APIC mode/base");
        }
        // The common boot mapper rejects overlap with RAM and prior devices.
        let registers = unsafe { mmio.map(boot, base, PAGE) }?;
        if (unsafe { registers.read32(0x20) }.ok_or("APIC register")? >> 24) as u8 != bsp {
            return Err("BSP APIC identity");
        }
        let virtual_base = registers.virtual_start();
        APIC_REGISTERS.store(virtual_base, Release);
        APIC.store(base, Release);
        apic_eoi_address.store(virtual_base + 0xb0, Release);
        // BSP retains BIOS virtual-wire LINT0/PIC configuration; no I/O APIC
        // routing changes. Enable the software LAPIC and use its spurious gate.
        unsafe {
            registers.write32(0xf0, 0x1ff).ok_or("APIC register")?;
            registers.write32(0x80, 0).ok_or("APIC priority")?;
        }
        setup(&topology, mmio);
        let want_wake = boot
            .command()
            .split_ascii_whitespace()
            .any(|s| s == "qemu-s3");
        if (topology.processors().len() == 1 && !want_wake)
            || boot
                .command()
                .split_ascii_whitespace()
                .any(|s| s == "nosmp")
        {
            return Ok(());
        }
        let clock = Clock::new().map_err(|_| "startup clock")?;
        TSC_HZ.store(clock.frequency(), Relaxed);
        let mut pages = [0; MAX_CPUS];
        let mut count = 1;
        let mut next = TRAMPOLINE_START;
        for slot in 1..topology.processors().len() {
            let Some(page) = low_page(boot, info_start, info_end, next) else {
                let _ = writeln!(serial, "deados: cpu {slot} has no low RAM trampoline");
                break;
            };
            pages[count] = page;
            count += 1;
            next = page + PAGE;
        }
        // Assign the BSP last. Enabling S3 must not take a startup page
        // away from an AP or change the page tables after a SIPI.
        if want_wake && count == topology.processors().len() && bsp == 0 {
            pages[0] = low_page(boot, info_start, info_end, next).unwrap_or(0);
        }
        let first = usize::from(pages[0] == 0);
        let root = startup_root(&pages[first..count]);
        for (index, (p, &page)) in topology.processors()[1..]
            .iter()
            .zip(&pages[1..count])
            .enumerate()
        {
            let slot = index + 1;
            if !unsafe { prepare_trampoline(page, slot, root, ap_main as *const () as u64) } {
                return Err("AP trampoline geometry");
            }
            let cpu = &CPUS[slot];
            cpu.apic_id.store(p.apic_id, Relaxed);
            cpu.state.store(STARTING, Release);
            let sent = start_ipi(p.apic_id, page);
            if sent {
                let _ = wait(1_000_000, || cpu.state.load(Acquire) != STARTING);
            }
            if cpu
                .state
                .compare_exchange(STARTING, FAILED, AcqRel, Acquire)
                .is_ok()
            {
                let _ = writeln!(
                    serial,
                    "deados: cpu {slot} apic={} failed startup",
                    p.apic_id
                );
                continue;
            }
            if cpu.state.load(Acquire) == IDLE {
                ONLINE.fetch_or(1 << slot, Release);
                let _ = writeln!(
                    serial,
                    "deados: cpu {slot} apic={} uid={} online",
                    p.apic_id, p.uid
                );
            } else {
                let _ = writeln!(
                    serial,
                    "deados: cpu {slot} apic={} rejected startup",
                    p.apic_id
                );
            }
        }
        if pages[0] != 0 && online_count() as usize == count {
            wake = Some(WakePages { pages, count, root });
        }
        Ok(())
    })();
    if let Err(reason) = result {
        crate::drivers::bootlog::line(format_args!("deados: SMP limited: {reason}"));
    }
    let _ = writeln!(
        serial,
        "deados: SMP online={} mask={:#x} bsp_apic={bsp}",
        online_count(),
        online_mask()
    );
    if online_count() > 1 {
        verify_workers();
        compare_counters();
    }
    wake
}

fn halt_forever() -> ! {
    loop {
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}
unsafe extern "C" fn ap_main(slot: u32) -> ! {
    let slot = slot as usize;
    if !(1..MAX_CPUS).contains(&slot) {
        halt_forever();
    }
    let cpu = &CPUS[slot];
    let base = APIC.load(Acquire);
    let registers = APIC_REGISTERS.load(Acquire);
    if cpu.state.load(Acquire) != STARTING
        || base == 0
        || registers == 0
        || current_apic_id() != cpu.apic_id.load(Relaxed)
    {
        halt_forever();
    }
    // Each AP has its own stack, descriptor tables, TSS and syscall lane.
    // User slices retire to the boot root on return.
    unsafe {
        faults::install_ap(slot, stack_top(slot));
        physical::activate(physical::boot_root());
    }
    let msr = read_msr(APIC_MSR);
    if msr & BASE_MASK != base || msr & X2APIC != 0 {
        cpu.state.store(FAILED, Release);
        halt_forever();
    }
    if msr & APIC_ENABLE == 0 {
        unsafe {
            write_msr(APIC_MSR, msr | APIC_ENABLE);
        }
    }
    if (read_apic(registers, 0x20) >> 24) as u8 != cpu.apic_id.load(Relaxed) {
        cpu.state.store(FAILED, Release);
        halt_forever();
    }
    // APIC version's maximum LVT index describes the optional entries.
    let max = (read_apic(registers, 0x30) >> 16) & 0xff;
    for offset in [0x320, 0x350, 0x360, 0x370] {
        write_apic(registers, offset, 1 << 16);
    }
    if max >= 4 {
        write_apic(registers, 0x340, 1 << 16);
    }
    if max >= 5 {
        write_apic(registers, 0x330, 1 << 16);
    }
    if max >= 6 {
        write_apic(registers, 0x2f0, 1 << 16);
    }
    write_apic(registers, 0x80, 0);
    write_apic(registers, 0xf0, 0x1ff);
    if cpu
        .state
        .compare_exchange(STARTING, IDLE, AcqRel, Acquire)
        .is_err()
    {
        halt_forever();
    }
    ap_idle(slot)
}
#[unsafe(no_mangle)]
extern "C" fn ap_idle(slot: usize) -> ! {
    // The owner usually publishes the next slice right after it services the
    // request that ended the previous one. A polling AP needs no wake IPI.
    const POLL_US: u64 = 1_000;
    let cpu = &CPUS[slot];
    let poll = interval(POLL_US);
    let mut polled: Option<u64> = None;
    loop {
        match cpu.state.load(Acquire) {
            USER_READY => {
                if cpu
                    .state
                    .compare_exchange(USER_READY, USER_RUNNING, AcqRel, Acquire)
                    .is_err()
                {
                    continue;
                }
                // SAFETY: claiming the published slice makes this the sole
                // mailbox owner. The BSP may request a stop but cannot edit it.
                let slice = unsafe { cpu.user.get().read() };
                cpu.user_started.store(ticks(), Relaxed);
                unsafe {
                    user::enter_on(
                        slot,
                        slice.root,
                        &raw const (*cpu.user.get()).context,
                        slice.teb,
                    )
                }
            }
            READY => {
                if cpu
                    .state
                    .compare_exchange(READY, BUSY, AcqRel, Acquire)
                    .is_err()
                {
                    continue;
                }
                polled = None;
                let at = cpu.address.load(Relaxed);
                let len = cpu.length.load(Relaxed);
                let value = cpu.value.load(Relaxed);
                let start = ticks();
                // SAFETY: the BSP lends a disjoint mutable kernel-RAM span
                // and waits for DONE before reusing it. No AP can modify the
                // mailbox until this release; no user memory or MMIO is lent.
                unsafe {
                    core::ptr::write_bytes(at as *mut u8, value, len);
                }
                cpu.busy_ticks
                    .fetch_add(ticks().wrapping_sub(start), Relaxed);
                cpu.completed.fetch_add(1, Relaxed);
                cpu.state.store(DONE, Release);
            }
            COMPARE => {
                if cpu
                    .state
                    .compare_exchange(COMPARE, BUSY, AcqRel, Acquire)
                    .is_err()
                {
                    continue;
                }
                polled = None;
                while COUNTER_ACTIVE.load(Acquire) {
                    sample_counter();
                    COUNTER_ROUNDS.fetch_add(1, Release);
                }
                cpu.state.store(DONE, Release);
            }
            STOPPING => {
                cpu.state.store(PARKED, Release);
                halt_forever();
            }
            _ => {
                let since = *polled.get_or_insert_with(|| {
                    cpu.polling.store(true, SeqCst);
                    ticks()
                });
                if ticks().wrapping_sub(since) < poll {
                    core::hint::spin_loop();
                    continue;
                }
                // Pairs with launch_user: either the publisher sees polling
                // clear and sends a wake, or this check sees its slice.
                cpu.polling.store(false, SeqCst);
                if matches!(
                    cpu.state.load(SeqCst),
                    USER_READY | READY | COMPARE | STOPPING
                ) {
                    continue;
                }
                // IF is clear during the state check. A pending work IPI is
                // delivered across STI's interrupt shadow, waking HLT.
                unsafe {
                    asm!("sti", "hlt", "cli", options(nostack));
                }
                polled = None;
            }
        }
    }
}

/// Publish one sealed user root and a copy of the selected thread context.
/// The caller holds the World.
pub(crate) fn launch_user(slot: usize, root: u64, teb: u64, context: Context) {
    assert!(slot > 0 && online_mask() & (1 << slot) != 0);
    let cpu = &CPUS[slot];
    assert_eq!(cpu.state.load(Acquire), IDLE);
    cpu.stop.store(false, Relaxed);
    cpu.user_root.store(root, Relaxed);
    cpu.user_launched.store(ticks(), Relaxed);
    unsafe {
        cpu.user.get().write(UserSlice {
            root,
            teb,
            context,
            cause: UserReturn::Preempted,
            elapsed: 0,
        })
    };
    cpu.state.store(USER_READY, SeqCst);
    // A polling AP claims the slice without a wake. An undelivered start
    // can still be safely cancelled by request_stop.
    if !cpu.polling.load(SeqCst) {
        let _ = post_ipi(cpu.apic_id.load(Relaxed), WORK_VECTOR);
    }
}

/// Stop before any user buffer, page table, or device owner is touched.
pub(crate) fn request_stop(slot: usize) {
    let cpu = &CPUS[slot];
    // The interrupt waits while the AP is in the kernel. This flag does not.
    cpu.stop.store(true, Relaxed);
    // If the AP hasn't claimed the slice, the original context already is
    // the correct result. Never acknowledge a running slice from the BSP.
    if cpu
        .state
        .compare_exchange(USER_READY, USER_DONE, AcqRel, Acquire)
        .is_ok()
    {
        return;
    }
    match cpu.state.load(Acquire) {
        USER_RUNNING => {
            let _ = post_ipi(cpu.apic_id.load(Relaxed), STOP_VECTOR);
        }
        USER_DONE => {}
        other => panic!("unexpected user slice state {other}"),
    }
}
pub(crate) fn join_user(slot: usize) -> UserResult {
    let cpu = &CPUS[slot];
    if !wait(2_000_000, || cpu.state.load(Acquire) == USER_DONE) {
        let _ = writeln!(
            Serial::emergency(),
            "deados: cpu {slot} user root not retired"
        );
        super::stop(0x11);
    }
    let slice = unsafe { cpu.user.get().read() };
    if slice.elapsed != 0 && cpu.user_slices.load(Acquire) == 1 {
        let _ = writeln!(
            Serial::emergency(),
            "deados: cpu {slot} first CPL3 slice returned ticks={}",
            slice.elapsed
        );
    }
    cpu.state.store(IDLE, Release);
    UserResult {
        context: slice.context,
        cause: slice.cause,
        elapsed: slice.elapsed,
    }
}

/// The AP is stopped in a CPL0 entry with IF clear, and its context is either
/// completely saved or terminal. CR3 reload drops all non-global user TLB
/// entries (PCID disabled); publish DONE only after the root is retired.
pub(crate) fn finish_user(cause: UserReturn, context: Option<Context>) -> ! {
    let slot = current_slot();
    assert!(slot > 0);
    let cpu = &CPUS[slot];
    assert_eq!(cpu.state.load(Acquire), USER_RUNNING);
    let elapsed = ticks().wrapping_sub(cpu.user_started.load(Relaxed));
    unsafe {
        physical::activate(physical::boot_root());
        let slice = cpu.user.get();
        if let Some(context) = context {
            (&raw mut (*slice).context).write(context);
        }
        (&raw mut (*slice).cause).write(cause);
        (&raw mut (*slice).elapsed).write(elapsed);
    }
    match cause {
        UserReturn::PageFault(_) => {
            cpu.user_page_faults.fetch_add(1, Relaxed);
        }
        UserReturn::Syscall => {
            cpu.user_syscalls.fetch_add(1, Relaxed);
        }
        _ => {}
    }
    cpu.user_ticks.fetch_add(elapsed, Relaxed);
    cpu.user_slices.fetch_add(1, Relaxed);
    cpu.state.store(USER_DONE, Release);
    // A completed service or fault may be the only runnable user work.
    // Wake an idle BSP immediately instead of waiting for a full PIT tick.
    // The work vector merely acknowledges in the ISR; it never borrows World.
    if !matches!(cause, UserReturn::Preempted) {
        let _ = post_ipi(CPUS[0].apic_id.load(Relaxed), WORK_VECTOR);
    }
    idle_after_service(slot)
}

/// Abandon the short-lived syscall/trap frames. No destructor or borrow
/// survives the slice. Re-enter the permanent AP idle stack.
pub(crate) fn idle_after_service(slot: usize) -> ! {
    assert_eq!(current_slot(), slot);
    unsafe {
        asm!("mov rsp, {stack}", "call {idle}", "ud2",
            stack = in(reg) stack_top(slot), idle = sym ap_idle,
            in("rdi") slot, options(noreturn));
    }
}

pub(crate) fn stop_requested(slot: usize) -> bool {
    CPUS[slot].stop.load(Relaxed)
}
/// Interrupt the BSP's halt or user mode, so that it examines the World.
pub(crate) fn wake_owner() {
    let _ = post_ipi(CPUS[0].apic_id.load(Relaxed), WORK_VECTOR);
}
/// This AP entered a service that it performs itself. Return its user time.
pub(crate) fn pause_user(slot: usize) -> u64 {
    let cpu = &CPUS[slot];
    assert_eq!(cpu.state.load(Acquire), USER_RUNNING);
    let elapsed = ticks().wrapping_sub(cpu.user_started.load(Relaxed));
    cpu.user_ticks.fetch_add(elapsed, Relaxed);
    cpu.local_services.fetch_add(1, Relaxed);
    elapsed
}
pub(crate) fn add_kernel_time(slot: usize, elapsed: u64) {
    CPUS[slot].busy_ticks.fetch_add(elapsed, Relaxed);
}
pub(crate) fn resume_user(slot: usize) {
    CPUS[slot].user_started.store(ticks(), Relaxed);
}
/// Give this AP's live slice to another thread. The caller holds the World,
/// so no other processor is inspecting or stopping the slice.
pub(crate) fn switch_user(slot: usize, root: u64, teb: u64) {
    let cpu = &CPUS[slot];
    let now = ticks();
    if cpu.user_root.swap(root, Relaxed) != root {
        // SAFETY: the World's holder selected a sealed, live user root.
        unsafe { physical::activate(root) };
    }
    user::select_user_base(teb);
    cpu.user_slices.fetch_add(1, Relaxed);
    cpu.user_launched.store(now, Relaxed);
    cpu.user_started.store(now, Relaxed);
}
/// End this AP's live slice without a result. The caller holds the World and
/// has already saved or retired the thread.
pub(crate) fn retire_user(slot: usize) {
    let cpu = &CPUS[slot];
    // SAFETY: the permanent boot root maps this kernel code and stack.
    unsafe { physical::activate(physical::boot_root()) };
    cpu.user_slices.fetch_add(1, Relaxed);
    assert_eq!(cpu.state.swap(IDLE, AcqRel), USER_RUNNING);
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ap_user_interrupt(context: *const Context) -> ! {
    finish_user(UserReturn::Preempted, Some(unsafe { context.read() }))
}

/// Synchronous scoped work. The mutable input remains exclusively borrowed
/// until completion on every participating processor. Small work stays local.
pub(crate) fn fill(buffer: &mut [u8], value: u8) {
    fill_with_min(buffer, value, 64 * 1024);
}
fn fill_with_min(buffer: &mut [u8], value: u8, min: usize) {
    unsafe extern "C" {
        static __kernel_start: u8;
        static __kernel_end: u8;
    }
    let mask = online_mask();
    let start = buffer.as_mut_ptr() as usize;
    if mask == 1
        || buffer.len() < min * 2
        || current_apic_id() != CPUS[0].apic_id.load(Relaxed)
        || physical::current_root() != physical::boot_root()
        || start < (&raw const __kernel_start) as usize
        || start
            .checked_add(buffer.len())
            .is_none_or(|end| end > (&raw const __kernel_end) as usize)
    {
        buffer.fill(value);
        return;
    }
    let max = (buffer.len() / min)
        .saturating_sub(1)
        .min((mask.count_ones() - 1) as usize);
    let mut selected = [0usize; MAX_CPUS - 1];
    let mut count = 0;
    for i in 1..MAX_CPUS {
        if count == max {
            break;
        }
        if mask & (1 << i) != 0 && CPUS[i].state.load(Acquire) == IDLE {
            selected[count] = i;
            count += 1;
        }
    }
    if count == 0 {
        buffer.fill(value);
        return;
    }
    let chunk = buffer.len() / (count + 1);
    // Split at disjoint offsets before publishing any descriptor. The BSP
    // accesses only the tail until every AP's DONE has been acquired.
    let mut rest = buffer;
    for &slot in &selected[..count] {
        let (work, tail) = rest.split_at_mut(chunk);
        rest = tail;
        let cpu = &CPUS[slot];
        cpu.address.store(work.as_mut_ptr() as usize, Relaxed);
        cpu.length.store(work.len(), Relaxed);
        cpu.value.store(value, Relaxed);
        cpu.state.store(READY, Release);
        if !ipi(cpu.apic_id.load(Relaxed), WORK_VECTOR) {
            // If not claimed, the BSP can safely cancel this job. Otherwise
            // it must wait for completion, never abandon a live RAM loan.
            if cpu
                .state
                .compare_exchange(READY, BUSY, AcqRel, Acquire)
                .is_ok()
            {
                work.fill(value);
                cpu.state.store(DONE, Release);
            }
        }
    }
    rest.fill(value);
    for &slot in &selected[..count] {
        let cpu = &CPUS[slot];
        if !wait(2_000_000, || cpu.state.load(Acquire) == DONE) {
            let _ = writeln!(
                Serial::emergency(),
                "deados: cpu {slot} work did not return; kernel loan retained"
            );
            super::stop(0x11);
        }
        cpu.state.store(IDLE, Release);
    }
}
#[inline(never)]
fn verify_workers() {
    let count = online_count() as usize;
    let mut sample = [0u8; MAX_CPUS * 4096];
    fill_with_min(&mut sample[..count * 4096], 0xa5, 4096);
    assert!(sample[..count * 4096].iter().all(|&b| b == 0xa5));
    assert!(sample[count * 4096..].iter().all(|&b| b == 0));
    let mask = online_mask();
    for i in 1..MAX_CPUS {
        if mask & (1 << i) != 0 {
            let completed = CPUS[i].completed.load(Acquire);
            assert!(completed > 0, "AP did not execute verification work");
            let _ = writeln!(
                Serial::emergency(),
                "deados: cpu {i} kernel work completed={completed} ticks={}",
                CPUS[i].busy_ticks.load(Acquire)
            );
        }
    }
}
/// Compare this counter with the newest value read on either processor. The
/// load completes before the read, so a smaller value ran behind.
fn sample_counter() {
    let latest = COUNTER_LATEST.load(SeqCst);
    let now = stamp();
    if now < latest {
        COUNTER_BEHIND.store(true, Relaxed);
    }
    COUNTER_LATEST.fetch_max(now, SeqCst);
}
/// The counter keeps one rate in every power state (Intel SDM vol. 3,
/// "Invariant TSC"). A hypervisor often hides that bit, although it keeps the
/// virtual counters itself, so only the comparison below applies there.
fn counter_is_steady() -> bool {
    const HYPERVISOR: u32 = 1 << 31;
    const INVARIANT_TSC: u32 = 1 << 8;
    __cpuid(1).ecx & HYPERVISOR != 0
        || __cpuid(0x8000_0000).eax >= 0x8000_0007 && __cpuid(0x8000_0007).edx & INVARIANT_TSC != 0
}
/// Find the idle APs whose counters agree with the BSP's. Both sides sample
/// against one shared maximum. An offset in either direction shows up once it
/// exceeds the time a value takes to travel between the two processors, and
/// user threads cannot observe a smaller one either.
fn compare_counters() {
    const ROUNDS: u64 = 2048;
    let steady = counter_is_steady();
    let mut agreed = 1u32;
    for slot in 1..MAX_CPUS {
        if online_mask() & (1 << slot) == 0 {
            continue;
        }
        let cpu = &CPUS[slot];
        cpu.counter_in_step.store(false, Relaxed);
        if !steady {
            continue;
        }
        assert_eq!(cpu.state.load(Acquire), IDLE);
        COUNTER_LATEST.store(0, Relaxed);
        COUNTER_ROUNDS.store(0, Relaxed);
        COUNTER_BEHIND.store(false, Relaxed);
        COUNTER_ACTIVE.store(true, Relaxed);
        cpu.state.store(COMPARE, Release);
        // An AP that misses this wake takes no samples and stays out of step.
        let _ = ipi(cpu.apic_id.load(Relaxed), WORK_VECTOR);
        let mut rounds = 0;
        let sampled = wait(100_000, || {
            sample_counter();
            rounds += 1;
            rounds >= ROUNDS && COUNTER_ROUNDS.load(Acquire) >= ROUNDS
        });
        COUNTER_ACTIVE.store(false, Release);
        // Take back an unclaimed request. Otherwise the AP must finish first.
        if cpu
            .state
            .compare_exchange(COMPARE, IDLE, AcqRel, Acquire)
            .is_err()
        {
            if !wait(2_000_000, || cpu.state.load(Acquire) == DONE) {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: cpu {slot} counter comparison did not return"
                );
                super::stop(0x11);
            }
            cpu.state.store(IDLE, Release);
        }
        if sampled && !COUNTER_BEHIND.load(Relaxed) {
            cpu.counter_in_step.store(true, Relaxed);
            agreed |= 1 << slot;
        }
    }
    let _ = writeln!(
        Serial::emergency(),
        "deados: SMP clock mask={agreed:#x} steady={steady}"
    );
}
pub(crate) fn quiesce() {
    let mask = online_mask();
    for i in 1..MAX_CPUS {
        if mask & (1 << i) != 0 {
            let cpu = &CPUS[i];
            assert_eq!(cpu.state.load(Acquire), IDLE);
            cpu.state.store(STOPPING, Release);
            let sent = ipi(cpu.apic_id.load(Relaxed), WORK_VECTOR);
            if !sent || !wait(1_000_000, || cpu.state.load(Acquire) == PARKED) {
                super::stop(0x11);
            }
            ONLINE.fetch_and(!(1 << i), Release);
            let _ = writeln!(
                Serial::emergency(),
                "deados: cpu {i} parked work_completed={} user_slices={} user_ticks={} page_faults={} syscalls={} local={}",
                cpu.completed.load(Acquire),
                cpu.user_slices.load(Acquire),
                cpu.user_ticks.load(Acquire),
                cpu.user_page_faults.load(Acquire),
                cpu.user_syscalls.load(Acquire),
                cpu.local_services.load(Acquire)
            );
        }
    }
}
