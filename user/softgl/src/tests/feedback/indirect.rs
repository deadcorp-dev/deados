use super::*;
use crate::DrawParameters;
use core::ptr::null;

const INDIRECT: u32 = 0x8f3f;
const PARAMETER: u32 = 0x80ee;
const ELEMENT: u32 = 0x8893;

fn upload(c: &mut Context, target: u32, name: u32, data: &[u32]) {
    c.bind_buffer(target, name);
    c.buffer_data(target, size_of_val(data) as isize, 0x88e4, |b| {
        for (dst, word) in b.chunks_exact_mut(4).zip(data) {
            dst.copy_from_slice(&word.to_ne_bytes());
        }
    });
    assert_eq!(c.take_error(), 0);
}

#[test]
fn command_list_checks_the_final_record_before_capture() {
    let (mut c, mut s, _) = setup();
    upload(&mut c, INDIRECT, 2, &[2, 1, 7, 0, 0, 1, 1, 3, 0]);
    upload(&mut c, PARAMETER, 3, &[0, 3, u32::MAX]);
    c.begin_feedback(0);
    // SAFETY: all inputs are bound buffers, with no enabled client attributes.
    for (ptr, offset, limit, stride, expected) in [
        (0, None, 2, 24, INVALID_OPERATION),
        (2, None, 1, 0, INVALID_OPERATION),
        (usize::MAX - 3, None, 1, 0, INVALID_OPERATION),
        (0, None, i32::MAX, i32::MAX - 3, INVALID_OPERATION),
        (0, None, 1, -4, INVALID_VALUE),
        (0, Some(-4), 1, 0, INVALID_OPERATION),
        (0, Some(2), 1, 0, INVALID_VALUE),
        (0, Some(8), 1, 0, INVALID_VALUE),
        (0, Some(0), 2, 20, 0),
        (0, Some(4), 2, 20, 0),
    ] {
        unsafe { c.draw_indirect(&mut s, 0, None, ptr as *const u8, offset, limit, stride) };
        assert_eq!(c.take_error(), expected);
    }
    c.end_feedback();
    verify(&mut c, &[7, 8, 3]);
}

#[test]
fn cannot_source_commands_from_mapped_or_captured_buffers() {
    let (mut c, mut s, _) = setup();
    upload(&mut c, INDIRECT, 2, &[1, 1, 6, 0]);
    upload(&mut c, PARAMETER, 3, &[1]);
    let draw = |c: &mut Context, s: &mut Surface| {
        // SAFETY: both commands and count come from bound buffers.
        unsafe { c.draw_indirect(s, 0, None, null(), Some(0), 1, 0) };
        c.take_error()
    };
    c.begin_feedback(0);
    for (target, name) in [(INDIRECT, 2), (PARAMETER, 3)] {
        c.bind_buffer(target, 1);
        assert_eq!(draw(&mut c, &mut s), INVALID_OPERATION);
        c.bind_buffer(target, name);
        assert!(!c.map_buffer(target, 0x88b8).is_null());
        assert_eq!(draw(&mut c, &mut s), INVALID_OPERATION);
        assert!(c.unmap_buffer(target));
    }
    assert_eq!(draw(&mut c, &mut s), 0);
    c.end_feedback();
    verify(&mut c, &[6]);
    c.bind_buffer(INDIRECT, 3);
    c.delete_buffer(3);
    assert_eq!(c.query(0x80ef).unwrap().0[0], 0);
    assert_eq!(c.query(0x8f43).unwrap().0[0], 0);
}

#[test]
fn indexed_indirect_uses_element_units_signed_bases_and_wrapping() {
    let (mut c, mut s, _) = setup();
    upload(&mut c, ELEMENT, 2, &[99, 6, 9, u32::MAX]);
    let commands = [
        [2u32, 2, 1, (-4i32) as u32, 0],
        [0, u32::MAX, u32::MAX, 0, 0],
        [u32::MAX, 0, u32::MAX, 0, 0],
        [1, 1, 3, 2, 0],
    ];
    c.begin_feedback(0);
    // SAFETY: four client records and no client attributes. Elements
    // are read only through the bound element store.
    unsafe {
        c.draw_indirect(
            &mut s,
            0,
            Some(0x1405),
            commands.as_ptr().cast(),
            None,
            4,
            0,
        )
    };
    assert_eq!(c.take_error(), 0);
    for command in [
        [1u32, 1, 1, (-7i32) as u32, 0],
        [1, 1, u32::MAX, 0, 0],
        [u32::MAX, 1, 0, 0, 0],
    ] {
        unsafe { c.draw_indirect(&mut s, 0, Some(0x1405), command.as_ptr().cast(), None, 1, 0) };
        assert_eq!(c.take_error(), INVALID_OPERATION);
    }
    c.end_feedback();
    verify(&mut c, &[2, 5, 2, 5, 1]);
}

#[test]
fn fixed_restart_precedes_promotion_and_ignores_nonindexed_draws() {
    let (mut c, mut s, _) = setup();
    c.submit(&mut s, Enable(0x8f9d, true));
    c.submit(&mut s, RestartIndex(1));
    c.submit(&mut s, Enable(0x8d69, true));
    let indices = [1u8, 255, 2];
    let params = DrawParameters {
        base_vertex: 3,
        ..Default::default()
    };
    c.begin_feedback(0);
    // SAFETY: only gl_VertexID is consumed, so promoted indices require
    // no corresponding attribute storage.
    unsafe {
        c.draw_with(&mut s, 0, 0, 3, Some((0x1401, indices.as_ptr())), params);
        c.draw(&mut s, 0, 0, 3, None);
        c.submit(&mut s, Enable(0x8d69, false));
        c.draw_with(&mut s, 0, 0, 3, Some((0x1401, indices.as_ptr())), params);
    }
    c.end_feedback();
    let mut actual = [0f32; 7];
    c.buffer_sub_data(TF, 0, 28, |b| {
        for (dst, word) in actual.iter_mut().zip(b.chunks_exact(4)) {
            *dst = f32::from_ne_bytes(word.try_into().unwrap());
        }
    });
    assert_eq!(actual, [4., 5., 0., 1., 2., 258., 5.]);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn persistent_indirect_stream_and_count_feed_mapped_feedback() {
    let (mut c, mut s, _) = setup();
    c.buffer_storage(TF, 16, 0x41, |b| b.fill(0xff));
    let out = c.map_buffer_range(TF, 0, 16, 0x41);
    assert!(!out.is_null());
    for (target, name, size) in [(INDIRECT, 2, 32), (PARAMETER, 3, 4)] {
        c.bind_buffer(target, name);
        c.buffer_storage(target, size, 0xc2, |b| b.fill(0));
        let p = c.map_buffer_range(target, 0, size, 0xc2);
        assert!(!p.is_null());
        let words: &[u32] = if target == INDIRECT {
            &[2, 1, 7, 0, 1, 1, 12, 0]
        } else {
            &[2]
        };
        // SAFETY: the live coherent mapping covers each complete input.
        unsafe { core::ptr::copy_nonoverlapping(words.as_ptr().cast(), p, size as usize) };
    }
    c.begin_feedback(0);
    // SAFETY: commands and their count are distinct from the capture
    // store. The vertex shader consumes only the synthesized vertex ID.
    unsafe { c.draw_indirect(&mut s, 0, None, null(), Some(0), 2, 0) };
    c.end_feedback();
    c.memory_barrier(0x4000);
    assert_eq!(c.take_error(), 0);
    // SAFETY: synchronous capture is complete. Read the mapping before
    // releasing it, including the final untouched guard word.
    let bytes = unsafe { out.cast::<[u32; 4]>().read_unaligned() };
    assert_eq!(
        bytes,
        [7f32.to_bits(), 8f32.to_bits(), 12f32.to_bits(), u32::MAX]
    );
    for target in [TF, INDIRECT, PARAMETER] {
        assert!(c.unmap_buffer(target));
    }
}

#[test]
fn conditional_draws_validate_arguments_without_producing_vertices() {
    use crate::Command::*;
    let (mut c, mut s, _) = setup();
    upload(&mut c, INDIRECT, 2, &[2, 1, 7, 0]);
    upload(&mut c, ELEMENT, 3, &[5]);
    c.begin_query(0x8914, 1);
    c.end_query(0x8914);
    c.begin_feedback(0);
    c.submit(&mut s, BeginConditionalRender(1, 0x8e13));
    // SAFETY: the program uses vertex IDs and both stores have checked ranges.
    unsafe {
        c.draw(&mut s, 0, 7, 2, None);
        c.draw(&mut s, 0, 0, 1, Some((0x1405, null())));
        c.draw_indirect(&mut s, 0, None, null(), None, 1, 0);
        assert_eq!(c.take_error(), 0);
        c.draw_indirect(&mut s, 0, None, null(), None, 2, 0);
        assert_eq!(c.take_error(), INVALID_OPERATION);
        c.draw(&mut s, 0, 0, 2, Some((0x1405, null())));
        assert_eq!(c.take_error(), INVALID_OPERATION);
        c.submit(&mut s, EndConditionalRender);
        c.draw_indirect(&mut s, 0, None, null(), None, 1, 0);
    }
    c.end_feedback();
    verify(&mut c, &[7, 8]);
}
