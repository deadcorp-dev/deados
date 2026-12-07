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
}
#[repr(C, align(16))]
struct Stack([u8; 2097152]);
static mut CPU: Cpu = Cpu {
    kernel_rsp: 0,
    user_rsp: 0,
    user_base: 0,
};
static mut STACK: Stack = Stack([0; 2097152]);
const _: () = {
    assert!(core::mem::size_of::<Context>() == 640);
    assert!(core::mem::offset_of!(Context, rip) == 104);
    assert!(core::mem::offset_of!(Context, fx) == 128);
    assert!(core::mem::offset_of!(Cpu, user_rsp) == 8);
    assert!(core::mem::offset_of!(Cpu, user_base) == 16);
};
unsafe fn msr(index: u32, value: u64) {
    unsafe {
        asm!("wrmsr",in("ecx")index,in("eax")value as u32,in("edx")(value>>32) as u32,options(nomem,nostack));
    }
}
/// Initial entry owns the permanent CPU slot/trap stack and a retained sealed
/// root mapping the kernel, context and admitted user entry/stack. IF is clear;
/// no AP or other CPU can activate this root or alter these mappings.
pub(crate) unsafe fn enter(root: u64, context: *const Context, user_base: u64) -> ! {
    unsafe extern "C" {
        fn user_restore(context: *const Context) -> !;
        fn syscall_entry();
    }
    let stack = (&raw mut STACK).cast::<u8>() as u64 + 2097152;
    let cpu = &raw mut CPU;
    unsafe {
        cpu.write(Cpu {
            kernel_rsp: stack,
            user_rsp: 0,
            user_base,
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
