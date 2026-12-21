//! Explicit QEMU capture probe. Only run with synthetic input.
//! Mode n checks missing capture, x exits with live DMA, r records D:\MIC.WAV.
//! Mode s also requires one sleep discontinuity during event-driven recording.
//! Mode d verifies duplex S3 with 600/1000 Hz input and no scratch drive.
#![no_std]
#![no_main]
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use win32::{
    CloseHandle, CreateEventW, CreateFileW, ExitProcess, FlushFileBuffers, GetCommandLineW, Sleep,
    WaitForSingleObject, WriteFile, audio::*, ole32::*,
};

type Obj = *mut c_void;
unsafe fn table<'a, T>(object: Obj) -> &'a T {
    unsafe { &**object.cast::<*const T>() }
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

const BYTES: usize = 250 * 480 * 4;
static mut WAV: [u8; 44 + BYTES] = [0; 44 + BYTES];

unsafe fn save() {
    unsafe {
        let data = (&raw mut WAV).cast::<u8>();
        for (i, &v) in
            b"RIFF....WAVEfmt \x10\0\0\0\x01\0\x02\0\x80\xbb\0\0\0\xee\x02\0\x04\0\x10\0data"
                .iter()
                .enumerate()
        {
            data.add(i).write(v);
        }
        data.add(4).cast::<u32>().write_unaligned(36 + BYTES as u32);
        data.add(40).cast::<u32>().write_unaligned(BYTES as u32);
        let path = [68, 58, 92, 77, 73, 67, 46, 87, 65, 86, 0];
        let f = CreateFileW(path.as_ptr(), 0x40000000, 0, null(), 1, 0x80, null_mut());
        check(f as isize != -1, 50);
        let mut written = 0;
        check(
            WriteFile(f, data.cast(), 44 + BYTES as u32, &mut written, null_mut()) != 0
                && written == 44 + BYTES as u32,
            51,
        );
        check(FlushFileBuffers(f) != 0, 52);
        check(CloseHandle(f) != 0, 53);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut arg = GetCommandLineW();
        while *arg != 0 && *arg != 32 {
            arg = arg.add(1);
        }
        check(*arg == 32 && *arg.add(1) != 0 && *arg.add(2) == 0, 1);
        let mode = *arg.add(1);
        let duplex = mode == 100;
        let sleep = mode == 115 || duplex;
        check(matches!(mode, 110 | 114 | 120) || sleep, 2);
        check(CoInitializeEx(null_mut(), 0) >= 0, 3);
        let mut en = null_mut();
        check(
            CoCreateInstance(&CLSID_ENUMERATOR, null_mut(), 1, &IID_ENUMERATOR, &mut en) == 0,
            4,
        );
        let e = table::<EnumeratorVtable>(en);
        let mut list = null_mut();
        let mut count = 0;
        check((e.endpoints)(en, 1, 1, &mut list) == 0, 5);
        let l = table::<CollectionVtable>(list);
        check((l.count)(list, &mut count) == 0, 6);
        let mut dev = null_mut();
        let hr = (e.default_endpoint)(en, 1, 1, &mut dev);
        if mode == 110 {
            check(hr as u32 == 0x80070490 && dev.is_null() && count == 0, 7);
            (l.unknown.release)(list);
            (e.unknown.release)(en);
            CoUninitialize();
            ExitProcess(0);
        }
        check(hr == 0 && count == 1, 8);
        let d = table::<DeviceVtable>(dev);
        let mut id = null_mut();
        let mut reopened = null_mut();
        check(
            (d.id)(dev, &mut id) == 0 && (e.device)(en, id, &mut reopened) == 0,
            9,
        );
        CoTaskMemFree(id.cast());
        (d.unknown.release)(reopened);
        (l.unknown.release)(list);
        let mut output = null_mut();
        check((e.default_endpoint)(en, 0, 1, &mut output) == 0, 37);
        (e.unknown.release)(en);
        for pass in 0..2 {
            let mut client = null_mut();
            check(
                (d.activate)(dev, &IID_CLIENT, 1, null_mut(), &mut client) == 0,
                10,
            );
            let c = table::<ClientVtable>(client);
            let mut mix = null_mut();
            check(
                (c.mix)(client, &mut mix) == 0 && (*mix).channels == 2 && (*mix).rate == 48000,
                11,
            );
            let event_mode = pass == 1;
            let flags = if event_mode {
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            } else {
                0
            };
            check(
                (c.initialize)(client, 0, flags, 2_000_000, 0, mix, null()) == 0,
                12,
            );
            let mut other = null_mut();
            check(
                (d.activate)(dev, &IID_CLIENT, 1, null_mut(), &mut other) == 0,
                13,
            );
            check(
                (c.initialize)(other, 0, 0, 0, 0, mix, null()) as u32 == 0x8889000a,
                14,
            );
            (c.unknown.release)(other);
            CoTaskMemFree(mix.cast());
            let mut reader = null_mut();
            check(
                (c.service)(client, &IID_RENDER, &mut reader) as u32 == 0x88890003,
                15,
            );
            check((c.service)(client, &IID_CAPTURE, &mut reader) == 0, 16);
            let mut clock = null_mut();
            check((c.service)(client, &IID_CLOCK, &mut clock) == 0, 38);
            let k = table::<ClockVtable>(clock);
            let mut rate = 0;
            check((k.frequency)(clock, &mut rate) == 0 && rate == 48000, 39);
            let r = table::<CaptureVtable>(reader);
            let mut n = 1;
            let mut data = null_mut();
            let mut status = 0;
            check(
                (r.get)(
                    reader,
                    &mut data,
                    &mut n,
                    &mut status,
                    null_mut(),
                    null_mut(),
                ) == 0x08890001
                    && n == 0,
                17,
            );
            let event = CreateEventW(null(), 0, 0, null());
            if event_mode {
                check((c.start)(client) as u32 == 0x88890014, 18);
                check((c.event)(client, event) == 0, 19);
            }
            check((c.start)(client) == 0, 20);
            if mode == 120 {
                Sleep(150);
                ExitProcess(0);
            }
            check((c.reset)(client) as u32 == 0x88890005, 21);
            // Keep a render stream and its own event live while capturing.
            let mut playback = null_mut();
            let mut writer = null_mut();
            let out_event = CreateEventW(null(), 0, 0, null());
            check(
                (d.activate)(output, &IID_CLIENT, 1, null_mut(), &mut playback) == 0,
                40,
            );
            check((c.mix)(playback, &mut mix) == 0, 41);
            check(
                (c.initialize)(
                    playback,
                    0,
                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                    0,
                    0,
                    mix,
                    null(),
                ) == 0,
                42,
            );
            CoTaskMemFree(mix.cast());
            check(
                (c.event)(playback, out_event) == 0
                    && (c.service)(playback, &IID_RENDER, &mut writer) == 0,
                43,
            );
            let w = table::<RenderVtable>(writer);
            check(
                (w.get)(writer, 4800, &mut data) == 0 && (w.release)(writer, 4800, 2) == 0,
                44,
            );
            check(
                (c.start)(playback) == 0 && WaitForSingleObject(out_event, 1500) == 0,
                45,
            );
            let mut last_time = 0;
            let mut expected = 0;
            let mut gap = false;
            let mut verified = [0u32; 2];
            for i in 0..if event_mode { 250 } else { 3 } {
                let mut next = 0;
                for _ in 0..100 {
                    check((r.next)(reader, &mut next) == 0, 22);
                    if next != 0 {
                        break;
                    }
                    if event_mode {
                        check(WaitForSingleObject(event, 1500) == 0, 23);
                    } else {
                        Sleep(5);
                    }
                }
                check(
                    next == 480 && (c.padding)(client, &mut n) == 0 && n == next,
                    24,
                );
                let mut pos = 0;
                let mut stamp = 0;
                check(
                    (r.get)(reader, &mut data, &mut n, &mut status, &mut pos, &mut stamp) == 0
                        && n == next
                        && !data.is_null(),
                    25,
                );
                if sleep && event_mode && status == 1 {
                    check(!gap && pos >= expected && stamp > last_time, 49);
                    gap = true;
                } else {
                    check(status == 0, 57);
                    check(pos == expected, 26);
                    check(stamp >= last_time, 58);
                }
                expected = pos + 480;
                last_time = stamp;
                if i == 0 {
                    check(
                        (r.get)(
                            reader,
                            &mut data,
                            &mut n,
                            &mut status,
                            null_mut(),
                            null_mut(),
                        ) as u32
                            == 0x88890007,
                        27,
                    );
                    check((r.release)(reader, 1) as u32 == 0x88890009, 28);
                    check((r.release)(reader, 0) == 0, 29);
                    check(
                        (r.get)(reader, &mut data, &mut n, &mut status, &mut pos, null_mut()) == 0
                            && pos == 0
                            && n == 480,
                        30,
                    );
                }
                if event_mode && duplex {
                    // Check both sides of the discontinuity using complete
                    // 10 ms packets, allowing partial periods at startup.
                    let mut valid = true;
                    for (ch, cycles) in [6u32, 10].into_iter().enumerate() {
                        let mut crossings = 0u32;
                        let mut last = 0;
                        for frame in 0..480 {
                            let v = data.cast::<i16>().add(frame * 2 + ch).read_unaligned();
                            crossings += u32::from(last <= 0 && v > 20);
                            last = v;
                        }
                        valid &= crossings.abs_diff(cycles) <= 1;
                    }
                    // Require continued consumption on this same playback
                    // client. Keep its DMA queue full across the handoff.
                    let mut padding = 0;
                    check(
                        (c.padding)(playback, &mut padding) == 0 && padding <= 4800,
                        54,
                    );
                    if padding < 4800 {
                        let frames = 4800 - padding;
                        let mut out = null_mut();
                        check(
                            (w.get)(writer, frames, &mut out) == 0
                                && (w.release)(writer, frames, 2) == 0,
                            55,
                        );
                        verified[usize::from(gap)] += u32::from(valid);
                    }
                } else if event_mode {
                    let dst = (&raw mut WAV).cast::<u8>().add(44 + i * 1920);
                    for j in 0..1920 {
                        dst.add(j).write_volatile(data.add(j).read());
                    }
                }
                check(
                    (r.release)(reader, n) == 0 && (r.release)(reader, 0) as u32 == 0x88890007,
                    31,
                );
            }
            check(gap == (sleep && event_mode), 50);
            if event_mode && duplex {
                check(verified[0] >= 10 && verified[1] >= 10, 56);
            }
            (w.unknown.release)(writer);
            (c.unknown.release)(playback);
            CloseHandle(out_event);
            check((c.stop)(client) == 0, 32);
            let mut frozen = 0;
            let mut stamp = 0;
            check(
                (k.position)(clock, &mut frozen, &mut stamp) == 0 && frozen > 0 && stamp > 0,
                46,
            );
            Sleep(25);
            let mut position = 0;
            check(
                (k.position)(clock, &mut position, null_mut()) == 0 && position == frozen,
                47,
            );
            check(
                (c.reset)(client) == 0
                    && (k.position)(clock, &mut position, null_mut()) == 0
                    && position == 0,
                48,
            );
            (k.unknown.release)(clock);
            check((r.next)(reader, &mut n) == 0 && n == 0, 33);
            check((c.start)(client) == 0, 34);
            Sleep(320);
            check(
                (r.get)(
                    reader,
                    &mut data,
                    &mut n,
                    &mut status,
                    null_mut(),
                    null_mut(),
                ) == 0
                    && status & 1 == 1,
                35,
            );
            check((r.release)(reader, n) == 0, 36);
            (c.unknown.release)(client);
            (r.unknown.release)(reader);
            CloseHandle(event);
        }
        (d.unknown.release)(dev);
        (d.unknown.release)(output);
        CoUninitialize();
        if !duplex {
            save();
        }
        ExitProcess(0);
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
