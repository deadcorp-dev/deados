//! Emit diagnostic payloads for both the Windows debugger and DeadOS serial.
#![no_std]
#![no_main]

use core::ptr::null;
use deados_bindings::*;

const SENTINEL: u32 = 0xc0de;
const WIDE: [u16; 15] = [
    68, 101, 97, 100, 79, 83, 45, 87, 32, 0x03a9, 32, 0xd83d, 0xde03, 10, 0,
];

const LONG: [u8; 521] = {
    let mut text = [b'x'; 521];
    text[0] = b'T';
    text[519] = b'!';
    text[520] = 0;
    text
};

unsafe fn debugger_expected() -> bool {
    let mut command = unsafe { GetCommandLineW() };
    loop {
        match unsafe { command.read() } {
            0 => return false,
            32 if unsafe { command.add(1).read() } == u16::from(b'+') => return true,
            _ => command = unsafe { command.add(1) },
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        if (IsDebuggerPresent() != 0) != debugger_expected() {
            ExitProcess(10);
        }
        SetLastError(SENTINEL);
        OutputDebugStringA(b"DeadOS-A %s \x80\nline\0".as_ptr());
        if GetLastError() != SENTINEL {
            ExitProcess(11);
        }
        OutputDebugStringW(WIDE.as_ptr());
        if GetLastError() != SENTINEL {
            ExitProcess(12);
        }
        OutputDebugStringA(LONG.as_ptr());
        OutputDebugStringA(null());
        OutputDebugStringW(null());
        ExitProcess(if GetLastError() == SENTINEL { 0 } else { 13 });
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
