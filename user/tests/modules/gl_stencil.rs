//! Single-sample depth/stencil, including the two faces of a GPU-covered quad.
use super::*;

pub(super) unsafe fn verify(check: &mut impl FnMut(&str, bool)) {
    const FB: u32 = 0x8d40;
    const RB: u32 = 0x8d41;
    const BOTH: u32 = 0x821a;
    const ST: u32 = 0x8d20;
    const KEEP: u32 = 0x1e00;
    const REPLACE: u32 = 0x1e01;
    const TEST: u32 = 0xb90;
    // SAFETY: the WGL context is current, with no transfer buffers bound.
    // All reads have space for one pixel or a pair of aligned rows.
    unsafe {
        macro_rules! proc {
            ($name:ident, $($sig:tt)+)=>{
                let address=wglGetProcAddress(concat!(stringify!($name),"\0").as_ptr());
                if address<4||address==usize::MAX{check(stringify!($name),false);return}
                #[allow(non_snake_case)]
                let $name=core::mem::transmute::<usize,unsafe extern "system" fn $($sig)+>(address);
            }
        }

        proc!(glGenFramebuffers, (i32, *mut u32));
        proc!(glBindFramebuffer, (u32, u32));
        proc!(glDeleteFramebuffers, (i32, *const u32));
        proc!(glCheckFramebufferStatus,(u32)->u32);
        proc!(glGenRenderbuffers, (i32, *mut u32));
        proc!(glBindRenderbuffer, (u32, u32));
        proc!(glDeleteRenderbuffers, (i32, *const u32));
        proc!(glRenderbufferStorage, (u32, u32, i32, i32));
        proc!(glGetRenderbufferParameteriv, (u32, u32, *mut i32));
        proc!(glFramebufferRenderbuffer, (u32, u32, u32, u32));
        proc!(
            glGetFramebufferAttachmentParameteriv,
            (u32, u32, u32, *mut i32)
        );
        proc!(
            glBlitFramebuffer,
            (i32, i32, i32, i32, i32, i32, i32, i32, u32, u32)
        );
        proc!(glStencilFuncSeparate, (u32, u32, i32, u32));
        proc!(glStencilOpSeparate, (u32, u32, u32, u32));
        proc!(glStencilMaskSeparate, (u32, u32));
        proc!(glClearBufferiv, (u32, i32, *const i32));
        proc!(glClearBufferfi, (u32, i32, f32, i32));

        let mut frames = [0; 2];
        let mut rb = [0; 4];
        glGenFramebuffers(2, frames.as_mut_ptr());
        glGenRenderbuffers(4, rb.as_mut_ptr());
        let get = |key| {
            let mut v = 0;
            glGetIntegerv(key, &mut v);
            v as u32
        };
        let bits = |key| {
            let mut v = 0;
            glGetRenderbufferParameteriv(RB, key, &mut v);
            v
        };
        let attached = |point, key| {
            let mut v = 0;
            glGetFramebufferAttachmentParameteriv(FB, point, key, &mut v);
            v as u32
        };
        for i in 0..2 {
            glBindFramebuffer(FB, frames[i]);
            glBindRenderbuffer(RB, rb[i * 2]);
            glRenderbufferStorage(RB, 0x8058, 64, 64);
            glFramebufferRenderbuffer(FB, 0x8ce0, RB, rb[i * 2]);
            glBindRenderbuffer(RB, rb[i * 2 + 1]);
            glRenderbufferStorage(RB, 0x88f0, 64, 64);
            glFramebufferRenderbuffer(FB, BOTH, RB, rb[i * 2 + 1]);
        }
        check(
            "ds_complete",
            glCheckFramebufferStatus(FB) == 0x8cd5 && glGetError() == 0,
        );
        check(
            "ds_bits",
            bits(0x8d54) == 24 && bits(0x8d55) == 8 && get(0xd56) == 24 && get(0xd57) == 8,
        );
        check(
            "ds_attachments",
            attached(BOTH, 0x8cd1) == rb[3]
                && attached(ST, 0x8217) == 8
                && attached(0x8d00, 0x8216) == 24,
        );
        check(
            "ds_types",
            attached(ST, 0x8211) == 0x1405 && attached(0x8d00, 0x8211) == 0x8c17,
        );
        glViewport(0, 0, 64, 64);
        glDisable(0xb44);
        glDisable(0xc11);
        glDisable(0xb71);
        glDepthMask(1);
        glStencilMask(255);
        glClearColor(0., 0., 0., 1.);
        glClear(0x4000);
        glClearBufferfi(0x84f9, 0, 1., 0xa5);
        let packed = |x, y| {
            let mut word = 0u32;
            glReadPixels(x, y, 1, 1, 0x84f9, 0x84fa, (&mut word as *mut u32).cast());
            word
        };
        let index = |x, y| {
            let mut v = 0u8;
            glReadPixels(x, y, 1, 1, 0x1901, BYTE, &mut v);
            v
        };
        check("ds_packed", packed(2, 3) == 0xffffffa5 && glGetError() == 0);
        glEnable(0xc11);
        glScissor(1, 1, 2, 1);
        glStencilMask(15);
        glClearStencil(0x3c);
        glClear(0x400);
        glDisable(0xc11);
        glPixelStorei(0xd05, 4);
        let mut rows = [0xee; 8];
        glReadPixels(0, 0, 3, 2, 0x1901, BYTE, rows.as_mut_ptr());
        check(
            "ds_clear",
            rows == [0xa5, 0xa5, 0xa5, 0xee, 0xa5, 0xac, 0xac, 0xee],
        );
        glStencilMask(255);
        glClearBufferiv(0x1802, 0, &0x22);
        glEnable(TEST);
        glStencilFunc(0x207, 0x37, 255);
        glStencilOp(KEEP, KEEP, REPLACE);
        glStencilFuncSeparate(0x405, 0x207, 0x49, 255);
        glStencilOpSeparate(0x405, KEEP, KEEP, 0x150a);
        glStencilMaskSeparate(0x405, 0xf0);
        check(
            "ds_back_state",
            get(0x8ca3) == 0x49
                && get(0x8803) == 0x150a
                && get(0x8ca5) == 0xf0
                && get(0xb97) == 0x37,
        );
        let draw = || {
            glBegin(4);
            for (x, y) in [
                (-1., -1.),
                (1., -1.),
                (1., 1.),
                (-1., -1.),
                (-1., 1.),
                (1., 1.),
            ] {
                glVertex2f(x, y);
            }
            glEnd();
        };
        glColor4f(1., 0., 0., 1.);
        draw();
        check(
            "ds_faces",
            index(42, 8) == 0x37 && index(8, 42) == 0xd2 && glGetError() == 0,
        );
        glStencilMask(255);
        glStencilFunc(0x202, 7, 15);
        glStencilOp(0x1e02, 0x1e03, 0x8507);
        glColor4f(0., 1., 0., 1.);
        draw();
        check(
            "ds_test",
            index(42, 8) == 0x38
                && index(8, 42) == 0xd3
                && pixel(42, 8)[1] == 255
                && pixel(8, 42)[0] == 255,
        );
        glEnable(0xb71);
        glDepthFunc(0x201);
        glClearBufferfi(0x84f9, 0, 0., 0x17);
        draw();
        check(
            "ds_depth_fail",
            packed(42, 8) == 0x16 && packed(8, 42) == 0x16,
        );
        glEnable(0xbc0);
        glAlphaFunc(0x200, 0.);
        draw();
        glDisable(0xbc0);
        check("ds_alpha_fail", packed(42, 8) == 0x16 && glGetError() == 0);
        glDisable(0xb71);
        glStencilFunc(0x207, 0, 0);
        glClearBufferiv(0x1802, 0, &255);
        draw();
        let wrapped = index(42, 8) == 0;
        glStencilOp(KEEP, KEEP, 0x8508);
        draw();
        check("ds_wrap", wrapped && index(42, 8) == 255);
        glDisable(TEST);
        glBindFramebuffer(0x8ca9, frames[0]);
        glClearBufferfi(0x84f9, 0, 1., 0x12);
        glStencilMask(0);
        glBlitFramebuffer(0, 0, 64, 64, 0, 0, 64, 64, 0x400, 0x2600);
        glBindFramebuffer(0x8ca8, frames[0]);
        check("ds_blit", packed(4, 5) == 0xffffffff && glGetError() == 0);
        glBindFramebuffer(0x8ca8, frames[1]);
        glBlitFramebuffer(0, 0, 64, 64, 0, 0, 64, 64, 0x500, 0x2600);
        glBindFramebuffer(0x8ca8, frames[0]);
        check("ds_blit_both", packed(4, 5) == 255 && glGetError() == 0);
        glFramebufferRenderbuffer(FB, ST, RB, 0);
        let _ = attached(BOTH, 0x8cd1);
        check(
            "ds_split",
            glGetError() == 0x502 && attached(0x8d00, 0x8cd1) == rb[1] && get(0xd57) == 0,
        );
        let _ = index(0, 0);
        check("ds_missing", glGetError() == 0x502);
        glFramebufferRenderbuffer(FB, BOTH, RB, rb[1]);
        let _ = attached(BOTH, 0x8211);
        check("ds_component_error", glGetError() == 0x502);
        glStencilMask(255);
        glBindRenderbuffer(RB, rb[1]);
        glRenderbufferStorage(RB, 0x8cad, 64, 64);
        glClearBufferfi(0x84f9, 0, 0.125, 0x77);
        let mut words = [0u32; 2];
        glReadPixels(0, 0, 1, 1, 0x84f9, 0x8dad, words.as_mut_ptr().cast());
        check(
            "ds_float",
            words[0] == 0.125f32.to_bits() && words[1] & 255 == 0x77 && glGetError() == 0,
        );
        check(
            "ds_float_types",
            attached(0x8d00, 0x8211) == 0x1406 && attached(ST, 0x8211) == 0x1405,
        );
        glStencilFuncSeparate(0x402, 0x207, 123, 255);
        check("ds_invalid_face", glGetError() == 0x500 && get(0xb97) == 0);
        glStencilOpSeparate(0x408, KEEP, KEEP, 0xffff);
        check(
            "ds_invalid_op",
            glGetError() == 0x500 && get(0xb96) == 0x8508 && get(0x8803) == 0x8508,
        );
        glDeleteRenderbuffers(1, &rb[1]);
        check(
            "ds_delete",
            attached(ST, 0x8cd0) == 0 && attached(0x8d00, 0x8cd0) == 0,
        );
        glBindRenderbuffer(RB, rb[3]);
        glRenderbufferStorage(RB, 0x8d48, 64, 64);
        glFramebufferRenderbuffer(FB, ST, RB, rb[3]);
        glClearBufferiv(0x1802, 0, &0x82);
        check(
            "ds_standalone",
            glCheckFramebufferStatus(FB) == 0x8cd5
                && index(0, 0) == 0x82
                && get(0xd56) == 0
                && glGetError() == 0,
        );
        check("ds_s8_type", attached(ST, 0x8211) == 0x1405);
        glDeleteFramebuffers(2, frames.as_ptr());
        glDeleteRenderbuffers(4, rb.as_ptr());
        check(
            "ds_cleanup",
            get(0x8ca6) == 0 && get(0x8ca7) == 0 && glGetError() == 0,
        );
    }
}
