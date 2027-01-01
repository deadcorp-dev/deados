//! The CPU's register/MSR boundary. Scheduling and syscall policy are external.
use core::arch::{asm, global_asm};
global_asm!(include_str!("user.S"));
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Context {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub rbp: u64,
    pub rbx: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub r9: u64,
    pub r8: u64,
    pub r10: u64,
    pub rdx: u64,
    pub rax: u64,
    pub rip: u64,
    pub flags: u64,
    pub rsp: u64,
    pub rcx: u64,
    pub r11: u64,
    pub fx: [u8; 512],
    /// Interrupted user code selector: `USER_CODE` or `COMPAT_CODE`. Restore
    /// admits only those two; any other value resumes as 64-bit user code.
    pub cs: u64,
    pub ss: u64,
}
/// User selectors (WDK KGDT64_R3_CODE/R3_CMCODE/R3_DATA/R3_CMTEB, RPL 3).
pub(crate) const USER_CODE: u64 = 0x33;
pub(crate) const COMPAT_CODE: u64 = 0x23;
pub(crate) const USER_DATA: u64 = 0x2b;
impl Context {
    /// A thread that starts at `entry` with two arguments. The x64 convention
    /// has a return address and four home slots below `top`.
    pub(crate) fn new(entry: u64, top: u64, [first, second]: [u64; 2]) -> Self {
        let mut result = Self::with_code(entry, top - 40, USER_CODE);
        result.rcx = first;
        result.rdx = second;
        result
    }
    /// Initial IA-32e compatibility-mode thread. Entry and stack are 32-bit.
    pub(crate) fn new32(entry: u32, stack: u32) -> Self {
        Self::with_code(u64::from(entry), u64::from(stack), COMPAT_CODE)
    }
    pub(crate) fn is_compat(&self) -> bool {
        self.cs == COMPAT_CODE
    }
    fn with_code(entry: u64, stack: u64, cs: u64) -> Self {
        let mut result = Self {
            r15: 0,
            r14: 0,
            r13: 0,
            r12: 0,
            rbp: 0,
            rbx: 0,
            rdi: 0,
            rsi: 0,
            r9: 0,
            r8: 0,
            r10: 0,
            rdx: 0,
            rax: 0,
            rip: entry,
            flags: 0x202,
            rsp: stack,
            rcx: 0,
            r11: 0,
            fx: [0; 512],
            cs,
            ss: USER_DATA,
        };
        result.fx[..2].copy_from_slice(&0x037fu16.to_le_bytes());
        result.fx[24..28].copy_from_slice(&0x1f80u32.to_le_bytes());
        result
    }
}
/// What system calls need from a frame on every processor.
impl Context {
    /// How many arguments are in registers.
    pub(crate) const REGISTER_ARGUMENTS: usize = 4;
    /// The number of the requested service.
    #[inline(always)]
    pub(crate) fn service(&self) -> u64 {
        self.rax
    }
    /// What a completed call returns, before `split_result`.
    pub(crate) fn result(&self) -> u64 {
        self.rax
    }
    /// An argument in a register, counted from zero.
    #[inline(always)]
    pub(crate) fn arg(&self, index: usize) -> u64 {
        [self.r10, self.rdx, self.r8, self.r9][index]
    }
    pub(crate) fn set_args(&mut self, [first, second, third, fourth]: [u64; 4]) {
        self.r10 = first;
        self.rdx = second;
        self.r8 = third;
        self.r9 = fourth;
    }
    /// Where the caller stored an argument that is not in a register. A
    /// 32-bit caller stores all of them, each in 64 bits.
    pub(crate) fn arg_address(&self, index: usize) -> Option<u64> {
        self.rsp.checked_add(8 + index as u64 * 8)
    }
    #[inline(always)]
    pub(crate) fn set_result(&mut self, value: u64) {
        self.rax = value;
    }
    /// Give a 32-bit caller a 64-bit result in EDX:EAX, the x86 convention for
    /// 64-bit returns. Its RAX upper half does not survive compatibility mode.
    #[inline]
    pub(crate) fn split_result(&mut self) {
        if self.is_compat() {
            self.rdx = self.rax >> 32;
        }
    }
    #[inline(always)]
    pub(crate) fn pc(&self) -> u64 {
        self.rip
    }
    #[inline(always)]
    pub(crate) fn sp(&self) -> u64 {
        self.rsp
    }
    /// The upper halves of general registers are undefined after
    /// compatibility-mode execution (Intel SDM vol. 1, 3.4.1.1). RSP locates
    /// the argument slots and RIP is reported in faults.
    #[inline]
    pub(crate) fn discard_undefined(&mut self) {
        if self.is_compat() {
            self.rax &= 0xffff_ffff;
            self.rsp &= 0xffff_ffff;
            self.rip &= 0xffff_ffff;
        }
    }
    /// Whether the frame has only the privileges of user mode: IOPL and VM are
    /// clear. NT says nothing, because any program can set it with POPF (Intel
    /// SDM vol. 2). Kernel entry clears it before the kernel uses IRET.
    pub(crate) fn is_unprivileged(&self) -> bool {
        self.flags & ((3 << 12) | (1 << 17)) == 0
    }
    /// Keep only the flags that a system call returns to user mode.
    #[inline]
    pub(crate) fn restrict_flags(&mut self) {
        self.flags = (self.flags & 0x0000_0000_0024_0cd5) | 0x202;
    }
}
#[repr(C)]
struct Cpu {
    kernel_rsp: u64,
    user_rsp: u64,
    user_base: u64,
    slot: u64,
    /// CMTEB descriptor for the selected thread, installed on 32-bit return.
    teb_descriptor: u64,
    /// This CPU's GDT base (the CMTEB slot is at `CMTEB_INDEX`).
    gdt: u64,
}
impl Cpu {
    const fn new() -> Self {
        Self {
            kernel_rsp: 0,
            user_rsp: 0,
            user_base: 0,
            slot: 0,
            teb_descriptor: 0,
            gdt: 0,
        }
    }
}
/// A 32-bit thread's TEB base selects its FS descriptor. A 64-bit TEB above
/// 4 GiB yields the inert zero-base descriptor, never a truncated base.
fn teb_descriptor(base: u64) -> u64 {
    super::faults::teb_descriptor(u32::try_from(base).unwrap_or(0))
}
// Both BSP entry paths can create a process. The optimized image builder
// alone needs over 1 MiB, with caller and mapping frames live around it.
// A nested x86 spawn exceeded 2 MiB on the INT 2E path. Keep the trap and
// native syscall budgets together, separate from the small AP return stacks.
pub(super) const BSP_ENTRY_BYTES: usize = 4 * 1024 * 1024;
#[repr(C, align(16))]
struct Stack([u8; BSP_ENTRY_BYTES]);
static mut CPUS: [Cpu; super::smp::MAX_CPUS] = [const { Cpu::new() }; super::smp::MAX_CPUS];
const AP_STACK_BYTES: usize = 65536;
#[repr(C, align(16))]
struct ApStack([u8; AP_STACK_BYTES]);
static mut AP_STACKS: [ApStack; super::smp::MAX_CPUS - 1] =
    [const { ApStack([0; AP_STACK_BYTES]) }; super::smp::MAX_CPUS - 1];
static mut STACK: Stack = Stack([0; BSP_ENTRY_BYTES]);
// user.S and faults.S address these fields by constant offset.
const _: () = {
    assert!(core::mem::size_of::<Context>() == 672);
    assert!(core::mem::offset_of!(Context, rip) == 104);
    assert!(core::mem::offset_of!(Context, flags) == 112);
    assert!(core::mem::offset_of!(Context, rsp) == 120);
    assert!(core::mem::offset_of!(Context, rcx) == 128);
    assert!(core::mem::offset_of!(Context, r11) == 136);
    assert!(core::mem::offset_of!(Context, fx) == 144);
    assert!(core::mem::offset_of!(Context, cs) == 656);
    assert!(core::mem::offset_of!(Context, ss) == 664);
    assert!(core::mem::offset_of!(Cpu, user_rsp) == 8);
    assert!(core::mem::offset_of!(Cpu, user_base) == 16);
    assert!(core::mem::offset_of!(Cpu, slot) == 24);
    assert!(core::mem::offset_of!(Cpu, teb_descriptor) == 32);
    assert!(core::mem::offset_of!(Cpu, gdt) == 40);
    assert!(super::faults::CMTEB_INDEX * 8 == 0x50);
};
type TimerDispatch = unsafe fn(Context) -> *const Context;
static mut TIMER: Option<TimerDispatch> = None;
static mut WORK: Option<TimerDispatch> = None;
#[unsafe(no_mangle)]
static mut user_timer_enabled: u8 = 0;

/// Enable the user-mode scheduling tick on the BSP only. Kernel execution
/// is non-preemptible; its idle IRQ path never invokes the callback.
/// `work` runs when an AP returns a service request during BSP user mode.
pub(crate) unsafe fn install_timer(callback: TimerDispatch, work: TimerDispatch) {
    unsafe {
        (&raw mut TIMER).write(Some(callback));
        (&raw mut WORK).write(Some(work));
        (&raw mut user_timer_enabled).write(1);
    }
}
pub(super) fn timer_enabled() -> bool {
    // Written once, by the processor that asks.
    unsafe { (&raw const user_timer_enabled).read() != 0 }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn user_timer_dispatch(context: *const Context) -> *const Context {
    let dispatch = unsafe { (&raw const TIMER).read() }.expect("user scheduling timer");
    unsafe { dispatch(context.read()) }
}

/// AP user slices exist only after the dispatcher installed both callbacks.
#[unsafe(no_mangle)]
unsafe extern "C" fn user_work_dispatch(context: *const Context) -> *const Context {
    let dispatch = unsafe { (&raw const WORK).read() }.expect("user work dispatch");
    unsafe { dispatch(context.read()) }
}

/// Select the TEB for the executing processor's next return to user mode.
pub(crate) fn select_user_base(base: u64) {
    // Only the executing processor changes its own entry record, with IF
    // clear, after `enter_on` initialized it.
    unsafe {
        let cpu = (&raw mut CPUS).cast::<Cpu>().add(super::smp::current_slot());
        (&raw mut (*cpu).user_base).write(base);
        (&raw mut (*cpu).teb_descriptor).write(teb_descriptor(base));
    }
}

unsafe fn msr(index: u32, value: u64) {
    unsafe {
        asm!("wrmsr",in("ecx")index,in("eax")value as u32,in("edx")(value>>32) as u32,options(nomem,nostack));
    }
}
/// Initial entry owns the permanent CPU slot/trap stack and a retained sealed
/// root mapping the kernel, context and admitted user entry/stack. IF is clear.
pub(crate) unsafe fn enter(root: u64, context: *const Context, user_base: u64) -> ! {
    unsafe { enter_on(0, root, context, user_base) }
}

/// The caller owns this CPU's entry stack and has admitted its user root.
/// An AP returns through its mailbox, or holds the World for a short service.
pub(super) unsafe fn enter_on(
    slot: usize,
    root: u64,
    context: *const Context,
    user_base: u64,
) -> ! {
    unsafe extern "C" {
        fn user_restore(context: *const Context) -> !;
        fn syscall_entry();
        fn compat_syscall_entry();
    }
    assert!(slot < super::smp::MAX_CPUS);
    let stack = if slot == 0 {
        (&raw mut STACK).cast::<u8>() as u64 + BSP_ENTRY_BYTES as u64
    } else {
        (&raw mut AP_STACKS).cast::<u8>() as u64 + slot as u64 * AP_STACK_BYTES as u64
    };
    let cpu = unsafe { (&raw mut CPUS).cast::<Cpu>().add(slot) };
    unsafe {
        cpu.write(Cpu {
            kernel_rsp: stack,
            user_rsp: 0,
            user_base,
            slot: slot as u64,
            teb_descriptor: teb_descriptor(user_base),
            gdt: super::faults::gdt(slot),
        });
        let low: u32;
        let high: u32;
        asm!("rdmsr",in("ecx")0xc0000080u32,out("eax")low,out("edx")high,options(nomem,nostack));
        msr(0xc0000080, ((u64::from(high) << 32) | u64::from(low)) | 1);
        // STAR: SYSCALL CS=0x08/SS=0x10; SYSRET base 0x23 selects the user
        // selectors CS32=0x23, SS=0x2b and CS64=0x33.
        msr(0xc0000081, 0x0023_0008_0000_0000);
        msr(0xc0000082, syscall_entry as *const () as u64);
        // CSTAR: AMD processors accept SYSCALL in compatibility mode. Intel
        // raises #UD for it; this entry reports the same #UD on both vendors.
        msr(0xc0000083, compat_syscall_entry as *const () as u64);
        msr(
            0xc0000084,
            (1 << 9) | (1 << 10) | (1 << 8) | (1 << 14) | (1 << 18),
        );
        msr(0xc0000101, cpu as u64);
        msr(0xc0000102, user_base);
        asm!("mov cr3, {}",in(reg)root,options(nostack,preserves_flags));
        user_restore(context)
    }
}
