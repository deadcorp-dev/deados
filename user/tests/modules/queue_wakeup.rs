//! Waiting for posted input does not retrieve the queued message.
#![no_std]
#![no_main]
use core::ptr::null;
use deados_bindings::*;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let tid = GetCurrentThreadId();
        let mut msg: Message = core::mem::zeroed();
        let thread = usize::MAX as Handle;
        PeekMessageW(&mut msg, thread, 0, 0, 0);
        require(PostThreadMessageW(tid, 0x8052, 0, 0) != 0, 1);
        require(MsgWaitForMultipleObjectsEx(0, null(), 500, 8, 0) == 0, 2);
        require(MsgWaitForMultipleObjectsEx(0, null(), 0, 8, 0) == 0, 3);
        require(PeekMessageW(&mut msg, thread, 0x8052, 0x8052, 0) != 0, 4);
        require(MsgWaitForMultipleObjectsEx(0, null(), 0, 8, 0) == 258, 5);
        require(MsgWaitForMultipleObjectsEx(0, null(), 0, 8, 4) == 0, 6);
        require(PeekMessageW(&mut msg, thread, 0x8052, 0x8052, 1) != 0, 7);
        require(MsgWaitForMultipleObjectsEx(0, null(), 0, 8, 4) == 258, 8);
        ExitProcess(0)
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
