//! Immutable texture storage, direct state access and texture units.
#![no_std]
#![no_main]
mod gl_rgtc;
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};

const PACK: u32 = 0x88eb;
const UNPACK: u32 = 0x88ec;
const TEX: u32 = 0xde1;
const RGBA: u32 = 0x1908;
const UBYTE: u32 = 0x1401;

unsafe fn integer(name: u32) -> i32 {
    let mut value = -1;
    unsafe { glGetIntegerv(name, &mut value) };
    value
}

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
        const MS: u32 = 0x9100;
        const RGBA8: u32 = 0x8058;
        const IMMUTABLE: u32 = 0x912f;
        const LEVELS: u32 = 0x82df;
        const BOUND: u32 = 0x8069;
        const RED: [u8; 4] = [255, 0, 0, 255];
        const GREEN: [u8; 4] = [0, 255, 0, 255];

        proc!(glActiveTexture, (u32));
        proc!(glStencilFuncSeparate, (u32, u32, i32, u32));
        proc!(glCreateTextures, (u32, i32, *mut u32));
        proc!(glBindTextureUnit, (u32, u32));
        proc!(glBindTextures, (u32, i32, *const u32));
        proc!(glTexStorage2D, (u32, i32, u32, i32, i32));
        proc!(glTextureStorage2D, (u32, i32, u32, i32, i32));
        proc!(glTextureParameteri, (u32, u32, i32));
        proc!(glTextureParameterf, (u32, u32, f32));
        proc!(glTextureParameteriv, (u32, u32, *const i32));
        proc!(glTextureParameterfv, (u32, u32, *const f32));
        proc!(glGetTextureParameteriv, (u32, u32, *mut i32));
        proc!(glGetTextureParameterfv, (u32, u32, *mut f32));
        proc!(glGetTextureLevelParameteriv, (u32, i32, u32, *mut i32));
        proc!(glGetTextureLevelParameterfv, (u32, i32, u32, *mut f32));
        proc!(glGenerateTextureMipmap, (u32));
        proc!(
            glTextureSubImage2D,
            (u32, i32, i32, i32, i32, i32, u32, u32, *const u8)
        );
        proc!(
            glCopyTextureSubImage2D,
            (u32, i32, i32, i32, i32, i32, i32, i32)
        );
        proc!(glGetTextureImage, (u32, i32, u32, u32, i32, *mut u8));
        proc!(
            glGetTextureSubImage,
            (
                u32,
                i32,
                i32,
                i32,
                i32,
                i32,
                i32,
                i32,
                u32,
                u32,
                i32,
                *mut u8
            )
        );
        let param = |name, key| {
            let mut value = -1;
            glGetTextureParameteriv(name, key, &mut value);
            value
        };
        let level = |name, n, key| {
            let mut value = -1;
            glGetTextureLevelParameteriv(name, n, key, &mut value);
            value
        };
        let mut objects = [0; 6];
        glGenTextures(1, &mut objects[0]);
        glCreateTextures(TEX, 4, objects.as_mut_ptr().add(1));
        glCreateTextures(MS, 1, &mut objects[5]);
        let [reserved, color, spare, packed, compressed, samples] = objects;
        check(
            "texture_names",
            glIsTexture(reserved) == 0
                && objects[1..].iter().all(|&id| glIsTexture(id) != 0)
                && glGetError() == 0,
        );
        glTextureStorage2D(reserved, 1, RGBA8, 2, 2);
        check(
            "uncreated",
            glGetError() == 0x502 && glIsTexture(reserved) == 0,
        );
        glTexStorage2D(TEX, 1, RGBA8, 1, 1);
        check("default_storage", glGetError() == 0x502);
        glBindTexture(TEX, reserved);
        glTexImage2D(TEX, 0, RGBA8 as i32, 2, 2, 0, RGBA, UBYTE, null());
        glTexStorage2D(TEX, 2, RGBA8, 3, 5);
        let mut levels = -1;
        glGetTexParameteriv(TEX, LEVELS, &mut levels);
        check(
            "bound_storage",
            levels == 2
                && level(reserved, 1, 0x1000) == 1
                && level(reserved, 1, 0x1001) == 2
                && glGetError() == 0,
        );
        glTexImage2D(TEX, 0, RGBA8 as i32, 2, 2, 0, RGBA, UBYTE, null());
        check(
            "no_redefine",
            glGetError() == 0x502 && level(reserved, 0, 0x1000) == 3,
        );
        glTexStorage2D(TEX, 1, RGBA8, 1, 1);
        check("no_reallocate", glGetError() == 0x502);
        glTextureStorage2D(color, 0, RGBA8, 4, 4);
        check("no_levels", glGetError() == 0x501);
        glTextureStorage2D(color, 1, RGBA8, 0, 4);
        check("no_width", glGetError() == 0x501);
        glTextureStorage2D(color, 4, RGBA8, 4, 4);
        check("excess_levels", glGetError() == 0x502);
        glTextureStorage2D(color, 1, RGBA, 4, 4);
        check("unsized", glGetError() == 0x500);
        check(
            "rollback",
            param(color, IMMUTABLE) == 0
                && param(color, LEVELS) == 0
                && level(color, 0, 0x1000) == 0
                && glGetError() == 0,
        );
        glTextureStorage2D(color, 2, RGBA8, 8, 4);
        check(
            "immutable",
            param(color, IMMUTABLE) == 1
                && param(color, LEVELS) == 2
                && param(color, 0x813d) == 1000
                && glGetError() == 0,
        );
        let mut height = -1.;
        glGetTextureLevelParameterfv(color, 1, 0x1001, &mut height);
        check(
            "mip_extent",
            level(color, 1, 0x1000) == 4
                && height == 2.
                && level(color, 1, 0x1003) == RGBA8 as i32
                && level(color, 2, 0x1000) == 0
                && glGetError() == 0,
        );
        glTextureParameteri(color, 0x813c, 6);
        glTextureParameteri(color, 0x813d, 0);
        check(
            "requested_levels",
            param(color, 0x813c) == 6 && param(color, 0x813d) == 0 && glGetError() == 0,
        );
        glTextureParameteri(color, 0x813c, 0);
        glTextureParameteriv(color, 0x813d, &1000);
        glTextureParameterf(color, 0x8501, 0.5);
        let border = [0., 0.25, 0.5, 1.];
        glTextureParameterfv(color, 0x1004, border.as_ptr());
        let mut got = [-1.; 4];
        let mut bias = 0.;
        glGetTextureParameterfv(color, 0x1004, got.as_mut_ptr());
        glGetTextureParameterfv(color, 0x8501, &mut bias);
        check(
            "filter_state",
            got == border && bias == 0.5 && glGetError() == 0,
        );
        proc!(glTextureParameterIiv, (u32, u32, *const i32));
        proc!(glTextureParameterIuiv, (u32, u32, *const u32));
        proc!(glGetTextureParameterIiv, (u32, u32, *mut i32));
        proc!(glGetTextureParameterIuiv, (u32, u32, *mut u32));
        let signed = [-1, 2, -300, 4];
        let unsigned = [0, 255, 1 << 31, u32::MAX];
        let mut iv = [0; 4];
        let mut uv = [0; 4];
        glTextureParameterIiv(spare, 0x1004, signed.as_ptr());
        glGetTextureParameterIiv(spare, 0x1004, iv.as_mut_ptr());
        glTextureParameterIuiv(spare, 0x1004, unsigned.as_ptr());
        glGetTextureParameterIuiv(spare, 0x1004, uv.as_mut_ptr());
        check(
            "integer_borders",
            signed == iv && unsigned == uv && glGetError() == 0,
        );
        glTextureParameterf(color, 0x8501, 0.);
        glTextureSubImage2D(color, 0, 0, 0, 8, 4, RGBA, UBYTE, [RED; 32].as_ptr().cast());
        glGenerateTextureMipmap(color);
        let mut mip = [[0u8; 4]; 8];
        glGetTextureImage(color, 1, RGBA, UBYTE, 32, mip.as_mut_ptr().cast());
        check(
            "partial_chain",
            mip == [RED; 8] && level(color, 2, 0x1000) == 0 && glGetError() == 0,
        );
        glTextureSubImage2D(
            color,
            1,
            3,
            1,
            2,
            1,
            RGBA,
            UBYTE,
            [GREEN; 2].as_ptr().cast(),
        );
        check("update_overrun", glGetError() == 0x501);
        glGetTextureImage(color, 1, RGBA, UBYTE, 31, mip.as_mut_ptr().cast());
        check("short_read", glGetError() == 0x502);
        glTextureSubImage2D(
            color,
            1,
            1,
            0,
            2,
            2,
            RGBA,
            UBYTE,
            [GREEN; 4].as_ptr().cast(),
        );
        let mut crop = [[0xa5u8; 4]; 8];
        glPixelStorei(0xd02, 4);
        glPixelStorei(0xd04, 1);
        glGetTextureSubImage(
            color,
            1,
            1,
            0,
            0,
            2,
            2,
            1,
            RGBA,
            UBYTE,
            28,
            crop.as_mut_ptr().cast(),
        );
        let pad = [0xa5; 4];
        check(
            "strided_crop",
            crop == [pad, GREEN, GREEN, pad, pad, GREEN, GREEN, pad] && glGetError() == 0,
        );
        glPixelStorei(0xd02, 0);
        glPixelStorei(0xd04, 0);
        glGetTextureSubImage(
            color,
            1,
            3,
            0,
            0,
            2,
            2,
            1,
            RGBA,
            UBYTE,
            32,
            crop.as_mut_ptr().cast(),
        );
        check("crop_bounds", glGetError() == 0x501);
        glGetTextureSubImage(
            color,
            1,
            0,
            0,
            1,
            1,
            1,
            1,
            RGBA,
            UBYTE,
            32,
            crop.as_mut_ptr().cast(),
        );
        check("crop_layer", glGetError() == 0x501);
        glGetTextureImage(color, 1, RGBA, UBYTE, 32, mip.as_mut_ptr().cast());
        check(
            "sub_upload",
            mip == [RED, GREEN, GREEN, RED, RED, GREEN, GREEN, RED] && glGetError() == 0,
        );
        check(
            "preserve_binding",
            integer(BOUND) == reserved as i32 && glGetError() == 0,
        );
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glBindBuffer, (u32, u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glGetBufferSubData, (u32, isize, isize, *mut u8));
        proc!(glDeleteBuffers, (i32, *const u32));
        let mut pbo = 0;
        glGenBuffers(1, &mut pbo);
        glBindBuffer(UNPACK, pbo);
        glBufferData(
            UNPACK,
            16,
            [1u32, 0xffff_ff17, 0, 0].as_ptr().cast(),
            0x88e0,
        );
        glTextureStorage2D(packed, 1, 0x88f0, 1, 1);
        glTextureSubImage2D(packed, 0, 0, 0, 1, 1, 0x84f9, 0x84fa, 4usize as *const u8);
        glBindBuffer(UNPACK, 0);
        glBindBuffer(PACK, pbo);
        glGetTextureImage(packed, 0, 0x84f9, 0x84fa, 4, 8usize as *mut u8);
        let mut words = [0u32; 4];
        glGetBufferSubData(PACK, 0, 16, words.as_mut_ptr().cast());
        check(
            "packed_pbo",
            words == [1, 0xffff_ff17, 0xffff_ff17, 0] && glGetError() == 0,
        );
        glDeleteBuffers(1, &pbo);

        proc!(
            glCompressedTextureSubImage2D,
            (u32, i32, i32, i32, i32, i32, u32, i32, *const u8)
        );
        proc!(glGetCompressedTextureImage, (u32, i32, i32, *mut u8));
        proc!(
            glCompressedTexImage2D,
            (u32, i32, u32, i32, i32, i32, i32, *const u8)
        );
        glTextureStorage2D(compressed, 2, 0x83f1, 8, 4);
        let blocks = [0u8, 248, 0, 0, 0, 0, 0, 0, 224, 7, 0, 0, 0, 0, 0, 0];
        glCompressedTextureSubImage2D(compressed, 0, 0, 0, 8, 4, 0x83f1, 16, blocks.as_ptr());
        let mut bytes = [0u8; 16];
        glGetCompressedTextureImage(compressed, 0, 16, bytes.as_mut_ptr());
        check(
            "bc1_blocks",
            bytes == blocks && level(compressed, 1, 0x86a0) == 8 && glGetError() == 0,
        );
        proc!(
            glGetCompressedTextureSubImage,
            (u32, i32, i32, i32, i32, i32, i32, i32, i32, *mut u8)
        );
        bytes.fill(0x7f);
        glGetCompressedTextureSubImage(compressed, 0, 4, 0, 0, 4, 4, 1, 8, bytes.as_mut_ptr());
        check(
            "bc1_region",
            bytes[..8] == blocks[8..] && bytes[8..] == [0x7f; 8] && glGetError() == 0,
        );
        glGetCompressedTextureSubImage(compressed, 0, 4, 0, 0, 4, 4, 1, 7, bytes.as_mut_ptr());
        check("bc1_short", glGetError() == 0x502);
        glGetCompressedTextureSubImage(compressed, 0, 1, 0, 0, 4, 4, 1, 16, bytes.as_mut_ptr());
        // GL 4.6 specifies INVALID_VALUE. The reference Intel driver
        // returns INVALID_OPERATION. Check rejection and untouched output
        // here and the exact GL error in the renderer tests.
        check(
            "bc1_alignment_rejected",
            matches!(glGetError(), 0x501 | 0x502)
                && bytes[..8] == blocks[8..]
                && bytes[8..] == [0x7f; 8],
        );
        let mut expanded = [[0u8; 4]; 32];
        glGetTextureImage(
            compressed,
            0,
            RGBA,
            UBYTE,
            128,
            expanded.as_mut_ptr().cast(),
        );
        check(
            "bc1_decode",
            expanded
                .iter()
                .enumerate()
                .all(|(i, p)| *p == if i % 8 < 4 { RED } else { GREEN })
                && glGetError() == 0,
        );
        glBindTexture(TEX, compressed);
        glCompressedTexImage2D(TEX, 0, 0x83f1, 8, 4, 0, 16, blocks.as_ptr());
        check("bc1_redefine", glGetError() == 0x502);

        proc!(glTexImage2DMultisample, (u32, i32, u32, i32, i32, u8));
        proc!(glTextureStorage2DMultisample, (u32, i32, u32, i32, i32, u8));
        proc!(glTexStorage2DMultisample, (u32, i32, u32, i32, i32, u8));
        glTextureStorage2DMultisample(samples, 4, RGBA8, 4, 4, 1);
        check(
            "ms_storage",
            param(samples, IMMUTABLE) == 1
                && param(samples, LEVELS) == 1
                && level(samples, 0, 0x9106) == 4
                && level(samples, 0, 0x9107) == 1
                && glGetError() == 0,
        );
        glBindTextureUnit(0, samples);
        check(
            "ms_unit",
            integer(0x9104) == samples as i32
                && integer(BOUND) == compressed as i32
                && glGetError() == 0,
        );
        glTexImage2DMultisample(MS, 4, RGBA8, 4, 4, 1);
        check("ms_redefine", glGetError() == 0x502);
        glTexStorage2DMultisample(MS, 4, RGBA8, 4, 4, 1);
        check("ms_reallocate", glGetError() == 0x502);
        glBindTextureUnit(0, 0);
        check(
            "clear_targets",
            integer(0x9104) == 0 && integer(BOUND) == 0 && glGetError() == 0,
        );

        proc!(glGenFramebuffers, (i32, *mut u32));
        proc!(glBindFramebuffer, (u32, u32));
        proc!(glFramebufferTexture2D, (u32, u32, u32, u32, i32));
        proc!(glCheckFramebufferStatus,(u32)->u32);
        proc!(glDeleteFramebuffers, (i32, *const u32));
        let mut fb = 0;
        glGenFramebuffers(1, &mut fb);
        glBindFramebuffer(0x8d40, fb);
        glFramebufferTexture2D(0x8d40, 0x8ce0, TEX, color, 1);
        check(
            "attach_mip",
            glCheckFramebufferStatus(0x8d40) == 0x8cd5 && glGetError() == 0,
        );
        glClearColor(0., 1., 0., 1.);
        glClear(0x4000);
        glTextureStorage2D(spare, 1, RGBA8, 2, 2);
        glCopyTextureSubImage2D(spare, 0, 0, 0, 1, 0, 2, 2);
        glGetTextureImage(spare, 0, RGBA, UBYTE, 16, bytes.as_mut_ptr());
        check(
            "frame_copy",
            bytes.chunks_exact(4).all(|p| p == GREEN) && glGetError() == 0,
        );
        let draw_half = |left: f32| {
            glBegin(4);
            let right = left + 1.;
            for [x, y] in [
                [left, -1.],
                [right, -1.],
                [left, 1.],
                [left, 1.],
                [right, -1.],
                [right, 1.],
            ] {
                glVertex3f(x, y, 0.);
            }
            glEnd();
        };
        // Red and RG differ from luminance and luminance-alpha. Missing
        // colors read as zero and absent alpha reads as one.
        const RG: u32 = 0x8227;
        const R8: u32 = 0x8229;
        const RG8: u32 = 0x822b;
        let mut channels = [0; 2];
        glCreateTextures(TEX, 2, channels.as_mut_ptr());
        let [red, rg] = channels;
        glBindTexture(TEX, red);
        glTexImage2D(
            TEX,
            0,
            R8 as i32,
            2,
            2,
            0,
            RGBA,
            UBYTE,
            [[253u8, 128, 63, 0]; 4].as_ptr().cast(),
        );
        glTexSubImage2D(TEX, 0, 1, 1, 1, 1, 0x1903, UBYTE, &47);
        glBindTexture(TEX, 0);
        glGetTextureImage(red, 0, RGBA, UBYTE, 16, bytes.as_mut_ptr());
        check(
            "r8_upload",
            bytes[..12].chunks_exact(4).all(|p| p == [253, 0, 0, 255])
                && bytes[12..] == [47, 0, 0, 255]
                && glGetError() == 0,
        );
        let mut row = [33; 8];
        glGetTextureImage(red, 0, 0x1903, UBYTE, 8, row.as_mut_ptr());
        check(
            "r8_padding",
            row == [253, 253, 33, 33, 253, 47, 33, 33] && glGetError() == 0,
        );
        glTextureStorage2D(rg, 1, RG, 2, 2);
        check(
            "rg_unsized",
            glGetError() == 0x500 && param(rg, IMMUTABLE) == 0,
        );
        glTextureStorage2D(rg, 2, RG8, 2, 2);
        glTextureSubImage2D(
            rg,
            0,
            0,
            0,
            2,
            2,
            RG,
            UBYTE,
            [[101u8, 51]; 4].as_ptr().cast(),
        );
        glGenerateTextureMipmap(rg);
        glGetTextureImage(rg, 1, RGBA, UBYTE, 4, bytes.as_mut_ptr());
        check(
            "rg8_mip",
            bytes[..4] == [101, 51, 0, 255]
                && level(rg, 1, 0x1003) == RG8 as i32
                && glGetError() == 0,
        );
        proc!(
            glGetFramebufferAttachmentParameteriv,
            (u32, u32, u32, *mut i32)
        );
        let quad = [[-1f32, -1.], [1., -1.], [-1., 1.], [1., 1.]];
        glVertexPointer(2, 0x1406, 0, quad.as_ptr().cast());
        glEnableClientState(0x8074);
        glViewport(0, 0, 2, 2);
        for (name, count) in [(red, 1), (rg, 2)] {
            glFramebufferTexture2D(0x8d40, 0x8ce0, TEX, name, 0);
            let mut ok = glCheckFramebufferStatus(0x8d40) == 0x8cd5;
            for k in 0..4 {
                let mut bits = -1;
                glGetFramebufferAttachmentParameteriv(0x8d40, 0x8ce0, 0x8212 + k, &mut bits);
                ok &= bits == if k < count { 8 } else { 0 }
                    && level(name, 0, 0x805c + k) == bits
                    && level(name, 0, 0x8c10 + k) == if k < count { 0x8c17 } else { 0 };
            }
            check(
                if name == red { "r8_bits" } else { "rg8_bits" },
                ok && glGetError() == 0,
            );
            glClearColor(0., 0., 1., 0.);
            glClear(0x4000);
            // Both attachments supply one for destination alpha.
            glBlendFunc(0x304, 0);
            glEnable(0xbe2);
            glColor4f(1., 0., 0., 0.);
            glDrawArrays(5, 0, 4);
            glDisable(0xbe2);
            glColorMask(0, 1, 1, 1);
            glColor4f(0., 1., 1., 0.);
            draw_half(-1.);
            draw_half(0.);
            glColorMask(1, 1, 1, 1);
            glColor4f(1., 1., 1., 1.);
            glReadPixels(0, 0, 2, 2, RGBA, UBYTE, bytes.as_mut_ptr());
            let expected = if name == red { RED } else { [255, 255, 0, 255] };
            check(
                if name == red { "r8_mask" } else { "rg8_mask" },
                bytes.chunks_exact(4).all(|p| p == expected) && glGetError() == 0,
            );
            glTextureParameteri(name, 0x2801, 0x2600);
            glTextureParameteri(name, 0x2800, 0x2600);
        }
        // The lower row samples the RG attachment through its new device
        // image. Keep the half-alpha clear and use it in the RGB blend.
        glFramebufferTexture2D(0x8d40, 0x8ce0, TEX, spare, 0);
        glClearColor(0., 0., 1., 128. / 255.);
        glClear(0x4000);
        glBindTexture(TEX, rg);
        glEnable(TEX);
        glEnable(0xbe2);
        glEnable(0xc11);
        glScissor(0, 0, 2, 1);
        glColorMask(1, 1, 1, 0);
        glDrawArrays(5, 0, 4);
        glDisable(TEX);
        glDisable(0xbe2);
        glColorMask(1, 1, 1, 1);
        glGetTextureImage(spare, 0, RGBA, UBYTE, 16, bytes.as_mut_ptr());
        let mut rows = [
            [128u8, 128, 0, 128],
            [128, 128, 0, 128],
            [0, 0, 255, 128],
            [0, 0, 255, 128],
        ];
        check(
            "offscreen_sample",
            bytes == rows.as_flattened() && glGetError() == 0,
        );

        // A second upload must keep both rows in their original positions.
        glScissor(1, 1, 1, 1);
        glColor4f(0., 1., 1., 0.);
        glDrawArrays(5, 0, 4);
        glDisable(0xc11);
        glDisableClientState(0x8074);
        glColor4f(1., 1., 1., 1.);
        glReadPixels(0, 0, 2, 2, RGBA, UBYTE, bytes.as_mut_ptr());
        rows[3] = [0, 255, 255, 0];
        check(
            "offscreen_update",
            bytes == rows.as_flattened() && glGetError() == 0,
        );
        // The current coordinate is zero. With repeat and linear
        // filtering it lies halfway between the two encoded texels.
        let mut encoded = [0; 2];
        glCreateTextures(TEX, 2, encoded.as_mut_ptr());
        let [plain, bc] = encoded;
        glTextureStorage2D(plain, 1, 0x8c43, 2, 1);
        let pair = [[0u8, 64, 255, 32], [188, 64, 255, 96]];
        glTextureSubImage2D(plain, 0, 0, 0, 2, 1, RGBA, UBYTE, pair.as_ptr().cast());
        glTextureStorage2D(bc, 1, 0x8c4f, 4, 4);
        let block = [127u32, 0, 0x8000, 0];
        glCompressedTextureSubImage2D(bc, 0, 0, 0, 4, 4, 0x8c4f, 16, block.as_ptr().cast());
        glEnable(TEX);
        glEnableClientState(0x8074);
        for (name, expected) in [(plain, [64, 13, 255, 64]), (bc, [59, 0, 0, 127])] {
            glTextureParameteri(name, 0x2801, 0x2601);
            glTextureParameteri(name, 0x2800, 0x2601);
            glBindTexture(TEX, name);
            glDrawArrays(5, 0, 4);
            glReadPixels(0, 0, 2, 2, RGBA, UBYTE, bytes.as_mut_ptr());
            check(
                if name == plain {
                    "offscreen_srgb"
                } else {
                    "offscreen_sbc3"
                },
                bytes.chunks_exact(4).all(|p| p == expected) && glGetError() == 0,
            );
        }
        glDisable(TEX);
        glDeleteTextures(2, encoded.as_ptr());
        // Odd dimensions exercise the last half-word and unpadded rows.
        // The two close depths compare equal only in the D16 image.
        let mut planes = [0; 4];
        glCreateTextures(TEX, 4, planes.as_mut_ptr());
        let [target, fixed, float, combined] = planes;
        glTextureStorage2D(target, 1, 0x8058, 3, 3);
        glFramebufferTexture2D(0x8d40, 0x8ce0, TEX, target, 0);
        glViewport(0, 0, 3, 3);
        glEnable(0xb71);
        for (z, format) in [(fixed, 0x81a5), (float, 0x8cac)] {
            glTextureStorage2D(z, 1, format, 3, 3);
            glFramebufferTexture2D(0x8d40, 0x8d00, TEX, z, 0);
            let complete = glCheckFramebufferStatus(0x8d40) == 0x8cd5;
            glClearColor(0., 0., 0., 1.);
            glClearDepth(0.75);
            glClear(0x4100);
            glEnable(0xc11);
            glScissor(0, 0, 3, 2);
            let near = 0.25 + 1. / 262144.;
            glDepthRange(near, near);
            glColor4f(1., 0., 0., 1.);
            glDrawArrays(5, 0, 4);
            glDepthRange(0.25, 0.25);
            glColor4f(0., 1., 0., 1.);
            glDrawArrays(5, 0, 4);
            glScissor(1, 0, 1, 3);
            glDepthRange(0.125, 0.125);
            glDepthMask(0);
            glColor4f(0., 0., 1., 1.);
            glDrawArrays(5, 0, 4);
            glDepthMask(1);
            glDisable(0xc11);
            let mut colors = [[0u8; 4]; 9];
            let mut depths = [0f32; 9];
            glReadPixels(0, 0, 3, 3, RGBA, UBYTE, colors.as_mut_ptr().cast());
            glReadPixels(0, 0, 3, 3, 0x1902, 0x1406, depths.as_mut_ptr().cast());
            let mut ok = complete;
            for i in 0..9 {
                let rgb = if i % 3 == 1 {
                    [0, 0, 255, 255]
                } else if i >= 6 {
                    [0, 0, 0, 255]
                } else if z == fixed {
                    RED
                } else {
                    [0, 255, 0, 255]
                };
                ok &= colors[i] == rgb;
            }
            check(
                if z == fixed {
                    "d16_colors"
                } else {
                    "d32f_colors"
                },
                ok && glGetError() == 0,
            );
            let (lo, hi) = if z == fixed {
                (16384. / 65535., 49151. / 65535.)
            } else {
                (0.25, 0.75)
            };
            check(
                if z == fixed {
                    "d16_depth"
                } else {
                    "d32f_depth"
                },
                depths
                    .iter()
                    .enumerate()
                    .all(|(i, v)| (*v - if i < 6 { lo } else { hi }).abs() < 1e-7)
                    && glGetError() == 0,
            );
        }
        // Preserve the unmodified half of each packed D24S8 word.
        glTextureStorage2D(combined, 1, 0x88f0, 3, 3);
        glFramebufferTexture2D(0x8d40, 0x821a, TEX, combined, 0);
        glStencilMask(255);
        glClearStencil(0x35);
        glClearDepth(0.75);
        glClear(0x500);
        glEnable(0xb90);
        glStencilFunc(0x202, 0xa5, 15);
        glStencilMask(0xf0);
        glStencilOp(0, 0x1e00, 0x1e01);
        glDepthRange(0.25, 0.25);
        glEnable(0xc11);
        glScissor(0, 0, 3, 2);
        glDrawArrays(5, 0, 4);
        glDisable(0xc11);
        let mut packed = [0u32; 9];
        glReadPixels(0, 0, 3, 3, 0x84f9, 0x84fa, packed.as_mut_ptr().cast());
        check(
            "packed_draw",
            packed[..6] == [0x400000a5; 6] && packed[6..] == [0xbfffff35; 3] && glGetError() == 0,
        );
        glDisable(0xb90);
        glDepthRange(0.125, 0.125);
        glDrawArrays(5, 0, 4);
        glReadPixels(0, 0, 3, 3, 0x84f9, 0x84fa, packed.as_mut_ptr().cast());
        check(
            "packed_preserve",
            packed[..6] == [0x200000a5; 6] && packed[6..] == [0x20000035; 3] && glGetError() == 0,
        );
        glDisable(0xb71);
        // Opposite windings in one draw select independent references.
        // Check points away from the shared diagonal in both triangles.
        let faces = [-1f32, -1., 1., -1., 1., 1., -1., -1., -1., 1., 1., 1.];
        glVertexPointer(2, 0x1406, 0, faces.as_ptr().cast());
        glEnable(0xb90);
        glStencilMask(15);
        glStencilFuncSeparate(0x404, 0x207, 7, 255);
        glStencilFuncSeparate(0x405, 0x207, 9, 255);
        glDrawArrays(4, 0, 6);
        glReadPixels(0, 0, 3, 3, 0x84f9, 0x84fa, packed.as_mut_ptr().cast());
        check(
            "packed_faces",
            packed[2] == 0x200000a7 && packed[6] == 0x20000039 && glGetError() == 0,
        );
        glDisable(0xb90);
        glStencilMask(255);
        glDepthRange(0., 1.);
        glClearDepth(1.);
        glColor4f(1., 1., 1., 1.);
        glDisableClientState(0x8074);
        glDeleteTextures(4, planes.as_ptr());
        glViewport(0, 0, 64, 64);
        glBindFramebuffer(0x8d40, 0);
        glDeleteFramebuffers(1, &fb);
        glBindTextures(0, 3, [spare, reserved, compressed].as_ptr());
        glActiveTexture(0x84c1);
        check(
            "multiple",
            integer(BOUND) == reserved as i32 && glGetError() == 0,
        );
        glBindTextures(0, 3, [color, u32::MAX, spare].as_ptr());
        check(
            "individual_error",
            glGetError() == 0x502 && integer(BOUND) == reserved as i32 && integer(0x84e0) == 0x84c1,
        );
        glActiveTexture(0x84c2);
        check(
            "following_binding",
            integer(BOUND) == spare as i32 && glGetError() == 0,
        );
        glBindTextures(1, 2, null());
        check("reset_range", integer(BOUND) == 0 && glGetError() == 0);
        glActiveTexture(0x84c0);
        check(
            "first_binding",
            integer(BOUND) == color as i32 && glGetError() == 0,
        );

        glEnable(TEX);
        gl_rgtc::verify(&mut check);

        // A two-level chain is complete even though the last level is 4x2.
        // Overwriting its base between draws must preserve the first quad.
        glTextureParameteri(color, 0x2801, 0x2700);
        glTextureParameteri(color, 0x2800, 0x2600);
        glEnable(TEX);
        glClearColor(0., 0., 1., 1.);
        glClear(0x4000);
        glBindTexture(TEX, red);
        draw_half(-1.);
        glBindTexture(TEX, rg);
        draw_half(0.);
        let mut sample = [[0u8; 4]; 64];
        glReadPixels(0, 16, 64, 1, RGBA, UBYTE, sample.as_mut_ptr().cast());
        check(
            "rg_colors",
            sample
                .iter()
                .enumerate()
                .all(|(i, p)| p[..3] == if i < 32 { [255, 0, 0] } else { [255, 255, 0] })
                && glGetError() == 0,
        );
        glBindTexture(TEX, color);
        glDeleteTextures(2, channels.as_ptr());
        check(
            "rg_retired",
            channels.iter().all(|&id| glIsTexture(id) == 0) && glGetError() == 0,
        );
        for left in [-1., 0.] {
            if left == 0. {
                glTextureSubImage2D(
                    color,
                    0,
                    0,
                    0,
                    8,
                    4,
                    RGBA,
                    UBYTE,
                    [GREEN; 32].as_ptr().cast(),
                );
            }
            draw_half(left);
        }
        check("texture_draw", glGetError() == 0);
        static mut FRAME: [[u8; 4]; 4096] = [[0; 4]; 4096];
        // The probe runs on one thread and owns this readback array.
        let pixels = &mut *(&raw mut FRAME);
        glReadPixels(0, 0, 64, 64, RGBA, UBYTE, pixels.as_mut_ptr().cast());
        check(
            "texture_colors",
            pixels
                .iter()
                .enumerate()
                .all(|(i, p)| p[..3] == if i % 64 < 32 { RED } else { GREEN }[..3])
                && glGetError() == 0,
        );
        check("present", SwapBuffers(dc) != 0);
        Sleep(500);
        check(
            "front",
            GetPixel(dc, 12, 16) == 0xff && GetPixel(dc, 48, 16) == 0xff00,
        );
        glDeleteTextures(6, objects.as_ptr());
        check(
            "retired",
            integer(BOUND) == 0
                && objects.iter().all(|&id| glIsTexture(id) == 0)
                && glGetError() == 0,
        );
        glBindTextureUnit(0, color);
        check("dead_unit", glGetError() == 0x502);
        check(
            "dead_lookup",
            param(color, LEVELS) == -1 && glGetError() == 0x502,
        );
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
