//! OEM 437 adapters for the owned console.
use super::*;
use deados_bindings::{CharInfoA, InputRecord};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetConsoleTitleA(title: *const u8) -> i32 {
    if title.is_null() {
        return fail(87);
    }
    let mut text = Vec::new();
    for i in 0..32768 {
        let byte = unsafe { title.add(i).read() };
        if text.try_reserve(1).is_err() {
            return fail(8);
        }
        text.push(OEM_437.decode(byte));
        if byte == 0 {
            return unsafe { SetConsoleTitleW(text.as_ptr()) };
        }
    }
    fail(87)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FlushConsoleInputBuffer(handle: Handle) -> i32 {
    if let Err(e) = unsafe { input::pump(handle) } {
        return fail(e);
    }
    let Some(c) = (unsafe { console() }) else {
        return fail(6);
    };
    c.records.clear();
    c.ready.clear();
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReadConsoleInputA(
    handle: Handle,
    buffer: *mut InputRecord,
    length: u32,
    read: *mut u32,
) -> i32 {
    unsafe {
        if ReadConsoleInputW(handle, buffer, length, read) == 0 {
            return 0;
        }
        for i in 0..read.read() as usize {
            let p = buffer.add(i);
            let mut r = p.read_unaligned();
            if r.kind == 1 {
                r.event.key.character =
                    OEM_437.encode_exact(r.event.key.character).unwrap_or(b'?') as u16;
                p.write_unaligned(r)
            }
        }
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WriteConsoleOutputA(
    handle: Handle,
    buffer: *const CharInfoA,
    size: Coord,
    at: Coord,
    region: *mut SmallRect,
) -> i32 {
    if handle != OUTPUT {
        return fail(6);
    }
    let Some(c) = (unsafe { console() }) else {
        return fail(6);
    };
    if buffer.is_null() || region.is_null() || size.x <= 0 || size.y <= 0 || at.x < 0 || at.y < 0 {
        return fail(87);
    }
    let mut r = unsafe { region.read() };
    let x = i32::from(at.x) - i32::from(r.left);
    let y = i32::from(at.y) - i32::from(r.top);
    r.left = r.left.max(0);
    r.top = r.top.max(0);
    r.right = i32::from(r.right)
        .min(COLS as i32 - 1)
        .min(i32::from(size.x) - x - 1)
        .max(-1) as i16;
    r.bottom = i32::from(r.bottom)
        .min(ROWS as i32 - 1)
        .min(i32::from(size.y) - y - 1)
        .max(-1) as i16;
    for row in r.top..=r.bottom {
        for col in r.left..=r.right {
            let i = (i32::from(row) + y) as usize * size.x as usize + (i32::from(col) + x) as usize;
            let cell = unsafe { buffer.add(i).read() };
            c.cells[row as usize * COLS + col as usize] = Cell {
                ch: OEM_437.decode(cell.ascii),
                attr: cell.attributes & 255,
            };
        }
    }
    unsafe { region.write(r) };
    c.repaint();
    1
}
