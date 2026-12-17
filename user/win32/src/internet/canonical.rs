//! ANSI WinINet normalization for HTTP and HTTPS URLs.
use super::{SetLastError, url::text};
use alloc::vec::Vec;
const NO_ENCODE: u32 = 0x20000000;
const NO_META: u32 = 0x08000000;
const SPACES: u32 = 0x04000000;
const PERCENT: u32 = 0x1000;
fn canonical(input: &[u8], flags: u32) -> Result<Vec<u8>, u32> {
    if flags & !(NO_ENCODE | NO_META | SPACES | PERCENT | 0x80000000) != 0 {
        return Err(50);
    }
    let mut data = Vec::new();
    data.try_reserve(input.len() * 3 + 2).map_err(|_| 8u32)?;
    let (scheme, default) = if input
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case(b"http://"))
    {
        (7, b":80".as_slice())
    } else if input
        .get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case(b"https://"))
    {
        (8, b":443".as_slice())
    } else {
        return Err(50);
    };
    let end = input
        .iter()
        .position(|c| matches!(c, b'?' | b'#'))
        .unwrap_or(input.len());
    let host_end = input[scheme..end]
        .iter()
        .position(|c| matches!(c, b'/' | b'\\'))
        .map_or(end, |v| v + scheme);
    let authority = &input[scheme..host_end];
    if authority.is_empty() || authority.contains(&b'@') || !authority.is_ascii() {
        return Err(50);
    }
    let host = authority.strip_suffix(default).unwrap_or(authority);
    data.extend(
        input[..scheme + host.len()]
            .iter()
            .map(u8::to_ascii_lowercase),
    );
    let path_start = data.len();
    let mut parts = input[host_end..end]
        .split(|b| matches!(b, b'/' | b'\\'))
        .skip(1)
        .peekable();
    while let Some(part) = parts.next() {
        if flags & NO_META == 0 && (part == b"." || part == b"..") {
            if part == b".." {
                let pos = data[path_start..]
                    .iter()
                    .rposition(|b| *b == b'/')
                    .unwrap_or(0);
                data.truncate(path_start + pos);
            }
            if parts.peek().is_none() {
                data.push(b'/')
            }
            continue;
        }
        data.push(b'/');
        for &b in part {
            let escape = b == b' '
                || (flags & SPACES == 0
                    && (b < 32
                        || b >= 127
                        || b"\"<>[]^\x60{|}".contains(&b)
                        || b == b'%' && flags & PERCENT != 0));
            if escape && flags & NO_ENCODE == 0 {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                data.extend_from_slice(&[b'%', HEX[(b >> 4) as usize], HEX[(b & 15) as usize]]);
            } else {
                data.push(b)
            }
        }
    }
    if data.len() == path_start {
        data.push(b'/')
    }
    data.extend_from_slice(&input[end..]);
    Ok(data)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetCanonicalizeUrlA(
    url: *const u8,
    out: *mut u8,
    len: *mut u32,
    flags: u32,
) -> i32 {
    unsafe {
        if out.is_null() || len.is_null() {
            SetLastError(87);
            return 0;
        }
        let bytes = match text(url, 0).and_then(|v| canonical(v, flags)) {
            Ok(b) => b,
            Err(e) => {
                SetLastError(e);
                return 0;
            }
        };
        if *len <= bytes.len() as u32 {
            *len = bytes.len() as u32 + 1;
            SetLastError(122);
            return 0;
        }
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len());
        out.add(bytes.len()).write(0);
        *len = bytes.len() as u32;
        1
    }
}
