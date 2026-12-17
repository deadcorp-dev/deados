//! URL_COMPONENTSA from wininet.h. Returned spans borrow the original URL.
use super::{Handle, SetLastError};
use core::{mem::offset_of, ptr, slice};

#[repr(C)]
pub struct Components {
    size: u32,
    scheme: *mut u8,
    scheme_len: u32,
    protocol: u32,
    host: *mut u8,
    host_len: u32,
    port: u16,
    user: *mut u8,
    user_len: u32,
    password: *mut u8,
    password_len: u32,
    path: *mut u8,
    path_len: u32,
    extra: *mut u8,
    extra_len: u32,
}
const _: () = {
    let wide = size_of::<Handle>() == 8;
    assert!(size_of::<Components>() == if wide { 104 } else { 60 });
    assert!(offset_of!(Components, port) == if wide { 36 } else { 24 });
    assert!(offset_of!(Components, extra) == if wide { 88 } else { 52 });
};

pub(super) unsafe fn text<'a>(p: *const u8, n: u32) -> Result<&'a [u8], u32> {
    if p.is_null() {
        return Err(87);
    }
    let mut count = n as usize;
    if count == 0 {
        while count < 16384 && unsafe { *p.add(count) } != 0 {
            count += 1;
        }
    }
    if count >= 16384 {
        return Err(87);
    }
    Ok(unsafe { slice::from_raw_parts(p, count) })
}

pub(super) struct Url<'a> {
    pub protocol: u32,
    pub port: u16,
    pub parts: [Option<&'a [u8]>; 6],
}
pub(super) fn parse(b: &[u8], extra: bool) -> Result<Url<'_>, u32> {
    let pos = b.iter().position(|&x| x == b':').ok_or(12006u32)?;
    let scheme = &b[..pos];
    let (protocol, mut port) = if scheme.eq_ignore_ascii_case(b"http") {
        (3, 80)
    } else if scheme.eq_ignore_ascii_case(b"https") {
        (4, 443)
    } else if scheme.eq_ignore_ascii_case(b"ftp") {
        (1, 21)
    } else {
        return Err(12006);
    };
    let rest = b[pos + 1..].strip_prefix(b"//").ok_or(12005u32)?;
    let at = rest
        .iter()
        .position(|x| b"/?#".contains(x))
        .unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(at);
    let mut parts = [None; 6];
    parts[0] = Some(scheme);
    let mut host = authority;
    if let Some(i) = authority.iter().rposition(|&x| x == b'@') {
        let login = &authority[..i];
        host = &authority[i + 1..];
        if let Some(j) = login.iter().position(|&x| x == b':') {
            parts[2] = Some(&login[..j]);
            parts[3] = Some(&login[j + 1..]);
        } else {
            parts[2] = Some(login)
        }
    }
    if host.starts_with(b"[") {
        return Err(50);
    }
    if let Some(i) = host.iter().position(|&x| x == b':') {
        let digits = &host[i + 1..];
        if !digits.iter().all(u8::is_ascii_digit) {
            return Err(12005);
        }
        port = core::str::from_utf8(digits)
            .ok()
            .and_then(|v| v.parse().ok())
            .ok_or(12005u32)?;
        host = &host[..i];
    }
    if host.is_empty() || host.iter().any(|&v| v <= 32) {
        return Err(12005);
    }
    parts[1] = Some(host);
    parts[4] = Some(tail);
    if extra && let Some(i) = tail.iter().position(|x| b"?#".contains(x)) {
        parts[4] = Some(&tail[..i]);
        parts[5] = Some(&tail[i..]);
    }
    Ok(Url {
        protocol,
        port,
        parts,
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetCrackUrlA(
    input: *const u8,
    n: u32,
    flags: u32,
    out: *mut Components,
) -> i32 {
    let f = || -> Result<(), u32> {
        if flags != 0 {
            return Err(50);
        }
        if out.is_null() || unsafe { (*out).size } as usize != size_of::<Components>() {
            return Err(87);
        }
        let c = unsafe { &mut *out };
        let url = parse(unsafe { text(input, n)? }, c.extra_len != 0)?;
        c.protocol = url.protocol;
        c.port = url.port;
        let fields = [
            (&mut c.scheme, &mut c.scheme_len),
            (&mut c.host, &mut c.host_len),
            (&mut c.user, &mut c.user_len),
            (&mut c.password, &mut c.password_len),
            (&mut c.path, &mut c.path_len),
            (&mut c.extra, &mut c.extra_len),
        ];
        for ((buf, len), part) in fields.into_iter().zip(url.parts) {
            if *len == 0 {
                continue;
            }
            let bytes = part.unwrap_or_default();
            if buf.is_null() {
                *buf = part.map_or(ptr::null_mut(), |p| p.as_ptr().cast_mut())
            } else if bytes.len() >= *len as usize {
                *len = bytes.len() as u32 + 1;
                return Err(122);
            } else {
                unsafe {
                    ptr::copy(bytes.as_ptr(), *buf, bytes.len());
                    buf.add(bytes.len()).write(0)
                }
            }
            *len = bytes.len() as u32;
        }
        Ok(())
    };
    match f() {
        Ok(()) => 1,
        Err(e) => {
            unsafe { SetLastError(e) };
            0
        }
    }
}
