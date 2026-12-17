//! Attach to the output side of another live console in this session.
//! The owner retains its window, processed output, editing and input state.
use super::*;
use core::sync::atomic::{AtomicBool, Ordering};
static CLIENT: AtomicBool = AtomicBool::new(false);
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
