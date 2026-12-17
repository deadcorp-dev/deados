//! Single WinMM render stream using the kernel's HDA queue. Caller-owned
//! WAVEHDRs remain queued until all submitted frames have left that queue.
use super::common::*;
use crate::{AcquireSRWLockExclusive, Handle, ReleaseSRWLockExclusive, audio};
use audio::resample::Converter;
use core::{
    ffi::c_void,
    mem::{offset_of, size_of},
    ptr,
};
use deados_abi as abi;
use deados_bindings::{SrwLock, audio::WaveFormat};

const IN_QUEUE: u32 = 16;
const PLAYING: u32 = 33;
const BAD_FORMAT: u32 = 32;
const NOT_PREPARED: u32 = 34;
const OPEN: u32 = 0x3bb;
const CLOSE: u32 = 0x3bc;
const COMPLETE: u32 = 0x3bd;
#[repr(C, packed)]
pub struct WaveHeader {
    data: *mut u8,
    len: u32,
    recorded: u32,
    user: usize,
    flags: u32,
    loops: u32,
    next: usize,
    reserved: usize,
}
const _: () = {
    assert!(
        size_of::<WaveHeader>()
            == if cfg!(target_pointer_width = "64") {
                48
            } else {
                32
            }
    );
    assert!(offset_of!(WaveHeader, flags) == 2 * size_of::<usize>() + 8);
};
struct Wave {
    cb: Callback,
    prepared: Headers,
    queue: Headers,
    paused: bool,
    started: bool,
    failed: bool,
    worker: bool,
    converted: Option<Converter>,
    offset: u32,
    submitted: u64,
    ends: [u64; LIMIT],
    sent: usize,
}
impl Wave {
    const EMPTY: Self = Self {
        cb: Callback::EMPTY,
        prepared: Headers::EMPTY,
        queue: Headers::EMPTY,
        paused: false,
        started: false,
        failed: false,
        worker: false,
        converted: None,
        offset: 0,
        submitted: 0,
        ends: [0; LIMIT],
        sent: 0,
    };
    fn valid(&self, h: Handle) -> bool {
        h != 0 && self.cb.id == h
    }
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut STREAM: Wave = Wave::EMPTY;
fn locked<R>(f: impl FnOnce(&mut Wave) -> R) -> R {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let value = f(&mut *(&raw mut STREAM));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        value
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn waveInGetNumDevs() -> u32 {
    // The HDA driver currently exposes a render endpoint only.
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn waveOutGetNumDevs() -> u32 {
    u32::from(audio::command(abi::AUDIO_PRESENT).is_ok())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveOutOpen(
    out: *mut Handle,
    device: u32,
    format: *const WaveFormat,
    target: usize,
    user: usize,
    flags: u32,
) -> u32 {
    if device != 0 && device != u32::MAX {
        return BAD_DEVICE;
    }
    if format.is_null() || out.is_null() && flags & 1 == 0 {
        return INVALID;
    }
    if flags & !0x70009 != 0 {
        return UNSUPPORTED;
    }
    if waveOutGetNumDevs() == 0 {
        return 6;
    }
    let rate = unsafe { (*format).rate };
    if !matches!(rate, 44100 | 48000)
        || !unsafe { audio::accepts(format, rate) }
        || flags & 8 != 0 && rate != 48000
    {
        return BAD_FORMAT;
    }
    if flags & 1 != 0 {
        return 0;
    }
    let cb = match Callback::new(flags, target, user) {
        Ok(cb) => cb,
        Err(e) => return e,
    };
    let status = locked(|s| {
        if s.cb.id != 0 || audio::command(abi::AUDIO_OPEN).is_err() {
            return ALLOCATED;
        }
        *s = Wave {
            cb,
            converted: (rate == 44100).then(Converter::default),
            ..Wave::EMPTY
        };
        0
    });
    if status == 0 {
        unsafe {
            out.write(cb.id);
            cb.notify(OPEN, 0, 0)
        }
    }
    status
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveOutClose(h: Handle) -> u32 {
    let result = locked(|s| {
        if !s.valid(h) {
            return Err(INVALID_HANDLE);
        }
        if s.queue.len != 0 {
            return Err(PLAYING);
        }
        let closed = audio::command(abi::AUDIO_CLOSE).is_ok();
        let cb = s.cb;
        *s = Wave::EMPTY;
        if closed { Ok(cb) } else { Err(1) }
    });
    match result {
        Ok(cb) => {
            unsafe { cb.notify(CLOSE, 0, 0) };
            0
        }
        Err(e) => e,
    }
}

unsafe fn header(h: Handle, p: *mut WaveHeader, n: u32, op: u32) -> u32 {
    locked(|s| unsafe {
        if !s.valid(h) {
            return INVALID_HANDLE;
        }
        if p.is_null() || n < size_of::<WaveHeader>() as u32 {
            return INVALID;
        }
        let addr = p.addr();
        let known = s.prepared.contains(addr);
        if s.queue.contains(addr) {
            return if op == 0 { 0 } else { PLAYING };
        }
        if op == 1 {
            if known {
                s.prepared.remove(addr);
                (*p).flags &= !PREPARED
            }
            return 0;
        }
        if (*p).data.is_null() || (*p).len % 4 != 0 {
            return INVALID;
        }
        if op == 0 {
            if !known && !s.prepared.add(addr) {
                return 7;
            }
            (*p).flags |= PREPARED;
            return 0;
        }
        if !known {
            return NOT_PREPARED;
        }
        if (*p).flags & 12 != 0 {
            return UNSUPPORTED;
        }
        if s.failed {
            return 1;
        }
        if !s.worker {
            let thread = crate::CreateThread(
                ptr::null(),
                0,
                Some(worker),
                h as *mut _,
                0,
                ptr::null_mut(),
            );
            if thread == 0 {
                return 7;
            }
            crate::CloseHandle(thread);
            s.worker = true;
        }
        if !s.queue.add(addr) {
            return 7;
        }
        (*p).flags = ((*p).flags & !DONE) | IN_QUEUE;
        0
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveOutPrepareHeader(h: Handle, p: *mut WaveHeader, n: u32) -> u32 {
    unsafe { header(h, p, n, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveOutUnprepareHeader(h: Handle, p: *mut WaveHeader, n: u32) -> u32 {
    unsafe { header(h, p, n, 1) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveOutWrite(h: Handle, p: *mut WaveHeader, n: u32) -> u32 {
    unsafe { header(h, p, n, 2) }
}

fn pause(h: Handle, paused: bool) -> u32 {
    locked(|s| {
        if !s.valid(h) {
            return INVALID_HANDLE;
        }
        if s.failed {
            return 1;
        }
        if paused && s.started {
            if audio::command(abi::AUDIO_STOP).is_err() {
                return 1;
            }
            s.started = false;
        } else if !paused && s.paused && s.queue.len != 0 {
            if audio::command(abi::AUDIO_START).is_err() {
                return 1;
            }
            s.started = true;
        }
        s.paused = paused;
        0
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn waveOutPause(h: Handle) -> u32 {
    pause(h, true)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn waveOutRestart(h: Handle) -> u32 {
    pause(h, false)
}

unsafe fn finish(address: usize) {
    let p = address as *mut WaveHeader;
    unsafe { (*p).flags = ((*p).flags & !IN_QUEUE) | DONE }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveOutReset(h: Handle) -> u32 {
    let result = locked(|s| {
        if !s.valid(h) {
            return Err(INVALID_HANDLE);
        }
        if s.started && audio::command(abi::AUDIO_STOP).is_err() {
            return Err(1);
        }
        s.started = false;
        if audio::command(abi::AUDIO_RESET).is_err() {
            return Err(1);
        }
        let queue = s.queue;
        while let Some(p) = s.queue.pop() {
            unsafe { finish(p) }
        }
        s.sent = 0;
        s.offset = 0;
        s.submitted = 0;
        s.paused = false;
        if let Some(c) = &mut s.converted {
            *c = Converter::default()
        }
        Ok((s.cb, queue))
    });
    match result {
        Ok((cb, mut queue)) => {
            while let Some(p) = queue.pop() {
                unsafe { cb.notify(COMPLETE, p, 0) }
            }
            0
        }
        Err(e) => e,
    }
}

impl Wave {
    unsafe fn pump(&mut self) -> Result<Option<usize>, i32> {
        let padding = audio::command(abi::AUDIO_PADDING)?;
        if self.sent != 0 && self.ends[0] <= self.submitted.saturating_sub(u64::from(padding)) {
            self.ends.copy_within(1..self.sent, 0);
            self.sent -= 1;
            return Ok(self.queue.pop());
        }
        if self.sent == self.queue.len || padding >= 4800 {
            return Ok(None);
        }
        let header = self.queue.list[self.sent] as *mut WaveHeader;
        let frames = unsafe { (*header).len } / 4;
        let count = (frames - self.offset).min(960);
        if count != 0 {
            let data = unsafe { (*header).data.add(self.offset as usize * 4) };
            let written = if let Some(mut c) = self.converted {
                let mut src = [[0i16; 2]; 960];
                let mut dst = [[0i16; 2]; 1045];
                unsafe {
                    ptr::copy_nonoverlapping(data, src.as_mut_ptr().cast(), count as usize * 4)
                };
                let n = c.convert(&src[..count as usize], &mut dst, false) as u32;
                audio::transport(abi::AUDIO_WRITE, dst.as_mut_ptr().cast(), n)?;
                self.converted = Some(c);
                n
            } else {
                audio::transport(abi::AUDIO_WRITE, data, count)?;
                count
            };
            self.submitted += u64::from(written);
            self.offset += count;
            if !self.started {
                audio::command(abi::AUDIO_START)?;
                self.started = true
            }
        }
        if self.offset == frames {
            self.ends[self.sent] = self.submitted;
            self.sent += 1;
            self.offset = 0;
        }
        Ok(None)
    }
}
unsafe extern "system" fn worker(arg: *mut c_void) -> u32 {
    loop {
        let action = locked(|s| {
            if !s.valid(arg.addr()) {
                return None;
            }
            if s.queue.len == 0 {
                s.worker = false;
                return None;
            }
            if s.paused {
                return Some((s.cb, None));
            }
            let p = if s.failed {
                s.queue.pop()
            } else {
                match unsafe { s.pump() } {
                    Ok(p) => p,
                    Err(_) => {
                        s.failed = true;
                        s.queue.pop()
                    }
                }
            };
            if let Some(p) = p {
                unsafe { finish(p) }
            }
            Some((s.cb, p))
        });
        match action {
            None => return 0,
            Some((cb, Some(p))) => unsafe { cb.notify(COMPLETE, p, 0) },
            _ => unsafe { crate::Sleep(2) },
        }
    }
}

// The only wave endpoint is the existing stereo render stream.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveInGetDevCapsW(_: usize, _: *mut c_void, _: u32) -> u32 {
    BAD_DEVICE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveInOpen(
    _: *mut Handle,
    id: u32,
    _: *const WaveFormat,
    _: usize,
    _: usize,
    _: u32,
) -> u32 {
    if id == u32::MAX { 6 } else { BAD_DEVICE }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveInClose(_: Handle) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveInPrepareHeader(_: Handle, _: *mut WaveHeader, _: u32) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveInUnprepareHeader(_: Handle, _: *mut WaveHeader, _: u32) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveInAddBuffer(_: Handle, _: *mut WaveHeader, _: u32) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveInReset(_: Handle) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveInStart(_: Handle) -> u32 {
    INVALID_HANDLE
}
#[repr(C)]
struct WaveCaps {
    manufacturer: u16,
    product: u16,
    version: u32,
    name: [u16; 32],
    formats: u32,
    channels: u16,
    reserved: u16,
    support: u32,
}
const _: () = {
    assert!(size_of::<WaveCaps>() == 84);
    assert!(offset_of!(WaveCaps, formats) == 72);
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveOutGetDevCapsW(id: usize, out: *mut u8, cap: u32) -> u32 {
    if id != 0 && id != u32::MAX as usize && id != usize::MAX && !locked(|w| w.valid(id)) {
        return BAD_DEVICE;
    }
    if waveOutGetNumDevs() == 0 {
        return BAD_DEVICE;
    }
    if cap == 0 {
        return 0;
    }
    if out.is_null() {
        return INVALID;
    }
    let mut info = WaveCaps {
        manufacturer: 0,
        product: 0,
        version: 0x100,
        name: [0; 32],
        formats: 0x800 | 0x8000,
        channels: 2,
        reserved: 0,
        support: 0,
    };
    for (slot, ch) in info.name.iter_mut().zip("DeadOS HD Audio".encode_utf16()) {
        *slot = ch
    }
    unsafe {
        ptr::copy_nonoverlapping(
            (&raw const info).cast(),
            out,
            (cap as usize).min(size_of::<WaveCaps>()),
        )
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveOutGetErrorTextW(code: u32, out: *mut u16, cap: u32) -> u32 {
    if out.is_null() || cap == 0 {
        return INVALID;
    }
    let text = match code {
        0 => "No error",
        BAD_DEVICE => "Invalid device ID",
        ALLOCATED => "Device is in use",
        INVALID_HANDLE => "Invalid wave handle",
        6 => "No audio driver",
        UNSUPPORTED => "Unsupported operation",
        INVALID => "Invalid parameter",
        BAD_FORMAT => "Unsupported wave format",
        PLAYING => "Audio buffers are queued",
        NOT_PREPARED => "Unprepared wave header",
        _ => return 9,
    };
    let mut n = 0;
    for b in text.bytes().take(cap as usize - 1) {
        unsafe { out.add(n).write(b as u16) };
        n += 1;
    }
    unsafe { out.add(n).write(0) }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveOutGetID(handle: Handle, id: *mut u32) -> u32 {
    if !locked(|w| w.valid(handle)) {
        return INVALID_HANDLE;
    }
    if id.is_null() {
        return INVALID;
    }
    unsafe { id.write(0) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveOutSetVolume(handle: Handle, _: u32) -> u32 {
    if locked(|w| w.valid(handle)) {
        UNSUPPORTED
    } else {
        INVALID_HANDLE
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveOutGetDevCapsA(id: usize, out: *mut u8, cap: u32) -> u32 {
    let mut buffer = [0u8; 84];
    let status = unsafe { waveOutGetDevCapsW(id, buffer.as_mut_ptr(), 84) };
    if status != 0 || cap == 0 {
        return status;
    }
    if out.is_null() {
        return INVALID;
    }
    // WAVEOUTCAPSA has a 32-byte name rather than 32 WCHARs.
    let mut narrow = [0u8; 52];
    narrow[..8].copy_from_slice(&buffer[..8]);
    for (dst, src) in narrow[8..40].iter_mut().zip(buffer[8..72].chunks_exact(2)) {
        *dst = char::from_u32(u16::from_le_bytes([src[0], src[1]]) as u32)
            .map_or(b'?', crate::nls::codepage::encode_scalar);
    }
    narrow[40..].copy_from_slice(&buffer[72..]);
    unsafe { ptr::copy_nonoverlapping(narrow.as_ptr(), out, (cap as usize).min(narrow.len())) }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveInGetDevCapsA(id: usize, out: *mut c_void, cap: u32) -> u32 {
    unsafe { waveInGetDevCapsW(id, out, cap) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveInMessage(
    _input: Handle,
    _message: u32,
    _a: usize,
    _b: usize,
) -> u32 {
    BAD_DEVICE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn waveOutMessage(
    id: Handle,
    _message: u32,
    _a: usize,
    _b: usize,
) -> u32 {
    if waveOutGetNumDevs() == 0
        || (id != 0 && id != u32::MAX as usize && id != usize::MAX && !locked(|w| w.valid(id)))
    {
        BAD_DEVICE
    } else {
        UNSUPPORTED
    }
}
