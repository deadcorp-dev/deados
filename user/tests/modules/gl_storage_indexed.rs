// Single bindings also set the generic target. Multi-bind leaves it alone.
{
    const SSBO: u32 = 0x90d2;
    const COUNTER: u32 = 0x92c0;
    const UBO: u32 = 0x8a11;
    const TF: u32 = 0x8c8e;
    proc!(glBindBufferBase, (u32, u32, u32));
    proc!(glBindBufferRange, (u32, u32, u32, isize, isize));
    proc!(glGetIntegeri_v, (u32, u32, *mut i32));
    proc!(glGetInteger64i_v, (u32, u32, *mut i64));
    let query = |key, index| {
        let mut v = -31;
        glGetInteger64i_v(key, index, &mut v);
        v
    };
    let slot = |key, index| {
        let mut v = -31;
        glGetIntegeri_v(key, index, &mut v);
        v
    };
    let binding = |index| {
        [
            query(0x90d3, index),
            query(0x90d4, index),
            query(0x90d5, index),
        ]
    };
    let count = integer(0x90dd);
    let align = integer(0x90df);
    let counters = integer(0x92dc);
    check(
        "indexed_limits",
        count >= 8 && counters >= 1 && (1..=256).contains(&align) && glGetError() == 0,
    );
    let last = (count.max(1) - 1) as u32;
    check(
        "indexed_initial",
        integer(0x90d3) == 0
            && binding(0) == [0; 3]
            && binding(last) == [0; 3]
            && glGetError() == 0,
    );
    let mut objects = [0; 4];
    glCreateBuffers(3, objects.as_mut_ptr());
    glGenBuffers(1, objects.as_mut_ptr().add(3));
    let [a, b, d, reserved] = objects;
    glBindBufferBase(SSBO, last, a);
    glBufferData(SSBO, 1024, null(), 0x88e8);
    glBufferSubData(SSBO, 11, 8, b"storage!".as_ptr());
    glNamedBufferData(b, 1024, null(), 0x88e8);
    glNamedBufferData(d, 1024, null(), 0x88e8);
    glMemoryBarrier(0x2000 | 0x1000);
    let mut sample = [0; 8];
    glGetNamedBufferSubData(a, 11, 8, sample.as_mut_ptr());
    check(
        "storage_base",
        integer(0x90d3) == a as i32
            && binding(last) == [a as i64, 0, 0]
            && &sample == b"storage!"
            && glGetError() == 0,
    );
    glBindBufferRange(SSBO, 1, b, 256, 57);
    glBindBuffer(SSBO, d);
    check(
        "storage_range",
        integer(0x90d3) == d as i32
            && binding(1) == [b as i64, 256, 57]
            && slot(0x90d3, 1) == b as i32
            && slot(0x90d5, 1) == 57
            && glGetError() == 0,
    );
    glBindBufferRange(SSBO, 1, a, 0, 0);
    check(
        "storage_empty",
        glGetError() == 0x501 && binding(1) == [b as i64, 256, 57],
    );
    glBindBufferRange(SSBO, 1, a, -256, 8);
    let error = glGetError();
    if error == 0 {
        check(
            "storage_unsigned",
            integer(0x90d3) == a as i32 && binding(1) == [a as i64, 0xffff_ff00, 8],
        );
    } else {
        check(
            "storage_negative",
            error == 0x501 && integer(0x90d3) == d as i32 && binding(1) == [b as i64, 256, 57],
        );
    }
    glBindBufferRange(SSBO, 1, b, 256, 57);
    glBindBuffer(SSBO, d);
    if align > 1 {
        glBindBufferRange(SSBO, 1, a, 1, 16);
        check(
            "storage_alignment",
            glGetError() == 0x501 && binding(1) == [b as i64, 256, 57],
        );
    }
    glBindBufferBase(SSBO, last + 1, a);
    check(
        "storage_slot",
        glGetError() == 0x501 && integer(0x90d3) == d as i32,
    );
    check(
        "storage_bad_query",
        query(0x90d4, last + 1) == -31 && glGetError() == 0x501,
    );
    #[cfg(target_pointer_width = "64")]
    {
        glBindBufferRange(SSBO, 2, b, 1 << 34, (1 << 33) + 1);
        let actual = binding(2);
        if actual == [b as i64, 0, 1] {
            check("storage_truncated", glGetError() == 0);
        } else {
            check(
                "storage_wide",
                actual == [b as i64, 1 << 34, (1 << 33) + 1]
                    && slot(0x90d4, 2) == i32::MAX
                    && slot(0x90d5, 2) == i32::MAX
                    && glGetError() == 0,
            );
        }
    }
    glBindBufferRange(SSBO, 2, 0, 0, 0);
    check(
        "storage_detach",
        binding(2) == [0; 3] && integer(0x90d3) == 0 && glGetError() == 0,
    );
    glBindBufferRange(COUNTER, 0, a, 4, 17);
    check(
        "counter_range",
        integer(0x92c1) == a as i32
            && slot(0x92c1, 0) == a as i32
            && query(0x92c2, 0) == 4
            && query(0x92c3, 0) == 17
            && glGetError() == 0,
    );
    glBindBufferRange(COUNTER, 0, b, 2, 8);
    check(
        "counter_alignment",
        glGetError() == 0x501 && slot(0x92c1, 0) == a as i32,
    );

    proc!(glBindBuffersBase, (u32, u32, i32, *const u32));
    proc!(
        glBindBuffersRange,
        (u32, u32, i32, *const u32, *const isize, *const isize)
    );
    glBindBuffer(SSBO, a);
    glBindBuffersBase(SSBO, 0, 3, objects.as_ptr());
    if integer(0x90d3) == d as i32 {
        check("multi_base_last", glGetError() == 0);
    } else {
        check(
            "multi_base_generic",
            integer(0x90d3) == a as i32 && glGetError() == 0,
        );
    }
    glBindBuffer(SSBO, d);
    check(
        "multi_base",
        integer(0x90d3) == d as i32
            && binding(0) == [a as i64, 0, 0]
            && binding(1) == [b as i64, 0, 0]
            && binding(2) == [d as i64, 0, 0]
            && glGetError() == 0,
    );
    glBindBuffersRange(
        SSBO,
        0,
        3,
        [b, a, b].as_ptr(),
        [256, 0, 512].as_ptr(),
        [37, 0, 19].as_ptr(),
    );
    check(
        "multi_bad_size",
        glGetError() == 0x501
            && binding(0) == [b as i64, 256, 37]
            && binding(1) == [b as i64, 0, 0]
            && binding(2) == [b as i64, 512, 19],
    );
    glBindBuffersBase(SSBO, 0, 3, [a, reserved, 0].as_ptr());
    check(
        "multi_reserved",
        glGetError() == 0x502
            && glIsBuffer(reserved) == 0
            && slot(0x90d3, 0) == a as i32
            && slot(0x90d3, 1) == b as i32
            && slot(0x90d3, 2) == 0,
    );
    if integer(0x90d3) == 0 {
        check("multi_generic_cleared", glGetError() == 0);
    } else {
        check(
            "multi_generic",
            integer(0x90d3) == d as i32 && glGetError() == 0,
        );
    }
    glBindBuffer(SSBO, d);
    glBindBuffersBase(SSBO, last, 2, [d, a].as_ptr());
    check(
        "multi_bounds",
        glGetError() == 0x502 && binding(last) == [a as i64, 0, 0],
    );
    glBindBuffersRange(SSBO, 0, 2, null(), null(), null());
    check(
        "multi_clear",
        binding(0) == [0; 3] && binding(1) == [0; 3] && glGetError() == 0,
    );
    if integer(0x90d3) == 0 {
        check("multi_null_cleared", glGetError() == 0);
    } else {
        check(
            "multi_null_generic",
            integer(0x90d3) == d as i32 && glGetError() == 0,
        );
    }
    for (target, key, label) in [
        (COUNTER, 0x92c1, "multi_counter"),
        (UBO, 0x8a28, "multi_uniform"),
        (TF, 0x8c8f, "multi_feedback"),
    ] {
        glBindBuffer(target, d);
        glBindBuffersRange(target, 0, 1, &a, &256, &16);
        check(
            label,
            integer(key) == d as i32 && slot(key, 0) == a as i32 && glGetError() == 0,
        );
    }
    glDeleteBuffers(4, objects.as_ptr());
    check(
        "indexed_delete",
        binding(last) == [0; 3]
            && [0x90d3, 0x92c1, 0x8a28, 0x8c8f]
                .iter()
                .all(|&key| integer(key) == 0 && slot(key, 0) == 0)
            && glGetError() == 0,
    );
}
