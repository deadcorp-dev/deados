use super::target;
use crate::{Command::*, Fixed as State, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE};
const TEX: u32 = 0xde1;

#[test]
fn image_handles_follow_content_mips_and_object_lifetime() {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static RELEASED: AtomicU32 = AtomicU32::new(0);
    fn release(id: u32) {
        assert_eq!(RELEASED.fetch_or(1 << id, Relaxed) & (1 << id), 0);
    }
    let (mut c, mut s) = target();
    let retain = |c: &crate::Context, id: u32| {
        c.textures
            .list_texture(&[])
            .unwrap()
            .retain_image(|| Some(id), release)
    };
    c.bind_texture(TEX, 7);
    c.image(TEX, 0, 0x8058, [2, 2], 0, |_, _| [128; 4]);
    c.parameter(TEX, 0x2801, 0x2600);
    assert_eq!(retain(&c, 0), None);
    assert_eq!(retain(&c, 1), Some(1));
    c.parameter(TEX, 0x2801, 0x2601);
    c.parameter(TEX, 0x2802, 0x812f);
    assert_eq!(retain(&c, 2), Some(1));
    c.generate_mipmap(&mut s, TEX);
    c.parameter(TEX, 0x2801, 0x2700);
    assert_eq!(retain(&c, 2), Some(2));
    c.parameter(TEX, 0x2801, 0x2703);
    assert_eq!(retain(&c, 3), Some(2));
    c.parameter(TEX, 0x2801, 0x2601);
    assert_eq!(retain(&c, 3), Some(3));
    c.sub_image(TEX, 1, [0, 0], [1, 1], |_, _| [19; 4]);
    assert_eq!(RELEASED.load(Relaxed), 14);
    c.parameter(TEX, 0x2801, 0x2703);
    assert_eq!(c.textures.list_texture(&[]).unwrap().levels[1][0], [19; 4]);
    assert_eq!(retain(&c, 4), Some(4));
    let serial = c.textures.serial(7).unwrap();
    c.textures.attached_mut(serial, 0).unwrap().pixels[0] = [1; 4];
    assert_eq!(retain(&c, 5), Some(5));
    c.delete_texture(7);
    assert_eq!(RELEASED.load(Relaxed), 62);
    c.bind_texture(TEX, 7);
    c.parameter(TEX, 0x2801, 0x2601);
    c.image(TEX, 0, 0x8058, [2, 2], 0, |_, _| [128; 4]);
    assert_eq!(retain(&c, 6), Some(6));
    for id in [8, 9] {
        c.bind_texture(TEX, id);
        c.parameter(TEX, 0x2801, 0x2600);
        c.image(TEX, 0, 0x8058, [1, 1], 0, |_, _| [20; 4]);
        assert_eq!(retain(&c, id), Some(id));
    }
    assert_eq!(RELEASED.load(Relaxed), 126);
    c.bind_texture(TEX, 8);
    assert_eq!(retain(&c, 10), Some(8));
    assert_eq!(c.take_error(), 0);
    drop(c);
    assert_eq!(RELEASED.load(Relaxed), 126 | (1 << 8) | (1 << 9));
}

#[test]
fn list_sampler_requires_complete_mips_and_preserves_filters() {
    let (mut c, _) = target();
    c.parameter(TEX, 0x2800, 0x2601);
    c.image(TEX, 0, 0x8058, [7, 3], 0, |_, _| [1; 4]);
    c.image(TEX, 1, 0x8058, [3, 1], 0, |_, _| [2; 4]);
    assert!(c.textures.list_texture(&[]).is_none());
    c.image(TEX, 2, 0x8058, [1, 1], 0, |_, _| [3; 4]);
    for filter in 0x2700..=0x2703 {
        c.parameter(TEX, 0x2801, filter);
        let t = c.textures.list_texture(&[]).unwrap();
        assert_eq!(t.linear, filter & 1 != 0);
        assert!(t.mag_linear);
        assert_eq!(t.mip_linear, Some(filter & 2 != 0));
        assert_eq!(t.levels.map(|s| s.len()), [21, 3, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(t.levels[2][0], [3; 4]);
    }
    c.image(TEX, 1, 0x8058, [2, 1], 0, |_, _| [2; 4]);
    assert!(c.textures.list_texture(&[]).is_none());
    c.parameter(TEX, 0x2801, 0x2600);
    let t = c.textures.list_texture(&[]).unwrap();
    assert_eq!(t.mip_linear, None);
    assert!(t.levels[1].is_empty());
    assert_eq!(c.take_error(), 0);
}

#[test]
fn linear_immediate_batch_resolves_before_disabling_texture() {
    let (mut c, mut s) = target();
    c.image(TEX, 0, 0x8051, [128, 1], 0, |_, _| [64, 32, 16, 0]);
    c.parameter(TEX, 0x2801, 0x2601);
    c.parameter(TEX, 0x2803, 0x812f);
    c.submit(&mut s, Enable(0xb71, true));
    c.submit(&mut s, Enable(TEX, true));
    s.set_list_renderer(16, 36, |v, _, texture, _, _, out| {
        let t = texture.unwrap();
        assert!(t.linear);
        assert_eq!(t.clamp, [false, true]);
        assert_eq!(t.size, [128, 1]);
        assert_eq!(t.coords.len(), v.len());
        assert_eq!(t.levels[0][127], [64, 32, 16, 255]);
        out[256..].fill(1f32.to_bits());
        out[136] = 0x112233;
        out[256 + 136] = 0.5f32.to_bits();
        true
    });
    for cmd in [
        Begin(4),
        Vertex([-1., -1., 0.]),
        Vertex([1., -1., 0.]),
        Vertex([0., 1., 0.]),
        End,
    ] {
        assert!(c.submit_grouped(&mut s, cmd));
    }
    assert!(!c.submit_grouped(&mut s, Enable(TEX, false)));
    assert_eq!(s.pixels()[136], 0x112233);
    assert_eq!(s.depth_at(8, 7), 0.5);
    c.image(TEX, 0, 0x8051, [257, 1], 0, |_, _| [255; 4]);
    c.submit(&mut s, Enable(TEX, true));
    assert!(!c.submit_grouped(&mut s, Begin(4)));
    c.submit(&mut s, End);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn textured_batch_preserves_coords_and_replays_after_rejection() {
    let (mut c, mut s) = target();
    c.image(TEX, 0, 0x8058, [2, 2], 0, |x, y| {
        [x as u8 * 255, y as u8 * 255, 0, 255]
    });
    c.parameter(TEX, 0x2801, 0x2600);
    c.parameter(TEX, 0x2800, 0x2600);
    c.parameter(TEX, 0x2802, 0x812f);
    c.submit(&mut s, Enable(0xb71, true));
    c.submit(&mut s, Enable(TEX, true));
    s.set_list_renderer(16, 36, |_, _, texture, _, _, _| {
        let t = texture.unwrap();
        assert_eq!(t.size, [2, 2]);
        assert_eq!(t.levels[0][1], [255, 0, 0, 255]);
        assert_eq!(t.clamp, [true, false]);
        assert!(!t.linear);
        false
    });
    let triangle = |q| {
        [
            Begin(4),
            Tex([0.75 * q, 0.25 * q, 0., q]),
            Vertex([-1., -1., 0.]),
            Vertex([1., -1., 0.]),
            Vertex([0., 1., 0.]),
            End,
        ]
    };
    let id = c.gen_lists(1);
    c.new_list(id, 0x1300);
    for cmd in triangle(1.) {
        c.submit(&mut s, cmd);
    }
    c.end_list();
    assert!(c.submit_grouped(&mut s, Call(id)));
    assert!(s.present_lists(&c, |_, _, t, _, _| {
        t.unwrap().coords == [[0.75f32.to_bits(), 0.25f32.to_bits()]; 3]
    }));
    s.finish_list_batch(&mut c);
    assert_eq!(s.pixels()[136], 0xff0000);
    c.submit(&mut s, Clear(0x4100));
    s.set_list_renderer(16, 36, |_, _, _, _, _, _| {
        panic!("projective coordinates require replay")
    });
    for cmd in triangle(2.) {
        assert!(c.submit_grouped(&mut s, cmd));
    }
    assert!(!s.present_lists(&c, |_, _, _, _, _| panic!("projective present")));
    s.finish_list_batch(&mut c);
    assert_eq!(s.pixels()[136], 0xff0000);
    for min in 0x2700..=0x2703 {
        c.parameter(TEX, 0x2801, min);
        assert!(!c.submit_grouped(&mut s, Call(id)));
    }
    assert_eq!(c.take_error(), 0);
}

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
fn base_and_max_level_select_the_sampled_levels() {
    let (mut c, mut s) = target();
    c.image(TEX, 0, 4, [2, 2], 0, |_, _| [255, 0, 0, 255]);
    c.image(TEX, 1, 4, [1, 1], 0, |_, _| [0, 0, 255, 255]);
    c.submit(&mut s, Fixed(State::Parameter(TEX, 0x2801, 0x2700)));
    let at = |c: &crate::Context, rho2| {
        c.textures
            .sampler()
            .map(|t| t.apply([0.25, 0.5], rho2, [1.; 4], 0.))
    };
    assert_eq!(at(&c, 4.), Some([0., 0., 1., 1.]));
    // The maximum level ends the chain; the base level starts it.
    c.submit(&mut s, Fixed(State::Parameter(TEX, 0x813d, 0)));
    assert_eq!(c.texture_parameter(TEX, 0x813d), Some(0));
    assert_eq!(at(&c, 4.), Some([1., 0., 0., 1.]));
    c.submit(&mut s, Fixed(State::Parameter(TEX, 0x813d, 1000)));
    c.submit(&mut s, Fixed(State::Parameter(TEX, 0x813c, 1)));
    assert_eq!(c.texture_parameter(TEX, 0x813c), Some(1));
    assert_eq!(at(&c, 0.), Some([0., 0., 1., 1.]));
    c.submit(&mut s, Fixed(State::Parameter(TEX, 0x813d, 0)));
    assert!(c.textures.sampler().is_none());
    c.submit(&mut s, Fixed(State::Parameter(TEX, 0x813c, -1i32 as u32)));
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert_eq!(c.texture_parameter(TEX, 0x813c), Some(1));
    // Generation stops at the maximum level.
    c.submit(&mut s, Fixed(State::Parameter(TEX, 0x813c, 0)));
    c.image(TEX, 0, 4, [4, 4], 0, |_, _| [0, 255, 0, 255]);
    c.generate_mipmap(&mut s, TEX);
    assert_eq!(at(&c, 64.), Some([0., 1., 0., 1.]));
    c.submit(&mut s, Fixed(State::Parameter(TEX, 0x813d, 1000)));
    assert!(c.textures.sampler().is_none());
    c.generate_mipmap(&mut s, TEX);
    assert_eq!(at(&c, 64.), Some([0., 1., 0., 1.]));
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
