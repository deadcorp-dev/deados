//! i386 Win32 compatibility probe for ANSI desktop and fixed-function GL calls.
#![no_std]
#![no_main]
type H = usize;
const _: () = assert!(size_of::<H>() == 4);
#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn InterlockedCompareExchange(p: *mut i32, x: i32, old: i32) -> i32;
    fn GetModuleHandleW(p: H) -> H;
    fn GetLastError() -> u32;
    fn ExitProcess(n: u32) -> !;
}
#[link(name = "wininet", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn InternetCanonicalizeUrlA(url: *const u8, out: *mut u8, len: *mut u32, flags: u32) -> i32;
}
#[link(name = "psapi", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn GetModuleInformation(p: H, h: H, info: *mut u32, size: u32) -> i32;
    fn GetModuleFileNameExA(p: H, h: H, path: *mut u8, n: u32) -> u32;
}
#[link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        name: H,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: H,
        menu: H,
        instance: H,
        param: H,
    ) -> H;
    fn GetWindowInfo(h: H, info: *mut u32) -> i32;
    fn GetDC(h: H) -> H;
    fn ReleaseDC(h: H, dc: H) -> i32;
    fn DestroyWindow(h: H) -> i32;
    fn EnumDisplaySettingsA(n: H, i: u32, mode: *mut u32) -> i32;
    fn EnumDisplayDevicesA(n: H, i: u32, device: *mut u32, f: u32) -> i32;
}
#[link(name = "gdi32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn CreateHalftonePalette(dc: H) -> H;
    fn GetPaletteEntries(p: H, first: u32, n: u32, out: *mut u32) -> u32;
    fn DeleteObject(h: H) -> i32;
    fn ChoosePixelFormat(dc: H, p: *const u32) -> i32;
    fn SetPixelFormat(dc: H, index: i32, p: *const u32) -> i32;
}
#[link(
    name = "opengl32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn wglCreateContext(dc: H) -> H;
    fn wglMakeCurrent(dc: H, ctx: H) -> i32;
    fn wglDeleteContext(ctx: H) -> i32;
    fn glFogf(name: u32, f: f32);
    fn glFogi(name: u32, f: i32);
    fn glFogfv(name: u32, p: *const f32);
    fn glNormal3fv(p: *const f32);
    fn glLightModelfv(name: u32, p: *const f32);
    fn glLightf(light: u32, name: u32, value: f32);
    fn glTexGeni(coord: u32, name: u32, mode: i32);
    fn glColorMaterial(face: u32, mode: u32);
    fn glGetError() -> u32;
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let mut value = 9;
        check(
            InterlockedCompareExchange(&mut value, 12, 8) == 9 && value == 9,
            1,
        );
        check(
            InterlockedCompareExchange(&mut value, 12, 9) == 9 && value == 12,
            2,
        );
        let url = b"HTTP://Example.COM/A B/../X Y\0";
        let expected = b"http://example.com/X%20Y\0";
        let mut data = [0u8; 260];
        let mut len = 3;
        check(
            InternetCanonicalizeUrlA(url.as_ptr(), data.as_mut_ptr(), &mut len, 0) == 0
                && GetLastError() == 122
                && len as usize == expected.len(),
            3,
        );
        len = 260;
        check(
            InternetCanonicalizeUrlA(url.as_ptr(), data.as_mut_ptr(), &mut len, 0) != 0
                && len as usize + 1 == expected.len(),
            4,
        );
        for i in 0..expected.len() {
            check(data[i] == expected[i], 5)
        }
        let mut module = [0u32; 3];
        check(
            GetModuleInformation(H::MAX, GetModuleHandleW(0), module.as_mut_ptr(), 12) != 0
                && module[0] != 0
                && module[1] != 0,
            6,
        );
        check(
            GetModuleFileNameExA(H::MAX, 0, data.as_mut_ptr(), 260) > 0,
            7,
        );
        let mut device = [0u32; 106];
        device[0] = 424;
        check(
            EnumDisplayDevicesA(0, 0, device.as_mut_ptr(), 0) != 0 && device[1] != 0,
            8,
        );
        let mut mode = [0u32; 39];
        mode[9] = 156;
        check(
            EnumDisplaySettingsA(0, u32::MAX, mode.as_mut_ptr()) != 0
                && mode[27] > 0
                && mode[28] > 0,
            9,
        );
        let class = [83, 84, 65, 84, 73, 67, 0];
        let h = CreateWindowExW(
            0,
            class.as_ptr(),
            0,
            0x80000000,
            30,
            40,
            120,
            100,
            0,
            0,
            0,
            0,
        );
        check(h != 0, 10);
        let mut info = [0u32; 15];
        info[0] = 60;
        check(
            GetWindowInfo(h, info.as_mut_ptr()) != 0
                && info[3] - info[1] == 120
                && info[9] & 0x80000000 != 0
                && info[14] & 65535 != 0,
            11,
        );
        let dc = GetDC(h);
        let palette = CreateHalftonePalette(dc);
        check(dc != 0 && palette != 0, 12);
        let mut colors = [0u32; 256];
        check(
            GetPaletteEntries(palette, 0, 256, colors.as_mut_ptr()) == 256
                && colors[0] == 0
                && colors[255] == 0xffffff,
            13,
        );
        check(DeleteObject(palette) != 0, 14);
        let mut pfd = [0u32; 10];
        pfd[0] = 40 | 1 << 16;
        pfd[1] = 0x25;
        pfd[2] = 24 << 8;
        let pf = ChoosePixelFormat(dc, pfd.as_ptr());
        check(pf > 0 && SetPixelFormat(dc, pf, pfd.as_ptr()) != 0, 15);
        let ctx = wglCreateContext(dc);
        check(ctx != 0 && wglMakeCurrent(dc, ctx) != 0, 16);
        let v = [0., 0., 1., 1.];
        glNormal3fv(v.as_ptr());
        glTexGeni(0x2000, 0x2500, 0x2401);
        glColorMaterial(0x408, 0x1602);
        glLightf(0x4000, 0x1207, 1.);
        glLightModelfv(0xb53, v.as_ptr());
        glFogfv(0xb66, v.as_ptr());
        glFogi(0xb65, 0x2601);
        glFogf(0xb63, 0.);
        check(glGetError() == 0, 17);
        glFogf(0xb62, -1.);
        check(glGetError() == 0x501 && glGetError() == 0, 18);
        check(wglMakeCurrent(0, 0) != 0 && wglDeleteContext(ctx) != 0, 19);
        check(ReleaseDC(h, dc) != 0 && DestroyWindow(h) != 0, 20);
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memset(p: *mut core::ffi::c_void, v: i32, n: usize) -> *mut core::ffi::c_void {
    for i in 0..n {
        unsafe { p.cast::<u8>().add(i).write_volatile(v as u8) }
    }
    p
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(255) }
}
#[unsafe(no_mangle)]
pub static _fltused: i32 = 0;
