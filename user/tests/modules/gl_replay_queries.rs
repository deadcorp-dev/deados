//! Indexed primitive queries and compatibility-mode vertex capture.
use super::*;

#[inline(never)]
pub(super) unsafe fn verify(check: &mut impl FnMut(&str, bool), buffer: u32, streams: u32) {
    const TF: u32 = 0x8c8e;
    const GENERATED: u32 = 0x8c87;
    const WRITTEN: u32 = 0x8c88;
    const OVERFLOW: u32 = 0x82ec;
    const STREAM_OVERFLOW: u32 = 0x82ed;
    const ANY: u32 = 0x8c2f;
    const CONSERVATIVE: u32 = 0x8d6a;
    const CURRENT: u32 = 0x8865;
    const RESULT: u32 = 0x8866;
    const BITS: u32 = 0x8864;
    // SAFETY: the caller keeps the vertex program, discard state, default
    // feedback object and twelve input positions live through all draws.
    unsafe {
        macro_rules! proc {
            ($name:ident, $($sig:tt)+)=>{
                let address=wglGetProcAddress(concat!(stringify!($name),"\0").as_ptr());
                if address<4||address==usize::MAX{check(stringify!($name),false);ExitProcess(253)}
                #[allow(non_snake_case)]
                let $name=core::mem::transmute::<usize,unsafe extern "system" fn $($sig)+>(address);
            }
        }
        proc!(glBeginQueryIndexed, (u32, u32, u32));
        proc!(glEndQueryIndexed, (u32, u32));
        proc!(glGetQueryIndexediv, (u32, u32, u32, *mut i32));
        proc!(glGetQueryObjecti64v, (u32, u32, *mut i64));
        proc!(glGetQueryObjectui64v, (u32, u32, *mut u64));
        proc!(glGetQueryObjectuiv, (u32, u32, *mut u32));
        proc!(glBeginQuery, (u32, u32));
        proc!(glEndQuery, (u32));
        proc!(glIsQuery,(u32)->u8);
        proc!(glCreateQueries, (u32, i32, *mut u32));
        proc!(glGenQueries, (i32, *mut u32));
        proc!(glDeleteQueries, (i32, *const u32));
        proc!(glBeginTransformFeedback, (u32));
        proc!(glPauseTransformFeedback, ());
        proc!(glResumeTransformFeedback, ());
        proc!(glEndTransformFeedback, ());
        proc!(glDrawTransformFeedback, (u32, u32));
        proc!(glBindBufferRange, (u32, u32, u32, isize, isize));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glGetBufferSubData, (u32, isize, isize, *mut u8));

        let info = |target, index, name| {
            let mut out = -1;
            glGetQueryIndexediv(target, index, name, &mut out);
            out
        };
        let get = |id, key| {
            let mut out = u32::MAX;
            glGetQueryObjectuiv(id, key, &mut out);
            out
        };
        let result = |id| {
            let mut out = u64::MAX;
            glGetQueryObjectui64v(id, RESULT, &mut out);
            out
        };
        let mut ids = [0; 10];
        glCreateQueries(GENERATED, 2, ids.as_mut_ptr());
        glGenQueries(8, ids[2..].as_mut_ptr());
        let [gen0, gen1, w0, w1, all, ov0, ov1, any, other, deleted] = ids;
        check(
            "query_creation",
            glIsQuery(gen0) == 1
                && glIsQuery(w0) == 0
                && get(gen1, 0x82ea) == GENERATED
                && get(gen0, 0x8867) == 1
                && result(gen0) == 0
                && glGetError() == 0,
        );
        check(
            "query_precision",
            info(GENERATED, 0, BITS) >= 32
                && info(WRITTEN, 1, BITS) >= 32
                && info(OVERFLOW, 0, BITS) > 0
                && info(STREAM_OVERFLOW, 1, BITS) > 0
                && glGetError() == 0,
        );
        glBeginQueryIndexed(WRITTEN, 1, gen1);
        check("query_target_mismatch", glGetError() == 0x502);
        glBeginQueryIndexed(GENERATED, streams, gen0);
        check("query_begin_limit", glGetError() == 0x501);
        glEndQueryIndexed(OVERFLOW, 1);
        check("query_end_limit", glGetError() == 0x501);
        let invalid = info(STREAM_OVERFLOW, streams, CURRENT);
        check("query_info_limit", glGetError() == 0x501 && invalid == -1);
        glBeginQueryIndexed(ANY, 0, any);
        glBeginQuery(0x8914, other);
        check("query_occlusion_conflict", glGetError() == 0x502);
        glDrawArrays(4, 0, 3);
        glEndQuery(ANY);
        check("query_discard", result(any) == 0 && glGetError() == 0);
        glBeginQuery(CONSERVATIVE, any);
        let error = glGetError();
        if error == 0 {
            glEndQueryIndexed(CONSERVATIVE, 0);
        }
        check(
            if error == 0x502 {
                "query_boolean_locked"
            } else {
                "query_boolean_reuse"
            },
            matches!(error, 0 | 0x502) && result(any) == 0 && glGetError() == 0,
        );
        glBeginQuery(CONSERVATIVE, other);
        glEndQueryIndexed(CONSERVATIVE, 0);
        check(
            "query_conservative",
            result(other) == 0 && glGetError() == 0,
        );

        glBeginQueryIndexed(GENERATED, 1, deleted);
        glDeleteQueries(1, &deleted);
        check(
            "query_delete_active",
            glGetError() == 0
                && glIsQuery(deleted) == 0
                && info(GENERATED, 1, CURRENT) == deleted as i32
                && glGetError() == 0,
        );
        glBeginQuery(WRITTEN, deleted);
        glEndQuery(WRITTEN);
        glEndQueryIndexed(GENERATED, 1);
        check(
            "query_reused",
            glGetError() == 0
                && glIsQuery(deleted) == 1
                && get(deleted, 0x82ea) == WRITTEN
                && glGetError() == 0,
        );

        let blank = [-13f32; 56];
        glBufferData(TF, 224, blank.as_ptr().cast(), 0x88e8);
        glBindBufferRange(TF, 0, buffer, 16, 80);
        glBeginQuery(GENERATED, gen0);
        glBeginQueryIndexed(GENERATED, 1, gen0);
        let error = glGetError();
        let second = info(GENERATED, 1, CURRENT);
        if error == 0 {
            glEndQueryIndexed(GENERATED, 1);
        }
        glEndQuery(GENERATED);
        check(
            if error == 0 {
                "query_double_active"
            } else {
                "query_active_twice"
            },
            ((error == 0 && second == gen0 as i32) || (error == 0x502 && second == 0))
                && glGetError() == 0,
        );
        glBeginQuery(GENERATED, gen0);
        glBeginQueryIndexed(GENERATED, 1, gen1);
        glBeginQueryIndexed(WRITTEN, 0, w0);
        glBeginQueryIndexed(WRITTEN, 1, w1);
        glBeginQuery(OVERFLOW, all);
        glBeginQueryIndexed(STREAM_OVERFLOW, 0, ov0);
        glBeginQueryIndexed(STREAM_OVERFLOW, 1, ov1);
        check(
            "query_current",
            info(GENERATED, 0, CURRENT) == gen0 as i32
                && info(GENERATED, 1, CURRENT) == gen1 as i32
                && info(WRITTEN, 1, CURRENT) == w1 as i32
                && glGetError() == 0,
        );
        let mut signed = -1i64;
        glGetQueryObjecti64v(w1, RESULT, &mut signed);
        check("query_active_read", glGetError() == 0x502 && signed == -1);
        glBeginTransformFeedback(4);
        glDrawArrays(4, 0, 6);
        glEndTransformFeedback();
        glEndQueryIndexed(STREAM_OVERFLOW, 1);
        glEndQuery(STREAM_OVERFLOW);
        glEndQuery(OVERFLOW);
        glEndQueryIndexed(WRITTEN, 1);
        glEndQuery(WRITTEN);
        glEndQueryIndexed(GENERATED, 1);
        glEndQueryIndexed(GENERATED, 0);
        check(
            "query_stream_zero",
            result(gen0) == 2 && result(w0) == 1 && glGetError() == 0,
        );
        check(
            "query_stream_one",
            result(gen1) == 0 && result(w1) == 0 && glGetError() == 0,
        );
        check(
            "query_overflow",
            result(all) == 1 && result(ov0) == 1 && result(ov1) == 0 && glGetError() == 0,
        );
        glGetQueryObjecti64v(gen0, 0x9194, &mut signed);
        check(
            "query_nowait",
            signed == 2 && info(GENERATED, 1, CURRENT) == 0 && glGetError() == 0,
        );
        let mut data = [0f32; 56];
        glGetBufferSubData(TF, 0, 224, data.as_mut_ptr().cast());
        check(
            "query_boundary",
            data[..4] == blank[..4]
                && data[4..16] == [-1., -1., 0., 1., 0., -1., 0., 1., 0., 1., 0., 1.]
                && data[16..] == blank[16..]
                && glGetError() == 0,
        );

        glBeginQueryIndexed(GENERATED, 0, gen1);
        glBeginQuery(OVERFLOW, all);
        glBeginQuery(STREAM_OVERFLOW, ov0);
        glBeginTransformFeedback(4);
        glDrawTransformFeedback(4, 0);
        glPauseTransformFeedback();
        glDrawArrays(4, 0, 6);
        glResumeTransformFeedback();
        glDrawArrays(4, 0, 2);
        glEndTransformFeedback();
        glEndQuery(STREAM_OVERFLOW);
        glEndQuery(OVERFLOW);
        glEndQuery(GENERATED);
        let paused = result(all);
        check(
            if paused == 1 {
                "query_paused_overflow"
            } else {
                "query_paused"
            },
            paused <= 1 && result(ov0) == paused && result(gen1) == 3 && glGetError() == 0,
        );
        glBeginQuery(OVERFLOW, all);
        glBeginQueryIndexed(STREAM_OVERFLOW, 0, ov0);
        glBeginTransformFeedback(4);
        glDrawArrays(4, 0, 3);
        glDrawArrays(4, 0, 2);
        glEndTransformFeedback();
        glEndQuery(OVERFLOW);
        glEndQuery(STREAM_OVERFLOW);
        check(
            "query_incomplete",
            result(all) == 0 && result(ov0) == 0 && glGetError() == 0,
        );

        // A strip contains the first four vertices of each square in
        // bottom/top pairs. A polygon instead uses counterclockwise order.
        let strip = [
            [-1f32, -1.],
            [-1., 1.],
            [0., -1.],
            [0., 1.],
            [1., -1.],
            [1., 1.],
        ];
        let polygon = [
            [-1f32, -1.],
            [1., -1.],
            [1., 1.],
            [-1., 1.],
            [0., 0.],
            [0., 0.],
        ];
        glBindBufferRange(TF, 0, buffer, 16, 192);
        for (mode, n, label) in [
            (7, 4, "query_quads"),
            (8, 6, "query_strip"),
            (9, 4, "query_polygon"),
        ] {
            let input = if mode == 8 { &strip } else { &polygon };
            glBufferData(0x8892, 48, input.as_ptr().cast(), 0x88e4);
            glBufferData(TF, 224, blank.as_ptr().cast(), 0x88e8);
            glBeginQuery(WRITTEN, w0);
            glBeginQuery(OVERFLOW, all);
            glBeginTransformFeedback(4);
            glDrawArrays(mode, 0, n);
            glEndTransformFeedback();
            glEndQuery(OVERFLOW);
            glEndQuery(WRITTEN);
            let triangles = if mode == 8 { 4 } else { 2 };
            glGetBufferSubData(TF, 0, 224, data.as_mut_ptr().cast());
            let end = 4 + triangles * 12;
            // Each triangle spans half a square. Do not prescribe a diagonal.
            let mut halves = [0; 2];
            let valid = data[4..end].chunks_exact(12).all(|t| {
                let area = (t[4] - t[0]) * (t[9] - t[1]) - (t[5] - t[1]) * (t[8] - t[0]);
                halves[usize::from(t[0] + t[4] + t[8] > 0.)] += 1;
                area.abs() == (if mode == 8 { 2. } else { 4. })
                    && t.chunks_exact(4).all(|v| {
                        v[2] == 0. && v[3] == 1. && input[..n as usize].contains(&[v[0], v[1]])
                    })
            });
            check(
                label,
                result(w0) == triangles as u64
                    && result(all) == 0
                    && valid
                    && (mode != 8 || halves == [2, 2])
                    && data[..4] == blank[..4]
                    && data[end..] == blank[end..]
                    && glGetError() == 0,
            );
        }
        glDeleteQueries(ids.len() as i32, ids.as_ptr());
        check(
            "query_cleanup",
            ids.iter().all(|&id| glIsQuery(id) == 0) && glGetError() == 0,
        );
    }
}
