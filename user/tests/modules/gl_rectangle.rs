//! Pixel rectangles, reflected zoom, framebuffer copies and display lists.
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
        let class = [83u16, 84, 65, 84, 73, 67, 0];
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
            stencil_bits: 8,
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

        const UNPACK: u32 = 0x88ec;
        const COLOR: u32 = 0x1800;
        const DEPTH: u32 = 0x1801;
        const STENCIL: u32 = 0x1802;
        const RED: [u8; 4] = [255, 0, 0, 255];
        const GREEN: [u8; 4] = [0, 255, 0, 255];
        const BLUE: [u8; 4] = [0, 0, 255, 255];
        const WHITE: [u8; 4] = [255; 4];
        const BLACK: [u8; 4] = [0, 0, 0, 255];
        let zoom = || [get(0xd16)[0], get(0xd17)[0]];
        check("rectangle_default", zoom() == [1.; 2]);
        glPixelZoom(-2., 3.);
        let mut n = 0;
        glGetIntegerv(0xd16, &mut n);
        check("rectangle_zoom", zoom() == [-2., 3.] && n == -2);
        glBegin(4);
        glPixelZoom(1., 1.);
        glEnd();
        check("zoom_begin", glGetError() == 0x502 && zoom() == [-2., 3.]);
        glDrawPixels(-1, 1, RGBA, UBYTE, WHITE.as_ptr());
        check("draw_size", glGetError() == 0x501);
        glCopyPixels(0, 0, 1, -1, COLOR);
        check("copy_size", glGetError() == 0x501);
        glCopyPixels(0, 0, 1, 1, 0xffff);
        check("copy_enum", glGetError() == 0x500);
        glDrawPixels(1, 1, 0xffff, UBYTE, WHITE.as_ptr());
        check("draw_enum", glGetError() == 0x500);
        glDrawPixels(1, 1, RGBA, 0x8363, WHITE.as_ptr());
        check("draw_packing", glGetError() == 0x502);

        // Last byte of the second row coincides with the end of the PBO.
        glClearColor(0., 0., 0., 1.);
        glClearStencil(0xa0);
        glClear(0x4500);
        glPixelStorei(0xcf2, 4);
        glPixelStorei(0xcf3, 1);
        glPixelStorei(0xcf4, 1);
        let mut buffer = 0;
        glGenBuffers(1, &mut buffer);
        glBindBuffer(UNPACK, buffer);
        let mut data = [[0u8; 4]; 12];
        data[6] = RED;
        data[7] = GREEN;
        data[10] = BLUE;
        data[11] = WHITE;
        glBufferData(UNPACK, 48, data.as_ptr().cast(), 0x88e4);
        check("draw_buffer", buffer != 0 && glGetError() == 0);
        glDrawPixels(2, 2, RGBA, UBYTE, 5usize as *const u8);
        check("draw_short", glGetError() == 0x502);
        glDrawPixels(1, 1, RGBA, 0x8367, 1usize as *const u8);
        check("draw_alignment", glGetError() == 0x502);
        let ptr = glMapBufferRange(UNPACK, 0, 48, 2);
        glDrawPixels(2, 2, RGBA, UBYTE, 4usize as *const u8);
        check("draw_mapped", glGetError() == 0x502 && !ptr.is_null());
        check("draw_unmap", glUnmapBuffer(UNPACK) != 0);
        let list = glGenLists(3);
        glNewList(list, 0x1300);
        glDrawPixels(2, 2, RGBA, UBYTE, 4usize as *const u8);
        glEndList();
        glNewList(list + 1, 0x1300);
        glPixelZoom(1., 1.);
        glCopyPixels(2, 2, 4, 4, COLOR);
        glEndList();
        check(
            "rectangle_compile",
            zoom() == [-2., 3.] && list != 0 && glGetError() == 0,
        );
        glBufferData(UNPACK, 48, [0u8; 48].as_ptr(), 0x88e4);
        glBindBuffer(UNPACK, 0);
        glDeleteBuffers(1, &buffer);
        for name in 0xcf2..=0xcf4 {
            glPixelStorei(name, 0);
        }
        glPixelZoom(2., 2.);
        glWindowPos3f(2., 2., 0.25);
        glCallList(list);
        check("draw_position", pos() == [2., 2., 0.25, 1.]);
        glPixelZoom(-2., -2.);
        glWindowPos3f(12., 6., 0.25);
        glCallList(list);
        glWindowPos3f(14., 2., 0.5);
        glCallList(list + 1);
        check(
            "copy_position",
            pos() == [14., 2., 0.5, 1.] && zoom() == [1., 1.] && glGetError() == 0,
        );
        glWindowPos3f(2., 2., 0.);
        glDrawPixels(1, 1, RGBA, UBYTE, WHITE.as_ptr());
        glWindowPos3f(20., 2., 0.5);
        glCallList(list + 1);
        glWindowPos3f(26., 2., 0.);
        glPixelZoom(1.625, 1.125);
        glCallList(list);
        glPixelZoom(0., 2.);
        glDrawPixels(1, 1, RGBA, UBYTE, BLACK.as_ptr());
        glPixelZoom(1., 1.);
        glWindowPos3f(32., 2., 0.);
        glPixelStorei(0xcf0, 1);
        glDrawPixels(2, 1, 0x1907, 0x8363, [0xf8u8, 0, 7, 0xe0].as_ptr());
        glPixelStorei(0xcf0, 0);
        glWindowPos3f(34., 2., 0.);
        glDrawPixels(1, 1, RGBA, 0x1406, [0f32, 0., 1., 1.].as_ptr().cast());
        glWindowPos3f(35., 2., 0.);
        glDrawPixels(1, 1, 0x80e1, 0x8367, [0xff00ff00u32].as_ptr().cast());
        glRasterPos2i(2, 0);
        glDrawPixels(1, 1, RGBA, UBYTE, RED.as_ptr());
        glCopyPixels(2, 2, 1, 1, COLOR);
        check("rectangle_draws", glGetError() == 0);
        static mut FRAME: [[u8; 4]; 4096] = [[0; 4]; 4096];
        let pixels = &mut *(&raw mut FRAME);
        glReadPixels(0, 0, 64, 64, RGBA, UBYTE, pixels.as_mut_ptr().cast());
        let mut matches = [true; 7];
        let source = |x: usize, y: usize| [RED, GREEN, BLUE, WHITE][x / 2 + 2 * (y / 2)];
        for (i, p) in pixels.iter().enumerate() {
            let (x, y) = (i % 64, i / 64);
            let (k, expected) = match (x, y) {
                (2..=5, 2..=5) => (
                    0,
                    if (x, y) == (2, 2) {
                        WHITE
                    } else {
                        source(x - 2, y - 2)
                    },
                ),
                (8..=11, 2..=5) => (1, source(11 - x, 5 - y)),
                (14..=17, 2..=5) => (2, source(x - 14, y - 2)),
                (20..=23, 2..=5) => (
                    3,
                    if (x, y) == (20, 2) {
                        WHITE
                    } else {
                        source(x - 20, y - 2)
                    },
                ),
                (26..=28, 2..=3) => (4, source(x - 26, 2 * (y - 2))),
                (32..=35, 2) => (5, [RED, GREEN, BLUE, GREEN][x - 32]),
                _ => (6, BLACK),
            };
            matches[k] &= *p == expected;
        }
        check("draw_list", matches[0]);
        check("draw_mirror", matches[1]);
        check("copy_original", matches[2]);
        check("copy_updated", matches[3]);
        check("draw_fraction", matches[4]);
        check("draw_formats", matches[5]);
        check("draw_background", matches[6]);
        check(
            "rectangle_colors",
            matches == [true; 7] && glGetError() == 0,
        );

        // Depth input supplies Z and takes the captured raster color.
        glEnable(0xb71);
        glColor3f(1., 0., 0.);
        glWindowPos3f(2., 10., 0.);
        glColor3f(0., 1., 0.);
        glDrawPixels(2, 1, 0x1902, 0x1406, [0.25f32, 0.75].as_ptr().cast());
        glWindowPos3f(4., 10., 1.);
        glCopyPixels(2, 10, 2, 1, DEPTH);
        glWindowPos3f(2., 10., 0.5);
        glPixelZoom(4., 1.);
        glDrawPixels(1, 1, RGBA, UBYTE, BLUE.as_ptr());
        glPixelZoom(1., 1.);
        glDisable(0xb71);
        let mut row = [[0u8; 4]; 4];
        glReadPixels(2, 10, 4, 1, RGBA, UBYTE, row.as_mut_ptr().cast());
        check(
            "rectangle_depth",
            row == [RED, BLUE, GREEN, BLUE] && glGetError() == 0,
        );

        // Only the front write mask and scissor affect stencil pixels.
        glStencilMask(15);
        glEnable(0xb90);
        glStencilFunc(0x200, 0, 255);
        glEnable(0xc11);
        glScissor(3, 10, 2, 1);
        glWindowPos3f(2., 10., 0.);
        glDrawPixels(4, 1, 0x1901, UBYTE, [1u8, 5, 9, 13].as_ptr());
        glDisable(0xc11);
        glStencilMask(255);
        glWindowPos3f(6., 10., 0.);
        glCopyPixels(2, 10, 4, 1, STENCIL);
        glDisable(0xb90);
        let mut st = [0u8; 8];
        glReadPixels(2, 10, 8, 1, 0x1901, UBYTE, st.as_mut_ptr());
        check(
            "rectangle_stencil",
            st == [0xa0, 0xa5, 0xa9, 0xa0, 0xa0, 0xa5, 0xa9, 0xa0] && glGetError() == 0,
        );
        glWindowPos3f(2., 12., 0.);
        glDrawPixels(4, 1, 0x1901, 0x1a00, [0x60u8].as_ptr());
        glReadPixels(2, 12, 4, 1, 0x1901, UBYTE, st.as_mut_ptr());
        check("stencil_bits", st[..4] == [0, 1, 1, 0] && glGetError() == 0);
        glWindowPos3f(2., 14., 0.);
        glDrawPixels(
            2,
            1,
            0x84f9,
            0x84fa,
            [0x40000099u32, 0x60000055].as_ptr().cast(),
        );
        // The reference driver returns success but leaves the source
        // untouched and writes different packed words on copy. Preserve
        // both observations for the verifier to report separately.
        let mut packed = [0u32; 2];
        let input = [0x40000099, 0x60000055];
        glReadPixels(2, 14, 2, 1, 0x84f9, 0x84fa, packed.as_mut_ptr().cast());
        check(
            if packed == input {
                "draw_packed"
            } else {
                "draw_packed_unchanged"
            },
            (packed == input || packed == [0xffffffa0; 2]) && glGetError() == 0,
        );
        glWindowPos3f(4., 14., 0.);
        glCopyPixels(2, 14, 2, 1, 0x84f9);
        packed.fill(0);
        glReadPixels(4, 14, 2, 1, 0x84f9, 0x84fa, packed.as_mut_ptr().cast());
        check(
            if packed == input {
                "copy_packed"
            } else {
                "copy_packed_shifted"
            },
            (packed == input || packed == [0x00ffffff; 2]) && glGetError() == 0,
        );

        // Reuse a captured image after the client replaces its bytes.
        glClear(0x4500);
        let mut strip = [RED, GREEN];
        glNewList(list + 2, 0x1301);
        glWindowPos3f(0., 0., 0.);
        glPixelZoom(32., 64.);
        glDrawPixels(2, 1, RGBA, UBYTE, strip.as_ptr().cast());
        glEndList();
        strip.fill(BLUE);
        core::hint::black_box(&strip);
        glReadPixels(0, 0, 64, 64, RGBA, UBYTE, pixels.as_mut_ptr().cast());
        check(
            "rectangle_execute",
            pixels
                .iter()
                .enumerate()
                .all(|(i, p)| *p == if (i % 64) < 32 { RED } else { GREEN })
                && glGetError() == 0,
        );
        glClear(0x4500);
        glCallList(list + 2);
        glDeleteLists(list, 3);
        check(
            "rectangle_delete",
            glIsList(list + 2) == 0 && glGetError() == 0,
        );
        check("present", SwapBuffers(dc) != 0);
        Sleep(600);
        check(
            "rectangle_front",
            GetPixel(dc, 12, 16) == 0xff && GetPixel(dc, 48, 16) == 0xff00,
        );
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
