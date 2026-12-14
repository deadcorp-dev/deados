//! Single-byte Win32 interfaces backed by the same owners as the W APIs.
use super::*;
use crate::{Message, StartupInfo};
use core::sync::atomic::{AtomicPtr, Ordering};
use deados_bindings::WndClassW;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindFirstFileA(pattern: *const u8, data: *mut c_void) -> Handle {
    unsafe { FindFirstFileExA(pattern, 0, data, 0, ptr::null(), 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateDirectoryA(name: *const u8, security: *const c_void) -> i32 {
    let path = convert!(name, 0);
    unsafe { crate::CreateDirectoryW(optional(&path), security) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDriveTypeA(root: *const u8) -> u32 {
    let path = convert!(root, 0);
    unsafe { crate::GetDriveTypeW(optional(&path)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDiskFreeSpaceA(
    root: *const u8,
    sectors: *mut u32,
    bytes: *mut u32,
    free: *mut u32,
    total: *mut u32,
) -> i32 {
    let path = convert!(root, 0);
    unsafe { crate::GetDiskFreeSpaceW(optional(&path), sectors, bytes, free, total) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentDirectoryA(cap: u32, dst: *mut u8) -> u32 {
    let mut buf = [0u16; crate::full_path::PATH_LIMIT];
    let n = unsafe { crate::GetCurrentDirectoryW(buf.len() as u32, buf.as_mut_ptr()) } as usize;
    if n == 0 || n >= buf.len() {
        return n as u32;
    }
    unsafe { copy(&buf[..n], dst, cap) }
}
// MAKEINTRESOURCE and ATOM identifiers must pass through unchanged.
unsafe fn identifier(p: *const u8) -> Result<Vec<u16>, u32> {
    if p.addr() <= 65535 {
        Ok(Vec::new())
    } else {
        unsafe { wide(p) }
    }
}
fn id(p: *const u8, v: &[u16]) -> *const u16 {
    if v.is_empty() { p.cast() } else { v.as_ptr() }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindResourceA(
    module: Handle,
    name: *const u8,
    kind: *const u8,
) -> Handle {
    unsafe {
        let (Ok(n), Ok(k)) = (identifier(name), identifier(kind)) else {
            SetLastError(87);
            return 0;
        };
        crate::FindResourceW(module, id(name, &n), id(kind, &k))
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadIconA(module: Handle, name: *const u8) -> Handle {
    unsafe {
        let Ok(n) = identifier(name) else {
            SetLastError(87);
            return 0;
        };
        crate::pointer::LoadIconW(module, id(name, &n))
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadCursorA(module: Handle, name: *const u8) -> Handle {
    unsafe {
        let Ok(n) = identifier(name) else {
            SetLastError(87);
            return 0;
        };
        crate::pointer::LoadCursorW(module, id(name, &n))
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterClassA(input: *const WndClassW) -> u16 {
    unsafe {
        if input.is_null() || (*input).class_name.addr() <= 65535 {
            SetLastError(87);
            return 0;
        }
        let mut c = input.read();
        let Ok(name) = wide(c.class_name.cast()) else {
            SetLastError(87);
            return 0;
        };
        let menu = c.menu_name.cast();
        let Ok(m) = identifier(menu) else {
            SetLastError(87);
            return 0;
        };
        c.class_name = name.as_ptr();
        c.menu_name = id(menu, &m);
        crate::user_text::register_class(&c, true)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClassInfoA(
    module: Handle,
    name: *const u8,
    out: *mut WndClassW,
) -> i32 {
    unsafe {
        let Ok(n) = identifier(name) else {
            SetLastError(87);
            return 0;
        };
        if crate::GetClassInfoW(module, id(name, &n), out) == 0 {
            return 0;
        }
        (*out).class_name = name.cast();
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowLongA(hwnd: Handle, index: i32) -> i32 {
    unsafe { crate::GetWindowLongW(hwnd, index) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClassLongA(hwnd: Handle, index: i32) -> u32 {
    unsafe { crate::GetClassLongW(hwnd, index) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PostMessageA(hwnd: Handle, message: u32, w: usize, l: isize) -> i32 {
    unsafe { crate::PostMessageW(hwnd, message, w, l) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DispatchMessageA(message: *const Message) -> isize {
    unsafe { crate::DispatchMessageW(message) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMessageA(
    message: *mut Message,
    hwnd: Handle,
    lo: u32,
    hi: u32,
) -> i32 {
    unsafe { crate::GetMessageW(message, hwnd, lo, hi) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PeekMessageA(
    message: *mut Message,
    hwnd: Handle,
    lo: u32,
    hi: u32,
    flags: u32,
) -> i32 {
    unsafe { crate::PeekMessageW(message, hwnd, lo, hi, flags) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateDCA(
    driver: *const u8,
    device: *const u8,
    output: *const u8,
    mode: *const c_void,
) -> Handle {
    let a = convert!(driver, 0);
    let b = convert!(device, 0);
    let c = convert!(output, 0);
    if !mode.is_null() {
        unsafe { SetLastError(50) };
        return 0;
    }
    unsafe { crate::CreateDCW(optional(&a), optional(&b), optional(&c), ptr::null()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ShellExecuteA(
    owner: Handle,
    verb: *const u8,
    file: *const u8,
    params: *const u8,
    dir: *const u8,
    show: i32,
) -> Handle {
    let a = convert!(verb, 8);
    let b = convert!(file, 8);
    let c = convert!(params, 8);
    let d = convert!(dir, 8);
    unsafe {
        crate::shell::ShellExecuteW(
            owner,
            optional(&a),
            optional(&b),
            optional(&c),
            optional(&d),
            show,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegCreateKeyA(
    root: Handle,
    name: *const u8,
    out: *mut Handle,
) -> i32 {
    let n = match unsafe { wide(name) } {
        Ok(n) => n,
        Err(e) => return e as i32,
    };
    unsafe {
        crate::RegCreateKeyExW(
            root,
            optional(&n),
            0,
            ptr::null_mut(),
            0,
            0x2000000,
            ptr::null(),
            out,
            ptr::null_mut(),
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegSetValueExA(
    key: Handle,
    name: *const u8,
    reserved: u32,
    kind: u32,
    data: *const u8,
    size: u32,
) -> i32 {
    let n = match unsafe { wide(name) } {
        Ok(n) => n,
        Err(e) => return e as i32,
    };
    let mut buf = Vec::new();
    let (p, len) = if matches!(kind, 1 | 2 | 7) && size != 0 {
        if data.is_null() {
            return 87;
        }
        let Some(len) = size.checked_mul(2) else {
            return 234;
        };
        if buf.try_reserve_exact(size as usize).is_err() {
            return 8;
        }
        buf.extend(
            unsafe { core::slice::from_raw_parts(data, size as usize) }
                .iter()
                .copied()
                .map(decode_byte),
        );
        (buf.as_ptr().cast(), len)
    } else {
        (data, size)
    };
    unsafe { crate::RegSetValueExW(key, optional(&n), reserved, kind, p, len) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProfileIntA(
    section: *const u8,
    key: *const u8,
    default: i32,
) -> u32 {
    unsafe { crate::GetPrivateProfileIntA(section, key, default, c"win.ini".as_ptr().cast()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProfileStringA(
    section: *const u8,
    key: *const u8,
    default: *const u8,
    out: *mut u8,
    size: u32,
) -> u32 {
    unsafe {
        crate::GetPrivateProfileStringA(
            section,
            key,
            default,
            out,
            size,
            c"win.ini".as_ptr().cast(),
        )
    }
}
// The startup strings are process-owned. Publish each converted string once.
unsafe fn startup_string(slot: &AtomicPtr<u8>, p: *mut u16) -> *mut u8 {
    if p.is_null() {
        return ptr::null_mut();
    }
    let existing = slot.load(Ordering::Acquire);
    if !existing.is_null() {
        return existing;
    }
    unsafe {
        let Some(s) = crate::process::units(p, 32767) else {
            return ptr::null_mut();
        };
        let heap = crate::GetProcessHeap();
        let text = crate::HeapAlloc(heap, 0, s.len() + 1).cast::<u8>();
        if text.is_null() {
            return text;
        }
        copy(s, text, (s.len() + 1) as u32);
        match slot.compare_exchange(ptr::null_mut(), text, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => text,
            Err(winner) => {
                crate::HeapFree(heap, 0, text.cast());
                winner
            }
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetStartupInfoA(out: *mut deados_bindings::StartupInfoA) {
    static DESKTOP: AtomicPtr<u8> = AtomicPtr::new(ptr::null_mut());
    static TITLE: AtomicPtr<u8> = AtomicPtr::new(ptr::null_mut());
    if out.is_null() {
        return;
    }
    unsafe {
        let info = out.cast::<StartupInfo>();
        crate::GetStartupInfoW(info);
        (*info).desktop = startup_string(&DESKTOP, (*info).desktop).cast();
        (*info).title = startup_string(&TITLE, (*info).title).cast();
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetEnvironmentStrings() -> *mut u8 {
    // The heap block returned by the W provider is a private copy. Contract it
    // in place, retaining both NULs and leaving the allocation owner unchanged.
    unsafe {
        let block = crate::GetEnvironmentStringsW();
        if block.is_null() {
            return ptr::null_mut();
        }
        let out = block.cast::<u8>();
        let (mut i, mut j) = (0, 0);
        loop {
            let unit = block.add(i).read();
            i += 1;
            if unit == 0 && block.add(i).read() == 0 {
                out.add(j).write(0);
                out.add(j + 1).write(0);
                break;
            }
            let c = if (0xd800..=0xdbff).contains(&unit)
                && (0xdc00..=0xdfff).contains(&block.add(i).read())
            {
                i += 1;
                b'?'
            } else {
                char::from_u32(unit as u32).map_or(b'?', encode_scalar)
            };
            out.add(j).write(c);
            j += 1;
        }
        out
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FreeEnvironmentStringsA(p: *mut u8) -> i32 {
    unsafe { crate::FreeEnvironmentStringsW(p.cast()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumSystemLocalesA(
    callback: Option<unsafe extern "system" fn(*mut u8) -> i32>,
    flags: u32,
) -> i32 {
    let Some(f) = callback else {
        unsafe { SetLastError(87) };
        return 0;
    };
    match flags {
        0..=2 => {
            let mut id = *b"00000409\0";
            unsafe {
                f(id.as_mut_ptr());
            }
        }
        4 => {}
        _ => {
            unsafe { SetLastError(1004) };
            return 0;
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LCMapStringA(
    locale: u32,
    flags: u32,
    source: *const u8,
    count: i32,
    target: *mut u8,
    capacity: i32,
) -> i32 {
    if source.is_null() || count == 0 || capacity < 0 || capacity != 0 && target.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut text = if count < 0 {
        convert!(source, 0)
    } else {
        let mut v = Vec::new();
        if v.try_reserve_exact(count as usize).is_err() {
            unsafe { SetLastError(8) };
            return 0;
        }
        v.extend(
            unsafe { core::slice::from_raw_parts(source, count as usize) }
                .iter()
                .copied()
                .map(decode_byte),
        );
        v
    };
    let n = text.len() as i32;
    let r = unsafe { crate::LCMapStringW(locale, flags, text.as_ptr(), n, text.as_mut_ptr(), n) };
    if r == 0 || capacity == 0 {
        return r;
    }
    if capacity < r {
        unsafe { SetLastError(122) };
        return 0;
    }
    for (i, b) in encoded(&text).enumerate() {
        unsafe { target.add(i).write(b) }
    }
    r
}
