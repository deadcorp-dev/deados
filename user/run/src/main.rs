//! Standalone Run: command-line prefill over the shared Shell service.
#![no_std]
#![no_main]
extern crate deados_startup;
use win32::{
    ExitProcess, command,
    shell32::{RunDialogOptions, SHRunDialogW},
};

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let initial = (!tail.is_empty()).then(|| command::terminated(tail));
    let options = RunDialogOptions {
        size: core::mem::size_of::<RunDialogOptions>() as u32,
        flags: 0,
        owner: core::ptr::null_mut(),
        icon: core::ptr::null_mut(),
        directory: core::ptr::null(),
        title: core::ptr::null(),
        description: core::ptr::null(),
        initial_command: initial
            .as_ref()
            .map_or(core::ptr::null(), |text| text.as_ptr()),
    };
    let result = unsafe { SHRunDialogW(&options) };
    unsafe { ExitProcess(if result < 0 { 1 } else { 0 }) }
}
