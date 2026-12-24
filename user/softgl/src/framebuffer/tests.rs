use super::*;
use crate::{Command::*, Fixed as State};

const TEX: u32 = 0xde1;

fn target() -> (Context, Surface, u32) {
    let mut c = Context::new(8, 8);
    let mut s = Surface::default();
    assert!(s.resize(8, 8));
    let mut f = 0;
    c.gen_framebuffers(1, |_, id| f = id);
    c.bind_framebuffer(FB, f);
    (c, s, f)
}

fn texture(c: &mut Context, name: u32, size: [i32; 2], color: [u8; 4]) {
    c.bind_texture(TEX, name);
    c.image(TEX, 0, 0x8058, size, 0, |_, _| color);
    c.framebuffer_texture_2d(FB, COLOR, TEX, name, 0);
}

fn renderbuffer(c: &mut Context, point: u32, format: u32, size: [i32; 2]) -> u32 {
    let mut name = 0;
    c.gen_renderbuffers(1, |_, id| name = id);
    c.bind_renderbuffer(RB, name);
    c.renderbuffer_storage(RB, format, size[0], size[1]);
    c.framebuffer_renderbuffer(FB, point, RB, name);
    name
}

#[test]
fn attachment_type_follows_the_queried_aspect() {
    let (mut c, _, _) = target();
    const TYPE: u32 = 0x8211;
    const UINT: i32 = 0x1405;
    const UNORM: i32 = 0x8c17;
    const FLOAT: i32 = 0x1406;
    renderbuffer(&mut c, COLOR, 0x8058, [8, 8]);
    let ds = renderbuffer(&mut c, DEPTH_STENCIL, 0x88f0, [8, 8]);
    for (format, depth) in [(0x88f0, UNORM), (0x8cad, FLOAT)] {
        c.renderbuffer_storage(RB, format, 8, 8);
        assert_eq!(c.attachment_parameter(FB, COLOR, TYPE), Some(UNORM));
        assert_eq!(c.attachment_parameter(FB, DEPTH, TYPE), Some(depth));
        assert_eq!(c.attachment_parameter(FB, STENCIL, TYPE), Some(UINT));
        assert_eq!(c.take_error(), 0);
        assert_eq!(c.attachment_parameter(FB, DEPTH_STENCIL, TYPE), None);
        assert_eq!(c.take_error(), INVALID_OPERATION);
    }
    c.framebuffer_renderbuffer(FB, DEPTH, RB, 0);
    c.renderbuffer_storage(RB, 0x8d48, 8, 8);
    assert_eq!(c.attachment_parameter(FB, STENCIL, TYPE), Some(UINT));
    c.delete_renderbuffers(1, |_| ds);
    assert_eq!(c.attachment_parameter(FB, STENCIL, TYPE), None);
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

fn multisample(c: &mut Context, point: u32, samples: i32, format: u32) -> u32 {
    let id = renderbuffer(c, point, format, [0; 2]);
    c.renderbuffer_storage_multisample(RB, samples, format, 8, 8);
    id
}

fn rectangle(c: &mut Context, s: &mut Surface, right: f32, z: f32, color: [f32; 4]) {
    for cmd in [
        Rgba(color),
        Begin(6),
        Vertex([-1., -1., z]),
        Vertex([right, -1., z]),
        Vertex([right, 1., z]),
        Vertex([-1., 1., z]),
        End,
    ] {
        c.submit(s, cmd);
    }
}

#[test]
fn red_and_rg_storage_discards_absent_components() {
    for (internal, green) in [(0x8229, 0), (0x822b, 255)] {
        let (mut c, mut s, f) = target();
        c.bind_texture(TEX, 1);
        c.image(TEX, 0, internal, [8; 2], 0, |_, _| [77, 255, 88, 99]);
        assert_eq!(c.take_error(), 0);
        c.framebuffer_texture_2d(FB, COLOR, TEX, 1, 0);
        c.read_surface(&mut s, |p| assert_eq!(p.rgba(0, 0), [77, green, 0, 255]));
        for rb in [false, true] {
            if rb {
                renderbuffer(&mut c, COLOR, internal as u32, [8; 2]);
                assert_eq!(
                    c.renderbuffer_parameter(RB, 0x8d51),
                    Some(if green == 0 { 0 } else { 8 })
                );
            }
            assert_eq!(c.framebuffer_status(FB), COMPLETE);
            c.submit(&mut s, ClearRgba([1., 1., 1., 0.]));
            c.submit(&mut s, Clear(0x4000));
            c.submit(&mut s, Fixed(State::ColorMask([false, true, true, true])));
            rectangle(&mut c, &mut s, 0., 0., [0., 0., 1., 0.]);
            c.submit(&mut s, Fixed(State::ColorMask([true; 4])));
            c.read_surface(&mut s, |p| {
                assert_eq!(p.rgba(1, 2), [255, 0, 0, 255]);
                assert_eq!(p.rgba(6, 2), [255, green, 0, 255]);
            });
            for (filter, red) in [(0x2600, 0), (0x2601, 255)] {
                c.bind_framebuffer(FB, 0);
                c.submit(&mut s, ClearRgba([f32::from(red) / 255., 1., 1., 0.]));
                c.submit(&mut s, Clear(0x4000));
                c.bind_framebuffer(DRAW, f);
                c.blit_framebuffer(&mut s, [0, 0, 8, 8], [0, 0, 8, 8], 0x4000, filter);
                c.bind_framebuffer(READ, f);
                c.read_surface(&mut s, |p| assert_eq!(p.rgba(4, 3), [red, green, 0, 255]));
                assert_eq!(c.take_error(), 0);
            }
        }
    }
}

#[test]
fn red_and_rg_multisample_fetch_and_resolve() {
    let ms = crate::texture::TEXTURE_2D_MULTISAMPLE;
    for (format, g) in [(0x8229, 0.), (0x822b, 1.)] {
        let (mut c, mut s, _) = target();
        c.bind_texture(ms, 2);
        c.multisample_storage(ms, 2, format, [8; 2], true);
        c.framebuffer_texture_2d(FB, COLOR, ms, 2, 0);
        assert_eq!(c.framebuffer_status(FB), COMPLETE);
        c.submit(&mut s, ClearRgba([0., 1., 1., 0.]));
        c.submit(&mut s, Clear(0x4000));
        c.submit(&mut s, Enable(0x8e51, true));
        c.submit(&mut s, Fixed(State::SampleMask(0, 1)));
        rectangle(&mut c, &mut s, 1., 0., [1., 0., 1., 0.]);
        assert_eq!(
            c.textures.fetch_multisample(0, [2, 3], 0),
            Some([1., 0., 0., 1.])
        );
        assert_eq!(
            c.textures.fetch_multisample(0, [2, 3], 1),
            Some([0., g, 0., 1.])
        );
        c.bind_framebuffer(DRAW, 0);
        c.blit_framebuffer(&mut s, [0, 0, 8, 8], [0, 0, 8, 8], 0x4000, 0x2600);
        assert_eq!(s.rgba(2, 3), [128, (128. * g) as u8, 0, 255]);
        assert_eq!(c.take_error(), 0);
    }
}

#[test]
fn multisample_storage_tracks_live_attachments_and_rejects_direct_reads() {
    let (mut c, mut s, f) = target();
    assert_eq!(c.query(0x8d57).unwrap().0[0], 4);
    let color = multisample(&mut c, COLOR, 3, 0x8058);
    assert_eq!(c.renderbuffer_parameter(RB, 0x8cab), Some(4));
    for n in [-1, 5] {
        c.renderbuffer_storage_multisample(RB, n, 0x8058, 2, 2);
        assert_eq!(c.take_error(), INVALID_VALUE);
        assert_eq!(c.renderbuffer_parameter(RB, 0x8d42), Some(8));
        assert_eq!(c.renderbuffer_parameter(RB, 0x8cab), Some(4));
    }
    multisample(&mut c, DEPTH_STENCIL, 1, 0x88f0);
    assert_eq!(c.renderbuffer_parameter(RB, 0x8cab), Some(2));
    assert_eq!(c.framebuffer_status(FB), 0x8d56);
    c.submit(&mut s, Clear(0x4000));
    assert_eq!(c.take_error(), INVALID_FRAMEBUFFER_OPERATION);
    c.renderbuffer_storage_multisample(RB, 4, 0x88f0, 9, 8);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    assert_eq!(c.query(0x80a8).unwrap().0[0], 1);
    assert_eq!(c.query(0x80a9).unwrap().0[0], 4);
    c.submit(&mut s, ClearRgba([1., 0., 0., 1.]));
    c.submit(&mut s, Clear(0x4000));
    c.bind_framebuffer(DRAW, 0);
    assert_eq!(c.query(0x80a9).unwrap().0[0], 0);
    c.read_surface(&mut s, |_| panic!("unresolved color"));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.read_stencil(&mut s, true, |_| panic!("unresolved depth/stencil"));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.blit_framebuffer(&mut s, [0, 0, 8, 8], [0, 0, 4, 8], 0x4000, 0x2600);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.bind_framebuffer(READ, 0);
    c.delete_renderbuffers(1, |_| color);
    let mut reused = 0;
    c.gen_renderbuffers(1, |_, name| reused = name);
    c.bind_renderbuffer(RB, reused);
    c.renderbuffer_storage(RB, 0x8058, 8, 8);
    assert_eq!(reused, color);
    c.bind_framebuffer(READ, f);
    assert_eq!(c.framebuffer_status(READ), COMPLETE);
    c.blit_framebuffer(&mut s, [0, 0, 8, 8], [0, 0, 8, 8], 0x4000, 0x2600);
    assert_eq!(s.rgba(7, 7), [255, 0, 0, 255]);
    c.delete_framebuffers(1, |_| f);
    assert!(c.is_renderbuffer(reused));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn multisample_textures_retain_generations_and_keep_targets_separate() {
    let ms = crate::texture::TEXTURE_2D_MULTISAMPLE;
    let (mut c, mut s, f) = target();
    c.bind_texture(ms, 20);
    c.multisample_image(ms, 4, 0x8058, [8, 8], false);
    c.framebuffer_texture_2d(FB, COLOR, ms, 20, 0);
    let old = c.textures.serial(20, ms).unwrap();
    c.bind_texture(ms, 7);
    c.multisample_image(ms, 4, 0x88f0, [8, 8], true);
    c.framebuffer_texture_2d(FB, DEPTH_STENCIL, ms, 7, 0);
    assert_eq!(c.framebuffer_status(FB), 0x8d56);
    c.multisample_image(ms, 4, 0x88f0, [8, 8], false);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    c.framebuffer_texture_2d(FB, COLOR, TEX, 20, 0);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.framebuffer_texture_2d(FB, COLOR, ms, 20, 1);
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.submit(&mut s, ClearRgba([1., 0., 0., 1.]));
    c.submit(&mut s, Clear(0x4500));
    c.bind_framebuffer(FB, 0);
    c.delete_texture(20);
    c.bind_texture(TEX, 20);
    c.image(TEX, 0, 0x8058, [8, 8], 0, |_, _| [0, 255, 0, 255]);
    // Both binding arrays refer to the same sorted object table. Insert
    // and remove an earlier entry to exercise movement of both indices.
    c.active_texture(0x84c1);
    c.bind_texture(ms, 2);
    c.delete_texture(2);
    c.active_texture(0x84c0);
    assert_eq!(c.textures.binding(), 20);
    assert_eq!(c.textures.multisample_binding(), 7);
    c.bind_framebuffer(READ, f);
    c.blit_framebuffer(&mut s, [0, 0, 8, 8], [0, 0, 8, 8], 0x4000, 0x2600);
    assert_eq!(s.rgba(2, 4), [255, 0, 0, 255]);
    c.delete_framebuffers(1, |_| f);
    assert!(c.textures.attached(old, 0).is_none());
    assert!(c.is_texture(20));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn sample_mask_tracks_the_reported_positions_and_intersects_coverage() {
    let ms = crate::texture::TEXTURE_2D_MULTISAMPLE;
    let (mut c, mut s, _) = target();
    c.bind_texture(ms, 2);
    c.multisample_image(ms, 4, 0x8c43, [8, 8], true);
    c.framebuffer_texture_2d(FB, COLOR, ms, 2, 0);
    c.submit(&mut s, Enable(0x8db9, true));
    c.submit(&mut s, Enable(0x8e51, true));
    c.submit(&mut s, Fixed(State::SampleMask(0, 0)));
    c.submit(&mut s, ClearRgba([0., 0., 1., 1.]));
    c.submit(&mut s, Clear(0x4000));
    c.submit(&mut s, Fixed(State::SampleMask(0, 0x7)));
    rectangle(&mut c, &mut s, 0.125, 0., [0.5, 0., 0., 1.]);
    for i in 0..4 {
        let [x, _] = c.multisample_position(0x8e50, i).unwrap();
        let color = c.textures.fetch_multisample(0, [4, 3], i as i32).unwrap();
        if x < 0.5 && i != 3 {
            assert!((color[0] - 0.5).abs() < 0.005 && color[2] == 0.);
        } else {
            assert_eq!(color, [0., 0., 1., 1.]);
        }
    }
    c.submit(&mut s, Enable(0x80a0, true));
    c.submit(&mut s, Fixed(State::SampleCoverage(0.5, true)));
    rectangle(&mut c, &mut s, 1., 0., [0., 1., 0., 1.]);
    for i in 0..4 {
        let color = c.textures.fetch_multisample(0, [7, 3], i).unwrap();
        assert_eq!(color[1] == 1., i == 2);
    }
    c.submit(&mut s, Fixed(State::SampleMask(1, 0)));
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert_eq!(c.indexed_query(0x8e52, 0).unwrap().0[0], 7);
    assert!(c.indexed_query(0x8e52, 1).is_none());
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.bind_framebuffer(FB, 0);
    assert!(c.multisample_position(0x8e50, 0).is_none());
    assert_eq!(c.take_error(), INVALID_VALUE);
}

#[test]
fn multisample_edges_keep_depth_and_stencil_per_sample_until_resolve() {
    for n in [2, 4] {
        let (mut c, mut s, f) = target();
        multisample(&mut c, COLOR, n, 0x8058);
        multisample(&mut c, DEPTH_STENCIL, n, 0x88f0);
        c.submit(&mut s, Clear(0x4500));
        c.submit(&mut s, Enable(0xb71, true));
        c.submit(&mut s, Enable(0xb90, true));
        c.submit(
            &mut s,
            Fixed(State::StencilOp(0x408, [0x1e00, 0x1e00, 0x1e02])),
        );
        let mut id = 0;
        c.gen_queries(1, |_, name| id = name);
        c.begin_query(0x8914, id);
        // The near red edge cuts column four exactly in half.
        rectangle(&mut c, &mut s, 0.125, -0.5, [1., 0., 0., 1.]);
        c.end_query(0x8914);
        assert_eq!(c.query_result(id, 0x8866), Some(36 * n as u32));
        rectangle(&mut c, &mut s, 1., 0.5, [0., 0., 1., 1.]);
        c.submit(&mut s, Enable(0xb71, false));
        c.submit(&mut s, Fixed(State::StencilFunc(0x408, 0x205, 1, 255)));
        rectangle(&mut c, &mut s, 1., 0., [0., 1., 0., 1.]);
        let mut dst = 0;
        c.gen_framebuffers(1, |_, name| dst = name);
        c.bind_framebuffer(FB, dst);
        texture(&mut c, 5, [8, 8], [0; 4]);
        renderbuffer(&mut c, DEPTH_STENCIL, 0x88f0, [8, 8]);
        c.bind_framebuffer(READ, f);
        c.blit_framebuffer(&mut s, [0, 0, 8, 8], [0, 0, 8, 8], 0x4500, 0x2600);
        c.bind_framebuffer(READ, dst);
        c.read_surface(&mut s, |p| {
            for y in 0..8 {
                assert_eq!(p.rgba(3, y), [255, 0, 0, 255]);
                assert_eq!(p.rgba(4, y), [128, 0, 128, 255]);
                assert_eq!(p.rgba(5, y), [0, 0, 255, 255]);
                assert!(p.depth_at(3, y) < 0.26 && p.depth_at(5, y) > 0.74);
                assert_eq!(p.stencil_at(4, y), 1);
            }
        });
        assert_eq!(c.take_error(), 0);
    }
}

#[test]
fn multisample_blits_preserve_samples_and_inverted_masks() {
    let (mut c, mut s, src) = target();
    multisample(&mut c, COLOR, 4, 0x8058);
    c.submit(&mut s, Enable(0x80a0, true));
    c.submit(&mut s, Fixed(State::SampleCoverage(0.25, false)));
    c.submit(&mut s, Clear(0x4000));
    rectangle(&mut c, &mut s, 1., 0., [1., 0., 0., 1.]);
    let mut dst = 0;
    c.gen_framebuffers(1, |_, name| dst = name);
    c.bind_framebuffer(FB, dst);
    multisample(&mut c, COLOR, 2, 0x8058);
    c.bind_framebuffer(READ, src);
    let rect = [0, 0, 8, 8];
    c.blit_framebuffer(&mut s, rect, rect, 0x4000, 0x2600);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.renderbuffer_storage_multisample(RB, 4, 0x8058, 8, 8);
    c.blit_framebuffer(&mut s, rect, rect, 0x4000, 0x2600);
    c.submit(&mut s, Fixed(State::SampleCoverage(0.25, true)));
    rectangle(&mut c, &mut s, 1., 0., [0., 1., 0., 1.]);
    c.bind_framebuffer(READ, dst);
    c.bind_framebuffer(DRAW, 0);
    c.blit_framebuffer(&mut s, rect, rect, 0x4000, 0x2600);
    assert_eq!(s.rgba(3, 3), [64, 191, 0, 255]);
    c.bind_framebuffer(READ, 0);
    c.bind_framebuffer(DRAW, src);
    c.blit_framebuffer(&mut s, rect, rect, 0x4000, 0x2600);
    c.submit(&mut s, Enable(0x80a0, false));
    c.submit(&mut s, Enable(0x809e, true));
    c.submit(&mut s, Enable(0x809f, true));
    rectangle(&mut c, &mut s, 1., 0., [0., 0., 1., 0.5]);
    c.submit(&mut s, Enable(0x809d, false));
    rectangle(&mut c, &mut s, 0., 0., [1., 0., 0., 0.]);
    c.bind_framebuffer(READ, src);
    c.bind_framebuffer(DRAW, 0);
    c.blit_framebuffer(&mut s, rect, rect, 0x4000, 0x2600);
    assert_eq!(s.rgba(3, 3), [255, 0, 0, 255]);
    assert_eq!(s.rgba(4, 3), [32, 96, 128, 255]);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn multisample_resolve_decodes_before_averaging_and_encodes_each_output() {
    let (mut c, mut s, src) = target();
    multisample(&mut c, COLOR, 4, 0x8c43);
    c.submit(&mut s, Enable(0x8db9, true));
    c.submit(&mut s, Enable(0x809e, true));
    c.submit(&mut s, Enable(0x809f, true));
    c.submit(&mut s, Clear(0x4000));
    // Two samples get half-intensity red with alpha forced to one.
    // The remaining two retain transparent black.
    rectangle(&mut c, &mut s, 1., 0., [0.5, 0., 0., 0.5]);
    let mut dst = 0;
    c.gen_framebuffers(1, |_, id| dst = id);
    c.bind_framebuffer(FB, dst);
    renderbuffer(&mut c, COLOR, 0x8058, [8, 8]);
    renderbuffer(&mut c, COLOR + 1, 0x8c43, [8, 8]);
    let mut modes = outputs(COLOR);
    modes[1] = COLOR + 1;
    c.submit(&mut s, Fixed(State::DrawBuffers(modes)));
    c.bind_framebuffer(READ, src);
    c.blit_framebuffer(&mut s, [0, 0, 8, 8], [8, 0, 0, 8], 0x4000, 0x2600);
    c.bind_framebuffer(READ, dst);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(3, 5), [64, 0, 0, 128]));
    c.read_buffer(COLOR + 1);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(3, 5), [137, 0, 0, 128]));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn srgb_redefinition_updates_live_attachment() {
    let (mut c, mut s, _) = target();
    let formats = [
        0x83f0, 0x83f1, 0x83f2, 0x83f3, 0x8c4c, 0x8c4d, 0x8c4e, 0x8c4f,
    ];
    assert_eq!(c.integer_values(0x86a2).unwrap().0[0], 8);
    let (integers, count) = c.integer_values(0x86a3).unwrap();
    assert_eq!(&integers[..count], &formats);
    let (float, n) = c.float_values(0x86a3).unwrap();
    assert_eq!(&float[..n], &formats.map(|f| f as f32));
    texture(&mut c, 5, [4, 4], [255; 4]);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    assert_eq!(c.attachment_parameter(FB, COLOR, 0x8210), Some(0x2601));
    c.image(TEX, 0, 0x8c43, [4, 4], 0, |_, _| [128; 4]);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    assert_eq!(c.attachment_parameter(FB, COLOR, 0x8210), Some(0x8c40));
    let id = c.textures.serial(5, 0xde1).unwrap();
    assert_eq!(c.textures.attached(id, 0).unwrap().pixels[0], [128; 4]);
    c.submit(&mut s, Enable(0x8db9, true));
    let clear = [0.001, 0.25, 0.5, 0.25];
    c.submit(&mut s, ClearRgba(clear));
    assert_eq!(c.float_values(0xc22).unwrap().0[..4], clear);
    c.submit(&mut s, Clear(0x4000));
    assert_eq!(
        c.textures.attached(id, 0).unwrap().pixels[0],
        [3, 137, 188, 64]
    );
    c.image(TEX, 0, 0x8058, [4, 4], 0, |_, _| [0; 4]);
    c.submit(&mut s, Clear(0x4000));
    assert_eq!(
        c.textures.attached(id, 0).unwrap().pixels[0],
        [0, 64, 128, 64]
    );
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    c.delete_texture(5);
    assert!(c.textures.attached(id, 0).is_none());
    assert_eq!(c.take_error(), 0);
}

#[test]
fn srgb_blit_retains_dark_taps_for_mixed_destinations() {
    let (mut c, mut s, source) = target();
    c.bind_texture(TEX, 5);
    c.image(TEX, 0, 0x8c43, [2, 1], 0, |x, _| {
        if x == 0 {
            [0, 0, 0, 1]
        } else {
            [6, 10, 188, 253]
        }
    });
    c.framebuffer_texture_2d(FB, COLOR, TEX, 5, 0);
    let mut dest = 0;
    c.gen_framebuffers(1, |_, id| dest = id);
    c.bind_framebuffer(FB, dest);
    renderbuffer(&mut c, COLOR, 0x8058, [1, 1]);
    renderbuffer(&mut c, COLOR + 7, 0x8c43, [1, 1]);
    let mut modes = outputs(COLOR);
    modes[3] = COLOR + 7;
    c.submit(&mut s, Fixed(State::DrawBuffers(modes)));
    c.submit(&mut s, Enable(0x8db9, true));
    c.bind_framebuffer(READ, source);
    c.blit_framebuffer(&mut s, [0, 0, 2, 1], [0, 0, 1, 1], 0x4000, 0x2601);
    c.bind_framebuffer(READ, dest);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(0, 0), [0, 0, 64, 127]));
    c.read_buffer(COLOR + 7);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(0, 0), [3, 5, 137, 127]));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn compressed_edge_blocks_and_redefinition() {
    let (mut c, mut s, _) = target();
    texture(&mut c, 5, [7, 5], [1; 4]);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    c.compressed_image(TEX, 0, 0x83f1, [7, 5], 0, None, 32, |offset, row| {
        assert!(offset == 0 || offset == 16);
        assert_eq!(row.len(), 16);
        row.fill(0);
    });
    let serial = c.textures.serial(5, 0xde1).unwrap();
    assert_ne!(c.framebuffer_status(FB), COMPLETE);
    c.compressed_image(TEX, 0, 0x83f1, [3, 1], 0, Some([4, 4]), 8, |offset, row| {
        assert_eq!(offset, 0);
        row.copy_from_slice(&[0, 0xf8, 0, 0, 0, 0, 0, 0]);
    });
    let p = &c.textures.attached(serial, 0).unwrap().pixels;
    assert_eq!(p.len(), 35);
    assert!(p[..32].iter().all(|&pixel| pixel == [0, 0, 0, 255]));
    assert_eq!(p[32..], [[255, 0, 0, 255]; 3]);
    assert_eq!(c.take_error(), 0);
    for (fmt, at, size, len, error) in [
        (0x83f1, [4, 4], [3, 1], 7, 0x501),
        (0x83f1, [4, 4], [4, 1], 8, 0x501),
        (0x83f1, [-4, 4], [3, 1], 8, 0x501),
        (0x83f1, [1, 0], [4, 4], 8, 0x502),
        (0x83f1, [0, 0], [3, 4], 8, 0x502),
        (0x83f0, [4, 4], [3, 1], 8, 0x502),
    ] {
        c.compressed_image(TEX, 0, fmt, size, 0, Some(at), len, |_, _| {
            panic!("invalid source consumed")
        });
        assert_eq!(c.take_error(), error);
    }
    c.generate_mipmap(&mut s, TEX);
    assert_eq!(c.take_error(), 0x502);
    c.sub_image(TEX, 0, [0, 0], [4, 4], |_, _| panic!("encoder unavailable"));
    assert_eq!(c.take_error(), 0x502);
    c.read_compressed(TEX, 0, |data| {
        assert_eq!(data.len(), 32);
        assert_eq!(data[25], 0xf8);
    });
    c.image(TEX, 0, 0x8058, [1, 1], 0, |_, _| [9; 4]);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    c.read_compressed(TEX, 0, |_| panic!("stale blocks"));
    assert_eq!(c.take_error(), 0x502);
    c.delete_texture(5);
    assert!(c.textures.attached(serial, 0).is_none());
}

#[test]
fn depth_updates_validate_before_reading_or_replacing_storage() {
    let (mut c, mut s, _) = target();
    texture(&mut c, 3, [8, 8], [0; 4]);
    c.depth_sub_image(TEX, 0, [0; 2], [1; 2], |_, _| panic!("wrong destination"));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.bind_texture(TEX, 5);
    c.parameter(TEX, 0x2801, 0x2600);
    c.depth_image(TEX, 0, 0x81a5, [4, 3], 0, |x, _| x as f32 - 0.5);
    c.framebuffer_texture_2d(FB, DEPTH, TEX, 5, 0);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    c.sub_image(TEX, 0, [0; 2], [1; 2], |_, _| panic!("color into depth"));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.image(TEX, 0, 0x81a6, [8; 2], 0, |_, _| {
        panic!("wrong external format")
    });
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.depth_image(TEX, 0, 0x8058, [8; 2], 0, |_, _| {
        panic!("wrong internal format")
    });
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.depth_sub_image(TEX, 0, [3, 0], [2, 1], |_, _| panic!("invalid extent"));
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.copy_sub_image(&mut s, TEX, 0, [0; 2], [1; 2], [1; 2]);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.with_target(&mut s, Access::Draw, |ctx, _| {
        assert!(ctx.textures.sampler().is_none())
    });
    assert!(c.textures.sampler().is_some());
    c.read_depth(&mut s, |p| {
        assert_eq!(p.size(), (4, 3));
        assert_eq!(p.depth_at(0, 0), 0.);
        assert_eq!(p.depth_at(1, 1), 32768. / 65535.);
        assert_eq!(p.depth_at(2, 2), 1.);
    });
    c.image(TEX, 0, 0x8058, [4, 3], 0, |_, _| [0; 4]);
    assert_eq!(c.framebuffer_status(FB), INCOMPLETE);
    c.read_depth(&mut s, |_| panic!("incomplete"));
    assert_eq!(c.take_error(), INVALID_FRAMEBUFFER_OPERATION);
}

#[test]
fn depth_mips_track_attachments_across_delete_and_name_reuse() {
    let (mut c, mut s, f) = target();
    c.submit(&mut s, Fixed(State::DrawBuffer(0)));
    c.read_buffer(0);
    c.bind_texture(TEX, 4);
    let serial = c.textures.serial(4, 0xde1).unwrap();
    c.depth_image(
        TEX,
        0,
        0x8cac,
        [5, 3],
        0,
        |x, _| if x < 2 { 0.125 } else { 0.625 },
    );
    c.framebuffer_texture_2d(FB, DEPTH, TEX, 4, 1);
    assert_eq!(c.framebuffer_status(FB), INCOMPLETE);
    assert!(c.textures.sampler().is_none());
    c.generate_mipmap(&mut s, TEX);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    c.read_depth(&mut s, |p| {
        assert_eq!(p.size(), (2, 1));
        assert_eq!(p.depth_at(0, 0), 0.125);
        assert_eq!(p.depth_at(1, 0), 0.625);
    });
    assert_eq!(
        c.textures.sampler().unwrap().lookup([0.5; 2], 16.),
        [0.375, 0.375, 0.375, 1.]
    );
    c.bind_framebuffer(FB, 0);
    c.delete_texture(4);
    c.bind_texture(TEX, 4);
    c.depth_image(TEX, 1, 0x8cac, [2, 1], 0, |_, _| 1.);
    c.bind_framebuffer(READ, f);
    c.read_depth(&mut s, |p| assert_eq!(p.depth_at(0, 0), 0.125));
    c.delete_framebuffers(1, |_| f);
    assert!(c.textures.attached(serial, 1).is_none());
    assert_eq!(c.textures.binding(), 4);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn generation_refreshes_attached_mips_and_preserves_levels_beyond_the_tail() {
    let (mut c, mut s, _) = target();
    texture(&mut c, 5, [5, 3], [8, 24, 48, 96]);
    c.image(TEX, 3, 0x8058, [1, 1], 0, |_, _| [1, 2, 3, 4]);
    c.framebuffer_texture_2d(FB, COLOR, TEX, 5, 1);
    assert_ne!(c.framebuffer_status(FB), COMPLETE);
    c.generate_mipmap(&mut s, TEX);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(1, 0), [8, 24, 48, 96]));
    c.sub_image(TEX, 0, [0, 0], [5, 3], |x, y| {
        [4 * x as u8, 16 * y as u8, 32, 255]
    });
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(1, 0), [8, 24, 48, 96]));
    c.generate_mipmap(&mut s, TEX);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(1, 0), [13, 16, 32, 255]));
    c.framebuffer_texture_2d(FB, COLOR, TEX, 5, 2);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(0, 0), [8, 16, 32, 255]));
    c.framebuffer_texture_2d(FB, COLOR, TEX, 5, 3);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(0, 0), [1, 2, 3, 4]));
    c.delete_texture(5);
    assert!(!c.is_texture(5));
    assert_ne!(c.framebuffer_status(FB), COMPLETE);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn deleted_names_and_inactive_attachments_have_distinct_lifetimes() {
    let (mut c, mut s, f) = target();
    texture(&mut c, 77, [8, 8], [1, 2, 3, 4]);
    let old = c.textures.serial(77, 0xde1).unwrap();
    let depth = renderbuffer(&mut c, DEPTH, 0x81a6, [8, 8]);
    let slot = c.targets.renderbuffer.unwrap();
    let mut second = 0;
    c.gen_framebuffers(1, |_, id| second = id);
    c.bind_framebuffer(FB, second);
    c.framebuffer_texture_2d(FB, COLOR, TEX, 77, 0);
    c.framebuffer_renderbuffer(FB, DEPTH, RB, depth);
    c.submit(&mut s, ClearRgba([1., 0., 0., 1.]));
    c.submit(&mut s, Clear(0x4100));
    c.delete_texture(77);
    c.delete_renderbuffers(1, |_| depth);
    assert_eq!(c.framebuffer_status(FB), 0x8cd7);
    assert!(!c.is_texture(77));
    assert!(!c.is_renderbuffer(depth));
    texture(&mut c, 77, [8, 8], [5, 6, 7, 8]);
    assert_eq!(renderbuffer(&mut c, DEPTH, 0x81a5, [8, 8]), depth);
    assert_ne!(c.targets.renderbuffer, Some(slot));
    c.bind_framebuffer(READ, f);
    assert_eq!(c.framebuffer_status(READ), COMPLETE);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(3, 3), [255, 0, 0, 255]));
    c.bind_framebuffer(READ, second);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(3, 3), [5, 6, 7, 8]));
    c.delete_framebuffers(1, |_| f);
    assert!(c.textures.attached(old, 0).is_none());
    assert_eq!(c.targets.buffers[slot].name, 0);
    assert_eq!(c.targets.buffers[slot].depth.capacity(), 0);
    assert_eq!(c.textures.binding(), 77);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn mismatched_sizes_clip_the_lower_left_and_keep_independent_strides() {
    let (mut c, mut s, _) = target();
    texture(&mut c, 7, [8, 6], [1, 2, 3, 4]);
    renderbuffer(&mut c, DEPTH, 0x81a5, [5, 9]);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    c.submit(&mut s, ClearRgba([0., 1., 0., 0.]));
    c.submit(&mut s, Clear(0x4100));
    c.submit(&mut s, Enable(0xb71, true));
    c.submit(&mut s, Enable(0xc11, true));
    c.submit(&mut s, Fixed(State::Scissor([1, 1, 7, 3])));
    for cmd in [
        Rgba([1., 0., 0., 1.]),
        Begin(6),
        Vertex([-1., -1., 0.]),
        Vertex([1., -1., 0.]),
        Vertex([1., 1., 0.]),
        Vertex([-1., 1., 0.]),
        End,
    ] {
        c.submit(&mut s, cmd);
    }
    c.framebuffer_renderbuffer(FB, DEPTH, RB, 0);
    c.read_surface(&mut s, |p| {
        assert_eq!(p.rgba(0, 0), [0, 255, 0, 0]);
        assert_eq!(p.rgba(4, 3), [255, 0, 0, 255]);
        assert_eq!(p.rgba(4, 4), [0, 255, 0, 0]);
        assert_eq!(p.rgba(5, 3), [1, 2, 3, 4]);
        assert_eq!(p.rgba(7, 5), [1, 2, 3, 4]);
    });
    let b = &c.targets.buffers[c.targets.renderbuffer.unwrap()];
    assert_eq!(b.depth[3 * 5 + 4], 32768. / 65535.);
    assert_eq!(b.depth[4 * 5 + 4], 1.);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn read_and_draw_modes_persist_and_failed_commands_leave_storage_alone() {
    let (mut c, mut s, f) = target();
    renderbuffer(&mut c, DEPTH, 0x81a6, [4, 4]);
    c.submit(&mut s, Fixed(State::DrawBuffer(0)));
    c.read_buffer(0);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    c.submit(&mut s, Clear(0x4100));
    c.read_depth(&mut s, |p| assert_eq!(p.depth_at(1, 1), 1.));
    c.read_surface(&mut s, |_| panic!("color read with GL_NONE"));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.bind_framebuffer(READ, 0);
    assert_eq!(c.state.read, 0x405);
    assert_eq!(c.state.draw, [0; COLORS]);
    c.bind_framebuffer(DRAW, 0);
    c.bind_framebuffer(FB, f);
    assert_eq!((c.state.read, c.state.draw), (0, [0; COLORS]));
    c.read_buffer(COLOR);
    c.submit(&mut s, Fixed(State::DrawBuffer(COLOR)));
    let color = renderbuffer(&mut c, COLOR, 0x8058, [4, 4]);
    c.submit(&mut s, ClearRgba([1., 1., 0., 1.]));
    c.submit(&mut s, Clear(0x4000));
    c.renderbuffer_storage(RB, 0x8058, -1, 8);
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.framebuffer_texture_2d(FB, COLOR, TEX, 9999, 0);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(
        c.attachment_parameter(FB, COLOR, 0x8cd1),
        Some(color as i32)
    );
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(3, 3), [255, 255, 0, 255]));
    c.framebuffer_renderbuffer(FB, DEPTH, RB, color);
    assert_eq!(c.framebuffer_status(FB), INCOMPLETE);
    c.submit(&mut s, Clear(0x4000));
    assert_eq!(c.take_error(), INVALID_FRAMEBUFFER_OPERATION);
    // SAFETY: no client arrays are enabled. The draw must be rejected
    // before entering Begin/End even with a zero vertex count.
    unsafe { c.draw(&mut s, 4, 0, 0, None) };
    assert_eq!(c.take_error(), INVALID_FRAMEBUFFER_OPERATION);
    assert!(c.outside());
    assert_eq!(s.rgba(3, 3), [0, 0, 0, 255]);
}

#[test]
fn destination_alpha_and_write_masks_survive_renderbuffer_switches() {
    let (mut c, mut s, _) = target();
    let color = renderbuffer(&mut c, COLOR, 0x8058, [8, 8]);
    for cmd in [
        ClearRgba([1., 0., 0., 0.]),
        Clear(0x4000),
        Enable(0xbe2, true),
        // RGB = src * (1 - dst.a) + dst * dst.a, alpha = src.a.
        Fixed(State::BlendSeparate([0x305, 0x304, 1, 0])),
        Rgba([0., 1., 0., 1.]),
        Begin(4),
        Vertex([-1., -1., 0.]),
        Vertex([1., -1., 0.]),
        Vertex([1., 1., 0.]),
        End,
    ] {
        c.submit(&mut s, cmd);
    }
    c.read_surface(&mut s, |p| {
        assert_eq!(p.rgba(6, 2), [0, 255, 0, 255]);
        assert_eq!(p.rgba(2, 6), [255, 0, 0, 0]);
    });
    c.framebuffer_renderbuffer(FB, COLOR, RB, 0);
    assert_eq!(c.framebuffer_status(FB), 0x8cd7);
    c.framebuffer_renderbuffer(FB, COLOR, RB, color);
    c.submit(&mut s, Fixed(State::ColorMask([false, false, false, true])));
    c.submit(&mut s, Clear(0x4000));
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(6, 2), [0, 255, 0, 0]));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn copied_levels_validate_formats_before_replacing_the_image() {
    let (mut c, mut s, _) = target();
    texture(&mut c, 9, [4, 4], [12, 34, 56, 78]);
    c.bind_texture(TEX, 11);
    c.image(TEX, 0, 0x8058, [1; 2], 0, |_, _| [77; 4]);
    for (fmt, code) in [
        (4, INVALID_ENUM),
        (0xffff, INVALID_ENUM),
        (0x8c43, INVALID_OPERATION),
        (0x83f1, INVALID_OPERATION),
        (0x88f0, INVALID_OPERATION),
    ] {
        c.submit(&mut s, CopyTexImage(TEX, 0, fmt, [0, 0, 2, 2], 0));
        assert_eq!(c.take_error(), code);
        assert_eq!(c.texture_read(TEX, 0).unwrap().color(0), [77; 4]);
    }
    c.bind_texture(TEX, 9);
    c.image(TEX, 0, 0x8c43, [4; 2], 0, |_, _| [12, 34, 56, 78]);
    c.bind_texture(TEX, 11);
    c.submit(&mut s, CopyTexImage(TEX, 0, 0x8058, [1, 1, 2, 2], 0));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.submit(&mut s, CopyTexImage(TEX, 0, 0x8c43, [1, 1, 2, 2], 0));
    assert_eq!(c.take_error(), 0);
    assert_eq!(c.texture_read(TEX, 0).unwrap().color(3), [12, 34, 56, 78]);
}

#[test]
fn subimage_list_resolves_bindings_and_reads_at_execution() {
    let (mut c, mut s, _) = target();
    texture(&mut c, 9, [4, 4], [12, 34, 56, 78]);
    for name in [10, 11] {
        c.bind_texture(TEX, name);
        c.image(TEX, 0, 0x8058, [2; 2], 0, |_, _| [0; 4]);
    }
    let copy = CopyTexSubImage(TEX, 0, [0, 1], [1, 1, 1, 1]);
    c.new_list(1, 0x1300);
    c.submit(&mut s, copy);
    c.end_list();
    assert_eq!(c.texture_read(TEX, 0).unwrap().color(2), [0; 4]);
    c.bind_texture(TEX, 10);
    c.submit(&mut s, Call(1));
    assert_eq!(c.texture_read(TEX, 0).unwrap().color(2), [12, 34, 56, 78]);
    c.bind_texture(TEX, 9);
    c.sub_image(TEX, 0, [1, 1], [1, 1], |_, _| [96; 4]);
    c.bind_texture(TEX, 11);
    c.submit(&mut s, Call(1));
    let image = c.texture_read(TEX, 0).unwrap();
    assert_eq!(image.color(2), [96; 4]);
    assert_eq!(image.color(3), [0; 4]);
    assert_eq!(c.take_error(), 0);
    c.new_list(2, 0x1300);
    c.submit(&mut s, Begin(4));
    for cmd in [copy, CopyTexImage(TEX, 0, 0x8058, [0, 0, 1, 1], 0)] {
        c.submit(&mut s, cmd);
        assert_eq!(c.take_error(), INVALID_OPERATION);
    }
    c.submit(&mut s, End);
    c.end_list();
    assert_eq!(c.take_error(), 0);
}

#[test]
fn texture_copy_uses_read_target_and_rejects_feedback() {
    let (mut c, mut s, _) = target();
    texture(&mut c, 9, [4, 4], [12, 34, 56, 78]);
    c.copy_sub_image(&mut s, TEX, 0, [0, 0], [0, 0], [1, 1]);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.bind_framebuffer(DRAW, 0);
    c.bind_texture(TEX, 11);
    c.image(TEX, 0, 0x8058, [1, 1], 0, |_, _| [0; 4]);
    c.copy_sub_image(&mut s, TEX, 0, [0, 0], [1, 1], [1, 1]);
    let serial = c.textures.serial(11, 0xde1).unwrap();
    assert_eq!(
        c.textures.attached(serial, 0).unwrap().pixels,
        [[12, 34, 56, 78]]
    );
    assert_eq!(c.take_error(), 0);
}

#[test]
fn clipping_preserves_original_mapping_and_ignores_unused_depth() {
    let (mut c, mut s, _) = target();
    texture(&mut c, 7, [8, 8], [12, 34, 56, 78]);
    renderbuffer(&mut c, DEPTH, 0x81a5, [1, 1]);
    c.bind_framebuffer(DRAW, 0);
    c.blit_framebuffer(&mut s, [-4, 0, 4, 8], [8, 0, 0, 8], 0x4000, 0x2601);
    assert_eq!(s.rgba(3, 7), [12, 34, 56, 255]);
    assert_eq!(s.rgba(4, 7), [0, 0, 0, 255]);
    c.submit(&mut s, Fixed(State::Scissor([6, 3, i32::MAX, 1])));
    c.submit(&mut s, Enable(0xc11, true));
    let huge = [i32::MIN, i32::MAX, i32::MAX, i32::MIN];
    c.blit_framebuffer(&mut s, huge, huge, 0x4000, 0x2600);
    assert_eq!(s.rgba(7, 3), [12, 34, 56, 255]);
    assert_eq!(s.rgba(5, 3), [0, 0, 0, 255]);
    assert_eq!(s.rgba(7, 2), [0, 0, 0, 255]);
    c.submit(&mut s, Enable(0xc11, false));
    c.bind_framebuffer(READ, 0);
    c.blit_framebuffer(&mut s, [0, 0, 4, 8], [4, 0, 8, 8], 0x4000, 0x2600);
    assert_eq!(s.rgba(7, 2), [12, 34, 56, 255]);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn retained_texture_survives_detaching_each_color_point_until_the_last() {
    let (mut c, mut s, f) = target();
    texture(&mut c, 42, [8, 8], [1, 2, 3, 4]);
    let old = c.textures.serial(42, 0xde1).unwrap();
    for i in [1, 7] {
        c.framebuffer_texture_2d(FB, COLOR + i, TEX, 42, 0);
    }
    c.framebuffer_texture_2d(FB, COLOR, TEX, 0, 0);
    c.submit(&mut s, Fixed(State::DrawBuffer(COLOR + 7)));
    c.read_buffer(COLOR + 7);
    c.bind_framebuffer(FB, 0);
    c.delete_texture(42);
    c.bind_texture(TEX, 42);
    c.image(TEX, 0, 0x8058, [8, 8], 0, |_, _| [9; 4]);
    c.bind_framebuffer(FB, f);
    c.framebuffer_texture_2d(FB, COLOR + 1, TEX, 42, 0);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(4, 3), [1, 2, 3, 4]));
    c.read_buffer(COLOR + 1);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(4, 3), [9; 4]));
    c.framebuffer_texture_2d(FB, COLOR + 7, TEX, 0, 0);
    assert!(c.textures.attached(old, 0).is_none());
    assert_eq!(c.framebuffer_status(FB), 0x8cdb);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn disabling_color_does_not_disable_occlusion_queries() {
    let (mut c, mut s, _) = target();
    texture(&mut c, 9, [8, 8], [1, 2, 3, 4]);
    c.submit(&mut s, Fixed(State::DrawBuffer(0)));
    let mut id = 0;
    c.gen_queries(1, |_, name| id = name);
    c.begin_query(0x8914, id);
    for cmd in [
        Begin(6),
        Vertex([-1., -1., 0.]),
        Vertex([1., -1., 0.]),
        Vertex([1., 1., 0.]),
        Vertex([-1., 1., 0.]),
        End,
    ] {
        c.submit(&mut s, cmd);
    }
    c.end_query(0x8914);
    assert_eq!(c.query_result(id, 0x8866), Some(64));
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(4, 3), [1, 2, 3, 4]));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn list_replay_resolves_new_draw_buffers_and_honors_disabled_slots() {
    let (mut c, mut s, _) = target();
    texture(&mut c, 4, [8, 8], [0; 4]);
    renderbuffer(&mut c, COLOR + 7, 0x8058, [8, 8]);
    let mut modes = [0; COLORS];
    modes[3] = COLOR + 7;
    c.new_list(1, 0x1300);
    c.submit(&mut s, Fixed(State::DrawBuffers(modes)));
    c.submit(&mut s, ClearBuffer(0x1800, 3, [1., 0., 0., 1.]));
    c.submit(&mut s, Fixed(State::DrawBuffer(0)));
    c.submit(&mut s, ClearRgba([1.; 4]));
    c.submit(&mut s, Clear(0x4000));
    c.end_list();
    c.submit(&mut s, Call(1));
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(1, 1), [0; 4]));
    c.read_buffer(COLOR + 7);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(1, 1), [255, 0, 0, 255]));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn indexed_blending_follows_the_draw_slot_and_preserves_state_on_error() {
    let (mut c, mut s, _) = target();
    texture(&mut c, 4, [8, 8], [0; 4]);
    renderbuffer(&mut c, COLOR + 1, 0x8058, [8, 8]);
    let mut routes = outputs(COLOR + 1);
    routes[7] = COLOR;
    c.submit(&mut s, Fixed(State::DrawBuffers(routes)));
    c.submit(&mut s, Enable(0xbe2, true));
    c.submit(&mut s, Fixed(State::Blend(1, 1)));
    c.submit(&mut s, Fixed(State::BlendSeparateAt(7, [1, 1, 0, 1])));
    c.submit(&mut s, Fixed(State::BlendEquationAt(7, [0x800b, 0x8006])));
    assert_eq!(c.take_error(), 0);
    c.submit(&mut s, Fixed(State::BlendEquationAt(7, [0x8006, 0])));
    assert_eq!(c.take_error(), crate::INVALID_ENUM);
    c.submit(&mut s, Fixed(State::BlendSeparateAt(7, [0, 0, 1, 2])));
    assert_eq!(c.take_error(), crate::INVALID_ENUM);
    assert_eq!(c.indexed_query(0x8009, 7), Some(([0x800b, 0, 0, 0], 1)));
    assert_eq!(c.query(0x8009), Some(([0x8006, 0, 0, 0], 1)));
    c.submit(&mut s, ClearRgba([0., 0., 1., 0.]));
    c.submit(&mut s, Clear(0x4000));
    rectangle(&mut c, &mut s, 1., 0., [1., 0., 0., 1.]);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(1, 1), [0, 0, 255, 0]));
    c.read_buffer(COLOR + 1);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(1, 1), [255, 0, 255, 255]));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn independent_slots_share_one_sample_count_and_reject_bad_indices() {
    let (mut c, mut s, _) = target();
    texture(&mut c, 4, [8, 8], [1, 2, 3, 4]);
    renderbuffer(&mut c, COLOR + 7, 0x8058, [8, 8]);
    let mut modes = outputs(COLOR);
    modes[7] = COLOR + 7;
    c.submit(&mut s, Fixed(State::DrawBuffers(modes)));
    c.submit(&mut s, Fixed(State::BlendAt(7, true)));
    assert!(!c.is_enabled(0xbe2));
    assert_eq!(c.query(0xbe2), Some(([0; 4], 1)));
    assert_eq!(c.indexed_query(0xbe2, 7), Some(([1, 0, 0, 0], 1)));
    c.submit(
        &mut s,
        Fixed(State::ColorMaskAt(0, [false, true, false, true])),
    );
    c.submit(&mut s, Fixed(State::ColorMaskAt(COLORS as u32, [false; 4])));
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert_eq!(c.indexed_query(0xc23, u32::MAX), None);
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert_eq!(c.indexed_query(0xc23, 7), Some(([1; 4], 4)));
    let mut id = 0;
    c.gen_queries(1, |_, name| id = name);
    c.begin_query(0x8914, id);
    for cmd in [
        Rgba([1.; 4]),
        Begin(6),
        Vertex([-1., -1., 0.]),
        Vertex([1., -1., 0.]),
        Vertex([1., 1., 0.]),
        Vertex([-1., 1., 0.]),
        End,
    ] {
        c.submit(&mut s, cmd);
    }
    c.end_query(0x8914);
    assert_eq!(c.query_result(id, 0x8866), Some(64));
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(1, 1), [1, 255, 3, 255]));
    c.read_buffer(COLOR + 7);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(1, 1), [255; 4]));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn incompatible_shader_outputs_and_out_of_bounds_writes_fail_compilation() {
    let mut p = crate::Programs::default();
    let shader = p.create(Some(0x8b30)).unwrap();
    for src in [
        "void main(){gl_FragData[0]=vec4(0.);gl_FragColor=vec4(1.);}",
        "void main(){gl_FragData[8]=vec4(0.);}",
        "#version 130\nout vec4 c;void main(){gl_FragData[2]=vec4(0.);c=vec4(1.);}",
    ] {
        p.source(shader, src.into()).unwrap();
        p.compile(shader).unwrap();
        assert_eq!(p.query(shader, true, 0x8b81), Ok(0));
        assert!(!p.text(shader, true, false).unwrap().is_empty());
    }
}

#[test]
fn offscreen_draws_share_window_sequence_and_reject_replays() {
    fn source(points: [[u16; 2]; 3]) -> Option<crate::Coverage> {
        assert_eq!(points, [[1, 8], [53, 9], [9, 54]]);
        let mut rows = [0; 64];
        rows[3] = 1 << 2;
        Some(crate::Coverage { sequence: 42, rows })
    }
    let (mut c, mut s, f) = target();
    texture(&mut c, 4, [8, 8], [0; 4]);
    renderbuffer(&mut c, COLOR + 7, 0x8058, [8, 8]);
    let mut modes = outputs(COLOR);
    modes[7] = COLOR + 7;
    c.submit(&mut s, Fixed(State::DrawBuffers(modes)));
    s.set_coverage_source(Some(source));
    let draw = |c: &mut Context, s: &mut Surface| {
        c.submit(s, Rgba([1.; 4]));
        c.submit(s, Begin(4));
        for (x, y) in [(1., 8.), (53., 9.), (9., 54.)] {
            c.submit(s, Vertex([x / 32. - 1., 1. - y / 32., 0.]));
        }
        c.submit(s, End);
    };
    draw(&mut c, &mut s);
    assert_eq!(s.coverage_stats(), (1, 42));
    for mode in [COLOR, COLOR + 7] {
        c.read_buffer(mode);
        c.read_surface(&mut s, |p| {
            assert_eq!(p.rgba(2, 4), [255; 4]);
            assert_eq!(p.rgba(1, 5), [0; 4]);
        });
    }
    c.bind_framebuffer(FB, 0);
    // Same sequence. The window must fall back with no additional tiles.
    draw(&mut c, &mut s);
    assert_eq!(s.rgba(1, 5), [255; 4]);
    assert_eq!(s.coverage_stats(), (1, 42));
    c.bind_framebuffer(FB, f);
    draw(&mut c, &mut s);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(1, 5), [255; 4]));
    assert_eq!(s.coverage_stats(), (1, 42));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn packed_texture_copy_mips_and_retained_attachment() {
    let (mut c, mut s, f) = target();
    texture(&mut c, 3, [4; 2], [0; 4]);
    c.packed_sub_image(TEX, 0, [0; 2], [1; 2], |_, _| panic!("color destination"));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.bind_texture(TEX, 5);
    c.packed_image(TEX, 0, 0x88f0, [4; 2], 0, |x, y| (1., (4 * y + x) as u8));
    c.framebuffer_texture_2d(FB, 0x821a, TEX, 5, 0);
    c.depth_sub_image(TEX, 0, [1, 2], [1; 2], |_, _| 0.);
    c.read_stencil(&mut s, true, |src| {
        assert_eq!(src.depth_at(1, 2), 0.);
        assert_eq!(src.stencil_at(1, 2), 9);
    });
    c.copy_sub_image(&mut s, TEX, 0, [0; 2], [0; 2], [1; 2]);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.bind_texture(TEX, 6);
    c.packed_image(TEX, 0, 0x8cad, [2; 2], 0, |_, _| (0.25, 99));
    c.copy_sub_image(&mut s, TEX, 0, [0; 2], [1, 2], [2; 2]);
    c.generate_mipmap(&mut s, TEX);
    assert_eq!(c.texture_level(TEX, 1, 0x88f1), Some(8));
    c.parameter(TEX, 0x2801, 0x2700);
    assert!(c.textures.sampler().is_some());
    c.depth_image(TEX, 1, 0x8cac, [1; 2], 0, |_, _| 1.);
    assert!(c.textures.sampler().is_none());
    c.generate_mipmap(&mut s, TEX);
    c.framebuffer_texture_2d(FB, 0x821a, TEX, 6, 1);
    c.read_stencil(&mut s, true, |src| {
        assert_eq!(src.depth_at(0, 0), 0.75);
        assert_eq!(src.stencil_at(0, 0), 0);
    });
    c.framebuffer_texture_2d(FB, 0x821a, TEX, 6, 0);
    c.bind_framebuffer(FB, 0);
    c.delete_texture(6);
    c.bind_texture(TEX, 6);
    c.image(TEX, 0, 0x8058, [1; 2], 0, |_, _| [0; 4]);
    c.bind_framebuffer(FB, f);
    c.read_stencil(&mut s, true, |src| {
        assert_eq!(src.depth_at(0, 0), 0.);
        assert_eq!(src.stencil_at(0, 0), 9);
        assert_eq!(src.stencil_at(1, 1), 14);
    });
    c.framebuffer_texture_2d(FB, 0x821a, TEX, 6, 0);
    assert_eq!(c.framebuffer_status(FB), INCOMPLETE);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn stencil_plane_survives_deletion_reuse_and_redefinition() {
    let (mut c, mut s, f) = target();
    texture(&mut c, 5, [4, 4], [0; 4]);
    let old = renderbuffer(&mut c, 0x821a, 0x88f0, [7, 6]);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    assert_eq!(c.renderbuffer_parameter(RB, 0x8d55), Some(8));
    c.submit(&mut s, Fixed(State::ClearStencil(0xab)));
    c.submit(&mut s, Clear(0x400));
    c.bind_framebuffer(FB, 0);
    c.delete_renderbuffers(1, |_| old);
    assert!(!c.is_renderbuffer(old));
    let mut name = 0;
    c.gen_renderbuffers(1, |_, id| name = id);
    assert_eq!(name, old);
    c.bind_renderbuffer(RB, name);
    c.renderbuffer_storage(RB, 0x8d48, 4, 4);
    c.bind_framebuffer(FB, f);
    c.framebuffer_renderbuffer(FB, DEPTH, RB, 0);
    assert_eq!(c.draw_bits(0x8217), 8);
    assert_eq!(c.targets.buffers[0].stencil[3 * 7 + 3], 0xab);
    c.framebuffer_renderbuffer(FB, 0x8d20, RB, name);
    assert_eq!(c.targets.buffers[0].name, 0);
    c.renderbuffer_storage(RB, 0x8058, 4, 4);
    assert_eq!(c.framebuffer_status(FB), INCOMPLETE);
    c.renderbuffer_storage(RB, 0x8cad, 4, 4);
    c.framebuffer_renderbuffer(FB, 0x821a, RB, name);
    assert_eq!(c.framebuffer_status(FB), COMPLETE);
    assert_eq!(c.draw_bits(0x8216), 32);
    assert_eq!(c.draw_bits(0x8217), 8);
    c.delete_renderbuffers(1, |_| name);
    assert_eq!(c.draw_bits(0x8217), 0);
    assert_eq!(c.draw_bits(0x8216), 0);
}

#[test]
fn stencil_runs_once_before_queries_and_color_broadcast() {
    let (mut c, mut s, _) = target();
    texture(&mut c, 5, [8, 8], [0; 4]);
    renderbuffer(&mut c, COLOR + 7, 0x8058, [9, 8]);
    renderbuffer(&mut c, STENCIL, 0x8d48, [11, 9]);
    let mut modes = outputs(COLOR);
    modes[7] = COLOR + 7;
    c.submit(&mut s, Fixed(State::DrawBuffers(modes)));
    c.submit(&mut s, Enable(0xb90, true));
    let mut id = 0;
    c.gen_queries(1, |_, name| id = name);
    let mut draw = |value, func, reference, ops, expected, count| {
        c.submit(&mut s, ClearStencilBuffer(None, value));
        c.submit(
            &mut s,
            Fixed(State::StencilFunc(0x408, func, reference, 255)),
        );
        c.submit(&mut s, Fixed(State::StencilOp(0x408, ops)));
        c.begin_query(0x8914, id);
        for cmd in [
            Rgba([1.; 4]),
            Begin(6),
            Vertex([-1., -1., 0.]),
            Vertex([1., -1., 0.]),
            Vertex([1., 1., 0.]),
            Vertex([-1., 1., 0.]),
            End,
        ] {
            c.submit(&mut s, cmd);
        }
        c.end_query(0x8914);
        assert_eq!(c.query_result(id, 0x8866), Some(count));
        for mode in [COLOR, COLOR + 7] {
            c.read_buffer(mode);
            c.read_surface(&mut s, |p| {
                for y in 0..8 {
                    for x in 0..8 {
                        assert_eq!(p.stencil_at(x, y), expected);
                        assert_eq!(p.rgba(x, y), if count == 0 { [0; 4] } else { [255; 4] });
                    }
                }
            });
        }
        assert_eq!(c.take_error(), 0);
    };
    // LESS means reference < stored. A missing depth plane always passes.
    draw(4, 0x201, 5, [0, 0x1e00, 0x1e02], 0, 0);
    draw(4, 0x201, 3, [0, 0x1e00, 0x1e02], 5, 64);
    draw(255, 0x207, 0, [0, 0, 0x1e02], 255, 64);
    draw(0, 0x207, 0, [0, 0, 0x1e03], 0, 64);
    draw(77, 0x207, 999, [0, 0, 0x1e01], 255, 64);
    draw(77, 0x207, -1, [0, 0, 0x1e01], 0, 64);
}

#[test]
fn window_stencil_keeps_unmasked_bits_across_draws_and_blits() {
    let mut c = Context::window(8, 8, true);
    let mut s = Surface::window(true);
    assert!(s.resize(8, 8));
    assert!(c.compatible(&s));
    assert!(!Context::new(8, 8).compatible(&s));
    assert!(!c.compatible(&Surface::default()));
    assert_eq!((c.draw_bits(0x8216), c.draw_bits(0x8217)), (24, 8));
    for cmd in [
        Fixed(State::ClearDepth(0.75)),
        Fixed(State::ClearStencil(0x55)),
        Clear(0x4500),
        Enable(0xc11, true),
        Fixed(State::Scissor([1, 1, 6, 3])),
        Fixed(State::StencilMask(0x408, 15)),
        Fixed(State::ClearStencil(0x3e)),
        Clear(0x400),
        Enable(0xc11, false),
        Enable(0xb90, true),
        Fixed(State::StencilMask(0x408, 255)),
        Fixed(State::StencilFunc(0x408, 0x202, 14, 15)),
        Fixed(State::StencilOp(0x408, [0x1e00, 0x1e00, 0x1e02])),
        Fixed(State::ColorMask([false; 4])),
    ] {
        c.submit(&mut s, cmd);
    }
    rectangle(&mut c, &mut s, 1., 0., [1.; 4]);
    let check = |s: &Surface, flip: bool| {
        for y in 0..8 {
            for x in 0..8 {
                let inside = (1..7).contains(&x) && (1..4).contains(&y);
                let row = if flip { 7 - y } else { y };
                assert_eq!(s.stencil_at(x, row), if inside { 0x5f } else { 0x55 });
                assert_eq!(s.depth_at(x, row), 0xbfffff as f32 / 16777215.);
            }
        }
    };
    check(&s, false);
    let mut fb = 0;
    c.gen_framebuffers(1, |_, id| fb = id);
    c.bind_framebuffer(FB, fb);
    renderbuffer(&mut c, COLOR, 0x8058, [8, 8]);
    renderbuffer(&mut c, DEPTH_STENCIL, 0x88f0, [8, 8]);
    c.bind_framebuffer(READ, 0);
    let full = [0, 0, 8, 8];
    c.blit_framebuffer(&mut s, full, [0, 8, 8, 0], 0x500, 0x2600);
    c.bind_framebuffer(READ, fb);
    c.read_stencil(&mut s, true, |p| check(p, true));
    c.bind_framebuffer(DRAW, 0);
    c.submit(&mut s, Fixed(State::ClearStencil(1)));
    c.submit(&mut s, Clear(0x400));
    assert_eq!(s.stencil_at(3, 2), 1);
    c.blit_framebuffer(&mut s, full, [0, 8, 8, 0], 0x400, 0x2600);
    check(&s, false);
    assert_eq!(c.take_error(), 0);
    assert!(!s.resize(4097, 1));
    check(&s, false);
    assert!(s.resize(12, 5));
    c.submit(&mut s, Clear(0x400));
    assert_eq!(s.stencil_at(11, 4), 1);
}

#[test]
fn copy_pixels_resolves_read_and_draw_attachments_at_execution() {
    let (mut c, mut s, fb) = target();
    texture(&mut c, 1, [8, 8], [255, 0, 0, 255]);
    c.new_list(4, 0x1300);
    c.submit(&mut s, CopyPixels([2, 2, 2, 1], 0x1800));
    c.end_list();
    c.bind_framebuffer(DRAW, 0);
    c.submit(&mut s, WindowPos([1., 1., 0.5, 1.]));
    c.submit(&mut s, Call(4));
    assert_eq!(s.rgba(1, 1), [255, 0, 0, 255]);
    c.bind_framebuffer(READ, 0);
    c.bind_framebuffer(DRAW, fb);
    c.submit(&mut s, WindowPos([2., 2., 0.5, 1.]));
    c.submit(&mut s, CopyPixels([0, 0, 2, 1], 0x1800));
    c.bind_framebuffer(READ, fb);
    c.bind_framebuffer(DRAW, 0);
    c.submit(&mut s, Call(4));
    assert_eq!(s.rgba(2, 2), [0, 0, 0, 255]);
    assert_eq!(s.rgba(3, 2), [0, 0, 0, 255]);
    c.submit(&mut s, CopyPixels([0, 0, 1, 1], 0x1801));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.bind_framebuffer(DRAW, fb);
    c.draw_pixels(&mut s, [1, 1], |_, _| 1u8);
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

#[test]
fn packed_pixel_writes_honor_front_stencil_and_depth_masks_and_restore_scissor() {
    let (mut c, mut s, _) = target();
    renderbuffer(&mut c, COLOR, 0x8058, [8, 8]);
    renderbuffer(&mut c, DEPTH_STENCIL, 0x88f0, [8, 8]);
    for cmd in [
        Fixed(State::ClearStencil(0xa0)),
        Clear(0x4500),
        Fixed(State::StencilMask(0x404, 15)),
        Fixed(State::DepthMask(false)),
        Enable(0xc11, true),
        Fixed(State::Scissor([1, 0, 2, 1])),
        Enable(0xb90, true),
        Fixed(State::StencilFunc(0x408, 0x200, 0, 255)),
    ] {
        c.submit(&mut s, cmd);
    }
    c.draw_pixels(&mut s, [4, 1], |x, _| (0.25f32, 0x54 + x as u8));
    assert_eq!(c.query(0xc10).unwrap().0, [1, 0, 2, 1]);
    c.read_stencil(&mut s, true, |p| {
        assert_eq!(p.stencil_at(0, 0), 0xa0);
        assert_eq!(p.stencil_at(1, 0), 0xa5);
        assert_eq!(p.stencil_at(2, 0), 0xa6);
        assert_eq!(p.stencil_at(3, 0), 0xa0);
        assert_eq!(p.depth_at(1, 0), 1.);
    });
    c.submit(&mut s, Fixed(State::DepthMask(true)));
    c.submit(&mut s, Enable(0xc11, false));
    c.draw_pixels(&mut s, [1, 1], |_, _| (0.25f32, 0x99u8));
    c.submit(&mut s, WindowPos([4., 3., 1., 1.]));
    c.submit(&mut s, CopyPixels([0, 0, 1, 1], 0x84f9));
    c.read_stencil(&mut s, true, |p| {
        assert_eq!(p.stencil_at(4, 3), 0xa9);
        assert!((p.depth_at(4, 3) - 0.25).abs() < 0.00001);
    });
    assert_eq!(c.take_error(), 0);
}
