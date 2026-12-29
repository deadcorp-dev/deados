use super::{Command::*, Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, Surface};
mod buffer_texture;
mod compute;
mod conditional;
mod device;
mod display_list;
mod feedback;
mod flat;
mod integer_uniform;
mod integer_vertex;
mod lighting;
mod mapping;
mod pixel;
mod shader;
mod sharing;
mod texture;

#[test]
fn indexed_extensions_match_the_compatibility_set_and_latch_errors() {
    let mut c = Context::new(1, 1);
    let mut s = Surface::default();
    assert_eq!(c.integer_values(0x821d).unwrap().0[0], 2);
    assert_eq!(c.float_values(0x821d).unwrap().0[0], 2.);
    assert_eq!(c.indexed_string(0x1f03, 0), Some(c"GL_ARB_multitexture"));
    assert_eq!(
        c.indexed_string(0x1f03, 1),
        Some(c"GL_ARB_transpose_matrix")
    );
    assert_eq!(c.take_error(), 0);
    assert_eq!(c.indexed_string(0x1f03, 2), None);
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert_eq!(c.indexed_string(0x1f03, u32::MAX), None);
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert_eq!(c.indexed_string(0x1f02, 0), None);
    assert_eq!(c.take_error(), INVALID_ENUM);
    c.submit(&mut s, Begin(4));
    assert_eq!(c.indexed_string(0x1f03, 0), None);
    c.submit(&mut s, End);
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

#[test]
fn coverage_is_local_scissored_and_disables_a_stale_source() {
    use super::{Coverage, Fixed};
    let mut s = Surface::default();
    assert!(s.resize(64, 64));
    let mut c = Context::new(64, 64);
    c.submit(&mut s, Shade(0x1d00));
    c.submit(&mut s, Enable(0xc11, true));
    c.submit(
        &mut s,
        super::Command::Fixed(Fixed::Scissor([18, 53, 2, 1])),
    );
    s.set_coverage_source(Some(|points| {
        assert_eq!(points, [[1, 8], [253, 9], [9, 254]]);
        let mut rows = [0; 64];
        rows[2] = (1 << 1) | (1 << 2) | (1 << 4);
        rows[3] = 1 << 2;
        Some(Coverage { sequence: 7, rows })
    }));
    let draw = |c: &mut Context, s: &mut Surface, color| {
        c.submit(s, Color(color));
        c.submit(s, Begin(4));
        for [x, y] in [[1., 8.], [253., 9.], [9., 254.]] {
            c.submit(
                s,
                Vertex([(16. + x / 8.) / 32. - 1., 1. - (8. + y / 8.) / 32., 0.]),
            );
        }
        c.submit(s, End);
    };
    draw(&mut c, &mut s, [1., 0., 0.]);
    assert_eq!(s.coverage_stats(), (1, 7));
    assert_eq!(s.pixels().iter().filter(|&&p| p != 0).count(), 1);
    assert_eq!(s.rgba(18, 53), [255, 0, 0, 255]);
    // Repeated sequence. Both pixels must now come from software.
    draw(&mut c, &mut s, [0., 1., 0.]);
    for x in 18..20 {
        assert_eq!(s.rgba(x, 53), [0, 255, 0, 255]);
    }
    assert_eq!(s.coverage_stats(), (1, 7));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn unsupported_coverage_never_changes_vertices() {
    let mut a = Surface::default();
    let mut b = Surface::default();
    assert!(a.resize(64, 64) && b.resize(64, 64));
    b.set_coverage_source(Some(|_| panic!("unsupported tile was submitted")));
    let mut c = Context::new(64, 64);
    for (x, y) in [(0., 1.), (1.01, 2.), (1., 1.), (1., 1.5)] {
        for s in [&mut a, &mut b] {
            c.submit(s, Shade(0x1d00));
            c.submit(s, Clear(0x4000));
            c.submit(s, Begin(4));
            for [u, v] in [[x, y], [if y == 1. { 50. } else { 14. }, y], [2., 15.]] {
                c.submit(s, Vertex([u / 32. - 1., 1. - v / 32., 0.]));
            }
            c.submit(s, End);
        }
        assert_eq!(a.pixels(), b.pixels());
        assert!(a.pixels().iter().any(|&p| p != 0));
    }
}

fn target() -> (Context, Surface) {
    let mut s = Surface::default();
    assert!(s.resize(16, 16));
    (Context::new(16, 16), s)
}
fn triangle(c: &mut Context, s: &mut Surface, z: f32, color: [f32; 3]) {
    for cmd in [
        Color(color),
        Begin(4),
        Vertex([-1., -1., z]),
        Vertex([1., -1., z]),
        Vertex([0., 1., z]),
        End,
    ] {
        c.submit(s, cmd)
    }
}
#[test]
fn restart_closes_each_line_loop_before_the_next_fetch() {
    let (mut c, mut s) = target();
    let (mut expected, mut other) = target();
    let vertices = [
        [-0.9f32, -0.5],
        [-0.5, 0.5],
        [-0.1, -0.5],
        [0.1, -0.5],
        [0.5, 0.5],
        [0.9, -0.5],
    ];
    c.pointer(0x8074, 2, 0x1406, 0, vertices.as_ptr().cast());
    c.client(0x8074, true);
    assert!(c.is_enabled(0x8074));
    c.submit(&mut s, Enable(0x8f9d, true));
    c.submit(&mut s, RestartIndex(3));
    c.submit(&mut s, Begin(2));
    c.submit(&mut s, RestartIndex(2));
    c.submit(&mut s, End);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(c.query(0x8f9e).unwrap().0[0], 3);
    c.submit(&mut s, RestartIndex(255));
    let indices = [255u8, 0, 1, 2, 255, 255, 3, 4, 5, 255];
    // SAFETY: the client positions and unsigned byte elements live through the draw.
    // The restart marker is deliberately outside the client array.
    unsafe {
        c.draw(
            &mut s,
            2,
            0,
            indices.len() as i32,
            Some((0x1401, indices.as_ptr())),
        )
    };
    for group in vertices.chunks_exact(3) {
        expected.submit(&mut other, Begin(2));
        for &[x, y] in group {
            expected.submit(&mut other, Vertex([x, y, 0.]));
        }
        expected.submit(&mut other, End);
    }
    assert!(other.pixels().iter().any(|&p| p != 0));
    assert_eq!(s.pixels(), other.pixels());
    assert_eq!(c.take_error(), 0);
}

#[test]
fn lit_lists_keep_object_vertices_and_replay_saved_transforms_and_materials() {
    let (mut c, mut s) = target();
    for cap in [0xb44, 0xb50, 0x4000, 0xb71, 0xba1] {
        c.submit(&mut s, Enable(cap, true));
    }
    let id = c.gen_lists(2);
    for (n, color) in [[1., 0., 0., 1.], [0., 1., 0., 1.]].into_iter().enumerate() {
        c.new_list(id + n as u32, 0x1300);
        for cmd in [
            Material(0x404, 0x1602, color),
            Shade(0x1d00),
            Begin(4),
            Normal([1., 0., 0.]),
            Vertex([-0.5, -1., 0.]),
            Vertex([0.5, -1., 0.]),
            Normal([0., 0., 2.]),
            Vertex([0., 1., 0.]),
            End,
        ] {
            c.submit(&mut s, cmd);
        }
        c.end_list();
    }
    s.set_list_renderer(16, 36, |v, _, _, groups, _, _| {
        assert_eq!(&v[..3], &v[3..]);
        assert_eq!(
            v[0].map(f32::from_bits),
            [-0.5, -1., 0., 1., 0., 0., 2., 0.]
        );
        assert_eq!(groups.len(), 2);
        assert_eq!([groups[0][0], groups[1][0]], [3, 6]);
        assert_eq!(
            [groups[0][4], groups[1][4]].map(f32::from_bits),
            [-0.5, 0.5]
        );
        false
    });
    c.submit(&mut s, Translate([-0.5, 0., 0.]));
    assert!(c.submit_grouped(&mut s, Call(id)));
    for cmd in [Push, Translate([1., 0., 0.]), Call(id + 1), Pop] {
        assert!(c.submit_grouped(&mut s, cmd));
    }
    assert!(s.present_lists(&c, |v, _, _, g, _| v.len() == 6 && g.len() == 2));
    s.finish_list_batch(&mut c);
    assert_eq!(s.pixels()[8 * 16 + 4], 0xff0000);
    assert_eq!(s.pixels()[8 * 16 + 12], 0x00ff00);
    c.submit(&mut s, Enable(0xba1, false));
    s.set_list_renderer(16, 36, |_, _, _, groups, _, _| {
        assert!(groups.is_empty());
        false
    });
    c.submit(&mut s, Call(id));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn display_list_merges_nearest_samples_and_replays_rejected_draws() {
    let (mut c, mut s) = target();
    c.submit(&mut s, Enable(0xb71, true));
    let id = c.gen_lists(1);
    c.new_list(id, 0x1300);
    triangle(&mut c, &mut s, 0., [1., 0., 0.]);
    c.end_list();
    s.set_list_renderer(16, 36, |v, size, _, _, _, out| {
        assert_eq!(size, [16, 16]);
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].map(f32::from_bits), [-1., 1., 0., 1., 1., 0., 0., 1.]);
        out[256..].fill(1f32.to_bits());
        out[136] = 0xff001122;
        out[256 + 136] = 0.5f32.to_bits();
        true
    });
    c.submit(&mut s, Call(id));
    assert_eq!(s.pixels()[136], 0x1122);
    assert_eq!(s.depth_at(8, 7), 0.5);
    triangle(&mut c, &mut s, -0.5, [0., 1., 0.]);
    c.submit(&mut s, Call(id));
    assert_eq!(s.pixels()[136], 0xff00);
    s.set_list_renderer(16, 36, |_, _, _, _, _, out| {
        out.fill(u32::MAX);
        true
    });
    c.submit(&mut s, Clear(0x4100));
    c.submit(&mut s, Call(id));
    assert_eq!(s.pixels()[136], 0xff0000);
    s.set_list_renderer(16, 36, |_, _, _, _, _, _| {
        panic!("scissor must bypass batching")
    });
    c.submit(&mut s, Enable(0xc11, true));
    c.submit(&mut s, Call(id));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn direct_swap_keeps_back_buffer_until_full_clear_or_cpu_access() {
    let (mut c, mut s) = target();
    c.submit(&mut s, Enable(0xb71, true));
    let id = c.gen_lists(1);
    c.new_list(id, 0x1300);
    triangle(&mut c, &mut s, 0., [1., 0., 0.]);
    c.end_list();
    s.set_list_renderer(16, 36, |_, _, _, _, _, _| {
        panic!("full clear needs no readback")
    });
    assert!(c.submit_grouped(&mut s, Call(id)));
    assert!(s.present_lists(&c, |v, size, _, _, _| v.len() == 3 && size == [16, 16]));
    assert!(!c.submit_grouped(&mut s, Clear(0x4100)));
    s.set_list_renderer(16, 36, |_, _, _, _, _, _| false);
    assert!(c.submit_grouped(&mut s, Call(id)));
    assert!(s.present_lists(&c, |_, _, _, _, _| true));
    c.submit(&mut s, Clear(0x100));
    assert_eq!(s.pixels()[136], 0xff0000);
    assert!(c.submit_grouped(&mut s, Call(id)));
    assert!(!s.present_lists(&c, |_, _, _, _, _| panic!("existing color must survive")));
    s.finish_list_batch(&mut c);
    c.submit(&mut s, Clear(0x4000));
    assert!(c.submit_grouped(&mut s, Call(id)));
    assert!(!s.present_lists(&c, |_, _, _, _, _| panic!("existing depth must survive")));
    s.finish_list_batch(&mut c);
    assert_eq!(s.depth_at(8, 7), 0.5);
}

#[test]
fn grouped_lists_keep_transforms_and_resolve_packed_samples_once() {
    let (mut c, mut s) = target();
    assert!(s.resize(13, 11));
    c.submit(&mut s, Enable(0xb71, true));
    let id = c.gen_lists(1);
    c.new_list(id, 0x1300);
    triangle(&mut c, &mut s, 0., [1., 0., 0.]);
    c.end_list();
    s.set_list_renderer(16, 36, |v, size, _, _, _, out| {
        assert_eq!(size, [13, 11]);
        assert_eq!(out.len(), 2 * 143);
        assert_eq!(v.len(), 6);
        assert_eq!(v[0][2], 0f32.to_bits());
        assert_eq!(v[3][2], (-0.5f32).to_bits());
        out[143..].fill(1f32.to_bits());
        out[142] = 0xff778899;
        out[143 + 142] = 0.25f32.to_bits();
        true
    });
    for cmd in [Call(id), Push, Translate([0., 0., -0.5]), Call(id), Pop] {
        assert!(c.submit_grouped(&mut s, cmd));
    }
    assert!(!s.resize(16, 16));
    s.finish_list_batch(&mut c);
    assert_eq!(s.pixels()[142], 0x778899);
    assert_eq!(s.depth_at(12, 0), 0.25);
    assert!(s.resize(16, 16));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn grouped_lists_split_at_capacity_and_replay_before_incompatible_work() {
    let (mut c, mut s) = target();
    c.submit(&mut s, Enable(0xb71, true));
    let id = c.gen_lists(2);
    c.new_list(id, 0x1300);
    triangle(&mut c, &mut s, 0., [1., 0., 0.]);
    c.end_list();
    c.new_list(id + 1, 0x1300);
    c.submit(&mut s, Clear(0x4100));
    c.end_list();
    s.set_list_renderer(16, 36, |v, _, _, _, _, out| {
        assert!(matches!(v.len(), 12 | 3));
        out.fill(u32::MAX);
        false
    });
    for _ in 0..4 {
        assert!(c.submit_grouped(&mut s, Call(id)));
    }
    assert_eq!(s.pixels()[136], 0xff0000);
    assert!(c.submit_grouped(&mut s, Call(id)));
    assert!(!c.submit_grouped(&mut s, Call(id + 1)));
    assert_eq!(s.pixels()[136], 0);
    assert_eq!(s.depth_at(8, 7), 1.);
    assert!(c.submit_grouped(&mut s, Call(id)));
    assert!(!c.submit_grouped(&mut s, Enable(0xc11, true)));
    assert_eq!(s.pixels()[136], 0xff0000);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn list_compilation_replay_and_deletion() {
    let (mut c, mut s) = target();
    let id = c.gen_lists(1);
    assert_ne!(id, 0);
    c.new_list(id, 0x1300);
    triangle(&mut c, &mut s, 0., [1., 0., 0.]);
    c.end_list();
    assert!(s.pixels().iter().all(|&p| p == 0));
    c.submit(&mut s, Call(id));
    assert_eq!(s.pixels()[136], 0xff0000);
    c.submit(&mut s, Clear(0x4100));
    c.delete_lists(id, 1);
    c.submit(&mut s, Call(id));
    assert!(s.pixels().iter().all(|&p| p == 0));
    assert_eq!(c.take_error(), 0)
}
#[test]
fn clipped_quad_strip_uses_fourth_color_and_renders_full_viewport() {
    let (mut c, mut s) = target();
    for cmd in [
        Viewport([1, 2, 12, 10]),
        Enable(0xb44, true),
        Shade(0x1d00),
        Begin(8),
        Vertex([-2., 1., 0.]),
        Vertex([-2., -1., 0.]),
        Vertex([2., 1., 0.]),
        Color([0., 0., 1.]),
        Vertex([2., -1., 0.]),
        End,
    ] {
        c.submit(&mut s, cmd)
    }
    assert_eq!(c.take_error(), 0);
    for (i, &p) in s.pixels().iter().enumerate() {
        let inside = (1..13).contains(&(i % 16)) && (4..14).contains(&(i / 16));
        assert_eq!(p, if inside { 255 } else { 0 })
    }
}
#[test]
fn depth_projection_and_near_clip() {
    let (mut c, mut s) = target();
    for cmd in [
        Enable(0xb71, true),
        Mode(0x1701),
        Frustum([-1., 1., -1., 1., 1., 10.]),
        Mode(0x1700),
        Translate([0., 0., -2.]),
        Push,
        Rotate(90., [0., 0., 1.]),
    ] {
        c.submit(&mut s, cmd)
    }
    triangle(&mut c, &mut s, 0., [0., 1., 0.]);
    c.submit(&mut s, Pop);
    triangle(&mut c, &mut s, -1., [1., 0., 0.]);
    triangle(&mut c, &mut s, 1.5, [0., 0., 1.]);
    assert_eq!(s.pixels()[136], 0xff00);
    c.submit(&mut s, Clear(0x100));
    triangle(&mut c, &mut s, -1., [1., 0., 0.]);
    assert_eq!(s.pixels()[136], 0xff0000);
    assert_eq!(c.take_error(), 0)
}
#[test]
fn invalid_commands_latch_first_error_and_do_not_corrupt_state() {
    let (mut c, mut s) = target();
    c.submit(&mut s, End);
    c.submit(&mut s, Mode(0));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.submit(&mut s, Enable(0xdead, true));
    assert_eq!(c.take_error(), INVALID_ENUM);
    c.submit(&mut s, Viewport([0, 0, -1, 2]));
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.submit(&mut s, Pop);
    assert_eq!(c.take_error(), 0x504);
    assert!(!s.resize(usize::MAX, usize::MAX));
    assert_eq!(s.size(), (16, 16));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn float_queries_keep_fractional_values_and_column_major_order() {
    let (mut c, mut s) = target();
    c.submit(&mut s, Translate([1.25, 2.5, -0.75]));
    let (m, count) = c.float_values(0xba6).unwrap();
    assert_eq!(count, 16);
    assert_eq!(&m[12..], &[1.25, 2.5, -0.75, 1.]);
    c.submit(&mut s, Rgba([0.25, 0.5, 0.75, 0.125]));
    let (v, count) = c.float_values(0xb00).unwrap();
    assert_eq!(count, 4);
    assert_eq!(&v[..4], &[0.25, 0.5, 0.75, 0.125]);
    c.read_buffer(0x404);
    assert_eq!(c.query(0xc02).unwrap().0[0], 0x404);
    c.read_buffer(0x403);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(c.query(0xc02).unwrap().0[0], 0x404);
    c.read_buffer(0xffff);
    assert_eq!(c.take_error(), INVALID_ENUM);
    c.submit(&mut s, Begin(4));
    assert!(c.float_values(0xb00).is_none());
    c.submit(&mut s, End);
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

#[test]
fn double_queries_preserve_current_color_and_large_integer_values() {
    let (mut c, mut s) = target();
    c.submit(&mut s, Rgba([-1.5, 0.5, 3., 1.25]));
    let (values, n) = c.double_values(0xb00).unwrap();
    assert_eq!(&values[..n], &[-1.5, 0.5, 3., 1.25]);
    c.submit(&mut s, RestartIndex(16_777_217));
    let (values, n) = c.double_values(0x8f9e).unwrap();
    assert_eq!(&values[..n], &[16_777_217.]);
    c.submit(&mut s, Begin(4));
    assert!(c.double_values(0xb00).is_none());
    c.submit(&mut s, End);
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

#[test]
fn a_rectangle_in_a_list_cannot_interrupt_the_callers_triangle() {
    let (mut c, mut s) = target();
    let (mut reference, mut expected) = target();
    let red = [1., 0., 0.];
    triangle(&mut reference, &mut expected, 0., red);
    c.new_list(51, 0x1300);
    c.submit(&mut s, Rect([-1., -1., 1., 1.]));
    c.end_list();
    assert_eq!(c.take_error(), 0);
    for cmd in [
        Color(red),
        Begin(4),
        Vertex([-1., -1., 0.]),
        Call(51),
        Vertex([1., -1., 0.]),
        Vertex([0., 1., 0.]),
        End,
    ] {
        c.submit(&mut s, cmd);
    }
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(s.pixels(), expected.pixels());
    c.submit(&mut s, Call(51));
    assert_eq!(c.take_error(), 0);
    assert!(s.pixels().iter().all(|&p| p == 0xff0000));
}

#[test]
fn matrix_queries_follow_the_server_unit_and_shared_stack() {
    let (mut c, mut s) = target();
    for cmd in [
        Mode(0x1702),
        ActiveTexture(0x84c3),
        Push,
        Translate([3.25, -2.75, 4.]),
    ] {
        c.submit(&mut s, cmd);
    }
    let (v, n) = c.integer_values(0x84e5).unwrap();
    assert_eq!(n, 16);
    let v = &v[..n];
    assert_eq!([v[3], v[7], v[11]], [3, -3, 4]);
    c.submit(&mut s, ActiveTexture(0x84c0));
    assert_eq!(c.double_values(0x84e5).unwrap().0[3], 0.);
    c.submit(&mut s, ActiveTexture(0x84c3));
    assert_eq!(c.double_values(0x84e5).unwrap().0[3], 3.25);
    c.submit(&mut s, Pop);
    assert_eq!(c.double_values(0x84e5).unwrap().0[3], 0.);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn matrix_queries_round_ties_and_preserve_wide_values() {
    let (mut c, mut s) = target();
    c.submit(&mut s, Translate([0.5, -1.5, 2.5]));
    let (v, n) = c.integer_values(0xba6).unwrap();
    assert_eq!(&v[12..n], &[1, -2, 3, 1]);
    c.submit(&mut s, Identity);
    c.submit(&mut s, Translate([4_294_967_296., -4_294_967_296., 1.]));
    let (wide, n) = c.integer64_values(0xba6).unwrap();
    assert_eq!(&wide[12..n], &[4_294_967_296, -4_294_967_296, 1, 1]);
    let (v, n) = c.integer_values(0xba6).unwrap();
    assert_eq!(&v[12..n], &[i32::MAX, i32::MIN, 1, 1]);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn a_shader_only_unit_cannot_access_another_texture_stack() {
    let (mut c, mut s) = target();
    let scale = MultMatrix([
        2., 0., 0., 0., 0., 3., 0., 0., 0., 0., 4., 0., 0., 0., 0., 1.,
    ]);
    for cmd in [
        Mode(0x1702),
        Translate([4., 5., 6.]),
        scale,
        ActiveTexture(0x84c8),
    ] {
        c.submit(&mut s, cmd);
    }
    assert_eq!(c.take_error(), 0);
    c.submit(&mut s, scale);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert!(c.integer_values(0x84e5).is_none());
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert!(c.double_values(0xba8).is_none());
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.submit(&mut s, ActiveTexture(0x84c0));
    let (m, n) = c.double_values(0x84e5).unwrap();
    assert_eq!(n, 16);
    assert_eq!(
        m,
        [
            2., 0., 0., 4., 0., 3., 0., 5., 0., 0., 4., 6., 0., 0., 0., 1.
        ]
    );
    c.submit(&mut s, Begin(7));
    assert!(c.integer64_values(0x84e4).is_none());
    c.submit(&mut s, End);
    assert_eq!(c.take_error(), INVALID_OPERATION);
}
