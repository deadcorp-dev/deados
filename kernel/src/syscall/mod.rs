//! Native ABI capture and dispatch handoff; subsystem state stays with owners.
use crate::arch::user::Context;
type Handler = unsafe fn(Context) -> *const Context;
static mut HANDLER: Option<Handler> = None;
/// Install once on the stopped boot CPU. The handler retains permanent context
/// storage, validates every resumed frame/root, and runs without reentry or APs.
pub(crate) unsafe fn install(handler: Handler) {
    assert!(
        unsafe { (&raw const HANDLER).read() }.is_none(),
        "syscall owner already installed"
    );
    unsafe {
        (&raw mut HANDLER).write(Some(handler));
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn syscall_dispatch(context: *const Context) -> *const Context {
    // SAFETY: user.S initializes an aligned complete frame on this CPU's
    // permanent kernel stack. Only the BSP enters the executive handler.
    let mut frame = unsafe { context.read() };
    if frame.is_compat() {
        // The upper halves of general registers are undefined after
        // compatibility-mode execution (Intel SDM vol. 1, 3.4.1.1).
        // RSP locates the argument slots and RIP is reported in faults.
        frame.rax &= 0xffff_ffff;
        frame.rsp &= 0xffff_ffff;
        frame.rip &= 0xffff_ffff;
        unsafe {
            let context = context.cast_mut();
            (&raw mut (*context).rax).write(frame.rax);
            (&raw mut (*context).rsp).write(frame.rsp);
            (&raw mut (*context).rip).write(frame.rip);
        }
    }
    if frame.rax == deados_abi::CURRENT_PROCESSOR_SERVICE {
        // No World or user-buffer access: answer on the originating CPU.
        // SAFETY: the assembly entry owns this writable aligned frame.
        unsafe {
            let context = context.cast_mut();
            (&raw mut (*context).rax).write(u64::from(crate::arch::smp::processor_number()));
            (&raw mut (*context).flags).write((frame.flags & 0x0000_0000_0024_0cd5) | 0x202);
        }
        return context;
    }
    if crate::arch::smp::current_slot() != 0 {
        crate::arch::smp::finish_user(crate::arch::smp::UserReturn::Syscall, Some(frame));
    }
    let handler = unsafe { (&raw const HANDLER).read() }.expect("native dispatch owner");
    unsafe { handler(frame) }
}

mod debug;
pub(crate) mod desktop;
pub(crate) mod file;
pub(crate) mod memory;
pub(crate) mod modules;
pub(crate) mod process;
pub(crate) mod registry;
pub(crate) mod session;
