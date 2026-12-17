//! AMD64 WGL black-box test. Build and run the identical PE on both systems.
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
const TEX: u32 = 0xde1;
const BYTE: u32 = 0x1401;
const RGBA: u32 = 0x1908;
unsafe fn pixel(x: i32, y: i32) -> [u8; 4] {
    let mut p = [0u8; 4];
    unsafe { glReadPixels(x, y, 1, 1, RGBA, BYTE, p.as_mut_ptr()) };
    p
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
        glViewport(0, 0, 64, 64);
        glMatrixMode(0x1701);
        glLoadIdentity();
        glOrtho(0., 64., 0., 64., -1., 1.);
        glMatrixMode(0x1700);
        glDisable(0xbd0);
        glClearColor(0., 0., 0., 1.);
        glClear(0x4100);
        let mut name = 0;
        glGenTextures(1, &mut name);
        check("reserve", name != 0 && glIsTexture(name) == 0);
        glBindTexture(TEX, name);
        let mut binding = 0;
        glGetIntegerv(0x8069, &mut binding);
        check("bind", binding as u32 == name && glIsTexture(name) != 0);
        glTexParameteri(TEX, 0x2800, 0x2600);
        glTexParameteri(TEX, 0x2801, 0x2600);
        let texels = [
            255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 0,
        ];
        glTexImage2D(TEX, 0, 0x1908, 2, 2, 0, RGBA, BYTE, texels.as_ptr());
        glEnable(TEX);
        glEnable(0xbc0);
        glAlphaFunc(0x204, 0.5);
        let verts = [
            [0f32, 0., 0., 0.],
            [64., 0., 1., 0.],
            [64., 64., 1., 1.],
            [0., 64., 0., 1.],
        ];
        let v = verts.as_ptr().cast::<u8>();
        glVertexPointer(2, 0x1406, 16, v);
        glTexCoordPointer(2, 0x1406, 16, v.add(8));
        glEnableClientState(0x8074);
        glEnableClientState(0x8078);
        let idx = [0u16, 1, 2, 0, 2, 3];
        let draw = || glDrawElements(4, 6, 0x1403, idx.as_ptr().cast());
        draw();
        check(
            "indexed",
            glGetError() == 0
                && pixel(7, 8)[..3] == [255, 0, 0]
                && pixel(48, 8)[..3] == [0, 255, 0]
                && pixel(8, 50)[..3] == [0, 0, 255],
        );
        check("alpha", pixel(48, 49)[..3] == [0, 0, 0]);
        glTexSubImage2D(
            TEX,
            0,
            1,
            1,
            1,
            1,
            RGBA,
            BYTE,
            [255u8, 255, 0, 255].as_ptr(),
        );
        draw();
        check("subimage", pixel(48, 49)[..3] == [255, 255, 0]);
        glCopyTexSubImage2D(TEX, 0, 0, 0, 48, 8, 1, 1);
        draw();
        check("copy", pixel(7, 8)[..3] == [0, 255, 0]);
        glDisable(TEX);
        glDisable(0xbc0);
        glEnable(0xc11);
        glScissor(0, 0, 16, 16);
        glClearColor(0., 0., 1., 1.);
        glClear(0x4000);
        check(
            "scissor",
            pixel(7, 8)[..3] == [0, 0, 255] && pixel(20, 8)[..3] == [0, 255, 0],
        );
        glEnable(0xbe2);
        glBlendFunc(0x302, 0x303);
        glColor4f(1., 0., 0., 0.5);
        draw();
        let [r, g, b, _] = pixel(8, 8);
        check(
            "blend",
            r.abs_diff(128) <= 1 && b.abs_diff(128) <= 1 && g == 0,
        );
        glDisable(0xbe2);
        glDisable(0xc11);
        glEnable(0xb71);
        glDepthFunc(0x201);
        glColor3f(1., 0., 0.);
        draw();
        glColor3f(0., 0., 1.);
        draw();
        check("depth", pixel(22, 28)[..3] == [255, 0, 0]);
        glDepthFunc(0x203);
        draw();
        check("lequal", pixel(22, 28)[..3] == [0, 0, 255]);
        glDeleteTextures(1, &name);
        glGetIntegerv(0x8069, &mut binding);
        check(
            "delete",
            glIsTexture(name) == 0 && binding == 0 && glGetError() == 0,
        );
        glDrawElements(4, -1, 0x1403, null());
        check("invalid_count", glGetError() == 0x501 && glGetError() == 0);
        check("present", SwapBuffers(dc) != 0);
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
