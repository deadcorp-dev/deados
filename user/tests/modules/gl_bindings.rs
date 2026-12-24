//! GLSL resource bindings, program updates and a textured draw through WGL.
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

const BYTE: u32 = 0x1401;
const RGBA: u32 = 0x1908;
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let mut failures = 0;
    let mut check = |label: &str, ok: bool| {
        let mut line = [0; 80];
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
        proc!(glCreateShader,(u32)->u32);
        proc!(glShaderSource, (u32, i32, *const *const u8, *const i32));
        proc!(glCompileShader, (u32));
        proc!(glGetShaderiv, (u32, u32, *mut i32));
        proc!(glCreateProgram,()->u32);
        proc!(glAttachShader, (u32, u32));
        proc!(glLinkProgram, (u32));
        proc!(glGetProgramiv, (u32, u32, *mut i32));
        proc!(glUseProgram, (u32));
        proc!(glVertexAttribPointer, (u32, i32, u32, u8, i32, *const u8));
        proc!(glEnableVertexAttribArray, (u32));
        proc!(glDisableVertexAttribArray, (u32));
        proc!(glDeleteProgram, (u32));
        proc!(glDeleteShader, (u32));
        proc!(glIsProgram,(u32)->u8);
        let stage = |kind, src: &core::ffi::CStr| {
            let id = glCreateShader(kind);
            glShaderSource(id, 1, &src.as_ptr().cast(), null());
            glCompileShader(id);
            let mut ok = 0;
            glGetShaderiv(id, 0x8b81, &mut ok);
            (id, ok != 0)
        };
        let attached = |v, f| {
            let id = glCreateProgram();
            glAttachShader(id, v);
            glAttachShader(id, f);
            glDeleteShader(v);
            glDeleteShader(f);
            id
        };
        let query = |id, key| {
            let mut v = -1;
            glGetProgramiv(id, key, &mut v);
            v
        };
        let link = |id| {
            glLinkProgram(id);
            query(id, 0x8b82) == 1
        };
        let (vs, v) = stage(
            0x8b31,
            cr#"#version 420 core
#if __VERSION__ != 420
#error version
#endif
layout(location=0) in vec2 pos;
layout(std140,binding=6) uniform Shape {vec4 transform;};
out vec2 uv;
void main(){
    gl_Position=vec4(pos*transform.xy+transform.zw,0.,1.);
    uv=pos*.5+vec2(.5);
}"#,
        );
        let (fs, f) = stage(
            0x8b30,
            cr#"#version 420 core
#define BASE 3
layout(binding=BASE) uniform sampler2D images[2];
layout(binding=7,std140) uniform Paint {vec4 tint;} materials[2];
in vec2 uv;
layout(location=0) out vec4 paint;
void main(){paint=texture(images[1],uv)*materials[1].tint;}"#,
        );
        check("binding_vs", v);
        check("binding_fs", f);
        let p = attached(vs, fs);
        let ready = link(p);
        check("binding_link", ready && glGetError() == 0);
        if !ready {
            ExitProcess(252)
        }
        proc!(glGetUniformLocation,(u32,*const u8)->i32);
        proc!(glGetUniformiv, (u32, i32, *mut i32));
        proc!(glGetUniformfv, (u32, i32, *mut f32));
        proc!(glGetnUniformiv, (u32, i32, i32, *mut i32));
        proc!(glGetnUniformivARB, (u32, i32, i32, *mut i32));
        proc!(glGetUniformBlockIndex,(u32,*const u8)->u32);
        proc!(glGetActiveUniformBlockiv, (u32, u32, u32, *mut i32));
        proc!(
            glGetActiveUniformBlockName,
            (u32, u32, i32, *mut i32, *mut u8)
        );
        proc!(glGetUniformIndices, (u32, i32, *const *const u8, *mut u32));
        proc!(glGetActiveUniformsiv, (u32, i32, *const u32, u32, *mut i32));
        proc!(glUniformBlockBinding, (u32, u32, u32));
        proc!(glUniform1i, (i32, i32));
        proc!(glUniform1iv, (i32, i32, *const i32));
        proc!(glProgramUniform1i, (u32, i32, i32));
        proc!(glProgramUniform1iv, (u32, i32, i32, *const i32));
        proc!(glUniform4f, (i32, f32, f32, f32, f32));
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glBindBuffer, (u32, u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glBindBufferBase, (u32, u32, u32));
        proc!(glDeleteBuffers, (i32, *const u32));
        proc!(glActiveTexture, (u32));
        let location = |p, name: &core::ffi::CStr| glGetUniformLocation(p, name.as_ptr().cast());
        let index = |p, name: &core::ffi::CStr| glGetUniformBlockIndex(p, name.as_ptr().cast());
        let info = |p, i, key| {
            let mut n = -1;
            glGetActiveUniformBlockiv(p, i, key, &mut n);
            n
        };
        let unit = |p, loc| {
            let mut n = -1;
            glGetUniformiv(p, loc, &mut n);
            n
        };

        let shape = index(p, c"Shape");
        let zero = index(p, c"Paint[0]");
        let one = index(p, c"Paint[1]");
        let a = location(p, c"images");
        let b = location(p, c"images[1]");
        check(
            "binding_indices",
            shape != u32::MAX && zero != one && zero != u32::MAX && one != u32::MAX,
        );
        check(
            "binding_alias",
            index(p, c"Paint") == zero && index(p, c"Missing") == u32::MAX,
        );
        check(
            "binding_locations",
            a >= 0 && b >= 0 && a != b && location(p, c"images[0]") == a,
        );
        let binding = |i| info(p, i, 0x8a3f);
        check("binding_shape", binding(shape) == 6);
        check(
            "binding_block_array",
            binding(zero) == 7 && binding(one) == 8,
        );
        check("binding_samplers", unit(p, a) == 3 && unit(p, b) == 4);
        let mut fv = 0.;
        glGetUniformfv(p, b, &mut fv);
        check("binding_float", fv == 4.);
        let mut bounded = [-1i32; 2];
        glGetnUniformiv(p, a, 4, bounded.as_mut_ptr());
        check("binding_bounded", bounded == [3, -1] && glGetError() == 0);
        glGetnUniformivARB(p, b, 4, bounded.as_mut_ptr());
        check("binding_arb", bounded == [4, -1] && glGetError() == 0);
        glGetUniformiv(p, -1, bounded.as_mut_ptr());
        check(
            "binding_invalid",
            glGetError() == 0x502 && bounded == [4, -1],
        );
        check(
            "binding_sizes",
            query(p, 0x8a36) == 3 && query(p, 0x8b86) == 3 && info(p, one, 0x8a40) == 16,
        );
        let mut name = [0u8; 32];
        let mut n = 0;
        glGetActiveUniformBlockName(p, one, 32, &mut n, name.as_mut_ptr());
        check("binding_name", n == 8 && &name[..9] == b"Paint[1]\0");
        let mut member = u32::MAX;
        glGetUniformIndices(p, 1, &c"Paint.tint".as_ptr().cast(), &mut member);
        let mut owner = -1;
        glGetActiveUniformsiv(p, 1, &member, 0x8a3a, &mut owner);
        check(
            "binding_member",
            member != u32::MAX
                && owner == zero as i32
                && info(p, zero, 0x8a43) == member as i32
                && info(p, one, 0x8a43) == member as i32
                && glGetError() == 0,
        );
        check(
            "binding_stages",
            info(p, shape, 0x8a44) == 1 && info(p, shape, 0x8a46) == 0 && info(p, one, 0x8a46) == 1,
        );
        glProgramUniform1i(p, b, 9);
        check(
            "binding_unbound",
            unit(p, a) == 3 && unit(p, b) == 9 && glGetError() == 0,
        );
        glProgramUniform1iv(p, a, 2, [5, 6].as_ptr());
        glUniformBlockBinding(p, one, 12);
        check(
            "binding_direct_array",
            unit(p, a) == 5 && unit(p, b) == 6 && binding(one) == 12 && binding(zero) == 7,
        );
        glUseProgram(p);
        glUniform1i(a, 1);
        check("binding_current", unit(p, a) == 1 && unit(p, b) == 6);
        check("binding_relink", link(p) && glGetError() == 0);
        let (a, b) = (location(p, c"images[0]"), location(p, c"images[1]"));
        let (shape, one) = (index(p, c"Shape"), index(p, c"Paint[1]"));
        check(
            "binding_restored",
            unit(p, a) == 3 && unit(p, b) == 4 && binding(shape) == 6 && binding(one) == 8,
        );

        // These are independent assignments to the texture and UBO namespaces.
        const UBO: u32 = 0x8a11;
        let mut buffers = [0; 5];
        glGenBuffers(5, buffers.as_mut_ptr());
        for ((slot, data), id) in [
            (6, [0.5f32, 1., -0.5, 0.]),
            (11, [0.5, 1., 0.5, 0.]),
            (7, [0., 0., 1., 1.]),
            (8, [1., 0., 0., 1.]),
            (9, [0., 1., 0., 1.]),
        ]
        .into_iter()
        .zip(buffers)
        {
            glBindBuffer(UBO, id);
            glBufferData(UBO, 16, data.as_ptr().cast(), 0x88e4);
            glBindBufferBase(UBO, slot, id);
        }
        let mut textures = [0; 2];
        glGenTextures(2, textures.as_mut_ptr());
        for ((slot, pixel), id) in [(4, [255u8, 0, 255, 255]), (5, [0, 255, 255, 255])]
            .into_iter()
            .zip(textures)
        {
            glActiveTexture(0x84c0 + slot);
            glBindTexture(0xde1, id);
            glTexParameteri(0xde1, 0x2801, 0x2600);
            glTexParameteri(0xde1, 0x2800, 0x2600);
            glTexImage2D(0xde1, 0, 0x8058, 1, 1, 0, RGBA, BYTE, pixel.as_ptr().cast());
        }
        glActiveTexture(0x84c0);
        let corners = [[-1f32, -1.], [1., -1.], [-1., 1.], [1., 1.]];
        glVertexAttribPointer(0, 2, 0x1406, 0, 0, corners.as_ptr().cast());
        glEnableVertexAttribArray(0);
        check("binding_resources", glGetError() == 0);
        include!("gl_uniform_locations.rs");
        // Interpolate both factors before multiplying. The middle
        // channel is zero at all four corners, and positive inside.
        let (vs, v) = stage(
            0x8b31,
            cr#"#version 330 core
layout(location=0) in vec2 pos;
out vec2 uv;
void main(){ gl_Position=vec4(pos,0.,1.); uv=pos*.5+vec2(.5); }"#,
        );
        let (fs, f) = stage(
            0x8b30,
            cr#"#version 330 core
in vec2 uv;
out vec4 paint;
void main(){
    paint=vec4(uv.x,uv.x,uv.y,uv.y)*vec4(uv.x,1.-uv.x,uv.x,uv.y);
}"#,
        );
        let product = attached(vs, fs);
        let linked = link(product);
        check("binding_product_link", v && f && linked);
        if linked {
            glUseProgram(product);
            let gradient = |alpha: bool| {
                glDrawArrays(5, 0, 4);
                static mut GRADIENT: [[u8; 4]; 4096] = [[0; 4]; 4096];
                let pixels = &mut *(&raw mut GRADIENT);
                glReadPixels(0, 0, 64, 64, RGBA, BYTE, pixels.as_mut_ptr().cast());
                pixels.iter().enumerate().all(|(i, color)| {
                    let x = 2 * (i % 64) + 1;
                    let y = 2 * (i / 64) + 1;
                    let byte = |v: usize| ((v * 255 + 8192) / 16384) as u8;
                    color[..3] == [byte(x * x), byte(x * (128 - x)), byte(x * y)]
                        && (!alpha || color[3] == byte(y * y))
                }) && glGetError() == 0
            };
            check("binding_products", gradient(false));
            // The RGBA attachment also exposes the fourth product.
            proc!(glGenFramebuffers, (i32, *mut u32));
            proc!(glDeleteFramebuffers, (i32, *const u32));
            proc!(glBindFramebuffer, (u32, u32));
            proc!(glGenRenderbuffers, (i32, *mut u32));
            proc!(glDeleteRenderbuffers, (i32, *const u32));
            proc!(glBindRenderbuffer, (u32, u32));
            proc!(glRenderbufferStorage, (u32, u32, i32, i32));
            proc!(glFramebufferRenderbuffer, (u32, u32, u32, u32));
            proc!(glCheckFramebufferStatus,(u32)->u32);
            const FB: u32 = 0x8d40;
            const RB: u32 = 0x8d41;
            let (mut fb, mut rb) = (0, 0);
            glGenFramebuffers(1, &mut fb);
            glGenRenderbuffers(1, &mut rb);
            glBindFramebuffer(FB, fb);
            glBindRenderbuffer(RB, rb);
            glRenderbufferStorage(RB, 0x8058, 64, 64);
            glFramebufferRenderbuffer(FB, 0x8ce0, RB, rb);
            check(
                "binding_product_target",
                glCheckFramebufferStatus(FB) == 0x8cd5,
            );
            check("binding_product_rgba", gradient(true));
            glBindFramebuffer(FB, 0);
            glDeleteFramebuffers(1, &fb);
            glDeleteRenderbuffers(1, &rb);
            glUseProgram(p);
        }
        glDeleteProgram(product);
        check(
            "binding_product_drop",
            glIsProgram(product) == 0 && glGetError() == 0,
        );
        // The second lookup varies along Y. Reusing the first UV for
        // both samplers swaps two quadrants. Exercise both operations
        // and delete the bound images before the next single sample.
        let mut pair = [0; 2];
        glGenTextures(2, pair.as_mut_ptr());
        let pixels = [
            [[255u8, 0, 64, 255], [0, 255, 128, 255]],
            [[255u8, 0, 128, 255], [0, 255, 64, 255]],
        ];
        for (i, &id) in pair.iter().enumerate() {
            glActiveTexture(0x84c0 + i as u32);
            glBindTexture(0xde1, id);
            glTexParameteri(0xde1, 0x2801, 0x2600);
            glTexParameteri(0xde1, 0x2800, 0x2600);
            glTexImage2D(
                0xde1,
                0,
                0x8058,
                2,
                1,
                0,
                RGBA,
                BYTE,
                pixels[i].as_ptr().cast(),
            );
        }
        for (source, label, add, tint) in [
            (
                cr#"#version 420 core
layout(binding=0) uniform sampler2D a;
layout(binding=1) uniform sampler2D b;
in vec2 uv;
out vec4 paint;
void main(){ paint=texture(a,uv)+texture(b,uv.yx); }"#,
                "binding_tex_add",
                true,
                false,
            ),
            (
                cr#"#version 420 core
layout(binding=0) uniform sampler2D a;
layout(binding=1) uniform sampler2D b;
in vec2 uv;
out vec4 paint;
void main(){ paint=texture(a,uv)*texture(b,uv.yx); }"#,
                "binding_tex_mul",
                false,
                false,
            ),
            (
                cr#"#version 420 core
layout(binding=0) uniform sampler2D a;
layout(binding=1) uniform sampler2D b;
in vec2 uv;
out vec4 paint;
void main(){ paint=texture(a,uv)*vec4(uv,.75,.5)*texture(b,uv.yx); }"#,
                "binding_tint_first",
                false,
                true,
            ),
            (
                cr#"#version 420 core
layout(binding=0) uniform sampler2D a;
layout(binding=1) uniform sampler2D b;
in vec2 uv;
out vec4 paint;
void main(){ paint=texture(a,uv)*texture(b,uv.yx)*vec4(uv,.75,.5); }"#,
                "binding_tint_product",
                false,
                true,
            ),
        ] {
            let (vs, v) = stage(
                0x8b31,
                cr#"#version 420 core
layout(location=0) in vec2 pos;
out vec2 uv;
void main(){ gl_Position=vec4(pos,0.,1.); uv=pos*.5+vec2(.5); }"#,
            );
            let (fs, f) = stage(0x8b30, source);
            let shader = attached(vs, fs);
            let mut ok = v && f && link(shader);
            if ok {
                glUseProgram(shader);
                glDrawArrays(5, 0, 4);
                static mut PAINT: [[u8; 4]; 4096] = [[0; 4]; 4096];
                let paint = &mut *(&raw mut PAINT);
                glReadPixels(0, 0, 64, 64, RGBA, BYTE, paint.as_mut_ptr().cast());
                ok = paint.iter().enumerate().all(|(i, color)| {
                    let a = pixels[0][i % 64 / 32];
                    let b = pixels[1][i / 2048];
                    (0..3).all(|c| {
                        color[c]
                            == if add {
                                a[c].saturating_add(b[c])
                            } else {
                                // U and V at pixel centers in units of 1/128.
                                let weight = if tint {
                                    [2 * (i % 64) + 1, 2 * (i / 64) + 1, 96][c] as u32
                                } else {
                                    128
                                };
                                let product = u32::from(a[c]) * u32::from(b[c]);
                                ((product * weight + 255 * 64) / (255 * 128)) as u8
                            }
                    })
                });
                if add {
                    // Switch the linear sampler between units without
                    // replacing either image. Only its S axis clamps.
                    for (linear, name) in [(1, "binding_linear_b"), (0, "binding_linear_a")] {
                        glActiveTexture(0x84c0 + linear as u32);
                        glTexParameteri(0xde1, 0x2800, 0x2601);
                        glTexParameteri(0xde1, 0x2802, 0x812f);
                        glDrawArrays(5, 0, 4);
                        glReadPixels(0, 0, 64, 64, RGBA, BYTE, paint.as_mut_ptr().cast());
                        let passed = paint.iter().enumerate().all(|(i, color)| {
                            let axes = [i % 64, i / 64];
                            let other = pixels[1 - linear][axes[1 - linear] / 32];
                            // Two texels at the pixel centers (n + 1/2)/64.
                            let t = (2 * axes[linear] as i32 + 1 - 32).clamp(0, 64);
                            let [a, b] = pixels[linear];
                            (0..3).all(|c| {
                                let v =
                                    ((64 - t) * i32::from(a[c]) + t * i32::from(b[c]) + 32) / 64;
                                color[c].abs_diff(other[c].saturating_add(v as u8)) <= 1
                            })
                        });
                        glTexParameteri(0xde1, 0x2800, 0x2600);
                        glTexParameteri(0xde1, 0x2802, 0x2901);
                        check(name, passed && glGetError() == 0);
                    }
                }
            }
            glUseProgram(p);
            glDeleteProgram(shader);
            check(label, ok && glIsProgram(shader) == 0 && glGetError() == 0);
        }
        glDeleteTextures(2, pair.as_ptr());
        check("binding_pair_drop", glGetError() == 0);
        // The second sampler in the array reads unit four. Keep the
        // shader, texture name and tint fixed while changing formats.
        proc!(
            glCompressedTexImage2D,
            (u32, i32, u32, i32, i32, i32, i32, *const u8)
        );
        glActiveTexture(0x84c4);
        for (format, bytes, end, red, label) in [
            (0x8dbb, 8, [255, 0], 219, "binding_rgtc1"),
            (0x8dbe, 16, [127, 129], 182, "binding_signed_rgtc2"),
        ] {
            // Selector two for all sixteen texels yields 6/7 or 5/7.
            let mut data = [0u8; 16];
            data[..2].copy_from_slice(&end);
            data[2..8].copy_from_slice(&[0x92, 0x24, 0x49, 0x92, 0x24, 0x49]);
            data[8] = 127;
            glCompressedTexImage2D(0xde1, 0, format, 4, 4, 0, bytes, data.as_ptr());
            glDrawArrays(5, 0, 4);
            let mut row = [[0u8; 4]; 32];
            glReadPixels(0, 32, 32, 1, RGBA, BYTE, row.as_mut_ptr().cast());
            check(
                label,
                glGetError() == 0 && row.iter().all(|p| p[..3] == [red, 0, 0]),
            );
        }
        let magenta = [255u8, 0, 255, 255];
        glTexImage2D(
            0xde1,
            0,
            0x8058,
            1,
            1,
            0,
            RGBA,
            BYTE,
            magenta.as_ptr().cast(),
        );
        glActiveTexture(0x84c0);
        glDrawArrays(5, 0, 4);
        glUniformBlockBinding(p, shape, 11);
        glUniformBlockBinding(p, one, 9);
        glUniform1iv(a, 2, [3, 5].as_ptr());
        check(
            "binding_override",
            unit(p, b) == 5 && binding(shape) == 11 && binding(one) == 9 && glGetError() == 0,
        );
        glDrawArrays(5, 0, 4);
        glDisableVertexAttribArray(0);
        glUseProgram(0);
        glDeleteProgram(p);
        check("binding_drop", glIsProgram(p) == 0 && glGetError() == 0);
        static mut FRAME: [[u8; 4]; 4096] = [[0; 4]; 4096];
        let pixels = &mut *(&raw mut FRAME);
        glReadPixels(0, 0, 64, 64, RGBA, BYTE, pixels.as_mut_ptr().cast());
        check(
            "binding_colors",
            pixels.iter().enumerate().all(|(i, p)| {
                p[..3]
                    == if i % 64 < 32 {
                        [255, 0, 0]
                    } else {
                        [0, 255, 0]
                    }
            }) && glGetError() == 0,
        );
        glDeleteBuffers(5, buffers.as_ptr());
        glDeleteTextures(2, textures.as_ptr());
        check("binding_retire", glGetError() == 0);

        let (v, ok) = stage(
            0x8b31,
            cr#"#version 330
#extension GL_ARB_shading_language_420pack : require
#ifndef GL_ARB_shading_language_420pack
#error missing
#endif
layout(binding=2) uniform sampler2D ink;
layout(std140) layout(binding=3) uniform Offset {vec4 bias;} origin;
void main(){gl_Position=texture(ink,vec2(.5))+origin.bias;}"#,
        );
        let (f, ok2) = stage(
            0x8b30,
            cr#"#version 330
#extension GL_ARB_shading_language_420pack : require
uniform sampler2D ink;
uniform layout(binding=5) sampler2D maskTex;
layout(std140,binding=3) uniform Offset {vec4 bias;} other;
uniform vec4 value;
uniform ivec2 offset;
uniform mat2x3 matrix;
out vec4 result;
void main(){
    vec3 delta=matrix*vec2(offset);
    result=texture(ink,vec2(.25))*texture(maskTex,vec2(.5))+other.bias+value+vec4(delta,1.);
}"#,
        );
        check("binding_extension", ok && ok2);
        let q = attached(v, f);
        let ok = link(q);
        check("binding_cross_link", ok);
        if ok {
            check(
                "binding_shared",
                unit(q, location(q, c"ink")) == 2
                    && unit(q, location(q, c"maskTex")) == 5
                    && info(q, index(q, c"Offset"), 0x8a3f) == 3,
            );
            proc!(glProgramUniform4f, (u32, i32, f32, f32, f32, f32));
            proc!(glProgramUniform2iv, (u32, i32, i32, *const i32));
            proc!(glProgramUniformMatrix2x3fv, (u32, i32, i32, u8, *const f32));
            let value = location(q, c"value");
            let offset = location(q, c"offset");
            let matrix = location(q, c"matrix");
            glProgramUniform4f(q, value, 1., 2., 3., 4.);
            glProgramUniform2iv(q, offset, 1, [-3, 5].as_ptr());
            glProgramUniformMatrix2x3fv(q, matrix, 1, 1, [1., 4., 2., 5., 3., 6.].as_ptr());
            let mut vec = [0; 4];
            glGetUniformiv(q, value, vec.as_mut_ptr());
            check("binding_direct_float", vec == [1, 2, 3, 4]);
            glGetUniformiv(q, offset, vec.as_mut_ptr());
            check("binding_direct_integer", vec == [-3, 5, 3, 4]);
            let mut mat = [0.; 6];
            glGetUniformfv(q, matrix, mat.as_mut_ptr());
            check(
                "binding_direct_matrix",
                mat == [1., 2., 3., 4., 5., 6.] && glGetError() == 0,
            );
            glProgramUniform1i(q, matrix, 1);
            check("binding_wrong_type", glGetError() == 0x502);
            glUseProgram(q);
            glUniform4f(value, 1.8, -1.8, 2.25, -2.25);
            let mut ints = [0; 4];
            glGetUniformiv(q, value, ints.as_mut_ptr());
            check(
                "binding_conversion",
                ints == [2, -2, 2, -2] && glGetError() == 0,
            );
            glUseProgram(0);
        }
        glDeleteProgram(q);
        for (marker, src) in [
            (
                "binding_bad_type",
                c"#version 420\nlayout(binding=2) uniform float s;void main(){}",
            ),
            (
                "binding_bad_global",
                c"#version 420\nlayout(binding=1) uniform;void main(){}",
            ),
            (
                "binding_bad_member",
                c"#version 420\nuniform U {layout(binding=2) vec4 s;};void main(){}",
            ),
            (
                "binding_bad_sampler",
                c"#version 420\nlayout(binding=4096) uniform sampler2D s;void main(){}",
            ),
            (
                "binding_bad_block",
                c"#version 420\nlayout(binding=4096) uniform U {float s;};void main(){}",
            ),
        ] {
            let (id, ok) = stage(0x8b31, src);
            check(marker, !ok && glGetError() == 0);
            glDeleteShader(id);
        }
        let paired = |v: &core::ffi::CStr, f: &core::ffi::CStr| {
            let (v, a) = stage(0x8b31, v);
            let (f, b) = stage(0x8b30, f);
            let id = attached(v, f);
            let linked = link(id);
            glDeleteProgram(id);
            (a && b, linked)
        };
        check(
            "binding_sampler_conflict",
            paired(
            c"#version 420\nlayout(binding=0) uniform sampler2D t;void main(){gl_Position=texture(t,vec2(0.));}",
            c"#version 420\nlayout(binding=1) uniform sampler2D t;out vec4 c;void main(){c=texture(t,vec2(0.));}",
            ) == (true,false),
        );
        check(
            "binding_block_conflict",
            paired(
                c"#version 420\nlayout(binding=0) uniform B {vec4 t;};void main(){gl_Position=t;}",
                c"#version 420\nlayout(binding=1) uniform B {vec4 t;};out vec4 c;void main(){c=t;}",
            ) == (true, false),
        );
        check(
            "binding_block_omitted",
            paired(
                c"#version 420\nlayout(binding=3) uniform B {vec4 t;};void main(){gl_Position=t;}",
                c"#version 420\nuniform B {vec4 t;};out vec4 c;void main(){c=t;}",
            ) == (true, false),
        );
        check(
            "binding_zero_omitted",
            paired(
                c"#version 420\nlayout(binding=0) uniform B {vec4 t;};void main(){gl_Position=t;}",
                c"#version 420\nuniform B {vec4 t;};out vec4 c;void main(){c=t;}",
            ) == (true, true),
        );
        check("binding_errors", glGetError() == 0);
        check("present", SwapBuffers(dc) != 0);
        Sleep(600);
        check(
            "front",
            GetPixel(dc, 12, 16) == 0xff && GetPixel(dc, 48, 48) == 0xff00,
        );
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
