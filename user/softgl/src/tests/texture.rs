use super::target;
use crate::{Command::*, Fixed as State, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE};
const TEX: u32 = 0xde1;

#[test]
fn fixed_texture_enable_and_matrices_follow_the_server_unit() {
    let (mut c, mut s) = target();
    c.submit(&mut s, Enable(TEX, true));
    c.submit(&mut s, Mode(0x1702));
    c.active_texture(0x84c1);
    assert!(!c.is_enabled(TEX));
    c.submit(&mut s, Push);
    c.submit(&mut s, Translate([0.25, 0., 0.]));
    c.active_texture(0x84c0);
    assert!(c.is_enabled(TEX));
    assert_eq!(c.float_values(0xba8).unwrap().0[12], 0.);
    c.active_texture(0x84c1);
    assert_eq!(c.float_values(0xba8).unwrap().0[12], 0.25);
    c.submit(&mut s, Pop);
    assert_eq!(c.float_values(0xba8).unwrap().0[12], 0.);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn texture_coordinate_units_reject_out_of_range_selectors_without_aliasing() {
    let (mut c, mut s) = target();
    c.client_active_texture(0x84c7);
    c.client(0x8078, true);
    c.client_active_texture(0x84c8);
    assert_eq!(c.take_error(), INVALID_ENUM);
    assert!(c.is_enabled(0x8078));
    c.client_active_texture(0x84c0);
    assert!(!c.is_enabled(0x8078));
    c.submit(&mut s, Mode(0x1702));
    c.active_texture(0x84c8);
    c.submit(&mut s, Enable(TEX, true));
    assert!(c.is_enabled(TEX));
    assert_eq!(c.take_error(), 0);
    for cmd in [Push, Identity, Translate([3.; 3]), Enable(0xc60, true)] {
        c.submit(&mut s, cmd);
        assert_eq!(c.take_error(), INVALID_OPERATION);
    }
    for key in [0xba8, 0xba5, 0xb03, 0xc60] {
        assert!(c.float_values(key).is_none());
        assert_eq!(c.take_error(), INVALID_OPERATION);
    }
    c.active_texture(0x84c0);
    assert!(!c.is_enabled(TEX));
    assert_eq!(c.float_values(0xba8).unwrap().0[12], 0.);
    assert_eq!(c.query(0xba5).unwrap().0[0], 1);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn sparse_stages_use_independent_projective_coordinates_and_mip_gradients() {
    let (mut c, mut s) = target();
    // Incomplete unit one must not end the cascade.
    for unit in [0, 1, 7] {
        c.active_texture(0x84c0 + unit);
        c.submit(&mut s, Enable(TEX, true));
        c.bind_texture(TEX, 1 + unit);
        if unit == 1 {
            continue;
        }
        c.parameter(TEX, 0x2801, 0x2700);
        c.parameter(TEX, 0x2800, 0x2600);
        c.image(TEX, 0, 4, [2, 1], 0, |x, _| {
            if unit == 0 {
                [255, 255, 0, 255]
            } else if x == 0 {
                [255, 0, 255, 255]
            } else {
                [0, 0, 255, 255]
            }
        });
        c.image(TEX, 1, 4, [1, 1], 0, |_, _| [0, 255, 255, 255]);
    }
    for (span, expected) in [(0., 0xff0000), (32., 0x00ff00)] {
        c.submit(&mut s, Begin(7));
        for (x, y) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
            c.submit(&mut s, MultiTex(0x84c7, [0.75 + span * x, 0., 0., 2.]));
            c.submit(&mut s, Vertex([x, y, 0.]));
        }
        c.submit(&mut s, End);
        assert!(s.pixels().iter().all(|&p| p == expected));
    }
    assert_eq!(c.take_error(), 0);
}

#[test]
fn add_clamps_rgb_per_stage_and_multiplies_alpha_on_points_and_lines() {
    let (mut c, mut s) = target();
    for (unit, mode, color) in [
        (0, 0x1e01, [200, 0, 0, 128]),
        (2, 0x104, [100, 100, 0, 128]),
        (4, 0x2100, [128, 255, 255, 255]),
    ] {
        c.active_texture(0x84c0 + unit);
        c.bind_texture(TEX, 1 + unit);
        c.image(TEX, 0, 4, [1, 1], 0, |_, _| color);
        c.submit(&mut s, Enable(TEX, true));
        c.submit(
            &mut s,
            Fixed(State::Environment(
                0x2300,
                0x2200,
                crate::SamplerValue::Integer(mode),
            )),
        );
    }
    c.submit(&mut s, Enable(0xbc0, true));
    c.submit(&mut s, Fixed(State::Alpha(0x201, 0.3)));
    for mode in [0, 1] {
        c.submit(&mut s, Clear(0x4000));
        c.submit(&mut s, Begin(mode));
        c.submit(&mut s, Vertex([0., 0., 0.]));
        if mode == 1 {
            c.submit(&mut s, Vertex([1., 0., 0.]));
        }
        c.submit(&mut s, End);
        assert_eq!(s.pixels()[8 * 16 + 8], 0x806400);
    }
    assert_eq!(c.take_error(), 0);
}

#[test]
fn legacy_environment_clamps_color_and_rejects_fractional_scales() {
    use crate::SamplerValue::{Color, Integer, Number};
    let (mut c, _) = target();
    c.environment(0x2300, 0x2201, Color([1.5, -1., 0., 0.25]));
    assert_eq!(
        c.texture_environment(0x2300, 0x2201).unwrap().floats(),
        [1., 0., 0., 0.25]
    );
    for scale in [0x8573, 0xd1c] {
        c.environment(0x2300, scale, Integer(4));
        for n in [1.5, 3., 0., -1.] {
            c.environment(0x2300, scale, Number(n));
            assert_eq!(c.take_error(), INVALID_VALUE);
            assert_eq!(
                c.texture_environment(0x2300, scale).unwrap().integers()[0],
                4
            );
        }
    }
    for (key, value) in [(0x8580, 0x84c8), (0x8572, 0x86ae), (0x8599, 0x301)] {
        c.environment(0x2300, key, Integer(value));
        assert_eq!(c.take_error(), INVALID_ENUM);
    }
    c.active_texture(0x84c1);
    assert_eq!(
        c.texture_environment(0x2300, 0x2201).unwrap().floats(),
        [0.; 4]
    );
    assert_eq!(
        c.texture_environment(0x2300, 0xd1c).unwrap().floats()[0],
        1.
    );
    assert_eq!(c.take_error(), 0);
}

#[test]
fn combiner_operands_use_their_own_sources_scales_and_alpha() {
    use crate::SamplerValue::{Color, Integer};
    let (mut c, _) = target();
    c.active_texture(0x84c3);
    c.bind_texture(TEX, 1);
    c.image(TEX, 0, 0x1906, [1, 1], 0, |_, _| [255, 0, 0, 128]);
    c.environment(0x2300, 0x2201, Color([0.75, 0.5, 0.25, 0.5]));
    for (k, v) in [
        (0x2200, 0x8570),
        (0x8571, 0x8575),
        (0x8580, 0x84c6),
        (0x8590, 0x301),
        (0x8581, 0x8577),
        (0x8591, 0x302),
        (0x8572, 0x84e7),
        (0x8588, 0x8578),
        (0x8589, 0x8576),
        (0x8598, 0x303),
        (0xd1c, 2),
    ] {
        c.environment(0x2300, k, Integer(v));
    }
    let tex = c.textures.sampler_at(3).unwrap();
    let mut samples = [[0.; 4]; crate::FIXED_UNITS];
    samples[3] = tex.fixed_texel([0.5, 0.5], 0., 0.);
    assert_eq!(samples[3][..3], [0.; 3]);
    samples[6] = [0.25, 0.5, 0.75, 1.];
    let color = tex.stage(3, &samples, [0., 1., 0., 0.25], [0.25; 4]);
    assert_eq!(color, [0.5, 0.375, 0.25, 0.5]);
    assert_eq!(tex.device_combine(), None);
    assert_eq!(c.take_error(), 0);
}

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
    let serial = c.textures.serial(7, 0xde1).unwrap();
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
    for (format, bits) in [
        (0x81a5, 16),
        (0x81a6, 24),
        (0x88f0, 24),
        (0x8cad, 32),
        (0x8cac, 32),
    ] {
        if matches!(format, 0x88f0 | 0x8cad) {
            c.packed_image(TEX, 0, format, [2; 2], 0, |_, _| (z, 0xab));
        } else {
            c.depth_image(TEX, 0, format, [2; 2], 0, |_, _| z);
        }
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

#[test]
fn sampler_overrides_follow_units_and_preserve_list_replay() {
    use crate::SamplerValue::{Color, Integer, Number};
    let (mut c, mut s) = target();
    let (mut other, _) = target();
    let mut ids = [0; 2];
    c.gen_samplers(2, |i, id| ids[i] = id);
    let [a, b] = ids;
    assert!(!other.is_sampler(a));
    other.bind_sampler(0, a);
    assert_eq!(other.take_error(), INVALID_OPERATION);
    assert!(other.indexed_query(0x8919, 16).is_none());
    assert_eq!(other.take_error(), INVALID_VALUE);

    c.bind_texture(TEX, 7);
    c.image(TEX, 0, 4, [2, 1], 0, |x, _| {
        if x == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 255, 0, 255]
        }
    });
    c.active_texture(0x84c3);
    c.bind_texture(TEX, 7);
    c.bind_sampler(0, a);
    c.bind_sampler(3, b);
    c.sampler_parameter(a, 0x2801, Integer(0x2600));
    c.sampler_parameter(a, 0x2800, Integer(0x2600));
    c.sampler_parameter(a, 0x2802, Integer(0x8370));
    let lookup =
        |c: &crate::Context, unit, u| c.textures.sampler_at(unit).map(|s| s.lookup([u, 0.5], 0.));
    let green = Some([0., 1., 0., 1.]);
    let red = Some([1., 0., 0., 1.]);
    assert_eq!(lookup(&c, 0, 1.25), green);
    assert_eq!(lookup(&c, 0, -0.25), red);
    assert_eq!(lookup(&c, 3, 1.25), None);
    assert_eq!(c.texture_parameter(TEX, 0x2801), Some(0x2702));
    c.submit(&mut s, Enable(TEX, true));
    let saved = c.list_sampler();

    c.sampler_parameter(b, 0x2801, Integer(0x2601));
    c.sampler_parameter(b, 0x2802, Integer(0x812d));
    c.sampler_parameter(b, 0x1004, Color([0., 0., 1., 1.]));
    assert_eq!(lookup(&c, 3, 0.), Some([0.5, 0., 0.5, 1.]));
    assert_eq!(lookup(&c, 3, 5.), Some([0., 0., 1., 1.]));
    c.delete_sampler(a);
    c.bind_sampler(0, b);
    c.sampler_parameter(b, 0x1004, Color([1.; 4]));
    c.replay_with_sampler(saved, |c| assert_eq!(lookup(c, 0, 1.25), green));
    assert_eq!(lookup(&c, 0, 1.25), Some([1.; 4]));
    assert_eq!(lookup(&c, 3, 1.25), Some([1.; 4]));
    c.delete_sampler(b);
    assert_eq!(c.query(0x8919).unwrap().0[0], 0);
    assert_eq!(lookup(&c, 0, 1.25), None);
    c.gen_samplers(2, |i, id| ids[i] = id);
    for id in ids {
        assert_eq!(c.sampler_value(id, 0x2801).unwrap().integers()[0], 0x2702);
        assert!(matches!(c.sampler_value(id, 0x8501), Some(Number(0.))));
        assert_eq!(c.sampler_value(id, 0x1004).unwrap().floats(), [0.; 4]);
    }
    assert_eq!(c.take_error(), 0);
}

#[test]
fn mirror_clamp_reflects_integer_taps_once_on_both_axes() {
    let (mut c, _) = target();
    c.bind_texture(TEX, 1);
    c.image(TEX, 0, 4, [2, 2], 0, |x, y| {
        [255 * x as u8, 255 * y as u8, 0, 255]
    });
    c.parameter(TEX, 0x2801, 0x2600);
    c.parameter(TEX, 0x2800, 0x2600);
    for mode in [0x2802, 0x2803] {
        c.parameter(TEX, mode, 0x8743);
    }
    assert_eq!(c.take_error(), 0);
    let sample = |c: &crate::Context, uv| c.textures.sampler().unwrap().lookup(uv, 0.);
    for (uv, rg) in [
        ([-0.5, 0.5], [0., 1.]),
        ([-0.75, -0.25], [1., 0.]),
        ([-2.25, 1.75], [1., 1.]),
        ([f32::MIN, f32::MAX], [1., 1.]),
    ] {
        assert_eq!(sample(&c, uv)[..2], rg);
    }
    c.parameter(TEX, 0x2800, 0x2601);
    assert_eq!(sample(&c, [-0.625, -0.375]), [0.75, 0.25, 0., 1.]);
    c.parameter(TEX, 0x2802, 0x8744);
    assert_eq!(c.take_error(), INVALID_ENUM);
    assert_eq!(sample(&c, [-1.75, -0.5]), [1., 0.5, 0., 1.]);
}

#[test]
fn red_and_rg_expand_border_taps_and_preserve_fragment_alpha() {
    use crate::SamplerValue::Color;
    let (mut c, _) = target();
    c.parameter(TEX, 0x2801, 0x2601);
    c.parameter(TEX, 0x2802, 0x812d);
    c.set_texture_value(TEX, 0x1004, Color([1., 1., 1., 0.]));
    c.environment(0x2300, 0x2200, crate::SamplerValue::Integer(0x1e01));
    for (format, g) in [(0x1903, 0.), (0x8227, 0.5)] {
        c.image(TEX, 0, format, [1; 2], 0, |_, _| [0, 0, 255, 0]);
        let sampler = c.textures.sampler().unwrap();
        assert_eq!(sampler.lookup([0., 0.5], 0.), [0.5, g, 0., 1.]);
        assert_eq!(
            sampler.apply([0., 0.5], 0., [0.25; 4], 0.),
            [0.5, g, 0., 0.25]
        );
    }
    assert_eq!(c.take_error(), 0);
}

#[test]
fn named_sampler_lod_limits_and_depth_compare_apply_before_filtering() {
    use crate::SamplerValue::{Integer, Number};
    let (mut c, mut s) = target();
    let mut name = 0;
    c.gen_samplers(1, |_, id| name = id);
    c.image(TEX, 0, 4, [2, 2], 0, |_, _| [255, 0, 0, 255]);
    c.image(TEX, 1, 4, [1, 1], 0, |_, _| [0, 0, 255, 255]);
    c.bind_sampler(0, name);
    let sample = |c: &crate::Context, rho| c.textures.sampler().unwrap().lookup([0.5; 2], rho);
    assert_eq!(sample(&c, 1.), [1., 0., 0., 1.]);
    c.sampler_parameter(name, 0x8501, Number(1.));
    assert_eq!(sample(&c, 1.), [0., 0., 1., 1.]);
    c.sampler_parameter(name, 0x813b, Number(0.25));
    // Both mip-linear filters switch at zero, even with LINEAR
    // magnification and point sampling within each minified level.
    assert_eq!(sample(&c, 4.), [0.75, 0., 0.25, 1.]);
    c.sampler_parameter(name, 0x2801, Integer(0x2703));
    assert_eq!(sample(&c, 4.), [0.75, 0., 0.25, 1.]);
    assert!(c.textures.list_texture(&[]).is_none());
    c.sampler_parameter(name, 0x813b, Number(1.));
    c.sampler_parameter(name, 0x813a, Number(1.));
    assert_eq!(sample(&c, 0.), [0., 0., 1., 1.]);
    c.depth_image(TEX, 0, 0x81a6, [2, 1], 0, |x, _| x as f32);
    c.new_list(11, 0x1300);
    for (key, value) in [(0x2801, 0x2601), (0x884c, 0x884e), (0x884d, 0x204)] {
        c.submit(
            &mut s,
            Fixed(State::SamplerParameter(name, key, Integer(value))),
        );
    }
    c.submit(&mut s, Fixed(State::BindSampler(3, name)));
    c.end_list();
    assert_eq!(c.indexed_query(0x8919, 3).unwrap().0[0], 0);
    c.submit(&mut s, Call(11));
    assert_eq!(c.indexed_query(0x8919, 3).unwrap().0[0], name as i32);
    let shadow = c.textures.sampler().unwrap();
    assert!(shadow.uses_reference());
    assert_eq!(shadow.shadow([0.375, 0.5], 0., 0.25, true), [0.75; 4]);
    assert_eq!(c.texture_parameter(TEX, 0x884c), Some(0));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn multi_bind_validates_the_range_before_reading_names() {
    let (mut c, _) = target();
    let mut ids = [0; 2];
    c.gen_samplers(2, |i, id| ids[i] = id);
    let [a, b] = ids;
    c.bind_samplers(14, 2, |i| ids[i]);
    assert_eq!(c.take_error(), 0);
    for (first, count, error) in [
        (0, -1, INVALID_VALUE),
        (15, 2, INVALID_OPERATION),
        (u32::MAX, 2, INVALID_OPERATION),
    ] {
        c.bind_samplers(first, count, |_| panic!());
        assert_eq!(c.take_error(), error);
    }
    let bound = |c: &mut crate::Context, unit| c.indexed_query(0x8919, unit).unwrap().0[0] as u32;
    assert_eq!(bound(&mut c, 14), a);
    assert_eq!(bound(&mut c, 15), b);
    c.bind_samplers(13, 3, |i| [b, u32::MAX, 0][i]);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(bound(&mut c, 13), b);
    assert_eq!(bound(&mut c, 14), a);
    assert_eq!(bound(&mut c, 15), 0);
    c.bind_samplers(16, 0, |_| panic!());
    assert_eq!(c.take_error(), 0);
}

#[test]
fn immutable_images_validate_before_replacing_or_reading_pixels() {
    use crate::Texture::Named;
    let (mut c, _) = target();
    c.bind_texture(TEX, 5);
    c.image(TEX, 0, 0x8058, [2, 1], 0, |_, _| [88; 4]);
    for (levels, format, size, error) in [
        (2, 0x8058, [1, 1], INVALID_OPERATION),
        (0, 0x8058, [3, 1], INVALID_VALUE),
        (1, 0x8058, [0, 1], INVALID_VALUE),
        (1, 0x8058, [4097, 1], INVALID_VALUE),
        (1, 0x1908, [5, 3], INVALID_ENUM),
        (1, 0xdead, [5, 3], INVALID_ENUM),
    ] {
        c.texture_storage(Named(5), levels, format, size);
        assert_eq!(c.take_error(), error);
        assert_eq!(c.texture_read(TEX, 0).unwrap().color(1), [88; 4]);
        assert_eq!(c.texture_parameter(TEX, 0x912f), Some(0));
    }
    c.texture_storage(TEX, 2, 0x8058, [5, 3]);
    assert_eq!(c.texture_parameter(TEX, 0x1006), Some(TEX as i32));
    assert_eq!(c.texture_parameter(TEX, 0x82df), Some(2));
    c.image(TEX, 2, 0x8058, [1; 2], 0, |_, _| panic!());
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.compressed_image(TEX, 0, 0x83f1, [4; 2], 0, None, 8, |_, _| panic!());
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.texture_storage(Named(5), 1, 0x8058, [1; 2]);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(c.texture_read_size(TEX, 1, 0x1908), Some([2, 1]));
    c.sub_image(Named(5), 1, [1, 0], [2, 1], |_, _| panic!());
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.bind_texture(TEX, 0);
    c.texture_storage(TEX, 1, 0x8058, [1; 2]);
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

#[test]
fn immutable_partial_chain_clamps_effective_levels_without_changing_queries() {
    use crate::Texture::Named;
    let (mut c, mut s) = target();
    c.bind_texture(TEX, 4);
    c.texture_storage(TEX, 2, 0x8058, [8, 4]);
    c.sub_image(Named(4), 0, [0; 2], [8, 4], |_, _| [0, 255, 0, 255]);
    c.generate_mipmap(&mut s, Named(4));
    assert_eq!(c.texture_level(Named(4), 2, 0x1000), Some(0));
    assert_eq!(c.textures.fetch_level(0, [3, 1], 1), Some([0., 1., 0., 1.]));
    c.parameter(TEX, 0x813c, 7);
    c.parameter(TEX, 0x813d, 0);
    assert_eq!(c.texture_parameter(TEX, 0x813c), Some(7));
    assert_eq!(c.texture_parameter(TEX, 0x813d), Some(0));
    assert_eq!(c.textures.explicit_size(0, 0), [4, 2]);
    assert_eq!(c.textures.explicit_size(0, 1), [0, 0]);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn line_bindings_keep_the_parked_generation_and_private_default() {
    let (mut a, _) = target();
    let (mut b, _) = target();
    let line = 0xde0;
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    a.image(line, 0, 0x8058, [1, 1], 0, |_, _| red);
    b.image(line, 0, 0x8058, [1, 1], 0, |_, _| blue);
    a.bind_texture(line, 7);
    a.image(line, 0, 0x8058, [3, 1], 0, |_, _| red);
    a.bind_texture(TEX, 3);
    a.bind_texture(0x9100, 9);
    a.bind_texture_unit(15, 7);
    assert!(b.can_join_group());
    // SAFETY: the two contexts pass the same tables back and forth
    // serially. Neither owns an outstanding draw.
    unsafe { a.transfer_shared(&mut b, false) };
    assert_eq!(b.texture_read(line, 0).unwrap().color(0), blue);
    b.delete_texture(7);
    b.bind_texture(line, 7);
    b.image(line, 0, 0x8058, [2, 1], 0, |_, _| blue);
    b.bind_texture(TEX, 1);
    unsafe { b.transfer_shared(&mut a, false) };
    assert_eq!(a.textures.line_binding(), 7);
    assert_eq!(a.textures.binding(), 3);
    assert_eq!(a.textures.multisample_binding(), 9);
    assert_eq!(a.texture_read(line, 0).unwrap().color(2), red);
    a.bind_texture_unit(0, 0);
    assert_eq!(a.texture_read(line, 0).unwrap().color(0), red);
    a.active_texture(0x84cf);
    assert_eq!(a.texture_read(line, 0).unwrap().color(2), red);
    a.bind_texture(line, 7);
    assert_eq!(a.texture_read(line, 0).unwrap().color(1), blue);
    unsafe { a.transfer_shared(&mut b, true) };
    drop(a);
    assert_eq!(b.texture_read(line, 0).unwrap().color(1), blue);
    assert_eq!(b.take_error(), 0);
}

#[test]
fn texture_units_validate_range_targets_and_multisample_storage() {
    use crate::Texture::Named;
    let (mut c, _) = target();
    let ms = 0x9100;
    c.bind_texture(TEX, 7);
    c.bind_texture(ms, 8);
    c.bind_textures(15, 2, |_| panic!());
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.bind_textures(0, -1, |_| panic!());
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.bind_texture_unit(16, 0);
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.texture_storage(Named(8), 1, 0x8058, [4, 4]);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.multisample_storage(Named(7), 4, 0x8058, [4, 4], false);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.multisample_storage(ms, 4, 0x88f0, [4, 4], false);
    assert_eq!(c.texture_level(Named(8), 0, 0x9107), Some(0));
    assert_eq!(c.texture_level(Named(8), 0, 0x88f1), Some(8));
    c.multisample_image(ms, 4, 0x8058, [4, 4], true);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.parameter(ms, 0x2800, 0x2601);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.parameter(ms, 0x813c, 1);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.bind_texture_unit(0, 0);
    assert_eq!(c.textures.binding(), 0);
    assert_eq!(c.textures.multisample_binding(), 0);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn named_bc1_subimage_decodes_across_block_boundaries() {
    use crate::Texture::Named;
    let (mut c, _) = target();
    c.bind_texture(TEX, 5);
    c.texture_storage(TEX, 1, 0x83f1, [8, 4]);
    c.bind_texture(TEX, 0);
    let blocks = [0, 248, 0, 0, 0, 0, 0, 0, 224, 7, 0, 0, 0, 0, 0, 0];
    c.compressed_image(
        Named(5),
        0,
        0x83f1,
        [8, 4],
        0,
        Some([0; 2]),
        16,
        |_, row| row.copy_from_slice(&blocks),
    );
    let source = c.texture_read(Named(5), 0).unwrap();
    assert_eq!(source.color(2 * 8 + 3), [255, 0, 0, 255]);
    assert_eq!(source.color(2 * 8 + 4), [0, 255, 0, 255]);
    assert_eq!(c.textures.binding(), 0);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn rgtc_partial_edges_and_invalid_updates_preserve_other_blocks() {
    use crate::Texture::Named;
    let (mut c, _) = target();
    for fmt in 0x8dbb..=0x8dbe {
        c.bind_texture(TEX, 7);
        c.texture_storage(TEX, 3, fmt, [7, 5]);
        let n = if fmt < 0x8dbd { 8 } else { 16 };
        let signed = matches!(fmt, 0x8dbc | 0x8dbe);
        let mut block = [0; 16];
        block[0] = if signed { 128 } else { 255 };
        block[8] = if signed { 127 } else { 255 };
        c.compressed_image(Named(7), 0, fmt, [3, 1], 0, Some([4, 4]), n, |off, row| {
            assert_eq!(off, 0);
            row.copy_from_slice(&block[..n as usize]);
        });
        assert_eq!(c.take_error(), 0);
        let read = c.texture_read(TEX, 0).unwrap();
        assert_eq!(read.color_float(31), [0., 0., 0., 1.]);
        let green = if n == 16 { 1. } else { 0. };
        for i in 32..35 {
            assert_eq!(
                read.color_float(i),
                [if signed { -1. } else { 1. }, green, 0., 1.]
            );
            assert_eq!(
                read.color(i),
                [
                    if signed { 0 } else { 255 },
                    if n == 16 { 255 } else { 0 },
                    0,
                    255
                ]
            );
        }
        // OpenGL 4.6 section 8.7. No input reads on rejection.
        for (at, extent, kind, bytes, error) in [
            ([1, 0], [4, 4], fmt, n, INVALID_OPERATION),
            ([0, 0], [3, 4], fmt, n, INVALID_OPERATION),
            ([4, 4], [4, 1], fmt, n, INVALID_VALUE),
            ([4, 4], [3, 1], fmt, n - 1, INVALID_VALUE),
            (
                [4, 4],
                [3, 1],
                0x8dbb + ((fmt - 0x8dbb) ^ 1),
                n,
                INVALID_OPERATION,
            ),
        ] {
            c.compressed_image(TEX, 0, kind, extent, 0, Some(at), bytes, |_, _| {
                panic!("client read")
            });
            assert_eq!(c.take_error(), error);
        }
        c.read_compressed(TEX, 0, |data| {
            let (prefix, edge) = data.split_at(3 * n as usize);
            assert!(prefix.iter().all(|&b| b == 0));
            assert_eq!(edge, &block[..n as usize]);
        });
        assert_eq!(c.take_error(), 0);
        c.delete_texture(7);
    }
}

#[test]
fn signed_rgtc_keeps_negative_taps_across_mips_and_border() {
    let (mut c, _) = target();
    c.bind_texture(TEX, 7);
    c.parameter(TEX, 0x2801, 0x2703);
    c.parameter(TEX, 0x2800, 0x2601);
    // Opposite endpoints, alternating horizontally at each size.
    for (i, size) in [4, 2, 1].into_iter().enumerate() {
        let block = [127, 129, 8, 0x82, 0x20, 8, 0x82, 0x20];
        c.compressed_image(TEX, i as i32, 0x8dbc, [size; 2], 0, None, 8, |_, row| {
            row.copy_from_slice(&block)
        });
    }
    let sample = |c: &crate::Context, uv, rho| c.textures.sampler().unwrap().lookup(uv, rho);
    assert_eq!(sample(&c, [0.25, 0.125], 0.), [0., 0., 0., 1.]);
    assert_eq!(sample(&c, [0.375, 0.125], 0.), [-1., 0., 0., 1.]);
    assert_eq!(sample(&c, [0.375, 0.125], 4.), [0.5, 0., 0., 1.]);
    assert!((sample(&c, [0.375, 0.125], 2.)[0] + 0.25).abs() < 0.001);
    c.parameter(TEX, 0x2802, 0x812d);
    c.set_texture_value(TEX, 0x1004, crate::SamplerValue::Color([-1., 1., 1., 0.]));
    assert_eq!(sample(&c, [0., 0.125], 0.), [0., 0., 0., 1.]);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn compressed_readback_obeys_block_pitch_alignment_and_mip_tail() {
    use crate::Texture::Named;
    let (mut c, _) = target();
    c.bind_texture(TEX, 7);
    c.texture_storage(TEX, 3, 0x83f3, [12, 10]);
    let region = |x, y, w, h| Some(([x, y, 0], [w, h, 1]));
    for bad in [
        region(1, 0, 4, 4),
        region(4, 4, 3, 4),
        region(4, 8, 4, 2),
        region(8, 0, 8, 4),
        region(0, 0, -1, 4),
    ] {
        assert!(c.compressed_rows(Named(7), 0, bad).is_none());
        assert_eq!(c.take_error(), INVALID_VALUE);
    }
    let rows = c.compressed_rows(Named(7), 0, region(4, 0, 8, 8)).unwrap();
    assert_eq!(
        (rows.start, rows.stride, rows.row_bytes, rows.rows),
        (16, 48, 32, 2)
    );
    let tail = c.compressed_rows(TEX, 2, region(0, 0, 3, 2)).unwrap();
    assert_eq!(
        (tail.start, tail.stride, tail.row_bytes, tail.rows),
        (0, 16, 16, 1)
    );
    assert_eq!(c.take_error(), 0);
}
