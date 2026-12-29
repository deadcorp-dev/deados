//! OEM 437 adapters for the owned console.
use super::*;
use deados_bindings::{CharInfoA, InputRecord};

// The owned buffer is fixed size. Its viewport can still scroll vertically.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetConsoleScreenBufferSize(handle: Handle, size: Coord) -> i32 {
    if handle != OUTPUT || unsafe { console() }.is_none() {
        return fail(6);
    }
    if size.x <= 0 || size.y <= 0 {
        return fail(87);
    }
    if size.x as usize != COLS || size.y as usize != ROWS {
        return fail(50);
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetConsoleWindowInfo(
    handle: Handle,
    absolute: i32,
    rect: *const SmallRect,
) -> i32 {
    let Some(c) = (unsafe { console() }).filter(|_| handle == OUTPUT) else {
        return fail(6);
    };
    if rect.is_null() {
        return fail(87);
    }
    let r = unsafe { rect.read_unaligned() };
    let height = window_rows(c.window) as i32;
    let (mut top, mut bottom, mut right) =
        (i32::from(r.top), i32::from(r.bottom), i32::from(r.right));
    if absolute == 0 {
        top += c.top as i32;
        bottom += c.top as i32 + height - 1;
        right += COLS as i32 - 1;
    }
    if r.left < 0
        || top < 0
        || right < i32::from(r.left)
        || bottom < top
        || right >= COLS as i32
        || bottom >= ROWS as i32
    {
        return fail(87);
    }
    if r.left != 0 || right != COLS as i32 - 1 || bottom - top + 1 != height {
        return fail(50);
    }
    c.top = top as usize;
    c.repaint();
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ScrollConsoleScreenBufferA(
    handle: Handle,
    source: *const SmallRect,
    clip: *const SmallRect,
    destination: Coord,
    fill: *const CharInfoA,
) -> i32 {
    let Some(c) = (unsafe { console() }).filter(|_| handle == OUTPUT) else {
        return fail(6);
    };
    if source.is_null() || fill.is_null() {
        return fail(87);
    }
    let source = unsafe { source.read_unaligned() };
    let fill = unsafe { fill.read_unaligned() };
    if source.left > source.right || source.top > source.bottom {
        return fail(87);
    }
    let dx = i32::from(destination.x) - i32::from(source.left);
    let dy = i32::from(destination.y) - i32::from(source.top);
    let mut clip = if clip.is_null() {
        SmallRect {
            left: 0,
            top: 0,
            right: COLS as i16 - 1,
            bottom: ROWS as i16 - 1,
        }
    } else {
        unsafe { clip.read_unaligned() }
    };
    clip.left = clip.left.max(0);
    clip.top = clip.top.max(0);
    clip.right = clip.right.min(COLS as i16 - 1);
    clip.bottom = clip.bottom.min(ROWS as i16 - 1);
    let contains = |x: i32, y: i32| {
        (i32::from(source.left)..=i32::from(source.right)).contains(&x)
            && (i32::from(source.top)..=i32::from(source.bottom)).contains(&y)
    };
    // Clip writes only. A source cell outside the clip can move into it.
    // Read from the old buffer even when the rectangles overlap.
    let mut old = Vec::new();
    if old.try_reserve_exact(c.cells.len()).is_err() {
        return fail(8);
    }
    old.extend_from_slice(&c.cells);
    let blank = Cell {
        ch: OEM_437.decode(fill.ascii),
        attr: fill.attributes & 255,
    };
    for row in clip.top..=clip.bottom {
        for col in clip.left..=clip.right {
            let (x, y) = (i32::from(col), i32::from(row));
            let (sx, sy) = (x - dx, y - dy);
            let cell = &mut c.cells[row as usize * COLS + col as usize];
            if contains(sx, sy) && (0..COLS as i32).contains(&sx) && (0..ROWS as i32).contains(&sy)
            {
                *cell = old[sy as usize * COLS + sx as usize];
            } else if contains(x, y) {
                *cell = blank;
            }
        }
    }
    c.repaint();
    1
}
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
