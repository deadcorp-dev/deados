//! Framebuffer texture definitions, subimages, list replay and sampling.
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

        proc!(glGenFramebuffers, (i32, *mut u32));
        proc!(glBindFramebuffer, (u32, u32));
        proc!(glDeleteFramebuffers, (i32, *const u32));
        proc!(glFramebufferTexture2D, (u32, u32, u32, u32, i32));
        proc!(glTexStorage2D, (u32, i32, u32, i32, i32));
        proc!(
            glCopyTextureSubImage2D,
            (u32, i32, i32, i32, i32, i32, i32, i32)
        );
        proc!(glGenerateMipmap, (u32));
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glDeleteBuffers, (i32, *const u32));
        proc!(glBindBuffer, (u32, u32));
        const TEX: u32 = 0xde1;
        const FB: u32 = 0x8d40;
        const COLOR: u32 = 0x8ce0;
        const RGBA8: u32 = 0x8058;
        const R: [u8; 4] = [255, 0, 0, 255];
        const G: [u8; 4] = [0, 255, 0, 255];
        const B: [u8; 4] = [0, 0, 255, 255];
        const Y: [u8; 4] = [255, 255, 0, 255];
        let mut names = [0; 7];
        glGenTextures(7, names.as_mut_ptr());
        let [first, second, attach, immutable, small, rg, depth] = names;
        let bind = |name| {
            glBindTexture(TEX, name);
            glTexParameteri(TEX, 0x2801, 0x2600);
            glTexParameteri(TEX, 0x2800, 0x2600);
        };
        let param = |level, key| {
            let mut n = 0;
            glGetTexLevelParameteriv(TEX, level, key, &mut n);
            n
        };
        let size = |n| [param(n, 0x1000), param(n, 0x1001)];
        let get = |level| {
            let mut buf = [[0u8; 4]; 64];
            if size(level).iter().all(|n| (0..=8).contains(n)) {
                glGetTexImage(TEX, level, RGBA, UBYTE, buf.as_mut_ptr().cast());
            }
            buf
        };
        let paint = |x, y, w, h, p: [u8; 4]| {
            glEnable(0xc11);
            glScissor(x, y, w, h);
            glClearColor(
                p[0] as f32 / 255.,
                p[1] as f32 / 255.,
                p[2] as f32 / 255.,
                p[3] as f32 / 255.,
            );
            glClear(0x4000);
            glDisable(0xc11);
        };
        let draw = || {
            glEnable(TEX);
            glTexEnvi(0x2300, 0x2200, 0x1e01);
            glBegin(7);
            for (u, v) in [(0., 0.), (1., 0.), (1., 1.), (0., 1.)] {
                glTexCoord2f(u, v);
                glVertex2f(2. * u - 1., 2. * v - 1.);
            }
            glEnd();
            glDisable(TEX);
        };
        let exact = |a, b, c, d| {
            static mut FRAME: [[u8; 4]; 4096] = [[0; 4]; 4096];
            let pixels = &mut *(&raw mut FRAME);
            glReadPixels(0, 0, 64, 64, RGBA, UBYTE, pixels.as_mut_ptr().cast());
            pixels
                .iter()
                .enumerate()
                .all(|(i, p)| *p == [a, b, c, d][(i % 64) / 32 + 2 * (i / 2048)])
        };
        // Use distinct quadrants away from the drawable origin. Client pack
        // and unpack buffers have no storage and must not affect the copy.
        glClearColor(0., 0., 0., 1.);
        glClear(0x4000);
        paint(11, 17, 2, 2, R);
        paint(13, 17, 2, 2, G);
        paint(11, 19, 2, 2, B);
        paint(13, 19, 2, 2, Y);
        let mut buf = 0;
        glGenBuffers(1, &mut buf);
        glBindBuffer(0x88eb, buf);
        glBindBuffer(0x88ec, buf);
        bind(first);
        glCopyTexImage2D(TEX, 0, RGBA8, 11, 17, 4, 4, 0);
        check(
            "copy_define",
            glGetError() == 0 && size(0) == [4, 4] && param(0, 0x1003) == RGBA8 as i32,
        );
        glBindBuffer(0x88eb, 0);
        glBindBuffer(0x88ec, 0);
        glDeleteBuffers(1, &buf);
        glClear(0x4000);
        draw();
        check("copy_orientation", exact(R, G, B, Y) && glGetError() == 0);
        let expected = [R, R, G, G, R, R, G, G, B, B, Y, Y, B, B, Y, Y];
        check(
            "copy_contents",
            get(0)[..16] == expected && glGetError() == 0,
        );
        for (label, target, level, fmt, w, h, border, error) in [
            ("copy_target", 0xde0, 0, RGBA8, 2, 2, 0, 0x500),
            ("copy_level", TEX, -1, RGBA8, 2, 2, 0, 0x501),
            ("copy_numeric", TEX, 0, 4, 2, 2, 0, 0x500),
            ("copy_width", TEX, 0, RGBA8, -1, 2, 0, 0x501),
            ("copy_height", TEX, 0, RGBA8, 2, -1, 0, 0x501),
            ("copy_border", TEX, 0, RGBA8, 2, 2, 2, 0x501),
        ] {
            glCopyTexImage2D(target, level, fmt, 0, 0, w, h, border);
            check(label, glGetError() == error);
        }
        glBegin(4);
        glCopyTexImage2D(TEX, 0, RGBA, 0, 0, 2, 2, 0);
        glEnd();
        check("copy_inside", glGetError() == 0x502);
        check(
            "copy_unchanged",
            size(0) == [4, 4] && get(0)[..16] == expected && glGetError() == 0,
        );

        bind(small);
        glCopyTexImage2D(TEX, 1, 0x8229, 31, 31, 2, 2, 0);
        let red = [255, 0, 0, 255];
        let black = [0, 0, 0, 255];
        check(
            "copy_red",
            size(1) == [2, 2] && get(1)[..4] == [red, black, black, red] && glGetError() == 0,
        );
        bind(rg);
        glCopyTexImage2D(TEX, 2, 0x822b, 31, 32, 3, 1, 0);
        check(
            "copy_rg_npot",
            size(2) == [3, 1] && get(2)[..3] == [black, Y, Y] && glGetError() == 0,
        );

        bind(first);
        glCopyTexImage2D(TEX, 1, RGBA8, 31, 31, 2, 2, 0);
        check(
            "copy_mip_isolated",
            get(1)[..4] == [R, G, B, Y] && get(0)[..16] == expected && glGetError() == 0,
        );
        // A list records the command. The source rectangle and the
        // destination binding must be resolved at each execution.
        let list = glGenLists(1);
        glNewList(list, 0x1300);
        glCopyTexImage2D(TEX, 0, RGBA8, 31, 31, 2, 2, 0);
        glEndList();
        check("copy_list_compile", glGetError() == 0 && size(0) == [4, 4]);
        bind(second);
        glCallList(list);
        check(
            "copy_list_first",
            size(0) == [2, 2] && get(0)[..4] == [R, G, B, Y] && glGetError() == 0,
        );
        paint(31, 31, 2, 2, G);
        glCallList(list);
        glDeleteLists(list, 1);
        check(
            "copy_list_again",
            get(0)[..4] == [G; 4] && glGetError() == 0,
        );
        glCopyTexImage2D(TEX, 0, RGBA8, 31, 31, 2, 2, 0);
        glGenerateMipmap(TEX);
        check(
            "copy_mips",
            size(1) == [1, 1] && get(1)[0] == G && glGetError() == 0,
        );

        bind(rg);
        glCopyTexImage2D(TEX, 0, 0x8051, 0, 0, 2, 2, 0);
        glTexSubImage2D(TEX, 0, 0, 1, 1, 1, RGBA, UBYTE, B.as_ptr());
        check(
            "copy_edit",
            get(0)[..4] == [R, R, B, R] && glGetError() == 0,
        );
        bind(immutable);
        glTexStorage2D(TEX, 1, RGBA8, 2, 2);
        glCopyTexImage2D(TEX, 0, RGBA8, 0, 0, 1, 1, 0);
        check("copy_immutable", glGetError() == 0x502 && size(0) == [2, 2]);
        glCopyTexSubImage2D(TEX, 0, 0, 0, 0, 0, 2, 2);
        draw();
        check("copy_replace", exact(R, R, R, R) && glGetError() == 0);
        paint(5, 6, 2, 2, G);
        bind(first);
        glCopyTextureSubImage2D(immutable, 0, 0, 0, 5, 6, 2, 2);
        check(
            "copy_binding",
            get(0)[..16] == expected && glGetError() == 0,
        );
        bind(immutable);
        glCopyTexSubImage2D(TEX, 0, 1, 1, 10, 10, 1, 1);
        check(
            "copy_partial",
            get(0)[..4] == [G, G, G, R] && glGetError() == 0,
        );

        // On the Intel compatibility context the named update executes
        // immediately. The bound update reads the window on replay.
        let edits = glGenLists(1);
        glNewList(edits, 0x1300);
        glCopyTextureSubImage2D(immutable, 0, 0, 0, 5, 6, 2, 2);
        glCopyTexSubImage2D(TEX, 0, 1, 1, 5, 6, 1, 1);
        glEndList();
        check(
            "copy_list_named",
            get(0)[..4] == [G; 4] && glGetError() == 0,
        );
        paint(5, 6, 2, 2, B);
        glCallList(edits);
        glDeleteLists(edits, 1);
        check(
            "copy_list_sub",
            get(0)[..4] == [G, G, G, B] && glGetError() == 0,
        );

        let mut fb = 0;
        glGenFramebuffers(1, &mut fb);
        glBindFramebuffer(FB, fb);
        bind(second);
        glCopyTexImage2D(TEX, 0, RGBA8, 0, 0, 4, 4, 0);
        check(
            "copy_incomplete",
            glGetError() == 0x506 && size(0) == [2, 2],
        );
        bind(attach);
        let colors = [
            [10u8, 23, 56, 94],
            [66, 51, 70, 72],
            [99, 109, 142, 54],
            [174, 221, 233, 200],
        ];
        glTexImage2D(
            TEX,
            0,
            RGBA8 as i32,
            2,
            2,
            0,
            RGBA,
            UBYTE,
            colors.as_ptr().cast(),
        );
        glFramebufferTexture2D(FB, COLOR, TEX, attach, 0);
        bind(second);
        glCopyTexImage2D(TEX, 0, RGBA8, 0, 0, 2, 2, 0);
        check("copy_alpha", get(0)[..4] == colors && glGetError() == 0);
        glReadBuffer(0);
        glCopyTexImage2D(TEX, 0, RGBA8, 0, 0, 1, 1, 0);
        check("copy_none", glGetError() == 0x502 && size(0) == [2, 2]);
        glReadBuffer(COLOR);
        glCopyTexImage2D(TEX, 0, 0x81a6, 0, 0, 1, 1, 0);
        check("copy_nodepth", glGetError() == 0x502 && size(0) == [2, 2]);
        glBindFramebuffer(FB, 0);
        glDeleteFramebuffers(1, &fb);
        bind(depth);
        glClearDepth(0.25);
        glClearStencil(0x35);
        glClear(0x500);
        glCopyTexImage2D(TEX, 0, 0x88f0, 9, 13, 2, 1, 0);
        let mut packed = [0u32; 16];
        glGetTexImage(TEX, 0, 0x84f9, 0x84fa, packed.as_mut_ptr().cast());
        check(
            "copy_packed_tex",
            size(0) == [2, 1] && packed[..2] == [0x40000035; 2] && glGetError() == 0,
        );

        // Full replacement can be drawn and deleted before any CPU read.
        paint(0, 0, 1, 1, R);
        paint(1, 0, 1, 1, G);
        bind(first);
        glCopyTexImage2D(TEX, 0, RGBA8, 0, 0, 2, 1, 0);
        glClear(0x4000);
        draw();
        glDeleteTextures(7, names.as_ptr());
        check(
            "copy_colors",
            exact(R, G, R, G) && glGetError() == 0 && glIsTexture(first) == 0,
        );
        check("present", SwapBuffers(dc) != 0);
        Sleep(600);
        check(
            "copy_front",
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
