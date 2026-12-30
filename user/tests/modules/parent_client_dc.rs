//! A subprocess draws into a child window of its parent. The parent
//! reads back the result after the rendering subprocess exits.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::*;
#[cfg_attr(
    target_arch = "x86",
    link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(target_arch = "x86_64", link(name = "user32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn WindowFromDC(dc: Handle) -> Handle;
}
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe extern "system" fn proc(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe { DefWindowProcW(w, msg, wp, lp) }
}
const MARK: u32 = 0x4517bf;

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let cmd = GetCommandLineW();
        // The child receives the 32-bit HWND as eight nibbles encoded A-P.
        if *cmd == b'#' as u16 {
            let mut handle = 0u32;
            for i in 1..=8 {
                handle = (handle << 4) | u32::from(*cmd.add(i) - b'A' as u16);
            }
            let w = handle as usize as Handle;
            let dc = GetDC(w);
            require(!dc.is_null(), 11);
            require(WindowFromDC(dc) == w, 12);
            require(SetPixel(dc, 7, 9, MARK) == MARK, 13);
            require(ReleaseDC(w, dc) == 1, 14);
            ExitProcess(0)
        }
        let instance = GetModuleHandleW(null());
        let name = b"DC parent test\0".map(u16::from);
        let class = WndClassW {
            class_name: name.as_ptr(),
            instance,
            procedure: Some(proc),
            ..Default::default()
        };
        require(RegisterClassW(&class) != 0, 1);
        let window = CreateWindowExW(
            8,
            name.as_ptr(),
            name.as_ptr(),
            0x90000000,
            128,
            100,
            156,
            100,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        require(!window.is_null(), 2);
        let child = CreateWindowExW(
            0,
            name.as_ptr(),
            name.as_ptr(),
            0x50000000,
            8,
            8,
            80,
            48,
            window,
            null_mut(),
            instance,
            null(),
        );
        require(!child.is_null(), 3);
        UpdateWindow(window);
        UpdateWindow(child);
        let mut line = [0u16; 10];
        line[0] = b'#' as u16;
        for i in 0..8 {
            line[8 - i] = b'A' as u16 + (((child as usize) >> (i * 4)) & 15) as u16;
        }
        let mut image = [0u16; 512];
        let n = GetModuleFileNameW(null_mut(), image.as_mut_ptr(), 512);
        require(n > 0 && n < 512, 4);
        let mut pi = ProcessInformation::new();
        require(
            CreateProcessW(
                image.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &StartupInfo::new(),
                &mut pi,
            ) != 0,
            5,
        );
        require(WaitForSingleObject(pi.process, 15000) == 0, 6);
        let mut exit = 0;
        require(GetExitCodeProcess(pi.process, &mut exit) != 0, 7);
        require(
            CloseHandle(pi.thread) != 0 && CloseHandle(pi.process) != 0,
            8,
        );
        require(exit == 0, exit);
        let dc = GetDC(child);
        require(!dc.is_null() && GetPixel(dc, 7, 9) == MARK, 9);
        require(ReleaseDC(child, dc) == 1, 10);
        require(DestroyWindow(window) != 0, 15);
        ExitProcess(0)
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
