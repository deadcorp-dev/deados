//! Exercise the built-in virtual cable only in the isolated guest. Never
//! transmit to a MIDI instrument on the reference machine.
use super::{H, record};
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};

#[repr(C, packed)]
struct Header {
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
impl Header {
    fn new(data: &mut [u8]) -> Self {
        Self {
            data: data.as_mut_ptr(),
            len: data.len() as u32,
            recorded: 0,
            user: 0,
            flags: 0,
            next: 0,
            reserved: 0,
            offset: 0,
            private: [0; 8],
        }
    }
}
#[link(name = "winmm", kind = "raw-dylib")]
unsafe extern "system" {
    fn midiInGetNumDevs() -> u32;
    fn midiOutGetNumDevs() -> u32;
    fn midiInGetDevCapsW(id: usize, p: *mut u8, n: u32) -> u32;
    fn midiOutGetDevCapsW(id: usize, p: *mut u8, n: u32) -> u32;
    fn midiInOpen(out: *mut H, id: u32, target: H, user: H, flags: u32) -> u32;
    fn midiOutOpen(out: *mut H, id: u32, target: H, user: H, flags: u32) -> u32;
    fn midiInClose(h: H) -> u32;
    fn midiOutClose(h: H) -> u32;
    fn midiInPrepareHeader(h: H, p: *mut Header, n: u32) -> u32;
    fn midiOutPrepareHeader(h: H, p: *mut Header, n: u32) -> u32;
    fn midiInUnprepareHeader(h: H, p: *mut Header, n: u32) -> u32;
    fn midiOutUnprepareHeader(h: H, p: *mut Header, n: u32) -> u32;
    fn midiInStart(h: H) -> u32;
    fn midiInAddBuffer(h: H, p: *mut Header, n: u32) -> u32;
    fn midiInReset(h: H) -> u32;
    fn midiOutReset(h: H) -> u32;
    fn midiOutShortMsg(h: H, v: u32) -> u32;
    fn midiOutLongMsg(h: H, p: *mut Header, n: u32) -> u32;
}
static SHORT: AtomicU32 = AtomicU32::new(0);
static RETURNED: AtomicU32 = AtomicU32::new(0);
static SENT: AtomicU32 = AtomicU32::new(0);
unsafe extern "system" fn callback(_: H, msg: u32, _: H, data: H, _: H) {
    match msg {
        0x3c3 => SHORT.store(data as u32, SeqCst),
        0x3c4 => {
            RETURNED.fetch_add(1, SeqCst);
        }
        0x3c9 => {
            SENT.fetch_add(1, SeqCst);
        }
        _ => (),
    }
}
pub(super) unsafe fn test(guest: bool) -> u32 {
    let mut failures = 0;
    let mut check = |tag: &str, ok: bool| {
        record(tag, ok as u32);
        failures += u32::from(!ok)
    };
    unsafe {
        let mut caps = [0u8; 84];
        let p = caps.as_mut_ptr();
        check(
            "midi-invalid",
            midiInGetDevCapsW(65534, p, 76) != 0 && midiOutGetDevCapsW(65534, p, 84) != 0,
        );
        if !guest {
            return failures;
        }
        check(
            "cable-devices",
            midiInGetNumDevs() == 1
                && midiOutGetNumDevs() == 1
                && midiInGetDevCapsW(0, p, 76) == 0
                && caps[8] != 0
                && midiOutGetDevCapsW(0, p, 84) == 0
                && caps[72] == 1,
        );
        let cb = callback as *const () as H;
        let (mut input, mut output) = (0, 0);
        check(
            "cable-open",
            midiInOpen(&mut input, 0, cb, 0, 0x30000) == 0
                && midiOutOpen(&mut output, 0, cb, 0, 0x30000) == 0
                && input != output,
        );
        check("cable-start", midiInStart(input) == 0);
        check(
            "cable-short",
            midiOutShortMsg(output, 0x403c90) == 0 && SHORT.load(SeqCst) == 0x403c90,
        );
        let mut src = [0xf0, 0x7d, 0x34, 0xf7];
        let mut dst = [0u8; 8];
        let mut a = Header::new(&mut src);
        let mut b = Header::new(&mut dst);
        let n = size_of::<Header>() as u32;
        check(
            "cable-unprepared",
            midiOutLongMsg(output, &mut a, n) == 64 && midiInAddBuffer(input, &mut b, n) == 64,
        );
        check(
            "cable-prepare",
            midiInPrepareHeader(input, &mut b, n) == 0
                && midiOutPrepareHeader(output, &mut a, n) == 0,
        );
        check(
            "cable-queue",
            midiInAddBuffer(input, &mut b, n) == 0
                && b.flags == 6
                && midiInUnprepareHeader(input, &mut b, n) == 65
                && midiInClose(input) == 65,
        );
        check(
            "cable-long",
            midiOutLongMsg(output, &mut a, n) == 0
                && a.flags == 3
                && b.flags == 3
                && b.recorded == 4
                && (0..4).all(|i| src[i] == dst[i])
                && RETURNED.load(SeqCst) == 1
                && SENT.load(SeqCst) == 1,
        );
        check(
            "cable-reset",
            midiOutReset(output) == 0
                && midiInAddBuffer(input, &mut b, n) == 0
                && midiInReset(input) == 0
                && b.recorded == 0
                && b.flags == 3
                && RETURNED.load(SeqCst) == 2,
        );
        check(
            "cable-release",
            midiOutUnprepareHeader(output, &mut a, n) == 0
                && midiInUnprepareHeader(input, &mut b, n) == 0
                && midiOutClose(output) == 0
                && midiInClose(input) == 0,
        );
        check(
            "cable-stale",
            midiOutShortMsg(output, 0x403c90) == 5 && midiInStart(input) == 5,
        );
    }
    failures
}
