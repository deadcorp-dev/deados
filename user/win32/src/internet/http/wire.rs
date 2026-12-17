//! Direct, close-delimited or Content-Length HTTP. Do not follow redirects
//! or retry secure traffic on another transport.
use super::{Buffer, Handle, Options, Result, String, Vec, ptr};
use crate::winsock as ws;
use deados_bindings::ws2_32::{SockAddrIn, WsaData};

pub(super) struct Response {
    headers: String,
    bytes: Vec<u8>,
    cursor: usize,
}
impl Response {
    pub(super) fn remaining(&self) -> usize {
        self.bytes.len() - self.cursor
    }
    pub(super) unsafe fn read(&mut self, out: Buffer, n: u32) -> Result<u32> {
        let n = self.remaining().min(n as usize);
        if n != 0 {
            if out.is_null() {
                return Err(87);
            }
            unsafe { ptr::copy_nonoverlapping(self.bytes.as_ptr().add(self.cursor), out.cast(), n) }
            self.cursor += n;
        }
        Ok(n as u32)
    }
    pub(super) fn header(&self, level: u32) -> Result<&str> {
        let mut lines = self.headers.split("\r\n");
        let mut status = lines.next().ok_or(12152u32)?.splitn(3, ' ');
        let name = match level {
            1 => "Content-Type",
            5 => "Content-Length",
            19 => return status.nth(1).ok_or(12152),
            20 => return status.nth(2).ok_or(12150),
            22 => return Ok(&self.headers),
            _ => return Err(50),
        };
        lines
            .filter_map(|v| v.split_once(':'))
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim())
            .ok_or(12150)
    }
}
struct Network(usize);
impl Drop for Network {
    fn drop(&mut self) {
        unsafe {
            if self.0 != usize::MAX {
                ws::closesocket(self.0);
            }
            ws::WSACleanup();
        }
    }
}
fn error() -> u32 {
    if unsafe { ws::WSAGetLastError() } == 10060 {
        12002
    } else {
        12030
    }
}
pub(super) fn request(
    h: Handle,
    host: &str,
    port: u16,
    head: &[u8],
    options: Options,
) -> Result<Response> {
    let mut data = core::mem::MaybeUninit::<WsaData>::uninit();
    if unsafe { ws::WSAStartup(0x202, data.as_mut_ptr()) } != 0 {
        return Err(12029);
    }
    let mut net = Network(usize::MAX);
    let mut name = [0u8; 256];
    name[..host.len()].copy_from_slice(host.as_bytes());
    let entry = unsafe { ws::gethostbyname(name.as_ptr()) };
    if entry.is_null() {
        return Err(12007);
    }
    let ip = unsafe { (*(*entry).addresses).cast::<u32>().read_unaligned() };
    let addr = SockAddrIn {
        family: 2,
        port: port.to_be(),
        ip,
        zero: [0; 8],
    };
    let id = unsafe { ws::socket(2, 1, 6) };
    net.0 = id;
    if id == usize::MAX {
        return Err(12029);
    }
    for (option, n) in [(0x1005, options.send), (0x1006, options.receive)] {
        if unsafe { ws::setsockopt(id, 65535, option, ptr::from_ref(&n).cast(), 4) } != 0 {
            return Err(12029);
        }
    }
    if unsafe { ws::connect(id, &addr, size_of::<SockAddrIn>() as i32) } != 0 {
        return Err(12029);
    }
    options.notify(h, 30, None)?;
    let mut sent = 0;
    while sent < head.len() {
        let part = &head[sent..];
        let n = unsafe { ws::send(id, part.as_ptr(), part.len() as i32, 0) };
        if n <= 0 {
            return Err(error());
        }
        sent += n as usize;
    }
    options.notify(h, 31, Some(sent as u32))?;
    options.notify(h, 40, None)?;
    let mut buf = [0; 4096];
    let mut bytes = Vec::new();
    let mut headers = None;
    let mut end = None;
    loop {
        let n = unsafe { ws::recv(id, buf.as_mut_ptr(), buf.len() as i32, 0) };
        if n < 0 {
            return Err(error());
        }
        if n == 0 {
            break;
        }
        let n = n as usize;
        if bytes.len() + n > 4 * 1024 * 1024 {
            return Err(8);
        }
        bytes.try_reserve(n).map_err(|_| 8u32)?;
        let at = bytes.len().saturating_sub(3);
        bytes.extend_from_slice(&buf[..n]);
        if headers.is_none() {
            if let Some(i) = bytes[at..].windows(4).position(|w| w == b"\r\n\r\n") {
                let offset = at + i + 4;
                let s = core::str::from_utf8(&bytes[..offset]).map_err(|_| 12152u32)?;
                let mut lines = s.split("\r\n");
                let status = lines.next().ok_or(12152u32)?;
                let mut fields = status.splitn(3, ' ');
                if offset > 65536
                    || !matches!(fields.next(), Some("HTTP/1.0" | "HTTP/1.1"))
                    || !fields.next().is_some_and(|c| {
                        c.len() == 3 && c.parse::<u16>().is_ok_and(|v| (200..600).contains(&v))
                    })
                {
                    return Err(12152);
                }
                for line in lines.take_while(|line| !line.is_empty()) {
                    let (k, v) = line.split_once(':').ok_or(12152u32)?;
                    if k.is_empty() || k.bytes().any(|b| b <= 32 || b >= 127) {
                        return Err(12152);
                    }
                    if k.eq_ignore_ascii_case("transfer-encoding") {
                        return Err(50);
                    }
                    if k.eq_ignore_ascii_case("content-length") {
                        let n = v.trim().parse::<usize>().map_err(|_| 12152u32)?;
                        if end.is_some() || n > 4 * 1024 * 1024 - offset {
                            return Err(12152);
                        }
                        end = Some(offset + n);
                    }
                }
                headers = Some((String::from(s), offset));
            } else if bytes.len() > 65536 {
                return Err(12152);
            }
        }
        if end.is_some_and(|n| bytes.len() >= n) {
            break;
        }
    }
    if end.is_some_and(|n| n != bytes.len()) {
        return Err(12152);
    }
    let (headers, cursor) = headers.ok_or(12152u32)?;
    options.notify(h, 41, Some(bytes.len() as u32))?;
    Ok(Response {
        headers,
        bytes,
        cursor,
    })
}
