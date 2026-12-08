//! Permanent CPU descriptors and a registered page-fault recovery boundary.
use crate::drivers::serial::Serial;
use core::{
    arch::{asm, global_asm},
    fmt::Write,
};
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
struct Descriptor {
    limit: u16,
    base: u64,
}
#[repr(C, align(16))]
struct Stack<const N: usize>([u8; N]);
#[repr(C, align(16))]
struct Tss([u8; 104]);
static mut IDT: [Gate; 256] = [Gate::EMPTY; 256];
static mut GDT: [u64; 7] = [0; 7];
static mut TSS: Tss = Tss([0; 104]);
// Recovery may edit an address space through the same memory owner as a
// syscall. Give that lane the same kernel stack budget; user commit is separate.
const TRAP_BYTES: usize = 2097152;
static mut TRAP: Stack<TRAP_BYTES> = Stack([0; TRAP_BYTES]);
static mut DOUBLE_FAULT: Stack<8192> = Stack([0; 8192]);
static mut NMI: Stack<8192> = Stack([0; 8192]);

// Hardware changes the busy bit of a loaded TSS descriptor. Each AP owns
// a disjoint GDT/TSS and dedicated exception stacks; only the immutable IDT
// is shared. APs use their local user trap stacks and return a stopped
// context to the BSP rather than invoking the process recovery callback.
#[repr(C, align(16))]
struct ApTables {
    gdt: [u64; 7],
    tss: Tss,
    double: Stack<8192>,
    nmi: Stack<8192>,
}
static mut AP_TABLES: [ApTables; super::smp::MAX_CPUS - 1] = [const {
    ApTables {
        gdt: [0; 7],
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
            0x00af9b000000ffff,
            0x00cf93000000ffff,
            0x00cff3000000ffff,
            0x00affb000000ffff,
            103 | ((base & 0xffffff) << 16) | (0x89 << 40) | (((base >> 24) & 0xff) << 56),
            base >> 32,
        ]
        .into_iter()
        .enumerate()
        {
            gdt.add(i).write(value);
        }
        let descriptor = Descriptor {
            limit: 55,
            base: gdt as u64,
        };
        asm!("lgdt [{}]",in(reg)&raw const descriptor,options(readonly,nostack,preserves_flags));
        asm!("mov ax, 0x10","mov ds, ax","mov es, ax","mov ss, ax","mov ax, 0x28","ltr ax",out("ax") _,options(nostack,preserves_flags));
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
            gates.add(index).write(Gate::new(
                address,
                match index {
                    8 => 1,
                    2 => 2,
                    _ => 0,
                },
            ));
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
    pub rip: u64,
    pub rsp: u64,
}
type Recovery = unsafe fn(PageFault) -> bool;
static mut RECOVERY: Option<Recovery> = None;

#[derive(Clone, Copy, Debug)]
pub(crate) struct UserFault {
    pub vector: u8,
    pub error: u64,
    pub rip: u64,
    pub address: u64,
}
type Disposition = unsafe fn(UserFault) -> !;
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

#[unsafe(no_mangle)]
unsafe extern "C" fn page_fault_recover(frame: *const Frame, fx: *const [u8; 512]) -> bool {
    // The dedicated CPL3 stub supplies the five-word prefix and CPU RSP/SS.
    let frame = unsafe { &*frame };
    let address: u64;
    unsafe {
        asm!("mov {}, cr2", out(reg) address, options(nomem, nostack, preserves_flags));
    }
    let rsp = unsafe { (frame as *const Frame).cast::<u64>().add(5).read() };
    if super::smp::current_slot() != 0 {
        // page_fault_entry saved r15..rax immediately below the vector,
        // error and hardware frame; FXSAVE resides in its aligned local area.
        // Hand back the fault metadata and exact context for owner-side recovery.
        let gpr = unsafe {
            core::slice::from_raw_parts((frame as *const Frame).cast::<u64>().sub(15), 15)
        };
        let context = super::user::Context {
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
            rsp,
            fx: unsafe { fx.read() },
        };
        super::smp::finish_user(
            super::smp::UserReturn::PageFault(PageFault {
                address,
                error: frame.error,
                rip: frame.rip,
                rsp,
            }),
            Some(context),
        );
    }
    let recovery = unsafe { (&raw const RECOVERY).read() };
    match recovery {
        Some(callback) => unsafe {
            callback(PageFault {
                address,
                error: frame.error,
                rip: frame.rip,
                rsp,
            })
        },
        None => false,
    }
}
const _: () = {
    assert!(core::mem::size_of::<Gate>() == 16);
    assert!(core::mem::size_of::<Descriptor>() == 10);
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
    // Only synchronous application exceptions cross this handoff. NMI, double
    // fault, machine check and external interrupts retain the system-fatal path
    // even when hardware interrupted CPL3. Successful stack retry returns from
    // its separate ABI before reaching this terminal path.
    if frame.cs & 3 == 3 && frame.vector < 32 && !matches!(frame.vector, 2 | 8 | 18) {
        if super::smp::current_slot() != 0 {
            super::smp::finish_user(
                super::smp::UserReturn::Fault(UserFault {
                    vector: frame.vector as u8,
                    error: frame.error,
                    rip: frame.rip,
                    address: cr2,
                }),
                None,
            );
        }
        if let Some(dispose) = unsafe { (&raw const DISPOSITION).read() } {
            unsafe {
                dispose(UserFault {
                    vector: frame.vector as u8,
                    error: frame.error,
                    rip: frame.rip,
                    address: cr2,
                })
            }
        }
    }
    let _ = writeln!(
        Serial::emergency(),
        "deados: exception vector={} error={:#x} rip={:#x} cs={:#x} cr2={cr2:#x}",
        frame.vector,
        frame.error,
        frame.rip,
        frame.cs
    );
    crate::arch::stop(0x11)
}
