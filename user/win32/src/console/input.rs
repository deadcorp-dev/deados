//! Keyboard input records for the desktop console and its cooked editor.
use super::*;
use deados_bindings::{InputEvent, InputRecord, KeyEventRecord, SrwLock};
type Handler = unsafe extern "system" fn(u32) -> i32;
#[derive(Clone, Copy, Default)]
struct Controls {
    ignore: bool,
    handlers: [Option<Handler>; 16],
}
static mut CONTROLS: Controls = Controls {
    ignore: false,
    handlers: [None; 16],
};
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
fn controls<T>(f: impl FnOnce(&mut Controls) -> T) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let result = f(&mut *(&raw mut CONTROLS));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        result
    }
}
pub(super) fn reset() {
    controls(|c| *c = Controls::default())
}
pub(super) fn control(kind: u32) -> bool {
    let c = controls(|c| *c);
    (kind == 0 && c.ignore)
        || c.handlers
            .iter()
            .rev()
            .flatten()
            .any(|handler| unsafe { handler(kind) != 0 })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetConsoleCtrlHandler(
    handler: Option<unsafe extern "system" fn(u32) -> i32>,
    add: i32,
) -> i32 {
    controls(|c| {
        let Some(handler) = handler else {
            c.ignore = add != 0;
            return 1;
        };
        if add != 0 {
            let Some(dst) = c.handlers.iter_mut().find(|h| h.is_none()) else {
                return fail(8);
            };
            *dst = Some(handler);
        } else {
            let Some(i) = c
                .handlers
                .iter()
                .rposition(|h| h.is_some_and(|v| core::ptr::fn_addr_eq(v, handler)))
            else {
                return fail(87);
            };
            c.handlers[i..].rotate_left(1);
            c.handlers[15] = None;
        }
        1
    })
}

pub(super) unsafe fn keyboard(window: Handle, msg: u32, wp: usize, lp: isize) {
    let down = msg == WM_KEYDOWN;
    let character = unsafe { window_record(window) }
        .and_then(|w| w.translation)
        .filter(|v| v.key == wp && v.message == msg)
        .map_or(0, |v| v.character);
    if attachment::forward(if down { character } else { 0 }) {
        return;
    }
    if down && character == 3 && control(0) {
        return;
    }
    let mut control_state = ((lp as u32 >> 24) & 1) << 8;
    for (vk, bit) in [(16, 16), (17, 8), (18, 2)] {
        if unsafe { GetKeyState(vk) } < 0 {
            control_state |= bit;
        }
    }
    let key = KeyEventRecord {
        down: i32::from(down),
        repeat: (lp as u16).max(1),
        virtual_key: wp as u16,
        scan: ((lp >> 16) & 255) as u16,
        character,
        control_state,
    };
    if let Some(c) = unsafe { console() } {
        if c.records.try_reserve(1).is_ok() {
            c.records.push_back(InputRecord {
                kind: 1,
                event: InputEvent { key },
            });
        }
    }
}

// Dispatch only the console's keyboard traffic during nonblocking queries.
pub(super) unsafe fn pump(handle: Handle) -> Result<(), u32> {
    let window = unsafe { GetConsoleWindow() };
    if handle != INPUT || window == 0 {
        return Err(6);
    }
    let mut message = Message::default();
    for _ in 0..256 {
        if unsafe { PeekMessageW(&mut message, window, WM_KEYDOWN, 0x101, 1) } == 0 {
            break;
        }
        if message.message == 0x12 {
            unsafe { PostQuitMessage(message.wparam as i32) };
            return Err(995);
        }
        unsafe {
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNumberOfConsoleInputEvents(
    handle: Handle,
    count: *mut u32,
) -> i32 {
    if let Err(e) = unsafe { pump(handle) } {
        return fail(e);
    }
    if count.is_null() {
        return fail(87);
    }
    let Some(c) = (unsafe { console() }) else {
        return fail(6);
    };
    unsafe { count.write(c.records.len() as u32) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WriteConsoleInputW(
    handle: Handle,
    buffer: *const deados_bindings::InputRecord,
    length: u32,
    written: *mut u32,
) -> i32 {
    if let Err(e) = unsafe { pump(handle) } {
        return fail(e);
    }
    if written.is_null() || (buffer.is_null() && length != 0) {
        return fail(87);
    }
    let Some(c) = (unsafe { console() }) else {
        return fail(6);
    };
    if c.records.try_reserve(length as usize).is_err() {
        return fail(8);
    }
    for i in 0..length as usize {
        c.records
            .push_back(unsafe { buffer.add(i).read_unaligned() });
    }
    unsafe { written.write(length) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PeekConsoleInputA(
    handle: Handle,
    buffer: *mut deados_bindings::InputRecord,
    length: u32,
    read: *mut u32,
) -> i32 {
    if let Err(e) = unsafe { pump(handle) } {
        return fail(e);
    }
    if read.is_null() || buffer.is_null() || length == 0 {
        return fail(87);
    }
    let Some(c) = (unsafe { console() }) else {
        return fail(6);
    };
    let count = c.records.len().min(length as usize);
    for (i, mut record) in c.records.iter().copied().take(count).enumerate() {
        if record.kind == 1 {
            let unit = unsafe { record.event.key.character };
            record.event.key.character = OEM_437.encode_exact(unit).unwrap_or(b'?') as u16;
        }
        unsafe { buffer.add(i).write_unaligned(record) };
    }
    unsafe { read.write(count as u32) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReadConsoleInputW(
    handle: Handle,
    buffer: *mut deados_bindings::InputRecord,
    length: u32,
    read: *mut u32,
) -> i32 {
    if let Err(e) = unsafe { pump(handle) } {
        return fail(e);
    }
    if read.is_null() || buffer.is_null() || length == 0 {
        return fail(87);
    }
    loop {
        let Some(c) = (unsafe { console() }) else {
            return fail(6);
        };
        if c.window == 0 {
            return fail(995);
        }
        let count = c.records.len().min(length as usize);
        if count != 0 {
            for (i, record) in c.records.drain(..count).enumerate() {
                unsafe { buffer.add(i).write_unaligned(record) };
            }
            unsafe { read.write(count as u32) };
            return 1;
        }
        let mut message = Message::default();
        if unsafe { GetMessageW(&mut message, 0, 0, 0) } <= 0 {
            return fail(995);
        }
        unsafe {
            DispatchMessageW(&message);
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GenerateConsoleCtrlEvent(kind: u32, _group: u32) -> i32 {
    // Console groups and asynchronous control delivery are not implemented.
    fail(if kind > 1 { 87 } else { 50 })
}
