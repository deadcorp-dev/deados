use super::*;

static OLD: FrameApi = FrameApi {
    float_lighting: || false,
    ..API
};

fn draw(api: &'static FrameApi, input: &[crate::Command]) -> Vec<u32> {
    let (mut c, mut s) = target();
    s.enable_device(api);
    for cmd in [
        Enable(0xb50, true),
        Enable(0x4000, true),
        LightModel(0xb53, [0.; 4]),
        Material(0x404, 0x1201, [1., 0., 0., 1.]),
        Normal([0., 0., 1.]),
        Clear(0x4100),
    ]
    .into_iter()
    .chain(input.iter().copied())
    {
        c.submit(&mut s, cmd);
    }
    assert_eq!(c.take_error(), 0);
    assert!(c.finish_commands());
    drop(s);
    let calls = take();
    let [
        Call::CreateSurface(..),
        Call::Submit(handle, words),
        Call::ReleaseSurface(released),
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(handle, released);
    words.clone()
}

#[test]
fn directional_strips_share_constants_and_keep_the_provoking_normal() {
    let _serial = begin();
    let words = draw(
        &API,
        &[
            Enable(0xba1, true),
            Shade(0x1d00),
            Begin(5),
            Vertex([-1., -1., 0.]),
            Vertex([-1., 1., 0.]),
            Normal([0., 0., -2.]),
            Vertex([1., -1., 0.]),
            Normal([0., 0., 3.]),
            Vertex([1., 1., 0.]),
            End,
            Material(0x404, 0x1201, [0., 1., 0., 0.375]),
            Rect([-1., -1., 1., 1.]),
            Enable(0xb50, false),
            Rect([-1., -1., 1., 1.]),
        ],
    );
    let packets = commands(&words);
    let [
        (f::CLEAR, _),
        (f::STATE, _),
        (f::TRIANGLES_LIT, first),
        (f::TRIANGLES_LIT, second),
        (f::TRIANGLES, _),
    ] = packets[..]
    else {
        panic!("{packets:?}")
    };
    assert_eq!(
        first.len(),
        f::DIRECTIONAL_WORDS + 6 * f::FLOAT_VERTEX_WORDS
    );
    assert_eq!(first.len(), second.len());
    assert_eq!(first[3], 1f32.to_bits());
    assert_eq!(first[7], 1f32.to_bits());
    assert_eq!(first[20..23], [1f32.to_bits(), 0, 0]);
    assert_eq!(second[20..23], [0, 1f32.to_bits(), 0]);
    assert_eq!(second[15], 0.375f32.to_bits());
    for (i, v) in first[f::DIRECTIONAL_WORDS..]
        .chunks_exact(f::FLOAT_VERTEX_WORDS)
        .enumerate()
    {
        let z = if i < 3 { -2f32 } else { 3. };
        assert_eq!(v[4..8], [0, 0, z.to_bits(), 0]);
    }
    assert_eq!(frame::frame_stats().directional, 4);
}

#[test]
fn resolve_original_normals_before_clipping_or_material_changes() {
    let _serial = begin();
    for change in [
        Vertex([2., -1., 0.]),
        Material(0x404, 0x1201, [0., 1., 0., 1.]),
        Normal([0., 0., -65537.]),
    ] {
        let cmds = [
            Begin(5),
            Vertex([-1., -1., 0.]),
            Normal([0., 0., -1.]),
            Vertex([-1., 1., 0.]),
            Normal([0., 0., 1.]),
            change,
            Vertex([1., -1., 0.]),
            Vertex([1., 1., 0.]),
            End,
        ];
        let expected = draw(&OLD, &cmds);
        assert!(
            commands(&expected)
                .iter()
                .any(|&(op, _)| matches!(op, f::TRIANGLES | f::TRIANGLES_F32))
        );
        assert_eq!(draw(&API, &cmds), expected);
    }
    assert_eq!(frame::frame_stats().directional, 0);
}
