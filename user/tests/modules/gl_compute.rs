//! OpenGL compute grids, indirect dispatch and shader storage as vertex colors.
#![no_std]
#![no_main]
#[path = "gl_pressure.rs"]
mod pressure;
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
const RGBA: u32 = 0x1908;
const UBYTE: u32 = 0x1401;

// Failures can depend on interleaving with another process. Keep the
// Windows comparison keys stable and report exact operands on failure.
fn mismatch(values: [u32; 4]) {
    report(b"GL mismatch ", values);
}

fn report(label: &[u8; 12], values: [u32; 4]) {
    let mut line = [0u8; 49];
    line[..12].copy_from_slice(label);
    for (field, value) in values.into_iter().enumerate() {
        let start = 12 + field * 9;
        for i in 0..8 {
            line[start + i] = b"0123456789abcdef"[((value >> (28 - i * 4)) & 15) as usize];
        }
        line[start + 8] = b' ';
    }
    unsafe { OutputDebugStringA(line.as_ptr()) };
}

fn timestamp() -> i64 {
    let mut ticks = 0;
    if unsafe { QueryPerformanceCounter(&mut ticks) } == 0 {
        return -1;
    }
    ticks
}

fn latency(label: &[u8; 12], samples: &mut [u32]) {
    samples.sort_unstable();
    let n = samples.len();
    report(
        label,
        [
            n as u32,
            samples[(n - 1) / 2],
            samples[(95 * n - 1) / 100],
            samples[n - 1],
        ],
    );
}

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
    let concurrent = option_env!("DEADOS_GL_CONCURRENT") == Some("1");
    let frames = option_env!("DEADOS_GL_FRAMES")
        .unwrap_or("6")
        .parse::<usize>()
        .unwrap();
    let worker = if concurrent {
        pressure::Peer::child()
    } else {
        None
    };
    let style = if worker.is_some() {
        0x86000000
    } else {
        0x96000000
    };
    let mut failures = 0;
    let mut check = |label: &str, ok: bool| {
        if worker.is_some() {
            if !ok {
                unsafe { ExitProcess(245) }
            }
            return;
        }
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
            style,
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
        // The combined transfer box of these repaints spans the GL
        // client despite neither window touching its front.
        let neighbor = |x| {
            CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                style,
                x,
                200,
                32,
                32,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            )
        };
        let neighbors = [neighbor(100), neighbor(300)];
        check("neighbor_window", neighbors.iter().all(|w| !w.is_null()));
        let mut repainted = true;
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
        proc!(glGenQueries, (i32, *mut u32));
        proc!(glBeginQuery, (u32, u32));
        proc!(glEndQuery, (u32));
        proc!(glDeleteQueries, (i32, *const u32));
        proc!(glBeginConditionalRender, (u32, u32));
        proc!(glEndConditionalRender, ());
        proc!(glDispatchCompute, (u32, u32, u32));
        proc!(glDispatchComputeIndirect, (isize));
        proc!(glGetIntegeri_v, (u32, u32, *mut i32));
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glBindBuffer, (u32, u32));
        proc!(glBindBufferBase, (u32, u32, u32));
        proc!(glBindBufferRange, (u32, u32, u32, isize, isize));
        proc!(glDeleteBuffers, (i32, *const u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glCopyBufferSubData, (u32, u32, isize, isize, isize));
        proc!(glBufferSubData, (u32, isize, isize, *const u8));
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
    dst.colors[i]=((a[i]*257u) & 65535u) | ((b[i] >> 8u)*768u) | alpha;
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
        let word_shader = || {
            compile(
                CS,
                br"#version 430
layout(local_size_x=8,local_size_y=8) in;
layout(std430,binding=2) readonly buffer InputWords { uint source[]; };
layout(std430,binding=3) buffer Packed { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x+256u*gl_GlobalInvocationID.y;
    words[i]=(source[i]+1u)^i;
}",
            )
        };
        if let Some(peer) = worker.as_ref() {
            let shader = compile(
                CS,
                br"#version 430
layout(local_size_x=8,local_size_y=8) in;
layout(std430,binding=2) readonly buffer InputWords { uint source[]; };
layout(std430,binding=3) buffer Packed { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x+256u*gl_GlobalInvocationID.y;
    words[i]=min(max((source[i]+513u)^i,0x7ffffc00u),0x80000300u);
}",
            );
            let work = program(shader);
            glDeleteShader(shader);
            glUseProgram(work);
            static mut OUTPUT: [u32; 2048] = [0; 2048];
            let output = &mut *(&raw mut OUTPUT);
            static INPUT: [u32; 2048] = [0x7ffffa00; 2048];
            data(STORAGE, a, &INPUT);
            data(STORAGE, b, output);
            data(STORAGE, dst, output);
            let start = GetTickCount64();
            let mut cycles = 0;
            loop {
                // Three dependent GPU dispatches per result. Materialize
                // only the final result of each independent verification.
                for (from, to) in [(a, b), (b, dst), (dst, b)] {
                    glBindBufferBase(STORAGE, 2, from);
                    glBindBufferBase(STORAGE, 3, to);
                    glDispatchCompute(32, 1, 1);
                    glMemoryBarrier(0x2200);
                }
                glBindBuffer(STORAGE, b);
                glGetBufferSubData(STORAGE, 0, 8192, output.as_mut_ptr().cast());
                if !output.iter().enumerate().all(|(i, &word)| {
                    let mut v = 0x7ffffa00u32;
                    for _ in 0..3 {
                        v = (v.wrapping_add(513) ^ i as u32).clamp(0x7ffffc00, 0x80000300);
                    }
                    v == word
                }) || glGetError() != 0
                {
                    ExitProcess(246);
                }
                cycles += 1;
                if cycles == 1 {
                    OutputDebugStringA(c"GPU worker ready".as_ptr().cast());
                    peer.ready();
                }
                if peer.stopping() {
                    break;
                }
                if GetTickCount64().wrapping_sub(start) > 300000.max(60000 + frames as u64 * 500) {
                    ExitProcess(247);
                }
            }
            glDeleteBuffers(5, ids.as_ptr());
            glUseProgram(0);
            glDeleteProgram(work);
            wglMakeCurrent(null_mut(), null_mut());
            wglDeleteContext(ctx);
            ExitProcess(0);
        }
        if option_env!("DEADOS_GL_RESET") == Some("1") {
            // The test kernel loses the first pending stream. Keep this
            // visibility check outside the timed hardware-only sequence.
            let shader = word_shader();
            let warm = program(shader);
            glDeleteShader(shader);
            glUseProgram(warm);
            static mut PROBE: [u32; 2048] = [0x12345678; 2048];
            let probe = &mut *(&raw mut PROBE);
            data(STORAGE, a, probe);
            data(STORAGE, b, probe);
            glBindBufferBase(STORAGE, 2, a);
            glBindBufferBase(STORAGE, 3, b);
            glDispatchCompute(32, 1, 1);
            glMemoryBarrier(0x200);
            Sleep(200);
            glBindBuffer(STORAGE, b);
            glGetBufferSubData(STORAGE, 0, 8192, probe.as_mut_ptr().cast());
            check(
                "recovery_words",
                probe
                    .iter()
                    .enumerate()
                    .all(|(i, &v)| v == (0x12345679 ^ i as u32))
                    && glGetError() == 0,
            );
            glUseProgram(p);
            glDeleteProgram(warm);
        }
        let left = |i: usize| match i {
            0..4 => 511,
            4..8 => 0,
            _ => i as u32 * 37,
        };
        let right = |i: usize| match i {
            0..4 => 0,
            4..8 => 0x5500,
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
                    (left(i) * 257 & 65535) | ((right(i) >> 8) * 768) | 0xff000000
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
uniform float bias;
void main(){
    uint i=gl_GlobalInvocationID.x+4u*(gl_GlobalInvocationID.y+6u*gl_GlobalInvocationID.z);
    value[i]=value[i]*scale+(value[i]*0.25+bias);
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
        glMemoryBarrier(0x2000);
        glUniform1f(glGetUniformLocation(fp, c"bias".as_ptr().cast()), 1.25);
        glDispatchComputeIndirect(4);
        glMemoryBarrier(0x200);
        glGetBufferSubData(STORAGE, 0, 384, values.as_mut_ptr().cast());
        check(
            "float_grid",
            values
                .iter()
                .enumerate()
                .all(|(i, &x)| f32::from_bits(x) == (i as f32 - 50.) * 0.5625 + 1.25)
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
        // The second dispatch transforms a guarded prefix of a view.
        // Leave three words in the binding and both outer guards untouched.
        let init = compile(
            CS,
            br"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    words[i]=words[i]+3u;
}",
        );
        let update = compile(
            CS,
            br"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    if (i>=277u) return;
    words[i+3u]=(words[i+3u]-101u)*i;
}",
        );
        let (start, change) = (program(init), program(update));
        glDeleteShader(init);
        glDeleteShader(update);
        check(
            "view_programs",
            linked(start) && linked(change) && glGetError() == 0,
        );
        let view = &mut read[..512];
        for (i, word) in view.iter_mut().enumerate() {
            *word = i as u32;
        }
        data(STORAGE, a, view);
        glBindBufferBase(STORAGE, 1, a);
        glUseProgram(start);
        glDispatchCompute(8, 1, 1);
        glMemoryBarrier(0x2000);
        glBindBufferRange(STORAGE, 1, a, 256, 280 * 4);
        glUseProgram(change);
        glDispatchCompute(5, 1, 1);
        glMemoryBarrier(0x200);
        glBindBuffer(STORAGE, a);
        view.fill(0);
        glGetBufferSubData(STORAGE, 0, 2048, view.as_mut_ptr().cast());
        check(
            "view_words",
            view.iter().enumerate().all(|(i, &v)| {
                let i = i as u32;
                v == if (67..344).contains(&i) {
                    (i + 3).wrapping_sub(101).wrapping_mul(i - 67)
                } else {
                    i + 3
                }
            }) && glGetError() == 0,
        );
        glUseProgram(0);
        glDeleteProgram(change);

        let move_words = compile(
            CS,
            br"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    words[i+291u]=words[i+17u]^i;
}",
        );
        let shift = program(move_words);
        glDeleteShader(move_words);
        check("shift_program", linked(shift) && glGetError() == 0);
        for (i, word) in view.iter_mut().enumerate() {
            *word = i as u32;
        }
        data(STORAGE, a, view);
        glBindBufferBase(STORAGE, 1, a);
        glUseProgram(start);
        glDispatchCompute(8, 1, 1);
        glMemoryBarrier(0x2000);
        glUseProgram(shift);
        glDispatchCompute(3, 1, 1);
        glMemoryBarrier(0x200);
        glBindBuffer(STORAGE, a);
        view.fill(0);
        glGetBufferSubData(STORAGE, 0, 2048, view.as_mut_ptr().cast());
        check(
            "shift_words",
            view.iter().enumerate().all(|(i, &v)| {
                let i = i as u32;
                v == if (291..483).contains(&i) {
                    (i - 291 + 20) ^ (i - 291)
                } else {
                    i + 3
                }
            }) && glGetError() == 0,
        );
        glUseProgram(0);
        glDeleteProgram(shift);

        let combine = compile(
            CS,
            br"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) readonly buffer Left { uint left[]; };
layout(binding=2,std430) readonly buffer Right { uint right[]; };
layout(binding=3,std430) writeonly buffer Result { uint result[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    if (i>=443u) return;
    result[i]=(left[i+17u]+17u)^(right[i+69u]*3u);
}",
        );
        let both = program(combine);
        glDeleteShader(combine);
        check("pair_views", linked(both) && glGetError() == 0);
        glUseProgram(start);
        for (buffer, factor) in [(a, 0x81000011u32), (b, 0xfffffff1u32)] {
            for (i, word) in view.iter_mut().enumerate() {
                *word = (i as u32).wrapping_mul(factor);
            }
            data(STORAGE, buffer, view);
            glBindBufferBase(STORAGE, 1, buffer);
            glDispatchCompute(8, 1, 1);
        }
        let output = &mut view[..443];
        output.fill(0);
        data(STORAGE, dst, output);
        glBindBufferBase(STORAGE, 1, a);
        glBindBufferBase(STORAGE, 2, b);
        glBindBufferBase(STORAGE, 3, dst);
        glMemoryBarrier(0x2000);
        glUseProgram(both);
        glDispatchCompute(7, 1, 1);
        glMemoryBarrier(0x200);
        glBindBuffer(STORAGE, dst);
        glGetBufferSubData(STORAGE, 0, 443 * 4, output.as_mut_ptr().cast());
        check(
            "pair_view_words",
            output.iter().enumerate().all(|(i, &v)| {
                let left = (i as u32 + 17).wrapping_mul(0x81000011).wrapping_add(20);
                let right = (i as u32 + 69).wrapping_mul(0xfffffff1).wrapping_add(3);
                v == (left ^ right.wrapping_mul(3))
            }) && glGetError() == 0,
        );
        glUseProgram(0);
        glDeleteProgram(both);
        glDeleteProgram(start);

        let upload = compile(
            CS,
            br"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) readonly buffer Left { uint left[]; };
layout(binding=2,std430) readonly buffer Right { uint right[]; };
layout(binding=3,std430) writeonly buffer Result { uint result[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    result[i]=(left[i]+17u)^(right[i]*3u);
}",
        );
        let mix = program(upload);
        glDeleteShader(upload);
        check("pair_uploads", linked(mix) && glGetError() == 0);
        glUseProgram(mix);
        for (buffer, factor) in [
            (a, 0x81000011u32),
            (b, 0xfffffff1u32),
            (ind, 33),
            (dst, 0),
            (floats, 0),
        ] {
            for (i, word) in view.iter_mut().enumerate() {
                *word = (i as u32).wrapping_mul(factor);
            }
            data(STORAGE, buffer, view);
        }
        // Capture both host ranges, either host range or neither. No
        // access to the result until the two independent branches join.
        for (x, y, z) in [
            (a, a, dst),
            (dst, b, a),
            (b, a, dst),
            (b, ind, floats),
            (floats, dst, a),
        ] {
            glBindBufferBase(STORAGE, 1, x);
            glBindBufferBase(STORAGE, 2, y);
            glBindBufferBase(STORAGE, 3, z);
            glDispatchCompute(8, 1, 1);
            glMemoryBarrier(0x2000);
        }
        glMemoryBarrier(0x200);
        glBindBuffer(STORAGE, a);
        glGetBufferSubData(STORAGE, 0, 2048, view.as_mut_ptr().cast());
        let combine_words = |x: u32, y: u32| x.wrapping_add(17) ^ y.wrapping_mul(3);
        check(
            "pair_upload_words",
            view.iter().enumerate().all(|(i, &v)| {
                let i = i as u32;
                let x = i.wrapping_mul(0x81000011);
                let y = i.wrapping_mul(0xfffffff1);
                let first = combine_words(x, x);
                let branch = combine_words(y, combine_words(first, y));
                v == combine_words(combine_words(y, i * 33), branch)
            }) && glGetError() == 0,
        );
        glUseProgram(0);
        glDeleteProgram(mix);
        // Reuse the first GPU generation as input to the second dispatch.
        // Only the final result is visible to the CPU.
        let mut paired = |src: &[u8], begin: &str, end: &str, step: fn(u32, u32) -> u32| {
            let shader = compile(CS, src);
            let p = program(shader);
            glDeleteShader(shader);
            check(begin, linked(p) && glGetError() == 0);
            glUseProgram(p);
            for (i, word) in view.iter_mut().enumerate() {
                *word = (i as u32).wrapping_mul(0x81234567) ^ 0xfedcba98;
            }
            data(STORAGE, a, view);
            for (x, z) in [(a, dst), (dst, a)] {
                glBindBufferBase(STORAGE, 1, x);
                glBindBufferBase(STORAGE, 2, b);
                glBindBufferBase(STORAGE, 3, z);
                glDispatchCompute(8, 1, 1);
                glMemoryBarrier(0x2000);
            }
            glMemoryBarrier(0x200);
            glBindBuffer(STORAGE, a);
            glGetBufferSubData(STORAGE, 0, 2048, view.as_mut_ptr().cast());
            check(
                end,
                view.iter().enumerate().all(|(i, &v)| {
                    let i = i as u32;
                    let x = i.wrapping_mul(0x81234567) ^ 0xfedcba98;
                    let y = i.wrapping_mul(0xfffffff1);
                    v == step(step(x, y), y)
                }) && glGetError() == 0,
            );
            glUseProgram(0);
            glDeleteProgram(p);
        };
        macro_rules! words {
            ($name:literal,$body:literal,$step:expr) => {
                paired(
                    concat!(
                        r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) readonly buffer Left { uint left[]; };
layout(binding=2,std430) readonly buffer Right { uint right[]; };
layout(binding=3,std430) writeonly buffer Result { uint result[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
",
                        $body,
                        "
}"
                    )
                    .as_bytes(),
                    concat!($name, "_program"),
                    concat!($name, "_words"),
                    $step,
                );
            };
        }
        words!(
            "variable_shift",
            "result[i]=(left[i]<<(right[i]&31u))>>3u;",
            |x, y| (x << (y & 31)) >> 3
        );
        words!(
            "subtract",
            "result[i]=((left[i]+17u)-(right[i]*3u))^2147483648u;",
            |x, y| x.wrapping_add(17).wrapping_sub(y.wrapping_mul(3)) ^ 0x80000000
        );
        words!(
            "invert",
            "result[i]=(-gl_NumWorkGroups.x + ~left[i]) >> (right[i] & 31u);",
            |x, y| (!x).wrapping_sub(8) >> (y & 31)
        );
        words!(
            "select",
            "result[i]=(left[i] < right[i]*1234567u) ? 0x5555aaaau : 0x10203040u;",
            |x, y| if x < y.wrapping_mul(1234567) {
                0x5555aaaa
            } else {
                0x10203040
            }
        );
        words!(
            "choose",
            "uint v=right[i]+17u; result[i]=left[i]<0x91234567u ? 0x1234aaaau : v;",
            |x, y| if x < 0x91234567 {
                0x1234aaaa
            } else {
                y.wrapping_add(17)
            }
        );
        let condition = compile(
            CS,
            br"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) readonly buffer Left { uint left[]; };
layout(binding=2,std430) readonly buffer Right { uint right[]; };
layout(binding=3,std430) writeonly buffer Result { uint result[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    result[i]=uint(left[i] < (right[i]*1234567u))*0xffaabbccu;
}",
        );
        let compare = program(condition);
        glDeleteShader(condition);
        check("compare_program", linked(compare) && glGetError() == 0);
        let mut predicate = 0;
        glGenQueries(1, &mut predicate);
        glBeginQuery(0x8914, predicate);
        glEndQuery(0x8914);
        glUseProgram(compare);
        for (i, word) in view.iter_mut().enumerate() {
            *word = (i as u32).wrapping_mul(0x81234567) ^ 0xfedcba98;
        }
        data(STORAGE, a, view);
        for (x, z) in [(a, dst), (dst, a)] {
            glBindBufferBase(STORAGE, 1, x);
            glBindBufferBase(STORAGE, 2, b);
            glBindBufferBase(STORAGE, 3, z);
            glDispatchCompute(8, 1, 1);
            glMemoryBarrier(0x2000);
        }
        // A third dispatch with reversed inputs would replace the result.
        glBindBufferBase(STORAGE, 1, b);
        glBindBufferBase(STORAGE, 2, dst);
        glBeginConditionalRender(predicate, 0x8e13);
        glDispatchCompute(8, 1, 1);
        glEndConditionalRender();
        glDeleteQueries(1, &predicate);
        check("conditional_dispatch", glGetError() == 0);
        glMemoryBarrier(0x200);
        glBindBuffer(STORAGE, a);
        glGetBufferSubData(STORAGE, 0, 2048, view.as_mut_ptr().cast());
        check(
            "compare_words",
            view.iter().enumerate().all(|(i, &v)| {
                let i = i as u32;
                let rhs = i.wrapping_mul(0xfffffff1).wrapping_mul(1234567);
                let step = |x: u32| if x < rhs { 0xffaabbcc } else { 0 };
                v == step(step(i.wrapping_mul(0x81234567) ^ 0xfedcba98))
            }) && glGetError() == 0,
        );
        glUseProgram(0);
        glDeleteProgram(compare);
        // Seed three independent generations. A short two-source write
        // must preserve both untouched edges of the destination.
        data(STORAGE, floats, &[0]);
        data(STORAGE, dst, &[0]);
        let edit_shader = compile(
            CS,
            br"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) readonly buffer Left { uint left[]; };
layout(binding=2,std430) readonly buffer Right { uint right[]; };
layout(binding=3,std430) writeonly buffer Result { uint result[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    result[i+11u]=(left[i+8u]+17u)-(right[i+24u]*3u);
}",
        );
        let edit_pair = program(edit_shader);
        glDeleteShader(edit_shader);
        let seed_shader = compile(
            CS,
            br"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    words[i]=words[i]+5u;
}",
        );
        let seed_pair = program(seed_shader);
        glDeleteShader(seed_shader);
        check(
            "pair_edit",
            linked(edit_pair) && linked(seed_pair) && glGetError() == 0,
        );
        glUseProgram(seed_pair);
        for (buffer, factor) in [(a, 0x81000011u32), (b, 0xfffffff1u32), (dst, 33)] {
            for (i, word) in view.iter_mut().enumerate() {
                *word = (i as u32).wrapping_mul(factor);
            }
            data(STORAGE, buffer, view);
            glBindBufferBase(STORAGE, 1, buffer);
            glDispatchCompute(8, 1, 1);
            glMemoryBarrier(0x2000);
        }
        glUseProgram(edit_pair);
        glBindBufferBase(STORAGE, 1, a);
        glBindBufferBase(STORAGE, 2, b);
        glBindBufferBase(STORAGE, 3, dst);
        glDispatchCompute(7, 1, 1);
        glMemoryBarrier(0x200);
        glBindBuffer(STORAGE, dst);
        glGetBufferSubData(STORAGE, 0, 2048, view.as_mut_ptr().cast());
        check(
            "pair_edit_words",
            view.iter().enumerate().all(|(i, &v)| {
                let i = i as u32;
                let expected = if (11..459).contains(&i) {
                    let x = (i - 11 + 8).wrapping_mul(0x81000011).wrapping_add(5);
                    let y = (i - 11 + 24).wrapping_mul(0xfffffff1).wrapping_add(5);
                    x.wrapping_add(17).wrapping_sub(y.wrapping_mul(3))
                } else {
                    i * 33 + 5
                };
                v == expected
            }) && glGetError() == 0,
        );
        glUseProgram(0);
        glDeleteProgram(seed_pair);
        glDeleteProgram(edit_pair);
        data(STORAGE, a, &[0]);
        data(STORAGE, b, &[0]);
        // Release both retained inputs before allocating the display set.
        data(STORAGE, floats, &[0]);
        data(STORAGE, dst, &[0]);
        if concurrent {
            // Close all event and process handles between launches. Each
            // child must produce and verify at least one complete chain.
            let launches = option_env!("DEADOS_GL_WORKERS")
                .unwrap_or("1")
                .parse::<usize>()
                .unwrap();
            for _ in 1..launches {
                check("worker_retired", pressure::Peer::launch(0).finish());
            }
        }
        let peer = concurrent.then(|| pressure::Peer::launch(0));
        let second = (concurrent && option_env!("DEADOS_GL_SECOND") == Some("1"))
            .then(|| pressure::Peer::launch(1));
        let shader = word_shader();
        let packed = program(shader);
        check("stream_link", linked(packed) && glGetError() == 0);
        glDeleteShader(shader);
        glUseProgram(packed);
        let expected = |i: usize| match i {
            0..6 => 0xffff0000u32,
            6..12 => 0xff00ffff,
            // A second array in the same compute result, at byte 516.
            129..153 if i % 2 == 1 => 0.75f32.to_bits(),
            129..153 => 0.25f32.to_bits(),
            160..184 if i % 2 == 1 => 0.5f32.to_bits(),
            160..172 => 0.75f32.to_bits(),
            172..184 => 0.25f32.to_bits(),
            // Nearest at (.75,.25) in two 33x33 RGBA images.
            545 => 0xff00ff00,
            2289 => 0xffff00ff,
            // BGRA patch centers use asymmetric red and blue.
            548 => 0xff116633,
            2292 => 0xff882244,
            _ => (i as u32).wrapping_mul(0x1234567),
        };
        static mut GRID: [u32; 65536] = [0; 65536];
        let read = &mut *(&raw mut GRID);
        let verify_words = |read: &mut [u32], seed: u32| {
            read.fill(0);
            glBindBuffer(STORAGE, dst);
            glGetBufferSubData(
                STORAGE,
                0,
                core::mem::size_of_val(read) as isize,
                read.as_mut_ptr().cast(),
            );
            let mut bad = 0;
            for (i, &word) in read.iter().enumerate() {
                let source = if i >= 65533 { 544 + i - 65533 } else { i };
                let wanted = expected(source) ^ seed ^ source as u32 ^ i as u32;
                if word != wanted {
                    if bad < 4 {
                        mismatch([i as u32, word, wanted, word ^ wanted]);
                    }
                    bad += 1;
                }
            }
            if bad != 0 {
                mismatch([bad, read[545], read[548], read[2289]]);
            }
            bad == 0 && glGetError() == 0
        };
        // Isolate compute visibility from presentation. Each round uses
        // different input and verifies every lane before replacing it.
        let rounds = if option_env!("DEADOS_GL_RANGES") == Some("1") {
            64
        } else {
            0
        };
        let mut valid = true;
        if rounds != 0 {
            // Increasing whole-buffer jobs have independent inputs and a
            // final CPU consumer each. Check every lane before replacing it.
            for rows in [1u32, 2, 4, 8, 12, 16, 24, 32] {
                let span = &mut read[..2048 * rows as usize];
                let seed = rows.wrapping_mul(0x91827365);
                for (i, word) in span.iter_mut().enumerate() {
                    *word = seed.wrapping_add(i as u32);
                }
                data(STORAGE, a, span);
                span.fill(0);
                data(STORAGE, b, span);
                glBindBufferBase(STORAGE, 2, a);
                glBindBufferBase(STORAGE, 3, b);
                glDispatchCompute(32, rows, 1);
                glMemoryBarrier(0x2200);
                glBindBuffer(STORAGE, b);
                glGetBufferSubData(
                    STORAGE,
                    0,
                    core::mem::size_of_val(span) as isize,
                    span.as_mut_ptr().cast(),
                );
                valid &= span
                    .iter()
                    .enumerate()
                    .all(|(i, &word)| word == (seed.wrapping_add(i as u32 + 1) ^ i as u32))
                    && glGetError() == 0;
            }
            check("growth_stress", valid);
            // Keep the same destination alive as each copy replaces the
            // previous three words. Every donor uses the current generation.
            let span = &mut read[..2048];
            span.fill(0);
            data(STORAGE, a, span);
            data(STORAGE, b, span);
            glBindBufferBase(STORAGE, 2, a);
            glBindBufferBase(STORAGE, 3, b);
            glDispatchCompute(32, 1, 1);
            glMemoryBarrier(0x2200);
            glBindBuffer(STORAGE, b);
            let mut last = [0; 3];
            for i in 1..=24u32 {
                last = [i, !i, i * 0x01234567];
                glBufferSubData(STORAGE, 23 * 4, 12, last.as_ptr().cast());
                glCopyBufferSubData(STORAGE, STORAGE, 23 * 4, 1001 * 4, 12);
            }
            glGetBufferSubData(
                STORAGE,
                0,
                core::mem::size_of_val(span) as isize,
                span.as_mut_ptr().cast(),
            );
            valid &= span.iter().enumerate().all(|(i, &word)| {
                word == match i {
                    23..=25 => last[i - 23],
                    1001..=1003 => last[i - 1001],
                    _ => 1 ^ i as u32,
                }
            }) && glGetError() == 0;
            check("overwrite_stress", valid);
        }
        for round in (0..=rounds).rev() {
            let seed = (round as u32).wrapping_mul(0x71aa9321);
            for (i, word) in read.iter_mut().enumerate() {
                let previous = (expected(i) ^ seed ^ i as u32).wrapping_sub(1);
                *word = (previous ^ i as u32).wrapping_sub(1);
            }
            // The middle word of the partial update affects the displayed
            // image. Neither neighboring word may be lost at the boundary.
            let replacement =
                [544, 545, 546].map(|i| (expected(i) ^ seed ^ i as u32).wrapping_sub(1));
            read[545] ^= 0x00ffffff;
            data(STORAGE, a, read);
            data(STORAGE, b, read);
            data(STORAGE, dst, read);
            glBindBufferBase(STORAGE, 2, a);
            glBindBufferBase(STORAGE, 3, b);
            glDispatchCompute(32, 32, 1);
            glMemoryBarrier(0x2200);
            glBindBuffer(STORAGE, b);
            glBufferSubData(STORAGE, 544 * 4, 12, replacement.as_ptr().cast());
            // Copy the edited range into the last three lanes before the
            // next dispatch. Its lane operand uses the destination indices.
            glCopyBufferSubData(STORAGE, STORAGE, 544 * 4, 65533 * 4, 12);
            glBindBufferBase(STORAGE, 2, b);
            glBindBufferBase(STORAGE, 3, dst);
            glDispatchCompute(32, 32, 1);
            glMemoryBarrier(0x2001);
            if round != 0 {
                glMemoryBarrier(0x200);
                valid &= verify_words(read, seed);
                if round == 1 {
                    check("range_stress", valid);
                }
            }
        }
        // Encode clip-space XYZW through a separate dispatch. Non-unit
        // W and negative Z check perspective division and GL clipping.
        let points = [
            [-2f32, -2., -1., 2.],
            [0., -1., 0., 1.],
            [0., 1., 0., 1.],
            [0., 0., 0., 1.],
            [0., 0., 0., 1.],
            [-1., 1., 0., 1.],
            [0., -1., 0., 1.],
            [1., -1., 0., 1.],
            [2., 2., -1., 2.],
            [0., 0., 0., 1.],
            [0., 0., 0., 1.],
            [0., 1., 0., 1.],
        ];
        let positions = &mut read[..2048];
        let coordinate = |i: usize| points.get(i / 4).map_or(0, |p| p[i % 4].to_bits());
        for (i, v) in positions.iter_mut().enumerate() {
            *v = (coordinate(i) ^ i as u32).wrapping_sub(1);
        }
        data(STORAGE, a, positions);
        data(STORAGE, ind, positions);
        glBindBufferBase(STORAGE, 2, a);
        glBindBufferBase(STORAGE, 3, ind);
        glDispatchCompute(32, 1, 1);
        glMemoryBarrier(0x2001);
        // Skip a sentinel word. Each half must reuse two vertices.
        let element = |i: usize| {
            [u32::MAX, 0, 1, 2, 0, 2, 5, 6, 7, 8, 6, 8, 11]
                .get(i)
                .copied()
                .unwrap_or(0)
        };
        let elements = &mut read[..4096];
        for (i, v) in elements.iter_mut().enumerate() {
            *v = (element(i) ^ i as u32).wrapping_sub(1);
        }
        data(STORAGE, a, elements);
        data(STORAGE, floats, elements);
        glBindBufferBase(STORAGE, 2, a);
        glBindBufferBase(STORAGE, 3, floats);
        glDispatchCompute(32, 2, 1);
        glMemoryBarrier(0x2083);
        glUseProgram(0);
        glDeleteProgram(packed);
        glBindBuffer(ARRAY, ind);
        glVertexPointer(4, 0x1406, 0, core::ptr::null());
        glBindBuffer(ARRAY, dst);
        glColorPointer(4, UBYTE, 4, 0 as *const u8);
        let (mut draws_ok, mut image_ok, mut texture_ok, mut capture_ok, mut shown) =
            (true, true, true, true, true);
        // Keep the four compute buffers live across swaps. A new texture
        // name each frame forces safe storage reuse after the prior draw.
        // Measure the time spent drawing through swap return separately
        // from the time inside SwapBuffers. Emit results after the loop.
        const MAX_FRAMES: usize = 3600;
        assert!((6..=MAX_FRAMES).contains(&frames) && frames % 2 == 0);
        static mut FRAME_US: [u32; MAX_FRAMES] = [0; MAX_FRAMES];
        static mut SWAP_US: [u32; MAX_FRAMES] = [0; MAX_FRAMES];
        static mut DRAW_US: [u32; MAX_FRAMES] = [0; MAX_FRAMES];
        static mut GAP_US: [u32; MAX_FRAMES] = [0; MAX_FRAMES];
        let timed = rounds != 0;
        let mut frequency = 0;
        let mut timing = timed && QueryPerformanceFrequency(&mut frequency) != 0 && frequency > 0;
        let frame_us = &mut *(&raw mut FRAME_US);
        let swap_us = &mut *(&raw mut SWAP_US);
        let draw_us = &mut *(&raw mut DRAW_US);
        let gap_us = &mut *(&raw mut GAP_US);
        let mut previous_end = 0;
        for frame in 0..frames {
            let begin = if timed { timestamp() } else { 0 };
            let (left, right) = if frame % 2 == 0 {
                (2001, 257)
            } else {
                (257, 2001)
            };
            glEnableClientState(0x8074);
            glEnableClientState(0x8076);
            glBindBuffer(0x8893, floats);
            glDrawElements(4, 12, 0x1405, 4 as *const u8);
            glDisableClientState(0x8076);
            draws_ok &= glGetError() == 0;
            let mut texture = 0;
            glBindBuffer(0x88ec, dst);
            glGenTextures(1, &mut texture);
            glBindTexture(0x0de1, texture);
            glTexParameteri(0x0de1, 0x2801, 0x2600);
            glTexParameteri(0x0de1, 0x2800, 0x2600);
            glTexImage2D(
                0x0de1,
                0,
                0x8058,
                33,
                33,
                0,
                RGBA,
                UBYTE,
                (left * 4) as *const u8,
            );
            glTexEnvi(0x2300, 0x2200, 0x1e01);
            glEnable(0x0de1);
            glTexCoordPointer(2, 0x1406, 8, 516 as *const u8);
            glEnableClientState(0x8078);
            // Sample the first image on the left, then rewrite the same texture from
            // another range of the resident unpack buffer for the right.
            glDrawElements(4, 6, 0x1405, 4 as *const u8);
            image_ok &= glGetError() == 0;
            glTexSubImage2D(
                0x0de1,
                0,
                0,
                0,
                33,
                33,
                RGBA,
                UBYTE,
                (right * 4) as *const u8,
            );
            glDrawElements(4, 6, 0x1405, 28 as *const u8);
            // Pitched BGRA input. Skip two padding pixels on each row.
            // Center word 291 must change the left half before capture.
            glPixelStorei(0x0cf2, 5);
            glTexSubImage2D(
                0x0de1,
                0,
                23,
                7,
                3,
                3,
                0x80e1,
                UBYTE,
                ((left + 285) * 4) as *const u8,
            );
            glPixelStorei(0x0cf2, 0);
            glBindBuffer(0x88ec, 0);
            glDrawElements(4, 6, 0x1405, 4 as *const u8);
            texture_ok &= texture != 0 && glGetError() == 0;
            // Copy across the seam, then sample each half into the other.
            glCopyTexImage2D(0x0de1, 0, 0x8058, 31, 31, 2, 2, 0);
            glTexCoordPointer(2, 0x1406, 8, 640 as *const u8);
            glDrawElements(4, 12, 0x1405, 4 as *const u8);
            glDisableClientState(0x8078);
            glDisableClientState(0x8074);
            capture_ok &= glGetError() == 0;
            let swap = if timed { timestamp() } else { 0 };
            shown &= SwapBuffers(dc) != 0;
            if timed {
                let end = timestamp();
                timing &= begin >= previous_end && swap >= begin && end >= swap;
                if timing {
                    // Reuse the same three QPC samples. The gap includes deletion
                    // and the neighboring GDI updates after the preceding swap.
                    let us = |ticks: i64| ticks as f64 * 1_000_000.0 / frequency as f64;
                    timing &= us(end - begin) <= u32::MAX as f64;
                    frame_us[frame] = us(end - begin) as u32;
                    swap_us[frame] = us(end - swap) as u32;
                    draw_us[frame] = us(swap - begin) as u32;
                    if frame > 0 {
                        timing &= us(begin - previous_end) <= u32::MAX as f64;
                        gap_us[frame] = us(begin - previous_end) as u32;
                    }
                    previous_end = end;
                }
            }
            glDisable(0x0de1);
            glDeleteTextures(1, &texture);
            if frame + 1 < frames {
                for other in neighbors {
                    let dst = GetDC(other);
                    let brush = GetStockObject(if frame % 2 == 0 { 0 } else { 4 });
                    let r = Rect {
                        left: 0,
                        top: 0,
                        right: 32,
                        bottom: 32,
                    };
                    repainted &= !dst.is_null() && FillRect(dst, &r, brush) != 0;
                    repainted &= ReleaseDC(other, dst) != 0;
                }
            }
        }
        if timed {
            // Exclude the first allocation and presentation.
            latency(b"GL frame us ", &mut frame_us[1..frames]);
            latency(b"GL swap  us ", &mut swap_us[1..frames]);
            latency(b"GL draw  us ", &mut draw_us[1..frames]);
            latency(b"GL gap   us ", &mut gap_us[1..frames]);
            check("frame_timing", timing && frame_us[frames - 1] != 0);
            check("phase_timing", timing);
        }
        check("stream_draw", draws_ok);
        check("stream_image", image_ok);
        check("stream_texture", texture_ok);
        check("stream_snapshot", capture_ok);
        check("present", shown);
        Sleep(500);
        let left = GetPixel(dc, 12, 16);
        let right = GetPixel(dc, 48, 16);
        let front = left == 0xff00ff && right == 0x336611;
        if !front {
            mismatch([left, 0xff00ff, right, 0x336611]);
        }
        check("front", front);
        for other in neighbors {
            let neighbor = GetDC(other);
            repainted &= GetPixel(neighbor, 12, 16) == 0xffffff;
            repainted &= ReleaseDC(other, neighbor) != 0;
        }
        check("neighbor_pixels", repainted);
        glMemoryBarrier(0x200);
        check("stream_words", verify_words(read, 0));
        glBindBuffer(STORAGE, ind);
        let positions = &mut read[..2048];
        glGetBufferSubData(
            STORAGE,
            0,
            core::mem::size_of_val(positions) as isize,
            positions.as_mut_ptr().cast(),
        );
        check(
            "stream_positions",
            positions
                .iter()
                .enumerate()
                .all(|(i, &v)| v == coordinate(i))
                && glGetError() == 0,
        );
        glBindBuffer(STORAGE, floats);
        let elements = &mut read[..4096];
        glGetBufferSubData(
            STORAGE,
            0,
            core::mem::size_of_val(elements) as isize,
            elements.as_mut_ptr().cast(),
        );
        check(
            "stream_indices",
            elements.iter().enumerate().all(|(i, &v)| v == element(i)) && glGetError() == 0,
        );
        if let Some(peer) = second {
            check("second_worker_words", peer.finish());
        }
        if let Some(peer) = peer {
            check("concurrent_words", peer.finish());
        }
        glDeleteBuffers(5, ids.as_ptr());
        check(
            "compute_delete",
            integer(0x90ef) == 0
                && integer(0x90d3) == 0
                && integer(0x8894) == 0
                && glGetError() == 0,
        );
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check(
            "destroy",
            ReleaseDC(w, dc) != 0
                && DestroyWindow(w) != 0
                && neighbors.iter().all(|&other| DestroyWindow(other) != 0),
        );
        ExitProcess(failures)
    }
}
