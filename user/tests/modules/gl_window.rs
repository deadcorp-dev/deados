//! A double-buffered window with 24-bit depth and 8-bit stencil.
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
        let mut p = PixelFormatDescriptor::default();
        let formats = DescribePixelFormat(dc, i, 40, &mut p);
        check(
            "window_d24s8",
            formats >= i && GetPixelFormat(dc) == i && p.depth_bits == 24 && p.stencil_bits == 8,
        );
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
        proc!(wglGetPixelFormatAttribivARB, (Handle,i32,i32,u32,*const i32,*mut i32)->i32);
        proc!(wglChoosePixelFormatARB, (Handle,*const i32,*const f32,u32,*mut i32,*mut u32)->i32);
        proc!(glStencilFuncSeparate, (u32, u32, i32, u32));
        let mut bits = [0; 2];
        glGetIntegerv(0xd56, &mut bits[0]);
        glGetIntegerv(0xd57, &mut bits[1]);
        check("window_bits", bits == [24, 8] && glGetError() == 0);
        let mut attrs = [0; 2];
        check(
            "arb_bits",
            wglGetPixelFormatAttribivARB(
                dc,
                i,
                0,
                2,
                [0x2022, 0x2023].as_ptr(),
                attrs.as_mut_ptr(),
            ) != 0
                && attrs == [24, 8],
        );
        let mut matches = [-1; 3];
        let mut count = 0;
        check(
            "arb_pair",
            wglChoosePixelFormatARB(
                dc,
                [0x2001, 1, 0x2010, 1, 0x2011, 1, 0x2022, 24, 0].as_ptr(),
                null(),
                2,
                matches.as_mut_ptr(),
                &mut count,
            ) != 0
                && count == 2
                && matches[0] > 0
                && matches[1] > 0
                && matches[0] != matches[1]
                && matches[2] == -1,
        );
        matches = [-1; 3];
        check(
            "arb_stencil",
            wglChoosePixelFormatARB(
                dc,
                [0x2001, 1, 0x2010, 1, 0x2011, 1, 0x2022, 24, 0].as_ptr(),
                [0x2023 as f32, 8., 0.].as_ptr(),
                1,
                matches.as_mut_ptr(),
                &mut count,
            ) != 0
                && count == 1
                && matches[1] == -1
                && DescribePixelFormat(dc, matches[0], 40, &mut p) > 0
                && p.depth_bits >= 24
                && p.stencil_bits >= 8,
        );

        glDisable(0xbd0);
        glClearColor(0., 0., 1., 1.);
        glClearDepth(0.75);
        glClearStencil(0x35);
        glClear(0x4500);
        static mut PLANE: [u32; 4096] = [0; 4096];
        let plane = &mut *(&raw mut PLANE);
        let read = |plane: &mut [u32; 4096]| {
            glReadPixels(0, 0, 64, 64, 0x84f9, 0x84fa, plane.as_mut_ptr().cast());
            glGetError() == 0
        };
        check(
            "window_clear",
            read(plane) && plane.iter().all(|&p| p == 0xbfffff35),
        );
        glEnable(0xb71);
        glEnable(0xb90);
        glStencilMask(0xf0);
        glStencilFuncSeparate(0x404, 0x202, 0xa5, 15);
        glStencilFuncSeparate(0x405, 0x202, 0xc5, 15);
        glStencilOp(0, 0x150a, 0x1e01);
        // Right strip runs clockwise. The last strip fails LESS.
        let strip = |l: f32, r: f32, z: f32| {
            glBegin(4);
            for [x, y] in [[l, -1.], [r, -1.], [l, 1.], [l, 1.], [r, -1.], [r, 1.]] {
                glVertex3f(x, y, z);
            }
            glEnd();
        };
        glColor3f(1., 0., 0.);
        strip(-1., 0., -0.5);
        glColor3f(0., 1., 0.);
        strip(1., 0., 0.);
        glColor3f(0., 0., 1.);
        strip(-1., 0., 0.);
        let expected = |i: usize| if i % 64 < 32 { 0x40000055 } else { 0x800000c5 };
        check(
            "window_faces",
            read(plane) && plane.iter().enumerate().all(|(i, &p)| p == expected(i)),
        );
        glEnable(0xc11);
        glScissor(7, 11, 45, 19);
        glStencilMask(15);
        glClearStencil(0x3e);
        glClear(0x400);
        glDisable(0xc11);
        let patch = |i: usize| (7..52).contains(&(i % 64)) && (11..30).contains(&(i / 64));
        check(
            "window_mask",
            read(plane)
                && plane.iter().enumerate().all(|(i, &p)| {
                    let old = expected(i);
                    p == if patch(i) { old & !15 | 14 } else { old }
                }),
        );

        // Start a separate stencil-only pass. The scissor still has
        // the asymmetric rectangle from the masked clear.
        glDisable(0xb71);
        glColorMask(0, 0, 0, 0);
        glStencilMask(255);
        glClear(0x400);
        glEnable(0xc11);
        glStencilFunc(0x202, 14, 15);
        glStencilOp(0x1e00, 0x1e00, 0x1e02);
        strip(-1., 1., 0.);
        glDisable(0xc11);
        static mut INDEX: [u8; 4096] = [0; 4096];
        let index = &mut *(&raw mut INDEX);
        glReadPixels(0, 0, 64, 64, 0x1901, 0x1401, index.as_mut_ptr());
        let value = |i: usize| if patch(i) { 0x3fu8 } else { 0x3e };
        check(
            "window_stencil_only",
            glGetError() == 0 && index.iter().enumerate().all(|(i, &p)| p == value(i)),
        );
        check(
            "window_preserve",
            read(plane)
                && plane
                    .iter()
                    .enumerate()
                    .all(|(i, &p)| p == (expected(i) & !255) | u32::from(value(i))),
        );
        glClear(0x100);
        check(
            "window_depth_only",
            read(plane)
                && plane
                    .iter()
                    .enumerate()
                    .all(|(i, &p)| p == 0xbfffff00 | u32::from(value(i))),
        );
        glClearStencil(0xab);
        glClear(0x400);
        check(
            "window_stencil_clear",
            read(plane) && plane.iter().all(|&p| p == 0xbfffffab),
        );
        glReadPixels(0, 0, 64, 64, 0x1908, 0x1401, plane.as_mut_ptr().cast());
        check(
            "stencil_colors",
            glGetError() == 0
                && plane
                    .iter()
                    .enumerate()
                    .all(|(i, &p)| p & 0xffffff == if i % 64 < 32 { 255 } else { 0xff00 }),
        );
        check("present", SwapBuffers(dc) != 0);
        Sleep(1200);
        check(
            "front",
            GetPixel(dc, 7, 40) == 255 && GetPixel(dc, 45, 16) == 0xff00,
        );
        // A context can move to another DC only for the same pixel format.
        let other = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0x80000000,
            0,
            0,
            32,
            32,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        let next = GetDC(other);
        let mut j = 0;
        for id in 1..=formats {
            if DescribePixelFormat(next, id, 40, &mut p) > 0
                && p.flags & 0x25 == 0x25
                && p.stencil_bits == 0
                && p.depth_bits >= 16
                && p.pixel_type == 0
            {
                j = id;
                break;
            }
        }
        check(
            "mismatch_chosen",
            j != 0 && j != i && SetPixelFormat(next, j, &p) != 0,
        );
        SetLastError(0);
        let made = wglMakeCurrent(next, ctx);
        let err = GetLastError();
        check("mismatch_rejected", made == 0);
        check("wrong_format", err == 2000);
        check(
            "mismatch_unbound",
            wglGetCurrentContext().is_null() && wglGetCurrentDC().is_null(),
        );
        check("restore", wglMakeCurrent(dc, ctx) != 0);
        let ctx2 = wglCreateContext(next);
        check("second", !ctx2.is_null() && wglMakeCurrent(next, ctx2) != 0);
        check("wrong_format_reverse", wglMakeCurrent(dc, ctx2) == 0);
        check(
            "release_second",
            wglDeleteContext(ctx2) != 0 && ReleaseDC(other, next) != 0 && DestroyWindow(other) != 0,
        );
        check("rebind", wglMakeCurrent(dc, ctx) != 0);
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
