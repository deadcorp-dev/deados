use super::{Command::*, Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, Surface};
mod feedback;
mod mapping;
mod shader;
mod texture;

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
