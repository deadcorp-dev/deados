//! Capture transformed geometry, check exact records and draw the result.
use super::*;

#[inline(never)]
pub(super) unsafe fn verify(check: &mut impl FnMut(&str, bool)) {
    const TF: u32 = 0x8c8e;
    const INTERLEAVED: u32 = 0x8c8c;
    const SEPARATE: u32 = 0x8c8d;
    const DISCARD: u32 = 0x8c89;
    const GENERATED: u32 = 0x8c87;
    const WRITTEN: u32 = 0x8c88;
    const ARRAY: u32 = 0x8892;
    // SAFETY: all GL procedures use the SDK calling convention. The caller
    // owns the current context. Ranges refer to the live arrays below.
    unsafe {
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
        proc!(glCreateProgram,()->u32);
        proc!(glAttachShader, (u32, u32));
        proc!(glDeleteShader, (u32));
        proc!(glBindAttribLocation, (u32, u32, *const u8));
        proc!(glLinkProgram, (u32));
        proc!(glGetProgramiv, (u32, u32, *mut i32));
        proc!(glUseProgram, (u32));
        proc!(glDeleteProgram, (u32));
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glDeleteBuffers, (i32, *const u32));
        proc!(glBindBuffer, (u32, u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glBindBufferBase, (u32, u32, u32));
        proc!(glBindBufferRange, (u32, u32, u32, isize, isize));
        proc!(glGetBufferSubData, (u32, isize, isize, *mut u8));
        proc!(glGetIntegeri_v, (u32, u32, *mut i32));
        proc!(glEnableVertexAttribArray, (u32));
        proc!(glDisableVertexAttribArray, (u32));
        proc!(glVertexAttribPointer, (u32, i32, u32, u8, i32, *const u8));
        proc!(
            glTransformFeedbackVaryings,
            (u32, i32, *const *const u8, u32)
        );
        proc!(
            glGetTransformFeedbackVarying,
            (u32, u32, i32, *mut i32, *mut i32, *mut u32, *mut u8)
        );
        proc!(glBeginTransformFeedback, (u32));
        proc!(glEndTransformFeedback, ());
        proc!(glGenQueries, (i32, *mut u32));
        proc!(glDeleteQueries, (i32, *const u32));
        proc!(glBeginQuery, (u32, u32));
        proc!(glEndQuery, (u32));
        proc!(glGetQueryObjectuiv, (u32, u32, *mut u32));
        proc!(glDrawArraysInstanced, (u32, i32, i32, i32));
        let p = glCreateProgram();
        let vs = glCreateShader(0x8b31);
        let src=c"#version 140\nin vec2 pos;out vec2 tag;void main(){tag=vec2(float(gl_VertexID),float(gl_InstanceID));gl_Position=vec4(pos*0.5,0.0,1.0);}";
        glShaderSource(vs, 1, &src.as_ptr().cast(), null());
        glCompileShader(vs);
        glAttachShader(p, vs);
        glDeleteShader(vs);
        glBindAttribLocation(p, 0, c"pos".as_ptr().cast());
        let keys = [c"tag".as_ptr().cast(), c"gl_Position".as_ptr().cast()];
        let query = |key| {
            let mut v = -1;
            glGetProgramiv(p, key, &mut v);
            v
        };
        glTransformFeedbackVaryings(p, 2, keys.as_ptr(), INTERLEAVED);
        glLinkProgram(p);
        check(
            "tf_link",
            query(0x8b82) == 1
                && query(0x8c83) == 2
                && query(0x8c7f) == INTERLEAVED as i32
                && query(0x8c76) == 12,
        );
        if query(0x8b82) != 1 {
            ExitProcess(252)
        }
        let mut name = [0u8; 16];
        let (mut length, mut size, mut ty) = (0, 0, 0);
        glGetTransformFeedbackVarying(p, 0, 16, &mut length, &mut size, &mut ty, name.as_mut_ptr());
        check(
            "tf_first",
            length == 3 && &name[..4] == b"tag\0" && size == 1 && ty == 0x8b50,
        );
        glGetTransformFeedbackVarying(p, 1, 6, &mut length, &mut size, &mut ty, name.as_mut_ptr());
        check(
            "tf_second",
            length == 5 && &name[..6] == b"gl_Po\0" && size == 1 && ty == 0x8b52,
        );
        let mut ids = [0; 3];
        let mut queries = [0; 2];
        glGenBuffers(3, ids.as_mut_ptr());
        glGenQueries(2, queries.as_mut_ptr());
        let points = [[-1f32, -1.], [1., -1.], [-1., 1.], [1., 1.]];
        glBindBuffer(ARRAY, ids[0]);
        glBufferData(ARRAY, 32, points.as_ptr().cast(), 0x88e4);
        glVertexAttribPointer(0, 2, 0x1406, 0, 0, null());
        glEnableVertexAttribArray(0);
        glUseProgram(p);
        glBeginTransformFeedback(4);
        check("tf_missing", glGetError() == 0x502);
        let blank = [-17f32; 84];
        let mut read = blank;
        for &id in &ids[1..] {
            glBindBuffer(TF, id);
            glBufferData(TF, 336, blank.as_ptr().cast(), 0x88e8);
        }
        let indexed = |key| {
            let mut v = -1;
            glGetIntegeri_v(key, 0, &mut v);
            v
        };
        glBindBufferRange(TF, 0, ids[1], 16, 288);
        check(
            "tf_range",
            indexed(0x8c8f) == ids[1] as i32
                && indexed(0x8c84) == 16
                && indexed(0x8c85) == 288
                && glGetError() == 0,
        );
        glBindBufferRange(TF, 0, ids[2], 2, 80);
        check(
            "tf_alignment",
            glGetError() == 0x501 && indexed(0x8c84) == 16,
        );
        glClearColor(0., 0., 1., 1.);
        glClear(0x4000);
        glEnable(DISCARD);
        glClearColor(0., 1., 0., 1.);
        glClear(0x4000);
        glBeginQuery(GENERATED, queries[0]);
        glBeginQuery(WRITTEN, queries[1]);
        glBeginTransformFeedback(4);
        check("tf_begin", glIsEnabled(DISCARD) == 1 && glGetError() == 0);
        glBeginTransformFeedback(4);
        check("tf_nested", glGetError() == 0x502);
        glBindBufferBase(TF, 0, ids[2]);
        check(
            "tf_rebind",
            glGetError() == 0x502 && indexed(0x8c8f) == ids[1] as i32,
        );
        glUseProgram(0);
        check("tf_use", glGetError() == 0x502);
        glDrawArrays(1, 0, 2);
        check("tf_mode", glGetError() == 0x502);
        glDrawArraysInstanced(5, 0, 4, 2);
        glEndTransformFeedback();
        glEndQuery(WRITTEN);
        glEndQuery(GENERATED);
        let counts = || {
            let mut pair = [0; 2];
            for i in 0..2 {
                glGetQueryObjectuiv(queries[i], 0x8866, &mut pair[i]);
            }
            pair
        };
        check("tf_counts", counts() == [4, 4] && glGetError() == 0);
        glEndTransformFeedback();
        check("tf_end", glGetError() == 0x502);
        glDisable(DISCARD);
        check("tf_discard", pixel(32, 32)[..3] == [0, 0, 255]);
        glGetBufferSubData(TF, 0, 336, read.as_mut_ptr().cast());
        let mut expected = blank;
        for i in 0..12 {
            let j = [0, 1, 2, 2, 1, 3][i % 6];
            let [x, y] = points[j];
            expected[4 + 6 * i..10 + 6 * i].copy_from_slice(&[
                j as f32,
                (i / 6) as f32,
                x * 0.5,
                y * 0.5,
                0.,
                1.,
            ]);
        }
        check("tf_interleaved", read == expected && glGetError() == 0);
        glUseProgram(0);
        glTransformFeedbackVaryings(p, 2, keys.as_ptr(), SEPARATE);
        check("tf_pending", query(0x8c7f) == INTERLEAVED as i32);
        let fs = glCreateShader(0x8b30);
        let src = c"#version 140\nout vec4 c;void main(){c=vec4(1.,0.,0.,1.);}";
        glShaderSource(fs, 1, &src.as_ptr().cast(), null());
        glCompileShader(fs);
        glAttachShader(p, fs);
        glDeleteShader(fs);
        glLinkProgram(p);
        check(
            "tf_relink",
            query(0x8b82) == 1 && query(0x8c7f) == SEPARATE as i32,
        );
        glUseProgram(p);
        glBindBuffer(TF, ids[1]);
        glBufferData(TF, 336, blank.as_ptr().cast(), 0x88e8);
        glBindBufferBase(TF, 0, ids[1]);
        glBindBufferRange(TF, 1, ids[2], 16, 80);
        glBeginQuery(GENERATED, queries[0]);
        glBeginQuery(WRITTEN, queries[1]);
        glBeginTransformFeedback(4);
        glDrawArrays(5, 0, 4);
        glEndTransformFeedback();
        glEndQuery(GENERATED);
        glEndQuery(WRITTEN);
        check("tf_overflow", counts() == [2, 1] && glGetError() == 0);
        check(
            "tf_concurrent",
            pixel(24, 24)[..3] == [255, 0, 0] && pixel(39, 39)[..3] == [255, 0, 0],
        );
        for i in 0..2 {
            glBindBuffer(TF, ids[i + 1]);
            glGetBufferSubData(TF, 0, 336, read.as_mut_ptr().cast());
            let mut want = blank;
            for j in 0..3 {
                if i == 0 {
                    want[j * 2..j * 2 + 2].copy_from_slice(&[j as f32, 0.]);
                } else {
                    let [x, y] = points[j];
                    want[4 + j * 4..8 + j * 4].copy_from_slice(&[x * 0.5, y * 0.5, 0., 1.]);
                }
            }
            check(
                if i == 0 { "tf_tags" } else { "tf_positions" },
                read == want,
            );
        }
        glBindBufferBase(TF, 0, 0);
        glBindBufferBase(TF, 1, 0);
        glBindBuffer(ARRAY, ids[2]);
        glVertexAttribPointer(0, 2, 0x1406, 0, 16, 16usize as *const u8);
        glClear(0x4000);
        glDrawArrays(4, 0, 3);
        check(
            "tf_replay",
            pixel(28, 28)[..3] == [255, 0, 0]
                && pixel(39, 39)[..3] == [0, 255, 0]
                && glGetError() == 0,
        );
        glUseProgram(0);
        glTransformFeedbackVaryings(p, 2, [keys[0], keys[0]].as_ptr(), INTERLEAVED);
        glLinkProgram(p);
        check("tf_duplicate", query(0x8b82) == 0);
        glTransformFeedbackVaryings(p, 1, &c"absent".as_ptr().cast(), INTERLEAVED);
        glLinkProgram(p);
        check("tf_unknown", query(0x8b82) == 0);
        glDisableVertexAttribArray(0);
        glDeleteBuffers(3, ids.as_ptr());
        glDeleteQueries(2, queries.as_ptr());
        glDeleteProgram(p);
        glClearColor(0., 0., 0., 0.);
        glClear(0x4000);
        check("tf_cleanup", glGetError() == 0);
    }
}
