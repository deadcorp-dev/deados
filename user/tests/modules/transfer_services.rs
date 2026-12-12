//! Clipboard and Shell comparison. Use reference on the host and k in the isolated guest.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::{shell32::*, *};

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

const fn wide<const N: usize>(s: &[u8; N]) -> [u16; N] {
    let mut a = [0; N];
    let mut i = 0;
    while i < N {
        a[i] = s[i] as u16;
        i += 1;
    }
    a
}

unsafe fn clipboard(w: Handle) {
    unsafe {
        require(EmptyClipboard() == 0 && GetLastError() == 1418, 10);
        require(
            OpenClipboard(w) != 0 && EmptyClipboard() != 0 && GetClipboardData(13).is_null(),
            11,
        );
        let text = wide(b"Blue caf\xe9\0");
        let memory = GlobalAlloc(0x42, text.len() * 2);
        let p = GlobalLock(memory).cast::<u16>();
        require(!p.is_null(), 12);
        core::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
        GlobalUnlock(memory);
        require(
            SetClipboardData(13, memory) == memory && CloseClipboard() != 0,
            13,
        );
        require(OpenClipboard(null_mut()) != 0, 14);
        let data = GetClipboardData(13);
        let p = GlobalLock(data).cast::<u16>();
        require(!p.is_null() && lstrcmpiW(p, text.as_ptr()) == 0, 15);
        GlobalUnlock(data);
        let a = GetClipboardData(1);
        let p = GlobalLock(a).cast::<u8>();
        require(!p.is_null() && *p.add(8) == 0xe9 && *p.add(9) == 0, 16);
        GlobalUnlock(a);
        require(CloseClipboard() != 0 && CloseClipboard() == 0, 17);
        require(
            OpenClipboard(w) != 0
                && EmptyClipboard() != 0
                && GetClipboardData(13).is_null()
                && CloseClipboard() != 0,
            18,
        );
    }
}
unsafe fn files() {
    unsafe {
        let names = wide(b"C:\\one.txt\0D:\\second file\0\0");
        for unicode in [true, false] {
            let h = GlobalAlloc(0x42, 20 + names.len() * 2);
            let p = GlobalLock(h).cast::<u32>();
            require(!p.is_null(), 20);
            p.write(20);
            p.add(1).write(5);
            p.add(2).write((-6i32) as u32);
            p.add(3).write(u32::from(!unicode));
            p.add(4).write(u32::from(unicode));
            for (i, u) in names.iter().enumerate() {
                if unicode {
                    p.add(5).cast::<u16>().add(i).write(*u);
                } else {
                    p.add(5).cast::<u8>().add(i).write(*u as u8);
                }
            }
            GlobalUnlock(h);
            let mut point = Point::default();
            require(
                (DragQueryPoint(h, &mut point) != 0) == unicode && point.x == 5 && point.y == -6,
                21,
            );
            require(
                DragQueryFileW(h, u32::MAX, null_mut(), 0) == 2
                    && DragQueryFileW(h, 1, null_mut(), 0) == 14,
                22,
            );
            let mut out = [0xaaaa; 24];
            require(
                DragQueryFileW(h, 1, out.as_mut_ptr(), 24) == 14
                    && out[..15] == names[11..26]
                    && out[15] == 0xaaaa,
                23,
            );
            require(
                DragQueryFileW(h, 0, out.as_mut_ptr(), 5) == 4 && out[..5] == wide(b"C:\\o\0"),
                24,
            );
            require(DragQueryFileW(h, 2, out.as_mut_ptr(), 24) == 0, 25);
            DragFinish(h);
        }
    }
}
unsafe fn folders() {
    unsafe {
        let mut a = [0u16; 260];
        let mut b = [0u16; 260];
        require(
            SHGetFolderPathW(null_mut(), 0x24, null_mut(), 0, a.as_mut_ptr()) == 0
                && lstrlenW(a.as_ptr()) > 2,
            30,
        );
        require(
            SHGetSpecialFolderPathW(null_mut(), b.as_mut_ptr(), 0x24, 0) != 0
                && lstrcmpiW(a.as_ptr(), b.as_ptr()) == 0,
            31,
        );
        require(
            SHGetFolderPathW(null_mut(), 0x25, null_mut(), 0, a.as_mut_ptr()) == 0
                && lstrlenW(a.as_ptr()) > 4,
            32,
        );
        // Windows 26100 leaves the destination unchanged for virtual Drives.
        a[0] = 0x1234;
        let result = SHGetFolderPathW(null_mut(), 0x11, null_mut(), 0, a.as_mut_ptr());
        require(result as u32 == 0x80004005 && a[0] == 0x1234, 33);
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut arg = GetCommandLineW();
        let mut end = arg;
        while end.read_volatile() != 0 {
            if *end == 32 {
                arg = end.add(1);
            }
            end = end.add(1);
        }
        if lstrcmpiW(arg, wide(b"child\0").as_ptr()) == 0 {
            ExitProcess(0)
        }
        let guest = lstrcmpiW(arg, wide(b"k\0").as_ptr()) == 0;
        let user = GetModuleHandleW(wide(b"user32.dll\0").as_ptr());
        let ephemeral = guest
            && !user.is_null()
            && GetProcAddress(user, b"GetProcessWindowStation\0".as_ptr()).is_null();
        files();
        folders();
        let instance = GetModuleHandleW(null());
        let name = wide(b"Clipboard test - press K\0");
        let class = WndClassW {
            class_name: name.as_ptr(),
            instance,
            procedure: Some(DefWindowProcW),
            background: 6usize as Handle,
            ..Default::default()
        };
        require(RegisterClassW(&class) != 0, 2);
        let w = CreateWindowExW(
            0,
            name.as_ptr(),
            name.as_ptr(),
            0xcf0000,
            80,
            80,
            340,
            150,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        require(!w.is_null(), 3);
        require(
            OpenClipboard(w) != 0 && CloseClipboard() != 0 && CloseClipboard() == 0,
            9,
        );
        // Keep the host clipboard intact. Only the ephemeral guest checks
        // replacement, retrieval, format conversion and emptying.
        if ephemeral {
            clipboard(w);
        } else {
            require(!guest, 60);
        }
        let mut path = [0u16; 260];
        require(
            GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 260) > 0,
            34,
        );
        require(
            ShellExecuteW(
                w,
                null(),
                path.as_ptr(),
                wide(b"child\0").as_ptr(),
                null(),
                1,
            ) as usize
                > 32,
            35,
        );
        if guest {
            ShowWindow(w, 5);
            let mut msg = Message::new();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if msg.message == 0x100 && msg.wparam == 75 {
                    break;
                }
                DispatchMessageW(&msg);
            }
        }
        require(DestroyWindow(w) != 0, 4);
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    output: *mut c_void,
    input: *const c_void,
    count: usize,
) -> *mut c_void {
    let dest = output.cast::<u8>();
    let source = input.cast::<u8>();
    for index in 0..count {
        unsafe {
            dest.add(index)
                .write_volatile(source.add(index).read_volatile())
        };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(output: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let dest = output.cast::<u8>();
    for index in 0..count {
        unsafe { dest.add(index).write_volatile(value as u8) };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let left = left.cast::<u8>();
    let right = right.cast::<u8>();
    for index in 0..count {
        let left = unsafe { left.add(index).read_volatile() };
        let right = unsafe { right.add(index).read_volatile() };
        if left != right {
            return i32::from(left) - i32::from(right);
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
