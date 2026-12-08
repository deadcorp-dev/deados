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
}
impl Context {
    pub(crate) fn new(entry: u64, stack: u64) -> Self {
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
        };
        result.fx[..2].copy_from_slice(&0x037fu16.to_le_bytes());
        result.fx[24..28].copy_from_slice(&0x1f80u32.to_le_bytes());
        result
    }
}
#[repr(C)]
struct Cpu {
    kernel_rsp: u64,
    user_rsp: u64,
    user_base: u64,
    slot: u64,
}
impl Cpu {
    const fn new() -> Self {
        Self {
            kernel_rsp: 0,
            user_rsp: 0,
            user_base: 0,
            slot: 0,
        }
    }
}
#[repr(C, align(16))]
struct Stack([u8; 2097152]);
static mut CPUS: [Cpu; super::smp::MAX_CPUS] = [const { Cpu::new() }; super::smp::MAX_CPUS];
const AP_STACK_BYTES: usize = 65536;
#[repr(C, align(16))]
struct ApStack([u8; AP_STACK_BYTES]);
static mut AP_STACKS: [ApStack; super::smp::MAX_CPUS - 1] =
    [const { ApStack([0; AP_STACK_BYTES]) }; super::smp::MAX_CPUS - 1];
static mut STACK: Stack = Stack([0; 2097152]);
const _: () = {
    assert!(core::mem::size_of::<Context>() == 656);
    assert!(core::mem::offset_of!(Context, rip) == 104);
    assert!(core::mem::offset_of!(Context, flags) == 112);
    assert!(core::mem::offset_of!(Context, rsp) == 120);
    assert!(core::mem::offset_of!(Context, rcx) == 128);
    assert!(core::mem::offset_of!(Context, r11) == 136);
    assert!(core::mem::offset_of!(Context, fx) == 144);
    assert!(core::mem::offset_of!(Cpu, user_rsp) == 8);
    assert!(core::mem::offset_of!(Cpu, user_base) == 16);
    assert!(core::mem::offset_of!(Cpu, slot) == 24);
};
type TimerDispatch = unsafe fn(Context) -> *const Context;
static mut TIMER: Option<TimerDispatch> = None;
#[unsafe(no_mangle)]
static mut user_timer_enabled: u8 = 0;

/// Enable the user-mode scheduling tick on the BSP only. Kernel execution
/// is non-preemptible; its idle IRQ path never invokes the callback.
pub(crate) unsafe fn install_timer(callback: TimerDispatch) {
    unsafe {
        (&raw mut TIMER).write(Some(callback));
        (&raw mut user_timer_enabled).write(1);
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn user_timer_dispatch(context: *const Context) -> *const Context {
    let dispatch = unsafe { (&raw const TIMER).read() }.expect("user scheduling timer");
    unsafe { dispatch(context.read()) }
}

pub(crate) fn select_user_base(base: u64) {
    // The desktop dispatch owner runs only on the stopped BSP.
    unsafe {
        (&raw mut CPUS)
            .cast::<Cpu>()
            .cast::<u64>()
            .add(2)
            .write(base)
    };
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
/// APs only use the mailbox return lane, never the executive's World.
pub(super) unsafe fn enter_on(
    slot: usize,
    root: u64,
    context: *const Context,
    user_base: u64,
) -> ! {
    unsafe extern "C" {
        fn user_restore(context: *const Context) -> !;
        fn syscall_entry();
    }
    assert!(slot < super::smp::MAX_CPUS);
    let stack = if slot == 0 {
        (&raw mut STACK).cast::<u8>() as u64 + 2097152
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
        });
        let low: u32;
        let high: u32;
        asm!("rdmsr",in("ecx")0xc0000080u32,out("eax")low,out("edx")high,options(nomem,nostack));
        msr(0xc0000080, ((u64::from(high) << 32) | u64::from(low)) | 1);
        msr(0xc0000081, 0x0013_0008_0000_0000);
        msr(0xc0000082, syscall_entry as *const () as u64);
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
