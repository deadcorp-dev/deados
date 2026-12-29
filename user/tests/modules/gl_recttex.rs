//! Rectangle texture binding, parameter limits and unnormalized sampler coordinates.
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

        let stream = option_env!("DEADOS_GL_RECT_STREAM") == Some("1");
        const RECT: u32 = 0x84f5;
        const PLANE: u32 = 0xde1;
        const RGBA8: u32 = 0x8058;
        const R: [u8; 4] = [255, 0, 0, 255];
        const G: [u8; 4] = [0, 255, 0, 255];
        const B: [u8; 4] = [0, 0, 255, 255];
        const Y: [u8; 4] = [255, 255, 0, 255];
        let value = |key| {
            let mut n = -1;
            glGetIntegerv(key, &mut n);
            n as u32
        };
        let parameter = |key| {
            let mut n = -1;
            glGetTexParameteriv(RECT, key, &mut n);
            n
        };
        let mut ids = [0; 2];
        glGenTextures(2, ids.as_mut_ptr());
        let [rect, plane] = ids;
        glBindTexture(PLANE, plane);
        glBindTexture(RECT, rect);
        check(
            "recttex_bind",
            value(0x84f6) == rect
                && value(0x8069) == plane
                && value(0x84f8) >= 1024
                && glGetError() == 0,
        );
        check(
            "recttex_defaults",
            parameter(0x2801) == 0x2601
                && parameter(0x2800) == 0x2601
                && parameter(0x2802) == 0x812f
                && parameter(0x2803) == 0x812f
                && glGetError() == 0,
        );
        glTexParameteri(RECT, 0x2802, 0x2901);
        check(
            "recttex_repeat",
            glGetError() == 0x500 && parameter(0x2802) == 0x812f,
        );
        glTexParameteri(RECT, 0x2801, 0x2703);
        check(
            "recttex_mip",
            glGetError() == 0x500 && parameter(0x2801) == 0x2601,
        );
        glBindTexture(PLANE, rect);
        check(
            "recttex_target",
            glGetError() == 0x502 && value(0x8069) == plane,
        );
        let pixels = [R, R, G, G, B, B, Y, Y];
        let upload = |level| {
            glTexImage2D(
                RECT,
                level,
                RGBA8 as i32,
                4,
                2,
                0,
                RGBA,
                UBYTE,
                pixels.as_ptr().cast(),
            )
        };
        upload(1);
        let error = glGetError();
        check(
            if error == 0 {
                "recttex_level_accepted"
            } else {
                "recttex_level"
            },
            error == 0 || error == 0x501,
        );
        glTexParameteri(RECT, 0x2801, 0x2600);
        glTexParameteri(RECT, 0x2800, 0x2600);
        if !stream {
            upload(0);
            let mut read = [[0u8; 4]; 8];
            glGetTexImage(RECT, 0, RGBA, UBYTE, read.as_mut_ptr().cast());
            check("recttex_image", read == pixels && glGetError() == 0);
        }
        let exact = |split: bool| {
            static mut FRAME: [[u8; 4]; 4096] = [[0; 4]; 4096];
            let out = &mut *(&raw mut FRAME);
            glReadPixels(0, 0, 64, 64, RGBA, UBYTE, out.as_mut_ptr().cast());
            out.iter().enumerate().all(|(i, p)| {
                let row = if split && i >= 2048 { 4 } else { 0 };
                *p == pixels[row + i % 64 / 16]
            })
        };
        proc!(glBindAttribLocation, (u32, u32, *const u8));
        proc!(glCreateShader,(u32)->u32);
        proc!(glShaderSource, (u32, i32, *const *const u8, *const i32));
        proc!(glCompileShader, (u32));
        proc!(glGetShaderiv, (u32, u32, *mut i32));
        proc!(glCreateProgram,()->u32);
        proc!(glAttachShader, (u32, u32));
        proc!(glLinkProgram, (u32));
        proc!(glUseProgram, (u32));
        proc!(glGetProgramiv, (u32, u32, *mut i32));
        proc!(glVertexAttribPointer, (u32, i32, u32, u8, i32, *const u8));
        proc!(glEnableVertexAttribArray, (u32));
        proc!(glDisableVertexAttribArray, (u32));
        proc!(glDeleteShader, (u32));
        proc!(glDeleteProgram, (u32));
        let shader = |kind, src: &core::ffi::CStr| {
            let id = glCreateShader(kind);
            glShaderSource(id, 1, &src.as_ptr().cast(), null());
            glCompileShader(id);
            let mut ok = 0;
            glGetShaderiv(id, 0x8b81, &mut ok);
            (id, ok != 0)
        };
        let mut buffer = 0;
        let mut compute = 0;
        if stream {
            proc!(glGenBuffers, (i32, *mut u32));
            proc!(glBindBuffer, (u32, u32));
            proc!(glBindBufferBase, (u32, u32, u32));
            proc!(glBufferData, (u32, isize, *const u8, u32));
            proc!(glDispatchCompute, (u32, u32, u32));
            proc!(glMemoryBarrier, (u32));
            proc!(glTexStorage2D, (u32, i32, u32, i32, i32));
            let mut probe = 0;
            glGenTextures(1, &mut probe);
            glBindTexture(RECT, probe);
            glTexStorage2D(RECT, 2, RGBA8, 4, 2);
            let error = glGetError();
            check(
                if error == 0 {
                    "rectstream_two_levels"
                } else {
                    "rectstream_levels"
                },
                error == 0x502 || error == 0 && parameter(0x82df) == 2,
            );
            glDeleteTextures(1, &probe);
            glBindTexture(RECT, rect);
            glTexStorage2D(RECT, 1, RGBA8, 4, 2);
            check(
                "rectstream_storage",
                parameter(0x912f) == 1 && glGetError() == 0,
            );
            let (cs, compiled) = shader(
                0x91b9,
                cr#"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main(){
    uint i=gl_GlobalInvocationID.x;
    words[i]=words[i]+3u;
}"#,
            );
            compute = glCreateProgram();
            glAttachShader(compute, cs);
            glLinkProgram(compute);
            glDeleteShader(cs);
            let mut linked = 0;
            glGetProgramiv(compute, 0x8b82, &mut linked);
            glUseProgram(compute);
            let mut src = [0u32; 512];
            for (i, p) in pixels.iter().enumerate() {
                src[257 + i] = u32::from_le_bytes(*p).wrapping_sub(3);
                src[13 + i] = src[257 + i];
            }
            // The first row update leaves just column 2 correct.
            src[13] = u32::from_le_bytes(B).wrapping_sub(3);
            src[14] = src[13];
            src[16] = u32::from_le_bytes(Y).wrapping_sub(3);
            // After the second dispatch BGRA unpack must yield R.
            src[30] = u32::from_le_bytes([R[2], R[1], R[0], R[3]]).wrapping_sub(6);
            src[31] = src[30];
            glGenBuffers(1, &mut buffer);
            glBindBuffer(0x90d2, buffer);
            glBufferData(0x90d2, 2048, src.as_ptr().cast(), 0x88e8);
            glBindBufferBase(0x90d2, 1, buffer);
            glDispatchCompute(8, 1, 1);
            glMemoryBarrier(0x2080);
            glUseProgram(0);
            glBindBuffer(0x88ec, buffer);
            glTexSubImage2D(RECT, 0, 0, 0, 4, 2, RGBA, UBYTE, (257 * 4) as *const u8);
            check(
                "rectstream_image",
                compiled && linked == 1 && buffer != 0 && glGetError() == 0,
            );
        }
        let (vs, v) = shader(
            0x8b31,
            if stream {
                cr#"#version 140
in vec2 pos;
uniform sampler2DRect sheet;
out vec2 uv;
void main(){
    uv=(pos*.5+vec2(.5))*vec2(textureSize(sheet));
    gl_Position=vec4(pos,0.,1.);
}"#
            } else {
                cr#"#version 140
in vec2 pos;
uniform sampler2DRect sheet;
out vec2 uv;
void main(){
    uv=(pos*.5+vec2(.5))*vec2(textureSize(sheet));
    gl_Position=vec4(pos,0.,texelFetch(sheet,ivec2(0,0)).a);
}"#
            },
        );
        let (fs, f) = shader(
            0x8b30,
            cr#"#version 140
uniform sampler2DRect sheet;
in vec2 uv;
out vec4 color;
void main(){color=texture(sheet,uv);}"#,
        );
        let program = glCreateProgram();
        glAttachShader(program, vs);
        glAttachShader(program, fs);
        glBindAttribLocation(program, 0, b"pos\0".as_ptr());
        glLinkProgram(program);
        let mut linked = 0;
        glGetProgramiv(program, 0x8b82, &mut linked);
        check("recttex_shader", v && f && linked == 1 && glGetError() == 0);
        glDeleteShader(vs);
        glDeleteShader(fs);
        glUseProgram(program);
        let corners = [-1f32, -1., 1., -1., -1., 1., 1., 1.];
        glVertexAttribPointer(0, 2, 0x1406, 0, 0, corners.as_ptr().cast());
        glEnableVertexAttribArray(0);
        if stream {
            glEnable(0xc11);
            glScissor(0, 0, 64, 32);
        }
        glDrawArrays(5, 0, 4);
        if stream {
            // Keep the bottom half from the first draw. Consume the new row
            // after deleting the source, without an intervening pixel read.
            glScissor(0, 32, 64, 32);
            glTexSubImage2D(RECT, 0, 0, 1, 4, 1, RGBA, UBYTE, (13 * 4) as *const u8);
            proc!(glDeleteBuffers, (i32, *const u32));
            proc!(glDispatchCompute, (u32, u32, u32));
            proc!(glMemoryBarrier, (u32));
            proc!(glBufferData, (u32, isize, *const u8, u32));
            glUseProgram(compute);
            glDispatchCompute(8, 1, 1);
            glMemoryBarrier(0x2280);
            glTexSubImage2D(RECT, 0, 0, 1, 2, 1, 0x80e1, UBYTE, (30 * 4) as *const u8);
            check("rectstream_generation", glGetError() == 0);
            // Replace the store and patch just the rightmost column.
            let mut other = [0u32; 512];
            other[23] = u32::from_le_bytes(G).wrapping_sub(3);
            glBufferData(0x90d2, 2048, other.as_ptr().cast(), 0x88e8);
            glDispatchCompute(8, 1, 1);
            glMemoryBarrier(0x2080);
            glTexSubImage2D(RECT, 0, 3, 1, 1, 1, RGBA, UBYTE, (23 * 4) as *const u8);
            glUseProgram(program);
            glDeleteProgram(compute);
            glDeleteBuffers(1, &buffer);
            check("rectstream_patch", glGetError() == 0);
        } else {
            check("recttex_rows", exact(true) && glGetError() == 0);
            glTexSubImage2D(RECT, 0, 0, 1, 4, 1, RGBA, UBYTE, pixels.as_ptr().cast());
        }
        glDrawArrays(5, 0, 4);
        if stream {
            glDisable(0xc11);
        }
        glDisableVertexAttribArray(0);
        glUseProgram(0);
        glDeleteProgram(program);
        if stream {
            let mut read = [[0u8; 4]; 8];
            glGetTexImage(RECT, 0, RGBA, UBYTE, read.as_mut_ptr().cast());
            check(
                "rectstream_replay",
                read == [R, R, G, G, R, R, G, G] && glGetError() == 0,
            );
        }
        glDeleteTextures(2, ids.as_ptr());
        check(
            "recttex_colors",
            exact(false) && value(0x84f6) == 0 && value(0x8069) == 0 && glGetError() == 0,
        );
        check("present", SwapBuffers(dc) != 0);
        Sleep(600);
        check(
            "recttex_front",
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
