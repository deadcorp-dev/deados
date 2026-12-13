//! One in-process MIDI cable. The two ports carry channel messages and
//! system-exclusive bytes. The device is a port, not a synthesizer.
use super::common::*;
use crate::{AcquireSRWLockExclusive, Handle, ReleaseSRWLockExclusive};
use core::{
    mem::{offset_of, size_of},
    ptr,
};
use deados_bindings::SrwLock;
const IN_QUEUE: u32 = 4;
const NOT_PREPARED: u32 = 64;
const STILL_PLAYING: u32 = 65;
const MIM_OPEN: u32 = 0x3c1;
const MIM_CLOSE: u32 = 0x3c2;
const MIM_DATA: u32 = 0x3c3;
const MIM_LONGDATA: u32 = 0x3c4;
const MOM_OPEN: u32 = 0x3c7;
const MOM_CLOSE: u32 = 0x3c8;
const MOM_DONE: u32 = 0x3c9;

#[repr(C, packed)]
pub struct MidiHeader {
    data: *mut u8,
    len: u32,
    recorded: u32,
    user: usize,
    flags: u32,
    next: usize,
    reserved: usize,
    offset: u32,
    private: [usize; 8],
}
const _: () = {
    assert!(offset_of!(MidiHeader, flags) == 2 * size_of::<usize>() + 8);
    assert!(
        size_of::<MidiHeader>()
            == if cfg!(target_pointer_width = "64") {
                112
            } else {
                64
            }
    );
};

struct Port {
    cb: Callback,
    prepared: Headers,
}
impl Port {
    const EMPTY: Self = Self {
        cb: Callback::EMPTY,
        prepared: Headers::EMPTY,
    };
    fn valid(&self, h: Handle) -> bool {
        h != 0 && self.cb.id == h
    }
}
struct Cable {
    ports: [Port; 2],
    queue: Headers,
    start: Option<u32>,
    running: u8,
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut CABLE: Cable = Cable {
    ports: [Port::EMPTY, Port::EMPTY],
    queue: Headers::EMPTY,
    start: None,
    running: 0,
};
const INPUT: usize = 0;
const OUTPUT: usize = 1;
fn locked<R>(f: impl FnOnce(&mut Cable) -> R) -> R {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let value = f(&mut *(&raw mut CABLE));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        value
    }
}
fn timestamp(start: u32) -> usize {
    unsafe { super::timeGetTime() }.wrapping_sub(start) as usize
}

unsafe fn caps(port: usize, id: usize, out: *mut u8, n: u32) -> u32 {
    if id != 0
        && !(port == OUTPUT && (id == usize::MAX || id == u32::MAX as usize))
        && !locked(|c| c.ports[port].valid(id))
    {
        return BAD_DEVICE;
    }
    if n == 0 {
        return 0;
    }
    if out.is_null() {
        return INVALID;
    }
    let mut bytes = [0u8; 84];
    bytes[4..8].copy_from_slice(&0x100u32.to_le_bytes());
    for (i, c) in b"DeadOS MIDI Loopback".iter().enumerate() {
        bytes[8 + i * 2] = *c
    }
    let size = if port == INPUT {
        76
    } else {
        bytes[72] = 1;
        84
    }; // MOD_MIDIPORT
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), out, size.min(n as usize)) }
    0
}

unsafe fn open(
    port: usize,
    out: *mut Handle,
    id: u32,
    target: usize,
    user: usize,
    flags: u32,
) -> u32 {
    if id != 0 && !(port == OUTPUT && id == u32::MAX) {
        return BAD_DEVICE;
    }
    if out.is_null() {
        return INVALID;
    }
    if flags & !0x70000 != 0 {
        return UNSUPPORTED;
    }
    let cb = match Callback::new(flags, target, user) {
        Ok(cb) => cb,
        Err(e) => return e,
    };
    if !locked(|c| {
        if c.ports[port].cb.id != 0 {
            return false;
        }
        c.ports[port].cb = cb;
        true
    }) {
        return ALLOCATED;
    }
    unsafe {
        out.write(cb.id);
        cb.notify(if port == INPUT { MIM_OPEN } else { MOM_OPEN }, 0, 0)
    }
    0
}
unsafe fn close(port: usize, h: Handle) -> u32 {
    let result = locked(|c| {
        if !c.ports[port].valid(h) {
            return Err(INVALID_HANDLE);
        }
        if port == INPUT {
            if c.queue.len != 0 {
                return Err(STILL_PLAYING);
            }
            c.start = None;
        } else {
            c.running = 0
        }
        let cb = c.ports[port].cb;
        c.ports[port] = Port::EMPTY;
        Ok(cb)
    });
    let cb = match result {
        Err(e) => return e,
        Ok(cb) => cb,
    };
    unsafe { cb.notify(if port == INPUT { MIM_CLOSE } else { MOM_CLOSE }, 0, 0) }
    0
}
unsafe fn prepare(port: usize, h: Handle, p: *mut MidiHeader, n: u32, add: bool) -> u32 {
    locked(|c| unsafe {
        let d = &mut c.ports[port];
        if !d.valid(h) {
            return INVALID_HANDLE;
        }
        if p.is_null() || n < size_of::<MidiHeader>() as u32 {
            return INVALID;
        }
        let a = p.addr();
        if add {
            if (*p).data.is_null() || (*p).len == 0 || (*p).len > 65535 {
                return INVALID;
            }
            if !d.prepared.contains(a) && !d.prepared.add(a) {
                return 7;
            }
            (*p).flags |= PREPARED;
        } else {
            if c.queue.contains(a) {
                return STILL_PLAYING;
            }
            d.prepared.remove(a);
            (*p).flags &= !PREPARED;
        }
        0
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiInGetNumDevs() -> u32 {
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiInGetDevCapsW(id: usize, out: *mut u8, n: u32) -> u32 {
    unsafe { caps(INPUT, id, out, n) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiInOpen(
    out: *mut Handle,
    id: u32,
    target: usize,
    user: usize,
    flags: u32,
) -> u32 {
    unsafe { open(INPUT, out, id, target, user, flags) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiInClose(h: Handle) -> u32 {
    unsafe { close(INPUT, h) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiInPrepareHeader(h: Handle, p: *mut MidiHeader, n: u32) -> u32 {
    unsafe { prepare(INPUT, h, p, n, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiInUnprepareHeader(h: Handle, p: *mut MidiHeader, n: u32) -> u32 {
    unsafe { prepare(INPUT, h, p, n, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiOutGetNumDevs() -> u32 {
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiOutGetDevCapsW(id: usize, out: *mut u8, n: u32) -> u32 {
    unsafe { caps(OUTPUT, id, out, n) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiOutOpen(
    out: *mut Handle,
    id: u32,
    target: usize,
    user: usize,
    flags: u32,
) -> u32 {
    unsafe { open(OUTPUT, out, id, target, user, flags) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiOutClose(h: Handle) -> u32 {
    unsafe { close(OUTPUT, h) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiOutPrepareHeader(h: Handle, p: *mut MidiHeader, n: u32) -> u32 {
    unsafe { prepare(OUTPUT, h, p, n, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiOutUnprepareHeader(h: Handle, p: *mut MidiHeader, n: u32) -> u32 {
    unsafe { prepare(OUTPUT, h, p, n, false) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiInStart(h: Handle) -> u32 {
    locked(|c| {
        if !c.ports[INPUT].valid(h) {
            return INVALID_HANDLE;
        }
        if c.start.is_none() {
            c.start = Some(unsafe { super::timeGetTime() })
        }
        0
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiInAddBuffer(h: Handle, p: *mut MidiHeader, n: u32) -> u32 {
    locked(|c| unsafe {
        if !c.ports[INPUT].valid(h) {
            return INVALID_HANDLE;
        }
        if p.is_null() || n < size_of::<MidiHeader>() as u32 {
            return INVALID;
        }
        if !c.ports[INPUT].prepared.contains(p.addr()) {
            return NOT_PREPARED;
        }
        if c.queue.contains(p.addr()) {
            return STILL_PLAYING;
        }
        if !c.queue.add(p.addr()) {
            return 7;
        }
        (*p).recorded = 0;
        (*p).flags = ((*p).flags & !DONE) | IN_QUEUE;
        0
    })
}
unsafe fn done(p: *mut MidiHeader) {
    unsafe { (*p).flags = ((*p).flags & !IN_QUEUE) | DONE }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiInReset(h: Handle) -> u32 {
    let Some((cb, mut queue)) = locked(|c| {
        if !c.ports[INPUT].valid(h) {
            return None;
        }
        c.start = None;
        let list = c.queue;
        while let Some(p) = c.queue.pop() {
            unsafe { done(p as *mut MidiHeader) }
        }
        Some((c.ports[INPUT].cb, list))
    }) else {
        return INVALID_HANDLE;
    };
    while let Some(p) = queue.pop() {
        unsafe { cb.notify(MIM_LONGDATA, p, 0) }
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiOutShortMsg(h: Handle, value: u32) -> u32 {
    let result = locked(|c| {
        if !c.ports[OUTPUT].valid(h) {
            return Err(INVALID_HANDLE);
        }
        let status = value as u8;
        let msg = if status < 128 {
            if c.running == 0 {
                return Err(INVALID);
            }
            (value << 8) | u32::from(c.running)
        } else {
            if status == 0xf0 || status == 0xf7 {
                return Err(INVALID);
            }
            if status < 0xf8 {
                c.running = if status < 0xf0 { status } else { 0 }
            }
            value
        };
        let mask = match msg as u8 {
            0xc0..=0xdf | 0xf1 | 0xf3 => 0xffff,
            0xf4..=0xff => 0xff,
            _ => 0xffffff,
        };
        Ok((c.start, c.ports[INPUT].cb, msg & mask))
    });
    match result {
        Err(e) => e,
        Ok((start, cb, msg)) => {
            if let Some(start) = start {
                unsafe { cb.notify(MIM_DATA, msg as usize, timestamp(start)) }
            }
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiOutLongMsg(h: Handle, p: *mut MidiHeader, n: u32) -> u32 {
    let r = locked(|c| unsafe {
        if !c.ports[OUTPUT].valid(h) {
            return Err(INVALID_HANDLE);
        }
        if p.is_null() || n < size_of::<MidiHeader>() as u32 {
            return Err(INVALID);
        }
        if !c.ports[OUTPUT].prepared.contains(p.addr()) {
            return Err(NOT_PREPARED);
        }
        if c.queue.contains(p.addr()) {
            return Err(STILL_PLAYING);
        }
        c.running = 0;
        let mut complete = Headers::EMPTY;
        let mut offset = 0;
        let count = (*p).len;
        if c.start.is_some() {
            while offset < count {
                let Some(address) = c.queue.pop() else { break };
                let dst = address as *mut MidiHeader;
                let len = (count - offset).min((*dst).len);
                ptr::copy((*p).data.add(offset as usize), (*dst).data, len as usize);
                (*dst).recorded = len;
                offset += len;
                done(dst);
                complete.add(address);
            }
        }
        // Synchronous port delivery. With no listener or no available input
        // buffer the receiver drops bytes, as on a physical MIDI cable.
        done(p);
        Ok((c.ports[INPUT].cb, c.ports[OUTPUT].cb, c.start, complete))
    });
    let (input, output, start, mut list) = match r {
        Ok(v) => v,
        Err(e) => return e,
    };
    let time = start.map_or(0, timestamp);
    while let Some(q) = list.pop() {
        unsafe { input.notify(MIM_LONGDATA, q, time) }
    }
    unsafe { output.notify(MOM_DONE, p.addr(), 0) }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn midiOutReset(h: Handle) -> u32 {
    let Some((cb, start)) = locked(|c| {
        if !c.ports[OUTPUT].valid(h) {
            return None;
        }
        c.running = 0;
        Some((c.ports[INPUT].cb, c.start))
    }) else {
        return INVALID_HANDLE;
    };
    if let Some(start) = start {
        let time = timestamp(start);
        for channel in 0..16 {
            // Sustain off followed by All Notes Off on each MIDI channel.
            unsafe {
                cb.notify(MIM_DATA, 0x40b0 | channel, time);
                cb.notify(MIM_DATA, 0x7bb0 | channel, time);
            }
        }
    }
    0
}
