//! Lit display list replay with an updated immutable texture.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
const TEX: u32 = 0xde1;
const RGBA: u32 = 0x1908;
const UBYTE: u32 = 0x1401;

#[unsafe(no_mangle)]
static _fltused: i32 = 0;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(255) }
}

// Single-threaded paint requests. Take the work before any reentrant
// message dispatch and publish the result only after EndPaint.
static mut DRAW: Option<(Handle, u32)> = None;
static mut PRESENTED: bool = false;

unsafe extern "system" fn window_proc(w: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if message == 0x14 {
            return 1;
        }
        if message == 0xf
            && let Some((dc, list)) = (*(&raw mut DRAW)).take()
        {
            let mut paint = PaintStruct::new();
            if !BeginPaint(w, &mut paint).is_null() {
                glClear(0x4100);
                glListBase(list.wrapping_sub(1));
                glCallLists(1, UBYTE, [1u8].as_ptr());
                let ok = glGetError() == 0 && SwapBuffers(dc) != 0;
                PRESENTED = EndPaint(w, &paint) != 0 && ok;
            }
            return 0;
        }
        DefWindowProcW(w, message, wp, lp)
    }
}

unsafe fn present(w: Handle, dc: Handle, list: u32) -> bool {
    unsafe {
        PRESENTED = false;
        DRAW = Some((dc, list));
        InvalidateRect(w, null(), 0);
        UpdateWindow(w);
        DRAW = None;
        PRESENTED
    }
}

// An offset selects a list that writes its own identifying base. This
// makes offset decoding and late name lookup visible without a draw.
unsafe fn list_calls(mut check: impl FnMut(&str, bool)) {
    unsafe {
        let get = |name| {
            let mut value = -1;
            glGetIntegerv(name, &mut value);
            value as u32
        };
        let base = || get(0xb32);
        check(
            "list_initial",
            base() == 0 && get(0xb30) == 0 && get(0xb33) == 0 && get(0xb31) >= 64,
        );
        let first = glGenLists(10);
        let define = |i, value| {
            glNewList(first + i, 0x1300);
            glListBase(value);
            glEndList();
        };
        define(1, first + 4);
        define(2, 222);
        define(6, 666);
        let mut select = |name, kind, add: u32, bytes: &[u8]| {
            glListBase((first + 2).wrapping_sub(add));
            glCallLists(1, kind, bytes.as_ptr());
            check(name, base() == 222 && glGetError() == 0);
        };
        select("list_byte", 0x1400, u32::MAX, &[0xff]);
        select("list_ubyte", UBYTE, 255, &[0xff]);
        select("list_short", 0x1402, -3i32 as u32, &(-3i16).to_ne_bytes());
        select("list_ushort", 0x1403, 65534, &65534u16.to_ne_bytes());
        select("list_int", 0x1404, -7i32 as u32, &(-7i32).to_ne_bytes());
        select("list_uint", 0x1405, u32::MAX, &u32::MAX.to_ne_bytes());
        select("list_float", 0x1406, 2, &2.875f32.to_ne_bytes());
        select("list_2bytes", 0x1407, 0x1201, &[0x12, 1]);
        select("list_3bytes", 0x1408, 0x123401, &[0x12, 0x34, 1]);
        select("list_4bytes", 0x1409, 0x12345601, &[0x12, 0x34, 0x56, 1]);
        glListBase(first + 3);
        glCallLists(1, 0x1406, (-1.875f32).to_ne_bytes().as_ptr());
        let negative = base();
        check(
            if negative == 222 {
                "list_truncate"
            } else {
                "list_floor"
            },
            (negative == 222 || negative == first + 4) && glGetError() == 0,
        );

        glListBase(0xffff_fffd);
        let mut d = 0.;
        glGetDoublev(0xb32, &mut d);
        check("list_high", base() == 0xffff_fffd && d == 4294967293.);
        glListBase(first);
        let mut ids = [1u8, 2];
        glNewList(first + 8, 0x1300);
        check(
            "list_record",
            get(0xb33) == first + 8 && get(0xb30) == 0x1300,
        );
        glCallLists(2, UBYTE, ids.as_ptr());
        glEndList();
        ids.fill(6);
        check(
            "list_deferred",
            base() == first && get(0xb33) == 0 && get(0xb30) == 0,
        );
        glCallList(first + 8);
        check("list_fixed_base", base() == 222);
        glListBase(first);
        glCallLists(1, UBYTE, ids.as_ptr());
        check("list_changed_source", base() == 666);
        define(2, 333);
        glListBase(first);
        glCallList(first + 8);
        check("list_redefine", base() == 333);
        glDeleteLists(first + 2, 1);
        glListBase(first);
        glCallList(first + 8);
        check("list_delete", base() == first + 4);
        glListBase(first + 4);
        glCallList(first + 8);
        check("list_rebase", base() == 666 && glGetError() == 0);

        glListBase(0);
        glCallLists(1, UBYTE, [0u8].as_ptr());
        glCallLists(0, 0x140a, null());
        check("list_empty", base() == 0 && glGetError() == 0);
        glCallList(0);
        check("list_zero", glGetError() == 0x501);
        glCallLists(-1, UBYTE, null());
        check("list_bad_count", glGetError() == 0x501);
        glNewList(first + 9, 0x1300);
        glCallLists(1, 0x140a, [0u8; 8].as_ptr());
        glEndList();
        check("list_error_deferred", glGetError() == 0);
        glCallList(first + 9);
        check("list_bad_type", glGetError() == 0x500);
        glBegin(4);
        glListBase(123);
        glEnd();
        check("list_bad_begin", glGetError() == 0x502 && base() == 0);
        glDeleteLists(first, 10);
        check(
            "list_release",
            glIsList(first + 8) == 0 && glGetError() == 0,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let mut failures = 0;
    let mut check = |label: &str, ok: bool| {
        let mut line = [0; 48];
        let n = label.len();
        line[..n].copy_from_slice(label.as_bytes());
        line[n] = b'=';
        line[n + 1] = b'0' + ok as u8;
        line[n + 2] = 10;
        unsafe {
            OutputDebugStringA(line.as_ptr());
            WriteFile(
                GetStdHandle(-11i32 as u32),
                line.as_ptr().cast(),
                (n + 3) as u32,
                &mut 0,
                null_mut(),
            );
        }
        failures += u32::from(!ok);
    };
    unsafe {
        let class = [71u16, 76, 76, 73, 83, 84, 83, 0];
        let wc = WndClassW {
            procedure: Some(window_proc),
            instance: GetModuleHandleW(null()),
            class_name: class.as_ptr(),
            ..Default::default()
        };
        check("list_class", RegisterClassW(&wc) != 0);
        let w = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0x96000000,
            200,
            200,
            64,
            64,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        check("window", !w.is_null());
        let dc = GetDC(w);
        let fmt = PixelFormatDescriptor {
            size: 40,
            version: 1,
            flags: 0x25,
            color_bits: 24,
            depth_bits: 24,
            ..Default::default()
        };
        let i = ChoosePixelFormat(dc, &fmt);
        check("format", i > 0 && SetPixelFormat(dc, i, &fmt) != 0);
        let ctx = wglCreateContext(dc);
        let ok = !ctx.is_null() && wglMakeCurrent(dc, ctx) != 0;
        check("context", ok);
        if !ok {
            ExitProcess(254)
        }
        glViewport(0, 0, 64, 64);
        list_calls(&mut check);
        macro_rules! proc {
            ($name:ident, $($sig:tt)+)=>{
                let address=wglGetProcAddress(concat!(stringify!($name),"\0").as_ptr());
                if address<4||address==usize::MAX{check(stringify!($name),false);ExitProcess(253)}
                #[allow(non_snake_case)]
                let $name=core::mem::transmute::<usize,unsafe extern "system" fn $($sig)+>(address);
            }
        }
        const RED: [u8; 4] = [255, 0, 0, 255];
        const GREEN: [u8; 4] = [0, 255, 0, 255];

        proc!(glCreateTextures, (u32, i32, *mut u32));
        proc!(glBindTextureUnit, (u32, u32));
        proc!(glTextureStorage2D, (u32, i32, u32, i32, i32));
        proc!(glTextureParameteri, (u32, u32, i32));
        proc!(
            glTextureSubImage2D,
            (u32, i32, i32, i32, i32, i32, u32, u32, *const u8)
        );
        let mut name = 0;
        glCreateTextures(TEX, 1, &mut name);
        glTextureStorage2D(name, 1, 0x8058, 2, 1);
        glTextureParameteri(name, 0x2800, 0x2600);
        glTextureParameteri(name, 0x2801, 0x2600);
        glTextureSubImage2D(name, 0, 0, 0, 2, 1, RGBA, UBYTE, [RED, RED].as_ptr().cast());
        glBindTextureUnit(0, name);
        check("list_texture", name != 0 && glGetError() == 0);
        for cap in [TEX, 0xb71, 0xb50, 0x4000, 0xba1, 0xb44] {
            glEnable(cap);
        }
        glLightfv(0x4000, 0x1203, [0., 0., 1., 0.].as_ptr());
        let list = glGenLists(1);
        glNewList(list, 0x1300);
        glMaterialfv(0x408, 0x1602, [1.; 4].as_ptr());
        glShadeModel(0x1d01);
        glNormal3f(0., 0., 1.);
        glBegin(7);
        for [x, y] in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]] {
            glTexCoord2f(0.5 + 0.5 * x, 0.5 + 0.5 * y);
            glVertex3f(x, y, 0.);
        }
        glEnd();
        glEndList();
        check("list_definition", list != 0 && glGetError() == 0);
        glClearColor(0., 0., 0., 1.);
        check("list_first", present(w, dc, list));
        Sleep(100);
        check(
            "list_original",
            GetPixel(dc, 12, 16) == 0xff && GetPixel(dc, 48, 16) == 0xff,
        );
        glTextureSubImage2D(name, 0, 1, 0, 1, 1, RGBA, UBYTE, GREEN.as_ptr());
        check("present", present(w, dc, list));
        Sleep(500);
        check(
            "list_changed",
            GetPixel(dc, 12, 16) == 0xff && GetPixel(dc, 48, 16) == 0xff00,
        );
        // Force a buffered draw and read it independently of scanout.
        glClear(0x4100);
        glCallList(list);
        static mut FRAME: [[u8; 4]; 4096] = [[0; 4]; 4096];
        // The probe runs on one thread and owns this readback array.
        let pixels = &mut *(&raw mut FRAME);
        glReadPixels(0, 0, 64, 64, RGBA, UBYTE, pixels.as_mut_ptr().cast());
        check(
            "list_colors",
            pixels
                .iter()
                .enumerate()
                .all(|(i, p)| p[..3] == if i % 64 < 32 { RED } else { GREEN }[..3])
                && glGetError() == 0,
        );
        // Keep the resident geometry while changing the light index
        // and the constant and diffuse products of its vertex program.
        glDisable(0x4000);
        glEnable(0x4007);
        glLightModelfv(0xb53, [0., 0., 0., 1.].as_ptr());
        glLightfv(0x4007, 0x1200, [0.2, 0.2, 0., 1.].as_ptr());
        glLightfv(0x4007, 0x1203, [3., 0., 4., 0.].as_ptr());
        glLightfv(0x4007, 0x1201, [0.25, 0.5, 0., 1.].as_ptr());
        glMaterialfv(0x404, 0x1600, [0.2, 0.2, 0., 1.].as_ptr());
        let mut relight = |red: u8, green: u8| {
            glClear(0x4100);
            glCallList(list);
            glReadPixels(0, 0, 64, 64, RGBA, UBYTE, pixels.as_mut_ptr().cast());
            pixels.iter().enumerate().all(|(i, p)| {
                p[..3]
                    == if i % 64 < 32 {
                        [red, 0, 0]
                    } else {
                        [0, green, 0]
                    }
            }) && glGetError() == 0
        };
        check("list_relight", relight(153, 204));
        glLightfv(0x4000, 0x1201, [0.2, 0., 0., 1.].as_ptr());
        glEnable(0x4000);
        check("list_two_lights", relight(204, 204));
        glDisable(0x4000);
        check("list_relight_again", relight(153, 204));
        // Global and per-light ambient plus emission give (0.6, 0.6).
        // Light zero pushes red above one before the negative products.
        // Light one only faces the normal after reversing the Z axis.
        for (i, (direction, red, green)) in [
            ([0., 0., 1., 0.], 0.8, 0.),
            ([0., 0., -1., 0.], 0.2, 0.4),
            ([4., 0., 3., 0.], -1., -0.5),
            ([0., 3., 4., 0.], -0.25, -0.25),
            ([-4., 0., 3., 0.], 0., 0.5),
            ([0., -3., 4., 0.], 0., -0.25),
            ([1., 0., 0., 0.], 1., 1.),
        ]
        .into_iter()
        .enumerate()
        {
            let light = 0x4000 + i as u32;
            glEnable(light);
            glLightfv(light, 0x1203, direction.as_ptr());
            glLightfv(light, 0x1201, [red, green, 0., 1.].as_ptr());
        }
        glLightfv(0x4006, 0x1200, [0.2, 0.2, 0., 1.].as_ptr());
        check("list_eight_lights", relight(204, 153));
        check("list_eight_swap", present(w, dc, list));
        Sleep(100);
        check(
            "list_eight_scanout",
            GetPixel(dc, 12, 16) == 0xcc && GetPixel(dc, 48, 16) == 0x9900,
        );
        glScalef(1., 1., -1.);
        check("list_flip_normal", relight(204, 255));
        glLoadIdentity();
        // One positional source requires the general vertex equations.
        glLightfv(0x4001, 0x1203, [0., 0., -1., 1.].as_ptr());
        check("list_point", relight(204, 153));
        glLightfv(0x4001, 0x1203, [0., 0., -1., 0.].as_ptr());
        check("list_eight_again", relight(204, 153));
        // Two separate quads share one submission. The middle offset
        // selects an undefined name, so it must have no effect on either.
        let pair = glGenLists(5);
        for (i, left, u) in [(1, -1., 0.25), (3, 0., 0.75)] {
            glNewList(pair + i, 0x1300);
            glMaterialfv(0x408, 0x1602, [1.; 4].as_ptr());
            glShadeModel(0x1d01);
            glNormal3f(0., 0., 1.);
            glBegin(7);
            for (x, y) in [(left, -1.), (left + 1., -1.), (left + 1., 1.), (left, 1.)] {
                glTexCoord2f(u, 0.5);
                glVertex3f(x, y, 0.);
            }
            glEnd();
            glEndList();
        }
        glDeleteLists(pair + 2, 1);
        let mut halves = |green: u8| {
            glReadPixels(0, 0, 64, 64, RGBA, UBYTE, pixels.as_mut_ptr().cast());
            pixels.iter().enumerate().all(|(i, p)| {
                p[..3]
                    == if i % 64 < 32 {
                        [204, 0, 0]
                    } else {
                        [0, green, 0]
                    }
            }) && glGetError() == 0
        };
        glClear(0x4100);
        glNewList(pair + 4, 0x1301);
        let mut mode = 0;
        glGetIntegerv(0xb30, &mut mode);
        glListBase(pair);
        glCallLists(3, UBYTE, [1u8, 2, 3].as_ptr());
        glEndList();
        check("list_execute", mode == 0x1301 && halves(153));
        glClear(0x4100);
        glScalef(1., 1., -1.);
        glListBase(0);
        glCallList(pair + 4);
        check("list_nested", halves(255));
        glClear(0x4100);
        glLoadIdentity();
        glCallLists(2, 0x1407, [0u8, 1, 0, 3].as_ptr());
        check("list_ranges", halves(153));
        glListBase(0);
        glDeleteLists(pair, 5);
        glDeleteTextures(1, &name);
        glDeleteLists(list, 1);
        check("list_retire", glIsTexture(name) == 0 && glGetError() == 0);
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
