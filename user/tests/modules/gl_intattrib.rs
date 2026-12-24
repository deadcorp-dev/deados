//! Pure integer generic attributes and vertex shader arithmetic.
#![no_std]
#![no_main]
mod gl_intuniform;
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

        const CURRENT: u32 = 0x8626;
        const ARRAY: u32 = 0x8892;
        const R: [u8; 4] = [255, 0, 0, 255];
        const G: [u8; 4] = [0, 255, 0, 255];
        proc!(glGetVertexAttribIiv, (u32, u32, *mut i32));
        proc!(glGetVertexAttribIuiv, (u32, u32, *mut u32));
        let signed = |i| {
            let mut out = [-9; 4];
            glGetVertexAttribIiv(i, CURRENT, out.as_mut_ptr());
            out
        };
        let unsigned = |i| {
            let mut out = [9; 4];
            glGetVertexAttribIuiv(i, CURRENT, out.as_mut_ptr());
            out
        };
        proc!(glVertexAttribI1iv, (u32, *const i32));
        glVertexAttribI1iv(2, [-16777217 as i32].as_ptr());
        check(
            "glVertexAttribI1iv",
            signed(2) == [-16777217, 0, 0, 1] && glGetError() == 0,
        );
        proc!(glVertexAttribI1i, (u32, i32));
        glVertexAttribI1i(2, -16777217);
        check(
            "glVertexAttribI1i",
            signed(2) == [-16777217, 0, 0, 1] && glGetError() == 0,
        );
        proc!(glVertexAttribI2iv, (u32, *const i32));
        glVertexAttribI2iv(2, [-16777217 as i32, -7 as i32].as_ptr());
        check(
            "glVertexAttribI2iv",
            signed(2) == [-16777217, -7, 0, 1] && glGetError() == 0,
        );
        proc!(glVertexAttribI2i, (u32, i32, i32));
        glVertexAttribI2i(2, -16777217, -7);
        check(
            "glVertexAttribI2i",
            signed(2) == [-16777217, -7, 0, 1] && glGetError() == 0,
        );
        proc!(glVertexAttribI3iv, (u32, *const i32));
        glVertexAttribI3iv(2, [-16777217 as i32, -7 as i32, 2147483647 as i32].as_ptr());
        check(
            "glVertexAttribI3iv",
            signed(2) == [-16777217, -7, 2147483647, 1] && glGetError() == 0,
        );
        proc!(glVertexAttribI3i, (u32, i32, i32, i32));
        glVertexAttribI3i(2, -16777217, -7, 2147483647);
        check(
            "glVertexAttribI3i",
            signed(2) == [-16777217, -7, 2147483647, 1] && glGetError() == 0,
        );
        proc!(glVertexAttribI4iv, (u32, *const i32));
        glVertexAttribI4iv(
            2,
            [-16777217 as i32, -7 as i32, 2147483647 as i32, 1 as i32].as_ptr(),
        );
        check(
            "glVertexAttribI4iv",
            signed(2) == [-16777217, -7, 2147483647, 1] && glGetError() == 0,
        );
        proc!(glVertexAttribI4i, (u32, i32, i32, i32, i32));
        glVertexAttribI4i(2, -16777217, -7, 2147483647, 1);
        check(
            "glVertexAttribI4i",
            signed(2) == [-16777217, -7, 2147483647, 1] && glGetError() == 0,
        );
        proc!(glVertexAttribI1uiv, (u32, *const u32));
        glVertexAttribI1uiv(2, [0x80000001 as u32].as_ptr());
        check(
            "glVertexAttribI1uiv",
            unsigned(2) == [0x80000001, 0, 0, 1] && glGetError() == 0,
        );
        proc!(glVertexAttribI1ui, (u32, u32));
        glVertexAttribI1ui(2, 0x80000001);
        check(
            "glVertexAttribI1ui",
            unsigned(2) == [0x80000001, 0, 0, 1] && glGetError() == 0,
        );
        proc!(glVertexAttribI2uiv, (u32, *const u32));
        glVertexAttribI2uiv(2, [0x80000001 as u32, 2 as u32].as_ptr());
        check(
            "glVertexAttribI2uiv",
            unsigned(2) == [0x80000001, 2, 0, 1] && glGetError() == 0,
        );
        proc!(glVertexAttribI2ui, (u32, u32, u32));
        glVertexAttribI2ui(2, 0x80000001, 2);
        check(
            "glVertexAttribI2ui",
            unsigned(2) == [0x80000001, 2, 0, 1] && glGetError() == 0,
        );
        proc!(glVertexAttribI3uiv, (u32, *const u32));
        glVertexAttribI3uiv(2, [0x80000001 as u32, 2 as u32, 0xffffffff as u32].as_ptr());
        check(
            "glVertexAttribI3uiv",
            unsigned(2) == [0x80000001, 2, 0xffffffff, 1] && glGetError() == 0,
        );
        proc!(glVertexAttribI3ui, (u32, u32, u32, u32));
        glVertexAttribI3ui(2, 0x80000001, 2, 0xffffffff);
        check(
            "glVertexAttribI3ui",
            unsigned(2) == [0x80000001, 2, 0xffffffff, 1] && glGetError() == 0,
        );
        proc!(glVertexAttribI4uiv, (u32, *const u32));
        glVertexAttribI4uiv(
            2,
            [0x80000001 as u32, 2 as u32, 0xffffffff as u32, 20 as u32].as_ptr(),
        );
        check(
            "glVertexAttribI4uiv",
            unsigned(2) == [0x80000001, 2, 0xffffffff, 20] && glGetError() == 0,
        );
        proc!(glVertexAttribI4ui, (u32, u32, u32, u32, u32));
        glVertexAttribI4ui(2, 0x80000001, 2, 0xffffffff, 20);
        check(
            "glVertexAttribI4ui",
            unsigned(2) == [0x80000001, 2, 0xffffffff, 20] && glGetError() == 0,
        );
        proc!(glVertexAttribI4bv, (u32, *const i8));
        glVertexAttribI4bv(
            2,
            [i8::MAX as i32 as i8, 0 as i8, 1 as i8, i8::MIN as i32 as i8].as_ptr(),
        );
        check(
            "glVertexAttribI4bv",
            signed(2) == [i8::MAX as i32, 0, 1, i8::MIN as i32] && glGetError() == 0,
        );
        proc!(glVertexAttribI4ubv, (u32, *const u8));
        glVertexAttribI4ubv(
            2,
            [u8::MAX as u32 as u8, 0 as u8, 1 as u8, u8::MIN as u32 as u8].as_ptr(),
        );
        check(
            "glVertexAttribI4ubv",
            unsigned(2) == [u8::MAX as u32, 0, 1, u8::MIN as u32] && glGetError() == 0,
        );
        proc!(glVertexAttribI4sv, (u32, *const i16));
        glVertexAttribI4sv(
            2,
            [
                i16::MAX as i32 as i16,
                0 as i16,
                1 as i16,
                i16::MIN as i32 as i16,
            ]
            .as_ptr(),
        );
        check(
            "glVertexAttribI4sv",
            signed(2) == [i16::MAX as i32, 0, 1, i16::MIN as i32] && glGetError() == 0,
        );
        proc!(glVertexAttribI4usv, (u32, *const u16));
        glVertexAttribI4usv(
            2,
            [
                u16::MAX as u32 as u16,
                0 as u16,
                1 as u16,
                u16::MIN as u32 as u16,
            ]
            .as_ptr(),
        );
        check(
            "glVertexAttribI4usv",
            unsigned(2) == [u16::MAX as u32, 0, 1, u16::MIN as u32] && glGetError() == 0,
        );
        let mut limit = 0;
        glGetIntegerv(0x8869, &mut limit);
        check(
            "intattrib_bad_index",
            unsigned(limit as u32) == [9; 4] && glGetError() == 0x501,
        );
        glVertexAttribI1ui(limit as u32, 5);
        check("intattrib_bad_set", glGetError() == 0x501);
        let mut out = [11; 4];
        glGetVertexAttribIiv(2, 0xffff, out.as_mut_ptr());
        check(
            "intattrib_bad_name",
            glGetError() == 0x500 && out == [11; 4],
        );
        proc!(glBindBuffer, (u32, u32));
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glDeleteBuffers, (i32, *const u32));
        proc!(glGenVertexArrays, (i32, *mut u32));
        proc!(glBindVertexArray, (u32));
        proc!(glDeleteVertexArrays, (i32, *const u32));
        proc!(glVertexAttribIPointer, (u32, i32, u32, i32, *const u8));
        proc!(glVertexAttribDivisor, (u32, u32));
        proc!(glDrawArraysInstanced, (u32, i32, i32, i32));
        proc!(
            glGetActiveAttrib,
            (u32, u32, i32, *mut i32, *mut i32, *mut u32, *mut u8)
        );
        proc!(glGetAttribLocation,(u32,*const u8)->i32);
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
        let exact = |colors: [[u8; 4]; 2]| {
            static mut FRAME: [[u8; 4]; 4096] = [[0; 4]; 4096];
            let out = &mut *(&raw mut FRAME);
            glReadPixels(0, 0, 64, 64, RGBA, UBYTE, out.as_mut_ptr().cast());
            out.iter()
                .enumerate()
                .all(|(i, p)| *p == colors[(i % 64) / 32])
        };

        let (p, ok) = link(
            cr#"#version 330 core
layout(location=0) in vec2 pos;
layout(location=1) in ivec3 delta;
layout(location=2) in uvec4 packedValue;
layout(location=3) in uint channel;
layout(location=4) in ivec4 sn;
layout(location=5) in uvec2 un;
out vec4 paint;
void main(){
    gl_Position=vec4(pos+vec2(float(gl_InstanceID),0.),0.,1.);
    uint low=(packedValue.x & 255u) + (packedValue.y >> 24u);
    int exact=delta.x+16777216;
    bool ok=exact == -1 && delta.y==-7 && delta.z==2147483647;
    ok=ok && packedValue.z==4294967295u && packedValue.w==1u && low==3u;
    ok=ok && sn==ivec4(-128,127,0,1) && un.y==65535u;
    uint sum=channel+un.x;
    paint=ok ? vec4(float(sum==0u),float(sum==1u),0.,1.) : vec4(0.,0.,1.,1.);
}"#,
            cr#"#version 330 core
in vec4 paint;
out vec4 color;
void main(){color=paint;}"#,
        );
        check("intattrib_link", ok && glGetError() == 0);
        if !ok {
            ExitProcess(252)
        }
        let mut count = 0;
        glGetProgramiv(p, 0x8b89, &mut count);
        let mut seen = 0;
        for i in 0..count {
            let mut size = 0;
            let mut ty = 0;
            let mut name = [0; 48];
            glGetActiveAttrib(
                p,
                i as u32,
                48,
                null_mut(),
                &mut size,
                &mut ty,
                name.as_mut_ptr(),
            );
            let id = glGetAttribLocation(p, name.as_ptr());
            if let Some(&expected) =
                [0x8b50, 0x8b54, 0x8dc8, 0x1405, 0x8b55, 0x8dc6].get(id as usize)
            {
                if size == 1 && expected == ty {
                    seen |= 1 << id;
                }
            }
        }
        check("intattrib_reflection", seen == 63 && glGetError() == 0);
        glUseProgram(p);
        glVertexAttribI3i(1, -16777217, -7, 2147483647);
        glVertexAttribI3ui(2, 0x80000001, 0x02000000, 0xffffffff);
        glVertexAttribI1ui(3, 0);
        glVertexAttribI2i(4, -128, 127);
        glVertexAttribI2ui(5, 0, 65535);
        let mut vao = 0;
        glGenVertexArrays(1, &mut vao);
        glBindVertexArray(vao);
        check(
            "intattrib_context",
            signed(1) == [-16777217, -7, 2147483647, 1]
                && unsigned(2) == [0x80000001, 0x02000000, 0xffffffff, 1]
                && glGetError() == 0,
        );
        let mut buf = 0;
        glGenBuffers(1, &mut buf);
        glBindBuffer(ARRAY, buf);
        let mut data = [0u32; 24];
        for (i, v) in [-1f32, -1., 0., -1., -1., 1., 0., 1.]
            .into_iter()
            .enumerate()
        {
            data[i] = v.to_bits();
        }
        for j in [8, 16] {
            data[j..j + 8].copy_from_slice(&[
                (-16777217i32) as u32,
                (-7i32) as u32,
                2147483647,
                0x80000001,
                0x02000000,
                0xffffffff,
                0x7f80,
                0xffff0000 + u32::from(j == 16),
            ]);
        }
        glBufferData(ARRAY, 96, data.as_ptr().cast(), 0x88e4);
        glVertexAttribPointer(0, 2, 0x1406, 0, 0, null());
        glEnableVertexAttribArray(0);
        glDrawArraysInstanced(5, 0, 4, 2);
        check("intattrib_current", exact([R, R]) && glGetError() == 0);
        glVertexAttribI1ui(3, 1);
        glDrawArraysInstanced(5, 0, 4, 2);
        check("intattrib_changed", exact([G, G]) && glGetError() == 0);
        gl_intuniform::verify(&mut check, link, exact, p);
        // Both vertices at the top are outside the clip volume. Each
        // triangle must keep the original last vertex's integer words.
        let (flat, ok) = link(
            cr#"#version 330 core
layout(location=0) in vec2 pos;
flat out ivec2 tag;
flat out uvec4 data;
void main(){
    gl_Position=vec4(pos.x+float(gl_InstanceID),pos.y*2.+1.,0.,1.);
    tag=ivec2(-16777217,gl_VertexID);
    data=uvec4(2139095041u,4294967295u,2147483648u,16777217u+uint(gl_InstanceID));
}"#,
            cr#"#version 330 core
flat in ivec2 tag;
flat in uvec4 data;
out vec4 color;
void main(){
    bool ok=tag.x==-16777217 && tag.y>=2 && tag.y<=3;
    ok=ok && data.x==2139095041u && data.y==4294967295u && data.z==2147483648u;
    color=ok ? vec4(float(data.w==16777217u),float(data.w==16777218u),0.,1.) : vec4(0.,0.,1.,1.);
}"#,
        );
        check("flat_integer_link", ok && glGetError() == 0);
        if !ok {
            ExitProcess(251)
        }
        glUseProgram(flat);
        glDrawArraysInstanced(5, 0, 4, 2);
        check("flat_integer_clip", exact([R, G]) && glGetError() == 0);
        glUseProgram(p);
        glDeleteProgram(flat);
        glVertexAttribI1ui(3, 0);
        for (slot, n, ty, offset) in [
            (1, 3, 0x1404, 32),
            (2, 3, 0x1405, 44),
            (4, 2, 0x1400, 56),
            (5, 2, 0x1403, 60),
        ] {
            glVertexAttribIPointer(slot, n, ty, 32, offset as *const u8);
            glVertexAttribDivisor(slot, 1);
            glEnableVertexAttribArray(slot);
        }
        glBindBuffer(ARRAY, 0);
        let mut flags = [-1; 4];
        glGetVertexAttribIiv(1, 0x88fd, flags.as_mut_ptr());
        let mut kind = [0; 4];
        glGetVertexAttribIuiv(2, 0x8625, kind.as_mut_ptr());
        check(
            "intattrib_state",
            flags == [1, -1, -1, -1] && kind == [0x1405, 0, 0, 0] && glGetError() == 0,
        );
        glVertexAttribIPointer(1, 2, 0x1406, 0, null());
        check("intattrib_bad_type", glGetError() == 0x500);
        glDrawArraysInstanced(5, 0, 4, 2);
        glUseProgram(0);
        glDeleteProgram(p);
        glBindVertexArray(0);
        glDeleteVertexArrays(1, &vao);
        glDeleteBuffers(1, &buf);
        check("intattrib_colors", exact([R, G]) && glGetError() == 0);
        check("present", SwapBuffers(dc) != 0);
        Sleep(600);
        check(
            "intattrib_front",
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
