//! US layout mappings observed through MapVirtualKeyW on Windows
//! 10.0.26100 AMD64, KLID 00000409. The tables map set-1 make codes
//! to left/right-specific virtual keys. Zero denotes no translation.
use crate::{Handle, SetLastError};
const US: Handle = 0x04090409;
#[rustfmt::skip]
const PLAIN: [u8; 128] = [
    0x00, 0x1b, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x30, 0xbd, 0xbb, 0x08, 0x09,
    0x51, 0x57, 0x45, 0x52, 0x54, 0x59, 0x55, 0x49, 0x4f, 0x50, 0xdb, 0xdd, 0x0d, 0xa2, 0x41, 0x53,
    0x44, 0x46, 0x47, 0x48, 0x4a, 0x4b, 0x4c, 0xba, 0xde, 0xc0, 0xa0, 0xdc, 0x5a, 0x58, 0x43, 0x56,
    0x42, 0x4e, 0x4d, 0xbc, 0xbe, 0xbf, 0xa1, 0x6a, 0xa4, 0x20, 0x14, 0x70, 0x71, 0x72, 0x73, 0x74,
    0x75, 0x76, 0x77, 0x78, 0x79, 0x90, 0x91, 0x24, 0x26, 0x21, 0x6d, 0x25, 0x0c, 0x27, 0x6b, 0x23,
    0x28, 0x22, 0x2d, 0x2e, 0x2c, 0x00, 0xe2, 0x7a, 0x7b, 0x0c, 0xee, 0xf1, 0xea, 0xf9, 0xf5, 0xf3,
    0x00, 0x00, 0xfb, 0x2f, 0x7c, 0x7d, 0x7e, 0x7f, 0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0xed,
    0x00, 0xe9, 0x00, 0xc1, 0x00, 0x00, 0x87, 0x00, 0x00, 0x00, 0x00, 0xeb, 0x09, 0x00, 0xc2, 0x00,
];
#[rustfmt::skip]
const EXTENDED: [u8; 128] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0xb1, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xb0, 0x00, 0x00, 0x0d, 0xa3, 0x00, 0x00,
    0xad, 0xb7, 0xb3, 0x00, 0xb2, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xae, 0x00,
    0xaf, 0x00, 0xac, 0x00, 0x00, 0x6f, 0x00, 0x2c, 0xa5, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x24, 0x26, 0x21, 0x00, 0x25, 0x00, 0x27, 0x00, 0x23,
    0x28, 0x22, 0x2d, 0x2e, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x5b, 0x5c, 0x5d, 0x00, 0x5f,
    0x00, 0x00, 0x00, 0x00, 0x00, 0xaa, 0xab, 0xa8, 0xa9, 0xa7, 0xa6, 0xb6, 0xb4, 0xb5, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

// The only installed layout is a keyboard layout without an IME. On
// build 26100 it returns an empty name. Unknown layouts leave it alone.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetIMEFileNameW(
    layout: Handle,
    name: *mut u16,
    length: u32,
) -> u32 {
    if layout == US && length != 0 && !name.is_null() {
        unsafe { name.write(0) };
    }
    0
}

// US layout without dead keys. Only the aggregate modifier states
// participate in translation on build 26100.
pub(super) fn translated(key: u32, scan: u32, state: &[u8; 256], flags: u32) -> Option<u16> {
    if scan & 0x8000 != 0 && (flags & 2 == 0 || state[18] & 128 != 0) {
        return None;
    }
    if key == 0xe7 {
        return (scan & 255 == 0).then_some(0);
    }
    let shift = state[16] & 128 != 0;
    let control = state[17] & 128 != 0;
    let alt = state[18] & 128 != 0;
    if control {
        if alt {
            return None;
        }
        return Some(match (key, shift) {
            (0x41..=0x5a, _) => key as u16 - 64,
            (3 | 27 | 32, false) => key as u16,
            (8, false) => 127,
            (13, false) => 10,
            (0xdb..=0xdd, false) => key as u16 - 0xc0,
            (0xe2, false) => 28,
            (0x32, true) => 0,
            (0x36, true) => 30,
            (0xbd, true) => 31,
            _ => return None,
        });
    }
    if (0x41..=0x5a).contains(&key) {
        let upper = shift ^ (state[20] & 1 != 0);
        return Some(key as u16 + if upper { 0 } else { 32 });
    }
    // No stateful Alt+numpad composition.
    if (0x60..=0x69).contains(&key) && (shift || alt && scan & 255 != 0 && flags & 1 == 0) {
        return None;
    }
    if shift {
        let value = match key {
            0x30..=0x39 => b")!@#$%^&*("[(key - 0x30) as usize],
            0xba..=0xc0 => b":+<_>?~"[(key - 0xba) as usize],
            0xdb..=0xde => b"{|}\x22"[(key - 0xdb) as usize],
            0xe2 => b'|',
            _ => character(key) as u8,
        };
        return (value != 0).then_some(value as u16);
    }
    let value = character(key) as u16;
    (value != 0).then_some(value)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ToUnicodeEx(
    key: u32,
    scan: u32,
    state: *const u8,
    buffer: *mut u16,
    count: i32,
    flags: u32,
    layout: Handle,
) -> i32 {
    if state.is_null() || buffer.is_null() || count <= 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    let value = if layout == 0 || layout == US {
        translated(key, scan, unsafe { &*state.cast::<[u8; 256]>() }, flags)
    } else {
        None
    };
    unsafe { buffer.write(value.unwrap_or(0)) };
    i32::from(value.is_some())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetKeyboardState(state: *const u8) -> i32 {
    if crate::native(deados_abi::KEYBOARD_STATE, state as u64, 1, 0) != 1 {
        unsafe { SetLastError(998) };
        return 0;
    }
    1
}

fn scan(key: u32) -> u32 {
    let key = match key {
        0 => return 0,
        0x10 => 0xa0,
        0x11 => 0xa2,
        0x12 => 0xa4,
        0x13 => return 0xe11d,
        0x60..=0x69 => {
            return [0x52, 0x4f, 0x50, 0x51, 0x4b, 0x4c, 0x4d, 0x47, 0x48, 0x49]
                [(key - 0x60) as usize];
        }
        0x6e => return 0x53,
        _ => key,
    };
    for (prefix, table) in [(0, &PLAIN), (0xe000, &EXTENDED)] {
        if let Some(i) = table.iter().position(|v| u32::from(*v) == key) {
            return prefix | i as u32;
        }
    }
    0
}

fn character(key: u32) -> u32 {
    match key {
        3 | 8 | 9 | 13 | 27 | 32 | 0x30..=0x39 | 0x41..=0x5a => key,
        0x60..=0x69 => key - 0x30,
        0x6a..=0x6f => u32::from(b"*+\0-./"[(key - 0x6a) as usize]),
        0xba..=0xc0 => u32::from(b";=,-./\x60"[(key - 0xba) as usize]),
        0xdb..=0xde => u32::from(b"[\\]'"[(key - 0xdb) as usize]),
        0xe2 => 92,
        _ => 0,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn MapVirtualKeyW(code: u32, kind: u32) -> u32 {
    match kind {
        0 if code != 0x13 => scan(code) & 255,
        4 => scan(code),
        2 => character(code),
        1 | 3 => {
            let key = match code {
                0..=127 => PLAIN[code as usize],
                0xe000..=0xe07f => EXTENDED[(code & 127) as usize],
                0xe11d => 0x13,
                _ => 0,
            };
            if kind == 1 && (0xa0..=0xa5).contains(&key) {
                0x10 + u32::from((key - 0xa0) / 2)
            } else {
                u32::from(key)
            }
        }
        _ => 0,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn MapVirtualKeyExW(code: u32, kind: u32, layout: Handle) -> u32 {
    if layout != 0 && layout != US {
        return 0;
    }
    MapVirtualKeyW(code, kind)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetKeyboardLayout(thread: u32) -> Handle {
    if thread == 0 || thread == unsafe { crate::process::GetCurrentThreadId() } {
        US
    } else {
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetKeyboardLayoutList(count: i32, out: *mut Handle) -> i32 {
    if count < 0 || count > 0 && out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    if count > 0 {
        unsafe { out.write(US) };
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetKeyboardLayoutNameW(out: *mut u16) -> i32 {
    if out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { out.cast::<[u16; 9]>().write(crate::wide("00000409\0")) };
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ToUnicode(
    key: u32,
    scan: u32,
    state: *const u8,
    buffer: *mut u16,
    count: i32,
    flags: u32,
) -> i32 {
    unsafe { ToUnicodeEx(key, scan, state, buffer, count, flags, 0) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SendInput(
    count: u32,
    inputs: *const core::ffi::c_void,
    size: i32,
) -> u32 {
    // Hardware events are routed by the session. Posting a window message
    // would not update the global input state required by SendInput.
    let expected = if cfg!(target_pointer_width = "64") {
        40
    } else {
        28
    };
    let error = if count == 0 || inputs.is_null() || size != expected {
        87
    } else {
        50
    };
    unsafe { SetLastError(error) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn keybd_event(_key: u8, _scan: u8, _flags: u32, _extra: usize) {
    // This session has no injected input path, as for SendInput.
    unsafe { SetLastError(50) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetKeyNameTextW(param: i32, out: *mut u16, count: i32) -> i32 {
    if out.is_null() || count <= 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    let code = ((param >> 16) & 255) as usize;
    let key = if param & (1 << 24) != 0 {
        EXTENDED.get(code)
    } else {
        PLAIN.get(code)
    }
    .copied()
    .unwrap_or(0);
    let generic = param & (1 << 25) != 0;
    let single = [key];
    let name: &[u8] = match key {
        b'A'..=b'Z' | b'0'..=b'9' => &single,
        8 => b"Backspace",
        9 => b"Tab",
        13 => b"Enter",
        20 => b"Caps Lock",
        27 => b"Esc",
        32 => b"Space",
        33 => b"Page Up",
        34 => b"Page Down",
        35 => b"End",
        36 => b"Home",
        37 => b"Left",
        38 => b"Up",
        39 => b"Right",
        40 => b"Down",
        45 => b"Insert",
        46 => b"Delete",
        0xa1 if !generic => b"Right Shift",
        0xa0 | 0xa1 => b"Shift",
        0xa3 if !generic => b"Right Ctrl",
        0xa2 | 0xa3 => b"Ctrl",
        0xa5 if !generic => b"Right Alt",
        0xa4 | 0xa5 => b"Alt",
        0x70..=0x7b => [
            &b"F1"[..],
            b"F2",
            b"F3",
            b"F4",
            b"F5",
            b"F6",
            b"F7",
            b"F8",
            b"F9",
            b"F10",
            b"F11",
            b"F12",
        ][(key - 0x70) as usize],
        _ => b"",
    };
    let n = name.len().min(count as usize - 1);
    unsafe {
        for (i, &c) in name[..n].iter().enumerate() {
            out.add(i).write(c as u16)
        }
        out.add(n).write(0)
    }
    n as i32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn MapVirtualKeyA(code: u32, kind: u32) -> u32 {
    MapVirtualKeyW(code, kind)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn MapVirtualKeyExA(code: u32, kind: u32, layout: Handle) -> u32 {
    // The supported US layout emits only ASCII in MAPVK_VK_TO_CHAR.
    MapVirtualKeyExW(code, kind, layout)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn VkKeyScanExA(ch: u8, layout: Handle) -> i16 {
    if (layout != 0 && layout != US) || !ch.is_ascii() {
        return -1;
    }
    // Prefer a dedicated key to a control chord and exclude the numeric
    // keypad. The US layout uses Shift and Ctrl, with no AltGr or dead keys.
    match ch {
        3 | 8 | 9 | 13 | 27 | 32 | b'0'..=b'9' => return i16::from(ch),
        b'a'..=b'z' => return i16::from(ch.to_ascii_uppercase()),
        b'A'..=b'Z' => return 0x100 | i16::from(ch),
        10 => return 0x20d,
        127 => return 0x208,
        1..=26 => return 0x240 + i16::from(ch),
        _ => {}
    }
    let mut state = [0; 256];
    for modifiers in [0, 1, 2, 3] {
        state[16] = (modifiers & 1) << 7;
        state[17] = (modifiers & 2) << 6;
        for key in (0x30..=0x39).chain(0xba..=0xc0).chain(0xdb..=0xde) {
            if translated(key, 0, &state, 0) == Some(u16::from(ch)) {
                return (i16::from(modifiers) << 8) | key as i16;
            }
        }
    }
    -1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ToAsciiEx(
    key: u32,
    scan: u32,
    state: *const u8,
    out: *mut u16,
    flags: u32,
    layout: Handle,
) -> i32 {
    if out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut ch = 0;
    let count = unsafe { ToUnicodeEx(key, scan, state, &mut ch, 1, flags, layout) };
    if count == 1 {
        let b = char::from_u32(u32::from(ch)).map_or(b'?', crate::nls::codepage::encode_scalar);
        unsafe { out.write(u16::from(b)) }
    }
    count
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ToAscii(
    key: u32,
    scan: u32,
    state: *const u8,
    out: *mut u16,
    flags: u32,
) -> i32 {
    unsafe { ToAsciiEx(key, scan, state, out, flags, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ActivateKeyboardLayout(layout: Handle, flags: u32) -> Handle {
    if flags & !0x40000100 != 0 || !matches!(layout, 0 | 1 | US) {
        unsafe { SetLastError(50) };
        return 0;
    }
    US
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadKeyboardLayoutA(name: *const u8, flags: u32) -> Handle {
    if name.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    for (i, b) in b"00000409\0".iter().enumerate() {
        if unsafe { name.add(i).read() } != *b {
            unsafe { SetLastError(1811) };
            return 0;
        }
    }
    if flags & !0x4000019b != 0 {
        unsafe { SetLastError(1004) };
        return 0;
    }
    US
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mouse_event(
    _flags: u32,
    _dx: u32,
    _dy: u32,
    _data: u32,
    _extra: usize,
) {
    unsafe { SetLastError(50) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetKeyboardLayoutNameA(out: *mut u8) -> i32 {
    if out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { out.cast::<[u8; 9]>().write(*b"00000409\0") };
    1
}
