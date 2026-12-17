//! Foreground development session. One mutually authenticated host, one
//! request at a time. Never interpret host strings as a command line.
use super::*;
use deados_protection::digest::{Digest, SHA256};
mod diagnostics;
mod files;
mod gen6;
pub(super) use gen6::gen6_worker;
mod handshake;
mod jobs;
pub(super) use handshake::check as handshake_check;
mod wlan;
pub(super) use files::pair;
pub(super) use wlan::worker;

type Result<T> = core::result::Result<T, u32>;
const INVALID: u32 = 87;
const PROTOCOL: u32 = 20120;
const IO: u32 = 20121;
const MAX: usize = 4093;
const LIMIT: usize = 32 * 1024 * 1024;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn VirtualAlloc(address: usize, size: usize, kind: u32, protection: u32) -> *mut u8;
    fn VirtualFree(address: *mut u8, size: usize, kind: u32) -> i32;
}

struct Buffer(*mut u8);
impl Drop for Buffer {
    fn drop(&mut self) {
        unsafe {
            VirtualFree(self.0, 0, 0x8000);
        }
    }
}

impl Buffer {
    fn new(size: usize) -> Result<Self> {
        if size > LIMIT {
            return Err(223);
        }
        let p = unsafe { VirtualAlloc(0, size.max(1), 0x3000, 4) };
        if p.is_null() {
            return Err(unsafe { GetLastError() });
        }
        Ok(Self(p))
    }
}

struct Link {
    tls: Client<Socket>,
    record: [u8; 4097],
    at: usize,
    end: usize,
}

impl Link {
    fn send(&mut self, kind: u8, payload: &[u8]) -> Result<()> {
        if payload.len() > MAX {
            return Err(INVALID);
        }
        let mut frame = [0; 4096];
        frame[..2].copy_from_slice(&((1 + payload.len()) as u16).to_be_bytes());
        frame[2] = kind;
        frame[3..3 + payload.len()].copy_from_slice(payload);
        self.tls.send(&frame[..3 + payload.len()]).map_err(|_| IO)
    }

    fn exact(&mut self, mut target: &mut [u8]) -> Result<()> {
        while !target.is_empty() {
            if self.at == self.end {
                self.end = self.tls.receive(&mut self.record).map_err(|_| IO)?;
                if self.end == 0 {
                    return Err(PROTOCOL);
                }
                self.at = 0;
            }
            let n = target.len().min(self.end - self.at);
            target[..n].copy_from_slice(&self.record[self.at..self.at + n]);
            // The WPA2 operation can carry a PMK. Clear consumed
            // plaintext before retaining this record for another request.
            deados_protection::clear(&mut self.record[self.at..self.at + n]);
            self.at += n;
            target = &mut target[n..];
        }
        Ok(())
    }

    fn receive<'a>(&mut self, buf: &'a mut [u8; 4094]) -> Result<(u8, &'a [u8])> {
        let mut len = [0; 2];
        self.exact(&mut len)?;
        let frame = buf
            .get_mut(..u16::from_be_bytes(len) as usize)
            .ok_or(PROTOCOL)?;
        self.exact(frame)?;
        frame
            .split_first()
            .map(|(op, data)| (*op, data))
            .ok_or(PROTOCOL)
    }
}

pub(super) fn serve(tls: Client<Socket>, screen: bool) -> Result<()> {
    let mut link = Link {
        tls,
        record: [0; 4097],
        at: 0,
        end: 0,
    };
    files::prepare()?;
    diagnostics::log_available()?;
    let mut notice = *b"Drive D: paired. Windows host can build and test trusted code in DLAB.";
    notice[6] = files::drive();
    show(&notice);
    if screen {
        show(b"Desktop snapshots and GPU diagnostics enabled for this session.");
    }
    trace(c"deadctl ready");
    link.send(b'V', if screen { b"DL1 screen" } else { b"DL1" })?;
    loop {
        let mut buf = [0; 4094];
        let (op, arg) = link.receive(&mut buf)?;
        let result = match op {
            b'Q' if arg.is_empty() => {
                link.send(b'K', b"")?;
                link.tls.close().map_err(|_| IO)?;
                trace(c"deadctl stopped");
                return Ok(());
            }
            b'V' if arg.is_empty() => link.send(b'K', b"DeadOS amd64 DL1"),
            b'P' => files::put(&mut link, arg),
            b'G' | b'H' => files::get(&mut link, arg, op == b'H'),
            b'X' => files::remove(&mut link, arg),
            b'J' if arg == b"gpu-compare" && !screen => Err(5),
            b'J' => jobs::run(&mut link, arg),
            b'N' if arg.is_empty() => wlan::dhcp().and_then(|state| link.send(b'K', &state)),
            b'I' | b'U' if arg.is_empty() => {
                wlan::link_state(op == b'U').and_then(|state| link.send(b'K', &state))
            }
            b'W' | b'A' => {
                let result = wlan::handshake(arg, op == b'A');
                deados_protection::clear(&mut buf);
                result.and_then(|flags| link.send(b'K', &flags.to_le_bytes()))
            }
            b'L' => diagnostics::log(&mut link, arg),
            b'B' if screen => diagnostics::display_copy(&mut link, arg),
            b'B' => Err(5),
            b'R' if screen => diagnostics::render_scene(&mut link, arg),
            b'R' => Err(5),
            b'T' if screen => diagnostics::render_tile(&mut link, arg),
            b'T' => Err(5),
            b'S' if screen && arg.is_empty() => diagnostics::screen(&mut link),
            b'S' => Err(5),
            _ => Err(INVALID),
        };
        if let Err(code) = result {
            if matches!(code, PROTOCOL | IO) {
                return Err(code);
            }
            link.send(b'E', &code.to_le_bytes())?;
        }
    }
}
