//! AMD64 WGL black-box test. Build and run the identical PE on both systems.
#![no_std]
#![no_main]
mod gl_srgb;
mod gl_stencil;
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
const TEX: u32 = 0xde1;

#[inline(never)]
unsafe fn upload_base() {
    // SAFETY: the upload reads 128 tightly packed RGBA8 pixels.
    unsafe {
        let mut pixels = [0u8; 512];
        for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
            p.copy_from_slice(&[34, (2 * i) as u8, 73, (254 - 2 * i) as u8]);
        }
        glTexImage2D(TEX, 0, 0x8058, 128, 1, 0, RGBA, BYTE, pixels.as_ptr());
    }
}

#[inline(never)]
unsafe fn upload_chain() {
    // SAFETY: the source fits every level of this tightly packed RGBA8 chain.
    unsafe {
        // Level one is exactly 64 wide. Distinguish stale base data,
        // swapped channels and incorrect alpha throughout the framebuffer.
        let mut chain = [0u8; 512];
        for level in 0..=7 {
            for (i, texel) in chain.chunks_exact_mut(4).enumerate() {
                texel.copy_from_slice(&[30 * level as u8, i as u8, 70, (3 * i) as u8]);
            }
            glTexImage2D(
                TEX,
                level,
                0x8058,
                128 >> level,
                1,
                0,
                RGBA,
                BYTE,
                chain.as_ptr(),
            );
        }
    }
}

#[inline(never)]
unsafe fn gradient_matches(pass: usize) -> bool {
    let mut exact = true;
    for y in 0..128 {
        let mut row = [0u8; 512];
        // SAFETY: the tightly packed RGBA8 row has room for 128 pixels.
        unsafe {
            glReadPixels(0, y, 128, 1, RGBA, BYTE, row.as_mut_ptr());
        }
        for (x, pixel) in row.chunks_exact(4).enumerate() {
            let ramp = |i: usize, k| {
                let v = 2 * i + 1;
                let level = if pass == k { v + 128 } else { 2 * v };
                ((level * 255 + 256) / 512) as u8
            };
            exact &= pixel == [ramp(x, 0), ramp(y as usize, 1), ramp(127 - x, 2), 255];
        }
    }
    exact
}
#[unsafe(no_mangle)]
static _fltused: i32 = 0;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(255) }
}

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
        macro_rules! proc {
            ($name:ident, $($sig:tt)+)=>{
                let address=wglGetProcAddress(concat!(stringify!($name),"\0").as_ptr());
                if address<4||address==usize::MAX{check(stringify!($name),false);ExitProcess(253)}
                #[allow(non_snake_case)]
                let $name=core::mem::transmute::<usize,unsafe extern "system" fn $($sig)+>(address);
            }
        }
        proc!(glDrawBuffers, (i32, *const u32));
        proc!(glGenFramebuffers, (i32, *mut u32));
        proc!(glDeleteFramebuffers, (i32, *const u32));
        proc!(glBindFramebuffer, (u32, u32));
        proc!(glIsFramebuffer,(u32)->u8);
        proc!(glCheckFramebufferStatus,(u32)->u32);
        proc!(glFramebufferTexture2D, (u32, u32, u32, u32, i32));
        proc!(
            glGetFramebufferAttachmentParameteriv,
            (u32, u32, u32, *mut i32)
        );
        proc!(
            glBlitFramebuffer,
            (i32, i32, i32, i32, i32, i32, i32, i32, u32, u32)
        );
        proc!(glGenRenderbuffers, (i32, *mut u32));
        proc!(glDeleteRenderbuffers, (i32, *const u32));
        proc!(glBindRenderbuffer, (u32, u32));
        proc!(glIsRenderbuffer,(u32)->u8);
        proc!(glRenderbufferStorage, (u32, u32, i32, i32));
        proc!(glGetRenderbufferParameteriv, (u32, u32, *mut i32));
        proc!(glFramebufferRenderbuffer, (u32, u32, u32, u32));
        proc!(glGenVertexArrays, (i32, *mut u32));
        proc!(glDeleteVertexArrays, (i32, *const u32));
        proc!(glBindVertexArray, (u32));
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glBindBuffer, (u32, u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glDeleteBuffers, (i32, *const u32));
        proc!(glEnableVertexAttribArray, (u32));
        proc!(glVertexAttribPointer, (u32, i32, u32, u8, i32, *const u8));
        proc!(glCreateShader,(u32)->u32);
        proc!(glShaderSource, (u32, i32, *const *const u8, *const i32));
        proc!(glCompileShader, (u32));
        proc!(glCreateProgram,()->u32);
        proc!(glAttachShader, (u32, u32));
        proc!(glDeleteShader, (u32));
        proc!(glDeleteProgram, (u32));
        proc!(glBindAttribLocation, (u32, u32, *const u8));
        proc!(glLinkProgram, (u32));
        proc!(glGetProgramiv, (u32, u32, *mut i32));
        proc!(glUseProgram, (u32));
        proc!(glGetUniformLocation,(u32,*const u8)->i32);
        proc!(glUniform4f, (i32, f32, f32, f32, f32));
        const FB: u32 = 0x8d40;
        const RB: u32 = 0x8d41;
        const READ: u32 = 0x8ca8;
        const DRAW: u32 = 0x8ca9;
        const COLOR: u32 = 0x8ce0;
        const DEPTH: u32 = 0x8d00;
        const OK: u32 = 0x8cd5;
        let get = |key| {
            let mut v = -1;
            glGetIntegerv(key, &mut v);
            v as u32
        };
        let attachment = |slot, key| {
            let mut v = -1;
            glGetFramebufferAttachmentParameteriv(FB, slot, key, &mut v);
            v as u32
        };
        let storage = |key| {
            let mut v = -1;
            glGetRenderbufferParameteriv(RB, key, &mut v);
            v as u32
        };
        let image = |w, h| glTexImage2D(TEX, 0, 0x8058, w, h, 0, RGBA, BYTE, null());
        let mut f = 0;
        let mut r = 0;
        let mut tex = 0;
        glDisable(0xbd0);
        gl_srgb::verify(&mut check);
        glClearColor(0., 0., 1., 1.);
        glClear(0x4000);
        check(
            "default",
            glCheckFramebufferStatus(FB) == OK && get(0x8ca6) == 0 && get(0x8caa) == 0,
        );
        glGenFramebuffers(1, &mut f);
        glGenRenderbuffers(1, &mut r);
        glGenTextures(1, &mut tex);
        check(
            "reserved",
            f != 0 && r != 0 && glIsFramebuffer(f) == 0 && glIsRenderbuffer(r) == 0,
        );
        glBindFramebuffer(FB, f);
        check(
            "bindings",
            glIsFramebuffer(f) == 1
                && get(0x8ca6) == f
                && get(0x8caa) == f
                && get(0xc01) == COLOR
                && get(0xc02) == COLOR
                && glGetError() == 0,
        );
        check("empty", glCheckFramebufferStatus(FB) == 0x8cd7);
        glClear(0x4000);
        check("empty_clear", glGetError() == 0x506);
        let mut guard = [42u8; 4];
        glReadPixels(0, 0, 1, 1, RGBA, BYTE, guard.as_mut_ptr());
        check("empty_read", glGetError() == 0x506 && guard == [42; 4]);
        glBindTexture(TEX, tex);
        glTexParameteri(TEX, 0x2801, 0x2600);
        glTexParameteri(TEX, 0x2800, 0x2600);
        glFramebufferTexture2D(FB, COLOR, TEX, tex, 0);
        check("undefined_image", glCheckFramebufferStatus(FB) == 0x8cd6);
        image(32, 16);
        check(
            "color",
            glCheckFramebufferStatus(FB) == OK
                && attachment(COLOR, 0x8cd0) == 0x1702
                && attachment(COLOR, 0x8cd1) == tex
                && attachment(COLOR, 0x8cd2) == 0
                && get(0xd55) == 8
                && get(0xd56) == 0,
        );
        glBindRenderbuffer(RB, r);
        glFramebufferRenderbuffer(FB, DEPTH, RB, r);
        check(
            "undefined_depth",
            glIsRenderbuffer(r) == 1 && get(0x8ca7) == r && glCheckFramebufferStatus(FB) == 0x8cd6,
        );
        glRenderbufferStorage(RB, 0x81a6, 32, 16);
        check(
            "depth",
            glCheckFramebufferStatus(FB) == OK
                && attachment(DEPTH, 0x8cd0) == RB
                && attachment(DEPTH, 0x8cd1) == r
                && get(0xd56) == 24,
        );
        check(
            "size",
            storage(0x8d42) == 32
                && storage(0x8d43) == 16
                && storage(0x8d44) == 0x81a6
                && storage(0x8d54) == 24
                && glGetError() == 0,
        );
        glRenderbufferStorage(RB, 0x81a6, -1, 16);
        check("bad_resize", glGetError() == 0x501 && storage(0x8d42) == 32);
        glBindTexture(TEX, 0);
        glViewport(0, 0, 32, 16);
        glClearColor(0., 0., 0., 0.);
        glClear(0x4100);
        check("transparent", pixel(5, 5) == [0, 0, 0, 0]);
        glColorMask(1, 0, 0, 0);
        glClearColor(1., 1., 1., 1.);
        glClear(0x4000);
        check("mask", pixel(5, 5) == [255, 0, 0, 0]);
        glColorMask(1, 1, 1, 1);
        let link = |vert: &core::ffi::CStr, frag: &core::ffi::CStr| {
            let p = glCreateProgram();
            for (kind, src) in [(0x8b31, vert), (0x8b30, frag)] {
                let shader = glCreateShader(kind);
                glShaderSource(shader, 1, &src.as_ptr().cast(), null());
                glCompileShader(shader);
                glAttachShader(p, shader);
                glDeleteShader(shader);
            }
            glBindAttribLocation(p, 0, c"pos".as_ptr().cast());
            glLinkProgram(p);
            let mut ok = 0;
            glGetProgramiv(p, 0x8b82, &mut ok);
            if ok == 0 {
                return 0;
            }
            p
        };
        let program = |frag: &core::ffi::CStr| {
            link(c"#version 110\nattribute vec3 pos; varying vec2 uv; void main(){ uv=pos.xy*0.5+0.5; gl_Position=vec4(pos,1.0); }",frag)
        };
        let paint = program(c"#version 110\nuniform vec4 tint; void main(){gl_FragColor=tint;}");
        let sample=program(c"#version 110\nuniform sampler2D source; varying vec2 uv; void main(){gl_FragColor=texture2D(source,uv);}");
        check("programs", paint != 0 && sample != 0 && glGetError() == 0);
        if paint == 0 || sample == 0 {
            ExitProcess(252)
        }
        let mut arrays = [0; 2];
        let mut vertices = [0; 2];
        glGenVertexArrays(2, arrays.as_mut_ptr());
        glGenBuffers(2, vertices.as_mut_ptr());
        for (i, (top, z)) in [(0f32, -0.5f32), (1., 0.5)].into_iter().enumerate() {
            let quad = [-1., -1., z, 1., -1., z, 1., top, z, -1., top, z];
            glBindVertexArray(arrays[i]);
            glBindBuffer(0x8892, vertices[i]);
            glBufferData(0x8892, 48, quad.as_ptr().cast(), 0x88e4);
            glVertexAttribPointer(0, 3, 0x1406, 0, 0, null());
            glEnableVertexAttribArray(0);
        }
        let draw = |i: usize| {
            glBindVertexArray(arrays[i]);
            glDrawArrays(6, 0, 4)
        };
        let depth_at = |y| {
            let mut z = -1f32;
            glReadPixels(7, y, 1, 1, 0x1902, 0x1406, (&mut z as *mut f32).cast());
            z
        };
        // A depth-writing fragment must run before the depth comparison.
        // The near quad becomes far and the far quad becomes near.
        let invert = program(c"#version 110\nvoid main(){ gl_FragDepth=1.0-gl_FragCoord.z; if(gl_FragCoord.y>8.0) discard; gl_FragColor=vec4(0.0,0.0,1.0,1.0); }");
        check("frag_depth_link", invert != 0 && glGetError() == 0);
        if invert != 0 {
            glUseProgram(invert);
            glEnable(0xb71);
            glClearDepth(0.5);
            glClear(0x100);
            draw(0);
            check(
                "frag_depth_reject",
                pixel(7, 3) == [255, 0, 0, 0]
                    && (depth_at(3) - 0.5).abs() < 0.00001
                    && glGetError() == 0,
            );
            glDepthMask(0);
            draw(1);
            check(
                "frag_depth_mask",
                pixel(7, 3) == [0, 0, 255, 255]
                    && (depth_at(3) - 0.5).abs() < 0.00001
                    && glGetError() == 0,
            );
            glDepthMask(1);
            draw(1);
            check(
                "frag_depth_write",
                (depth_at(3) - 0.25).abs() < 0.00001
                    && pixel(7, 12) == [255, 0, 0, 0]
                    && (depth_at(12) - 0.5).abs() < 0.00001
                    && glGetError() == 0,
            );
            glClearDepth(1.);
            glClear(0x100);
            glDeleteProgram(invert);
        }
        glUseProgram(paint);
        let tint = glGetUniformLocation(paint, c"tint".as_ptr().cast());
        glEnable(0xb71);
        glUniform4f(tint, 1., 0., 0., 0.);
        draw(0);
        glUniform4f(tint, 0., 1., 0., 1.);
        draw(1);
        check("depth_reject", pixel(7, 3) == [255, 0, 0, 0]);
        check(
            "depth_pass",
            pixel(7, 12) == [0, 255, 0, 255] && glGetError() == 0,
        );
        check(
            "depth_values",
            (depth_at(3) - 0.25).abs() < 0.00001 && (depth_at(12) - 0.75).abs() < 0.00001,
        );
        // Preserve the original renderbuffer while writing a depth-only
        // texture, then sample the result through the linked GLSL program.
        const Z: u32 = 0x1902;
        const FLOAT: u32 = 0x1406;
        let mut stage = [0; 2];
        let mut textures = [0; 2];
        glGenFramebuffers(2, stage.as_mut_ptr());
        glGenTextures(2, textures.as_mut_ptr());
        glBindFramebuffer(FB, stage[0]);
        glDrawBuffer(0);
        glReadBuffer(0);
        glBindTexture(TEX, textures[0]);
        glTexParameteri(TEX, 0x2800, 0x2600);
        glTexParameteri(TEX, 0x2801, 0x2600);
        let info = |key| {
            let mut value = -1;
            glGetTexLevelParameteriv(TEX, 0, key, &mut value);
            value
        };
        let parameter = |key| {
            let mut value = -1;
            glGetTexParameteriv(TEX, key, &mut value);
            value
        };
        check(
            "z_defaults",
            parameter(0x884b) == 0x1909
                && parameter(0x884c) == 0
                && parameter(0x884d) == 0x203
                && glGetError() == 0,
        );
        // One 16-bit texel per row and two padding bytes, including
        // a distinct sentinel between rows. Do not read past row two.
        let words = [0x1234u16, 0xeeee, 0xabcd];
        glTexImage2D(TEX, 0, 0x81a5, 1, 2, 0, Z, 0x1403, words.as_ptr().cast());
        glFramebufferTexture2D(FB, DEPTH, TEX, textures[0], 0);
        check(
            "z16_attach",
            glCheckFramebufferStatus(FB) == OK
                && info(0x884a) == 16
                && info(0x8c16) == 0x8c17
                && attachment(DEPTH, 0x8216) == 16
                && attachment(DEPTH, 0x8211) == 0x8c17
                && glGetError() == 0,
        );
        let mut read = [0f32; 2];
        glReadPixels(0, 0, 1, 2, Z, FLOAT, read.as_mut_ptr().cast());
        check(
            "z16_padded",
            (read[0] - 4660. / 65535.).abs() < 0.000001
                && (read[1] - 43981. / 65535.).abs() < 0.000001
                && glGetError() == 0,
        );
        let mut packed = [0xaaaau16; 4];
        glReadPixels(0, 0, 1, 2, Z, 0x1403, packed.as_mut_ptr().cast());
        check(
            "z16_packed",
            packed == [0x1234, 0xaaaa, 0xabcd, 0xaaaa] && glGetError() == 0,
        );
        glTexImage2D(TEX, 0, 0x8058, 1, 2, 0, Z, 0x1401, null());
        check(
            "z_color_mismatch",
            glGetError() == 0x502 && info(0x884a) == 16,
        );
        glTexImage2D(TEX, 0, 0x81a6, 1, 2, 0, RGBA, BYTE, null());
        check(
            "z_depth_mismatch",
            glGetError() == 0x502 && info(0x884a) == 16,
        );
        glTexSubImage2D(TEX, 0, 1, 0, 1, 1, Z, BYTE, [1].as_ptr());
        check("z_sub_bounds", glGetError() == 0x501);
        glTexImage2D(TEX, 0, 0x81a6, 32, 16, 0, Z, 0x1405, null());
        check(
            "z24_resize",
            glCheckFramebufferStatus(FB) == OK
                && info(0x884a) == 24
                && get(0xd56) == 24
                && glGetError() == 0,
        );
        glBindFramebuffer(READ, f);
        glBlitFramebuffer(0, 0, 32, 16, 0, 16, 32, 0, 0x100, 0x2600);
        glBindFramebuffer(READ, stage[0]);
        check(
            "z24_blit",
            (depth_at(3) - 0.75).abs() < 0.00001
                && (depth_at(12) - 0.25).abs() < 0.00001
                && glGetError() == 0,
        );
        glBindFramebuffer(READ, f);
        glCopyTexSubImage2D(TEX, 0, 0, 0, 0, 0, 32, 8);
        glBindFramebuffer(READ, stage[0]);
        check(
            "z24_copy",
            (depth_at(3) - 0.25).abs() < 0.00001 && glGetError() == 0,
        );
        glTexImage2D(TEX, 0, 0x8cac, 32, 16, 0, Z, FLOAT, null());
        glClearDepth(1.);
        glClear(0x100);
        glTexSubImage2D(TEX, 0, 7, 3, 1, 1, Z, FLOAT, [0.1234567f32].as_ptr().cast());
        check(
            "z32f_upload",
            info(0x884a) == 32
                && info(0x8c16) == 0x1406
                && attachment(DEPTH, 0x8211) == FLOAT
                && depth_at(3) == 0.1234567
                && depth_at(12) == 1.
                && glGetError() == 0,
        );
        glClear(0x100);
        draw(0);
        draw(1);
        check(
            "z32f_render",
            depth_at(3) == 0.25 && depth_at(12) == 0.75 && glGetError() == 0,
        );
        glBindFramebuffer(FB, stage[1]);
        glBindTexture(TEX, textures[1]);
        image(32, 16);
        glFramebufferTexture2D(FB, COLOR, TEX, textures[1], 0);
        glBindTexture(TEX, textures[0]);
        glDisable(0xb71);
        glUseProgram(sample);
        draw(1);
        check(
            "z_sample",
            pixel(7, 3) == [64, 64, 64, 255]
                && pixel(7, 12) == [191, 191, 191, 255]
                && glGetError() == 0,
        );
        glTexParameteri(TEX, 0x884b, 0x8049);
        draw(1);
        check(
            "z_intensity",
            pixel(7, 3) == [64; 4] && pixel(7, 12) == [191; 4] && glGetError() == 0,
        );
        glTexParameteri(TEX, 0x884b, 0x1906);
        draw(1);
        check(
            "z_alpha",
            pixel(7, 3) == [0, 0, 0, 64] && pixel(7, 12) == [0, 0, 0, 191] && glGetError() == 0,
        );
        glTexParameteri(TEX, 0x884b, 0x1909);
        glTexParameteri(TEX, 0x2800, 0x2601);
        glTexParameteri(TEX, 0x2801, 0x2601);
        glViewport(0, 0, 31, 15);
        draw(1);
        check(
            "z_linear",
            pixel(15, 7)[0].abs_diff(128) <= 1 && glGetError() == 0,
        );
        // Filter comparisons, not the underlying depth. At the middle
        // seam half the taps pass. Comparing after filtering returns one.
        let legacy = program(c"#version 110\nuniform sampler2DShadow z; varying vec2 uv; void main(){gl_FragColor=vec4(shadow2D(z,vec3(uv,0.5)).r);}");
        let project = program(c"#version 110\nuniform sampler2DShadow z; varying vec2 uv; void main(){gl_FragColor=vec4(shadow2DProj(z,vec4(uv*2.0,1.0,2.0)).r);}");
        let modern = link(
            c"#version 130\nin vec3 pos; out vec2 uv; void main(){ uv=pos.xy*0.5+0.5; gl_Position=vec4(pos,1.0); }",
            c"#version 130\nuniform sampler2DShadow z; in vec2 uv; out vec4 color; void main(){color=vec4(texture(z,vec3(uv,0.5)),textureProj(z,vec4(uv*2.0,1.0,2.0)),texture(z,vec3(uv,0.25)),1.0);}",
        );
        check(
            "z_shadow_link",
            legacy != 0 && modern != 0 && project != 0 && glGetError() == 0,
        );
        glTexParameteriv(TEX, 0x884c, &0x884e);
        check(
            "z_compare_state",
            parameter(0x884c) == 0x884e && glGetError() == 0,
        );
        glUseProgram(legacy);
        glClearColor(0., 0., 1., 0.);
        glClear(0x4000);
        draw(1);
        check(
            "z_pcf",
            pixel(15, 7).iter().all(|v| v.abs_diff(128) <= 1) && glGetError() == 0,
        );
        glViewport(0, 0, 32, 16);
        glTexParameteri(TEX, 0x2800, 0x2600);
        glTexParameteri(TEX, 0x2801, 0x2600);
        glUseProgram(project);
        glClear(0x4000);
        draw(1);
        check(
            "z_proj",
            pixel(7, 3) == [0; 4] && pixel(7, 12) == [255; 4] && glGetError() == 0,
        );
        glUseProgram(modern);
        glClear(0x4000);
        draw(1);
        check(
            "z_lequal",
            pixel(7, 3) == [0, 0, 255, 255] && pixel(7, 12) == [255; 4] && glGetError() == 0,
        );
        // Pass both coordinates directly from the vertex stage. The
        // projected reference crosses a different column on each row.
        let direct = link(
            c"#version 130
in vec3 pos; out vec3 plain; out vec4 proj; void main(){ vec2 uv=pos.xy*0.5+0.5; plain=vec3(uv,0.5); proj=vec4(uv*2.0,uv.x*2.0,2.0); gl_Position=vec4(pos,1.0); }",
            c"#version 130
uniform sampler2DShadow z; in vec3 plain; in vec4 proj; out vec4 color; void main(){color=vec4(texture(z,plain),textureProj(z,proj),0.0,1.0);}",
        );
        glUseProgram(direct);
        glClear(0x4000);
        draw(1);
        check(
            "z_shadow_direct",
            direct != 0
                && pixel(1, 3) == [0, 255, 0, 255]
                && pixel(12, 3) == [0, 0, 0, 255]
                && pixel(12, 12) == [255, 255, 0, 255]
                && pixel(30, 12) == [255, 0, 0, 255]
                && glGetError() == 0,
        );
        glUseProgram(modern);
        glDeleteProgram(direct);
        glTexParameterfv(TEX, 0x884d, &(0x204 as f32));
        let mut kind = -1f32;
        glGetTexParameterfv(TEX, 0x884d, &mut kind);
        check("z_compare_func", kind == 0x204 as f32 && glGetError() == 0);
        draw(1);
        check(
            "z_greater",
            pixel(7, 3) == [255, 255, 0, 255]
                && pixel(7, 12) == [0, 0, 0, 255]
                && glGetError() == 0,
        );
        glTexParameteri(TEX, 0x884d, 0x202);
        draw(1);
        check(
            "z_equal",
            pixel(7, 3) == [0, 0, 255, 255] && pixel(7, 12) == [0, 0, 0, 255] && glGetError() == 0,
        );
        glTexParameteri(TEX, 0x884d, 0x203);
        glUseProgram(0);
        glBindVertexArray(0);
        glEnable(TEX);
        glColor4f(1., 1., 1., 1.);
        glClear(0x4000);
        glBegin(6);
        glTexCoord3f(0., 0., 0.5);
        glVertex2f(-1., -1.);
        glTexCoord3fv([1., 0., 0.5].as_ptr());
        glVertex2f(1., -1.);
        glTexCoord4f(2., 2., 1., 2.);
        glVertex2f(1., 1.);
        glTexCoord4fv([0., 2., 1., 2.].as_ptr());
        glVertex2f(-1., 1.);
        glEnd();
        glDisable(TEX);
        glTexCoord2f(0., 0.);
        check(
            "z_fixed",
            pixel(7, 1) == [0, 0, 0, 255] && pixel(7, 13) == [255; 4] && glGetError() == 0,
        );
        glTexParameteri(TEX, 0x884c, 0);
        glUseProgram(sample);
        glTexParameteri(TEX, 0x884b, 0x1903);
        draw(1);
        check(
            "z_red",
            pixel(7, 3) == [64, 0, 0, 255] && pixel(7, 12) == [191, 0, 0, 255] && glGetError() == 0,
        );
        glUseProgram(paint);
        for id in [legacy, project, modern] {
            if id != 0 {
                glDeleteProgram(id);
            }
        }
        glEnable(0xb71);
        glBindFramebuffer(FB, stage[0]);
        glDeleteTextures(2, textures.as_ptr());
        check(
            "z_detach",
            attachment(DEPTH, 0x8cd0) == 0
                && glCheckFramebufferStatus(FB) == 0x8cd7
                && glGetError() == 0,
        );
        glDeleteFramebuffers(2, stage.as_ptr());
        glBindFramebuffer(FB, f);
        glBindTexture(TEX, 0);
        glReadBuffer(0);
        check(
            "depth_without_color",
            (depth_at(3) - 0.25).abs() < 0.00001 && glGetError() == 0,
        );
        glReadPixels(0, 0, 1, 1, RGBA, BYTE, guard.as_mut_ptr());
        check("read_none", glGetError() == 0x502 && guard == [42; 4]);
        glReadBuffer(COLOR);
        glDrawBuffers(0, null());
        glClearColor(1., 1., 1., 1.);
        glClear(0x4000);
        check(
            "draw_none",
            get(0xc01) == 0 && pixel(7, 3) == [255, 0, 0, 0],
        );
        glDrawBuffers(1, &COLOR);
        check(
            "draw_color",
            get(0xc01) == COLOR && get(0x8825) == COLOR && glGetError() == 0,
        );
        glDisable(0xb71);
        // A 32x16 texture with red/green halves and depths .25/.75 is
        // still the read attachment. Allocate separate destinations.
        const AUX: u32 = COLOR + 7;
        const NEAREST: u32 = 0x2600;
        const LINEAR: u32 = 0x2601;
        let mut dst = 0;
        let mut buffers = [0; 2];
        let mut other = 0;
        glGenFramebuffers(1, &mut dst);
        glGenRenderbuffers(2, buffers.as_mut_ptr());
        glGenTextures(1, &mut other);
        glBindFramebuffer(DRAW, dst);
        glBlitFramebuffer(0, 0, 32, 16, 0, 0, 48, 32, 0x4000, NEAREST);
        check("incomplete_blit", glGetError() == 0x506);
        glBindRenderbuffer(RB, buffers[0]);
        glRenderbufferStorage(RB, 0x8058, 48, 32);
        glFramebufferRenderbuffer(DRAW, COLOR, RB, buffers[0]);
        glBindRenderbuffer(RB, buffers[1]);
        glRenderbufferStorage(RB, 0x81a6, 48, 32);
        glFramebufferRenderbuffer(DRAW, DEPTH, RB, buffers[1]);
        glBindTexture(TEX, other);
        image(48, 32);
        glFramebufferTexture2D(DRAW, AUX, TEX, other, 0);
        check(
            "attachments",
            get(0x8cdf) >= 8
                && attachment(AUX, 0x8cd1) == other
                && glCheckFramebufferStatus(DRAW) == OK
                && glGetError() == 0,
        );
        glClearColor(0., 0., 1., 1.);
        glClear(0x4100);
        glDrawBuffer(AUX);
        glClearColor(1., 1., 0., 0.);
        glClear(0x4000);
        check(
            "select_aux",
            get(0xc01) == AUX && get(0xc02) == COLOR && glGetError() == 0,
        );
        glBlitFramebuffer(0, 0, 32, 16, 0, 0, 48, 32, 0x4100, LINEAR);
        check("linear_depth_error", glGetError() == 0x502);
        glBlitFramebuffer(0, 0, 32, 16, 0, 0, 48, 32, 0x4000, 0x2700);
        check("blit_bad_filter", glGetError() == 0x500);
        glBlitFramebuffer(0, 0, 32, 16, 0, 0, 48, 32, 0x4001, NEAREST);
        check("blit_bad_mask", glGetError() == 0x501);
        glBindFramebuffer(READ, dst);
        glReadBuffer(AUX);
        check(
            "blit_error_guard",
            pixel(6, 5) == [255, 255, 0, 0] && depth_at(5) == 1.,
        );
        glBindFramebuffer(READ, f);
        glColorMask(0, 0, 0, 0);
        glDepthMask(0);
        glEnable(0xc11);
        glScissor(3, 2, 38, 27);
        glBlitFramebuffer(0, 0, 32, 16, 0, 32, 48, 0, 0x4100, NEAREST);
        glDisable(0xc11);
        glDepthMask(1);
        glColorMask(1, 1, 1, 1);
        glBindFramebuffer(READ, dst);
        check(
            "aux_binding",
            get(0xc02) == AUX && get(0x8caa) == dst && glGetError() == 0,
        );
        let mut exact = true;
        for y in 0..32 {
            let mut row = [0u8; 192];
            glReadPixels(0, y, 48, 1, RGBA, BYTE, row.as_mut_ptr());
            for (x, p) in row.chunks_exact(4).enumerate() {
                let expected = if !(3..41).contains(&x) || !(2..29).contains(&y) {
                    [255, 255, 0, 0]
                } else if y < 16 {
                    [0, 255, 0, 255]
                } else {
                    [255, 0, 0, 0]
                };
                exact &= p == expected;
            }
        }
        check("blit_scissor_flip", exact && glGetError() == 0);
        check(
            "blit_depth",
            (depth_at(4) - 0.75).abs() < 0.00001
                && (depth_at(18) - 0.25).abs() < 0.00001
                && depth_at(29) == 1.
                && glGetError() == 0,
        );
        glReadBuffer(COLOR);
        check("untouched_primary", pixel(4, 4) == [0, 0, 255, 255]);
        glBindFramebuffer(READ, f);
        glDrawBuffers(1, &COLOR);
        glBlitFramebuffer(0, 0, 32, 16, 0, 0, 48, 32, 0x4000, LINEAR);
        glBindFramebuffer(READ, dst);
        check(
            "blit_linear",
            pixel(15, 15) == [191, 64, 0, 64]
                && pixel(15, 16) == [64, 191, 0, 191]
                && pixel(0, 0) == [255, 0, 0, 0]
                && pixel(47, 31) == [0, 255, 0, 255]
                && glGetError() == 0,
        );
        // Same FBO, separate attachments. Reverse source y and clip the
        // negative source x interval without changing the original mapping.
        glDrawBuffer(AUX);
        glBlitFramebuffer(-8, 32, 40, 0, 0, 0, 48, 32, 0x4000, NEAREST);
        check("blit_cross", glGetError() == 0);
        glReadBuffer(AUX);
        check(
            "blit_clip",
            pixel(1, 1) == [255, 255, 0, 0]
                && pixel(8, 1) == [0, 255, 0, 255]
                && pixel(47, 31) == [255, 0, 0, 0]
                && glGetError() == 0,
        );
        glBlitFramebuffer(0, 0, 32, 16, 0, 1, 0, 31, 0x4000, LINEAR);
        check(
            "zero_blit",
            pixel(1, 1) == [255, 255, 0, 0] && glGetError() == 0,
        );
        glBindFramebuffer(DRAW, 0);
        glBlitFramebuffer(0, 0, 48, 32, 48, 0, 0, 32, 0x4000, NEAREST);
        glBindFramebuffer(READ, 0);
        check(
            "window_blit",
            pixel(0, 1)[..3] == [0, 255, 0]
                && pixel(47, 1)[..3] == [255, 255, 0]
                && pixel(48, 1)[..3] == [0, 0, 255]
                && glGetError() == 0,
        );
        glBindFramebuffer(DRAW, dst);
        glDrawBuffer(COLOR);
        glBlitFramebuffer(0, 0, 48, 32, 0, 0, 48, 32, 0x4000, NEAREST);
        glBindFramebuffer(READ, dst);
        glReadBuffer(COLOR);
        check(
            "read_window_blit",
            pixel(47, 1)[..3] == [255, 255, 0]
                && pixel(0, 1)[..3] == [0, 255, 0]
                && glGetError() == 0,
        );
        glBindFramebuffer(READ, f);
        glRenderbufferStorage(RB, 0x81a5, 48, 32);
        glBlitFramebuffer(0, 0, 32, 16, 0, 0, 32, 16, 0x4100, NEAREST);
        check("depth_mismatch", glGetError() == 0x502);
        glBindFramebuffer(READ, dst);
        check("depth_mismatch_guard", pixel(0, 1)[..3] == [0, 255, 0]);
        let routes = [AUX, 0, COLOR];
        glDrawBuffers(3, routes.as_ptr());
        check(
            "mrt_routes",
            get(0x8824) >= 8
                && get(0x8825) == AUX
                && get(0x8826) == 0
                && get(0x8827) == COLOR
                && glGetError() == 0,
        );
        glDrawBuffers(2, [COLOR, COLOR].as_ptr());
        check(
            "mrt_duplicate",
            glGetError() == 0x502 && get(0x8825) == AUX && get(0x8827) == COLOR,
        );
        glDrawBuffers(1, [0x405].as_ptr());
        check(
            "mrt_invalid",
            glGetError() == 0x500 && get(0x8825) == AUX && get(0x8827) == COLOR,
        );
        glBindFramebuffer(DRAW, 0);
        check("mrt_default", get(0x8825) == 0x405 && get(0x8827) == 0);
        glBindFramebuffer(DRAW, dst);
        check(
            "mrt_restore",
            get(0x8825) == AUX && get(0x8827) == COLOR && glGetError() == 0,
        );
        let at = |mode, y| {
            glReadBuffer(mode);
            pixel(6, y)
        };
        glClearColor(0., 0., 1., 0.);
        glClear(0x4100);
        check(
            "mrt_clear",
            at(COLOR, 3) == [0, 0, 255, 0] && at(AUX, 10) == [0, 0, 255, 0] && glGetError() == 0,
        );
        glUniform4f(tint, 1., 0., 1., 1.);
        draw(1);
        check(
            "mrt_broadcast",
            at(COLOR, 3) == [255, 0, 255, 255]
                && at(AUX, 10) == [255, 0, 255, 255]
                && glGetError() == 0,
        );
        let multi = program(c"#version 110\nvoid main(){gl_FragData[0]=vec4(0.,1.,1.,1.);gl_FragData[2]=vec4(1.,1.,0.,0.);}");
        check("mrt_link", multi != 0 && glGetError() == 0);
        if multi == 0 {
            ExitProcess(252)
        }
        glUseProgram(multi);
        glEnable(0xb71);
        draw(0);
        draw(1);
        check(
            "mrt_output",
            at(COLOR, 3) == [255, 255, 0, 0]
                && at(AUX, 10) == [0, 255, 255, 255]
                && glGetError() == 0,
        );
        check(
            "mrt_depth",
            (depth_at(4) - 0.25).abs() < 0.0001
                && (depth_at(11) - 0.75).abs() < 0.0001
                && glGetError() == 0,
        );
        glDisable(0xb71);
        glDrawBuffers(3, [0, 0, AUX].as_ptr());
        draw(0);
        check(
            "mrt_sparse",
            at(AUX, 3) == [255, 255, 0, 0]
                && at(AUX, 10) == [0, 255, 255, 255]
                && at(COLOR, 3) == [255, 255, 0, 0]
                && glGetError() == 0,
        );
        glUseProgram(paint);
        glDrawBuffers(3, routes.as_ptr());
        glBindFramebuffer(READ, f);
        glBlitFramebuffer(0, 0, 32, 16, 0, 0, 32, 16, 0x4000, NEAREST);
        glBindFramebuffer(READ, dst);
        check(
            "mrt_blit",
            at(COLOR, 3) == [255, 0, 0, 0]
                && at(AUX, 3) == [255, 0, 0, 0]
                && at(COLOR, 10) == [0, 255, 0, 255]
                && at(AUX, 10) == [0, 255, 0, 255]
                && glGetError() == 0,
        );
        proc!(glClearBufferfv, (u32, i32, *const f32));
        proc!(glColorMaski, (u32, u8, u8, u8, u8));
        proc!(glEnablei, (u32, u32));
        proc!(glDisablei, (u32, u32));
        proc!(glIsEnabledi,(u32,u32)->u8);
        proc!(glGetBooleani_v, (u32, u32, *mut u8));
        proc!(glGetIntegeri_v, (u32, u32, *mut i32));
        const VALUE: u32 = 0x1800;
        const BLEND: u32 = 0xbe2;
        glClearColor(0., 0., 1., 0.);
        glClear(0x4100);
        glColorMaski(2, 1, 1, 0, 0);
        let mut mask = [9; 5];
        let mut defaults = [9; 5];
        glGetBooleani_v(0xc23, 2, mask.as_mut_ptr());
        glGetIntegeri_v(0xc23, 0, defaults.as_mut_ptr());
        check(
            "mrt_masks",
            mask == [1, 1, 0, 0, 9] && defaults == [1, 1, 1, 1, 9] && glGetError() == 0,
        );
        glClearBufferfv(VALUE, 2, [0., 1., 0., 1.].as_ptr());
        glClearBufferfv(VALUE, 1, [1.; 4].as_ptr());
        check(
            "mrt_index_clear",
            at(COLOR, 3) == [0, 255, 255, 0] && at(AUX, 3) == [0, 0, 255, 0] && glGetError() == 0,
        );
        glColorMask(1, 1, 1, 1);
        glEnable(0xc11);
        glScissor(0, 0, 32, 8);
        glClearBufferfv(VALUE, 0, [1., 1., 0., 1.].as_ptr());
        glClearBufferfv(0x1801, 0, &0.5);
        glDisable(0xc11);
        check(
            "mrt_index_scissor",
            at(AUX, 3) == [255, 255, 0, 255]
                && at(AUX, 12) == [0, 0, 255, 0]
                && at(COLOR, 3) == [0, 255, 255, 0]
                && (depth_at(4) - 0.5).abs() < 0.0001
                && depth_at(11) == 1.
                && glGetError() == 0,
        );
        glClearBufferfv(0x1801, 1, &0.25);
        check(
            "mrt_index_depth_error",
            glGetError() == 0x501 && (depth_at(4) - 0.5).abs() < 0.0001,
        );
        glClearBufferfv(VALUE, -1, [0.; 4].as_ptr());
        check("mrt_index_error", glGetError() == 0x501);
        glClear(0x4100);
        check(
            "mrt_clear_state",
            at(AUX, 3) == [0, 0, 255, 0]
                && at(COLOR, 3) == [0, 0, 255, 0]
                && depth_at(4) == 1.
                && glGetError() == 0,
        );
        glBlendFunc(1, 1);
        glEnablei(BLEND, 2);
        check(
            "mrt_index_enable",
            glIsEnabledi(BLEND, 2) == 1 && glGetError() == 0,
        );
        check(
            "mrt_index_first",
            glIsEnabledi(BLEND, 0) == 0 && glGetError() == 0,
        );
        glUniform4f(tint, 1., 0., 0., 1.);
        draw(1);
        check(
            "mrt_blend",
            at(COLOR, 3) == [255, 0, 255, 255]
                && at(AUX, 3) == [255, 0, 0, 255]
                && glGetError() == 0,
        );
        glEnable(BLEND);
        glDisablei(BLEND, 2);
        check(
            "mrt_index_disable",
            glIsEnabledi(BLEND, 2) == 0 && glIsEnabled(BLEND) == 1 && glGetError() == 0,
        );
        glDisable(BLEND);
        check(
            "mrt_index_global",
            glIsEnabled(BLEND) == 0
                && glIsEnabledi(BLEND, 0) == 0
                && glIsEnabledi(BLEND, 2) == 0
                && glGetError() == 0,
        );
        glGetBooleani_v(0xc23, 2, mask.as_mut_ptr());
        check(
            "mrt_global_mask",
            mask == [1, 1, 1, 1, 9] && glGetError() == 0,
        );
        proc!(glBindFragDataLocation, (u32, u32, *const u8));
        proc!(glGetFragDataLocation,(u32,*const u8)->i32);
        let named=program(c"#version 130\nout vec4 warm; out vec4 cool; void main(){warm=vec4(1.,0.,0.,1.);cool=vec4(0.,0.,1.,0.);}");
        check("mrt_named_link", named != 0 && glGetError() == 0);
        if named == 0 {
            ExitProcess(252)
        }
        let warm = c"warm".as_ptr().cast();
        let cool = c"cool".as_ptr().cast();
        let wi = glGetFragDataLocation(named, warm);
        let ci = glGetFragDataLocation(named, cool);
        check(
            "mrt_auto",
            wi >= 0
                && ci >= 0
                && wi != ci
                && glGetFragDataLocation(named, c"missing".as_ptr().cast()) == -1
                && glGetError() == 0,
        );
        glBindFragDataLocation(named, 0, c"gl_custom".as_ptr().cast());
        check("mrt_reserved", glGetError() == 0x502);
        glBindFragDataLocation(named, get(0x8824), cool);
        check("mrt_limit", glGetError() == 0x501);
        glBindFragDataLocation(named, 2, warm);
        glBindFragDataLocation(named, 0, cool);
        check(
            "mrt_pending",
            glGetFragDataLocation(named, warm) == wi
                && glGetFragDataLocation(named, cool) == ci
                && glGetError() == 0,
        );
        glLinkProgram(named);
        check(
            "mrt_linked",
            glGetFragDataLocation(named, warm) == 2
                && glGetFragDataLocation(named, cool) == 0
                && glGetError() == 0,
        );
        glUseProgram(named);
        draw(1);
        check(
            "mrt_named_first",
            at(COLOR, 9) == [255, 0, 0, 255] && at(AUX, 9) == [0, 0, 255, 0] && glGetError() == 0,
        );
        glBindFragDataLocation(named, 2, cool);
        glLinkProgram(named);
        let mut linked = 1;
        glGetProgramiv(named, 0x8b82, &mut linked);
        check("mrt_collision", linked == 0 && glGetError() == 0);
        glClear(0x4000);
        draw(1);
        check(
            "mrt_keep_current",
            at(COLOR, 9) == [255, 0, 0, 255] && at(AUX, 9) == [0, 0, 255, 0] && glGetError() == 0,
        );
        glBindFragDataLocation(named, 0, warm);
        glLinkProgram(named);
        draw(1);
        check(
            "mrt_relink",
            glGetFragDataLocation(named, warm) == 0
                && glGetFragDataLocation(named, cool) == 2
                && at(AUX, 9) == [255, 0, 0, 255]
                && at(COLOR, 9) == [0, 0, 255, 0]
                && glGetError() == 0,
        );
        glUseProgram(paint);
        glDeleteProgram(named);
        // Use exact eighth-pixel positions on the 48x32 target.
        // Slot zero writes cyan to the texture and slot two writes
        // yellow to the renderbuffer. Check all channels of both.
        glViewport(0, 0, 64, 32);
        glUseProgram(multi);
        glBindVertexArray(arrays[0]);
        glBindBuffer(0x8892, vertices[0]);
        glClearColor(0., 0., 0., 0.);
        for (name, right) in [("fbo_tile", 253), ("fbo_canvas", 381)] {
            let mut tri = [0f32; 9];
            for (p, (x, y)) in
                tri.chunks_exact_mut(3)
                    .zip([(1., 8.), (right as f32, 9.), (9., 254.)])
            {
                p[0] = x / 256. - 1.;
                p[1] = 1. - y / 128.;
            }
            glBufferData(0x8892, 36, tri.as_ptr().cast(), 0x88e4);
            glClear(0x4000);
            glDrawArrays(4, 0, 3);
            let mut exact = true;
            for (mode, inside) in [(AUX, [0, 255, 255, 255]), (COLOR, [255, 255, 0, 0])] {
                glReadBuffer(mode);
                for y in 0..32 {
                    let mut row = [0u8; 192];
                    glReadPixels(0, 31 - y, 48, 1, RGBA, BYTE, row.as_mut_ptr());
                    for x in 0..48 {
                        let (u, v) = (8 * x + 4, 8 * y + 4);
                        let covered = (right - 1) * (v - 8) > u - 1
                            && (9 - right) * (v - 9) > 245 * (u - right)
                            && -8 * (v - 254) > -246 * (u - 9);
                        let at = x as usize * 4;
                        exact &= row[at..at + 4] == if covered { inside } else { [0; 4] };
                    }
                }
            }
            check(name, exact && glGetError() == 0);
        }
        glUseProgram(paint);
        glDeleteProgram(multi);
        glDrawBuffer(COLOR);
        glReadBuffer(COLOR);
        check(
            "mrt_reset",
            get(0x8827) == 0 && get(0x8825) == COLOR && glGetError() == 0,
        );
        glDeleteTextures(1, &other);
        check(
            "aux_delete",
            attachment(AUX, 0x8cd0) == 0 && glCheckFramebufferStatus(FB) == OK,
        );
        glDeleteRenderbuffers(2, buffers.as_ptr());
        glDeleteFramebuffers(1, &dst);
        glBindRenderbuffer(RB, r);
        glBindFramebuffer(FB, 0);
        glClearColor(0., 0., 1., 1.);
        glClear(0x4000);
        glBindFramebuffer(FB, f);
        check(
            "blit_cleanup",
            glGetError() == 0 && glIsFramebuffer(dst) == 0,
        );
        glBindFramebuffer(DRAW, 0);
        check(
            "split",
            get(0x8caa) == f
                && get(0x8ca6) == 0
                && get(0xc01) == 0x405
                && pixel(7, 12) == [0, 255, 0, 255],
        );
        glBindFramebuffer(READ, 0);
        check("window_intact", pixel(7, 12)[..3] == [0, 0, 255]);
        glViewport(0, 0, 64, 64);
        glBindTexture(TEX, tex);
        glUseProgram(sample);
        draw(1);
        check("sample_bottom", pixel(17, 12)[..3] == [255, 0, 0]);
        check(
            "sample_top",
            pixel(17, 52)[..3] == [0, 255, 0] && glGetError() == 0,
        );
        proc!(glActiveTexture, (u32));
        proc!(glUniform1i, (i32, i32));
        let pair = link(
            c"#version 110\nattribute vec3 pos; varying vec2 uv, vu; void main(){ uv=pos.xy*0.5+0.5; vu=pos.yx*0.5+0.5; gl_Position=vec4(pos,1.0); }",
            c"#version 110\nuniform sampler2D baseMap, detailMap; varying vec2 uv, vu; void main(){ gl_FragColor=texture2D(baseMap,uv)*0.5+texture2D(detailMap,vu); }",
        );
        check("pair_link", pair != 0 && glGetError() == 0);
        glUseProgram(pair);
        let base = glGetUniformLocation(pair, c"baseMap".as_ptr().cast());
        let detail = glGetUniformLocation(pair, c"detailMap".as_ptr().cast());
        let mut maps = [0; 2];
        glGenTextures(2, maps.as_mut_ptr());
        let texel = |unit: usize, x: usize, y: usize| {
            if unit == 0 {
                [32 + 16 * x as u8, 24 * y as u8, 0, 64]
            } else {
                [0, 8 * x as u8, 32 + 16 * y as u8, 128]
            }
        };
        for (i, &map) in maps.iter().enumerate() {
            glActiveTexture(0x84c0 + i as u32);
            glBindTexture(TEX, map);
            glTexParameteri(TEX, 0x2801, 0x2600);
            glTexParameteri(TEX, 0x2800, 0x2600);
            let image: [[u8; 4]; 64] = core::array::from_fn(|k| texel(i, k % 8, k / 8));
            glTexImage2D(TEX, 0, 0x8058, 8, 8, 0, RGBA, BYTE, image.as_ptr().cast());
        }
        check("pair_bound", base >= 0 && detail >= 0 && glGetError() == 0);
        for (unit, label) in [(0, "pair_pixels"), (1, "pair_swap")] {
            glUniform1i(base, unit as i32);
            glUniform1i(detail, 1 - unit as i32);
            draw(1);
            let mut ok = true;
            for y in 0..64 {
                let mut row = [0u8; 256];
                glReadPixels(0, y as i32, 64, 1, RGBA, BYTE, row.as_mut_ptr());
                for (x, p) in row.chunks_exact(4).enumerate() {
                    let a = texel(unit, x / 8, y / 8);
                    let b = texel(1 - unit, y / 8, x / 8);
                    ok &= (0..3).all(|c| p[c] == a[c] / 2 + b[c]);
                }
            }
            check(label, ok && glGetError() == 0);
        }
        glUseProgram(sample);
        glActiveTexture(0x84c0);
        glDeleteTextures(2, maps.as_ptr());
        glDeleteProgram(pair);
        check("pair_cleanup", glGetError() == 0);
        // The source is wider than one hardware window. Change the
        // contents in place and verify the whole image after each upload.
        let mut source = 0;
        glGenTextures(1, &mut source);
        glBindTexture(TEX, source);
        glTexParameteri(TEX, 0x2801, 0x2600);
        glTexParameteri(TEX, 0x2800, 0x2600);
        for (label, salt) in [("point_windows", 0u8), ("point_reupload", 177)] {
            let mut data = [0u8; 32 * 16 * 4];
            for (i, p) in data.chunks_exact_mut(4).enumerate() {
                p.copy_from_slice(&[
                    (i % 32 * 8) as u8,
                    (i / 32 * 16) as u8,
                    (i as u8) ^ salt,
                    255,
                ]);
            }
            glTexImage2D(TEX, 0, 0x8058, 32, 16, 0, RGBA, BYTE, data.as_ptr());
            draw(1);
            let mut exact = true;
            for y in 0..64 {
                let mut row = [0u8; 64 * 4];
                glReadPixels(0, y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
                for (x, p) in row.chunks_exact(4).enumerate() {
                    let at = ((y as usize / 4) * 32 + x / 2) * 4;
                    exact &= p[..3] == data[at..at + 3];
                }
            }
            check(label, exact && glGetError() == 0);
        }
        // An exact two-axis ramp sampled through several source windows.
        let mut ramp = [0u8; 32 * 16 * 4];
        for (i, p) in ramp.chunks_exact_mut(4).enumerate() {
            p.copy_from_slice(&[(i % 32 * 8) as u8, (i / 32 * 16) as u8, 47, 255]);
        }
        for key in [0x2801, 0x2800] {
            glTexParameteri(TEX, key, 0x2601);
        }
        for key in [0x2802, 0x2803] {
            glTexParameteri(TEX, key, 0x812f);
        }
        glTexImage2D(TEX, 0, 0x8058, 32, 16, 0, RGBA, BYTE, ramp.as_ptr());
        draw(1);
        let mut exact = true;
        for y in 0..64 {
            let mut row = [0u8; 256];
            glReadPixels(0, y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
            for (x, p) in row.chunks_exact(4).enumerate() {
                let r = (4 * x as i32 - 2).clamp(0, 248) as u8;
                let g = (4 * y - 6).clamp(0, 240) as u8;
                exact &= p[..3] == [r, g, 47];
            }
        }
        check("bilinear_windows", exact && glGetError() == 0);
        // Preserve actual alpha, including zero and an exact match to
        // the private render target's clear color at the other edge.
        let (mut alpha_fb, mut alpha_tex) = (0, 0);
        glGenFramebuffers(1, &mut alpha_fb);
        glGenTextures(1, &mut alpha_tex);
        glBindFramebuffer(FB, alpha_fb);
        glBindTexture(TEX, alpha_tex);
        image(64, 64);
        glFramebufferTexture2D(FB, COLOR, TEX, alpha_tex, 0);
        glDrawBuffer(COLOR);
        glReadBuffer(COLOR);
        check("alpha_target", glCheckFramebufferStatus(FB) == 0x8cd5);
        glBindTexture(TEX, source);
        let mut pixels = [0u8; 32 * 4];
        for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
            p.copy_from_slice(&[17, 34, 51, (8 * i) as u8]);
        }
        for (label, filter) in [("alpha_bilinear", 0x2601), ("alpha_nearest", 0x2600)] {
            if filter == 0x2600 {
                pixels[127] = 255;
            }
            glTexImage2D(TEX, 0, 0x8058, 32, 1, 0, RGBA, BYTE, pixels.as_ptr());
            for key in [0x2801, 0x2800] {
                glTexParameteri(TEX, key, filter);
            }
            glClearColor(0., 1., 0., 1.);
            glClear(0x4000);
            draw(1);
            let mut ok = true;
            for y in 0..64 {
                let mut row = [0u8; 256];
                glReadPixels(0, y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
                for (x, p) in row.chunks_exact(4).enumerate() {
                    let alpha = if filter == 0x2600 {
                        pixels[(x / 2) * 4 + 3]
                    } else {
                        (x as i32 * 4 - 2).clamp(0, 248) as u8
                    };
                    ok &= p == [17, 34, 51, alpha];
                }
            }
            check(label, ok && glGetError() == 0);
        }
        let tilt=link(c"#version 110\nattribute vec3 pos; varying vec2 uv; void main(){ uv=pos.xy*0.5+0.5; float w=1.5+0.5*pos.x; gl_Position=vec4(pos.xy*w,0.0,w); }",c"#version 110\nuniform sampler2D source; varying vec2 uv; void main(){gl_FragColor=texture2D(source,uv);}");
        glUseProgram(tilt);
        glClear(0x4000);
        draw(1);
        let mut ok = tilt != 0;
        for y in 0..64 {
            let mut row = [0u8; 256];
            glReadPixels(0, y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
            for (x, p) in row.chunks_exact(4).enumerate() {
                let index = 32 * (2 * x + 1) / (255 - 2 * x);
                ok &= p == &pixels[4 * index..4 * index + 4];
            }
        }
        check("projected_windows", ok && glGetError() == 0);
        for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
            p[3] = (5 * i) as u8;
        }
        glTexImage2D(TEX, 0, 0x8058, 32, 1, 0, RGBA, BYTE, pixels.as_ptr());
        for key in [0x2801, 0x2800] {
            glTexParameteri(TEX, key, 0x2601);
        }
        glClear(0x4000);
        draw(1);
        let mut ok = true;
        for y in 0..64 {
            let mut row = [0u8; 256];
            glReadPixels(0, y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
            for (x, p) in row.chunks_exact(4).enumerate() {
                let x = x as i32;
                let d = 255 - 2 * x;
                let alpha = ((5 * (64 * (2 * x + 1) - d) + d) / (2 * d)).clamp(0, 155) as u8;
                ok &= p == [17, 34, 51, alpha];
            }
        }
        check("filtered_tilt_windows", ok && glGetError() == 0);
        glUseProgram(sample);
        glDeleteProgram(tilt);
        upload_chain();
        for (label, filter) in [("glsl_mip_point", 0x2700), ("glsl_mip_linear", 0x2703)] {
            glTexParameteri(TEX, 0x2801, filter);
            glClear(0x4000);
            draw(1);
            let mut ok = true;
            for y in 0..64 {
                let mut row = [0u8; 256];
                glReadPixels(0, y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
                for (i, p) in row.chunks_exact(4).enumerate() {
                    ok &= p == [30, i as u8, 70, (3 * i) as u8];
                }
            }
            check(label, ok && glGetError() == 0);
        }
        proc!(glGenerateMipmap, (u32));
        upload_base();
        glGenerateMipmap(TEX);
        glTexParameteri(TEX, 0x2801, 0x2700);
        glClear(0x4000);
        draw(1);
        let mut ok = true;
        for y in 0..64 {
            let mut row = [0u8; 256];
            glReadPixels(0, y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
            for (i, p) in row.chunks_exact(4).enumerate() {
                ok &= p == [34, (4 * i + 1) as u8, 73, (253 - 4 * i) as u8];
            }
        }
        check("glsl_generate", ok && glGetError() == 0);
        glBindFramebuffer(FB, 0);
        glDeleteFramebuffers(1, &alpha_fb);
        glDeleteTextures(1, &alpha_tex);
        glDeleteTextures(1, &source);
        glBindTexture(TEX, tex);
        draw(1);
        glUseProgram(0);
        glDeleteProgram(paint);
        glDeleteProgram(sample);
        glBindFramebuffer(FB, f);
        image(128, 128);
        glRenderbufferStorage(RB, 0x81a6, 128, 128);
        glViewport(0, 0, 128, 128);
        glClearColor(0., 0., 0., 0.);
        glClear(0x4100);
        let gradient = glCreateProgram();
        for (stage,source) in [
            (0x8b31,c"#version 110\nattribute vec3 pos; varying vec4 rgb; void main(){ vec2 p=pos.xy*0.5+0.5; rgb=vec4(p.x,p.y,1.0-p.x,1.0); gl_Position=vec4(pos,1.0); }"),
            (0x8b30,c"#version 110\nvarying vec4 rgb; void main(){gl_FragColor=rgb;}")
        ] {
            let shader=glCreateShader(stage);
            glShaderSource(shader,1,&source.as_ptr().cast(),null());
            glCompileShader(shader);
            glAttachShader(gradient,shader);
            glDeleteShader(shader);
        }
        glBindAttribLocation(gradient, 0, c"pos".as_ptr().cast());
        glLinkProgram(gradient);
        let mut linked = 0;
        glGetProgramiv(gradient, 0x8b82, &mut linked);
        check(
            "gradient_link",
            linked == 1 && glCheckFramebufferStatus(FB) == OK,
        );
        glUseProgram(gradient);
        draw(1);
        let exact = gradient_matches(3);
        check("gradient_all_pixels", exact && glGetError() == 0);
        glUseProgram(0);
        glDeleteProgram(gradient);
        include!("gl_uniform.rs");
        glBindVertexArray(0);
        glDeleteVertexArrays(2, arrays.as_ptr());
        glDeleteBuffers(2, vertices.as_ptr());
        glBindFramebuffer(FB, f);
        image(8, 8);
        glRenderbufferStorage(RB, 0x81a6, 8, 8);
        glViewport(0, 0, 8, 8);
        glClearColor(1., 0., 1., 1.);
        glClear(0x4100);
        check(
            "resize",
            glCheckFramebufferStatus(FB) == OK && pixel(7, 7) == [255, 0, 255, 255],
        );
        glDeleteRenderbuffers(1, &r);
        check(
            "depth_deleted",
            get(0x8ca7) == 0
                && attachment(DEPTH, 0x8cd0) == 0
                && glIsRenderbuffer(r) == 0
                && glCheckFramebufferStatus(FB) == OK,
        );
        check("missing_depth", depth_at(3) == -1. && glGetError() == 0x502);
        glEnable(0xb71);
        glDepthFunc(0x200);
        glColor4f(0., 1., 1., 1.);
        glBegin(4);
        glVertex2f(-1., -1.);
        glVertex2f(1., -1.);
        glVertex2f(1., 1.);
        glEnd();
        check(
            "no_depth",
            pixel(6, 2) == [0, 255, 255, 255] && glGetError() == 0,
        );
        // An inactive framebuffer retains the old color image through
        // deletion and reuse of the numeric texture name.
        let mut saved = 0;
        glGenFramebuffers(1, &mut saved);
        glBindFramebuffer(FB, saved);
        glFramebufferTexture2D(FB, COLOR, TEX, tex, 0);
        glBindFramebuffer(FB, f);
        glDeleteTextures(1, &tex);
        check(
            "color_deleted",
            attachment(COLOR, 0x8cd0) == 0 && glCheckFramebufferStatus(FB) == 0x8cd7,
        );
        glBindTexture(TEX, tex);
        image(2, 2);
        glFramebufferTexture2D(FB, COLOR, TEX, tex, 0);
        glClearColor(1., 1., 0., 1.);
        glClear(0x4000);
        check(
            "reuse",
            pixel(1, 1) == [255, 255, 0, 255] && glGetError() == 0,
        );
        glBindFramebuffer(READ, saved);
        check(
            "retained",
            pixel(6, 2) == [0, 255, 255, 255] && glGetError() == 0,
        );
        glDeleteFramebuffers(1, &saved);
        check(
            "read_restored",
            get(0x8caa) == 0 && get(0x8ca6) == f && get(0xc02) == 0x405,
        );
        // The diagonal runs through sample centers across two tile seams.
        // Additive blending exposes both holes and double hits. Either
        // owner is legal on the edge, but exactly one must contribute.
        glBindFramebuffer(FB, f);
        image(131, 131);
        glViewport(0, 0, 131, 131);
        glDisable(0xb71);
        glClearColor(0., 0., 0., 0.);
        glClear(0x4000);
        glEnable(0xc11);
        glScissor(1, 2, 129, 128);
        glEnable(BLEND);
        glBlendFunc(1, 1);
        glBegin(4);
        glColor4f(1., 0., 0., 1.);
        glVertex2f(-1., -1.);
        glVertex2f(1., -1.);
        glVertex2f(1., 1.);
        glColor4f(0., 1., 0., 1.);
        glVertex2f(1., 1.);
        glVertex2f(-1., 1.);
        glVertex2f(-1., -1.);
        glEnd();
        glDisable(BLEND);
        glDisable(0xc11);
        let mut row = [0u8; 131 * 4];
        let (mut outside, mut edges, mut interior) = (true, true, true);
        for y in 0..131 {
            glReadPixels(0, y, 131, 1, RGBA, BYTE, row.as_mut_ptr());
            for (x, p) in row.chunks_exact(4).enumerate() {
                let x = x as i32;
                let red = p == [255, 0, 0, 255];
                let green = p == [0, 255, 0, 255];
                if !(1..130).contains(&x) || !(2..130).contains(&y) {
                    outside &= p == [0; 4];
                } else if x == y {
                    edges &= red || green;
                } else {
                    interior &= if x > y { red } else { green };
                }
            }
        }
        check("tiled_scissor", outside);
        check("tiled_edge_once", edges);
        check("tiled_faces", interior && glGetError() == 0);
        glDeleteTextures(1, &tex);
        glDeleteFramebuffers(1, &f);
        check(
            "restored",
            get(0x8ca6) == 0
                && get(0x8caa) == 0
                && glIsFramebuffer(f) == 0
                && pixel(17, 52)[..3] == [0, 255, 0]
                && glGetError() == 0,
        );
        glBindFramebuffer(FB, f);
        check("stale", glGetError() == 0x502 && get(0x8ca6) == 0);
        gl_stencil::verify(&mut check);
        check("present", SwapBuffers(dc) != 0);
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
