//! Synchronous WinINet HTTP handles, distinct from kernel and WinHTTP handles.
use super::{Buffer, Count, Handle, SetLastError, Text, url};
use alloc::{format, string::String, vec::Vec};
use core::{mem::offset_of, ptr};
use deados_bindings::SrwLock;
mod wire;

type Result<T> = core::result::Result<T, u32>;
type Callback = unsafe extern "system" fn(Handle, usize, u32, Buffer, u32);
const BAD: u32 = 6;
const WRONG: u32 = 12018;
const STATE: u32 = 12019;
const LIMIT: usize = 128;

#[derive(Clone, Copy, Default)]
struct Options {
    callback: usize,
    context: usize,
    send: u32,
    receive: u32,
}
struct Object {
    key: Handle,
    parent: Handle,
    options: Options,
    kind: Kind,
}
enum Kind {
    Session(String),
    Connection {
        agent: String,
        host: String,
        port: u16,
    },
    Request {
        head: String,
        host: String,
        port: u16,
        path: String,
        cookies: bool,
        pending: bool,
        response: Option<wire::Response>,
    },
}
struct Table {
    next: usize,
    objects: Vec<Object>,
    cookies: Vec<Cookie>,
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut TABLE: Table = Table {
    next: 0x51000000,
    objects: Vec::new(),
    cookies: Vec::new(),
};
fn locked<T>(f: impl FnOnce(&mut Table) -> T) -> T {
    // Never call a status callback or Winsock with the handle lock held.
    unsafe {
        crate::AcquireSRWLockExclusive(&raw mut LOCK);
        let result = f(&mut *(&raw mut TABLE));
        crate::ReleaseSRWLockExclusive(&raw mut LOCK);
        result
    }
}
impl Table {
    fn get(&mut self, key: Handle) -> Result<&mut Object> {
        self.objects.iter_mut().find(|o| o.key == key).ok_or(BAD)
    }
    fn insert(&mut self, parent: Handle, options: Options, kind: Kind) -> Result<Handle> {
        if self.objects.len() >= LIMIT {
            return Err(8);
        }
        self.objects.try_reserve(1).map_err(|_| 8u32)?;
        let key = self.next;
        self.next = self.next.checked_add(1).ok_or(8u32)?;
        self.objects.push(Object {
            key,
            parent,
            options,
            kind,
        });
        Ok(key)
    }
}
fn call<T>(bad: T, f: impl FnOnce() -> Result<T>) -> T {
    match f() {
        Ok(v) => v,
        Err(e) => {
            unsafe { SetLastError(e) };
            bad
        }
    }
}
unsafe fn string<'a>(p: *const u8, default: &'a str) -> Result<&'a str> {
    if p.is_null() {
        return Ok(default);
    }
    let b = unsafe { url::text(p, 0)? };
    if !b.iter().all(|c| matches!(c, 32..=126)) {
        return Err(87);
    }
    core::str::from_utf8(b).map_err(|_| 87)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetOpenA(
    agent: *const u8,
    access: u32,
    proxy: *const u8,
    bypass: *const u8,
    flags: u32,
) -> Handle {
    call(0, || {
        if !matches!(access, 0 | 1) || !proxy.is_null() || !bypass.is_null() || flags != 0 {
            return Err(50);
        }
        let agent = unsafe { string(agent, "")? };
        locked(|t| {
            t.insert(
                0,
                Options {
                    send: 30000,
                    receive: 30000,
                    ..Default::default()
                },
                Kind::Session(agent.into()),
            )
        })
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetConnectA(
    session: Handle,
    server: *const u8,
    port: u16,
    user: *const u8,
    password: *const u8,
    service: u32,
    flags: u32,
    context: usize,
) -> Handle {
    call(0, || {
        locked(|t| {
            let obj = t.get(session)?;
            let Kind::Session(agent) = &obj.kind else {
                return Err(WRONG);
            };
            if service != 3 || !user.is_null() || !password.is_null() || flags != 0 {
                return Err(50);
            }
            let host = unsafe { string(server, "")? };
            if host.is_empty()
                || host.len() > 253
                || !host
                    .bytes()
                    .all(|v| v.is_ascii_alphanumeric() || b".-".contains(&v))
            {
                return Err(87);
            }
            let kind = Kind::Connection {
                agent: agent.clone(),
                host: host.into(),
                port: if port == 0 { 80 } else { port },
            };
            let options = Options {
                context,
                ..obj.options
            };
            t.insert(session, options, kind)
        })
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HttpOpenRequestA(
    connection: Handle,
    verb: *const u8,
    object: *const u8,
    version: *const u8,
    referer: *const u8,
    accept: *const *const u8,
    flags: u32,
    context: usize,
) -> Handle {
    call(0, || {
        locked(|t| {
            let obj = t.get(connection)?;
            let Kind::Connection { agent, host, port } = &obj.kind else {
                return Err(WRONG);
            };
            // No TLS transport in this provider. Never send a secure request in clear.
            if flags
                & !(0x80000000 | 0x04000000 | 0x00200000 | 0x00080000 | 0x00040000 | 0x200 | 0x100)
                != 0
                || *port == 443
            {
                return Err(50);
            }
            let method = unsafe { string(verb, "GET")? };
            let path = unsafe { string(object, "/")? };
            let version = unsafe { string(version, "HTTP/1.0")? };
            if method != "GET" || !matches!(version, "HTTP/1.0" | "HTTP/1.1") {
                return Err(50);
            }
            if !path.starts_with('/') || path.contains([' ', '#']) {
                return Err(12005);
            }
            let mut head = format!("{method} {path} {version}\r\nHost: {host}");
            if *port != 80 {
                head.push_str(&format!(":{port}"))
            }
            head.push_str("\r\nConnection: close\r\n");
            if !agent.is_empty() {
                head.push_str(&format!("User-Agent: {agent}\r\n"))
            }
            if !referer.is_null() {
                head.push_str(&format!("Referer: {}\r\n", unsafe { string(referer, "")? }))
            }
            if flags & 0x100 != 0 {
                head.push_str("Pragma: no-cache\r\n")
            }
            if !accept.is_null() {
                let mut i = 0;
                loop {
                    if i >= 32 {
                        return Err(87);
                    }
                    let p = unsafe { *accept.add(i) };
                    if p.is_null() {
                        break;
                    }
                    head.push_str(if i == 0 { "Accept: " } else { ", " });
                    head.push_str(unsafe { string(p, "")? });
                    if head.len() > 32768 {
                        return Err(87);
                    }
                    i += 1;
                }
                if i != 0 {
                    head.push_str("\r\n")
                }
            }
            let kind = Kind::Request {
                host: host.clone(),
                port: *port,
                path: path.into(),
                head,
                cookies: flags & 0x80000 == 0,
                pending: false,
                response: None,
            };
            let options = Options {
                context,
                ..obj.options
            };
            t.insert(connection, options, kind)
        })
    })
}
pub(super) fn close(h: Handle) -> i32 {
    call(0, || {
        locked(|t| {
            t.get(h)?;
            // A handle can have at most two descendant levels.
            let mut removed = [0; LIMIT];
            removed[0] = h;
            let mut count = 1;
            for _ in 0..2 {
                for o in &t.objects {
                    if removed[..count].contains(&o.parent) && !removed[..count].contains(&o.key) {
                        removed[count] = o.key;
                        count += 1;
                    }
                }
            }
            t.objects.retain(|o| !removed[..count].contains(&o.key));
            Ok(1)
        })
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetSetStatusCallbackA(h: Handle, callback: usize) -> usize {
    call(usize::MAX, || {
        locked(|t| {
            let slot = &mut t.get(h)?.options.callback;
            if callback == usize::MAX {
                return Err(87);
            }
            Ok(core::mem::replace(slot, callback))
        })
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetSetOptionA(
    h: Handle,
    option: u32,
    value: Buffer,
    n: u32,
) -> i32 {
    call(0, || {
        locked(|t| {
            if h == 0 {
                return Err(50);
            }
            let opt = &mut t.get(h)?.options;
            if value.is_null() {
                return Err(87);
            }
            match (option, n as usize) {
                (5, 4) => opt.send = unsafe { value.cast::<u32>().read_unaligned() },
                (6, 4) => opt.receive = unsafe { value.cast::<u32>().read_unaligned() },
                (45, n) if n == size_of::<usize>() => {
                    opt.context = unsafe { value.cast::<usize>().read_unaligned() }
                }
                _ => return Err(50),
            }
            Ok(1)
        })
    })
}

struct Cookie {
    host: String,
    path: String,
    name: String,
    value: String,
}
unsafe fn wide(p: Text) -> Result<String> {
    let v = unsafe { crate::process::units(p, 4096) }.ok_or(87u32)?;
    if v.iter().any(|c| !(32..=126).contains(c)) {
        return Err(87);
    }
    Ok(v.iter().map(|&x| x as u8 as char).collect())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetSetCookieW(target: Text, name: Text, data: Text) -> i32 {
    call(0, || {
        if target.is_null() || data.is_null() {
            return Err(87);
        }
        let url = unsafe { wide(target)? };
        let parts = url::parse(url.as_bytes(), true)?;
        // Only explicit host-only, session cookies on plain HTTP are supported.
        if parts.protocol != 3 || parts.parts[2].is_some() {
            return Err(50);
        }
        let host = core::str::from_utf8(parts.parts[1].unwrap())
            .unwrap()
            .to_ascii_lowercase();
        let path = core::str::from_utf8(parts.parts[4].unwrap())
            .unwrap()
            .rsplit_once('/')
            .map_or("/", |(p, _)| if p.is_empty() { "/" } else { p });
        let data = unsafe { wide(data)? };
        let (key, value) = if name.is_null() {
            let (k, v) = data.split_once('=').ok_or(87u32)?;
            (String::from(k), v)
        } else {
            (unsafe { wide(name)? }, data.as_str())
        };
        if key.is_empty()
            || !key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
            || value.contains([';', ',', ' ', '"', '\\'])
        {
            return Err(50);
        }
        locked(|t| {
            let item = Cookie {
                host,
                path: path.into(),
                name: key,
                value: value.into(),
            };
            if let Some(c) = t
                .cookies
                .iter_mut()
                .find(|c| c.host == item.host && c.path == item.path && c.name == item.name)
            {
                *c = item
            } else {
                if t.cookies.len() >= 32 {
                    return Err(8);
                }
                t.cookies.try_reserve(1).map_err(|_| 8u32)?;
                t.cookies.push(item)
            }
            Ok(1)
        })
    })
}
impl Options {
    fn notify(&self, h: Handle, status: u32, mut amount: Option<u32>) -> Result<()> {
        if self.callback != 0 && self.context != 0 {
            let f: Callback = unsafe { core::mem::transmute(self.callback) };
            let (p, n) = match amount.as_mut() {
                Some(v) => (ptr::from_mut(v).cast(), 4),
                None => (ptr::null_mut(), 0),
            };
            unsafe { f(h, self.context, status, p, n) }
            locked(|t| t.get(h).map(|_| ()))?;
        }
        Ok(())
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HttpSendRequestA(
    h: Handle,
    headers: *const u8,
    n: u32,
    _data: Buffer,
    size: u32,
) -> i32 {
    call(0, || {
        let (host, port, head, options) = locked(|t| {
            let obj = t.get(h)?;
            let Kind::Request {
                host,
                port,
                head,
                cookies,
                path,
                pending,
                response,
            } = &mut obj.kind
            else {
                return Err(WRONG);
            };
            if *pending {
                return Err(STATE);
            }
            if size != 0 {
                return Err(50);
            }
            if n != 0 && headers.is_null() {
                return Err(87);
            }
            let mut text = head.clone();
            if !headers.is_null() && n != 0 {
                let b = unsafe { url::text(headers, if n == u32::MAX { 0 } else { n })? };
                let fields = core::str::from_utf8(b).map_err(|_| 87u32)?;
                for line in fields.split_terminator("\r\n") {
                    let (key, _) = line.split_once(':').ok_or(87u32)?;
                    if !line.bytes().all(|c| (32..127).contains(&c))
                        || ![
                            "accept",
                            "accept-language",
                            "cache-control",
                            "pragma",
                            "if-modified-since",
                        ]
                        .iter()
                        .any(|k| k.eq_ignore_ascii_case(key))
                    {
                        return Err(50);
                    }
                    text.push_str(line);
                    text.push_str("\r\n");
                }
            }
            *pending = true;
            *response = None;
            let (host, port, options, cookies, path) =
                (host.clone(), *port, obj.options, *cookies, path.clone());
            if cookies {
                let mut first = true;
                for c in &t.cookies {
                    if !c.host.eq_ignore_ascii_case(&host) {
                        continue;
                    }
                    let path = path.split('?').next().unwrap();
                    if c.path != "/"
                        && !path
                            .strip_prefix(&c.path)
                            .is_some_and(|s| s.is_empty() || s.starts_with('/'))
                    {
                        continue;
                    }
                    text.push_str(if first { "Cookie: " } else { "; " });
                    first = false;
                    text.push_str(&c.name);
                    text.push('=');
                    text.push_str(&c.value);
                }
                if !first {
                    text.push_str("\r\n")
                }
            }
            text.push_str("\r\n");
            Ok((host, port, text, options))
        })?;
        let result = wire::request(h, &host, port, head.as_bytes(), options);
        locked(|t| {
            let Kind::Request {
                pending, response, ..
            } = &mut t.get(h)?.kind
            else {
                return Err(WRONG);
            };
            *pending = false;
            *response = Some(result?);
            Ok(1)
        })
    })
}
fn response<T>(h: Handle, f: impl FnOnce(&mut wire::Response) -> Result<T>) -> Result<T> {
    locked(|t| {
        let Kind::Request { response, .. } = &mut t.get(h)?.kind else {
            return Err(WRONG);
        };
        f(response.as_mut().ok_or(STATE)?)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HttpQueryInfoA(
    h: Handle,
    level: u32,
    buf: Buffer,
    len: Count,
    index: Count,
) -> i32 {
    call(0, || {
        response(h, |r| unsafe {
            if len.is_null() {
                return Err(87);
            }
            if !index.is_null() && *index != 0 {
                return Err(12150);
            }
            let value = r.header(level & !0x20000000)?;
            let numeric = level & 0x20000000 != 0;
            let n = if numeric { 4 } else { value.len() + 1 };
            if buf.is_null() || (*len as usize) < n {
                *len = n as u32;
                return Err(122);
            }
            if numeric {
                let v = value.parse::<u32>().map_err(|_| 12152u32)?;
                buf.cast::<u32>().write_unaligned(v);
                *len = 4;
            } else {
                ptr::copy_nonoverlapping(value.as_ptr(), buf.cast(), value.len());
                buf.cast::<u8>().add(value.len()).write(0);
                *len = value.len() as u32;
            }
            if !index.is_null() {
                *index = 1
            }
            Ok(1)
        })
    })
}
#[repr(C)]
pub struct Buffers {
    size: u32,
    next: *mut Buffers,
    header: *const u8,
    headers: u32,
    header_total: u32,
    buffer: Buffer,
    length: u32,
    total: u32,
    low: u32,
    high: u32,
}
const _: () = {
    let wide = size_of::<Handle>() == 8;
    assert!(size_of::<Buffers>() == if wide { 56 } else { 40 });
    assert!(offset_of!(Buffers, buffer) == if wide { 32 } else { 20 });
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetReadFileExA(
    h: Handle,
    info: *mut Buffers,
    flags: u32,
    _context: usize,
) -> i32 {
    call(0, || {
        response(h, |r| {
            if info.is_null() || unsafe { (*info).size } as usize != size_of::<Buffers>() {
                return Err(87);
            }
            let b = unsafe { &mut *info };
            if flags != 0 || !b.next.is_null() || !b.header.is_null() {
                return Err(50);
            }
            b.length = unsafe { r.read(b.buffer, b.length)? };
            Ok(1)
        })
    })
}
pub(super) unsafe fn read(h: Handle, buf: Buffer, n: u32, read: Count) -> i32 {
    call(0, || {
        if read.is_null() {
            return Err(87);
        }
        unsafe { *read = 0 }
        response(h, |r| {
            unsafe { *read = r.read(buf, n)? };
            Ok(1)
        })
    })
}
pub(super) unsafe fn available(h: Handle, n: Count, flags: u32, ctx: usize) -> i32 {
    call(0, || {
        response(h, |r| {
            if n.is_null() || flags != 0 || ctx != 0 {
                return Err(87);
            }
            unsafe { *n = r.remaining() as u32 };
            Ok(1)
        })
    })
}
