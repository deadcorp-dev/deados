//! Raster-position state, bitmap unpack, display lists and presentation.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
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
                glCallList(list);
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
        let class = [71u16, 76, 66, 73, 84, 77, 65, 80, 0];
        let wc = WndClassW {
            procedure: Some(window_proc),
            instance: GetModuleHandleW(null()),
            class_name: class.as_ptr(),
            ..Default::default()
        };
        check("bitmap_class", RegisterClassW(&wc) != 0);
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
        macro_rules! proc {
            ($name:ident, $($sig:tt)+)=>{
                let address=wglGetProcAddress(concat!(stringify!($name),"\0").as_ptr());
                if address<4||address==usize::MAX{check(stringify!($name),false);ExitProcess(253)}
                #[allow(non_snake_case)]
                let $name=core::mem::transmute::<usize,unsafe extern "system" fn $($sig)+>(address);
            }
        }
        proc!(glWindowPos3f, (f32, f32, f32));
        proc!(glWindowPos2svARB, (*const i16));
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glBindBuffer, (u32, u32));
        proc!(glDeleteBuffers, (i32, *const u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glMapBufferRange, (u32,isize,isize,u32)->*mut u8);
        proc!(glUnmapBuffer, (u32)->u8);

        let get = |name| {
            let mut v = [0.; 4];
            glGetFloatv(name, v.as_mut_ptr());
            v
        };
        let pos = || get(0xb07);
        let valid = || get(0xb08)[0] == 1.;
        check(
            "bitmap_default",
            valid()
                && pos() == [0., 0., 0., 1.]
                && get(0xb04) == [1.; 4]
                && get(0xb06) == [0., 0., 0., 1.]
                && get(0xb09)[0] == 0.
                && glGetError() == 0,
        );
        macro_rules! positions {
            ($ty:ty,$a:ident,$b:ident,$c:ident,$d:ident,$e:ident,$f:ident) => {{
                $a(-1 as $ty, 1 as $ty);
                let mut ok = pos() == [0., 64., 0.5, 1.];
                $b([1 as $ty, -1 as $ty].as_ptr());
                ok &= pos() == [64., 0., 0.5, 1.];
                $c(0 as $ty, 0 as $ty, -1 as $ty);
                ok &= pos() == [32., 32., 0., 1.];
                $d([0 as $ty, 0 as $ty, 1 as $ty].as_ptr());
                ok &= pos() == [32., 32., 1., 1.];
                $e(1 as $ty, 0 as $ty, 1 as $ty, 2 as $ty);
                ok &= pos() == [48., 32., 0.75, 2.];
                $f([0 as $ty, 1 as $ty, -1 as $ty, 2 as $ty].as_ptr());
                ok && valid() && pos() == [32., 48., 0.25, 2.] && glGetError() == 0
            }};
        }
        check(
            "raster_short",
            positions!(
                i16,
                glRasterPos2s,
                glRasterPos2sv,
                glRasterPos3s,
                glRasterPos3sv,
                glRasterPos4s,
                glRasterPos4sv
            ),
        );
        check(
            "raster_int",
            positions!(
                i32,
                glRasterPos2i,
                glRasterPos2iv,
                glRasterPos3i,
                glRasterPos3iv,
                glRasterPos4i,
                glRasterPos4iv
            ),
        );
        check(
            "raster_float",
            positions!(
                f32,
                glRasterPos2f,
                glRasterPos2fv,
                glRasterPos3f,
                glRasterPos3fv,
                glRasterPos4f,
                glRasterPos4fv
            ),
        );
        check(
            "raster_double",
            positions!(
                f64,
                glRasterPos2d,
                glRasterPos2dv,
                glRasterPos3d,
                glRasterPos3dv,
                glRasterPos4d,
                glRasterPos4dv
            ),
        );

        glColor4f(0.5, 0.25, 1., 0.75);
        glTexCoord2f(0.25, 0.5);
        glMatrixMode(0x1702);
        glTranslatef(0.25, 0.125, 0.);
        glMatrixMode(0x1700);
        glTranslatef(0.25, 0., 0.);
        glDepthRange(0.25, 0.75);
        glRasterPos4d(0.25, 1., -0.5, 2.);
        glColor4f(1., 0., 0., 1.);
        check(
            "raster_project",
            valid() && pos() == [44., 48., 0.4375, 2.] && get(0xb09)[0] == 0.5,
        );
        let mut color = [0; 4];
        glGetIntegerv(0xb04, color.as_mut_ptr());
        check(
            "raster_capture",
            get(0xb04) == [0.5, 0.25, 1., 0.75]
                && color == [0x40000000, 0x20000000, 0x7fffffff, 0x5fffffff]
                && get(0xb06) == [0.5, 0.625, 0., 1.]
                && glGetError() == 0,
        );
        glRasterPos2f(1., 0.);
        glBitmap(0, 0, 0., 0., 10., 10., null());
        check("raster_clip", !valid() && glGetError() == 0);
        glWindowPos3f(80., -2., 0.25);
        check(
            "raster_window",
            valid()
                && pos() == [80., -2., 0.375, 1.]
                && get(0xb09)[0] == 0.
                && get(0xb06) == [0.25, 0.5, 0., 1.],
        );
        glBitmap(0, 0, 3., 4., 0.5, -0.75, null());
        check(
            "bitmap_move",
            pos() == [80.5, -2.75, 0.375, 1.] && glGetError() == 0,
        );
        glWindowPos2svARB([3i16, 4].as_ptr());
        check("raster_arb", pos() == [3., 4., 0.25, 1.]);
        glBitmap(-1, 1, 0., 0., 1., 0., null());
        check(
            "bitmap_size",
            glGetError() == 0x501 && pos() == [3., 4., 0.25, 1.],
        );
        glBegin(4);
        glRasterPos2f(0., 0.);
        glEnd();
        check(
            "raster_begin",
            glGetError() == 0x502 && pos() == [3., 4., 0.25, 1.],
        );
        glLoadIdentity();
        glMatrixMode(0x1702);
        glLoadIdentity();
        glMatrixMode(0x1700);
        glDepthRange(0., 1.);
        glClipPlane(0x3000, [1f64, 0., 0., 0.].as_ptr());
        glEnable(0x3000);
        glRasterPos2f(-0.5, 0.);
        check("raster_plane", !valid() && glGetError() == 0);
        glDisable(0x3000);

        // The last row ends at the last addressed byte, without alignment padding.
        glClearColor(0., 0., 0., 1.);
        glClear(0x4100);
        glEnable(0xb71);
        glEnable(0xb44);
        glCullFace(0x408);
        glPolygonMode(0x408, 0x1b01);
        glPixelStorei(0xcf2, 19);
        glPixelStorei(0xcf3, 1);
        glPixelStorei(0xcf4, 11);
        let mask = [0u8, 0, 0, 0, 0, 0x17, 0x18, 0, 0, 0x1e, 0x18];
        glColor3f(1., 0., 0.);
        glWindowPos3f(4.5, 9.25, 0.25);
        glColor3f(0., 1., 0.);
        glBitmap(10, 2, 0.25, 0.75, 16.5, -0.25, mask.as_ptr());
        check(
            "bitmap_unpack",
            pos() == [21., 9., 0.25, 1.] && glGetError() == 0,
        );

        // Capture the same mask LSB-first from a nonzero unpack-buffer offset.
        const UNPACK: u32 = 0x88ec;
        let mut buffer = 0;
        glGenBuffers(1, &mut buffer);
        glBindBuffer(UNPACK, buffer);
        let data = [0u8, 0, 0, 0, 0, 0, 0xe8, 0x18, 0, 0, 0x78, 0x18];
        glBufferData(UNPACK, 12, data.as_ptr(), 0x88e4);
        glPixelStorei(0xcf1, 1);
        check("bitmap_buffer", buffer != 0 && glGetError() == 0);
        glBitmap(10, 2, 0., 1., 1., -1., 2usize as *const u8);
        check(
            "bitmap_short",
            glGetError() == 0x502 && pos() == [21., 9., 0.25, 1.],
        );
        let ptr = glMapBufferRange(UNPACK, 0, 12, 2);
        glBitmap(10, 2, 0., 1., 1., -1., 1usize as *const u8);
        check(
            "bitmap_mapped",
            glGetError() == 0x502 && !ptr.is_null() && pos() == [21., 9., 0.25, 1.],
        );
        check("bitmap_unmap", glUnmapBuffer(UNPACK) != 0);
        let list = glGenLists(2);
        glNewList(list, 0x1300);
        glBitmap(10, 2, 0., 1., 1., -1., 1usize as *const u8);
        glEndList();
        check(
            "bitmap_compile",
            list != 0 && pos() == [21., 9., 0.25, 1.] && glGetError() == 0,
        );
        glBufferData(UNPACK, 12, [0u8; 12].as_ptr(), 0x88e4);
        glBindBuffer(UNPACK, 0);
        glDeleteBuffers(1, &buffer);
        for name in 0xcf1..=0xcf4 {
            glPixelStorei(name, 0);
        }
        glWindowPos3f(24., 9., 0.25);
        glCallList(list);
        check(
            "bitmap_replay",
            pos() == [25., 8., 0.25, 1.] && glGetError() == 0,
        );

        // Fill only the holes inside the scissor, behind the red mask.
        glColor3f(0., 0., 1.);
        glWindowPos3f(4., 8., 0.75);
        glEnable(0xc11);
        glScissor(5, 8, 7, 2);
        glBitmap(10, 2, 0., 0., 0., 0., [0xffu8; 8].as_ptr());
        glDisable(0xc11);
        glDisable(0xb71);
        static mut FRAME: [[u8; 4]; 4096] = [[0; 4]; 4096];
        let pixels = &mut *(&raw mut FRAME);
        glReadPixels(0, 0, 64, 64, RGBA, UBYTE, pixels.as_mut_ptr().cast());
        let mut matches = [true; 4];
        for (i, pixel) in pixels.iter().enumerate() {
            let (x, y) = (i % 64, i / 64);
            let row = match y {
                8 => 0b1011100011,
                9 => 0b1111000011,
                _ => 0,
            };
            let ink =
                |left: usize| (left..left + 10).contains(&x) && row & (0x200 >> (x - left)) != 0;
            let index = if ink(4) {
                0
            } else if ink(24) {
                1
            } else if row != 0 && (5..12).contains(&x) {
                2
            } else {
                3
            };
            let mut expected = [0, 0, 0, 255];
            expected[index] = 255;
            matches[index] &= *pixel == expected;
        }
        check("bitmap_red", matches[0]);
        check("bitmap_green", matches[1]);
        check("bitmap_blue", matches[2]);
        check("bitmap_blank", matches[3]);
        check("bitmap_colors", matches == [true; 4] && glGetError() == 0);

        glClearColor(0., 0., 1., 1.);
        glNewList(list + 1, 0x1300);
        glColor3f(1., 0., 0.);
        glRasterPos2i(-1, -1);
        glBitmap(32, 64, 0., 0., 0., 0., [0xffu8; 256].as_ptr());
        glEndList();
        // Exercise both a paint-owned client and a normal swap. The
        // latter must be eligible for direct presentation after EndPaint.
        check("bitmap_paint", present(w, dc, list + 1));
        Sleep(100);
        check(
            "bitmap_painted",
            GetPixel(dc, 12, 16) == 0xff && GetPixel(dc, 48, 16) == 0xff0000,
        );
        glClearColor(0., 1., 0., 1.);
        glClear(0x4100);
        glCallList(list + 1);
        check("present", glGetError() == 0 && SwapBuffers(dc) != 0);
        Sleep(500);
        check(
            "bitmap_scanout",
            GetPixel(dc, 12, 16) == 0xff && GetPixel(dc, 48, 16) == 0xff00,
        );
        glDeleteLists(list, 2);
        check("bitmap_release", glIsList(list) == 0 && glGetError() == 0);
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
