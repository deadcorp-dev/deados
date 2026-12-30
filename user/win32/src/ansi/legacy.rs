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
pub unsafe extern "system" fn SetDllDirectoryA(path: *const u8) -> i32 {
    let path = convert!(path, 0);
    unsafe { crate::SetDllDirectoryW(optional(&path)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateJobObjectA(
    attributes: *const deados_bindings::SecurityAttributes,
    name: *const u8,
) -> Handle {
    let name = convert!(name, 0);
    unsafe { crate::jobs::CreateJobObjectW(attributes, optional(&name)) }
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
pub unsafe extern "system" fn GetClassLongPtrA(hwnd: Handle, index: i32) -> usize {
    unsafe { crate::class_info::GetClassLongPtrW(hwnd, index) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SendNotifyMessageA(hwnd: Handle, message: u32, w: usize, l: isize) -> i32 {
    unsafe { crate::SendNotifyMessageW(hwnd, message, w, l) }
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

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindWindowA(class: *const u8, title: *const u8) -> Handle {
    let Ok(name) = (unsafe { identifier(class) }) else {
        return 0;
    };
    let Ok(caption) = (unsafe { wide(title) }) else {
        return 0;
    };
    unsafe { crate::FindWindowW(id(class, &name), optional(&caption)) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClassInfoExA(
    module: Handle,
    name: *const u8,
    out: *mut deados_bindings::WindowClass,
) -> i32 {
    unsafe {
        let Ok(n) = identifier(name) else {
            SetLastError(87);
            return 0;
        };
        if crate::GetClassInfoExW(module, id(name, &n), out) == 0 {
            return 0;
        }
        (*out).class_name = name.cast();
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LookupPrivilegeValueA(
    system: *const u8,
    name: *const u8,
    luid: *mut [u32; 2],
) -> i32 {
    let system = convert!(system, 0);
    let name = convert!(name, 0);
    unsafe { crate::token::LookupPrivilegeValueW(optional(&system), optional(&name), luid) }
}

// Date/time pictures and the installed locale use the single-byte ACP.
// Capture "now" once so both passes format the same instant.
unsafe fn format_ansi(
    locale: u32,
    flags: u32,
    time: *const crate::SystemTime,
    picture: *const u8,
    output: *mut u8,
    capacity: i32,
    date: bool,
) -> i32 {
    if capacity < 0 || (capacity != 0 && output.is_null()) {
        unsafe { SetLastError(87) };
        return 0;
    }
    let picture = convert!(picture, 0);
    let mut now = crate::SystemTime::default();
    let time = if time.is_null() {
        unsafe { crate::GetLocalTime(&mut now) };
        &now as *const _
    } else {
        time
    };
    let render = |out, cap| unsafe {
        if date {
            crate::nls::GetDateFormatW(locale, flags, time, optional(&picture), out, cap)
        } else {
            crate::nls::GetTimeFormatW(locale, flags, time, optional(&picture), out, cap)
        }
    };
    let n = render(ptr::null_mut(), 0);
    if n == 0 || capacity == 0 {
        return n;
    }
    if n > capacity {
        unsafe { SetLastError(122) };
        return 0;
    }
    let mut tmp = Vec::new();
    if tmp.try_reserve_exact(n as usize).is_err() {
        unsafe { SetLastError(8) };
        return 0;
    }
    tmp.resize(n as usize, 0);
    if render(tmp.as_mut_ptr(), n) == 0 {
        return 0;
    }
    for (i, b) in encoded(&tmp).enumerate() {
        unsafe { output.add(i).write(b) }
    }
    n
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDateFormatA(
    locale: u32,
    flags: u32,
    time: *const crate::SystemTime,
    picture: *const u8,
    output: *mut u8,
    capacity: i32,
) -> i32 {
    unsafe { format_ansi(locale, flags, time, picture, output, capacity, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTimeFormatA(
    locale: u32,
    flags: u32,
    time: *const crate::SystemTime,
    picture: *const u8,
    output: *mut u8,
    capacity: i32,
) -> i32 {
    unsafe { format_ansi(locale, flags, time, picture, output, capacity, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLogicalDriveStringsA(count: u32, output: *mut u8) -> u32 {
    let mut names = [0u16; 26 * 4 + 1];
    let n = unsafe { crate::GetLogicalDriveStringsW(names.len() as u32, names.as_mut_ptr()) };
    if n == 0 {
        return 0;
    }
    if count <= n {
        return n + 1;
    }
    if output.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    for (i, &u) in names[..=n as usize].iter().enumerate() {
        unsafe { output.add(i).write(u as u8) }
    }
    n
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetVolumeInformationA(
    root: *const u8,
    label: *mut u8,
    n: u32,
    serial: *mut u32,
    max: *mut u32,
    flags: *mut u32,
    fs: *mut u8,
    m: u32,
) -> i32 {
    let root = convert!(root, 0);
    let mut volume = [0u16; 33];
    let mut system = [0u16; 32];
    let out = if label.is_null() {
        ptr::null_mut()
    } else {
        volume.as_mut_ptr()
    };
    let kind = if fs.is_null() {
        ptr::null_mut()
    } else {
        system.as_mut_ptr()
    };
    unsafe {
        if crate::GetVolumeInformationW(
            optional(&root),
            out,
            n.min(33),
            serial,
            max,
            flags,
            kind,
            m.min(32),
        ) == 0
        {
            return 0;
        }
        if !label.is_null() {
            copy(
                &volume[..volume.iter().position(|&x| x == 0).unwrap()],
                label,
                n,
            );
        }
        if !fs.is_null() {
            copy(
                &system[..system.iter().position(|&x| x == 0).unwrap()],
                fs,
                m,
            );
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetComputerNameA(output: *mut u8, length: *mut u32) -> i32 {
    if length.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut tmp = [0u16; 16];
    let mut n = unsafe { length.read() }.min(16);
    let dst = if output.is_null() {
        ptr::null_mut()
    } else {
        tmp.as_mut_ptr()
    };
    unsafe {
        if crate::system_profile::GetComputerNameW(dst, &mut n) == 0 {
            if crate::GetLastError() == 111 {
                length.write(n);
            }
            return 0;
        }
        copy(&tmp[..n as usize], output, n + 1);
        length.write(n);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsDBCSLeadByte(byte: u8) -> i32 {
    unsafe { crate::nls::IsDBCSLeadByteEx(0, byte) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetFileAttributesA(path: *const u8, flags: u32) -> i32 {
    let p = convert!(path, 0);
    unsafe { crate::SetFileAttributesW(optional(&p), flags) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPropA(hwnd: Handle, name: *const u8) -> Handle {
    let Ok(n) = (unsafe { identifier(name) }) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    unsafe { crate::GetPropW(hwnd, id(name, &n)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindWindowExA(
    parent: Handle,
    after: Handle,
    class: *const u8,
    title: *const u8,
) -> Handle {
    let Ok(n) = (unsafe { identifier(class) }) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    let caption = convert!(title, 0);
    unsafe { crate::FindWindowExW(parent, after, id(class, &n), optional(&caption)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadImageA(
    module: Handle,
    name: *const u8,
    kind: u32,
    w: i32,
    h: i32,
    flags: u32,
) -> Handle {
    let Ok(n) = (unsafe { identifier(name) }) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    unsafe { crate::pointer::LoadImageW(module, id(name, &n), kind, w, h, flags) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsDialogMessageA(hwnd: Handle, msg: *mut Message) -> i32 {
    unsafe { crate::IsDialogMessageW(hwnd, msg) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TranslateAcceleratorA(
    hwnd: Handle,
    table: Handle,
    msg: *mut Message,
) -> i32 {
    unsafe { crate::TranslateAcceleratorW(hwnd, table, msg) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetClassLongA(hwnd: Handle, index: i32, value: i32) -> u32 {
    unsafe { crate::SetClassLongW(hwnd, index, value) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowTextLengthA(hwnd: Handle) -> i32 {
    unsafe { crate::GetWindowTextLengthW(hwnd) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegCreateKeyExA(
    root: Handle,
    name: *const u8,
    reserved: u32,
    class: *mut u8,
    options: u32,
    access: u32,
    security: *const c_void,
    result: *mut Handle,
    disposition: *mut u32,
) -> i32 {
    let key = match unsafe { wide(name) } {
        Ok(v) => v,
        Err(e) => return e as i32,
    };
    let mut class = match unsafe { wide(class) } {
        Ok(v) => v,
        Err(e) => return e as i32,
    };
    let class = if class.is_empty() {
        ptr::null_mut()
    } else {
        class.as_mut_ptr()
    };
    unsafe {
        crate::advapi::RegCreateKeyExW(
            root,
            optional(&key),
            reserved,
            class,
            options,
            access,
            security,
            result,
            disposition,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegDeleteValueA(key: Handle, name: *const u8) -> i32 {
    match unsafe { wide(name) } {
        Ok(v) => unsafe { crate::advapi::RegDeleteValueW(key, optional(&v)) },
        Err(e) => e as i32,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegQueryInfoKeyA(
    key: Handle,
    class: *mut u8,
    class_size: *mut u32,
    reserved: *mut u32,
    subkeys: *mut u32,
    max_subkey: *mut u32,
    max_class: *mut u32,
    values: *mut u32,
    max_name: *mut u32,
    max_data: *mut u32,
    security: *mut u32,
    last_write: *mut u64,
) -> i32 {
    if !class.is_null() {
        return if class_size.is_null() || !reserved.is_null() {
            87
        } else {
            50
        };
    }
    unsafe {
        crate::advapi::RegQueryInfoKeyW(
            key,
            ptr::null_mut(),
            class_size,
            reserved,
            subkeys,
            max_subkey,
            max_class,
            values,
            max_name,
            max_data,
            security,
            last_write,
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindExecutableA(
    file: *const u8,
    directory: *const u8,
    out: *mut u8,
) -> Handle {
    if file.is_null() || out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let file = convert!(file, 0);
    let directory = convert!(directory, 0);
    let mut path = [0u16; 260];
    let length = unsafe {
        crate::full_path::SearchPathW(
            optional(&directory),
            file.as_ptr(),
            ptr::null(),
            260,
            path.as_mut_ptr(),
            ptr::null_mut(),
        )
    } as usize;
    if length == 0 {
        return 2;
    }
    if length >= 260 {
        unsafe { SetLastError(206) };
        return 0;
    }
    if length < 4
        || !encoded(&path[length - 4..length])
            .map(|b| b.to_ascii_lowercase())
            .eq(b".exe".iter().copied())
    {
        unsafe { SetLastError(1155) };
        return 31;
    }
    unsafe {
        copy(&path[..length], out, 260);
    }
    33
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetEnvironmentStringsA() -> *mut u8 {
    unsafe { GetEnvironmentStrings() }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowLongPtrA(hwnd: Handle, index: i32) -> isize {
    unsafe { crate::GetWindowLongPtrW(hwnd, index) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowLongPtrA(hwnd: Handle, index: i32, value: isize) -> isize {
    unsafe { crate::SetWindowLongPtrW(hwnd, index, value) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenMutexA(access: u32, inherit: i32, name: *const u8) -> Handle {
    let n = convert!(name, 0);
    unsafe { crate::synchronization::OpenMutexW(access, inherit, optional(&n)) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MoveFileA(from: *const u8, to: *const u8) -> i32 {
    let from = convert!(from, 0);
    let to = convert!(to, 0);
    unsafe { crate::files::MoveFileW(optional(&from), optional(&to)) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadBitmapA(instance: Handle, name: *const u8) -> Handle {
    match unsafe { identifier(name) } {
        Ok(n) => unsafe { crate::pointer::LoadBitmapW(instance, id(name, &n)) },
        Err(e) => {
            unsafe { SetLastError(e) };
            0
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AppendMenuA(
    menu: Handle, flags: u32, item: usize, text: *const u8,
) -> i32 {
    // Bitmap, owner-draw and separator entries do not carry a string.
    if flags & (4 | 0x100 | 0x800) != 0 {
        return unsafe { crate::menu::AppendMenuW(menu, flags, item, text.cast()) };
    }
    let label = convert!(text, 0);
    unsafe { crate::menu::AppendMenuW(menu, flags, item, optional(&label)) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDiskFreeSpaceExA(
    directory: *const u8, available: *mut u64, total: *mut u64, free: *mut u64,
) -> i32 {
    let path = convert!(directory, 0);
    unsafe { crate::GetDiskFreeSpaceExW(optional(&path), available, total, free) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindResourceExA(
    module: Handle, kind: *const u8, name: *const u8, language: u16,
) -> Handle {
    unsafe {
        let (Ok(n), Ok(k)) = (identifier(name), identifier(kind)) else {
            SetLastError(87);
            return 0;
        };
        crate::resources::FindResourceExW(module, id(kind, &k), id(name, &n), language)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ModifyMenuA(
    menu: Handle,
    item: u32,
    flags: u32,
    id: usize,
    text: *const u8,
) -> i32 {
    if flags & (4 | 0x100 | 0x800) != 0 {
        return unsafe { crate::menu::ModifyMenuW(menu, item, flags, id, text.cast()) };
    }
    let s = convert!(text, 0);
    unsafe { crate::menu::ModifyMenuW(menu, item, flags, id, optional(&s)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegDeleteKeyA(key: Handle, name: *const u8) -> i32 {
    let name = match unsafe { wide(name) } {
        Ok(v) => v,
        Err(e) => return e as i32,
    };
    unsafe { crate::advapi::RegDeleteKeyW(key, optional(&name)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegEnumKeyA(
    key: Handle,
    index: u32,
    name: *mut u8,
    mut count: u32,
) -> i32 {
    unsafe {
        RegEnumKeyExA(
            key,
            index,
            name,
            &mut count,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegSetValueA(
    key: Handle,
    name: *const u8,
    kind: u32,
    data: *const u8,
    size: u32,
) -> i32 {
    let name = match unsafe { wide(name) } {
        Ok(v) => v,
        Err(e) => return e as i32,
    };
    let value = match unsafe { wide(data) } {
        Ok(v) => v,
        Err(e) => return e as i32,
    };
    unsafe { crate::advapi::RegSetValueW(key, optional(&name), kind, optional(&value), size) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegQueryValueA(
    key: Handle,
    name: *const u8,
    data: *mut u8,
    size: *mut i32,
) -> i32 {
    let name = match unsafe { wide(name) } {
        Ok(v) => v,
        Err(e) => return e as i32,
    };
    unsafe { query_default(key, optional(&name), data, size, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegQueryValueW(
    key: Handle,
    name: *const u16,
    data: *mut u16,
    size: *mut i32,
) -> i32 {
    unsafe { query_default(key, name, data.cast(), size, false) }
}
unsafe fn query_default(
    key: Handle,
    name: *const u16,
    data: *mut u8,
    size: *mut i32,
    ansi: bool,
) -> i32 {
    let mut target = key;
    let open = !name.is_null() && unsafe { *name } != 0;
    unsafe {
        if open {
            let status = crate::RegOpenKeyExW(key, name, 0, 1, &mut target);
            if status != 0 {
                return status;
            }
        }
        let status = if ansi {
            RegQueryValueExA(
                target,
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                data,
                size.cast(),
            )
        } else {
            crate::RegQueryValueExW(
                target,
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                data,
                size.cast(),
            )
        };
        if open {
            crate::RegCloseKey(target);
        }
        if status == 2 && !size.is_null() {
            let unit = if ansi { 1 } else { 2 };
            let cap = size.read();
            size.write(unit);
            if !data.is_null() {
                if cap < unit {
                    return 234;
                }
                data.write_bytes(0, unit as usize)
            }
            return 0;
        }
        status
    }
}
