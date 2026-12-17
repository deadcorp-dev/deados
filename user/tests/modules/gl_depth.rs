//! WGL reference for the offscreen Gen6 probe. Run this same PE on both systems.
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
            0x86000000,
            0,
            0,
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
        glViewport(0, 0, 32, 32);
        glDisable(0xbd0); // DITHER
        glClearColor(17. / 255., 34. / 255., 51. / 255., 1.);
        glDepthFunc(0x201); // LESS
        glEnable(0xb71);
        check("near_first", scene(true, true));
        check("far_first", scene(false, true));
        glDisable(0xb71);
        check("depth_disabled", scene(true, false));
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}

// Convert top-down window coordinates to OpenGL clip coordinates. Use a
// separate raster reference so a packer error cannot change the expectation.
unsafe fn scene(near_first: bool, test_depth: bool) -> bool {
    unsafe {
        glClear(0x4100);
        glBegin(4);
        for near in [near_first, !near_first] {
            let (z, vertices) = if near {
                glColor3f(1., 0., 0.);
                (-0.5, [(2., 3.), (26., 3.), (2., 23.)])
            } else {
                glColor3f(0., 1., 0.);
                (0.5, [(8., 9.), (28., 9.), (8., 25.)])
            };
            for (x, y) in vertices {
                glVertex3f(x / 16. - 1., 1. - y / 16., z);
            }
        }
        glEnd();
        let mut row = [0u8; 32 * 4];
        for y in 0..32 {
            glReadPixels(0, 31 - y, 32, 1, 0x1908, 0x1401, row.as_mut_ptr());
            for x in 0..32 {
                // Implicit line equations evaluated at pixel centers.
                let near = x >= 2 && y >= 3 && 10 * x + 12 * y + 11 < 296;
                let far = x >= 8 && y >= 9 && 8 * x + 10 * y + 9 < 314;
                let expected = if near && (!far || test_depth || !near_first) {
                    [255, 0, 0]
                } else if far {
                    [0, 255, 0]
                } else {
                    [17, 34, 51]
                };
                let i = x as usize * 4;
                if row[i..i + 3] != expected {
                    return false;
                }
            }
        }
        glGetError() == 0
    }
}
