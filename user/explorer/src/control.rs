//! Launch the desktop's Control Panel from Run or a command prompt.
#![no_std]
#![no_main]

extern crate deados_startup;
mod request;

use win32::{ExitProcess, MB_ICONERROR, command, gui};

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    if !command::command_tail(command::command_line()).is_empty() {
        gui::alert(
            core::ptr::null_mut(),
            "Control Panel",
            "Run control.exe without arguments to open Control Panel.",
            MB_ICONERROR,
        );
        unsafe { ExitProcess(1) }
    }
    unsafe { ExitProcess(u32::from(!request::send(&request::PANEL))) }
}
