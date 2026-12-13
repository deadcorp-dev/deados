//! Default render endpoint, packet order, flow control, restart and lifetime.
//! Silent by default. Use p for 48 kHz PCM, r for 44.1 kHz PCM converted
//! to the device rate or s for the same conversion with silent packets.
#![no_std]
#![no_main]
use core::sync::atomic::{AtomicBool, Ordering};
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::{
    CloseHandle, CreateEventW, CreateThread, ExitProcess, GetCommandLineW, GetExitCodeThread, Sleep,
    WaitForSingleObject, audio::*, ole32::*,
};

// Both threads use the MTA. The caller retains the clock until join and
// keeps GetBuffer/ReleaseBuffer on the render thread throughout.
static DONE: AtomicBool = AtomicBool::new(false);
unsafe extern "system" fn observe(clock: *mut c_void) -> u32 {
    unsafe {
        if CoInitializeEx(null_mut(), 0) < 0 {
            return 1;
        }
        let k = table::<ClockVtable>(clock);
        let mut last = 0;
        let mut result = 0;
        while !DONE.load(Ordering::Acquire) {
            let mut now = 0;
            if (k.position)(clock, &mut now, null_mut()) < 0 || now < last {
                result = 2;
                break;
            }
            last = now;
            Sleep(2);
        }
        CoUninitialize();
        if last == 0 { 3 } else { result }
    }
}
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn table<'a, T>(object: *mut c_void) -> &'a T {
    unsafe { &**object.cast::<*const T>() }
}
unsafe fn mode() -> u16 {
    unsafe {
        let mut p = GetCommandLineW();
        while *p != 0 {
            if *p == 32 && *p.add(1) != 0 && *p.add(2) == 0 {
                return *p.add(1);
            }
            p = p.add(1);
        }
        0
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mode = mode();
        let play = matches!(mode, 112 | 114);
        let convert = matches!(mode, 114 | 115);
        let rate = if convert { 44100u32 } else { 48000 };
        let total = rate * 5 / 2;
        let flags = if convert {
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
        } else {
            0
        };
        require(CoInitializeEx(null_mut(), 0) >= 0, 1);
        let mut en = null_mut();
        require(
            CoCreateInstance(&CLSID_ENUMERATOR, null_mut(), 1, &IID_ENUMERATOR, &mut en) == 0
                && !en.is_null(),
            2,
        );
        let e = table::<EnumeratorVtable>(en);
        let mut dev = null_mut();
        require(
            (e.default_endpoint)(en, 0, 1, &mut dev) == 0 && !dev.is_null(),
            3,
        );
        let d = table::<DeviceVtable>(dev);
        let mut state = 0;
        require((d.state)(dev, &mut state) == 0 && state == 1, 4);
        let mut collection = null_mut();
        require(
            (e.endpoints)(en, 0, 1, &mut collection) == 0 && !collection.is_null(),
            28,
        );
        let list = table::<CollectionVtable>(collection);
        let mut items = 0;
        require((list.count)(collection, &mut items) == 0 && items > 0, 29);
        let mut entry = null_mut();
        require(
            (list.item)(collection, items, &mut entry) as u32 == 0x80070057,
            30,
        );
        require(
            (list.item)(collection, 0, &mut entry) == 0 && !entry.is_null(),
            31,
        );
        (list.unknown.release)(collection);
        let first = table::<DeviceVtable>(entry);
        let mut name = null_mut();
        require(
            (first.id)(entry, &mut name) == 0 && !name.is_null() && *name != 0,
            32,
        );
        (first.unknown.release)(entry);
        let mut reopened = null_mut();
        require(
            (e.device)(en, name, &mut reopened) == 0 && !reopened.is_null(),
            33,
        );
        let other = table::<DeviceVtable>(reopened);
        let mut id = null_mut();
        require(
            (other.id)(reopened, &mut id) == 0 && !id.is_null() && id != name,
            34,
        );
        let mut i = 0;
        while i < 1024 && *id.add(i) != 0 && *id.add(i) == *name.add(i) {
            i += 1;
        }
        require(i < 1024 && *id.add(i) == 0 && *name.add(i) == 0, 35);
        // Change a digit to test a stale endpoint separately from a malformed ID.
        let mut n = i;
        while n > 0 {
            n -= 1;
            if (48..=57).contains(&*id.add(n)) {
                break;
            }
        }
        require((48..=57).contains(&*id.add(n)), 38);
        *id.add(n) = 48 + (*id.add(n) - 48 + 1) % 10;
        let mut stale = null_mut();
        require((e.device)(en, id, &mut stale) as u32 == 0x80070490, 39);
        CoTaskMemFree(id.cast());
        CoTaskMemFree(name.cast());
        (other.unknown.release)(reopened);
        let missing = [88u16, 0];
        require(
            (e.device)(en, missing.as_ptr(), &mut reopened) as u32 == 0x80070057,
            36,
        );
        require(
            (e.endpoints)(en, 3, 1, &mut collection) as u32 == 0x80070057,
            37,
        );
        require(
            (e.endpoints)(en, 0, 0, &mut collection) as u32 == 0x80070057,
            40,
        );
        require(
            (e.endpoints)(en, 0, 16, &mut collection) as u32 == 0x80070057,
            41,
        );
        require(
            (e.device)(en, null(), &mut reopened) as u32 == 0x80004003,
            42,
        );
        for pass in 0..2 {
            let mut client = null_mut();
            require(
                (d.activate)(dev, &IID_CLIENT, 1, null_mut(), &mut client) == 0
                    && !client.is_null(),
                5,
            );
            let c = table::<ClientVtable>(client);
            let mut size = 0;
            require((c.size)(client, &mut size) as u32 == 0x88890001, 6);
            let mut mix = null_mut();
            require((c.mix)(client, &mut mix) == 0 && !mix.is_null(), 7);
            let mut closest = null_mut();
            require(
                (c.supported)(client, 0, mix, &mut closest) == 0 && closest.is_null(),
                8,
            );
            let pcm = WaveFormat {
                tag: 1,
                channels: 2,
                rate,
                bytes_per_second: rate * 4,
                block: 4,
                bits: 16,
                extra: 0,
            };
            let format = if play || convert {
                &pcm as *const WaveFormat
            } else {
                mix
            };
            // Exercise a one-second render queue and reacquire a shorter
            // queue on the next client after all references are released.
            let flags = if pass == 0 {
                flags
            } else {
                flags | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            };
            let duration = if pass == 0 { 10_000_000 } else { 2_000_000 };
            require(
                (c.initialize)(client, 0, flags, duration, 0, format, null()) == 0,
                9,
            );
            CoTaskMemFree(mix.cast());
            require((c.size)(client, &mut size) == 0 && size >= 480, 10);
            let mut render = null_mut();
            require(
                (c.service)(client, &IID_RENDER, &mut render) == 0 && !render.is_null(),
                11,
            );
            let r = table::<RenderVtable>(render);
            let mut clock = null_mut();
            require(
                (c.service)(client, &IID_CLOCK, &mut clock) == 0 && !clock.is_null(),
                43,
            );
            let k = table::<ClockVtable>(clock);
            let mut frequency = 0;
            let mut characteristics = 0;
            let mut position = u64::MAX;
            require(
                (k.frequency)(clock, &mut frequency) == 0 && frequency > 0,
                44,
            );
            require((k.characteristics)(clock, &mut characteristics) == 0, 45);
            require(
                (k.position)(clock, null_mut(), null_mut()) as u32 == 0x80004003,
                46,
            );
            require(
                (k.position)(clock, &mut position, null_mut()) >= 0 && position == 0,
                47,
            );
            let mut p = null_mut();
            require((r.get)(render, size + 1, &mut p) as u32 == 0x88890006, 12);
            require((r.get)(render, 480, &mut p) == 0 && !p.is_null(), 13);
            let mut duplicate = null_mut();
            require(
                (r.get)(render, 480, &mut duplicate) as u32 == 0x88890007,
                14,
            );
            require((r.release)(render, 0, 0) == 0, 15);
            require(
                (r.get)(render, 480, &mut p) == 0 && (r.release)(render, 480, 2) == 0,
                16,
            );
            let mut pad = 0;
            require((c.padding)(client, &mut pad) == 0 && pad == 480, 17);
            require(
                (c.reset)(client) >= 0 && (c.padding)(client, &mut pad) == 0 && pad == 0,
                18,
            );
            if pass == 0 {
                let observer = CreateThread(null(), 0, Some(observe), clock, 0, null_mut());
                require(!observer.is_null(), 52);
                let mut sent = 0u32;
                let mut running = false;
                for _ in 0..1000 {
                    require((c.padding)(client, &mut pad) == 0 && pad <= size, 19);
                    if sent == total && pad == 0 {
                        break;
                    }
                    let count = (size - pad).min(total - sent);
                    if count > 0 {
                        require((r.get)(render, count, &mut p) == 0 && !p.is_null(), 20);
                        if play {
                            for i in 0..count {
                                let frame = p.cast::<[i16; 2]>().add(i as usize);
                                let n = ((sent + i) * 480 / (rate / 100)) as i32;
                                let mut sample = [
                                    ((20 - ((n + 20) % 80 - 40).abs()) * 80) as i16,
                                    ((12 - ((n + 12) % 48 - 24).abs()) * 120) as i16,
                                ];
                                // Change channels after a second, cross the DMA wrap, then
                                // leave a short silent tail for capture latency.
                                if n >= 48000 {
                                    sample.swap(0, 1);
                                }
                                if n >= 115200 {
                                    sample = [0; 2];
                                }
                                frame.write_unaligned(sample);
                            }
                        }
                        require(
                            (r.release)(render, count, if play { 0 } else { 2 }) == 0,
                            21,
                        );
                        sent += count;
                    }
                    if !running {
                        require((c.start)(client) == 0, 22);
                        require((c.reset)(client) as u32 == 0x88890005, 23);
                        require((c.stop)(client) == 0 && (c.stop)(client) == 1, 24);
                        require((k.position)(clock, &mut position, null_mut()) >= 0, 48);
                        Sleep(20);
                        let mut frozen = 0;
                        require(
                            (k.position)(clock, &mut frozen, null_mut()) >= 0 && frozen == position,
                            49,
                        );
                        require((c.start)(client) == 0, 25);
                        running = true;
                    }
                    Sleep(10);
                }
                DONE.store(true, Ordering::Release);
                let mut status = 99;
                require(
                    WaitForSingleObject(observer, 5000) == 0
                        && GetExitCodeThread(observer, &mut status) != 0
                        && status == 0,
                    53,
                );
                CloseHandle(observer);
                require(sent == total && pad == 0, 26);
                let mut stamp = 0;
                let mut end = 0;
                require(
                    (k.position)(clock, &mut end, &mut stamp) >= 0
                        && stamp > 0
                        && end > position
                        && end >= frequency * 2
                        && end < frequency * 3,
                    50,
                );
                require((c.stop)(client) == 0 && (c.reset)(client) >= 0, 27);
                require(
                    (k.position)(clock, &mut end, null_mut()) >= 0 && end == 0,
                    51,
                );
            } else {
                // A new event stream needs a registered handle before Start.
                require((c.start)(client) as u32 == 0x88890014, 54);
                let event = CreateEventW(null(), 0, 0, null());
                require(!event.is_null() && (c.event)(client, event) == 0, 55);
                require(WaitForSingleObject(event, 0) == 258, 56);
                require((r.get)(render, size, &mut p) == 0, 57);
                require((r.release)(render, size, 2) == 0, 58);
                require((c.start)(client) == 0, 59);
                require(WaitForSingleObject(event, 2000) == 0, 60);
                require(WaitForSingleObject(event, 2000) == 0, 61);
                require((c.padding)(client, &mut pad) == 0 && pad < size, 62);
                require((c.stop)(client) == 0 && (c.reset)(client) >= 0, 63);
                (k.unknown.release)(clock);
                (r.unknown.release)(render);
                (c.unknown.release)(client);
                require(CloseHandle(event) != 0, 64);
                continue;
            }
            (k.unknown.release)(clock);
            (r.unknown.release)(render);
            (c.unknown.release)(client);
        }
        (d.unknown.release)(dev);
        (e.unknown.release)(en);
        CoUninitialize();
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    output: *mut c_void,
    input: *const c_void,
    count: usize,
) -> *mut c_void {
    let dest = output.cast::<u8>();
    let source = input.cast::<u8>();
    for index in 0..count {
        unsafe {
            dest.add(index)
                .write_volatile(source.add(index).read_volatile())
        };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(output: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let dest = output.cast::<u8>();
    for index in 0..count {
        unsafe { dest.add(index).write_volatile(value as u8) };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let left = left.cast::<u8>();
    let right = right.cast::<u8>();
    for index in 0..count {
        let left = unsafe { left.add(index).read_volatile() };
        let right = unsafe { right.add(index).read_volatile() };
        if left != right {
            return i32::from(left) - i32::from(right);
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
