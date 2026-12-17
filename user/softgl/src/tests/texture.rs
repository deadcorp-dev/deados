use super::target;
use crate::{Command::*, Fixed as State, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE};
const TEX: u32 = 0xde1;

#[test]
fn scissor_restricts_lines_and_normal_transform_handles_nonuniform_scale() {
    let (mut c, mut s) = target();
    for cmd in [
        Enable(0xc11, true),
        Fixed(State::Scissor([0, 0, 16, 8])),
        Begin(1),
        Vertex([-1., 0.5, 0.]),
        Vertex([1., 0.5, 0.]),
        Vertex([-1., -0.5, 0.]),
        Vertex([1., -0.5, 0.]),
        End,
    ] {
        c.submit(&mut s, cmd)
    }
    assert_eq!(s.pixels()[4 * 16 + 8], 0);
    assert_eq!(s.pixels()[12 * 16 + 8], 0xffffff);
    let mut m = crate::math::ID;
    m[0][0] = 2.;
    m[1][1] = 0.5;
    m[2][3] = 20.;
    assert_eq!(crate::math::normal(m, [1., 1., 1.]), [0.5, 2., 1.]);
}

#[test]
fn point_depth_preserves_the_stored_bits_and_rejects_filtered_comparisons() {
    use crate::texture::SampleUse::{Shadow, Texture};
    let (mut c, _) = target();
    let point = |_: [[i32; 2]; 3], _: [[i32; 3]; 3], src: &[u32; 256], out: &mut [u32]| {
        out.fill(src[0]);
        Some(crate::Coverage {
            sequence: if src[0] == 0.75f32.to_bits() { 2 } else { 1 },
            rows: [1; 64],
        })
    };
    let sample = |c: &crate::Context, usage, span| {
        let mut provider = crate::CoverageSource::default()
            .with_sampler(point)
            .with_linear(|_, _, _, _| panic!("filtered depth bytes"))
            .with_mip_samplers(point, |_, _, _, _| panic!("filtered depth mip"));
        let tile = c.textures.sampler().unwrap().device_tile(
            &mut provider,
            [[0., 0.], [8., 0.], [0., 8.]],
            [[0., 0.], [span, span], [0., 0.]],
            [1.; 3],
            usage,
            true,
        );
        if let Some(tile) = &tile {
            assert_eq!(tile.color(1, 0), None);
        }
        (tile.and_then(|tile| tile.color(0, 0)), provider.stats().0)
    };
    c.parameter(TEX, 0x2800, 0x2600);
    c.parameter(TEX, 0x2801, 0x2600);
    let z = f32::from_bits(0.5f32.to_bits() + 1);
    for (format, bits) in [(0x81a5, 16), (0x81a6, 24), (0x8cac, 32)] {
        c.depth_image(TEX, 0, format, [2; 2], 0, |_, _| z);
        let value = crate::raster::quantize_depth(z, bits);
        for (mode, rgba) in [
            (0x1903, [value, 0., 0., 1.]),
            (0x1906, [0., 0., 0., value]),
            (0x1909, [value, value, value, 1.]),
            (0x8049, [value; 4]),
        ] {
            c.parameter(TEX, 0x884b, mode);
            assert_eq!(sample(&c, Texture, 0.), (Some(rgba), 1));
        }
    }
    let shadow = Shadow { projected: false };
    assert_eq!(sample(&c, shadow, 0.), (None, 0));
    c.depth_image(TEX, 1, 0x8cac, [1; 2], 0, |_, _| 0.75);
    c.parameter(TEX, 0x2801, 0x2702);
    // U and V each advance by one texel along X, so rho^2 = 2 and LOD = 0.5.
    let mixed = z + (0.75 - z) * 0.5;
    assert_eq!(sample(&c, Texture, 4.), (Some([mixed; 4]), 2));
    c.parameter(TEX, 0x884c, 0x884e);
    assert_eq!(sample(&c, Texture, 0.), (None, 0));
    assert_eq!(sample(&c, shadow, 4.), (None, 0));
    assert_eq!(sample(&c, shadow, 0.), (Some([z; 4]), 1));
    c.parameter(TEX, 0x2800, 0x2601);
    assert_eq!(sample(&c, shadow, 0.), (None, 0));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn depth_comparison_precedes_filtering_and_uses_the_reference_coordinate() {
    let (mut c, mut s) = target();
    c.depth_image(
        TEX,
        0,
        0x8cac,
        [2, 1],
        0,
        |x, _| if x == 0 { 0.25 } else { 0.75 },
    );
    c.parameter(TEX, 0x2801, 0x2601);
    c.parameter(TEX, 0x884c, 0x884e);
    let sample =
        |c: &crate::Context, r| c.textures.sampler().unwrap().shadow([0.5; 2], 0., r, true);
    assert_eq!(sample(&c, 0.5), [0.5; 4]);
    for (func, expected) in [0., 0.5, 0.5, 1., 0., 0.5, 0.5, 1.].into_iter().enumerate() {
        c.parameter(TEX, 0x884d, 0x200 + func as u32);
        assert_eq!(sample(&c, 0.25), [expected; 4]);
    }
    for (key, bad) in [(0x884c, 1), (0x884d, 0x208), (0x884b, 0x1908)] {
        c.parameter(TEX, key, bad);
        assert_eq!(c.take_error(), INVALID_ENUM);
        assert_eq!(sample(&c, 0.5), [1.; 4]);
    }
    c.parameter(TEX, 0x884d, 0x203);
    c.parameter(TEX, 0x2800, 0x2600);
    c.parameter(TEX, 0x2801, 0x2600);
    for cmd in [
        Enable(TEX, true),
        Tex([0.5, 1., 1., 2.]),
        Begin(6),
        Vertex([-1., -1., 0.]),
        Vertex([1., -1., 0.]),
        Vertex([1., 1., 0.]),
        Vertex([-1., 1., 0.]),
        End,
    ] {
        c.submit(&mut s, cmd);
    }
    // s/q selects the first texel. r/q = 0.5 must fail against 0.25.
    assert_eq!(s.pixels()[8 * 16 + 8], 0);
    for cmd in [
        Tex([1.5, 1., 1., 2.]),
        Begin(6),
        Vertex([-1., -1., 0.]),
        Vertex([1., -1., 0.]),
        Vertex([1., 1., 0.]),
        Vertex([-1., 1., 0.]),
        End,
    ] {
        c.submit(&mut s, cmd);
    }
    assert_eq!(s.pixels()[8 * 16 + 8], 0xffffff);
    c.depth_image(TEX, 0, 0x81a6, [1, 1], 0, |_, _| 1.);
    assert_eq!(sample(&c, 1.25), [1.; 4]);
    c.depth_image(TEX, 0, 0x8cac, [1, 1], 0, |_, _| 1.);
    assert_eq!(sample(&c, 1.25), [0.; 4]);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn generated_names_and_sparse_binding_are_context_local() {
    let (mut c, mut s) = target();
    let (mut other, _) = target();
    c.submit(&mut s, Fixed(State::Bind(TEX, 8001)));
    let mut ids = [0; 2];
    c.gen_textures(ids.len(), |i, id| ids[i] = id);
    assert_ne!(ids[0], 0);
    assert_ne!(ids[0], ids[1]);
    assert!(!c.is_texture(ids[0]));
    assert!(!other.is_texture(8001));
    assert_eq!(c.query(0x8069).unwrap().0[0], 8001);
    c.delete_texture(ids[1]);
    assert_eq!(c.query(0x8069).unwrap().0[0], 8001);
    c.delete_texture(8001);
    assert_eq!(c.query(0x8069).unwrap().0[0], 0);
    assert!(!c.is_texture(8001));
    assert_eq!(c.take_error(), 0)
}

#[test]
fn mip_completeness_wrap_and_update_errors() {
    let (mut c, mut s) = target();
    c.image(TEX, 0, 4, [2, 2], 0, |x, _| {
        if x == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 255, 0, 255]
        }
    });
    assert!(c.textures.sampler().is_none());
    c.image(TEX, 1, 4, [1, 1], 0, |_, _| [0, 0, 255, 255]);
    c.submit(&mut s, Fixed(State::Parameter(TEX, 0x2801, 0x2700)));
    let tex = c.textures.sampler().unwrap();
    assert_eq!(tex.apply([0.75, 0.5], 4., [1.; 4], 0.), [0., 0., 1., 1.]);
    assert_eq!(tex.apply([-0.25, 0.5], 0., [1.; 4], 0.), [0., 1., 0., 1.]);
    assert_eq!(tex.apply([0., 0.5], 0., [1.; 4], 0.), [0.5, 0.5, 0., 1.]);
    c.sub_image(TEX, 0, [1, 0], [2, 1], |_, _| panic!());
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.image(TEX, 0, 4, [4097, 2], 0, |_, _| panic!());
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.image(TEX, 99, 4, [2, 2], 0, |_, _| panic!());
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.image(0, 0, 4, [2, 2], 0, |_, _| panic!());
    assert_eq!(c.take_error(), INVALID_ENUM);
    assert_eq!(
        c.textures
            .sampler()
            .unwrap()
            .apply([0.25, 0.5], 0., [1.; 4], 0.),
        [1., 0., 0., 1.]
    );
}

#[test]
fn indexed_arrays_compile_owned_values_and_reject_bad_draws() {
    let (mut c, mut s) = target();
    c.client(0x8074, true);
    let list = c.gen_lists(1);
    c.new_list(list, 0x1300);
    {
        let v = [[-1f32, -1.], [1., -1.], [0., 1.]];
        c.pointer(0x8074, 2, 0x1406, 0, v.as_ptr().cast());
        // SAFETY: all three indices name complete two-float records.
        unsafe { c.draw(&mut s, 4, 0, 3, Some((0x1401, [0u8, 1, 2].as_ptr()))) };
    }
    c.end_list();
    c.pointer(0x8074, 2, 0x1406, 0, core::ptr::null());
    c.submit(&mut s, Call(list));
    assert_eq!(s.pixels()[136], 0xffffff);
    assert_eq!(c.take_error(), 0);
    // Negative counts must fail before dereferencing any client data.
    unsafe { c.draw(&mut s, 4, 0, -1, None) }
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.submit(&mut s, Begin(4));
    c.image(TEX, 0, 4, [2, 2], 0, |_, _| panic!());
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.submit(&mut s, End);
}

#[test]
fn alpha_rejection_precedes_depth_writes_and_scissor_clips_clear() {
    let (mut c, mut s) = target();
    for cmd in [
        Enable(0xbc0, true),
        Fixed(State::Alpha(0x204, 0.5)),
        Enable(0xb71, true),
        Rgba([1., 0., 0., 0.]),
        Begin(4),
        Vertex([-1., -1., -0.8]),
        Vertex([1., -1., -0.8]),
        Vertex([0., 1., -0.8]),
        End,
    ] {
        c.submit(&mut s, cmd)
    }
    super::triangle(&mut c, &mut s, 0., [0., 1., 0.]);
    assert_eq!(s.pixels()[136], 0xff00);
    for cmd in [
        Enable(0xc11, true),
        Fixed(State::Scissor([-2, -2, 10, 10])),
        ClearColor([1., 0., 0.]),
        Clear(0x4000),
    ] {
        c.submit(&mut s, cmd)
    }
    assert_eq!(s.pixels()[135], 0xff0000);
    assert_eq!(s.pixels()[136], 0xff00);
    assert_eq!(s.pixels()[0], 0);
    assert_eq!(c.take_error(), 0);
}
