//! Native ABI capture and dispatch handoff; subsystem state stays with owners.
use crate::arch::user::Context;
use crate::drivers::clock::Epoch;
use deados_abi as abi;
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
/// Services that need neither the World nor user memory. The originating
/// processor answers them, so they never wait for the executive or end an AP
/// slice. None leaves the call to the executive.
fn local_service(frame: &Context) -> Option<u64> {
    if frame.rax == abi::CURRENT_PROCESSOR_SERVICE {
        return Some(u64::from(crate::arch::smp::processor_number()));
    }
    let clock = || {
        crate::arch::smp::counter_in_step()
            .then(Epoch::system)
            .flatten()
    };
    match frame.rax {
        abi::TICK_SERVICE => Some(clock()?.milliseconds()),
        // A 32-bit caller passes the operation in user memory.
        abi::CLOCK_SERVICE if !frame.is_compat() => match frame.r10 {
            0 => Some(clock()?.file_time().map_or(u64::MAX, |value| value as u64)),
            1 => Some(clock()?.performance_count()),
            2 => Some(clock()?.frequency()),
            _ => None,
        },
        _ => None,
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn syscall_dispatch(context: *const Context) -> *const Context {
    // SAFETY: user.S initializes an aligned complete frame on this CPU's
    // permanent kernel stack. An AP performs a few services in place; only
    // the BSP enters the executive handler.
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
    if let Some(result) = local_service(&frame) {
        // SAFETY: the assembly entry owns this writable aligned frame.
        unsafe {
            let context = context.cast_mut();
            (&raw mut (*context).rax).write(result);
            if frame.is_compat() {
                // As in session::service, EDX:EAX holds a 64-bit result.
                (&raw mut (*context).rdx).write(result >> 32);
            }
            (&raw mut (*context).flags).write((frame.flags & 0x0000_0000_0024_0cd5) | 0x202);
        }
        return context;
    }
    let slot = crate::arch::smp::current_slot();
    if slot != 0 {
        // SAFETY: as above, and this AP's entry keeps IF clear.
        if unsafe { crate::process::desktop::serve_on_ap(slot, context.cast_mut(), &frame) } {
            return context;
        }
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
