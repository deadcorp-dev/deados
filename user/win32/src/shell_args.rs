//! SHELL32 command line rules. The executable token has its own quoting
//! rules. All pointers and strings share one LocalFree allocation.
use crate::{LocalAlloc, SetLastError};
use core::ptr;
fn split(
    mut text: &[u16],
    mut begin: impl FnMut(usize, usize),
    mut put: impl FnMut(usize, u16),
) -> usize {
    let mut pos = 0;
    let mut emit = |v| {
        put(pos, v);
        pos += 1;
    };
    begin(0, 0);
    let quoted = text.first() == Some(&34);
    if quoted {
        text = &text[1..]
    }

    while let Some((&v, tail)) = text.split_first() {
        text = tail;
        let end = if quoted {
            v == 34
        } else {
            matches!(v, 9..=13 | 32)
        };
        if end {
            break;
        }
        emit(v);
    }
    emit(0);
    let mut count = 1;

    let ws = |c: &u16| matches!(*c, 9 | 32);
    loop {
        while text.first().is_some_and(ws) {
            text = &text[1..];
        }
        if text.is_empty() {
            break;
        }
        begin(count, pos);
        count += 1;
        let mut quoted = false;
        let mut add = |c| {
            put(pos, c);
            pos += 1;
        };
        while !text.is_empty() && (quoted || !ws(&text[0])) {
            let mut slashes = 0;
            while text.first() == Some(&92) {
                slashes += 1;
                text = &text[1..];
            }
            if text.first() != Some(&34) {
                for _ in 0..slashes {
                    add(92)
                }
                if slashes == 0 {
                    add(text[0]);
                    text = &text[1..]
                }
                continue;
            }
            for _ in 0..slashes / 2 {
                add(92)
            }
            if slashes % 2 == 1 {
                add(34);
                text = &text[1..];
                continue;
            }
            // In a quote run each triple contributes one literal quote. A
            // preceding open quote participates in the first triple.
            let mut quotes = usize::from(quoted);
            while text.first() == Some(&34) {
                quotes += 1;
                text = &text[1..]
            }
            for _ in 0..quotes / 3 {
                add(34)
            }
            quoted = quotes % 3 == 1;
        }
        add(0);
    }
    count
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CommandLineToArgvW(
    line: *const u16,
    argc: *mut i32,
) -> *mut *mut u16 {
    if line.is_null() || argc.is_null() {
        unsafe { SetLastError(87) };
        return ptr::null_mut();
    }
    let Some(text) = (unsafe { crate::process::units(line, 32768) }) else {
        unsafe { SetLastError(206) };
        return ptr::null_mut();
    };
    let mut path = [0u16; 512];
    let (text, count) = if text.is_empty() {
        let n = match crate::modules::file_name(0, &mut path) {
            Ok(n) => n,
            Err(e) => {
                unsafe { SetLastError(e) };
                return ptr::null_mut();
            }
        };
        (&path[..n], 1)
    } else {
        (text, split(text, |_, _| {}, |_, _| {}))
    };
    let total = (count + 1) * size_of::<usize>() + 2 * (text.len() + 1);
    let args = unsafe { LocalAlloc(0, total) } as *mut *mut u16;
    if args.is_null() {
        return args;
    }
    unsafe {
        let buffer = args.add(count + 1).cast::<u16>();
        if ptr::eq(text.as_ptr(), path.as_ptr()) {
            args.write(buffer);
            ptr::copy_nonoverlapping(text.as_ptr(), buffer, text.len());
            buffer.add(text.len()).write(0);
        } else {
            split(
                text,
                |i, pos| args.add(i).write(buffer.add(pos)),
                |i, c| buffer.add(i).write(c),
            );
        }
        args.add(count).write(ptr::null_mut());
        argc.write(count as i32);
        SetLastError(0);
    }
    args
}
