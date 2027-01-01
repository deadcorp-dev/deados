//! Permanent CPU descriptors and a registered page-fault recovery boundary.
use core::arch::{asm, global_asm};
use deados_kernel::memory::PageCause;
global_asm!(include_str!("faults.S"));
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Gate {
    low: u16,
    selector: u16,
    ist: u8,
    flags: u8,
    middle: u16,
    high: u32,
    reserved: u32,
}
impl Gate {
    const EMPTY: Self = Self {
        low: 0,
        selector: 0,
        ist: 0,
        flags: 0,
        middle: 0,
        high: 0,
        reserved: 0,
    };
    fn new(address: u64, ist: u8) -> Self {
        Self {
            low: address as u16,
            selector: 8,
            ist,
            flags: 0x8e,
            middle: (address >> 16) as u16,
            high: (address >> 32) as u32,
            reserved: 0,
        }
    }
}
#[repr(C, packed)]
pub(super) struct Descriptor {
    limit: u16,
    base: u64,
}
#[repr(C, align(16))]
struct Stack<const N: usize>([u8; N]);
#[repr(C, align(16))]
struct Tss([u8; 104]);
static mut IDT: [Gate; 256] = [Gate::EMPTY; 256];
// User selectors follow the WDK AMD64 KGDT64_* values (ksamd64.inc, SDK
// 10.0.26100): R3_CMCODE 0x20, R3_DATA 0x28, R3_CODE 0x30, SYS_TSS 0x40 and
// R3_CMTEB 0x50. Programs can read these selectors. Kernel selectors are private.
const GDT_ENTRIES: usize = 11;
pub(super) const CMTEB_INDEX: usize = 10;
static mut GDT: [u64; GDT_ENTRIES] = [0; GDT_ENTRIES];
static mut TSS: Tss = Tss([0; 104]);
// Recovery may edit an address space through the same memory owner as a
// syscall. Give that lane the same kernel stack budget; user commit is separate.
const TRAP_BYTES: usize = super::user::BSP_ENTRY_BYTES;
static mut TRAP: Stack<TRAP_BYTES> = Stack([0; TRAP_BYTES]);
static mut DOUBLE_FAULT: Stack<8192> = Stack([0; 8192]);
static mut NMI: Stack<8192> = Stack([0; 8192]);

// Hardware changes the busy bit of a loaded TSS descriptor. Each AP owns
// a disjoint GDT/TSS and dedicated exception stacks; only the immutable IDT
// is shared. APs use their local user trap stacks and return a stopped
// context to the BSP rather than invoking the process recovery callback.
#[repr(C, align(16))]
struct ApTables {
    gdt: [u64; GDT_ENTRIES],
    tss: Tss,
    double: Stack<8192>,
    nmi: Stack<8192>,
}
static mut AP_TABLES: [ApTables; super::smp::MAX_CPUS - 1] = [const {
    ApTables {
        gdt: [0; GDT_ENTRIES],
        tss: Tss([0; 104]),
        double: Stack([0; 8192]),
        nmi: Stack([0; 8192]),
    }
}; super::smp::MAX_CPUS - 1];

unsafe fn install_cpu_tables(gdt: *mut u64, tss: *mut u8, trap: u64, double: u64, nmi: u64) {
    let base = tss as u64;
    // The caller exclusively owns these permanent CPU-local tables and
    // stacks. LTR makes the TSS descriptor busy on this CPU only.
    unsafe {
        tss.add(4).cast::<u64>().write_unaligned(trap);
        tss.add(36).cast::<u64>().write_unaligned(double);
        tss.add(44).cast::<u64>().write_unaligned(nmi);
        tss.add(102).cast::<u16>().write_unaligned(104);
        for (i, value) in [
            0,
            0x00af9b000000ffff, // 0x08 kernel code
            0x00cf93000000ffff, // 0x10 kernel data
            0,
            0x00cffb000000ffff, // 0x23 user compatibility-mode code (D=1, L=0)
            0x00cff3000000ffff, // 0x2b user data and stack
            0x00affb000000ffff, // 0x33 user 64-bit code
            0,
            103 | ((base & 0xffffff) << 16) | (0x89 << 40) | (((base >> 24) & 0xff) << 56),
            base >> 32,
            teb_descriptor(0), // 0x53 per-CPU 32-bit TEB, rewritten per thread
        ]
        .into_iter()
        .enumerate()
        {
            gdt.add(i).write(value);
        }
        let descriptor = Descriptor {
            limit: (GDT_ENTRIES * core::mem::size_of::<u64>() - 1) as u16,
            base: gdt as u64,
        };
        asm!("lgdt [{}]",in(reg)&raw const descriptor,options(readonly,nostack,preserves_flags));
        asm!("mov ax, 0x10","mov ds, ax","mov es, ax","mov ss, ax","mov ax, 0x40","ltr ax",out("ax") _,options(nostack,preserves_flags));
    }
}
unsafe fn load_idt() {
    let descriptor = Descriptor {
        limit: 4095,
        base: (&raw const IDT) as u64,
    };
    unsafe {
        asm!("lidt [{}]",in(reg)&raw const descriptor,options(readonly,nostack,preserves_flags));
    }
}
// Only the explicit early boot verification mode installs this IDT. The
// normal user exception and interrupt paths are not compatibility-aware yet.
static mut COMPAT_IDT: [Gate; 256] = [Gate::EMPTY; 256];

/// Sole BSP, IF disabled, before AP startup. An entry with CS.L=0 and
/// CS.D=1 selects the 32-bit compatibility submode of IA-32e mode.
pub(super) unsafe fn prepare_compat_idt(teb: u32) -> Descriptor {
    unsafe extern "C" {
        static compat_exception_table: [u64; 32];
        static compat_unexpected: u8;
        static compat_return: u8;
    }
    let bytes = deados_kernel::process::startup::TEB_BYTES32 as u64;
    let base = u64::from(teb);
    assert!(base & 4095 == 0 && deados_paging::UserLayout::Compat32.contains(base, bytes));
    unsafe {
        (&raw mut GDT)
            .cast::<u64>()
            .add(CMTEB_INDEX)
            .write(teb_descriptor(teb));
        let gates = (&raw mut COMPAT_IDT).cast::<Gate>();
        for index in 0..256 {
            let address = match index {
                0..=31 => (&raw const compat_exception_table)
                    .cast::<u64>()
                    .add(index)
                    .read(),
                0x81 => (&raw const compat_return) as u64,
                _ => (&raw const compat_unexpected) as u64,
            };
            let mut gate = Gate::new(
                address,
                match index {
                    8 => 1,
                    2 => 2,
                    _ => 0,
                },
            );
            if index == 0x81 {
                gate.flags = 0xee; // DPL3, private verification return only.
            }
            gates.add(index).write(gate);
        }
        Descriptor {
            limit: 4095,
            base: (&raw const COMPAT_IDT) as u64,
        }
    }
}
/// Boot root and kernel segments have been restored by the assembly return.
pub(super) unsafe fn clear_compat_descriptor() {
    unsafe {
        (&raw mut GDT)
            .cast::<u64>()
            .add(CMTEB_INDEX)
            .write(teb_descriptor(0));
    }
}

/// Byte-granular, present, writable DPL3 data segment for one 32-bit TEB.
/// A zero base is the inert value used for threads without a 32-bit TEB,
/// so a user load of selector 0x53 never reaches a non-present descriptor.
pub(super) const fn teb_descriptor(base: u32) -> u64 {
    let base = base as u64;
    let limit = deados_kernel::process::startup::TEB_BYTES32 as u64 - 1;
    assert!(limit <= 0xffff);
    limit | ((base & 0xffffff) << 16) | (0xf3 << 40) | (1 << 54) | ((base >> 24) << 56)
}

/// Each CPU owns one GDT; its TEB descriptor is changed only by that CPU
/// while it is stopped in CPL0 with IF clear, immediately before user return.
pub(super) fn gdt(slot: usize) -> u64 {
    assert!(slot < super::smp::MAX_CPUS);
    if slot == 0 {
        (&raw mut GDT) as u64
    } else {
        unsafe { (&raw mut (*(&raw mut AP_TABLES).cast::<ApTables>().add(slot - 1)).gdt) as u64 }
    }
}

/// The CPU slot that owns the loaded GDT. Kernel entries do not change the
/// GDTR, so this holds in any of them, before or after SWAPGS. System calls
/// ask for it, and SGDT does not leave a virtual machine as CPUID does.
pub(super) fn gdt_slot() -> Option<usize> {
    let mut loaded = Descriptor { limit: 0, base: 0 };
    unsafe {
        asm!("sgdt [{}]",in(reg)&raw mut loaded,options(nostack,preserves_flags));
    }
    let base = loaded.base;
    (0..super::smp::MAX_CPUS).find(|&slot| gdt(slot) == base)
}

/// Slot was granted once by the startup mailbox; IF remains clear.
pub(super) unsafe fn install_ap(slot: usize, stack: u64) {
    assert!((1..super::smp::MAX_CPUS).contains(&slot));
    unsafe {
        let ap = (&raw mut AP_TABLES).cast::<ApTables>().add(slot - 1);
        let gdt = (&raw mut (*ap).gdt).cast::<u64>();
        let tss = (&raw mut (*ap).tss).cast::<u8>();
        let double = (&raw mut (*ap).double).cast::<u8>() as u64 + 8192;
        let nmi = (&raw mut (*ap).nmi).cast::<u8>() as u64 + 8192;
        install_cpu_tables(gdt, tss, stack, double, nmi);
        load_idt();
    }
}

/// Install permanent descriptors before any user transition. The caller grants
/// this stopped boot CPU sole descriptor/stack ownership for the kernel lifetime.
pub(super) unsafe fn install() {
    unsafe extern "C" {
        static exception_table: [u64; 256];
    }
    let tss = (&raw mut TSS).cast::<u8>();
    let trap = (&raw mut TRAP).cast::<u8>() as u64 + TRAP_BYTES as u64;
    let double = (&raw mut DOUBLE_FAULT).cast::<u8>() as u64 + 8192;
    let nmi = (&raw mut NMI).cast::<u8>() as u64 + 8192;
    // SAFETY: initialized writable TSS bytes have one permanent boot owner.
    unsafe {
        install_cpu_tables((&raw mut GDT).cast::<u64>(), tss, trap, double, nmi);
        let gates = (&raw mut IDT).cast::<Gate>();
        for index in 0..256 {
            let address = (&raw const exception_table).cast::<u64>().add(index).read();
            let mut gate = Gate::new(
                address,
                match index {
                    8 => 1,
                    2 => 2,
                    _ => 0,
                },
            );
            if index == SYSTEM_SERVICE_VECTOR || index == 3 {
                // INT3 checks the gate privilege just like INT n. Permit the
                // user breakpoint vector so the exception dispatcher receives
                // #BP and its post-instruction RIP instead of #GP.
                gate.flags = 0xee;
            }
            gates.add(index).write(gate);
        }
        load_idt();
    }
}

#[repr(C)]
struct Frame {
    vector: u64,
    error: u64,
    rip: u64,
    cs: u64,
    flags: u64,
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageFault {
    pub address: u64,
    pub error: u64,
    pub pc: u64,
    pub sp: u64,
}
impl PageFault {
    pub(crate) fn cause(&self) -> PageCause {
        PageCause::from_amd64(self.error)
    }
    /// The same fault for the thread's exception handlers.
    pub(crate) fn unresolved(&self) -> UserFault {
        UserFault {
            vector: 14,
            error: self.error,
            pc: self.pc,
            address: self.address,
        }
    }
}
type Recovery = unsafe fn(PageFault) -> bool;
static mut RECOVERY: Option<Recovery> = None;

#[derive(Clone, Copy, Debug)]
pub(crate) struct UserFault {
    pub vector: u8,
    pub error: u64,
    pub pc: u64,
    pub address: u64,
}
impl UserFault {
    pub(crate) fn page_cause(&self) -> Option<PageCause> {
        (self.vector == 14).then(|| PageCause::from_amd64(self.error))
    }
}
/// Receives a synchronous CPL3 exception with the complete interrupted
/// context. It must either redirect the thread or retire it; it never returns.
type Disposition = unsafe fn(UserFault, super::user::Context) -> !;
static mut DISPOSITION: Option<Disposition> = None;

/// Register the process owner's terminal fault handoff once on the stopped CPU.
/// It must retire the interrupted root and never resume its invalid context.
pub(crate) unsafe fn install_disposition(callback: Disposition) {
    assert!(unsafe { (&raw const DISPOSITION).read() }.is_none());
    unsafe { (&raw mut DISPOSITION).write(Some(callback)) };
}

/// Install once on the stopped boot CPU after publishing the policy owner.
/// The callback is entered only from CPL3, with IF clear and all user register
/// state retained. It must restore the faulting root before returning true.
pub(crate) unsafe fn install_recovery(callback: Recovery) {
    unsafe {
        (&raw mut RECOVERY).write(Some(callback));
    }
}

/// The CPL3 stubs save r15..rax immediately below the vector, error and
/// hardware frame, and FXSAVE in their aligned local area.
unsafe fn interrupted(frame: &Frame, fx: *const [u8; 512]) -> super::user::Context {
    let words = (frame as *const Frame).cast::<u64>();
    let gpr = unsafe { core::slice::from_raw_parts(words.sub(15), 15) };
    super::user::Context {
        r15: gpr[0],
        r14: gpr[1],
        r13: gpr[2],
        r12: gpr[3],
        r11: gpr[4],
        r10: gpr[5],
        r9: gpr[6],
        r8: gpr[7],
        rdi: gpr[8],
        rsi: gpr[9],
        rbp: gpr[10],
        rbx: gpr[11],
        rdx: gpr[12],
        rcx: gpr[13],
        rax: gpr[14],
        rip: frame.rip,
        flags: frame.flags,
        rsp: unsafe { words.add(5).read() },
        fx: unsafe { fx.read() },
        cs: frame.cs,
        ss: unsafe { words.add(6).read() },
    }
}

/// Hand a synchronous CPL3 exception and its exact context to the owner.
/// An AP publishes it through its mailbox; the BSP calls the disposition.
unsafe fn dispose_user(fault: UserFault, context: super::user::Context, frame: &Frame) -> ! {
    if super::smp::current_slot() != 0 {
        super::smp::finish_user(super::smp::UserReturn::Fault(fault), Some(context));
    }
    match unsafe { (&raw const DISPOSITION).read() } {
        Some(dispose) => unsafe { dispose(fault, context) },
        None => unsafe { exception_report(frame) },
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn page_fault_recover(frame: *const Frame, fx: *const [u8; 512]) -> bool {
    // The dedicated CPL3 stub supplies the five-word prefix and CPU RSP/SS.
    let frame = unsafe { &*frame };
    let address: u64;
    unsafe {
        asm!("mov {}, cr2", out(reg) address, options(nomem, nostack, preserves_flags));
    }
    let context = unsafe { interrupted(frame, fx) };
    let fault = PageFault {
        address,
        error: frame.error,
        pc: frame.rip,
        sp: context.rsp,
    };
    if super::smp::current_slot() != 0 {
        // Hand back the fault metadata and exact context for owner-side recovery.
        super::smp::finish_user(super::smp::UserReturn::PageFault(fault), Some(context));
    }
    let recovery = unsafe { (&raw const RECOVERY).read() };
    if recovery.is_some_and(|callback| unsafe { callback(fault) }) {
        return true;
    }
    // An unresolved fault becomes the thread's access-violation exception.
    unsafe { dispose_user(fault.unresolved(), context, frame) }
}

/// Entry for every other synchronous CPL3 exception (user_exception_entry).
#[unsafe(no_mangle)]
unsafe extern "C" fn user_exception_capture(frame: *const Frame, fx: *const [u8; 512]) -> ! {
    let frame = unsafe { &*frame };
    // NMI, double fault and machine check stay system-fatal even when they
    // interrupted CPL3; so does any non-exception vector.
    if frame.vector >= 32 || matches!(frame.vector, 2 | 8 | 18) {
        unsafe { exception_report(frame) }
    }
    let context = unsafe { interrupted(frame, fx) };
    let fault = UserFault {
        vector: frame.vector as u8,
        error: frame.error,
        pc: frame.rip,
        address: 0,
    };
    unsafe { dispose_user(fault, context, frame) }
}
pub(super) const SYSTEM_SERVICE_VECTOR: usize = 0x2e;
const _: () = {
    assert!(core::mem::size_of::<Gate>() == 16);
    assert!(core::mem::size_of::<Descriptor>() == 10);
    // Selectors observed by user code: KGDT64_R3_CMCODE|3, R3_DATA|3,
    // R3_CODE|3 and R3_CMTEB|3, plus the TSS at KGDT64_SYS_TSS.
    assert!(4 * 8 + 3 == 0x23 && 5 * 8 + 3 == 0x2b && 6 * 8 + 3 == 0x33);
    assert!(CMTEB_INDEX * 8 + 3 == 0x53);
    // The legacy PIC block must stay clear of the NT user-callable vectors.
    assert!(SYSTEM_SERVICE_VECTOR < 0x30);
};
#[unsafe(no_mangle)]
unsafe extern "C" fn exception_report(frame: *const Frame) -> ! {
    // SAFETY: every assembly stub supplies these five initialized, aligned
    // words on its live CPU/IST stack, and this fatal callback never returns.
    let frame = unsafe { &*frame };
    let cr2: u64;
    unsafe {
        asm!("mov {}, cr2",out(reg)cr2,options(nomem,nostack,preserves_flags));
    }
    // Synchronous CPL3 exceptions reach their owner through
    // user_exception_capture with a complete context. This path is fatal.
    crate::drivers::bootlog::fatal(format_args!(
        "deados: exception vector={} error={:#x} rip={:#x} cs={:#x} cr2={cr2:#x}",
        frame.vector, frame.error, frame.rip, frame.cs
    ));
    crate::arch::stop(0x11)
}
