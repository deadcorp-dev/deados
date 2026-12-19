//! DirectSound software playback over the existing stereo HDA stream.
//! Lock returns stable ring addresses. The render worker never samples
//! client memory while a write reservation is outstanding.
use crate::{audio, guid, *};
use alloc::alloc::{Layout, alloc, dealloc};
use core::{
    cell::UnsafeCell,
    ptr,
    sync::atomic::{AtomicU32, Ordering},
};
use deados_bindings::{SrwLock, audio::WaveFormat};
const INVALID: i32 = 0x80070057u32 as i32;
const MEMORY: i32 = 0x8007000eu32 as i32;
const UNSUPPORTED: i32 = 0x80004001u32 as i32;
const NO_DRIVER: i32 = 0x88780078u32 as i32;
const FORMAT: i32 = 0x88780064u32 as i32;
const CALL: i32 = 0x88780032u32 as i32;
const CONTROL: i32 = 0x8878001eu32 as i32;
const OUTER: i32 = 0x80040110u32 as i32;
const UNKNOWN: [u8; 16] = guid(0x00000000_0000_0000_c000_000000000046);
const DS: [u8; 16] = guid(0x279afa83_4981_11ce_a521_0020af0be560);
const DS8: [u8; 16] = guid(0xc50a7e93_f395_4834_9ef6_7fa99de50966);
const BUFFER: [u8; 16] = guid(0x279afa85_4981_11ce_a521_0020af0be560);
const BUFFER8: [u8; 16] = guid(0x6825a449_7524_4d82_920f_50e36ab3ab1e);
const DEFAULT: [u8; 16] = guid(0xdef00000_9c6d_47ed_aaf1_4dda8f2b5c03);
#[repr(transparent)]
struct Method(*const ());
// SAFETY: immutable vtables hold only static code addresses.
unsafe impl Sync for Method {}
macro_rules! table{($($f:ident),*)=>{[$(Method($f as *const ())),*]};}
static DEVICE: [Method; 12] = table![
    query,
    retain,
    release,
    create,
    caps,
    no3,
    cooperate,
    no1,
    speakers,
    no2,
    initialized,
    certified
];
static SOUND: [Method; 24] = table![
    query,
    retain,
    release,
    caps,
    position,
    format,
    volume,
    pan,
    frequency,
    status,
    no3,
    lock,
    play,
    seek,
    set_format,
    set_volume,
    set_pan,
    set_frequency,
    stop,
    unlock,
    restore,
    no4,
    no4,
    no5
];
unsafe extern "system" fn no1(_: usize) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn no2(_: usize, _: usize) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn no3(_: usize, _: usize, _: usize) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn no4(_: usize, _: usize, _: usize, _: usize) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn no5(_: usize, _: usize, _: usize, _: usize, _: usize) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn initialized(_: usize, _: usize) -> i32 {
    0x88780082u32 as i32
}
#[repr(C)]
struct Description {
    size: u32,
    flags: u32,
    bytes: u32,
    reserved: u32,
    format: *const WaveFormat,
    algorithm: deados_bindings::rpcrt4::Uuid,
}
const _: () = {
    assert!(size_of::<Description>() == 32 + size_of::<usize>());
    assert!(core::mem::offset_of!(Description, format) == 16);
    // DSBUFFERDESC1 is 20 bytes on I386 and 24 on AMD64.
    assert!(core::mem::offset_of!(Description, algorithm) == 16 + size_of::<usize>());
};
type Obj = *mut Object;
#[repr(C)]
pub struct Object {
    table: *const Method,
    refs: AtomicU32,
    parent: Obj,
    level: AtomicU32,
    flags: u32,
    length: u32,
    data: *mut u8,
    guard: UnsafeCell<SrwLock>,
    state: UnsafeCell<State>,
}
#[derive(Default)]
struct State {
    rate: u32,
    freq: u32,
    volume: i32,
    gain: i32,
    pan: i32,
    /// Left and right gains from the pan, 32768 at full volume.
    sides: [i32; 2],
    reservation: Option<(usize, u32, usize, u32)>,
    playing: bool,
    repeat: bool,
    worker: bool,
    started: bool,
    phase: u64,
}
fn locked<T>(obj: Obj, f: impl FnOnce(&mut State) -> T) -> T {
    unsafe {
        let g = (*obj).guard.get();
        AcquireSRWLockExclusive(g);
        let v = f(&mut *(*obj).state.get());
        ReleaseSRWLockExclusive(g);
        v
    }
}
unsafe fn make(parent: Obj, flags: u32, length: u32, rate: u32, out: *mut Obj) -> i32 {
    unsafe {
        let p = alloc(Layout::new::<Object>()).cast::<Object>();
        if p.is_null() {
            return MEMORY;
        }
        let data: *mut u8 = if length == 0 {
            ptr::null_mut()
        } else {
            HeapAlloc(GetProcessHeap(), 8, length as usize).cast()
        };
        if length != 0 && data.is_null() {
            dealloc(p.cast(), Layout::new::<Object>());
            return MEMORY;
        }
        let table = if parent.is_null() {
            DEVICE.as_ptr()
        } else {
            retain(parent);
            SOUND.as_ptr()
        };
        p.write(Object {
            table,
            refs: AtomicU32::new(1),
            parent,
            level: AtomicU32::new(0),
            flags,
            length,
            data,
            guard: UnsafeCell::new(SrwLock { ptr: 0 }),
            state: UnsafeCell::new(State {
                rate,
                freq: rate,
                gain: 32768,
                sides: [32768; 2],
                ..State::default()
            }),
        });
        out.write(p);
        0
    }
}
/// Private device state: created by DirectSoundCreate, so the device
/// exposes IDirectSound only.
const LEGACY: u32 = 1 << 31;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DirectSoundCreate(
    device: *const [u8; 16],
    out: *mut Obj,
    outer: usize,
) -> i32 {
    unsafe { open(device, out, outer, LEGACY) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DirectSoundCreate8(
    device: *const [u8; 16],
    out: *mut Obj,
    outer: usize,
) -> i32 {
    unsafe { open(device, out, outer, 0) }
}
type Enumerate<T> = unsafe extern "system" fn(*const [u8; 16], *const T, *const T, usize) -> i32;
/// The HDA output is the primary sound driver, the only device here.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DirectSoundEnumerateA(
    callback: Option<Enumerate<u8>>,
    context: usize,
) -> i32 {
    let Some(callback) = callback else {
        return INVALID;
    };
    if audio::command(abi::AUDIO_PRESENT).is_ok() {
        let (name, module) = (c"Primary Sound Driver", c"");
        unsafe {
            callback(
                ptr::null(),
                name.as_ptr().cast(),
                module.as_ptr().cast(),
                context,
            )
        };
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DirectSoundEnumerateW(
    callback: Option<Enumerate<u16>>,
    context: usize,
) -> i32 {
    let Some(callback) = callback else {
        return INVALID;
    };
    if audio::command(abi::AUDIO_PRESENT).is_ok() {
        let name = crate::text::wide::<21>("Primary Sound Driver\0");
        unsafe { callback(ptr::null(), name.as_ptr(), [0u16].as_ptr(), context) };
    }
    0
}
unsafe fn open(device: *const [u8; 16], out: *mut Obj, outer: usize, flags: u32) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if outer != 0 {
            return OUTER;
        }
        if !device.is_null()
            && !matches!(
                device.read(),
                DEFAULT | [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
            )
        {
            return NO_DRIVER;
        }
        if audio::command(abi::AUDIO_PRESENT).is_err() {
            return NO_DRIVER;
        }
        make(ptr::null_mut(), flags, 0, 48000, out)
    }
}
unsafe extern "system" fn query(p: Obj, iid: *const [u8; 16], out: *mut Obj) -> i32 {
    if out.is_null() || iid.is_null() {
        return 0x80004003u32 as i32;
    }
    unsafe {
        let id = iid.read();
        let ok = if (*p).parent.is_null() {
            id == DS || id == DS8 && (*p).flags & LEGACY == 0
        } else {
            id == BUFFER || id == BUFFER8 && (*p).flags & 1 == 0
        };
        if ok || id == UNKNOWN {
            retain(p);
            out.write(p);
            0
        } else {
            out.write(ptr::null_mut());
            0x80004002u32 as i32
        }
    }
}
unsafe extern "system" fn retain(p: Obj) -> u32 {
    unsafe { (*p).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
unsafe extern "system" fn release(p: Obj) -> u32 {
    unsafe {
        let count = (*p).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if count == 0 {
            if !(*p).parent.is_null() {
                release((*p).parent);
            }
            if !(*p).data.is_null() {
                HeapFree(GetProcessHeap(), 0, (*p).data.cast());
            }
            ptr::drop_in_place(p);
            dealloc(p.cast(), Layout::new::<Object>());
        }
        count
    }
}
unsafe fn sample_rate(format: *const WaveFormat) -> Option<u32> {
    if format.is_null() {
        return None;
    }
    let rate = unsafe { (*format).rate };
    ((100..=200000).contains(&rate) && unsafe { audio::accepts(format, rate) }).then_some(rate)
}
unsafe extern "system" fn create(
    p: Obj,
    desc: *const Description,
    out: *mut Obj,
    outer: usize,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if outer != 0 {
            return OUTER;
        }
        if desc.is_null() {
            return INVALID;
        }
        // IDirectSound also takes the DirectX 6 DSBUFFERDESC1, which ends
        // before guid3DAlgorithm.
        let size = (*desc).size as usize;
        let short = core::mem::offset_of!(Description, algorithm);
        if size != size_of::<Description>() && (size != short || (*p).flags & LEGACY == 0) {
            return INVALID;
        }
        let mut d = core::mem::zeroed::<Description>();
        ptr::copy_nonoverlapping(desc.cast::<u8>(), (&raw mut d).cast::<u8>(), size);
        if d.reserved != 0 {
            return INVALID;
        }
        if d.flags & (4 | 0x10 | 0x200 | 0x100) != 0 {
            return CONTROL;
        }
        if d.flags & 1 != 0 {
            if d.bytes != 0 || !d.format.is_null() {
                return INVALID;
            }
            return make(p, d.flags, 0, 48000, out);
        }
        if !(4..=0xfffffff).contains(&d.bytes) || d.bytes % 4 != 0 {
            return INVALID;
        }
        let Some(rate) = sample_rate(d.format) else {
            return FORMAT;
        };
        make(p, d.flags | 8, d.bytes, rate, out)
    }
}
unsafe extern "system" fn cooperate(p: Obj, window: Handle, level: u32) -> i32 {
    if !(1..=3).contains(&level) || unsafe { IsWindow(window) } == 0 {
        return INVALID;
    }
    unsafe { (*p).level.store(level, Ordering::Release) };
    0
}
unsafe extern "system" fn caps(p: Obj, out: *mut u32) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        if (*p).parent.is_null() {
            if out.read() != 96 {
                return INVALID;
            }
            out.write_bytes(0, 24);
            out.cast::<[u32; 5]>().write([96, 0xa1a, 100, 200000, 1]);
        } else {
            if out.read() != 20 {
                return INVALID;
            }
            out.cast::<[u32; 5]>()
                .write([20, (*p).flags, (*p).length, 0, 0]);
        }
    }
    0
}
fn value(out: *mut u32, v: u32) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(v) };
    0
}
unsafe extern "system" fn speakers(_: Obj, out: *mut u32) -> i32 {
    value(out, 4 | 0x140000)
}
unsafe extern "system" fn certified(_: Obj, out: *mut u32) -> i32 {
    value(out, 1)
}
unsafe extern "system" fn status(p: Obj, out: *mut u32) -> i32 {
    value(
        out,
        locked(p, |s| {
            if s.playing {
                1 + 4 * u32::from(s.repeat)
            } else {
                0
            }
        }),
    )
}
unsafe extern "system" fn volume(p: Obj, out: *mut u32) -> i32 {
    if unsafe { (*p).flags } & 128 == 0 {
        return CONTROL;
    }
    value(out, locked(p, |s| s.volume as u32))
}
unsafe extern "system" fn frequency(p: Obj, out: *mut u32) -> i32 {
    value(out, locked(p, |s| s.freq))
}
unsafe extern "system" fn set_frequency(p: Obj, hz: u32) -> i32 {
    if unsafe { (*p).flags } & 32 == 0 {
        return CONTROL;
    }
    if hz != 0 && !(100..=200000).contains(&hz) {
        return INVALID;
    }
    locked(p, |s| s.freq = if hz == 0 { s.rate } else { hz });
    0
}
unsafe extern "system" fn set_volume(p: Obj, level: i32) -> i32 {
    if unsafe { (*p).flags } & 128 == 0 {
        return CONTROL;
    }
    if !(-10000..=0).contains(&level) {
        return INVALID;
    }
    locked(p, |s| {
        s.volume = level;
        s.gain = attenuation(-level);
    });
    0
}
/// Amplitude scaled to 32768 after attenuating by hundredths of a dB.
fn attenuation(mut n: i32) -> i32 {
    // One hundredth of a dB per step, amplitude ratio 10^(-1/2000).
    let mut gain = 1f64;
    let mut scale = 0.9988493699365052;
    while n != 0 {
        if n & 1 != 0 {
            gain *= scale
        }
        scale *= scale;
        n >>= 1;
    }
    (gain * 32768. + 0.5) as i32
}
unsafe extern "system" fn pan(p: Obj, out: *mut u32) -> i32 {
    if unsafe { (*p).flags } & 64 == 0 {
        return CONTROL;
    }
    value(out, locked(p, |s| s.pan as u32))
}
/// A positive pan attenuates the left channel, a negative pan the right.
unsafe extern "system" fn set_pan(p: Obj, level: i32) -> i32 {
    if unsafe { (*p).flags } & 64 == 0 {
        return CONTROL;
    }
    if !(-10000..=10000).contains(&level) {
        return INVALID;
    }
    locked(p, |s| {
        s.pan = level;
        s.sides = [attenuation(level.max(0)), attenuation((-level).max(0))];
    });
    0
}
unsafe extern "system" fn format(p: Obj, out: *mut WaveFormat, len: u32, written: *mut u32) -> i32 {
    if out.is_null() && written.is_null() || !out.is_null() && len < 18 {
        return INVALID;
    }
    unsafe {
        if !out.is_null() {
            let rate = locked(p, |s| s.rate);
            out.write_unaligned(WaveFormat {
                tag: 1,
                channels: 2,
                rate,
                bytes_per_second: rate * 4,
                block: 4,
                bits: 16,
                extra: 0,
            });
        }
        if !written.is_null() {
            written.write(18)
        }
    }
    0
}
unsafe extern "system" fn set_format(p: Obj, fmt: *const WaveFormat) -> i32 {
    if unsafe { (*p).flags } & 1 == 0 {
        return CALL;
    }
    if unsafe { (*(*p).parent).level.load(Ordering::Acquire) } < 2 {
        return 0x88780046u32 as i32;
    }
    let Some(rate) = (unsafe { sample_rate(fmt) }) else {
        return FORMAT;
    };
    locked(p, |s| {
        s.rate = rate;
        s.freq = rate;
    });
    0
}
unsafe extern "system" fn position(p: Obj, play: *mut u32, write: *mut u32) -> i32 {
    let n = unsafe { (*p).length };
    if n == 0 {
        return CALL;
    }
    locked(p, |s| {
        let padding = if s.playing {
            audio::command(abi::AUDIO_PADDING).unwrap_or(0)
        } else {
            0
        };
        let ring = u64::from(n / 4) * 48000;
        let pos = (s.phase + ring - u64::from(padding) * u64::from(s.freq) % ring) % ring;
        if !play.is_null() {
            unsafe { play.write((pos / 48000) as u32 * 4) }
        }
        if !write.is_null() {
            unsafe { write.write((s.phase % ring / 48000) as u32 * 4) }
        }
    });
    0
}
unsafe extern "system" fn seek(p: Obj, pos: u32) -> i32 {
    if pos >= unsafe { (*p).length } {
        return INVALID;
    }
    locked(p, |s| s.phase = u64::from(pos / 4) * 48000);
    0
}
unsafe extern "system" fn lock(
    p: Obj,
    offset: u32,
    len: u32,
    a: *mut *mut u8,
    an: *mut u32,
    b: *mut *mut u8,
    bn: *mut u32,
    flags: u32,
) -> i32 {
    let n = unsafe { (*p).length };
    if flags & !3 != 0 || a.is_null() || an.is_null() || b.is_null() != bn.is_null() || n == 0 {
        return INVALID;
    }
    locked(p, |s| unsafe {
        if s.reservation.is_some() {
            return CALL;
        }
        let at = if flags & 1 != 0 {
            (s.phase / 48000) as u32 * 4 % n
        } else {
            offset
        };
        let bytes = if flags & 2 != 0 { n } else { len };
        if at >= n || bytes > n {
            return INVALID;
        }
        let first = bytes.min(n - at);
        let second = if b.is_null() { 0 } else { bytes - first };
        let start = (*p).data.add(at as usize);
        let tail = if second != 0 {
            (*p).data
        } else {
            ptr::null_mut()
        };
        a.write(start);
        an.write(first);
        if !b.is_null() {
            b.write(tail);
            bn.write(second)
        }
        s.reservation = Some((start.addr(), first, tail.addr(), second));
        0
    })
}
unsafe extern "system" fn unlock(p: Obj, a: usize, an: u32, b: usize, bn: u32) -> i32 {
    locked(p, |s| {
        if !s
            .reservation
            .is_some_and(|(x, n, y, m)| a == x && an <= n && b == y && bn <= m)
        {
            return INVALID;
        }
        s.reservation = None;
        0
    })
}
fn halt(s: &mut State) {
    if s.playing {
        let _ = audio::command(abi::AUDIO_CLOSE);
    }
    s.playing = false;
    s.started = false;
}
unsafe extern "system" fn stop(p: Obj) -> i32 {
    locked(p, halt);
    0
}
unsafe extern "system" fn restore(_: Obj) -> i32 {
    0
}
unsafe extern "system" fn play(p: Obj, reserved: u32, priority: u32, flags: u32) -> i32 {
    if reserved != 0 || priority != 0 || flags & !5 != 0 {
        return INVALID;
    }
    if unsafe { (*p).length } == 0 {
        return UNSUPPORTED;
    }
    if unsafe { (*(*p).parent).level.load(Ordering::Acquire) } == 0 {
        return 0x887800aau32 as i32;
    }
    locked(p, |s| unsafe {
        s.repeat = flags & 1 != 0;
        if s.playing {
            return 0;
        }
        if audio::command(abi::AUDIO_OPEN).is_err() {
            return 0x8878000au32 as i32;
        }
        s.playing = true;
        if !s.worker {
            retain(p);
            let thread = CreateThread(ptr::null(), 0, Some(worker), p.cast(), 0, ptr::null_mut());
            if thread == 0 {
                release(p);
                halt(s);
                return MEMORY;
            }
            CloseHandle(thread);
            s.worker = true;
        }
        0
    })
}
unsafe extern "system" fn worker(arg: *mut core::ffi::c_void) -> u32 {
    let p = arg.cast::<Object>();
    while locked(p, |s| {
        if !s.playing || unsafe { (*p).refs.load(Ordering::Acquire) } == 1 || render(p, s).is_err()
        {
            halt(s);
            s.worker = false;
            return false;
        }
        true
    }) {
        unsafe { Sleep(3) }
    }
    unsafe { release(p) };
    0
}
fn render(p: Obj, s: &mut State) -> Result<(), i32> {
    let padding = audio::command(abi::AUDIO_PADDING)?;
    if s.reservation.is_some() || padding >= 960 {
        return Ok(());
    }
    let ring = unsafe { u64::from((*p).length / 4) * 48000 };
    let mut packet = [[0i16; 2]; 480];
    let mut count = 0;
    for frame in &mut packet {
        if s.phase >= ring {
            if !s.repeat {
                break;
            }
            s.phase %= ring;
        }
        let src = unsafe {
            (*p).data
                .add((s.phase / 48000) as usize * 4)
                .cast::<[i16; 2]>()
                .read_unaligned()
        };
        *frame = [0, 1].map(|c| {
            (i64::from(src[c]) * i64::from(s.gain) * i64::from(s.sides[c]) / (1 << 30)) as i16
        });
        count += 1;
        s.phase += u64::from(s.freq);
    }
    if count == 0 {
        if padding == 0 {
            s.phase = 0;
            halt(s);
        }
        return Ok(());
    }
    audio::transport(abi::AUDIO_WRITE, packet.as_mut_ptr().cast(), count)?;
    if !s.started {
        audio::command(abi::AUDIO_START)?;
        s.started = true
    }
    Ok(())
}
