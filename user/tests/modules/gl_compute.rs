//! OpenGL compute grids, indirect dispatch and shader storage as vertex colors.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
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
        proc!(glDispatchCompute, (u32, u32, u32));
        proc!(glDispatchComputeIndirect, (isize));
        proc!(glGetIntegeri_v, (u32, u32, *mut i32));
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glBindBuffer, (u32, u32));
        proc!(glBindBufferBase, (u32, u32, u32));
        proc!(glBindBufferRange, (u32, u32, u32, isize, isize));
        proc!(glDeleteBuffers, (i32, *const u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glGetBufferSubData, (u32, isize, isize, *mut u8));
        proc!(glMemoryBarrier, (u32));
        proc!(glCreateShader,(u32)->u32);
        proc!(glShaderSource, (u32, i32, *const *const u8, *const i32));
        proc!(glCompileShader, (u32));
        proc!(glGetShaderiv, (u32, u32, *mut i32));
        proc!(glDeleteShader, (u32));
        proc!(glCreateProgram,()->u32);
        proc!(glAttachShader, (u32, u32));
        proc!(glLinkProgram, (u32));
        proc!(glGetProgramiv, (u32, u32, *mut i32));
        proc!(glUseProgram, (u32));
        proc!(glDeleteProgram, (u32));
        proc!(glGetUniformLocation,(u32,*const u8)->i32);
        proc!(glUniform1ui, (i32, u32));
        proc!(glGetUniformuiv, (u32, i32, *mut u32));
        proc!(glUniform1f, (i32, f32));
        const CS: u32 = 0x91b9;
        const STORAGE: u32 = 0x90d2;
        const INDIRECT: u32 = 0x90ee;
        const ARRAY: u32 = 0x8892;
        let indexed = |p, i| {
            let mut n = -1;
            glGetIntegeri_v(p, i, &mut n);
            n
        };
        check(
            "grid_limits",
            integer(0x90eb) >= 1024
                && (0..3).all(|i| {
                    indexed(0x91be, i) >= 65535
                        && indexed(0x91bf, i) >= [1024, 1024, 64][i as usize]
                })
                && glGetError() == 0,
        );
        indexed(0x91bf, 3);
        check("grid_axis", glGetError() == 0x501);
        glDispatchCompute(1, 1, 1);
        check("no_program", glGetError() == 0x502);
        let compile = |kind, src: &[u8]| {
            let s = glCreateShader(kind);
            glShaderSource(s, 1, &src.as_ptr(), &(src.len() as i32));
            glCompileShader(s);
            s
        };
        let status = |s, p| {
            let mut v = -1;
            glGetShaderiv(s, p, &mut v);
            v
        };
        let linked = |p| {
            let mut v = -1;
            glGetProgramiv(p, 0x8b82, &mut v);
            v == 1
        };
        let program = |s| {
            let p = glCreateProgram();
            glAttachShader(p, s);
            glLinkProgram(p);
            p
        };
        let s=compile(CS,br"#version 430
layout(local_size_x=8,local_size_y=4,local_size_z=2) in;
layout(std430,binding=1) readonly buffer Source { uint a[]; };
layout(std430,binding=2) readonly buffer Mask { uint b[]; };
layout(std430,binding=3) writeonly buffer Result { uint colors[]; } dst;
uniform uint alpha;
uniform uint count;
void main(){
    uint i=gl_LocalInvocationIndex + gl_WorkGroupSize.x*gl_WorkGroupSize.y*gl_WorkGroupSize.z*
        (gl_WorkGroupID.x + gl_NumWorkGroups.x*(gl_WorkGroupID.y + gl_NumWorkGroups.y*gl_WorkGroupID.z));
    if(i>=count) return;
    dst.colors[i]=(a[i] | b[i]) | alpha;
}");
        check(
            "compute_shader",
            s != 0 && status(s, 0x8b4f) == CS as i32 && status(s, 0x8b81) == 1 && glGetError() == 0,
        );
        let p = program(s);
        check("compute_link", linked(p) && glGetError() == 0);
        if !linked(p) {
            ExitProcess(252)
        }
        let mut size = [-1; 4];
        glGetProgramiv(p, 0x8267, size.as_mut_ptr());
        check("local_size", size == [8, 4, 2, -1] && glGetError() == 0);
        let v = compile(0x8b31, b"#version 430\nvoid main(){gl_Position=vec4(0.0);}");
        let mixed = glCreateProgram();
        glAttachShader(mixed, v);
        glAttachShader(mixed, s);
        glLinkProgram(mixed);
        check(
            "mixed_stages",
            status(v, 0x8b81) == 1 && !linked(mixed) && glGetError() == 0,
        );
        glDeleteProgram(mixed);
        glDeleteShader(v);
        glDeleteShader(s);
        glUseProgram(p);
        let alpha = glGetUniformLocation(p, c"alpha".as_ptr().cast());
        let count = glGetUniformLocation(p, c"count".as_ptr().cast());
        const N: usize = 491;
        glUniform1ui(alpha, 0xff000000);
        glUniform1ui(count, N as u32);
        let mut u = 0;
        glGetUniformuiv(p, count, &mut u);
        check(
            "uniform_uint",
            alpha >= 0 && count >= 0 && alpha != count && u == N as u32 && glGetError() == 0,
        );
        // Preserve the driver's high-bit query separately from the value
        // consumed by the shader and checked in all output words.
        u = 0xcccccccc;
        glGetUniformuiv(p, alpha, &mut u);
        check(
            if u == 0 {
                "uniform_high_zero"
            } else {
                "uniform_high_bits"
            },
            matches!(u, 0 | 0xff000000) && glGetError() == 0,
        );
        glUniform1f(count, 3.);
        check("uniform_type", glGetError() == 0x502);
        glDispatchCompute(indexed(0x91be, 0) as u32 + 1, 1, 1);
        check("grid_overflow", glGetError() == 0x501);
        glDispatchComputeIndirect(0);
        check("no_indirect", glGetError() == 0x502);
        let mut ids = [0; 5];
        glGenBuffers(5, ids.as_mut_ptr());
        let [a, b, dst, ind, floats] = ids;
        let data = |target, id, words: &[u32]| {
            glBindBuffer(target, id);
            glBufferData(
                target,
                core::mem::size_of_val(words) as isize,
                words.as_ptr().cast(),
                0x88e8,
            );
        };
        let left = |i: usize| match i {
            0..4 => 255,
            4..8 => 0,
            _ => i as u32 * 37,
        };
        let right = |i: usize| match i {
            0..4 => 0,
            4..8 => 0xff00,
            _ => (i as u32) << 16,
        };
        // The probe owns these buffers for the lifetime of its single thread.
        static mut WORDS: [u32; 64 + 512] = [0; 64 + 512];
        let read = &mut *(&raw mut WORDS);
        for i in 0..N {
            read[i] = left(i);
        }
        data(STORAGE, a, &read[..N]);
        glBindBufferBase(STORAGE, 1, a);
        for i in 0..N {
            read[i] = right(i);
        }
        data(STORAGE, b, &read[..N]);
        glBindBufferBase(STORAGE, 2, b);
        read.fill(0x12345678);
        data(STORAGE, dst, read);
        glBindBufferRange(STORAGE, 3, dst, 256, 512 * 4);
        data(INDIRECT, ind, &[99, 2, 2, 2]);
        check(
            "dispatch_buffer",
            integer(0x90ef) == ind as i32 && glGetError() == 0,
        );
        for (off, err, name) in [
            (-4, 0x501, "negative"),
            (2, 0x501, "unaligned"),
            (8, 0x502, "overrun"),
        ] {
            glDispatchComputeIndirect(off);
            check(name, glGetError() == err);
        }
        let read_colors = |words: &mut [u32]| {
            glMemoryBarrier(0x2201);
            glGetBufferSubData(
                STORAGE,
                0,
                core::mem::size_of_val(words) as isize,
                words.as_mut_ptr().cast(),
            );
        };
        glDispatchCompute(1, 0, 1);
        read_colors(read);
        check(
            "empty_grid",
            read.iter().all(|&x| x == 0x12345678) && glGetError() == 0,
        );
        let matches = |words: &[u32], n| {
            words.iter().enumerate().all(|(j, &word)| {
                let i = j.wrapping_sub(64);
                word == if i < n {
                    left(i) | right(i) | 0xff000000
                } else {
                    0x12345678
                }
            })
        };
        glDispatchCompute(2, 2, 1);
        read_colors(read);
        check("direct_words", matches(read, 256) && glGetError() == 0);
        glDispatchComputeIndirect(4);
        read_colors(read);
        check("indirect_words", matches(read, N) && glGetError() == 0);
        glDeleteProgram(p);
        // Generate the next dispatch arguments through a shader store.
        let args = compile(
            CS,
            br"#version 430
layout(local_size_x=3) in;
layout(std430,binding=4) buffer Args { uint words[]; };
void main() {
    uint i=gl_LocalInvocationID.x;
    words[1u+i]=3u - ((i ^ 1u) & 1u);
}",
        );
        let generator = program(args);
        check("generator_link", linked(generator) && glGetError() == 0);
        glDeleteShader(args);
        glUseProgram(generator);
        glBindBufferBase(STORAGE, 4, ind);
        glDispatchCompute(1, 1, 1);
        glMemoryBarrier(0x240);
        let mut generated = [0; 4];
        glGetBufferSubData(INDIRECT, 0, 16, generated.as_mut_ptr().cast());
        check(
            "generated_grid",
            generated == [99u32, 2, 3, 2] && glGetError() == 0,
        );
        glDeleteProgram(generator);
        let f = compile(
            CS,
            br"#version 430
layout(local_size_x=2,local_size_y=2,local_size_z=2) in;
layout(std430,binding=0) buffer Values { float value[]; };
uniform float scale;
void main(){
    uint i=gl_GlobalInvocationID.x+4u*(gl_GlobalInvocationID.y+6u*gl_GlobalInvocationID.z);
    value[i]=value[i]*scale+1.25;
}",
        );
        let fp = program(f);
        check(
            "float_link",
            status(f, 0x8b81) == 1 && linked(fp) && glGetError() == 0,
        );
        glDeleteShader(f);
        glUseProgram(fp);
        glUniform1f(glGetUniformLocation(fp, c"scale".as_ptr().cast()), 0.5);
        let mut values: [u32; 96] = core::array::from_fn(|i| (i as f32 - 50.).to_bits());
        data(STORAGE, floats, &values);
        glBindBufferBase(STORAGE, 0, floats);
        glDispatchComputeIndirect(4);
        glMemoryBarrier(0x200);
        glGetBufferSubData(STORAGE, 0, 384, values.as_mut_ptr().cast());
        check(
            "float_grid",
            values
                .iter()
                .enumerate()
                .all(|(i, &x)| f32::from_bits(x) == (i as f32 - 50.) * 0.5 + 1.25)
                && glGetError() == 0,
        );
        glDeleteProgram(fp);
        glUseProgram(0);
        let vertices = [
            -1f32, -1., 0., -1., 0., 1., -1., 1., 0., -1., 1., -1., 1., 1., 0., 1.,
        ];
        glVertexPointer(2, 0x1406, 0, vertices.as_ptr().cast());
        glBindBuffer(ARRAY, dst);
        glColorPointer(4, UBYTE, 4, 256 as *const u8);
        glEnableClientState(0x8074);
        glEnableClientState(0x8076);
        glDrawArrays(7, 0, 8);
        glDisableClientState(0x8076);
        glDisableClientState(0x8074);
        static mut PIXELS: [u8; 64 * 64 * 4] = [0; 64 * 64 * 4];
        let frame = &mut *(&raw mut PIXELS);
        glReadPixels(0, 0, 64, 64, RGBA, UBYTE, frame.as_mut_ptr());
        check(
            "compute_colors",
            frame.chunks_exact(4).enumerate().all(|(i, p)| {
                p[..3]
                    == if i % 64 < 32 {
                        [255, 0, 0]
                    } else {
                        [0, 255, 0]
                    }
            }) && glGetError() == 0,
        );
        glDeleteBuffers(5, ids.as_ptr());
        check(
            "compute_delete",
            integer(0x90ef) == 0
                && integer(0x90d3) == 0
                && integer(0x8894) == 0
                && glGetError() == 0,
        );
        check("present", SwapBuffers(dc) != 0);
        Sleep(500);
        check(
            "front",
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
