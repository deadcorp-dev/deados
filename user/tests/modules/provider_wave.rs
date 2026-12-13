//! Playback lifecycle with silent data on Windows. The disposable guest
//! requests a square wave so the captured sink can be checked independently.
use super::{H, SleepEx, record};
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};
#[repr(C)]
struct Header {
    data: *mut i16,
    bytes: u32,
    recorded: u32,
    user: H,
    flags: u32,
    loops: u32,
    next: H,
    reserved: H,
}
#[link(name = "winmm", kind = "raw-dylib")]
unsafe extern "system" {
    fn waveInGetNumDevs() -> u32;
    fn waveOutGetNumDevs() -> u32;
    fn waveOutOpen(h: *mut H, id: u32, format: *const u16, callback: H, user: H, flags: u32)
    -> u32;
    fn waveOutClose(h: H) -> u32;
    fn waveOutPause(h: H) -> u32;
    fn waveOutRestart(h: H) -> u32;
    fn waveOutReset(h: H) -> u32;
    fn waveOutPrepareHeader(h: H, p: *mut Header, size: u32) -> u32;
    fn waveOutUnprepareHeader(h: H, p: *mut Header, size: u32) -> u32;
    fn waveOutWrite(h: H, p: *mut Header, size: u32) -> u32;
}
static COMPLETE: AtomicU32 = AtomicU32::new(0);
unsafe extern "system" fn callback(_: H, message: u32, user: H, p: H, _: H) {
    if message == 0x3bd && p != 0 && user == 123 {
        COMPLETE.fetch_add(1, SeqCst);
    }
}
pub(super) unsafe fn test(tone: bool) -> u32 {
    let mut failures = 0;
    let mut check = |tag: &str, ok: bool| {
        record(tag, ok as u32);
        failures += u32::from(!ok)
    };
    unsafe {
        let mut h = 0;
        let format = [1u16, 2, 48000, 0, 60928, 2, 4, 16, 0];
        let f = format.as_ptr();
        check(
            "wave-query",
            waveOutGetNumDevs() > 0
                && waveOutOpen(core::ptr::null_mut(), u32::MAX, f, 0, 0, 1) == 0,
        );
        if tone {
            check("render-only", waveInGetNumDevs() == 0)
        } else {
            let _ = waveInGetNumDevs();
        }
        let opened = waveOutOpen(
            &mut h,
            u32::MAX,
            f,
            callback as *const () as H,
            123,
            0x30000,
        );
        check("wave-open", opened == 0 && h != 0);
        if opened == 0 {
            let mut data = [0i16; 9600];
            if tone {
                for (i, x) in data.iter_mut().enumerate() {
                    *x = if i % 96 < 48 { 2304 } else { -2304 }
                }
            }
            let mut hdr = Header {
                data: data.as_mut_ptr(),
                bytes: 19200,
                recorded: 0,
                user: 0,
                flags: 0,
                loops: 0,
                next: 0,
                reserved: 0,
            };
            let p = &raw mut hdr;
            let n = size_of::<Header>() as u32;
            check(
                "wave-prepare",
                waveOutPrepareHeader(h, p, n) == 0 && hdr.flags & 2 != 0,
            );
            check(
                "wave-pause",
                waveOutPause(h) == 0 && waveOutWrite(h, p, n) == 0 && hdr.flags & 16 != 0,
            );
            check(
                "wave-busy",
                waveOutUnprepareHeader(h, p, n) == 33 && waveOutClose(h) == 33,
            );
            check("wave-restart", waveOutRestart(h) == 0);
            for _ in 0..500 {
                if COMPLETE.load(SeqCst) != 0 {
                    break;
                }
                SleepEx(10, 0);
            }
            check(
                "wave-done",
                COMPLETE.load(SeqCst) == 1 && hdr.flags & 17 == 1,
            );
            check(
                "wave-reset",
                waveOutPause(h) == 0
                    && waveOutWrite(h, p, n) == 0
                    && waveOutReset(h) == 0
                    && hdr.flags & 17 == 1,
            );
            check(
                "wave-return",
                waveOutUnprepareHeader(h, p, n) == 0 && hdr.flags & 2 == 0,
            );
            check("wave-close", waveOutClose(h) == 0);
        }
    }
    failures
}
