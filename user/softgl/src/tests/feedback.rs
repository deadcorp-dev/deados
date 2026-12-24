use super::*;
mod indirect;
mod objects;
mod queries;
const TF: u32 = 0x8c8e;
const GENERATED: u32 = 0x8c87;
const WRITTEN: u32 = 0x8c88;

fn setup() -> (Context, Surface, u32) {
    let (mut c, mut s) = target();
    let p = &mut c.programs;
    let id = p.create(None).unwrap();
    let vs = p.create(Some(0x8b31)).unwrap();
    p.source(vs,b"#version 140\nout float tag;void main(){tag=float(gl_VertexID);gl_Position=vec4(3.,4.,5.,1.);}".to_vec()).unwrap();
    p.compile(vs).unwrap();
    p.attach(id, vs, true).unwrap();
    p.delete(vs, true).unwrap();
    p.feedback_varyings(id, 1, 0x8c8c, |_| Ok("tag")).unwrap();
    p.link(id).unwrap();
    p.select(id).unwrap();
    c.bind_buffer(TF, 1);
    c.buffer_data(TF, 128, 0x88e8, |b| b.fill(0xff));
    c.bind_indexed_buffer(TF, 0, 1, None);
    c.submit(&mut s, Enable(0x8c89, true));
    (c, s, id)
}
fn verify(c: &mut Context, expected: &[u8]) {
    c.buffer_sub_data(TF, 0, 128, |b| {
        for (i, word) in b.chunks_exact(4).enumerate() {
            let value = expected.get(i).map_or(u32::MAX, |&i| (i as f32).to_bits());
            assert_eq!(word, value.to_le_bytes(), "{i}");
        }
    });
    assert_eq!(c.take_error(), 0);
}

#[test]
fn feedback_assembly_precedes_clipping_and_preserves_partial_tail() {
    for (capture, mode, count, expected) in [
        (0, 0, 3, &[0, 1, 2][..]),
        (1, 1, 5, &[0, 1, 2, 3]),
        (1, 2, 1, &[]),
        (1, 2, 3, &[0, 1, 1, 2, 2, 0]),
        (1, 3, 4, &[0, 1, 1, 2, 2, 3]),
        (4, 4, 5, &[0, 1, 2]),
        (4, 5, 5, &[0, 1, 2, 2, 1, 3, 2, 3, 4]),
        (4, 6, 5, &[0, 1, 2, 0, 2, 3, 0, 3, 4]),
        (4, 7, 3, &[]),
        (4, 7, 7, &[0, 1, 2, 0, 2, 3]),
        (4, 8, 7, &[0, 1, 3, 0, 3, 2, 2, 3, 5, 2, 5, 4]),
        (4, 9, 5, &[0, 1, 2, 0, 2, 3, 0, 3, 4]),
    ] {
        let (mut c, mut s, _) = setup();
        c.begin_feedback(capture);
        // SAFETY: this program uses only the vertex ID.
        unsafe {
            c.draw(&mut s, mode, 0, count, None);
        }
        c.end_feedback();
        verify(&mut c, expected);
    }
}

#[test]
fn feedback_index_reuse_restart_and_simultaneous_queries() {
    let (mut c, mut s, _) = setup();
    c.begin_query(GENERATED, 5);
    c.begin_query(WRITTEN, 6);
    c.begin_query(0x8914, 7);
    c.gen_queries(2, |i, id| assert_eq!(id, i as u32 + 1));
    assert_eq!(c.query_info(WRITTEN, 0x8865), Some(6));
    c.begin_feedback(4);
    c.submit(&mut s, Enable(0x8f9d, true));
    c.restart_index = 255;
    let indices = [3u8, 2, 1, 3, 255, 1, 3, 2];
    // SAFETY: every index fits this live array. No client attributes.
    unsafe {
        c.draw(&mut s, 5, 0, 8, Some((0x1401, indices.as_ptr())));
    }
    c.end_feedback();
    for (key, id, value) in [(0x8914, 7, 0), (WRITTEN, 6, 3), (GENERATED, 5, 3)] {
        c.end_query(key);
        assert_eq!(c.query_result(id, 0x8866), Some(value));
    }
    verify(&mut c, &[3, 2, 1, 1, 2, 3, 1, 3, 2]);
    c.begin_query(WRITTEN, 5);
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

#[test]
fn feedback_lifetime_rejects_relink_and_mapped_or_stale_buffers() {
    let (mut c, mut s, id) = setup();
    assert!(!c.map_buffer_range(TF, 0, 128, 1).is_null());
    c.begin_feedback(0);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert!(c.unmap_buffer(TF));
    c.begin_feedback(0);
    assert_eq!(c.programs.link(id), Err(INVALID_OPERATION));
    c.delete_buffer(1);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.bind_indexed_buffer(TF, 0, 0, None);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    // SAFETY: no client arrays are enabled.
    unsafe {
        c.draw(&mut s, 0, 4, 2, None);
        c.draw(&mut s, 0, 0, 2, None);
    }
    c.end_feedback();
    verify(&mut c, &[4, 5, 0, 1]);
    c.delete_buffer(1);
    c.bind_buffer(TF, 1);
    assert_eq!(c.indexed_query(0x8c8f, 0).unwrap().0[0], 0);
    c.begin_feedback(0);
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

#[test]
fn feedback_declarations_validate_names_and_component_limits() {
    let mut p = crate::Programs::default();
    let id = p.create(None).unwrap();
    let vs = p.create(Some(0x8b31)).unwrap();
    p.source(
        vs,
        b"#version 140\nout vec4 a[16];out float b;void main(){gl_Position=vec4(1.0);}".to_vec(),
    )
    .unwrap();
    p.compile(vs).unwrap();
    p.attach(id, vs, true).unwrap();
    for (mode, names, ok) in [
        (0x8c8c, &["a"][..], true),
        (0x8c8c, &["a", "b"], false),
        (0x8c8c, &["a", "a[0]"], false),
        (0x8c8d, &["a"], false),
        (0x8c8d, &["a[0]", "a[15]"], true),
        (0x8c8d, &["a[16]"], false),
        (0x8c8d, &["gl_VertexID"], false),
    ] {
        p.feedback_varyings(id, names.len() as i32, mode, |i| Ok(names[i]))
            .unwrap();
        p.link(id).unwrap();
        assert_eq!(p.query(id, false, 0x8b82), Ok(ok as i32));
    }
    assert_eq!(
        p.feedback_varyings(id, 5, 0x8c8d, |_| panic!()),
        Err(INVALID_VALUE)
    );
}

#[test]
fn feedback_multi_bind_obeys_capture_and_the_actual_allocation() {
    let (mut c, mut s, _) = setup();
    c.bind_indexed_buffers(TF, 0, 1, |_| (1, Some((124, 32))));
    c.begin_query(WRITTEN, 4);
    c.begin_feedback(0);
    assert_eq!(c.take_error(), 0);
    c.bind_indexed_buffers(TF, 0, 1, |_| unreachable!());
    assert_eq!(c.take_error(), INVALID_OPERATION);
    // SAFETY: no client arrays are enabled. Only one value fits.
    unsafe { c.draw(&mut s, 0, 2, 3, None) };
    c.end_feedback();
    c.end_query(WRITTEN);
    assert_eq!(c.query_result(4, 0x8866), Some(1));
    c.buffer_sub_data(TF, 0, 128, |b| {
        assert_eq!(b[..124], [0xff; 124]);
        assert_eq!(b[124..], 2f32.to_le_bytes());
    });
    assert_eq!(c.take_error(), 0);
}
