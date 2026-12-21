//! In-process MMDevice activation and polling and event-driven WASAPI playback and capture.
#[path = "resample.rs"]
pub(crate) mod resample;
use crate::{CoTaskMemAlloc, CoTaskMemFree, native};
use core::{
    cell::UnsafeCell,
    ffi::c_void,
    ptr::{self, null_mut},
    sync::atomic::{AtomicU8, AtomicU32, Ordering},
};
use deados_abi as abi;
use deados_bindings::{audio::*, ole32::UnknownVtable, rpcrt4::Uuid};
use resample::Converter;
type Obj = *mut c_void;
type Out = *mut Obj;
const INVALID: i32 = 0x80070057u32 as i32;
const POINTER: i32 = 0x80004003u32 as i32;
const MEMORY: i32 = 0x8007000eu32 as i32;
const NOT_FOUND: i32 = 0x80070490u32 as i32;
const NO_INTERFACE: i32 = 0x80004002u32 as i32;
const UNSUPPORTED: i32 = 0x80004001u32 as i32;
const AUDIO: i32 = 0x88890000u32 as i32;
const UNINITIALIZED: i32 = AUDIO | 1;
const LOST: i32 = AUDIO | 4;
const RUNNING: i32 = AUDIO | 5;
const ORDER: i32 = AUDIO | 7;
const PENDING: i32 = AUDIO | 11;

#[repr(C)]
struct Object {
    table: *const c_void,
    refs: AtomicU32,
    iid: Uuid,
    directions: u32,
    capture: bool,
    // Packet services retain the client and share its packet reservation.
    parent: Obj,
    busy: AtomicU8,
    state: UnsafeCell<State>,
}
#[derive(Default)]
struct State {
    capture: bool,
    retained: bool,
    reader: u32,
    buffer: *mut u8,
    levels: [f32; 2],
    converter: Option<Converter>,
    frames: u32,
    reserved: u32,
    running: bool,
    event_driven: bool,
    registered: bool,
    dirty: bool,
    // Cumulative device frames accepted since the last reset, after resampling.
    submitted: u64,
}

impl State {
    fn operation(&self, op: u64) -> u64 {
        if self.capture {
            abi::AUDIO_INPUT | op
        } else {
            op
        }
    }
    fn padding(&self) -> Result<u32, i32> {
        if self.capture {
            return if self.retained {
                Ok(abi::CAPTURE_FRAMES as u32)
            } else {
                command(abi::AUDIO_INPUT | abi::AUDIO_PADDING)
            };
        }
        let device = command(abi::AUDIO_PADDING)?;
        Ok(self
            .converter
            .as_ref()
            .map_or(device, |c| c.padding(device)))
    }
    unsafe fn submit(&mut self, frames: u32, silent: bool) -> Result<(), i32> {
        if let Some(mut converter) = self.converter {
            // The input reservation and private output area are disjoint
            // parts of the initialized allocation. A packet of N frames
            // produces at most ceil(N * 160/147) interleaved stereo frames.
            let (src, dst) = unsafe {
                let base = self.buffer.cast::<[i16; 2]>();
                (
                    core::slice::from_raw_parts(base, frames as usize),
                    core::slice::from_raw_parts_mut(
                        base.add(self.frames as usize),
                        (self.frames as usize * 160).div_ceil(147),
                    ),
                )
            };
            let n = converter.convert(src, dst, silent);
            apply_levels(&mut dst[..n], self.levels);
            transport(abi::AUDIO_WRITE, dst.as_mut_ptr().cast(), n as u32)?;
            self.submitted += n as u64;
            self.converter = Some(converter);
        } else {
            // Preserve the reservation if transport refuses the packet.
            // Retrying must not apply attenuation to an already scaled sample.
            let data = if silent || self.levels != [1.0; 2] {
                unsafe {
                    let output = self.buffer.add(self.frames as usize * 4);
                    if silent {
                        output.write_bytes(0, frames as usize * 4);
                    } else {
                        output.copy_from_nonoverlapping(self.buffer, frames as usize * 4);
                        apply_levels(
                            core::slice::from_raw_parts_mut(output.cast(), frames as usize),
                            self.levels,
                        );
                    }
                    output
                }
            } else {
                self.buffer
            };
            transport(abi::AUDIO_WRITE, data, frames)?;
            self.submitted += u64::from(frames);
        }
        Ok(())
    }
}
pub(crate) fn transport(op: u64, buffer: *mut u8, frames: u32) -> Result<u32, i32> {
    let value = native(abi::AUDIO_RENDER, op, buffer as u64, u64::from(frames));
    if value == 0 || value > u64::from(abi::AUDIO_FRAMES) + 1 {
        Err(LOST)
    } else {
        Ok(value as u32 - 1)
    }
}
pub(crate) fn command(op: u64) -> Result<u32, i32> {
    transport(op, null_mut(), 0)
}

// The caller holds a live interface reference for the duration of a method.
// The guard protects packet state across threads. No method invokes client
// callbacks or waits for the application while holding it.
unsafe fn access(obj: Obj, f: impl FnOnce(&mut State) -> i32) -> i32 {
    unsafe {
        let object = &*obj.cast::<Object>();
        let client = if object.parent.is_null() {
            object
        } else {
            &*object.parent.cast::<Object>()
        };
        // Polling and packet submission may run at different priorities.
        // A yielding waiter can immediately win dispatch again and starve
        // the holder. Park on the busy byte and recheck after every wake.
        const LOCKED: u8 = 1;
        const CONTENDED: u8 = 2;
        let busy = &client.busy;
        if busy
            .compare_exchange(0, LOCKED, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            // Keep the contended state on acquisition so that a chain of
            // waiters drains even when a new caller takes the fast path.
            let expected = CONTENDED;
            while busy.swap(CONTENDED, Ordering::Acquire) != 0 {
                if crate::WaitOnAddress(
                    busy.as_ptr().cast(),
                    (&raw const expected).cast(),
                    1,
                    u32::MAX,
                ) == 0
                {
                    crate::Sleep(1);
                }
            }
        }
        let hr = f(&mut *client.state.get());
        if busy.swap(0, Ordering::Release) == CONTENDED {
            crate::WakeByAddressSingle(busy.as_ptr().cast());
        }
        hr
    }
}
unsafe fn initialized(obj: Obj, f: impl FnOnce(&mut State) -> i32) -> i32 {
    unsafe { access(obj, |s| if s.frames == 0 { UNINITIALIZED } else { f(s) }) }
}
unsafe fn create<T>(table: &'static T, iid: Uuid, parent: Obj, out: Out) -> i32 {
    unsafe {
        let obj = CoTaskMemAlloc(size_of::<Object>()).cast::<Object>();
        if obj.is_null() {
            return MEMORY;
        }
        if !parent.is_null() {
            add_ref(parent);
        }
        obj.write(Object {
            table: ptr::from_ref(table).cast(),
            refs: AtomicU32::new(1),
            iid,
            directions: 0,
            capture: false,
            parent,
            busy: AtomicU8::new(0),
            state: UnsafeCell::new(State::default()),
        });
        out.write(obj.cast());
        0
    }
}
unsafe extern "system" fn query(obj: Obj, iid: *const Uuid, out: Out) -> i32 {
    if out.is_null() || iid.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(null_mut());
        if *iid != IID_UNKNOWN && *iid != (*obj.cast::<Object>()).iid {
            return NO_INTERFACE;
        }
        add_ref(obj);
        out.write(obj);
        0
    }
}
unsafe extern "system" fn add_ref(obj: Obj) -> u32 {
    unsafe { (*obj.cast::<Object>()).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
unsafe extern "system" fn release(obj: Obj) -> u32 {
    unsafe {
        let this = &*obj.cast::<Object>();
        let count = this.refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if count == 0 {
            if !this.parent.is_null() {
                release(this.parent);
            }
            let s = &*this.state.get();
            if s.frames != 0 {
                let _ = command(s.operation(abi::AUDIO_CLOSE));
                CoTaskMemFree(s.buffer.cast());
            }
            CoTaskMemFree(obj);
        }
        count
    }
}
const UNKNOWN: UnknownVtable = UnknownVtable {
    query,
    add_ref,
    release,
};
pub(super) unsafe fn enumerator(outer: Obj, iid: Uuid, out: Out) -> i32 {
    if !outer.is_null() {
        return 0x80040110u32 as i32;
    }
    if iid != IID_UNKNOWN && iid != IID_ENUMERATOR {
        return NO_INTERFACE;
    }
    unsafe { create(&ENUMERATOR, IID_ENUMERATOR, null_mut(), out) }
}
// Initialize direction before publishing a device, property store or client.
// Service interfaces retain their parent and access the parent's state.
unsafe fn directional<T>(table: &'static T, iid: Uuid, capture: bool, out: Out) -> i32 {
    unsafe {
        let mut obj = null_mut();
        let hr = create(table, iid, null_mut(), &mut obj);
        if hr == 0 {
            let item = &mut *obj.cast::<Object>();
            item.capture = capture;
            item.state.get_mut().capture = capture;
            out.write(obj);
        }
        hr
    }
}
unsafe extern "system" fn default_endpoint(_: Obj, flow: i32, role: i32, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(null_mut());
    }
    if !(0..=2).contains(&role) || !(0..=1).contains(&flow) {
        return INVALID;
    }
    let direction = if flow == 1 { abi::AUDIO_INPUT } else { 0 };
    if command(direction | abi::AUDIO_PRESENT).is_err() {
        return NOT_FOUND;
    }
    unsafe { directional(&DEVICE, IID_DEVICE, flow == 1, out) }
}
unsafe extern "system" fn endpoints(_: Obj, flow: i32, mask: u32, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(null_mut());
    }
    if !(0..=2).contains(&flow) || mask == 0 || mask & !15 != 0 {
        return INVALID;
    }
    let render = flow != 1 && mask & 1 != 0 && command(abi::AUDIO_PRESENT).is_ok();
    let capture =
        flow != 0 && mask & 1 != 0 && command(abi::AUDIO_INPUT | abi::AUDIO_PRESENT).is_ok();
    // A collection is a snapshot, including when there are no matches.
    unsafe {
        let mut collection = null_mut();
        let hr = create(&COLLECTION, IID_COLLECTION, null_mut(), &mut collection);
        if hr == 0 {
            (*collection.cast::<Object>()).directions =
                u32::from(render) | (u32::from(capture) << 1);
            out.write(collection);
        }
        hr
    }
}
unsafe extern "system" fn count(obj: Obj, out: *mut u32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write((*obj.cast::<Object>()).directions.count_ones());
    }
    0
}
unsafe extern "system" fn item(obj: Obj, index: u32, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(null_mut());
        let directions = (*obj.cast::<Object>()).directions;
        if index >= directions.count_ones() {
            return INVALID;
        }
        directional(&DEVICE, IID_DEVICE, directions == 2 || index == 1, out)
    }
}
static COLLECTION: CollectionVtable = CollectionVtable {
    unknown: UNKNOWN,
    count,
    item,
};

// The controller exposes one logical endpoint per direction. Jack selection changes
// its routing, not the identity saved by endpoint clients.
const ENDPOINT_ID: &[u8] = b"DeadOS.HDA.Analog.Render.0\0";
const INPUT_ID: &[u8] = b"DeadOS.HDA.Analog.Capture.0\0";
unsafe extern "system" fn device(obj: Obj, name: *const u16, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(null_mut());
        if name.is_null() {
            return POINTER;
        }
        // Windows 11 build 26100 distinguishes malformed names from
        // well-formed IDs that no longer resolve. Only parse our own IDs.
        for (flow, id) in [(0, ENDPOINT_ID), (1, INPUT_ID)] {
            if id[..id.len() - 2]
                .iter()
                .enumerate()
                .any(|(i, &b)| name.add(i).read() != u16::from(b))
            {
                continue;
            }
            let digit = name.add(id.len() - 2).read();
            if !(48..=57).contains(&digit) || name.add(id.len() - 1).read() != 0 {
                return INVALID;
            }
            if digit != 48 {
                return NOT_FOUND;
            }
            return default_endpoint(obj, flow, 0, out);
        }
        INVALID
    }
}
unsafe extern "system" fn notification(_: Obj, _: Obj) -> i32 {
    UNSUPPORTED
}
#[path = "audio_capture.rs"]
mod capture;
use capture::CAPTURE;
#[path = "audio_properties.rs"]
mod store;
static ENUMERATOR: EnumeratorVtable = EnumeratorVtable {
    unknown: UNKNOWN,
    endpoints,
    default_endpoint,
    device,
    register: notification,
    unregister: notification,
};
unsafe extern "system" fn activate(
    obj: Obj,
    iid: *const Uuid,
    context: u32,
    params: Obj,
    out: Out,
) -> i32 {
    if out.is_null() || iid.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(null_mut());
        if *iid != IID_CLIENT {
            return NO_INTERFACE;
        }
        if !params.is_null() || context & 1 == 0 {
            return UNSUPPORTED;
        }
        directional(&CLIENT, IID_CLIENT, (*obj.cast::<Object>()).capture, out)
    }
}
unsafe extern "system" fn properties(obj: Obj, mode: u32, out: Out) -> i32 {
    unsafe { store::open(mode, (*obj.cast::<Object>()).capture, out) }
}
unsafe extern "system" fn id(obj: Obj, out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        let name = if (*obj.cast::<Object>()).capture {
            INPUT_ID
        } else {
            ENDPOINT_ID
        };
        let value = CoTaskMemAlloc(name.len() * size_of::<u16>()).cast::<u16>();
        out.write(value);
        if value.is_null() {
            return MEMORY;
        }
        for (i, &byte) in name.iter().enumerate() {
            value.add(i).write(u16::from(byte));
        }
    }
    0
}
unsafe extern "system" fn state(_: Obj, out: *mut u32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(1);
    }
    0
}
static DEVICE: DeviceVtable = DeviceVtable {
    unknown: UNKNOWN,
    activate,
    properties,
    id,
    state,
};

const MIX: WaveExtensible = WaveExtensible {
    format: WaveFormat {
        tag: 0xfffe,
        channels: 2,
        rate: 48000,
        bytes_per_second: 192000,
        block: 4,
        bits: 16,
        extra: 22,
    },
    valid_bits: 16,
    mask: 3,
    subtype: SUBTYPE_PCM,
};
pub(crate) unsafe fn accepts(format: *const WaveFormat, rate: u32) -> bool {
    // WAVE_FORMAT_PCM callers may supply a 16-byte PCMWAVEFORMAT.
    unsafe {
        if (*format).channels != 2
            || (*format).rate != rate
            || (*format).bits != 16
            || (*format).block != 4
            || (*format).bytes_per_second != rate * 4
        {
            return false;
        }
        if (*format).tag == 1 {
            return true;
        }
        if (*format).tag != 0xfffe || (*format).extra < 22 {
            return false;
        }
        let ext = format.cast::<WaveExtensible>().read_unaligned();
        let kind = ext.subtype;
        ext.valid_bits == 16 && (ext.mask == 3 || ext.mask == 0) && kind == SUBTYPE_PCM
    }
}
unsafe extern "system" fn mix(_: Obj, out: *mut *mut WaveFormat) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        let p = CoTaskMemAlloc(size_of::<WaveExtensible>()).cast::<WaveExtensible>();
        out.write(p.cast());
        if p.is_null() {
            return MEMORY;
        }
        p.write(MIX);
        0
    }
}
unsafe extern "system" fn supported(
    obj: Obj,
    mode: i32,
    format: *const WaveFormat,
    closest: *mut *mut WaveFormat,
) -> i32 {
    if format.is_null() || mode == 0 && closest.is_null() {
        return POINTER;
    }
    unsafe {
        if !closest.is_null() {
            closest.write(null_mut());
        }
        if mode == 1 {
            return AUDIO | 8;
        }
        if mode != 0 {
            return INVALID;
        }
        if accepts(format, 48000) {
            return 0;
        }
        if !matches!((*format).tag, 1 | 3 | 0xfffe)
            || (*format).channels != 2
            || (*format).rate != 48000
        {
            return AUDIO | 8;
        }
        let hr = mix(obj, closest);
        if hr == 0 { 1 } else { hr }
    }
}
unsafe extern "system" fn initialize(
    obj: Obj,
    mode: i32,
    flags: u32,
    duration: i64,
    period: i64,
    format: *const WaveFormat,
    session: *const Uuid,
) -> i32 {
    if format.is_null() {
        return POINTER;
    }
    unsafe {
        access(obj, |s| {
            if s.frames != 0 {
                return AUDIO | 2;
            }
            if mode == 1 {
                return AUDIO | 14;
            }
            if mode != 0 || duration < 0 || period != 0 {
                return INVALID;
            }
            if flags & !(AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_EVENTCALLBACK)
                != 0
                || !session.is_null()
            {
                return UNSUPPORTED;
            }
            let convert = !s.capture
                && flags & AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM != 0
                && (*format).rate == 44100;
            let rate = if convert { 44100 } else { 48000 };
            if !accepts(format, rate) {
                return AUDIO | 8;
            }
            if duration > 10_000_000 {
                return AUDIO | 0x16;
            }
            let frames =
                (((duration as u64) * u64::from(rate)).div_ceil(10_000_000) as u32).max(rate / 10);
            let frames = if s.capture {
                frames.div_ceil(abi::CAPTURE_FRAMES as u32) * abi::CAPTURE_FRAMES as u32
            } else {
                frames
            };
            let extra = if convert {
                (frames * 160).div_ceil(147)
            } else {
                frames
            };
            let bytes = if s.capture {
                size_of::<abi::CapturePacket>()
            } else {
                (frames + extra) as usize * 4
            };
            let buffer = CoTaskMemAlloc(bytes).cast::<u8>();
            if buffer.is_null() {
                return MEMORY;
            }
            if transport(
                s.operation(abi::AUDIO_OPEN),
                null_mut(),
                if s.capture { frames } else { 0 },
            )
            .is_err()
            {
                CoTaskMemFree(buffer.cast());
                return AUDIO | 10;
            }
            buffer.write_bytes(0, bytes);
            s.levels = [1.0; 2];
            s.converter = convert.then(Converter::default);
            s.event_driven = flags & AUDCLNT_STREAMFLAGS_EVENTCALLBACK != 0;
            s.frames = frames;
            s.buffer = buffer;
            0
        })
    }
}
unsafe extern "system" fn size(obj: Obj, out: *mut u32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        initialized(obj, |s| {
            out.write(s.frames);
            0
        })
    }
}
unsafe extern "system" fn latency(obj: Obj, out: *mut i64) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { initialized(obj, |_| UNSUPPORTED) }
}
unsafe extern "system" fn padding(obj: Obj, out: *mut u32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        initialized(obj, |s| match s.padding() {
            Ok(n) => {
                out.write(n);
                0
            }
            Err(hr) => hr,
        })
    }
}
unsafe extern "system" fn period(_: Obj, default: *mut i64, minimum: *mut i64) -> i32 {
    if default.is_null() && minimum.is_null() {
        return POINTER;
    }
    unsafe {
        if !default.is_null() {
            default.write(100_000);
        }
        if !minimum.is_null() {
            minimum.write(100_000);
        }
    }
    0
}
unsafe extern "system" fn start(obj: Obj) -> i32 {
    unsafe {
        initialized(obj, |s| {
            if s.running {
                return RUNNING;
            }
            if s.event_driven && !s.registered {
                return AUDIO | 0x14;
            }
            if let Err(hr) = command(s.operation(abi::AUDIO_START)) {
                return hr;
            }
            s.running = true;
            s.dirty = true;
            0
        })
    }
}
unsafe extern "system" fn stop(obj: Obj) -> i32 {
    unsafe {
        initialized(obj, |s| {
            if !s.running {
                return 1;
            }
            if let Err(hr) = command(s.operation(abi::AUDIO_STOP)) {
                return hr;
            }
            s.running = false;
            0
        })
    }
}
unsafe extern "system" fn reset(obj: Obj) -> i32 {
    unsafe {
        initialized(obj, |s| {
            if s.running {
                return RUNNING;
            }
            if s.reserved != 0 {
                return PENDING;
            }
            if !s.dirty {
                return 1;
            }
            if let Err(hr) = command(s.operation(abi::AUDIO_RESET)) {
                return hr;
            }
            if let Some(c) = &mut s.converter {
                *c = Converter::default();
            }
            s.retained = false;
            s.submitted = 0;
            s.dirty = false;
            0
        })
    }
}
unsafe extern "system" fn event(obj: Obj, handle: Obj) -> i32 {
    unsafe {
        initialized(obj, |s| {
            if !s.event_driven {
                return AUDIO | 0x11;
            }
            if s.running {
                return RUNNING;
            }
            let frames = if s.converter.is_some() {
                (s.frames * 160).div_ceil(147)
            } else {
                s.frames
            };
            if native(
                abi::AUDIO_RENDER,
                s.operation(abi::AUDIO_EVENT),
                handle as u64,
                u64::from(frames),
            ) == 0
            {
                return INVALID;
            }
            s.registered = true;
            0
        })
    }
}
unsafe extern "system" fn service(obj: Obj, iid: *const Uuid, out: Out) -> i32 {
    if out.is_null() || iid.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(null_mut());
        initialized(obj, |s| match *iid {
            IID_CAPTURE if s.capture => create(&CAPTURE, IID_CAPTURE, obj, out),
            IID_CAPTURE => AUDIO | 3,
            IID_RENDER if s.capture => AUDIO | 3,
            IID_CLOCK => create(&CLOCK, IID_CLOCK, obj, out),
            _ if s.capture => NO_INTERFACE,
            IID_RENDER => create(&RENDER, IID_RENDER, obj, out),
            IID_STREAM_VOLUME => create(&STREAM_VOLUME, IID_STREAM_VOLUME, obj, out),
            _ => NO_INTERFACE,
        })
    }
}
unsafe extern "system" fn frequency(_: Obj, out: *mut u64) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write_unaligned(48_000) };
    0
}

unsafe extern "system" fn characteristics(_: Obj, out: *mut u32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(AUDIOCLOCK_CHARACTERISTIC_FIXED_FREQ) };
    0
}

unsafe extern "system" fn position(obj: Obj, out: *mut u64, qpc: *mut u64) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        initialized(obj, |s| {
            if s.capture {
                let mut sample = [0u64; 2];
                if transport(
                    abi::AUDIO_INPUT | abi::AUDIO_POSITION,
                    sample.as_mut_ptr().cast(),
                    0,
                )
                .is_err()
                {
                    return LOST;
                }
                out.write_unaligned(sample[0]);
                if !qpc.is_null() {
                    qpc.write_unaligned(sample[1]);
                }
                return 0;
            }
            // Device padding and submitted frames use the same 48 kHz
            // units, even for a converted stream. A stopped queue is frozen.
            let mut stamp = 0u64;
            let target = if qpc.is_null() {
                null_mut()
            } else {
                ptr::addr_of_mut!(stamp).cast()
            };
            let Ok(pad) = transport(abi::AUDIO_PADDING, target, 0) else {
                return LOST;
            };
            let Some(played) = s.submitted.checked_sub(u64::from(pad)) else {
                return LOST;
            };
            out.write_unaligned(played);
            if !qpc.is_null() {
                qpc.write_unaligned(stamp);
            }
            0
        })
    }
}
static CLOCK: ClockVtable = ClockVtable {
    unknown: UNKNOWN,
    frequency,
    position,
    characteristics,
};

static CLIENT: ClientVtable = ClientVtable {
    unknown: UNKNOWN,
    initialize,
    size,
    latency,
    padding,
    supported,
    mix,
    period,
    start,
    stop,
    reset,
    event,
    service,
};

unsafe extern "system" fn get(obj: Obj, frames: u32, out: *mut *mut u8) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        initialized(obj, |s| {
            if s.reserved != 0 {
                return ORDER;
            }
            if frames == 0 {
                return 0;
            }
            let pad = match s.padding() {
                Ok(n) => n,
                Err(hr) => return hr,
            };
            if frames > s.frames.saturating_sub(pad) {
                return AUDIO | 6;
            }
            s.reserved = frames;
            out.write(s.buffer);
            0
        })
    }
}
unsafe extern "system" fn release_buffer(obj: Obj, frames: u32, flags: u32) -> i32 {
    unsafe {
        initialized(obj, |s| {
            if frames == 0 {
                s.reserved = 0;
                return 0;
            }
            if s.reserved == 0 {
                return ORDER;
            }
            if frames != s.reserved {
                return AUDIO | 9;
            }
            if flags & !2 != 0 {
                return INVALID;
            }
            if let Err(hr) = s.submit(frames, flags & 2 != 0) {
                return hr;
            }
            s.reserved = 0;
            s.dirty = true;
            0
        })
    }
}
static RENDER: RenderVtable = RenderVtable {
    unknown: UNKNOWN,
    get,
    release: release_buffer,
};

fn apply_levels(frames: &mut [[i16; 2]], levels: [f32; 2]) {
    if levels == [1.0; 2] {
        return;
    }
    for frame in frames {
        for channel in 0..2 {
            frame[channel] = (f32::from(frame[channel]) * levels[channel]) as i16;
        }
    }
}
unsafe extern "system" fn channel_count(obj: Obj, out: *mut u32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        initialized(obj, |s| {
            out.write(s.levels.len() as u32);
            0
        })
    }
}
unsafe extern "system" fn set_channel(obj: Obj, index: u32, level: f32) -> i32 {
    if index >= 2 || !(0.0..=1.0).contains(&level) {
        return INVALID;
    }
    unsafe {
        initialized(obj, |s| {
            s.levels[index as usize] = level;
            0
        })
    }
}
unsafe extern "system" fn get_channel(obj: Obj, index: u32, out: *mut f32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    if index >= 2 {
        return INVALID;
    }
    unsafe {
        initialized(obj, |s| {
            out.write(s.levels[index as usize]);
            0
        })
    }
}
unsafe extern "system" fn set_levels(obj: Obj, count: u32, input: *const f32) -> i32 {
    if input.is_null() {
        return POINTER;
    }
    if count != 2 {
        return INVALID;
    }
    let levels = unsafe { input.cast::<[f32; 2]>().read_unaligned() };
    if !levels.iter().all(|v| (0.0..=1.0).contains(v)) {
        return INVALID;
    }
    unsafe {
        initialized(obj, |s| {
            s.levels = levels;
            0
        })
    }
}
unsafe extern "system" fn get_levels(obj: Obj, count: u32, out: *mut f32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    if count != 2 {
        return INVALID;
    }
    unsafe {
        initialized(obj, |s| {
            out.cast::<[f32; 2]>().write_unaligned(s.levels);
            0
        })
    }
}
static STREAM_VOLUME: StreamVolumeVtable = StreamVolumeVtable {
    unknown: UNKNOWN,
    count: channel_count,
    set: set_channel,
    get: get_channel,
    set_all: set_levels,
    get_all: get_levels,
};
