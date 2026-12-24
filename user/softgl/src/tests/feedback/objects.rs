use super::*;

const TARGET: u32 = 0x8e22;
const ACTIVE: u32 = 0x8e24;
const PAUSED: u32 = 0x8e23;
const BINDING: u32 = 0x8e25;
const SLOT: u32 = 0x8c8f;

fn objects(c: &mut Context) -> [u32; 2] {
    let mut ids = [0; 2];
    c.gen_feedback_objects(2, true, |i, id| ids[i] = id);
    assert!(ids[0] != ids[1] && ids.iter().all(|&id| c.is_feedback_object(id)));
    ids
}

#[test]
fn feedback_object_names_deletion_and_named_ranges_are_independent() {
    let (mut c, _, _) = setup();
    let [a, b] = objects(&mut c);
    let mut reserved = 0;
    c.gen_feedback_objects(1, false, |_, id| reserved = id);
    assert!(!c.is_feedback_object(reserved));
    assert!(!c.is_feedback_object(0));
    c.feedback_buffer(reserved, 0, 1, None);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.bind_feedback_object(TF, reserved);
    assert_eq!(c.take_error(), INVALID_ENUM);
    c.bind_feedback_object(TARGET, reserved);
    assert!(c.is_feedback_object(reserved));
    c.feedback_buffer(a, 0, 1, Some((4, 28)));
    c.feedback_buffer(b, 0, 1, Some((8, 32)));
    assert_eq!(c.query(SLOT).unwrap().0[0], 1);
    assert_eq!(c.indexed_query(SLOT, 0).unwrap().0[0], 0);
    for range in [(-4, 8), (2, 8), (4, 6), (4, 0), (0, -4)] {
        c.feedback_buffer(a, 0, 1, Some(range));
        assert_eq!(c.take_error(), INVALID_VALUE);
    }
    assert_eq!(c.feedback_query(a, 0x8c84, Some(0), true), Some(4));
    assert_eq!(c.feedback_query(b, 0x8c85, Some(0), true), Some(32));
    assert_eq!(c.feedback_query(0, SLOT, Some(0), false), Some(1));
    assert_eq!(c.feedback_query(a, SLOT, Some(4), false), None);
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert_eq!(c.feedback_query(a, SLOT, Some(0), true), None);
    assert_eq!(c.take_error(), INVALID_ENUM);
    c.feedback_buffer(a, 0, 91, None);
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.bind_feedback_object(TARGET, a);
    assert_eq!(c.indexed_query(0x8c85, 0).unwrap().0[0], 28);
    c.delete_feedback_objects(5, |i| [a, b, reserved, a, 0][i]);
    assert_eq!(c.query(BINDING).unwrap().0[0], 0);
    assert_eq!(c.indexed_query(SLOT, 0).unwrap().0[0], 1);
    assert_eq!(c.take_error(), 0);
    c.bind_feedback_object(TARGET, a);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.gen_feedback_objects(-1, false, |_, _| panic!());
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.delete_feedback_objects(-1, |_| panic!());
    assert_eq!(c.take_error(), INVALID_VALUE);
}

#[test]
fn two_paused_captures_pin_the_program_and_resume_separate_offsets() {
    let (mut c, mut s, p) = setup();
    let [a, b] = objects(&mut c);
    for (name, start) in [(a, 0), (b, 12)] {
        c.feedback_buffer(name, 0, 1, Some((start, 12)));
        c.bind_feedback_object(TARGET, name);
        c.begin_feedback(0);
        // SAFETY: vertex ID is the only shader input.
        unsafe { c.draw(&mut s, 0, start as i32, 2, None) };
        c.pause_feedback();
        assert_eq!(c.take_error(), 0);
        c.begin_feedback(0);
        assert_eq!(c.take_error(), INVALID_OPERATION);
        c.bind_indexed_buffers(TF, 0, 1, |_| panic!());
        assert_eq!(c.take_error(), INVALID_OPERATION);
        c.bind_feedback_object(TARGET, 0);
        assert_eq!(c.feedback_query(name, ACTIVE, None, false), Some(1));
        assert_eq!(c.feedback_query(name, PAUSED, None, false), Some(1));
        assert_eq!(c.query(ACTIVE).unwrap().0[0], 0);
    }
    let [free, _] = objects(&mut c);
    c.delete_feedback_objects(2, |i| [free, b][i]);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert!(c.is_feedback_object(free));
    c.feedback_buffer(a, 0, 0, None);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.programs.select(0).unwrap();
    c.programs.delete(p, false).unwrap();
    assert!(c.programs.exists(p, false));
    assert_eq!(c.programs.link(p), Err(INVALID_OPERATION));
    c.bind_feedback_object(TARGET, b);
    c.resume_feedback();
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(c.query(PAUSED).unwrap().0[0], 1);
    c.programs.select(p).unwrap();
    for (name, first) in [(b, 14), (a, 2)] {
        c.bind_feedback_object(TARGET, name);
        c.resume_feedback();
        assert_eq!(c.query(PAUSED).unwrap().0[0], 0);
        // SAFETY: no client arrays enabled.
        unsafe { c.draw(&mut s, 0, first, 1, None) };
        c.pause_feedback();
        c.end_feedback();
        assert_eq!(c.take_error(), 0);
        if name == b {
            assert_eq!(c.programs.link(p), Err(INVALID_OPERATION));
        }
    }
    verify(&mut c, &[0, 1, 2, 12, 13, 14]);
    c.programs.select(0).unwrap();
    assert!(!c.programs.exists(p, false));
}

#[test]
fn replay_uses_only_complete_vertices_from_the_previous_end() {
    let (mut c, mut s, _) = setup();
    let [a, b] = objects(&mut c);
    c.bind_feedback_object(TARGET, a);
    c.feedback_buffer(a, 0, 1, Some((0, 20)));
    // SAFETY: this program consumes only vertex IDs.
    let draw = |c: &mut Context, s: &mut Surface, id, stream, n| unsafe {
        c.draw_feedback(s, 0, id, stream, n);
        c.take_error()
    };
    assert_eq!(draw(&mut c, &mut s, a, 0, 1), INVALID_OPERATION);
    c.begin_feedback(4);
    // SAFETY: one triangle fits. The second must write no partial tail.
    unsafe { c.draw(&mut s, 4, 6, 6, None) };
    c.end_feedback();
    verify(&mut c, &[6, 7, 8]);
    c.feedback_buffer(a, 0, 1, Some((12, 36)));
    c.begin_feedback(0);
    assert_eq!(draw(&mut c, &mut s, a, 0, 2), 0);
    assert_eq!(draw(&mut c, &mut s, a, 1, 2), 0);
    assert_eq!(draw(&mut c, &mut s, a, 4, 1), INVALID_VALUE);
    assert_eq!(draw(&mut c, &mut s, a, 0, -1), INVALID_VALUE);
    assert_eq!(draw(&mut c, &mut s, 0xffff, 0, 0), INVALID_VALUE);
    c.end_feedback();
    verify(&mut c, &[6, 7, 8, 0, 1, 2, 0, 1, 2]);
    c.bind_feedback_object(TARGET, b);
    c.feedback_buffer(b, 0, 1, Some((36, 80)));
    c.begin_feedback(0);
    assert_eq!(draw(&mut c, &mut s, a, 0, 1), 0);
    c.end_feedback();
    verify(&mut c, &[6, 7, 8, 0, 1, 2, 0, 1, 2, 0, 1, 2, 3, 4, 5]);
    c.begin_feedback(0);
    c.end_feedback();
    assert_eq!(draw(&mut c, &mut s, b, 0, 1), 0);
}

#[test]
fn context_retirement_releases_a_paused_program_in_an_unbound_object() {
    let (mut c, _, p) = setup();
    let [a, _] = objects(&mut c);
    c.feedback_buffer(a, 0, 1, None);
    c.bind_feedback_object(TARGET, a);
    c.begin_feedback(0);
    c.pause_feedback();
    c.bind_feedback_object(TARGET, 0);
    c.programs.select(0).unwrap();
    let mut other = Context::new(8, 8);
    // SAFETY: exactly one context owns the shared stores at a time.
    unsafe { c.transfer_shared(&mut other, false) };
    assert!(!other.is_feedback_object(a));
    assert_eq!(other.programs.link(p), Err(INVALID_OPERATION));
    other.programs.delete(p, false).unwrap();
    assert!(other.programs.exists(p, false));
    unsafe { other.transfer_shared(&mut c, false) };
    assert!(c.is_feedback_object(a));
    assert_eq!(c.feedback_query(a, PAUSED, None, false), Some(1));
    unsafe { c.transfer_shared(&mut other, true) };
    drop(c);
    assert!(!other.programs.exists(p, false));
    assert_eq!(other.take_error(), 0);
}
