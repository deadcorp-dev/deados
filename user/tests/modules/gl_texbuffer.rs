//! Buffer textures, subranges, live shader reads and retained storage.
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

        const TB: u32 = 0x8c2a;
        const BINDING: u32 = 0x8c2c;
        const STORE: u32 = 0x8c2d;
        const OFFSET: u32 = 0x919d;
        const SIZE: u32 = 0x919e;
        const WIDTH: u32 = 0x1000;
        const RGBA8: u32 = 0x8058;
        const R: [u8; 4] = [255, 0, 0, 255];
        const G: [u8; 4] = [0, 255, 0, 255];
        proc!(glTexBuffer, (u32, u32, u32));
        proc!(glTexBufferRange, (u32, u32, u32, isize, isize));
        proc!(glTextureBuffer, (u32, u32, u32));
        proc!(glTextureBufferRange, (u32, u32, u32, isize, isize));
        proc!(glBindBuffer, (u32, u32));
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glBufferSubData, (u32, isize, isize, *const u8));
        proc!(glIsBuffer, (u32) -> u8);
        proc!(glDeleteBuffers, (i32, *const u32));
        proc!(glBindTextureUnit, (u32, u32));
        proc!(glCreateTextures, (u32, i32, *mut u32));
        proc!(glGetTextureLevelParameteriv, (u32, i32, u32, *mut i32));
        let value = |key| {
            let mut n = -1;
            glGetIntegerv(key, &mut n);
            n as u32
        };
        let level = |key| {
            let mut n = -1;
            glGetTexLevelParameteriv(TB, 0, key, &mut n);
            n as u32
        };
        let named = |name, key| {
            let mut n = -1;
            glGetTextureLevelParameteriv(name, 0, key, &mut n);
            n as u32
        };
        let align = value(0x919f);
        check(
            "texbuffer_limits",
            value(0x8c2b) >= 65536 && align.is_power_of_two() && align <= 256 && glGetError() == 0,
        );
        let mut buf = 0;
        glGenBuffers(1, &mut buf);
        glBindBuffer(TB, buf);
        let mut pixels = [[0u8; 4]; 68];
        pixels[64..].fill(G);
        glBufferData(TB, 272, pixels.as_ptr().cast(), 0x88e8);
        let mut textures = [0; 2];
        glCreateTextures(TB, 2, textures.as_mut_ptr());
        let [whole, part] = textures;
        glBindTexture(TB, whole);
        check(
            "texbuffer_initial",
            level(0x1003) == 0x8229 && level(WIDTH) == 0 && glGetError() == 0,
        );
        glTexParameteri(TB, 0x2801, 0x2600);
        check("texbuffer_filter", glGetError() == 0x500);
        let mut param = -1;
        glGetTexParameteriv(TB, 0x2801, &mut param);
        check("texbuffer_get_filter", glGetError() == 0x500);
        glBufferData(TB, 0, null(), 0x88e8);
        glTexBuffer(TB, RGBA8, buf);
        check(
            "texbuffer_empty_store",
            level(WIDTH) == 0 && glGetError() == 0,
        );
        glBufferData(TB, 16, pixels.as_ptr().cast(), 0x88e8);
        check(
            "texbuffer_resize",
            level(WIDTH) == 4 && level(SIZE) == 16 && glGetError() == 0,
        );
        glBufferData(TB, 272, pixels.as_ptr().cast(), 0x88e8);
        check(
            "texbuffer_shape",
            level(0x1003) == RGBA8 && level(0x1001) == 1 && level(0x8071) == 1 && glGetError() == 0,
        );
        check(
            "texbuffer_bind",
            value(TB) == buf && value(BINDING) == whole && level(STORE) == buf && glGetError() == 0,
        );
        check(
            "texbuffer_whole",
            level(WIDTH) == 68 && level(OFFSET) == 0 && level(SIZE) == 272 && glGetError() == 0,
        );
        glTextureBufferRange(part, RGBA8, buf, 256, 16);
        check(
            "texbuffer_range",
            named(part, WIDTH) == 4
                && named(part, OFFSET) == 256
                && named(part, SIZE) == 16
                && value(BINDING) == whole
                && glGetError() == 0,
        );
        glBindTextureUnit(0, part);
        glTexBufferRange(TB, RGBA8, buf, 256, 17);
        check("texbuffer_overrun", glGetError() == 0x501);
        glTexBufferRange(TB, RGBA8, buf, 0, 0);
        check("texbuffer_empty", glGetError() == 0x501);
        glTexBufferRange(TB, RGBA8, buf, -256, 4);
        check("texbuffer_negative", glGetError() == 0x501);
        if align > 1 {
            glTextureBufferRange(part, RGBA8, buf, 1, 16);
        }
        check(
            "texbuffer_alignment",
            glGetError() == if align > 1 { 0x501 } else { 0 },
        );
        glTexBuffer(0xde1, RGBA8, buf);
        check("texbuffer_target", glGetError() == 0x500);
        glTexBuffer(TB, RGBA, buf);
        check("texbuffer_format", glGetError() == 0x500);
        glTextureBuffer(whole, RGBA8, u32::MAX);
        check("texbuffer_missing", glGetError() == 0x502);
        check(
            "texbuffer_preserved",
            level(OFFSET) == 256 && level(SIZE) == 16 && level(WIDTH) == 4 && glGetError() == 0,
        );
        glTextureBufferRange(part, RGBA8, 0, -256, -1);
        let error = glGetError();
        // Some drivers validate the range even when no storage is attached.
        if error == 0x501 {
            check(
                "texbuffer_detach_rejected",
                level(STORE) == buf && level(WIDTH) == 4 && glGetError() == 0,
            );
        } else {
            check(
                "texbuffer_detach_range",
                error == 0
                    && level(STORE) == 0
                    && level(WIDTH) == 0
                    && level(OFFSET) == 0
                    && level(SIZE) == 0
                    && glGetError() == 0,
            );
        }
        glTextureBuffer(part, RGBA8, 0);
        check(
            "texbuffer_detach",
            level(STORE) == 0 && level(WIDTH) == 0 && glGetError() == 0,
        );
        glTexBufferRange(TB, RGBA8, buf, 256, 16);
        glTextureBuffer(whole, RGBA8, buf);
        glBufferSubData(TB, 0, 16, [R; 4].as_ptr().cast());
        let mut integer = 0;
        glCreateTextures(TB, 1, &mut integer);
        glTextureBufferRange(integer, 0x8d7c, buf, 256, 16);
        glDeleteBuffers(1, &buf);
        check(
            "texbuffer_deleted",
            glIsBuffer(buf) == 0 && value(TB) == 0 && value(BINDING) == part && glGetError() == 0,
        );
        proc!(glCreateShader,(u32)->u32);
        proc!(glShaderSource, (u32, i32, *const *const u8, *const i32));
        proc!(glCompileShader, (u32));
        proc!(glGetShaderiv, (u32, u32, *mut i32));
        proc!(glCreateProgram,()->u32);
        proc!(glAttachShader, (u32, u32));
        proc!(glLinkProgram, (u32));
        proc!(glUseProgram, (u32));
        proc!(glGetUniformLocation, (u32, *const u8) -> i32);
        proc!(glUniform1i, (i32, i32));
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
        let link = |vert, frag| {
            let (vs, v) = shader(0x8b31, vert);
            let (fs, f) = shader(0x8b30, frag);
            let program = glCreateProgram();
            glAttachShader(program, vs);
            glAttachShader(program, fs);
            glLinkProgram(program);
            let mut linked = 0;
            glGetProgramiv(program, 0x8b82, &mut linked);
            glDeleteShader(vs);
            glDeleteShader(fs);
            (program, v && f && linked == 1)
        };
        let quad = |left: f32, right: f32| {
            let corners = [left, -1., right, -1., left, 1., right, 1.];
            glVertexAttribPointer(0, 2, 0x1406, 0, 0, corners.as_ptr().cast());
            glDrawArrays(5, 0, 4);
        };
        let exact = |colors: [[u8; 4]; 2]| {
            static mut FRAME: [[u8; 4]; 4096] = [[0; 4]; 4096];
            let out = &mut *(&raw mut FRAME);
            glReadPixels(0, 0, 64, 64, RGBA, UBYTE, out.as_mut_ptr().cast());
            out.iter()
                .enumerate()
                .all(|(i, p)| *p == colors[(i % 64) / 32])
        };
        glEnableVertexAttribArray(0);
        glBindTextureUnit(0, integer);
        let (unsigned, ok) = link(
            cr#"#version 330 core
layout(location=0) in vec2 pos;
void main(){gl_Position=vec4(pos,0.,1.);}"#,
            cr#"#version 330 core
uniform usamplerBuffer records;
out vec4 color;
void main(){uvec4 v=texelFetch(records,1);color=vec4(v)/255.;}"#,
        );
        check("texbuffer_unsigned_link", ok && glGetError() == 0);
        glUseProgram(unsigned);
        quad(-1., 1.);
        check("texbuffer_unsigned", exact([G, G]) && glGetError() == 0);
        glDeleteProgram(unsigned);
        // Two ranges of the same store. The signed RGB view supplies
        // integer one in A, and the unsigned words include a NaN payload
        // when interpreted as floating point.
        let mut words = 0;
        glGenBuffers(1, &mut words);
        glBindBuffer(TB, words);
        glBufferData(TB, 272, null(), 0x88e8);
        let signed = [-16777217, i32::MAX, i32::MIN];
        let high = [16777217u32, 0x7f800001, 0xff800000, u32::MAX];
        glBufferSubData(TB, 0, 12, signed.as_ptr().cast());
        glBufferSubData(TB, 256, 16, high.as_ptr().cast());
        let mut rgb = 0;
        glCreateTextures(TB, 1, &mut rgb);
        glTextureBufferRange(rgb, 0x8d83, words, 0, 12);
        glTextureBufferRange(integer, 0x8d70, words, 256, 16);
        glBindTextureUnit(1, rgb);
        let (wide, ok) = link(
            cr#"#version 330 core
layout(location=0) in vec2 pos;
uniform isamplerBuffer triples;
out vec4 paint;
void main(){
    gl_Position=vec4(pos,0.,1.);
    ivec4 t=texelFetch(triples,textureSize(triples)-1);
    bool ok=t==ivec4(-16777217,2147483647,int(2147483648u),1);
    paint=ok ? vec4(1.,0.,0.,1.) : vec4(0.,0.,1.,1.);
}"#,
            cr#"#version 330 core
uniform usamplerBuffer records;
in vec4 paint;
out vec4 color;
void main(){
    uvec4 v=texelFetch(records,0);
    bool ok=(v.x | 1u)==16777217u && v.y==2139095041u;
    ok=ok && v.z==4286578688u && v.w==4294967295u;
    color=ok ? ((v.x & 1u)==1u ? paint : paint.grba) : vec4(1.,1.,0.,1.);
}"#,
        );
        check("texbuffer_words_link", ok && glGetError() == 0);
        glUseProgram(wide);
        let loc = glGetUniformLocation(wide, c"triples".as_ptr().cast());
        glUniform1i(loc, 1);
        check("texbuffer_words_units", loc >= 0 && glGetError() == 0);
        quad(-1., 0.);
        glBufferSubData(TB, 256, 4, (&16777216u32 as *const u32).cast());
        quad(0., 1.);
        check("texbuffer_words", exact([R, G]) && glGetError() == 0);
        glDeleteBuffers(1, &words);
        quad(-1., 1.);
        check(
            "texbuffer_words_retained",
            exact([G, G]) && glGetError() == 0,
        );
        glDeleteProgram(wide);
        glDeleteTextures(1, &rgb);
        glDeleteTextures(1, &integer);
        glBindTextureUnit(0, part);
        let (fs, ok) = link(
            cr#"#version 330 core
layout(location=0) in vec2 pos;
void main(){gl_Position=vec4(pos,0.,1.);}"#,
            cr#"#version 330 core
uniform samplerBuffer records;
out vec4 color;
void main(){color=texelFetch(records,textureSize(records)-1);}"#,
        );
        check("texbuffer_fragment_link", ok && glGetError() == 0);
        glUseProgram(fs);
        quad(-1., 1.);
        check("texbuffer_fragment", exact([G, G]) && glGetError() == 0);
        glDeleteProgram(fs);
        let (vs, ok) = link(
            cr#"#version 330 core
layout(location=0) in vec2 pos;
uniform samplerBuffer records;
out vec4 paint;
void main(){paint=texelFetch(records,gl_VertexID);gl_Position=vec4(pos,0.,1.);}"#,
            cr#"#version 330 core
in vec4 paint;
out vec4 color;
void main(){color=paint;}"#,
        );
        check("texbuffer_vertex_link", ok && glGetError() == 0);
        glUseProgram(vs);
        glBindTexture(TB, whole);
        quad(-1., 0.);
        glBindTextureUnit(0, part);
        quad(0., 1.);
        glUseProgram(0);
        glDeleteProgram(vs);
        glDisableVertexAttribArray(0);
        glDeleteTextures(2, textures.as_ptr());
        check(
            "texbuffer_release",
            value(BINDING) == 0 && glIsTexture(part) == 0 && glGetError() == 0,
        );
        check("texbuffer_colors", exact([R, G]) && glGetError() == 0);
        check("present", SwapBuffers(dc) != 0);
        Sleep(600);
        check(
            "texbuffer_front",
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
