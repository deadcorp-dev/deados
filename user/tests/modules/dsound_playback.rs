//! I386 playback probe. Capture the guest HDA sink to check the stereo waveform.
#![no_std]
#![no_main]
#[link(name = "dsound", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    #[link_ordinal(11)]
    fn DirectSoundCreate8(device: usize, out: *mut usize, outer: usize) -> i32;
}
#[link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn GetDesktopWindow() -> usize;
}
#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn Sleep(n: u32);
    fn ExitProcess(n: u32) -> !;
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
macro_rules! method {
    ($p:expr,$index:expr,$sig:ty) => {{
        let slot = *(($p as *const *const usize).read().add($index));
        core::mem::transmute::<usize, $sig>(slot)
    }};
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let mut device = 0usize;
        check(DirectSoundCreate8(0, &mut device, 0) == 0 && device != 0, 1);
        let cooperate = method!(device, 6, extern "system" fn(usize, usize, u32) -> i32);
        check(cooperate(device, GetDesktopWindow(), 1) == 0, 2);
        // PCM, 48 kHz, stereo. The two DWORD fields occupy two little-endian words each.
        let format = [1u16, 2, 48000, 0, 0xee00, 2, 4, 16, 0];
        let desc = [36u32, 8, 19200, 0, format.as_ptr() as u32, 0, 0, 0, 0];
        let create = method!(
            device,
            3,
            extern "system" fn(usize, *const u32, *mut usize, usize) -> i32
        );
        let mut buffer = 0usize;
        check(
            create(device, desc.as_ptr(), &mut buffer, 0) == 0 && buffer != 0,
            3,
        );
        let lock = method!(
            buffer,
            11,
            extern "system" fn(
                usize,
                u32,
                u32,
                *mut *mut i16,
                *mut u32,
                *mut *mut i16,
                *mut u32,
                u32,
            ) -> i32
        );
        let (mut a, mut b) = (core::ptr::null_mut(), core::ptr::null_mut());
        let (mut an, mut bn) = (0, 0);
        check(
            lock(buffer, 9600, 19200, &mut a, &mut an, &mut b, &mut bn, 0) == 0,
            4,
        );
        check(an == 9600 && bn == 9600 && !a.is_null() && !b.is_null(), 5);
        for p in [a, b] {
            for i in 0..2400 {
                let sample = if i % 96 < 48 { 4096 } else { -4096 };
                p.add(2 * i).write(sample);
                p.add(2 * i + 1).write(-sample);
            }
        }
        let unlock = method!(
            buffer,
            19,
            extern "system" fn(usize, *mut i16, u32, *mut i16, u32) -> i32
        );
        check(unlock(buffer, a, an, b, bn) == 0, 6);
        let play = method!(buffer, 12, extern "system" fn(usize, u32, u32, u32) -> i32);
        check(play(buffer, 0, 0, 1) == 0, 7);
        Sleep(750);
        let stop = method!(buffer, 18, extern "system" fn(usize) -> i32);
        check(stop(buffer) == 0, 8);
        for p in [buffer, device] {
            let release = method!(p, 2, extern "system" fn(usize) -> u32);
            release(p);
        }
        Sleep(80);
        ExitProcess(0)
    }
}
