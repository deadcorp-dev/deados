use super::bytes;
use core::ptr;

const MAX_URL: usize = 2084;
const INVALID_ARGUMENT: i32 = 0x8007_0057u32 as i32;
const POINTER: i32 = 0x8000_4003u32 as i32;
const FAIL: i32 = 0x8000_4005u32 as i32;
const UNEXPECTED: i32 = 0x8000_ffffu32 as i32;

fn scheme<T: Copy + Into<u16>>(text: &[T]) -> Option<usize> {
    let end = text
        .iter()
        .position(|&unit| !matches!(unit.into(), 48..=57 | 65..=90 | 97..=122 | 43 | 45 | 46))?;
    (end > 1 && text[end].into() == b':' as u16).then_some(end)
}

fn equal(text: &[u16], ascii: &str) -> bool {
    text.iter()
        .copied()
        .map(super::strings::fold)
        .eq(ascii.bytes().map(u16::from))
}

fn query(text: &[u16]) -> &[u16] {
    let Some(at) = text.iter().position(|&unit| unit == b'?' as u16) else {
        return &[];
    };
    text[at + 1..]
        .split(|&unit| unit == b'#' as u16)
        .next()
        .unwrap_or(&[])
}

fn authority(text: &[u16]) -> Option<(&[u16], &[u16])> {
    let text = text.strip_prefix(&[47, 47])?;
    let end = text
        .iter()
        .position(|&unit| matches!(unit, 47 | 92 | 35 | 63))
        .unwrap_or(text.len());
    Some(text.split_at(end))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathIsURLA(text: *const u8) -> i32 {
    i32::from(unsafe { bytes(text, MAX_URL) }.and_then(scheme).is_some())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathIsURLW(text: *const u16) -> i32 {
    unsafe { UrlIsW(text, 0) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UrlIsW(text: *const u16, kind: u32) -> i32 {
    let Some(text) = (unsafe { crate::process::units(text, MAX_URL - 1) }) else {
        return 0;
    };
    let Some(end) = scheme(text) else { return 0 };
    let (protocol, rest) = (&text[..end], &text[end + 1..]);
    let opaque = ["mailto", "javascript", "vbscript", "about", "shell"]
        .iter()
        .any(|name| equal(protocol, name));
    match kind {
        0 => 1,
        1 => i32::from(opaque),
        2 => {
            if ["javascript", "vbscript", "about"]
                .iter()
                .any(|name| equal(protocol, name))
            {
                4
            } else {
                0
            }
        }
        3 => i32::from(equal(protocol, "file")),
        5 => i32::from(authority(rest).is_some_and(|(_, path)| {
            let path = path
                .split(|&unit| matches!(unit, 35 | 63))
                .next()
                .unwrap_or(&[]);
            path.is_empty() || path.last() == Some(&47)
        })),
        6 => i32::from(!query(rest).is_empty()),
        _ => 0,
    }
}

fn host_and_port(text: &[u16]) -> (&[u16], Option<&[u16]>) {
    let start = if text.first() == Some(&91) {
        text.iter()
            .position(|&unit| unit == 93)
            .map_or(text.len(), |at| at + 1)
    } else {
        0
    };
    match text[start..].iter().position(|&unit| unit == 58) {
        Some(at) => (&text[..start + at], Some(&text[start + at + 1..])),
        None => (text, None),
    }
}

fn part<'a>(protocol: &[u16], rest: &'a [u16], kind: u32) -> Result<&'a [u16], i32> {
    if kind == 6 {
        return Ok(query(rest));
    }
    let file = equal(protocol, "file");
    if file && kind == 2 {
        return Ok(authority(rest).map_or(&[], |(host, _)| host));
    }
    if !["http", "https", "ftp", "gopher", "telnet", "nntp"]
        .iter()
        .any(|name| equal(protocol, name))
    {
        return Err(FAIL);
    }
    let (server, _) = authority(rest).ok_or(FAIL)?;
    let (user, server) = match server.iter().rposition(|&unit| unit == 64) {
        Some(at) => (Some(&server[..at]), &server[at + 1..]),
        None => (None, server),
    };
    let (host, port) = host_and_port(server);
    match kind {
        2 => Ok(host),
        3 => user
            .and_then(|text| text.split(|&unit| unit == 58).next())
            .ok_or(INVALID_ARGUMENT),
        4 => user
            .and_then(|text| {
                text.iter()
                    .position(|&unit| unit == 58)
                    .map(|at| &text[at + 1..])
            })
            .ok_or(INVALID_ARGUMENT),
        5 => port.ok_or(INVALID_ARGUMENT),
        _ => Err(UNEXPECTED),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UrlGetPartW(
    text: *const u16,
    output: *mut u16,
    count: *mut u32,
    kind: u32,
    flags: u32,
) -> i32 {
    if output.is_null() || count.is_null() || kind == 0 || unsafe { count.read() } == 0 {
        return INVALID_ARGUMENT;
    }
    if kind > 6 {
        return UNEXPECTED;
    }
    let Some(text) = (unsafe { crate::process::units(text, MAX_URL - 1) }) else {
        return INVALID_ARGUMENT;
    };
    let (protocol, rest) =
        scheme(text).map_or((&[][..], text), |end| (&text[..end], &text[end + 1..]));
    let value = if kind == 1 {
        Ok(protocol)
    } else {
        part(protocol, rest, kind)
    };
    let value = match value {
        Ok(value) => value,
        Err(status) => return status,
    };
    let scheme_length = if flags & 1 != 0 && (2..=5).contains(&kind) && !equal(protocol, "file") {
        protocol.len() + 1
    } else {
        0
    };
    let length = scheme_length + value.len();
    if unsafe { count.read() } <= length as u32 {
        unsafe { count.write(length as u32 + 1) };
        return POINTER;
    }
    // Both spans point into the source URL. Stage the result before touching
    // the caller's destination so an overlapping buffer behaves the same way.
    let mut buffer = [0; MAX_URL];
    if scheme_length != 0 {
        buffer[..scheme_length - 1].copy_from_slice(protocol);
        buffer[scheme_length - 1] = 58;
    }
    buffer[scheme_length..length].copy_from_slice(value);
    unsafe {
        ptr::copy_nonoverlapping(buffer.as_ptr(), output, length + 1);
        count.write(length as u32);
    }
    0
}

fn file_drive(path: &[u8]) -> bool {
    matches!(path, [b'a'..=b'z' | b'A'..=b'Z', b':' | b'|', ..])
}

fn file_path(url: &[u8], output: &mut [u8; MAX_URL]) -> Result<usize, i32> {
    let body = url
        .get(5..)
        .filter(|_| url[..5].eq_ignore_ascii_case(b"file:"))
        .ok_or(INVALID_ARGUMENT)?;
    let body = body
        .split(|&byte| matches!(byte, b'#' | b'?'))
        .next()
        .unwrap_or(&[]);
    let separator = |byte: u8| matches!(byte, b'/' | b'\\');
    let slashes = body.iter().take_while(|&&byte| separator(byte)).count();
    let tail = &body[slashes..];
    let mut prefix = 0;
    let mut path = tail;
    if slashes == 2 && !tail.is_empty() && !file_drive(tail) {
        let host_len = tail
            .iter()
            .position(|&byte| separator(byte))
            .unwrap_or(tail.len());
        if tail[..host_len].eq_ignore_ascii_case(b"localhost") {
            path = &tail[host_len..];
            if !path.is_empty() && file_drive(&path[1..]) {
                path = &path[1..];
            }
        } else {
            prefix = 2;
        }
    } else if slashes >= 4 {
        prefix = 2;
    } else if slashes != 0 && slashes != 2 && !file_drive(tail) {
        prefix = 1;
    }
    output[..prefix].fill(b'\\');
    let mut used = prefix;
    let mut at = 0;
    while at < path.len() {
        let digit = |byte: u8| char::from(byte).to_digit(16).map(|value| value as u8);
        let escape = path.get(at..at + 3).and_then(|code| {
            (code[0] == b'%')
                .then(|| Some(digit(code[1])? * 16 + digit(code[2])?))
                .flatten()
        });
        let unit = match escape {
            Some(0) => return Err(INVALID_ARGUMENT),
            Some(value) => {
                at += 2;
                value
            }
            None if path[at] == b'/' => b'\\',
            None if at == 1 && path[at] == b'|' && file_drive(path) => b':',
            None => path[at],
        };
        output[used] = unit;
        used += 1;
        at += 1;
    }
    Ok(used)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathCreateFromUrlA(
    text: *const u8,
    output: *mut u8,
    count: *mut u32,
    _flags: u32,
) -> i32 {
    if output.is_null() || count.is_null() || unsafe { count.read() } == 0 {
        return INVALID_ARGUMENT;
    }
    let Some(text) = (unsafe { bytes(text, MAX_URL) }) else {
        return INVALID_ARGUMENT;
    };
    let mut buffer = [0; MAX_URL];
    let length = match file_path(text, &mut buffer) {
        Ok(length) => length,
        Err(status) => return status,
    };
    if unsafe { count.read() } <= length as u32 {
        unsafe { count.write(length as u32 + 1) };
        return POINTER;
    }
    unsafe {
        ptr::copy_nonoverlapping(buffer.as_ptr(), output, length + 1);
        count.write(length as u32);
    }
    0
}
