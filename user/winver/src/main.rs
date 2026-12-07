//! Thin PE caller of the operating system's shared About service.
// The thin ShellAbout caller follows Wine programs/winver/winver.c at
// 4e9b98f157d13c5a8c86a0eeaf239e1f25553018.
// Copyright 1997 Marcel Baur; original LGPL-2.1-or-later, elected
// GPL-3.0-or-later under section 3. See licenses/wine/NOTICE.md.
// Changes: Unicode DeadOS name, freestanding PE entry and ExitProcess.
#![no_std]
#![no_main]
extern crate deados_startup;
use win32::{ExitProcess, shell32::ShellAboutW};

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    const NAME: [u16; 7] = [68, 101, 97, 100, 79, 83, 0];
    let shown = unsafe {
        ShellAboutW(
            core::ptr::null_mut(),
            NAME.as_ptr(),
            core::ptr::null(),
            core::ptr::null_mut(),
        )
    };
    unsafe { ExitProcess(u32::from(shown == 0)) }
}
