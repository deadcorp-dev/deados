//! Shell filesystem and taskbar checks. Run in a writable scratch directory. Pass k for an interactive guest with a fresh DOSFS volume.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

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
use deados_bindings::shell32::*;
unsafe extern "system" fn browse(w: Handle, message: u32, _: isize, data: isize) -> i32 {
    if message == 1 {
        unsafe {
            if data == 0 {
                PostMessageW(w, 0x10, 0, 0);
            } else {
                SendMessageW(w, 0x467, 1, data);
            }
        }
    }
    0
}

unsafe fn copy_test() {
    unsafe {
        let mut dir = [0u16; 260];
        let mut src = [0u16; 262];
        let mut dst = [0u16; 262];
        let n = GetCurrentDirectoryW(260, dir.as_mut_ptr());
        require(n != 0 && n < 250, 51);
        if GetTempFileNameW(dir.as_ptr(), wide(b"dos\0").as_ptr(), 0, src.as_mut_ptr()) == 0 {
            ExitProcess(0x10000 | GetLastError())
        }
        let file = CreateFileW(src.as_ptr(), 0x40000000, 0, null(), 3, 0x80, null_mut());
        let mut bytes = 0;
        require(
            file as usize != usize::MAX
                && WriteFile(
                    file,
                    b"file data".as_ptr().cast(),
                    9,
                    &mut bytes,
                    null_mut(),
                ) != 0
                && bytes == 9
                && CloseHandle(file) != 0,
            52,
        );
        let l = lstrlenW(src.as_ptr()) as usize;
        require(l < 256, 53);
        dst[..l].copy_from_slice(&src[..l]);
        dst[l..l + 4].copy_from_slice(&wide(b".cpy"));
        require(GetFileAttributesW(dst.as_ptr()) == u32::MAX, 54);
        let mut op: FileOperation = core::mem::zeroed();
        op.function = 2;
        op.from = src.as_ptr();
        op.to = dst.as_ptr();
        op.flags = 0x614;
        let result = SHFileOperationW(&mut op);
        let present = GetFileAttributesW(dst.as_ptr()) != u32::MAX;
        let copied = result == 0 && op.aborted == 0 && present;
        if copied {
            let file = CreateFileW(dst.as_ptr(), 0x80000000, 0, null(), 3, 0x80, null_mut());
            let mut value = [0u8; 9];
            require(
                file as usize != usize::MAX
                    && ReadFile(file, value.as_mut_ptr().cast(), 9, &mut bytes, null_mut()) != 0
                    && bytes == 9
                    && &value == b"file data"
                    && CloseHandle(file) != 0,
                58,
            );
            op.function = 3;
            op.from = dst.as_ptr();
            op.to = null();
            require(
                SHFileOperationW(&mut op) == 0
                    && op.aborted == 0
                    && GetFileAttributesW(dst.as_ptr()) == u32::MAX,
                56,
            );
        }
        require(DeleteFileW(src.as_ptr()) != 0, 57);
        if !copied {
            ExitProcess(0x20000 | result as u32)
        }
    }
}

unsafe fn verify(w: Handle, interactive: bool) {
    unsafe {
        let mut task: AppBarData = core::mem::zeroed();
        task.size = size_of::<AppBarData>() as u32;
        require(
            SHAppBarMessage(5, &mut task) != 0
                && task.edge <= 3
                && task.rect.right > task.rect.left
                && task.rect.bottom > task.rect.top,
            10,
        );
        let mut folder = null_mut();
        require(
            SHGetDesktopFolder(&mut folder) == 0 && !folder.is_null(),
            11,
        );
        let v = &*(*folder).vtable;
        let mut other = null_mut();
        let iid = [0xe6, 0x14, 2, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46];
        require(
            (v.query)(folder, &iid, &mut other) == 0 && !other.is_null(),
            12,
        );
        let f = other.cast::<ShellFolder>();
        ((*(*f).vtable).release)(f);
        let mut path = [0u16; 260];
        require(
            SHGetFolderPathW(null_mut(), 0x24, null_mut(), 0, path.as_mut_ptr()) == 0,
            13,
        );
        let mut item = null_mut();
        let mut attr = 0x60000000;
        let hr = (v.parse)(
            folder,
            w,
            null_mut(),
            path.as_mut_ptr(),
            null_mut(),
            &mut item,
            &mut attr,
        );
        require(hr == 0, hr as u32);
        require(!item.is_null(), 14);
        require(attr & 0x60000000 == 0x60000000, 22);
        let bad = [0xff; 16];
        other = 1usize as *mut c_void;
        require(
            (v.query)(folder, &bad, &mut other) as u32 == 0x80004002 && other.is_null(),
            24,
        );
        let mut out = [0u16; 260];
        require(
            SHGetPathFromIDListW(item, out.as_mut_ptr()) != 0
                && lstrcmpiW(path.as_ptr(), out.as_ptr()) == 0,
            15,
        );
        (v.release)(folder);
        if interactive {
            let mut scratch = [0u16; 260];
            require(
                GetEnvironmentVariableW(
                    wide(b"LOCALAPPDATA\0").as_ptr(),
                    scratch.as_mut_ptr(),
                    260,
                ) > 2
                    && SetCurrentDirectoryW(scratch.as_ptr()) != 0,
                50,
            );
        }
        copy_test();
        let mut ui: BrowseInfo = core::mem::zeroed();
        ui.owner = w;
        ui.flags = 1;
        ui.display = out.as_mut_ptr();
        ui.callback = Some(browse);
        let title = wide(b"Choose a folder\0");
        ui.title = title.as_ptr();
        require(SHBrowseForFolderW(&mut ui).is_null(), 16);
        let mut icon: NotifyIconData = core::mem::zeroed();
        icon.size = size_of::<NotifyIconData>() as u32;
        icon.window = w;
        icon.id = 42;
        icon.flags = 3;
        icon.callback = 0x8111;
        icon.icon = LoadImageW(null_mut(), 32512usize as *const u16, 1, 16, 16, 0x8000);
        require(
            !icon.icon.is_null() && Shell_NotifyIconW(0, &mut icon) != 0,
            17,
        );
        icon.flags = 1;
        require(Shell_NotifyIconW(1, &mut icon) != 0, 18);
        if interactive {
            ui.parameter = path.as_ptr() as isize;
            let selected = SHBrowseForFolderW(&mut ui);
            require(
                !selected.is_null()
                    && SHGetPathFromIDListW(selected, out.as_mut_ptr()) != 0
                    && lstrcmpiW(out.as_ptr(), path.as_ptr()) == 0,
                19,
            );
            ILFree(selected);
            require(SHOpenFolderAndSelectItems(item, 0, null(), 0) == 0, 20);
            // The guest harness clicks the only notification icon in the classic
            // 96-DPI taskbar after taking the browser snapshot.
            require(
                SetCursorPos(task.rect.right - 85, task.rect.bottom - 14) != 0,
                25,
            );
            let start = GetTickCount();
            let mut message = Message::new();
            let mut clicked = false;
            while GetTickCount().wrapping_sub(start) < 12000 {
                if PeekMessageW(&mut message, w, 0x8111, 0x8111, 1) != 0 {
                    require(message.wparam == 42, 26);
                    if message.lparam == 0x202 {
                        clicked = true;
                        break;
                    }
                } else {
                    Sleep(50);
                }
            }
            require(clicked, 27);
        }
        require(Shell_NotifyIconW(2, &mut icon) != 0, 21);
        ILFree(item);
        require(SHAppBarMessage(4, &mut task) & !1 == 0, 23);
        if interactive {
            SHChangeNotify(0x1000, 5, path.as_ptr().cast(), null());
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut end = GetCommandLineW();
        while end.read_volatile() != 0 {
            end = end.add(1)
        }
        let interactive = *end.sub(1) == 107;
        let mut com = null_mut();
        if !interactive {
            com = LoadLibraryExW(wide(b"ole32.dll\0").as_ptr(), null_mut(), 0x800);
            require(!com.is_null(), 2);
            let init: unsafe extern "system" fn(*mut c_void) -> i32 =
                core::mem::transmute(GetProcAddress(com, b"CoInitialize\0".as_ptr()));
            require(init(null_mut()) >= 0, 3);
        }
        let instance = GetModuleHandleW(null());
        let name = wide(b"Shell test\0");
        let class = WndClassW {
            class_name: name.as_ptr(),
            instance,
            procedure: Some(DefWindowProcW),
            background: 6usize as Handle,
            ..Default::default()
        };
        require(RegisterClassW(&class) != 0, 4);
        let w = CreateWindowExW(
            0,
            name.as_ptr(),
            name.as_ptr(),
            0xcf0000,
            80,
            80,
            320,
            160,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        require(!w.is_null(), 5);
        if interactive {
            ShowWindow(w, 5);
        }
        verify(w, interactive);
        require(DestroyWindow(w) != 0, 6);
        if !com.is_null() {
            let uninit: unsafe extern "system" fn() =
                core::mem::transmute(GetProcAddress(com, b"CoUninitialize\0".as_ptr()));
            uninit();
            FreeLibrary(com);
        }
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
