//! AMD64 ANSI startup probe. Build as probe.exe for Windows and the guest.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    mem::{offset_of, size_of},
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
};
use win32::{CloseHandle, ExitProcess, GetLastError, Handle, WindowProc};

#[repr(C)]
struct Module {
    size: u32,
    id: u32,
    pid: u32,
    global: u32,
    process: u32,
    base: Handle,
    bytes: u32,
    module: Handle,
    name: [u8; 256],
    path: [u8; 260],
}
const _: () = {
    assert!(size_of::<Module>() == 568);
    assert!(offset_of!(Module, name) == 48);
    assert!(offset_of!(Module, path) == 304);
};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn Module32First(snapshot: Handle, entry: *mut Module) -> i32;
    fn Module32Next(snapshot: Handle, entry: *mut Module) -> i32;
    fn K32GetModuleFileNameExA(process: Handle, base: Handle, out: *mut u8, size: u32) -> u32;
    fn K32GetModuleBaseNameA(process: Handle, base: Handle, out: *mut u8, size: u32) -> u32;
    fn SetDllDirectoryA(path: *const u8) -> i32;
    fn CreateJobObjectA(attributes: *const c_void, name: *const u8) -> Handle;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetClassLongPtrA(window: Handle, index: i32) -> usize;
    fn GetKeyboardLayout(thread: u32) -> Handle;
    fn MapVirtualKeyExA(code: u32, kind: u32, layout: Handle) -> u32;
    fn VkKeyScanExA(ch: u8, layout: Handle) -> i16;
    fn SendNotifyMessageA(window: Handle, message: u32, w: usize, l: isize) -> i32;
    fn DialogBoxIndirectParamA(
        instance: Handle,
        template: *const c_void,
        parent: Handle,
        callback: WindowProc,
        parameter: isize,
    ) -> isize;
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExtractIconExA(
        path: *const u8,
        index: i32,
        large: *mut Handle,
        small: *mut Handle,
        n: u32,
    ) -> u32;
}

fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

unsafe fn modules() {
    unsafe {
        let snapshot = win32::CreateToolhelp32Snapshot(8, 0);
        check(snapshot as usize != usize::MAX, 1);
        let mut entry: Module = core::mem::zeroed();
        check(
            Module32First(snapshot, &mut entry) == 0 && GetLastError() == 87,
            2,
        );
        entry.size = size_of::<Module>() as u32;
        check(Module32First(snapshot, &mut entry) != 0, 3);
        check(
            entry.pid == win32::GetCurrentProcessId() && entry.bytes != 0,
            4,
        );
        check(
            entry.module == win32::GetModuleHandleW(null()) && entry.base == entry.module,
            5,
        );
        let mut text = [0u8; 260];
        let process = win32::GetCurrentProcess();
        let n = K32GetModuleBaseNameA(process, entry.module, text.as_mut_ptr(), 260) as usize;
        check(
            n == 9 && &text[..10] == b"probe.exe\0" && entry.name[..10] == text[..10],
            6,
        );
        let n = K32GetModuleFileNameExA(process, entry.module, text.as_mut_ptr(), 260) as usize;
        check((9..260).contains(&n) && text[n] == 0, 7);
        check(text[..=n] == entry.path[..=n], 8);
        let first = entry.module;
        entry.size -= 1;
        check(
            Module32Next(snapshot, &mut entry) == 0 && GetLastError() == 13,
            9,
        );
        entry.size += 1;
        check(
            Module32Next(snapshot, &mut entry) != 0 && entry.module != first,
            10,
        );
        let mut seen = 2;
        while Module32Next(snapshot, &mut entry) != 0 {
            seen += 1;
            check(seen < 1024, 11);
        }
        check(GetLastError() == 18, 12);
        check(
            Module32First(snapshot, &mut entry) != 0 && entry.module == first,
            13,
        );
        check(CloseHandle(snapshot) != 0, 14);
    }
}

static NOTIFIED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn dialog(window: Handle, message: u32, w: usize, l: isize) -> isize {
    unsafe {
        match message {
            0x110 => {
                let mut title = [0u16; 8];
                check(
                    l == 123 && win32::GetWindowTextW(window, title.as_mut_ptr(), 8) == 1,
                    25,
                );
                check(title[0] == 0xe9 && title[1] == 0, 26);
                let atom = GetClassLongPtrA(window, -32);
                check(
                    atom != 0 && atom == win32::GetClassLongW(window, -32) as usize,
                    27,
                );
                check(SendNotifyMessageA(window, 0x8001, 7, 9) != 0, 28);
                check(NOTIFIED.load(Ordering::Relaxed), 29);
                check(win32::EndDialog(window, 42) != 0, 30);
                1
            }
            0x8001 => {
                NOTIFIED.store(w == 7 && l == 9, Ordering::Relaxed);
                1
            }
            _ => 0,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        modules();
        check(
            SetDllDirectoryA(c"bad;path".as_ptr().cast()) == 0 && GetLastError() == 87,
            15,
        );
        check(SetDllDirectoryA(c".".as_ptr().cast()) != 0, 16);
        check(SetDllDirectoryA(c"".as_ptr().cast()) != 0, 17);
        check(SetDllDirectoryA(null()) != 0, 18);
        let job = CreateJobObjectA(null(), null());
        check(!job.is_null() && CloseHandle(job) != 0, 19);
        check(MapVirtualKeyExA(0x70, 0, GetKeyboardLayout(0)) == 0x3b, 20);
        let us = 0x04090409 as Handle;
        for (i, (ch, expected)) in [
            (b'a', 0x41),
            (b'A', 0x141),
            (b'*', 0x138),
            (b'\\', 0xdc),
            (0, 0x332),
            (10, 0x20d),
            (28, 0x2dc),
            (127, 0x208),
            (0xe9, -1),
        ]
        .into_iter()
        .enumerate()
        {
            check(VkKeyScanExA(ch, us) == expected, 40 + i as u32);
        }
        let missing = c".\\absent-icon-test.exe".as_ptr().cast();
        check(
            ExtractIconExA(missing, -1, null_mut(), null_mut(), 0) == 0,
            21,
        );
        check(GetLastError() == 2, 22);
        let mut icon = null_mut();
        check(
            ExtractIconExA(missing, 0, null_mut(), &mut icon, 1) == u32::MAX,
            23,
        );
        check(GetLastError() == 2 && icon.is_null(), 24);

        // Aligned DLGTEMPLATE with a UTF-16 title and no children.
        #[repr(align(4))]
        struct Template([u16; 14]);
        let template = Template([0, 0x80c0, 0, 0, 0, 0, 0, 100, 40, 0, 0, 0xe9, 0, 0]);
        let result = DialogBoxIndirectParamA(
            win32::GetModuleHandleW(null()),
            template.0.as_ptr().cast(),
            null_mut(),
            dialog,
            123,
        );
        check(result == 42, 31);
        ExitProcess(0);
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
