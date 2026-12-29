use super::*;

const SAMPLES: u32 = 0x8914;
const WAIT: u32 = 0x8e13;
const INVERTED: u32 = 0x8e17;

#[test]
fn conditional_errors_preserve_the_predicate_and_check_the_query_type() {
    let (mut c, mut s) = target();
    c.gen_queries(1, |_, id| assert_eq!(id, 1));
    for id in [0, 1, 2] {
        c.submit(&mut s, BeginConditionalRender(id, WAIT));
        assert_eq!(c.take_error(), INVALID_VALUE);
    }
    c.submit(&mut s, EndConditionalRender);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.begin_query(SAMPLES, 1);
    c.submit(&mut s, BeginConditionalRender(1, WAIT));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.end_query(SAMPLES);
    c.submit(&mut s, BeginConditionalRender(1, WAIT - 1));
    assert_eq!(c.take_error(), INVALID_ENUM);
    for target in [0x8c87, 0x8c88] {
        c.begin_query(target, target);
        c.end_query(target);
        c.submit(&mut s, BeginConditionalRender(target, WAIT));
        assert_eq!(c.take_error(), INVALID_OPERATION);
    }
    c.submit(&mut s, BeginConditionalRender(1, WAIT));
    c.submit(&mut s, BeginConditionalRender(1, INVERTED));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.submit(&mut s, Begin(0));
    c.submit(&mut s, EndConditionalRender);
    c.submit(&mut s, End);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.submit(&mut s, Clear(4));
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.delete_queries(1, |_| 1);
    c.begin_query(0x8c87, 1);
    triangle(&mut c, &mut s, 0., [1.; 3]);
    c.end_query(0x8c87);
    assert_eq!(c.query_result(1, 0x8866), Some(0));
    c.submit(&mut s, EndConditionalRender);
    assert_eq!(c.take_error(), 0);
    assert!(s.pixels().iter().all(|&p| p == 0));
}

#[test]
fn conditional_clear_uses_available_results_including_inversion_and_regional_modes() {
    let (mut c, mut s) = target();
    for target in [SAMPLES, 0x8c2f, 0x8d6a, 0x82ec, 0x82ed] {
        for mode in WAIT..=INVERTED + 3 {
            for hit in [false, true] {
                c.begin_query(target, target);
                if hit {
                    if matches!(target, 0x82ec | 0x82ed) {
                        c.queries.captured(false);
                    } else {
                        c.queries.pass();
                    }
                }
                c.end_query(target);
                for cmd in [
                    ClearColor([0.; 3]),
                    Clear(0x4000),
                    BeginConditionalRender(target, mode),
                    ClearColor([1.; 3]),
                    Clear(0x4000),
                    EndConditionalRender,
                ] {
                    c.submit(&mut s, cmd);
                }
                assert_eq!(c.take_error(), 0);
                assert_eq!(
                    s.pixels()[0],
                    if hit ^ (mode >= INVERTED) {
                        0xffffff
                    } else {
                        0
                    }
                );
                assert_eq!(c.clear, [1., 1., 1., 0.]);
            }
        }
    }
}

#[test]
fn conditional_replay_resolves_at_call_time_and_does_not_fetch_discarded_pixels() {
    let (mut c, mut s) = target();
    c.new_list(1, 0x1300);
    c.submit(&mut s, BeginConditionalRender(1, WAIT));
    triangle(&mut c, &mut s, 0., [1., 0., 0.]);
    c.submit(&mut s, EndConditionalRender);
    c.end_list();
    c.begin_query(SAMPLES, 1);
    c.end_query(SAMPLES);
    c.submit(&mut s, Call(1));
    assert_eq!(s.pixels()[8 * 16 + 8], 0);
    c.submit(&mut s, BeginConditionalRender(1, WAIT));
    c.draw_pixels(&mut s, [1, 1], |_, _| -> [f32; 4] { panic!("discarded") });
    c.new_list(2, 0x1300);
    c.submit(&mut s, ClearBuffer(0x1800, 0, [0., 1., 0., 1.]));
    c.end_list();
    c.submit(&mut s, EndConditionalRender);
    c.submit(&mut s, Call(2));
    assert_eq!(s.pixels()[8 * 16 + 8], 0xff00);
    c.begin_query(SAMPLES, 1);
    triangle(&mut c, &mut s, 0., [0., 0., 1.]);
    c.end_query(SAMPLES);
    c.submit(&mut s, Call(1));
    assert_eq!(s.pixels()[8 * 16 + 8], 0xff0000);
    assert_eq!(c.take_error(), 0);
}
