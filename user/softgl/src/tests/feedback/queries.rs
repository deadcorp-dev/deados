use super::*;

#[test]
fn deleted_active_name_can_be_reused_before_end() {
    let (mut c, mut s, _) = setup();
    c.begin_query(GENERATED, 1);
    c.delete_queries(1, |_| 1);
    assert_eq!(c.take_error(), 0);
    assert!(!c.is_query(1));
    assert_eq!(c.query_info(GENERATED, 0x8865), Some(1));
    c.gen_queries(1, |_, name| assert_eq!(name, 1));
    c.begin_query(WRITTEN, 1);
    c.begin_feedback(0);
    // SAFETY: vertex ID is the only input to this program.
    unsafe { c.draw(&mut s, 0, 0, 3, None) };
    c.end_feedback();
    c.end_query(WRITTEN);
    unsafe { c.draw(&mut s, 0, 0, 4, None) };
    c.end_query(GENERATED);
    assert_eq!(c.query_result(1, 0x8866), Some(3));
    assert_eq!(c.take_error(), 0);
}

const OVERFLOW: u32 = 0x82ec;
const STREAM_OVERFLOW: u32 = 0x82ed;
const CURRENT: u32 = 0x8865;
const RESULT: u32 = 0x8866;

#[test]
fn indexed_query_names_track_the_target_across_streams() {
    let (mut c, _, _) = setup();
    c.create_queries(0xdead, 1, |_, _| panic!());
    assert_eq!(c.take_error(), INVALID_ENUM);
    c.create_queries(GENERATED, -1, |_, _| panic!());
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.create_queries(GENERATED, 4, |i, id| assert_eq!(id, i as u32 + 1));
    for i in 0..4 {
        let id = i + 1;
        assert!(c.is_query(id));
        assert_eq!(c.query_result(id, 0x82ea), Some(GENERATED));
        assert_eq!(c.query_result(id, 0x8867), Some(1));
        assert_eq!(c.query_result(id, 0x9194), Some(0));
        c.begin_query_indexed(GENERATED, i, id);
        assert_eq!(c.query_info_indexed(GENERATED, i, CURRENT), Some(id));
        assert_eq!(c.query_result(id, RESULT), None);
        assert_eq!(c.take_error(), INVALID_OPERATION);
        if i < 3 {
            c.begin_query_indexed(GENERATED, i + 1, id);
            assert_eq!(c.take_error(), INVALID_OPERATION);
        }
    }
    for (t, idx) in [
        (OVERFLOW, 1),
        (STREAM_OVERFLOW, 4),
        (WRITTEN, 4),
        (GENERATED, u32::MAX),
        (0x8914, 1),
    ] {
        c.begin_query_indexed(t, idx, 8);
        assert_eq!(c.take_error(), INVALID_VALUE);
        assert_eq!(c.query_info_indexed(t, idx, CURRENT), None);
        assert_eq!(c.take_error(), INVALID_VALUE);
        c.end_query_indexed(t, idx);
        assert_eq!(c.take_error(), INVALID_VALUE);
    }
    assert!(!c.is_query(8));
    for i in (0..4).rev() {
        assert_eq!(c.query_info_indexed(GENERATED, i, CURRENT), Some(i + 1));
        c.end_query_indexed(GENERATED, i);
        assert_eq!(c.query_result(i + 1, RESULT), Some(0));
    }
    c.begin_query(WRITTEN, 4);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.begin_query(GENERATED, 4);
    c.end_query_indexed(GENERATED, 0);
    c.end_query(GENERATED);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(c.query_info(GENERATED, CURRENT), Some(0));
}

#[test]
fn quad_overflow_commits_one_triangle_and_stays_set_until_the_next_query() {
    let (mut c, mut s, _) = setup();
    c.bind_indexed_buffer(TF, 0, 1, Some((0, 20)));
    c.begin_query(OVERFLOW, 1);
    c.begin_query(STREAM_OVERFLOW, 2);
    c.begin_query_indexed(STREAM_OVERFLOW, 1, 3);
    c.begin_query(WRITTEN, 4);
    c.begin_query(GENERATED, 5);
    c.begin_query_indexed(WRITTEN, 1, 6);
    c.begin_query_indexed(GENERATED, 1, 7);
    c.begin_feedback(4);
    // SAFETY: this program consumes only the vertex ID.
    unsafe { c.draw(&mut s, 7, 0, 4, None) }
    c.end_feedback();
    verify(&mut c, &[0, 1, 2]);
    c.end_query(STREAM_OVERFLOW);
    assert_eq!(c.query_result(2, RESULT), Some(1));
    c.begin_query(STREAM_OVERFLOW, 2);
    c.begin_feedback(4);
    // SAFETY: replay reads only vertex IDs. One complete triangle
    // fits in the five-record range and the following pair is incomplete.
    unsafe {
        c.draw_feedback(&mut s, 4, 0, 0, 1);
        c.draw(&mut s, 4, 0, 2, None);
    }
    c.pause_feedback();
    unsafe { c.draw(&mut s, 4, 0, 6, None) }
    c.end_feedback();
    for (target, index, id, expected) in [
        (OVERFLOW, 0, 1, 1),
        (STREAM_OVERFLOW, 0, 2, 0),
        (STREAM_OVERFLOW, 1, 3, 0),
        (WRITTEN, 0, 4, 2),
        (GENERATED, 0, 5, 5),
        (WRITTEN, 1, 6, 0),
        (GENERATED, 1, 7, 0),
    ] {
        c.end_query_indexed(target, index);
        assert_eq!(
            c.query_result(id, RESULT),
            Some(expected),
            "{target:x} index {index}"
        );
    }
    verify(&mut c, &[0, 1, 2]);
}

#[test]
fn boolean_occlusion_shares_the_counter_and_reports_one_for_many_samples() {
    const ANY: u32 = 0x8c2f;
    const CONSERVATIVE: u32 = 0x8d6a;
    let (mut c, mut s) = target();
    for t in [ANY, CONSERVATIVE, ANY] {
        c.begin_query(t, 4);
        c.begin_query(0x8914, 5);
        assert_eq!(c.take_error(), INVALID_OPERATION);
        assert_eq!(c.query_info(0x8914, CURRENT), Some(0));
        c.end_query(0x8914);
        assert_eq!(c.take_error(), INVALID_OPERATION);
        assert_eq!(c.query_info(t, CURRENT), Some(4));
        triangle(&mut c, &mut s, 0., [1.; 3]);
        c.end_query(t);
        assert_eq!(c.query_result(4, RESULT), Some(1));
        c.begin_query(t, 4);
        c.end_query(t);
        assert_eq!(c.query_result(4, RESULT), Some(0));
        assert_eq!(c.take_error(), 0);
    }
    c.begin_query(0x8914, 4);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.begin_query(0x8914, 5);
    triangle(&mut c, &mut s, 0., [1.; 3]);
    c.end_query(0x8914);
    assert_eq!(c.query_result(5, RESULT), Some(128));
    assert_eq!(c.take_error(), 0);
}
