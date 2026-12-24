//! OpenGL transform feedback objects, simultaneous paused captures and replay.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
mod gl_replay_queries;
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
        proc!(glGenTransformFeedbacks, (i32, *mut u32));
        proc!(glCreateTransformFeedbacks, (i32, *mut u32));
        proc!(glDeleteTransformFeedbacks, (i32, *const u32));
        proc!(glIsTransformFeedback, (u32)->u8);
        proc!(glBindTransformFeedback, (u32, u32));
        proc!(glBeginTransformFeedback, (u32));
        proc!(glPauseTransformFeedback, ());
        proc!(glResumeTransformFeedback, ());
        proc!(glEndTransformFeedback, ());
        proc!(glTransformFeedbackBufferBase, (u32, u32, u32));
        proc!(
            glTransformFeedbackBufferRange,
            (u32, u32, u32, isize, isize)
        );
        proc!(glGetTransformFeedbackiv, (u32, u32, *mut i32));
        proc!(glGetTransformFeedbacki_v, (u32, u32, u32, *mut i32));
        proc!(glGetTransformFeedbacki64_v, (u32, u32, u32, *mut i64));
        proc!(glDrawTransformFeedback, (u32, u32));
        proc!(glDrawTransformFeedbackStream, (u32, u32, u32));
        proc!(glDrawTransformFeedbackInstanced, (u32, u32, i32));
        proc!(glDrawTransformFeedbackStreamInstanced, (u32, u32, u32, i32));
        proc!(glGetIntegeri_v, (u32, u32, *mut i32));
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glBindBuffer, (u32, u32));
        proc!(glBindBufferBase, (u32, u32, u32));
        proc!(glBindBufferRange, (u32, u32, u32, isize, isize));
        proc!(glDeleteBuffers, (i32, *const u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glGetBufferSubData, (u32, isize, isize, *mut u8));
        proc!(glCreateShader,(u32)->u32);
        proc!(glShaderSource, (u32, i32, *const *const u8, *const i32));
        proc!(glCompileShader, (u32));
        proc!(glDeleteShader, (u32));
        proc!(glCreateProgram,()->u32);
        proc!(glAttachShader, (u32, u32));
        proc!(glBindAttribLocation, (u32, u32, *const u8));
        proc!(glLinkProgram, (u32));
        proc!(glGetProgramiv, (u32, u32, *mut i32));
        proc!(glUseProgram, (u32));
        proc!(glDeleteProgram, (u32));
        proc!(
            glTransformFeedbackVaryings,
            (u32, i32, *const *const u8, u32)
        );
        proc!(glVertexAttribPointer, (u32, i32, u32, u8, i32, *const u8));
        proc!(glEnableVertexAttribArray, (u32));
        proc!(glDisableVertexAttribArray, (u32));
        proc!(glBeginQueryIndexed, (u32, u32, u32));
        proc!(glGenQueries, (i32, *mut u32));
        proc!(glBeginQuery, (u32, u32));
        proc!(glEndQuery, (u32));
        proc!(glGetQueryObjectuiv, (u32, u32, *mut u32));
        proc!(glDeleteQueries, (i32, *const u32));

        const OBJ: u32 = 0x8e22;
        const PAUSED: u32 = 0x8e23;
        const ACTIVE: u32 = 0x8e24;
        const CURRENT: u32 = 0x8e25;
        const TF: u32 = 0x8c8e;
        const SLOT: u32 = 0x8c8f;
        const START: u32 = 0x8c84;
        const SIZE: u32 = 0x8c85;
        const DISCARD: u32 = 0x8c89;
        const ARRAY: u32 = 0x8892;
        const TRI: u32 = 4;
        const WRITTEN: u32 = 0x8c88;
        const GENERATED: u32 = 0x8c87;
        let indexed = |key| {
            let mut out = -1;
            glGetIntegeri_v(key, 0, &mut out);
            out
        };
        let state = |id, key| {
            let mut out = -1;
            glGetTransformFeedbackiv(id, key, &mut out);
            out
        };
        let slot = |id, index| {
            let mut out = -1;
            glGetTransformFeedbacki_v(id, SLOT, index, &mut out);
            out
        };
        let extent = |id, key| {
            let mut out = -1;
            glGetTransformFeedbacki64_v(id, key, 0, &mut out);
            out
        };
        let mut names = [0; 3];
        glGenTransformFeedbacks(2, names.as_mut_ptr());
        glCreateTransformFeedbacks(1, &mut names[2]);
        let [a, unused, b] = names;
        check(
            "replay_names",
            a != 0
                && unused != 0
                && b != 0
                && a != unused
                && b != a
                && unused != b
                && glIsTransformFeedback(a) == 0
                && glIsTransformFeedback(b) == 1
                && glIsTransformFeedback(0) == 0
                && glGetError() == 0,
        );
        let slots = integer(0x8e70);
        let streams = integer(0x8e71);
        check(
            "replay_limits",
            slots >= 4
                && streams >= 4
                && integer(CURRENT) == 0
                && integer(ACTIVE) == 0
                && integer(PAUSED) == 0
                && glGetError() == 0,
        );
        glBindTransformFeedback(TF, a);
        check(
            "replay_target",
            glGetError() == 0x500 && integer(CURRENT) == 0,
        );
        glBindTransformFeedback(OBJ, 0x76543210);
        check(
            "replay_unknown",
            glGetError() == 0x502 && integer(CURRENT) == 0,
        );
        glBindTransformFeedback(OBJ, a);
        check(
            "replay_create",
            glIsTransformFeedback(a) == 1
                && integer(CURRENT) == a as i32
                && state(a, ACTIVE) == 0
                && state(b, PAUSED) == 0
                && glGetError() == 0,
        );
        glPauseTransformFeedback();
        check("replay_pause_inactive", glGetError() == 0x502);
        glResumeTransformFeedback();
        check("replay_resume_inactive", glGetError() == 0x502);
        glDrawTransformFeedback(TRI, b);
        check("replay_unfinished", glGetError() == 0x502);
        let mut ids = [0; 4];
        glGenBuffers(4, ids.as_mut_ptr());
        let [src, left, right, spare] = ids;
        let src_data = [
            [-1f32, -1.],
            [0., -1.],
            [0., 1.],
            [-1., -1.],
            [0., 1.],
            [-1., 1.],
            [0., -1.],
            [1., -1.],
            [1., 1.],
            [0., -1.],
            [1., 1.],
            [0., 1.],
        ];
        glBindBuffer(ARRAY, src);
        glBufferData(ARRAY, 96, src_data.as_ptr().cast(), 0x88e4);
        glVertexAttribPointer(0, 2, 0x1406, 0, 0, null());
        glEnableVertexAttribArray(0);
        let blank = [-13f32; 32];
        for id in [left, right, spare] {
            glBindBuffer(TF, id);
            glBufferData(TF, 128, blank.as_ptr().cast(), 0x88e8);
        }
        glBindBufferRange(TF, 0, left, 16, 96);
        glTransformFeedbackBufferBase(b, 0, right);
        check(
            "replay_bindings",
            indexed(SLOT) == left as i32
                && slot(b, 0) == right as i32
                && extent(a, START) == 16
                && extent(a, SIZE) == 96
                && glGetError() == 0,
        );
        let generic = integer(SLOT);
        check(
            if generic == right as i32 {
                "replay_dsa_changed"
            } else {
                "replay_dsa_preserved"
            },
            (generic == left as i32 || generic == right as i32) && glGetError() == 0,
        );
        glTransformFeedbackBufferRange(b, 0, right, 16, 96);
        glBindTransformFeedback(OBJ, b);
        check(
            "replay_switch",
            indexed(SLOT) == right as i32
                && indexed(START) == 16
                && indexed(SIZE) == 96
                && slot(a, 0) == left as i32
                && glGetError() == 0,
        );
        glTransformFeedbackBufferRange(b, 0, spare, 3, 20);
        check(
            "replay_misaligned",
            glGetError() == 0x501 && slot(b, 0) == right as i32,
        );
        let value = slot(b, slots as u32);
        check("replay_slot_limit", glGetError() == 0x501 && value == -1);
        glBindTransformFeedback(OBJ, a);
        let p = glCreateProgram();
        let vs = glCreateShader(0x8b31);
        let source = c"#version 140\nin vec2 pos;void main(){gl_Position=vec4(pos,0.,1.);}";
        glShaderSource(vs, 1, &source.as_ptr().cast(), null());
        glCompileShader(vs);
        glAttachShader(p, vs);
        glDeleteShader(vs);
        glBindAttribLocation(p, 0, c"pos".as_ptr().cast());
        glTransformFeedbackVaryings(p, 1, &c"gl_Position".as_ptr().cast(), 0x8c8c);
        glLinkProgram(p);
        let mut linked = 0;
        glGetProgramiv(p, 0x8b82, &mut linked);
        check("replay_link", linked == 1 && glGetError() == 0);
        if linked != 1 {
            ExitProcess(252)
        }
        let mut q = [0; 2];
        glGenQueries(2, q.as_mut_ptr());
        let result = |id| {
            let mut out = 0xffffffff;
            glGetQueryObjectuiv(id, 0x8866, &mut out);
            out
        };
        glUseProgram(p);
        glEnable(DISCARD);
        glBeginQuery(WRITTEN, q[0]);
        glBeginTransformFeedback(TRI);
        glDrawArrays(TRI, 0, 3);
        check(
            "replay_first",
            integer(ACTIVE) == 1 && integer(PAUSED) == 0 && glGetError() == 0,
        );
        glBindTransformFeedback(OBJ, b);
        check(
            "replay_busy",
            glGetError() == 0x502 && integer(CURRENT) == a as i32,
        );
        glPauseTransformFeedback();
        check(
            "replay_paused",
            integer(ACTIVE) == 1 && integer(PAUSED) == 1 && glGetError() == 0,
        );
        glPauseTransformFeedback();
        check("replay_twice", glGetError() == 0x502);
        glBindBufferBase(TF, 0, spare);
        check(
            "replay_rebind",
            glGetError() == 0x502 && indexed(SLOT) == left as i32,
        );
        glUseProgram(0);
        check(
            "replay_program_change",
            integer(0x8b8d) == 0 && glGetError() == 0,
        );
        glResumeTransformFeedback();
        check(
            "replay_wrong_program",
            glGetError() == 0x502 && integer(PAUSED) == 1,
        );
        glUseProgram(p);
        glDrawArrays(1, 0, 2);
        glBindTransformFeedback(OBJ, b);
        check(
            "replay_parked",
            integer(ACTIVE) == 0
                && state(a, ACTIVE) == 1
                && state(a, PAUSED) == 1
                && glGetError() == 0,
        );
        glLinkProgram(p);
        check("replay_parked_link", glGetError() == 0x502);
        glDeleteTransformFeedbacks(1, &a);
        check(
            "replay_delete_active",
            glGetError() == 0x502 && glIsTransformFeedback(a) == 1,
        );
        glBeginTransformFeedback(TRI);
        glDrawArrays(TRI, 6, 6);
        glPauseTransformFeedback();
        glEndTransformFeedback();
        check(
            "replay_end_paused",
            integer(ACTIVE) == 0 && integer(PAUSED) == 0 && glGetError() == 0,
        );
        glBindTransformFeedback(OBJ, a);
        glResumeTransformFeedback();
        check(
            "replay_resume",
            integer(ACTIVE) == 1 && integer(PAUSED) == 0 && glGetError() == 0,
        );
        glDrawArrays(TRI, 3, 3);
        glEndTransformFeedback();
        glEndQuery(WRITTEN);
        check("replay_primitives", result(q[0]) == 4 && glGetError() == 0);
        for (start, label, id) in [(0, "replay_left", left), (6, "replay_right", right)] {
            let mut out = blank;
            glBindBuffer(TF, id);
            glGetBufferSubData(TF, 0, 128, out.as_mut_ptr().cast());
            check(
                label,
                out[..4] == blank[..4]
                    && out[28..] == blank[28..]
                    && out[4..28].chunks_exact(4).enumerate().all(|(i, xyzw)| {
                        let [x, y] = src_data[start + i];
                        xyzw == [x, y, 0., 1.]
                    })
                    && glGetError() == 0,
            );
        }
        // Replaying the count fetches the current array, including during
        // another capture. The previous completed count survives Begin.
        glBindTransformFeedback(OBJ, 0);
        glBindBufferBase(TF, 0, spare);
        glBeginTransformFeedback(TRI);
        glDrawTransformFeedbackStream(TRI, b, 0);
        glEndTransformFeedback();
        let mut copied = blank;
        glGetBufferSubData(TF, 0, 128, copied.as_mut_ptr().cast());
        check(
            "replay_current_array",
            copied[..4] == [-1., -1., 0., 1.]
                && copied[20..24] == [-1., 1., 0., 1.]
                && copied[24..] == blank[24..]
                && glGetError() == 0,
        );
        glBeginQuery(GENERATED, q[1]);
        glDrawTransformFeedbackInstanced(TRI, a, 2);
        glDrawTransformFeedbackStreamInstanced(TRI, b, 0, 3);
        glEndQuery(GENERATED);
        check("replay_instances", result(q[1]) == 10 && glGetError() == 0);
        glBeginQuery(GENERATED, q[1]);
        glDrawTransformFeedbackStream(TRI, a, 1);
        glEndQuery(GENERATED);
        let nonzero = result(q[1]);
        check(
            if nonzero == 2 {
                "replay_stream_alias"
            } else {
                "replay_stream_empty"
            },
            matches!(nonzero, 0 | 2) && glGetError() == 0,
        );
        glBeginQuery(WRITTEN, q[0]);
        glBeginTransformFeedback(TRI);
        glDrawTransformFeedback(TRI, 0);
        glEndTransformFeedback();
        glEndQuery(WRITTEN);
        check("replay_previous", result(q[0]) == 2 && glGetError() == 0);
        glDrawTransformFeedbackStream(TRI, a, streams as u32);
        check("replay_stream_limit", glGetError() == 0x501);
        glDrawTransformFeedbackInstanced(TRI, a, -1);
        check("replay_negative", glGetError() == 0x501);
        gl_replay_queries::verify(&mut check, spare, streams as u32);
        glDisable(DISCARD);
        glUseProgram(0);
        glDeleteProgram(p);
        glBeginQueryIndexed(GENERATED, 0, q[1]);
        glDisableVertexAttribArray(0);
        glEnableClientState(0x8074);
        glBindBuffer(ARRAY, left);
        glVertexPointer(4, 0x1406, 16, 16 as *const u8);
        glColor3f(1., 0., 0.);
        glDrawTransformFeedback(TRI, a);
        glBindBuffer(ARRAY, right);
        glVertexPointer(4, 0x1406, 16, 16 as *const u8);
        glColor3f(0., 1., 0.);
        glDrawTransformFeedbackStreamInstanced(TRI, b, 0, 1);
        glEndQuery(GENERATED);
        check("query_replay", result(q[1]) == 4 && glGetError() == 0);
        glDeleteQueries(2, q.as_ptr());
        glDisableClientState(0x8074);
        static mut PIXELS: [u8; 64 * 64 * 4] = [0; 64 * 64 * 4];
        let frame = &mut *(&raw mut PIXELS);
        glReadPixels(0, 0, 64, 64, RGBA, UBYTE, frame.as_mut_ptr());
        check(
            "replay_colors",
            frame.chunks_exact(4).enumerate().all(|(i, p)| {
                p[..3]
                    == if i % 64 < 32 {
                        [255, 0, 0]
                    } else {
                        [0, 255, 0]
                    }
            }) && glGetError() == 0,
        );
        glBindTransformFeedback(OBJ, a);
        glDeleteTransformFeedbacks(3, names.as_ptr());
        check(
            "replay_deleted",
            integer(CURRENT) == 0
                && glIsTransformFeedback(a) == 0
                && glIsTransformFeedback(b) == 0
                && glGetError() == 0,
        );
        glBindTransformFeedback(OBJ, unused);
        check(
            "replay_unused",
            glGetError() == 0x502 && integer(CURRENT) == 0,
        );
        glDeleteBuffers(4, ids.as_ptr());
        check(
            "replay_release",
            integer(SLOT) == 0 && indexed(SLOT) == 0 && integer(0x8894) == 0 && glGetError() == 0,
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
