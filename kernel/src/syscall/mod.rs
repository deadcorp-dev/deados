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
    // SAFETY: user.S initializes an aligned complete frame on its permanent
    // kernel stack. The sole CPU cannot reenter this stopped dispatch lane.
    let frame = unsafe { context.read() };
    let handler = unsafe { (&raw const HANDLER).read() }.expect("native dispatch owner");
    unsafe { handler(frame) }
}

pub(crate) mod desktop;
pub(crate) mod file;
pub(crate) mod memory;
pub(crate) mod modules;
pub(crate) mod process;
pub(crate) mod registry;
pub(crate) mod session;
