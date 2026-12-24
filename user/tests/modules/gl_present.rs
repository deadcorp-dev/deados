//! Retain an odd-sized window front across draws into the next back buffer.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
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
            64,
            64,
            801,
            601,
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
            depth_bits: 32,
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

        // Leave the last row and column outside the viewport. The clear
        // covers both. The red quad occupies the upper left 400 by 300.
        glViewport(0, 1, 800, 600);
        glDisable(0xbd0);
        glClearColor(0., 0., 1., 1.);
        glClear(0x4100);
        glColor3f(1., 0., 0.);
        glBegin(4);
        for [x, y] in [
            [-1., 0.],
            [0., 0.],
            [-1., 1.],
            [-1., 1.],
            [0., 0.],
            [0., 1.],
        ] {
            glVertex3f(x, y, 0.);
        }
        glEnd();
        let swapped = SwapBuffers(dc);
        // Reuse the device surface before GDI asks for the published pixels.
        glClearColor(0., 1., 0., 1.);
        glClear(0x4100);
        glFinish();
        check("large_present", swapped != 0 && glGetError() == 0);
        Sleep(1800);
        check(
            "front_top",
            GetPixel(dc, 0, 0) == 255 && GetPixel(dc, 399, 299) == 255,
        );
        check(
            "front_boundary",
            GetPixel(dc, 400, 299) == 0xff0000 && GetPixel(dc, 399, 300) == 0xff0000,
        );
        check(
            "front_edges",
            GetPixel(dc, 800, 0) == 0xff0000
                && GetPixel(dc, 0, 600) == 0xff0000
                && GetPixel(dc, 800, 600) == 0xff0000,
        );
        check("next_present", SwapBuffers(dc) != 0 && glGetError() == 0);
        check(
            "next_front",
            GetPixel(dc, 5, 5) == 0xff00 && GetPixel(dc, 800, 600) == 0xff00,
        );
        // The red and green texel bytes are 128. Multiplying by .003
        // rounds to zero. Rounding the tint to 1/255 first produces one.
        let mut tex = 0;
        glGenTextures(1, &mut tex);
        glBindTexture(0xde1, tex);
        glTexParameteri(0xde1, 0x2801, 0x2600);
        glTexParameteri(0xde1, 0x2800, 0x2600);
        glTexImage2D(
            0xde1,
            0,
            0x8058,
            1,
            1,
            0,
            0x1908,
            0x1401,
            [128u8, 128, 255, 255].as_ptr().cast(),
        );
        glEnable(0xde1);
        glClear(0x4100);
        glBegin(4);
        for (l, r, tint) in [(-1., 0., [0.003, 0.003, 1.]), (0., 1., [1., 1., 0.])] {
            glColor3f(tint[0], tint[1], tint[2]);
            for [x, y] in [[l, -1.], [r, -1.], [l, 1.], [l, 1.], [r, -1.], [r, 1.]] {
                glVertex3f(x, y, 0.);
            }
        }
        glEnd();
        let mut pair = [0u8; 8];
        glReadPixels(399, 300, 2, 1, 0x1908, 0x1401, pair.as_mut_ptr().cast());
        check(
            "tint_precision",
            glGetError() == 0 && pair[..4] == [0, 0, 255, 255],
        );
        check("tint_white", pair[4..] == [128, 128, 0, 255]);
        glDeleteTextures(1, &tex);
        check("tint_swap", SwapBuffers(dc) != 0 && glGetError() == 0);
        check(
            "tint_front",
            GetPixel(dc, 399, 300) == 0xff0000 && GetPixel(dc, 400, 300) == 0x8080,
        );
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
