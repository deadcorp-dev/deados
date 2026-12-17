//! Linear and sRGB attachments in the same context. All readbacks are
//! raw bytes so encoding errors cannot cancel out in a later sample.
use super::*;

pub(super) unsafe fn verify(check: &mut impl FnMut(&str, bool)) {
    const FB: u32 = 0x8d40;
    const RB: u32 = 0x8d41;
    const DRAW: u32 = 0x8ca9;
    const READ: u32 = 0x8ca8;
    const COLOR: u32 = 0x8ce0;
    const SRGB: u32 = 0x8db9;
    const MASK: u32 = 0x4000;
    // SAFETY: the caller made the WGL context current. No pack/unpack
    // buffers are bound and the readback rows are tightly packed RGBA8.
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
        proc!(
            glGetFramebufferAttachmentParameteriv,
            (u32, u32, u32, *mut i32)
        );
        proc!(glFramebufferTexture2D, (u32, u32, u32, u32, i32));
        proc!(glGenRenderbuffers, (i32, *mut u32));
        proc!(glBindRenderbuffer, (u32, u32));
        proc!(glDeleteRenderbuffers, (i32, *const u32));
        proc!(glRenderbufferStorage, (u32, u32, i32, i32));
        proc!(glFramebufferRenderbuffer, (u32, u32, u32, u32));
        proc!(glDrawBuffers, (i32, *const u32));
        proc!(glClearBufferfv, (u32, i32, *const f32));
        proc!(
            glBlitFramebuffer,
            (i32, i32, i32, i32, i32, i32, i32, i32, u32, u32)
        );
        let encoding = |point| {
            let mut value = -1;
            glGetFramebufferAttachmentParameteriv(FB, point, 0x8210, &mut value);
            value
        };
        let draw = || {
            glBegin(6);
            for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
                glTexCoord2f(u, v);
                glVertex2f(2. * u - 1., 2. * v - 1.);
            }
            glEnd();
        };
        let solid = |expected: [u8; 4]| {
            let mut result = true;
            for y in 0..64 {
                let mut row = [0; 256];
                glReadPixels(0, y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
                result &= row.chunks_exact(4).all(|p| p == expected);
            }
            result && glGetError() == 0
        };
        let mut f = [0; 2];
        let mut rb = [0; 2];
        let mut tex = 0;
        glGenFramebuffers(2, f.as_mut_ptr());
        glGenRenderbuffers(2, rb.as_mut_ptr());
        glGenTextures(1, &mut tex);
        glBindTexture(TEX, tex);
        glTexParameteri(TEX, 0x2800, 0x2600);
        glTexParameteri(TEX, 0x2801, 0x2600);
        glTexImage2D(TEX, 0, 0x8c43, 64, 64, 0, RGBA, BYTE, null());
        glBindFramebuffer(FB, f[0]);
        glFramebufferTexture2D(FB, COLOR, TEX, tex, 0);
        glBindRenderbuffer(RB, rb[0]);
        glRenderbufferStorage(RB, 0x8058, 64, 64);
        glFramebufferRenderbuffer(FB, COLOR + 1, RB, rb[0]);
        glDrawBuffers(2, [COLOR, COLOR + 1].as_ptr());
        check(
            "srgb_mixed",
            glCheckFramebufferStatus(FB) == 0x8cd5
                && encoding(COLOR) == 0x8c40
                && encoding(COLOR + 1) == 0x2601
                && glGetError() == 0,
        );
        check("srgb_default", glIsEnabled(SRGB) == 0 && glGetError() == 0);
        glClearColor(0.502, 0.25, 0.001, 0.25);
        glClear(MASK);
        check("srgb_disabled", solid([128, 64, 0, 64]));
        glEnable(SRGB);
        let mut enabled = 0;
        glGetIntegerv(SRGB, &mut enabled);
        check(
            "srgb_enable",
            glIsEnabled(SRGB) != 0 && enabled == 1 && glGetError() == 0,
        );
        glClear(MASK);
        check("srgb_clear", solid([188, 137, 3, 64]));
        glReadBuffer(COLOR + 1);
        check("srgb_linear_clear", solid([128, 64, 0, 64]));
        glReadBuffer(COLOR);
        glColorMask(1, 0, 1, 0);
        glClearBufferfv(0x1800, 0, [0.25, 0., 0.5, 1.].as_ptr());
        check("srgb_clear_mask", solid([137, 137, 188, 64]));
        glColorMask(1, 1, 1, 1);
        glDrawBuffer(COLOR);
        glColor4f(0.5, 0.25, 0.001, 0.25);
        draw();
        check("srgb_draw", solid([188, 137, 3, 64]));
        glClearColor(0., 0., 1., 1.);
        glClear(MASK);
        glEnable(0xbe2);
        glBlendFunc(0x302, 0x303);
        glColor4f(1., 0., 0., 80. / 255.);
        draw();
        check("srgb_blend", solid([152, 0, 216, 200]));
        glDisable(0xbe2);
        glBlendFunc(1, 0);
        glBindFramebuffer(FB, f[1]);
        glBindRenderbuffer(RB, rb[1]);
        glRenderbufferStorage(RB, 0x8c43, 64, 64);
        glFramebufferRenderbuffer(FB, COLOR, RB, rb[1]);
        check(
            "srgb_rb",
            glCheckFramebufferStatus(FB) == 0x8cd5
                && encoding(COLOR) == 0x8c40
                && glGetError() == 0,
        );
        glClearColor(0.502, 0.25, 0.001, 0.25);
        glClear(MASK);
        check("srgb_rb_clear", solid([188, 137, 3, 64]));
        // Copy from encoded to linear, then reverse direction.
        glBindFramebuffer(DRAW, f[0]);
        glDrawBuffer(COLOR + 1);
        let copy = || glBlitFramebuffer(0, 0, 64, 64, 0, 0, 64, 64, MASK, 0x2600);
        copy();
        glBindFramebuffer(READ, f[0]);
        glReadBuffer(COLOR + 1);
        check("srgb_blit_read", solid([128, 64, 0, 64]));
        glBindFramebuffer(DRAW, f[1]);
        copy();
        glBindFramebuffer(READ, f[1]);
        check("srgb_blit_write", solid([188, 137, 0, 64]));
        glDisable(SRGB);
        glBindFramebuffer(DRAW, f[0]);
        copy();
        glBindFramebuffer(READ, f[0]);
        check("srgb_raw_copy", solid([188, 137, 0, 64]));
        // Sample the texture into the linear renderbuffer with conversion
        // disabled. Texture sampling is independent of framebuffer state.
        glBindFramebuffer(FB, f[1]);
        glRenderbufferStorage(RB, 0x8058, 64, 64);
        check(
            "srgb_rb_redefined",
            encoding(COLOR) == 0x2601 && glCheckFramebufferStatus(FB) == 0x8cd5,
        );
        glColor4f(1., 1., 1., 1.);
        glEnable(TEX);
        draw();
        glDisable(TEX);
        check("srgb_second_pass", solid([80, 0, 175, 200]));
        // Scale a two-color stripe pattern into one column. Decoding after
        // filtering would give a much darker result.
        let stripe = [0u8, 0, 0, 32, 188, 188, 188, 160];
        glBindFramebuffer(READ, f[0]);
        glReadBuffer(COLOR);
        glTexImage2D(TEX, 0, 0x8c43, 2, 1, 0, RGBA, BYTE, stripe.as_ptr());
        glEnable(SRGB);
        glBlitFramebuffer(0, 0, 2, 1, 0, 0, 1, 1, MASK, 0x2601);
        glBindFramebuffer(READ, f[1]);
        check(
            "srgb_blit_linear",
            pixel(0, 0) == [64, 64, 64, 96] && glGetError() == 0,
        );
        glDisable(SRGB);
        glBindFramebuffer(FB, 0);
        glDeleteTextures(1, &tex);
        glDeleteFramebuffers(2, f.as_ptr());
        glDeleteRenderbuffers(2, rb.as_ptr());
        check("srgb_release", glGetError() == 0);
    }
}
