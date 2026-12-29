//! The owner keeps its window and command history. An attached reader
//! edits its own line so hidden input never enters the shell's editor.
use super::*;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
static CLIENT: AtomicBool = AtomicBool::new(false);
static MODE: AtomicU32 = AtomicU32::new(7);
static READING: AtomicBool = AtomicBool::new(false);
static mut PENDING: Vec<u16> = Vec::new();

pub(super) fn mode() -> u32 {
    MODE.load(Ordering::Acquire)
}

pub(super) fn set_mode(value: u32) -> i32 {
    if !matches!(value, 0..=3 | 6 | 7) {
        return fail(50);
    }
    MODE.store(value, Ordering::Release);
    1
}

pub(super) fn forward(ch: u16) -> bool {
    call(8, ch.into(), 0) == Ok(1)
}

fn read_line(line: &mut Vec<u16>) -> Result<(), u32> {
    let mode = mode();
    line.try_reserve(514).map_err(|_| 8u32)?;
    loop {
        let ch = call(7, 0, 0)? as u16;
        if ch == 0 {
            unsafe { Sleep(10) };
            continue;
        }
        if mode & 2 == 0 {
            line.push(ch);
            return Ok(());
        }
        let single = [ch];
        let echo: &[u16] = match ch {
            13 => {
                line.extend_from_slice(&[13, 10]);
                &[13, 10]
            }
            8 if !line.is_empty() => {
                *line.last_mut().unwrap() = 0;
                line.pop();
                &[8, 32, 8]
            }
            3 if mode & 1 != 0 => return Err(995),
            32.. if line.len() < 512 => {
                line.push(ch);
                &single
            }
            _ => continue,
        };
        if mode & 4 != 0 {
            call(4, echo.as_ptr() as u64, echo.len() as u64)?;
        }
        if ch == 13 {
            return Ok(());
        }
    }
}

pub(super) unsafe fn read(data: *mut u16, count: u32, read: *mut u32) -> i32 {
    if READING.swap(true, Ordering::Acquire) {
        return fail(170);
    }
    // READING grants exclusive access across short ReadFile/ReadConsole calls.
    let line = unsafe { &mut *(&raw mut PENDING) };
    if line.is_empty() {
        let result = read_line(line);
        let _ = call(9, 0, 0);
        if let Err(error) = result {
            line.fill(0);
            line.clear();
            READING.store(false, Ordering::Release);
            return fail(error);
        }
    }
    let n = line.len().min(count as usize);
    unsafe {
        ptr::copy_nonoverlapping(line.as_ptr(), data, n);
        read.write(n as u32);
    }
    let remaining = line.len() - n;
    line.copy_within(n.., 0);
    line[remaining..].fill(0);
    line.truncate(remaining);
    READING.store(false, Ordering::Release);
    1
}

fn call(op: u64, a: u64, b: u64) -> Result<u32, u32> {
    let s = unsafe { crate::ntdll::invoke(abi::CONSOLE_SERVICE, op, a, b, 0, 0, 0) };
    if s < 0 {
        Err(crate::files::status_error(s))
    } else {
        Ok(s as u32)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetConsoleProcessList(ids: *mut u32, capacity: u32) -> u32 {
    match call(6, ids as u64, capacity.into()) {
        Ok(count) => count,
        Err(error) => {
            fail(error);
            0
        }
    }
}

pub(super) fn host(window: Handle) -> Result<(), u32> {
    call(0, window as u64, 0).map(|_| ())
}
pub(super) fn detach() {
    CLIENT.store(false, Ordering::Release);
    let _ = call(2, 0, 0);
    if !READING.swap(true, Ordering::Acquire) {
        let line = unsafe { &mut *(&raw mut PENDING) };
        line.fill(0);
        line.clear();
        READING.store(false, Ordering::Release);
    }
}
pub(super) fn window() -> Handle {
    if CLIENT.load(Ordering::Acquire) {
        if let Ok(w) = call(3, 0, 0) {
            return w as Handle;
        }
        CLIENT.store(false, Ordering::Release);
    }
    0
}
pub(super) fn drain(c: &mut Console) {
    let mut buffer = [0u16; 512];
    let mut changed = false;
    for _ in 0..8 {
        let Ok(n) = call(5, buffer.as_mut_ptr() as u64, 0) else {
            break;
        };
        if n == 0 {
            break;
        }
        for &ch in &buffer[..n as usize] {
            c.put(ch)
        }
        changed = true;
        if n < 512 {
            break;
        }
    }
    if changed {
        c.follow()
    }
}
pub(super) unsafe fn write<T: Copy>(
    data: *const T,
    count: u32,
    written: *mut u32,
    decode: impl Fn(T) -> u16,
) -> i32 {
    if count > 65536 {
        return fail(87);
    }
    if count != 0 && data.is_null() {
        return fail(998);
    }
    let mut chunk = [0u16; 512];
    let mut done = 0;
    while done < count as usize {
        let n = chunk.len().min(count as usize - done);
        for (i, c) in chunk[..n].iter_mut().enumerate() {
            *c = decode(unsafe { data.add(done + i).read_unaligned() })
        }
        if let Err(e) = call(4, chunk.as_ptr() as u64, n as u64) {
            if done == 0 {
                return fail(e);
            }
            break;
        }
        done += n
    }
    if !written.is_null() {
        unsafe { written.write_unaligned(done as u32) }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AttachConsole(pid: u32) -> i32 {
    if let Err(e) = call(1, pid as u64, 0) {
        return fail(e);
    }
    install();
    1
}

pub(super) fn inherit() {
    if call(3, 0, 0).is_ok() {
        install();
    }
}

fn install() {
    MODE.store(7, Ordering::Release);
    CLIENT.store(true, Ordering::Release);
    input::reset();
    unsafe {
        SetStdHandle((-10i32) as u32, INPUT);
        SetStdHandle((-11i32) as u32, OUTPUT);
        SetStdHandle((-12i32) as u32, OUTPUT);
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetConsoleDisplayMode(mode: *mut u32) -> i32 {
    if mode.is_null() {
        return fail(87);
    }
    if let Err(e) = call(3, 0, 0) {
        return fail(e);
    }
    // The desktop only hosts windowed consoles.
    unsafe { mode.write(0) }
    1
}
