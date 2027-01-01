//! Subprocesses draw into windows of another process, as a browser's
//! graphics process does, with and without a sandbox token. The exit status
//! has three bits per caller, one for each window, and bit 24 for a failed
//! setup. Each failed check also prints its source line and sends it to the
//! debugger.
#![no_std]
#![no_main]
use core::ffi::c_void;
use core::mem::{size_of, zeroed};
use core::ptr::{null, null_mut};
use win32::*;

macro_rules! import {
    ($library:literal { $($body:tt)* }) => {
        #[cfg_attr(
            target_arch = "x86",
            link(name = $library, kind = "raw-dylib", import_name_type = "undecorated")
        )]
        #[cfg_attr(not(target_arch = "x86"), link(name = $library, kind = "raw-dylib"))]
        unsafe extern "system" { $($body)* }
    };
}
import!("user32" {
    fn WindowFromDC(dc: Handle) -> Handle;
});
import!("kernel32" {
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
    fn CreateJobObjectW(security: *const c_void, name: *const u16) -> Handle;
    fn OutputDebugStringA(text: *const u8);
    fn ResumeThread(thread: Handle) -> u32;
    fn SetInformationJobObject(job: Handle, class: i32, data: *const c_void, size: u32) -> i32;
});
import!("advapi32" {
    fn CreateProcessAsUserW(token: Handle, name: *const u16, line: *mut u16, process: *const c_void, thread: *const c_void, inherit: i32, flags: u32, environment: *const c_void, folder: *const u16, startup: *const StartupInfo, information: *mut ProcessInformation) -> i32;
    fn CreateRestrictedToken(token: Handle, flags: u32, disabled: u32, disable: *const Group, deleted: u32, delete: *const c_void, restricted: u32, restrict: *const Group, result: *mut Handle) -> i32;
    fn DuplicateTokenEx(token: Handle, access: u32, security: *const c_void, level: i32, kind: i32, result: *mut Handle) -> i32;
    fn GetTokenInformation(token: Handle, class: i32, data: *mut c_void, size: u32, needed: *mut u32) -> i32;
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn RevertToSelf() -> i32;
    fn SetThreadToken(thread: *const Handle, token: Handle) -> i32;
    fn SetTokenInformation(token: Handle, class: i32, data: *const c_void, size: u32) -> i32;
});

#[repr(C)]
#[derive(Clone, Copy)]
struct Group {
    sid: *const c_void,
    attributes: u32,
}

/// An ordinary child, a grandchild, a restricted token at low integrity, a
/// token without any enabled group at untrusted integrity, and a job that
/// may not use other processes' windows.
const CALLERS: [u8; 5] = [b'o', b'g', b'r', b'l', b'j'];
/// A child window, a top-level window and one with its own DC.
const WINDOWS: usize = 3;
const SETUP: u32 = 1 << 24;
const MARK: u32 = 0x4517bf;
const SUSPENDED: u32 = 4;

static mut FAILED: u32 = 0;
macro_rules! check {
    ($ok:expr, $bits:expr) => {
        check($ok, $bits, line!())
    };
}
fn check(ok: bool, bits: u32, line: u32) -> bool {
    if !ok {
        let mut text = *b"failed line 0000\n\0";
        for (i, digit) in text[12..16].iter_mut().enumerate() {
            *digit = b'0' + (line / 10u32.pow(3 - i as u32) % 10) as u8;
        }
        unsafe {
            FAILED |= bits;
            let mut written = 0;
            WriteFile(
                GetStdHandle(-11i32 as u32),
                text.as_ptr().cast(),
                17,
                &mut written,
                null_mut(),
            );
            OutputDebugStringA(text.as_ptr());
        }
    }
    ok
}
unsafe extern "system" fn proc(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe { DefWindowProcW(w, msg, wp, lp) }
}

/// Start this program as a caller. Each HWND has 32 significant bits.
unsafe fn launch(
    caller: u8,
    windows: &[u32; WINDOWS],
    flags: u32,
    token: Handle,
) -> Option<ProcessInformation> {
    unsafe {
        let mut line = [0u16; 2 + 8 * WINDOWS + 1];
        line[0] = b'#' as u16;
        line[1] = u16::from(caller);
        for (i, digit) in line[2..2 + 8 * WINDOWS].iter_mut().enumerate() {
            *digit = b'A' as u16 + (windows[i / 8] >> (28 - i % 8 * 4) & 15) as u16;
        }
        let mut image = [0u16; 512];
        let n = GetModuleFileNameW(null_mut(), image.as_mut_ptr(), 512);
        check!(n > 0 && n < 512, SETUP);
        let (startup, mut pi) = (StartupInfo::new(), ProcessInformation::new());
        let (image, line) = (image.as_ptr(), line.as_mut_ptr());
        let ok = if token.is_null() {
            CreateProcessW(
                image,
                line,
                null(),
                null(),
                1,
                flags,
                null(),
                null(),
                &startup,
                &mut pi,
            )
        } else {
            CreateProcessAsUserW(
                token,
                image,
                line,
                null(),
                null(),
                1,
                flags,
                null(),
                null(),
                &startup,
                &mut pi,
            )
        };
        check!(ok != 0, SETUP).then_some(pi)
    }
}
unsafe fn finish(pi: &ProcessInformation) -> u32 {
    unsafe {
        let mut exit = !0;
        check!(WaitForSingleObject(pi.process, 20000) == 0, SETUP);
        check!(GetExitCodeProcess(pi.process, &mut exit) != 0, SETUP);
        CloseHandle(pi.thread);
        CloseHandle(pi.process);
        exit
    }
}

/// The caller's three bits, one for each window that it cannot draw on.
unsafe fn draw(windows: &[u32; WINDOWS], mark: u32, x: i32) -> u32 {
    unsafe {
        for (i, window) in windows.iter().enumerate() {
            let (bit, w) = (1 << i, *window as usize as Handle);
            let dc = GetDC(w);
            if !check!(!dc.is_null(), bit) {
                continue;
            }
            check!(WindowFromDC(dc) == w, bit);
            check!(
                SetPixel(dc, x, 9, mark) == mark && GetPixel(dc, x, 9) == mark,
                bit
            );
            let memory = CreateCompatibleDC(dc);
            let bitmap = CreateCompatibleBitmap(dc, 4, 4);
            let old = SelectObject(memory, bitmap);
            SetPixel(memory, 1, 2, mark + 1);
            check!(BitBlt(dc, x, 20, 1, 1, memory, 1, 2, 0xcc0020) != 0, bit);
            SelectObject(memory, old);
            check!(DeleteObject(bitmap) != 0 && DeleteDC(memory) != 0, bit);
            check!(ReleaseDC(w, dc) == 1, bit);
        }
        FAILED
    }
}

/// Restrict a copy of this process's token. `full` disables every SID.
unsafe fn restricted(own: Handle, full: bool) -> Handle {
    #[repr(C, align(8))]
    struct Sid([u8; 12]);
    unsafe {
        static mut USER: [usize; 32] = [0; 32];
        static mut GROUPS: [usize; 1024] = [0; 1024];
        let mut size = 0;
        check!(
            GetTokenInformation(
                own,
                1,
                (&raw mut USER).cast(),
                size_of::<[usize; 32]>() as u32,
                &mut size
            ) != 0,
            SETUP
        );
        check!(
            GetTokenInformation(
                own,
                2,
                (&raw mut GROUPS).cast(),
                size_of::<[usize; 1024]>() as u32,
                &mut size
            ) != 0,
            SETUP
        );
        let mut sids = [Group {
            sid: USER[0] as _,
            attributes: 0,
        }; 128];
        let list = (&raw const GROUPS).cast::<usize>().add(1).cast::<Group>();
        let mut count = 1;
        for i in 0..(GROUPS[0] as u32 as usize).min(127) {
            let group = *list.add(i);
            // The mandatory label is not a group for this call.
            if group.attributes & 0x20 == 0 {
                sids[count].sid = group.sid;
                count += 1;
            }
        }
        let nobody = Sid([1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let none = Group {
            sid: (&raw const nobody).cast(),
            attributes: 0,
        };
        let (sids, count, mut token) = (sids.as_ptr(), count as u32, null_mut());
        let ok = if full {
            CreateRestrictedToken(own, 1, count, sids, 0, null(), 1, &none, &mut token)
        } else {
            CreateRestrictedToken(own, 1, 0, null(), 0, null(), count, sids, &mut token)
        };
        check!(ok != 0, SETUP);
        token
    }
}
unsafe fn lower(token: Handle, level: u32) {
    #[repr(C, align(8))]
    struct Sid([u8; 8], u32);
    unsafe {
        let sid = Sid([1, 1, 0, 0, 0, 0, 0, 16], level);
        let label = Group {
            sid: (&raw const sid).cast(),
            attributes: 0x20,
        };
        check!(
            SetTokenInformation(
                token,
                25,
                (&raw const label).cast(),
                (size_of::<Group>() + 12) as u32
            ) != 0,
            SETUP
        );
    }
}

/// Run one kind of caller and return its exit status.
unsafe fn run(caller: u8, windows: &[u32; WINDOWS]) -> u32 {
    unsafe {
        let mut own = null_mut();
        check!(
            OpenProcessToken(GetCurrentProcess(), 0xf01ff, &mut own) != 0,
            SETUP
        );
        let child = match caller {
            b'r' => {
                let token = restricted(own, false);
                lower(token, 0x1000);
                let child = launch(caller, windows, 0, token);
                CloseHandle(token);
                child
            }
            b'l' => {
                // The process starts with more access than it keeps.
                let (primary, initial, mut first) =
                    (restricted(own, true), restricted(own, false), null_mut());
                check!(
                    DuplicateTokenEx(initial, 0xf01ff, null(), 2, 2, &mut first) != 0,
                    SETUP
                );
                let child = launch(caller, windows, SUSPENDED, primary);
                if let Some(pi) = &child {
                    check!(SetThreadToken(&pi.thread, first) != 0, SETUP);
                    check!(ResumeThread(pi.thread) == 1, SETUP);
                }
                for token in [primary, initial, first] {
                    CloseHandle(token);
                }
                child
            }
            b'j' => {
                let job = CreateJobObjectW(null(), null());
                // JOB_OBJECT_UILIMIT_HANDLES
                check!(
                    SetInformationJobObject(job, 4, (&raw const SELF_ONLY).cast(), 4) != 0,
                    SETUP
                );
                let child = launch(caller, windows, SUSPENDED, null_mut());
                if let Some(pi) = &child {
                    check!(AssignProcessToJobObject(job, pi.process) != 0, SETUP);
                    check!(ResumeThread(pi.thread) == 1, SETUP);
                }
                child
            }
            _ => launch(caller, windows, 0, null_mut()),
        };
        CloseHandle(own);
        child.map_or(SETUP, |pi| finish(&pi))
    }
}
static SELF_ONLY: u32 = 1;

unsafe fn called(caller: u8, windows: [u32; WINDOWS]) -> u32 {
    unsafe {
        let index = CALLERS.iter().position(|c| *c == caller).unwrap_or(0) as u32;
        let (mark, x) = (MARK + index * 16, 7 + index as i32);
        match caller {
            b'g' if windows[0] & 1 << 31 == 0 => {
                // The flag marks the second generation.
                let mut next = windows;
                next[0] |= 1 << 31;
                launch(caller, &next, 0, null_mut()).map_or(SETUP, |pi| finish(&pi))
            }
            b'j' => {
                for (i, window) in windows.iter().enumerate() {
                    check!(GetDC(*window as usize as Handle).is_null(), 1 << i);
                }
                FAILED
            }
            _ => {
                if caller == b'l' {
                    // Connect to the desktop before giving up the access.
                    let screen = GetDC(null_mut());
                    check!(
                        !screen.is_null() && ReleaseDC(null_mut(), screen) == 1,
                        SETUP
                    );
                    let mut own = null_mut();
                    check!(
                        OpenProcessToken(GetCurrentProcess(), 0x80, &mut own) != 0,
                        SETUP
                    );
                    lower(own, 0);
                    check!(CloseHandle(own) != 0 && RevertToSelf() != 0, SETUP);
                }
                draw(&[windows[0] & !(1 << 31), windows[1], windows[2]], mark, x)
            }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let cmd = GetCommandLineW();
        if *cmd == b'#' as u16 {
            let mut windows = [0u32; WINDOWS];
            for i in 0..8 * WINDOWS {
                windows[i / 8] = windows[i / 8] << 4 | u32::from(*cmd.add(2 + i) - b'A' as u16);
            }
            ExitProcess(called(*cmd.add(1) as u8, windows))
        }
        let instance = GetModuleHandleW(null());
        let names = [*b"DC parent test\0", *b"DC owner test.\0"].map(|name| name.map(u16::from));
        for (i, name) in names.iter().enumerate() {
            let class = WndClassW {
                style: if i == 1 { 0x20 } else { 0 }, // CS_OWNDC
                class_name: name.as_ptr(),
                instance,
                procedure: Some(proc),
                ..zeroed()
            };
            check!(RegisterClassW(&class) != 0, SETUP);
        }
        let create = |class: usize, style, [x, y, width, height]: [i32; 4], parent| {
            let (name, top) = (
                names[class].as_ptr(),
                if style & 0x40000000 == 0 { 8 } else { 0 },
            );
            let window = CreateWindowExW(
                top,
                name,
                name,
                style,
                x,
                y,
                width,
                height,
                parent,
                null_mut(),
                instance,
                null(),
            );
            check!(!window.is_null(), SETUP);
            UpdateWindow(window);
            window
        };
        let popup = create(0, 0x90000000, [128, 100, 156, 100], null_mut());
        let child = create(0, 0x50000000, [8, 48, 80, 48], popup);
        let owner = create(1, 0x90000000, [300, 100, 156, 100], null_mut());
        let windows = [child, popup, owner];
        let handles = windows.map(|window| window as usize as u32);
        let mut result = 0;
        for (i, caller) in CALLERS.into_iter().enumerate() {
            let status = run(caller, &handles);
            check!(status == 0, 0);
            result |= if status < 8 {
                status << (i * 3)
            } else {
                7 << (i * 3) | status & SETUP
            };
            for (j, window) in windows.iter().enumerate() {
                if caller == b'j' || status & 1 << j != 0 {
                    continue;
                }
                let (mark, x, dc) = (MARK + i as u32 * 16, 7 + i as i32, GetDC(*window));
                let drawn = GetPixel(dc, x, 9) == mark && GetPixel(dc, x, 20) == mark + 1;
                if !check!(drawn && ReleaseDC(*window, dc) == 1, 0) {
                    result |= 1 << (i * 3 + j);
                }
            }
        }
        check!(
            DestroyWindow(popup) != 0 && DestroyWindow(owner) != 0,
            SETUP
        );
        ExitProcess(result | FAILED)
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(1 << 30) }
}
