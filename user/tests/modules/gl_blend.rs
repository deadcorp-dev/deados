//! OpenGL 4.0 indexed blend state, window drawing and sparse MRT routing.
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
        proc!(glBlendFunci, (u32, u32, u32));
        proc!(glBlendFuncSeparatei, (u32, u32, u32, u32, u32));
        proc!(glBlendEquationi, (u32, u32));
        proc!(glBlendEquationSeparatei, (u32, u32, u32));
        proc!(glBlendFunciARB, (u32, u32, u32));
        proc!(glBlendFuncSeparateiARB, (u32, u32, u32, u32, u32));
        proc!(glBlendEquationiARB, (u32, u32));
        proc!(glBlendEquationSeparateiARB, (u32, u32, u32));
        proc!(glBlendEquation, (u32));
        proc!(glBlendFuncSeparate, (u32, u32, u32, u32));
        proc!(glBlendEquationSeparate, (u32, u32));
        proc!(glGetIntegeri_v, (u32, u32, *mut i32));
        proc!(glGetBooleani_v, (u32, u32, *mut u8));
        const ADD: u32 = 0x8006;
        const MIN: u32 = 0x8007;
        const MAX: u32 = 0x8008;
        const SUB: u32 = 0x800a;
        const REV: u32 = 0x800b;
        const KEYS: [u32; 6] = [0x80c9, 0x80c8, 0x80cb, 0x80ca, 0x8009, 0x883d];
        let get = |key| {
            let mut out = -1;
            glGetIntegerv(key, &mut out);
            out as u32
        };
        let state = |index| {
            KEYS.map(|key| {
                let mut values = [-1; 4];
                glGetIntegeri_v(key, index, values.as_mut_ptr());
                if values[1..] == [-1; 3] {
                    values[0] as u32
                } else {
                    u32::MAX
                }
            })
        };
        let count = get(0x8824);
        let defaults = [1, 0, 1, 0, ADD, ADD];
        check(
            "blend_defaults",
            (3..=32).contains(&count)
                && (0..count).all(|i| state(i) == defaults)
                && glGetError() == 0,
        );
        glBlendFuncSeparatei(2, 0x302, 0x303, 1, 0);
        glBlendEquationSeparatei(2, SUB, MAX);
        glBlendFunci(0, 1, 1);
        glBlendEquationi(0, REV);
        let left = [1, 1, 1, 1, REV, REV];
        let third = [0x302, 0x303, 1, 0, SUB, MAX];
        check(
            "blend_indexed",
            state(2) == third
                && state(0) == left
                && state(1) == defaults
                && KEYS.map(get) == left
                && glGetError() == 0,
        );
        let mut flags = [7; 2];
        glGetBooleani_v(0x80ca, 2, flags.as_mut_ptr());
        check("blend_boolean", flags == [0, 7] && glGetError() == 0);
        glBlendEquationi(count, MAX);
        check("blend_bad_index", glGetError() == 0x501);
        glBlendFuncSeparatei(u32::MAX, 0, 0, 0, 0);
        check("blend_bad_slot", glGetError() == 0x501);
        glBlendEquationSeparatei(2, ADD, 0xdead);
        check("blend_bad_mode", glGetError() == 0x500 && state(2) == third);
        glBlendFuncSeparatei(2, 1, 0, 1, 0xdead);
        check(
            "blend_bad_factor",
            glGetError() == 0x500 && state(2) == third,
        );
        let mut guard = -1;
        glGetIntegeri_v(0x8009, count, &mut guard);
        check("blend_bad_get", glGetError() == 0x501 && guard == -1);
        glBlendFuncSeparate(0, 1, 1, 0);
        glBlendEquationSeparate(MIN, MAX);
        check(
            "blend_all",
            (0..count).all(|i| state(i) == [0, 1, 1, 0, MIN, MAX]) && glGetError() == 0,
        );
        glBlendFunciARB(0, 1, 1);
        glBlendEquationiARB(0, REV);
        glBlendFuncSeparateiARB(2, 0x302, 0x303, 1, 0);
        glBlendEquationSeparateiARB(2, SUB, MAX);
        check(
            "blend_aliases",
            state(0) == left && state(2) == third && glGetError() == 0,
        );
        glEnable(0xbe2);
        glClearColor(1., 1., 1., 1.);
        glClear(0x4100);
        let rect = |a, b| {
            glBegin(4);
            for [x, y] in [[a, -1.], [b, -1.], [b, 1.], [a, -1.], [b, 1.], [a, 1.]] {
                glVertex3f(x, y, 0.);
            }
            glEnd();
        };
        // Changing slot 2 must leave the window's reverse subtraction intact.
        glColor3f(0., 1., 1.);
        rect(-1., 0.);
        glBlendFunci(0, 1, 0);
        glBlendEquationi(0, ADD);
        glColor3f(0., 1., 0.);
        rect(0., 1.);
        let mut pixels = [0u8; 256];
        glReadPixels(0, 16, 64, 1, 0x1908, 0x1401, pixels.as_mut_ptr());
        check(
            "blend_window",
            pixels
                .chunks_exact(4)
                .enumerate()
                .all(|(i, p)| p[..3] == if i < 32 { [255, 0, 0] } else { [0, 255, 0] })
                && glGetError() == 0,
        );
        check("present", SwapBuffers(dc) != 0);
        Sleep(1200);
        proc!(glGenFramebuffers, (i32, *mut u32));
        proc!(glDeleteFramebuffers, (i32, *const u32));
        proc!(glBindFramebuffer, (u32, u32));
        proc!(glGenRenderbuffers, (i32, *mut u32));
        proc!(glBindRenderbuffer, (u32, u32));
        proc!(glDeleteRenderbuffers, (i32, *const u32));
        proc!(glRenderbufferStorage, (u32, u32, i32, i32));
        proc!(glFramebufferRenderbuffer, (u32, u32, u32, u32));
        proc!(glCheckFramebufferStatus,(u32)->u32);
        proc!(glDrawBuffers, (i32, *const u32));
        const FB: u32 = 0x8d40;
        const RB: u32 = 0x8d41;
        const A: u32 = 0x8ce0;
        const B: u32 = A + 1;
        let mut f = 0;
        let mut r = [0; 2];
        glGenFramebuffers(1, &mut f);
        glBindFramebuffer(FB, f);
        glGenRenderbuffers(2, r.as_mut_ptr());
        for (i, id) in r.into_iter().enumerate() {
            glBindRenderbuffer(RB, id);
            glRenderbufferStorage(RB, 0x8058, 8, 8);
            glFramebufferRenderbuffer(FB, A + i as u32, RB, id);
        }
        glDrawBuffers(3, [B, 0, A].as_ptr());
        check(
            "blend_targets",
            glCheckFramebufferStatus(FB) == 0x8cd5 && glGetError() == 0,
        );
        glViewport(0, 0, 8, 8);
        let read = |target| {
            let mut pixel = [0; 4];
            glReadBuffer(target);
            glReadPixels(3, 5, 1, 1, 0x1908, 0x1401, pixel.as_mut_ptr());
            pixel
        };
        // The fixed-function fragment color is broadcast to both outputs.
        // Slot zero adds RGB but keeps destination alpha. Slot two subtracts
        // source from destination and writes source alpha.
        glBlendFuncSeparatei(0, 1, 1, 0, 1);
        glBlendEquationi(0, ADD);
        glBlendFuncSeparatei(2, 1, 1, 1, 0);
        glBlendEquationSeparatei(2, REV, ADD);
        glClearColor(0., 0., 1., 0.);
        glClear(0x4000);
        glColor4f(1., 0., 0., 1.);
        rect(-1., 1.);
        let magenta = [255, 0, 255, 0];
        let blue = [0, 0, 255, 255];
        check(
            "blend_routes",
            read(B) == magenta && read(A) == blue && glGetError() == 0,
        );
        glDrawBuffers(3, [A, 0, B].as_ptr());
        glClear(0x4000);
        rect(-1., 1.);
        check(
            "blend_rerouted",
            read(A) == magenta && read(B) == blue && glGetError() == 0,
        );
        glBlendFunc(1, 0);
        glBlendEquation(ADD);
        check(
            "blend_reset",
            (0..count).all(|i| state(i) == defaults) && glGetError() == 0,
        );
        glBindFramebuffer(FB, 0);
        glDeleteFramebuffers(1, &f);
        glDeleteRenderbuffers(2, r.as_ptr());
        check("blend_delete", glGetError() == 0);
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
