//! Packed depth-stencil texture transfers, attachment storage and lifetime.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
const TEX: u32 = 0xde1;
const FB: u32 = 0x8d40;
const BOTH: u32 = 0x821a;
const ST: u32 = 0x8d20;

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
        proc!(glDeleteFramebuffers, (i32, *const u32));
        proc!(glBindFramebuffer, (u32, u32));
        proc!(glCheckFramebufferStatus,(u32)->u32);
        proc!(glFramebufferTexture2D, (u32, u32, u32, u32, i32));
        proc!(
            glGetFramebufferAttachmentParameteriv,
            (u32, u32, u32, *mut i32)
        );
        proc!(glClearBufferiv, (u32, i32, *const i32));
        proc!(glClearBufferfi, (u32, i32, f32, i32));

        let mut frame = 0;
        glGenFramebuffers(1, &mut frame);
        glBindFramebuffer(FB, frame);
        glDrawBuffer(0);
        glReadBuffer(0);
        let mut words = [0u32; 2];
        let attached = |point, key| {
            let mut v = 0;
            glGetFramebufferAttachmentParameteriv(FB, point, key, &mut v);
            v as u32
        };
        let packed = |x, y| {
            let mut word = 0u32;
            glReadPixels(x, y, 1, 1, 0x84f9, 0x84fa, (&mut word as *mut u32).cast());
            word
        };

        // Packed texture uploads have the same two attachment points as
        // renderbuffers. The second row starts after one word of padding.
        let mut tex = 0;
        glGenTextures(1, &mut tex);
        glBindTexture(TEX, tex);
        glPixelStorei(0xcf5, 8);
        let info = |key| {
            let mut value = -1;
            glGetTexLevelParameteriv(TEX, 0, key, &mut value);
            value
        };
        let data = [0x123456ab_u32, 0, 0x65432119];
        glTexImage2D(
            TEX,
            0,
            0x88f0,
            1,
            2,
            0,
            0x84f9,
            0x84fa,
            data.as_ptr().cast(),
        );
        glFramebufferTexture2D(FB, BOTH, TEX, tex, 0);
        check(
            "dstex_bits",
            info(0x884a) == 24 && info(0x88f1) == 8 && info(0x8c16) == 0x8c17 && glGetError() == 0,
        );
        check(
            "dstex_bind",
            glCheckFramebufferStatus(FB) == 0x8cd5
                && attached(BOTH, 0x8cd1) == tex
                && attached(ST, 0x8217) == 8
                && attached(0x8d00, 0x8216) == 24
                && glGetError() == 0,
        );
        // The stencil plane stays unsigned integer when the same
        // attached texture changes its depth representation below.
        let types = |depth| {
            attached(0x8d00, 0x8211) == depth && attached(ST, 0x8211) == 0x1405 && glGetError() == 0
        };
        check("dstex_types", types(0x8c17));
        let _ = attached(BOTH, 0x8211);
        check("dstex_combined_type", glGetError() == 0x502);
        check(
            "dstex_rows",
            (0..2).all(|y| {
                let v = packed(0, y);
                let expected = data[2 * y as usize];
                // Intel Windows readback can differ by one depth unit.
                v as u8 == expected as u8 && (v >> 8).abs_diff(expected >> 8) <= 1
            }) && glGetError() == 0,
        );
        glTexSubImage2D(TEX, 0, 0, 1, 1, 1, 0x84f9, 0x84fa, data.as_ptr().cast());
        glStencilMask(15);
        glClearBufferiv(0x1802, 0, &5);
        check(
            "dstex_mask",
            packed(0, 1) == 0x123456a5 && glGetError() == 0,
        );
        glDepthMask(1);
        glClearDepth(1.);
        glClear(0x100);
        check(
            "dstex_clear",
            packed(0, 0) == 0xffffffa5 && glGetError() == 0,
        );
        glStencilMask(255);
        glTexSubImage2D(TEX, 0, 0, 2, 1, 1, 0x84f9, 0x84fa, data.as_ptr().cast());
        check(
            "dstex_bounds",
            glGetError() == 0x501 && packed(0, 1) == 0xffffffa5,
        );
        glTexImage2D(TEX, 0, 0x8058, 1, 2, 0, 0x84f9, 0x84fa, null());
        check("dstex_mismatch", glGetError() == 0x502 && info(0x88f1) == 8);
        let pair = [0.125f32.to_bits(), 0xdeadbe77];
        glTexImage2D(
            TEX,
            0,
            0x8cad,
            1,
            1,
            0,
            0x84f9,
            0x8dad,
            pair.as_ptr().cast(),
        );
        glReadPixels(0, 0, 1, 1, 0x84f9, 0x8dad, words.as_mut_ptr().cast());
        check(
            "dstex_float",
            info(0x884a) == 32
                && info(0x8c16) == 0x1406
                && info(0x88f1) == 8
                && words[0] == pair[0]
                && words[1] & 255 == 0x77
                && glGetError() == 0,
        );
        check("dstex_float_types", types(0x1406));
        glClearBufferfi(0x84f9, 0, 0.75, 0x37);
        glReadPixels(0, 0, 1, 1, 0x84f9, 0x8dad, words.as_mut_ptr().cast());
        check(
            "dstex_both",
            words[0] == 0.75f32.to_bits() && words[1] & 255 == 0x37 && glGetError() == 0,
        );
        glDeleteTextures(1, &tex);
        check(
            "dstex_delete",
            attached(ST, 0x8cd0) == 0 && attached(0x8d00, 0x8cd0) == 0 && glGetError() == 0,
        );
        glPixelStorei(0xcf5, 4);
        glDeleteFramebuffers(1, &frame);
        check("present", SwapBuffers(dc) != 0);
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
