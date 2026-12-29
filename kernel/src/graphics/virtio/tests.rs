extern crate std;

use super::*;
use std::vec;

#[test]
fn packed_events_keep_full_width_counters_across_output_chunks() {
    let boundaries = [0, 31, 32, 1023, 1024, u32::MAX as u64, u64::MAX];
    assert_eq!(
        std::format!("{}", TraceFields(&boundaries)),
        "0OP1oOPP1oooooo3oooooooooooo?g!"
    );
    assert_eq!(std::format!("{}", TraceFields(&[7, 11, 8, 64])), "7;8P2c!");
    let report = std::format!("{}", TraceFields(&[u64::MAX; 52]));
    assert_eq!(&report[..52 * 13], "oooooooooooo?".repeat(52));
    assert_eq!(&report[52 * 13..], "(!");
}

fn encode_draw(
    data: &[u32],
    texture: Option<virgl::Texture>,
    target: Option<(Region, Region)>,
    out: &mut [u32],
) -> Option<usize> {
    let mut n = None;
    virgl::Geometry::new(vec![0; virgl::GEOMETRY_BYTES / 4])
        .draw(data, texture, target, |op| {
            n = op.encode(1, out);
            n.map(|_| ()).ok_or("command")
        })
        .ok()?;
    n
}

fn quad() -> [u32; 48] {
    let mut q = [0; 48];
    for (v, corner) in q.chunks_exact_mut(8).zip([0, 1, 2, 0, 2, 3]) {
        v[0] = if matches!(corner, 1 | 2) {
            1f32.to_bits()
        } else {
            0
        };
        v[1] = if corner >= 2 { 1f32.to_bits() } else { 0 };
        v[3] = 1f32.to_bits();
    }
    q
}

#[test]
fn virgl_lighting_checks_complete_groups_and_reuses_geometry_across_matrix_changes() {
    use super::virgl::{GEOMETRY_BYTES, Geometry, Lighting, Readback, valid_objects};
    let mut groups = [0; 82];
    for (g, end) in groups.chunks_exact_mut(41).zip([3, 6]) {
        g[0] = end;
        for i in [1, 6, 11, 16, 17, 22, 27, 31, 36, 37] {
            g[i] = 1f32.to_bits();
        }
    }
    let vertices = quad();
    assert!(valid_objects(&vertices, &groups));
    for n in [0, 1, 40, 41, 81] {
        assert!(!valid_objects(&vertices, &groups[..n]));
    }
    for (i, bad) in [
        (0, 0),
        (0, 4),
        (0, 6),
        (41, 9),
        (1, f32::NAN.to_bits()),
        (31, 65537f32.to_bits()),
        (36, 0),
        (40, 1),
    ] {
        let mut g = groups;
        g[i] = bad;
        assert!(!valid_objects(&vertices, &g));
    }
    for (i, bad) in [
        (3, 0),
        (7, 1),
        (4, f32::INFINITY.to_bits()),
        (0, (-65537f32).to_bits()),
    ] {
        let mut v = vertices;
        v[i] = bad;
        assert!(!valid_objects(&v, &groups));
    }
    let rect = Readback::new(301, 127).unwrap();
    let mut cache = Geometry::new(vec![0; GEOMETRY_BYTES / 4]);
    let mut out = [0; 512];
    for translation in [0f32, 0.5] {
        groups[4] = translation.to_bits();
        let mut n = 0;
        cache
            .draw_with_lighting(
                &vertices,
                None,
                None,
                Some(Lighting {
                    groups: &groups,
                    rect,
                }),
                |op| {
                    n = op.encode(1, &mut out).unwrap();
                    Ok(())
                },
            )
            .unwrap();
        let data = &out[8..n];
        let first = data.iter().position(|&x| x == 0x2a000c).unwrap();
        assert_eq!(
            &data[first - 7..first - 4],
            &[0, 150.5f32.to_bits(), 63.5f32.to_bits()]
        );
        assert_eq!(&data[first + 3..first + 43], &groups[1..41]);
        for (i, offset) in [0, 6].into_iter().enumerate() {
            let at = first + i * 60 + 43;
            assert_eq!(
                &data[at..at + 9],
                &[
                    0x3000b,
                    virgl::Resource::Indices as u32,
                    2,
                    offset,
                    0xc0008,
                    0,
                    3,
                    4,
                    1
                ]
            );
        }
        assert!(
            data.windows(6)
                .any(|w| w == [0x10002 | (2 << 8), 4, 0x2001f, 7, 0, 0x10502])
        );
    }
    assert_eq!(cache.stats.lit_batches, 2);
    assert_eq!(cache.stats.lit_groups, 4);
    assert_eq!(cache.stats.lit_reuses, 1);
}

#[test]
fn virgl_directional_group_width_and_extra_constants_are_checked() {
    use deados_abi::graphics::{
        TRIANGLE_GROUP_WORDS as SHORT, TRIANGLE_GROUPS as MAX, TRIANGLE_MULTI_LIGHT,
        TRIANGLE_MULTI_WORDS as LONG, triangle_group_words,
    };
    let flag = TRIANGLE_MULTI_LIGHT as usize;
    assert_eq!(triangle_group_words(0), Some(0));
    for n in 1..=MAX {
        assert_eq!(triangle_group_words(n), Some(n * SHORT));
        assert_eq!(triangle_group_words(n | flag), Some(n * LONG));
    }
    for n in [MAX + 1, flag, flag | (MAX + 1), flag | 0x10001, usize::MAX] {
        assert_eq!(triangle_group_words(n), None);
    }
    let mut group = [0; LONG];
    group[0] = 6;
    group[36] = 1f32.to_bits();
    group[91] = 1f32.to_bits();
    group[95] = (-0.5f32).to_bits();
    assert!(virgl::valid_groups(6, &group));
    for end in SHORT + 1..LONG {
        assert!(!virgl::valid_groups(6, &group[..end]));
    }
    for (i, bad) in [
        (41, f32::NAN.to_bits()),
        (44, 1),
        (48, 1),
        (89, f32::INFINITY.to_bits()),
        (92, 1),
        (95, 65537f32.to_bits()),
        (96, 1),
    ] {
        let mut bad_group = group;
        bad_group[i] = bad;
        assert!(!virgl::valid_groups(6, &bad_group));
    }
}

#[test]
fn virgl_images_pin_exact_levels_and_allow_new_sampler_state() {
    use super::virgl::{ImageHandles, Texture};
    use deados_abi::graphics as op;
    let mut images = ImageHandles::default();
    let t = Texture::decode(0x0204 | op::TEXTURE_MIP_NEAREST).unwrap();
    let linear =
        Texture::decode(0x0204 | op::TEXTURE_MIP_LINEAR | op::TEXTURE_EDGE_T | op::TEXTURE_LINEAR)
            .unwrap();
    let order = [3, 2, 1, 0];
    assert_eq!(images.victim(&order), Some(3));
    assert!(images.publish(0, t).is_none());
    let a = images.publish(1, t).unwrap();
    assert_eq!(a >> 31, 1);
    assert_eq!(images.resolve(1, a, linear), Some(linear));
    assert_eq!(images.resolve(2, a, linear), None);
    assert_eq!(images.resolve(1, a, Texture::decode(0x0204).unwrap()), None);
    assert_eq!(
        images.resolve(
            1,
            a,
            Texture::decode(0x0402 | op::TEXTURE_MIP_NEAREST).unwrap()
        ),
        None
    );
    assert!(Texture::decode(0x0204 | op::TEXTURE_HANDLE).is_none());
    let b = images.publish(1, t.placed(1).unwrap()).unwrap();
    assert_eq!(images.resolve(1, b, linear), linear.placed(1));
    assert!(images.publish(1, t.placed(2).unwrap()).is_none());
    let shared = images.publish(2, t).unwrap();
    assert!(!images.available(3));
    assert_eq!(images.release(2, Some(a)), 0);
    assert_eq!(images.release(1, Some(a)), 1);
    assert_eq!(images.victim(&order), Some(1));
    assert_eq!(images.resolve(1, a, t), None);
    assert_eq!(images.resolve(2, shared, t), Some(t));
    let c = images.publish(1, t.placed(2).unwrap()).unwrap();
    assert!(c > shared);
    assert_eq!(images.victim(&order), Some(0));
    assert_eq!(images.release(1, None), 2);
    assert_eq!(images.release(1, Some(b)), 0);
    assert_eq!(images.release(2, None), 1);
    assert_eq!(images.victim(&order), Some(3));
    assert_eq!(images.created, images.released);
}

#[test]
fn virgl_handles_keep_ranges_live_until_release_and_reject_stale_names() {
    use super::virgl::{GEOMETRY_BYTES, Geometry, Lighting, Readback, Texture};
    let mut cache = Geometry::new(vec![0; GEOMETRY_BYTES / 4]);
    let mut words = [0; 512];
    let mut g = [0; 41];
    g[0] = 6;
    g[36] = 1f32.to_bits();
    let light = Lighting {
        groups: &g,
        rect: Readback::new(8, 8).unwrap(),
    };
    let q = quad();
    let first = cache
        .register(1, &q, false, |op| {
            let n = op.encode(1, &mut words).unwrap();
            assert_eq!(n, 8 + 44 + 15);
            assert_eq!(words[8], 0x2b0009);
            Ok(())
        })
        .unwrap()
        .unwrap();
    let shared = cache
        .register(2, &q, false, |_| panic!("duplicate write"))
        .unwrap()
        .unwrap();
    assert_ne!(first, shared);
    assert!(!cache.contains(2, first, 6, false));
    assert!(!cache.contains(1, first, 3, false));
    assert!(!cache.contains(1, first, 6, true));
    assert!(
        cache
            .draw_buffer(2, first, None, None, light, |_| panic!())
            .is_err()
    );
    let tex = Texture::decode(0x101).unwrap();
    assert!(
        cache
            .draw_buffer(1, first, Some(tex), None, light, |_| panic!())
            .is_err()
    );
    let mut malformed = g;
    malformed[0] = 3;
    assert!(
        cache
            .draw_buffer(
                1,
                first,
                None,
                None,
                Lighting {
                    groups: &malformed,
                    ..light
                },
                |_| panic!()
            )
            .is_err()
    );
    let mut data = [0; 60];
    data[..48].copy_from_slice(&q);
    let textured = cache
        .register(1, &data, true, |op| {
            let n = op.encode(2, &mut words).unwrap();
            assert_eq!(n, 8 + 12 + 8); // only four UV pairs
            Ok(())
        })
        .unwrap()
        .unwrap();
    assert!(
        cache
            .register(3, &q, false, |_| panic!())
            .unwrap()
            .is_none()
    );
    assert!(!cache.can_register(3));
    assert_eq!(cache.release(2, Some(first)), 0);
    assert_eq!(cache.release(2, None), 1);
    assert!(cache.can_register(3));
    assert!(!cache.can_register(1));
    assert!(
        cache
            .register(1, &q, false, |_| panic!())
            .unwrap()
            .is_none()
    );
    assert_eq!(cache.release(1, Some(first)), 1);
    assert!(cache.can_register(1));
    assert_eq!(cache.release(1, Some(first)), 0);
    // Rotate ordinary draws past every range. The live textured handle
    // still pins the original attributes and indices shared by all three.
    for i in 1..=8 {
        let mut v = q;
        for a in v.chunks_exact_mut(8) {
            a[4] = (i as f32 / 8.).to_bits();
        }
        cache
            .draw(&v, None, None, |op| {
                op.encode(3, &mut words).unwrap();
                assert_ne!(words[14], 0);
                Ok(())
            })
            .unwrap();
    }
    let before = cache.stats;
    cache
        .draw_buffer(1, textured, Some(tex), None, light, |op| {
            op.encode(4, &mut words).unwrap();
            assert_eq!(&words[8..12], &[0x60006, 32, 0, 4]);
            Ok(())
        })
        .unwrap();
    assert_eq!(cache.stats.captured_bytes, before.captured_bytes);
    assert_eq!(cache.stats.vertex_bytes, before.vertex_bytes);
    assert_eq!(cache.stats.index_bytes, before.index_bytes);
    assert_eq!(cache.stats.handle_draws, 1);
    assert_eq!(cache.release(1, None), 1);
    assert_eq!(cache.stats.registrations, cache.stats.releases);
    let next = cache.register(1, &q, false, |_| Ok(())).unwrap().unwrap();
    assert!(next > textured);
    assert!(
        cache
            .draw_buffer(1, first, None, None, light, |_| panic!())
            .is_err()
    );
    assert!(
        cache
            .draw_buffer(1, next, None, None, light, |_| Err("lost"))
            .is_err()
    );
    assert!(!cache.contains(1, next, 6, false));
}

#[test]
fn virgl_invalid_and_failed_uploads_never_publish_handles() {
    use super::virgl::{GEOMETRY_BYTES, Geometry};
    let mut cache = Geometry::new(vec![0; GEOMETRY_BYTES / 4]);
    let mut v = quad();
    for (owner, data) in [(0, &v[..]), (1, &v[..0]), (1, &v[..47]), (1, &v[..40])] {
        assert_eq!(cache.register(owner, data, false, |_| panic!()), Ok(None));
    }
    v[3] = 0;
    assert_eq!(cache.register(1, &v, false, |_| panic!()), Ok(None));
    let mut data = [0; 60];
    data[..48].copy_from_slice(&quad());
    data[59] = f32::INFINITY.to_bits();
    assert_eq!(cache.register(1, &data, true, |_| panic!()), Ok(None));
    assert_eq!(
        cache.register(1, &quad(), false, |_| Err("timeout")),
        Err("timeout")
    );
    assert_eq!(cache.stats.registrations, 0);
    assert_eq!(cache.release(1, None), 0);
    assert_eq!(cache.register(1, &quad(), false, |_| Ok(())), Ok(Some(1)));
}

#[test]
fn virgl_persists_vertex_and_index_ranges_only_after_retirement() {
    use super::virgl::{GEOMETRY_BYTES, Geometry, Op, Resource::*};
    let mut out = [0; 256];
    Op::Create(Indices).encode(1, &mut out).unwrap();
    assert_eq!(
        &out[6..11],
        &[
            9,
            0,
            64,
            32,
            4 * deados_abi::graphics::TRIANGLE_VERTICES as u32 * 2
        ]
    );
    Op::Create(Vertices).encode(1, &mut out).unwrap();
    assert_eq!(
        &out[6..11],
        &[
            4,
            0,
            64,
            16,
            4 * deados_abi::graphics::TRIANGLE_VERTICES as u32 * 40
        ]
    );
    let mut cache = Geometry::new(vec![0; GEOMETRY_BYTES / 4]);
    let mut q = quad();
    let mut submit = |q: &[u32], fail: bool| {
        let mut len = 0;
        let result = cache.draw(q, None, None, |op| {
            len = op.encode(1, &mut out).unwrap();
            if fail { Err("device") } else { Ok(()) }
        });
        assert_eq!(result.is_err(), fail);
        out[8..len].to_vec()
    };
    let cold = submit(&q, false);
    assert_eq!(&cold[..2], &[0x2b0009, 4]);
    assert_eq!(&cold[44..46], &[0xe0009, 9]);
    assert_eq!(&cold[56..59], &[0x10000, 2, 0x30002]);
    let warm = submit(&q, false);
    assert_eq!(&warm[..8], &[0x30006, 32, 0, 4, 0x3000b, 9, 2, 0]);
    assert_eq!(&warm[17..22], &[0xc0008, 0, 6, 4, 1]);
    assert_eq!(&warm[28..], &[3, 0, 0x1000b, 0]);
    for v in q.chunks_exact_mut(8) {
        v[4] = 1f32.to_bits();
    }
    let recolored = submit(&q, false);
    assert_eq!(recolored.len(), warm.len() + 44);
    assert_eq!(
        recolored[6],
        deados_abi::graphics::TRIANGLE_VERTICES as u32 * 32
    );
    assert_eq!(submit(&quad(), false), warm);
    submit(&q, true);
    assert_eq!(submit(&quad(), false), cold);
    assert_eq!(cache.stats.batches, 5);
    assert_eq!(cache.stats.vertex_hits, 2);
    assert_eq!(cache.stats.index_hits, 3);
    assert_eq!(cache.stats.index_bytes, 24);
}

#[test]
fn virgl_reuses_matching_prefixes_and_replaces_exactly_one_full_range() {
    use super::virgl::{GEOMETRY_BYTES, Geometry};
    let mut cache = Geometry::new(vec![0; GEOMETRY_BYTES / 4]);
    let mut out = [0; 256];
    let mut draw = |color: f32, count: usize| {
        let q = quad();
        let mut data = [0; 96];
        data[..48].copy_from_slice(&q);
        data[48..].copy_from_slice(&q);
        for (i, v) in data.chunks_exact_mut(8).enumerate() {
            v[4] = color.to_bits();
            v[5] = if i < 6 { 0 } else { 1f32.to_bits() };
        }
        let before = cache.stats;
        cache
            .draw(&data[..count * 8], None, None, |op| {
                op.encode(1, &mut out).ok_or("command")?;
                Ok(())
            })
            .unwrap();
        (
            cache.stats.vertex_bytes - before.vertex_bytes,
            cache.stats.index_bytes - before.index_bytes,
        )
    };
    assert_eq!(draw(0., 12), (8 * 32, 24));
    assert_eq!(draw(0., 6), (0, 0));
    for color in [0.25, 0.5, 0.75, 1.] {
        assert_eq!(draw(color, 6), (4 * 32, 0));
    }
    assert_eq!(draw(0.25, 6), (0, 0));
    assert_eq!(draw(0., 12), (8 * 32, 0));
}

#[test]
fn virgl_preserves_color_and_uv_seams_and_zeroes_odd_index_padding() {
    use super::virgl::{GEOMETRY_BYTES, Geometry, Texture};
    let t = Texture::decode(0x101).unwrap();
    let mut cache = Geometry::new(vec![0xff; GEOMETRY_BYTES / 4]);
    let mut data = [0; 60];
    data[..48].copy_from_slice(&quad());
    let mut out = [0; 512];
    let mut submit = |data: &[u32]| {
        let mut n = 0;
        cache
            .draw(data, Some(t), None, |op| {
                n = op.encode(1, &mut out).unwrap();
                Ok(())
            })
            .unwrap();
        out[8..n].to_vec()
    };
    submit(&data);
    data[48 + 2] = 1f32.to_bits();
    let uv_only = submit(&data);
    assert_eq!(&uv_only[..2], &[0x130009, 4]);
    assert_eq!(uv_only[9], 4 * 8);
    assert_eq!(uv_only[20], 0x60006);
    data[48 + 6] = 1f32.to_bits();
    let seam = submit(&data);
    assert_eq!(seam[9], 5 * 32);
    data[4 * 8 + 4] = 1f32.to_bits();
    let plain = submit(&data);
    assert_eq!(plain[9], 6 * 32);
    assert!(!plain.contains(&0x3000b));
    let mut odd = [0; 72];
    odd[..48].copy_from_slice(&quad());
    odd[48..].copy_from_slice(&quad()[24..]);
    let n = encode_draw(&odd, None, None, &mut out).unwrap();
    assert_eq!(out[8 + 56 + 4], 3);
    assert_eq!(&out[n - 13..n - 10], &[9, 4, 1]);
}

#[test]
fn virgl_full_nonrepeating_mesh_keeps_linear_draw_and_rejects_short_storage() {
    use super::virgl::{Geometry, PACKET, Texture};
    use deados_abi::graphics::TRIANGLE_VERTICES as COUNT;
    let mut input = [0; COUNT * 10];
    for (i, v) in input[..COUNT * 8].chunks_exact_mut(8).enumerate() {
        v[0] = (i as f32 / COUNT as f32).to_bits();
        v[3] = 1f32.to_bits();
    }
    let t = Texture::decode(0x202);
    let mut out = [0; PACKET / 4];
    let n = encode_draw(&input, t, None, &mut out).unwrap();
    assert_eq!(out[17], COUNT as u32 * 32);
    assert_eq!(out[8 + 12 + COUNT * 8 + 9], COUNT as u32 * 8);
    assert!(encode_draw(&input, t, None, &mut out[..n - 1]).is_none());
    assert!(
        Geometry::new([0; 64])
            .draw(&input, t, None, |_| panic!())
            .is_err()
    );
}

#[test]
fn virgl_texture_validates_image_extent_sampler_and_exact_pixel_count() {
    use super::virgl::{CHUNK_BYTES, Op, PACKET, SLOTS, TEXTURE_BYTES, Texture};
    use deados_abi::graphics::*;
    let square = TEXTURE_WIDTH_256 | TEXTURE_HEIGHT_256;
    for bad in [0, 1, 0x100, square | 1, square | 256, 0x300101, 0x1000101] {
        assert_eq!(Texture::decode(bad), None);
    }
    let base = Texture::decode(square).unwrap();
    let t = Texture::decode(square | TEXTURE_MIP_NEAREST).unwrap();
    assert_eq!(base.bytes(), 256 * 256 * 4);
    assert_eq!(t.bytes(), TEXTURE_BYTES);
    assert_eq!(t.last(), 8);
    assert!(!base.same_size(t));
    let filtered = Texture::decode(
        square
            | TEXTURE_LINEAR
            | TEXTURE_MIP_LINEAR
            | TEXTURE_EDGE_S
            | TEXTURE_EDGE_T
            | TEXTURE_MAG_DIFFERENT,
    )
    .unwrap();
    assert!(t.same_size(filtered));
    let rect = Texture::decode(0x0307 | TEXTURE_MIP_LINEAR).unwrap();
    assert_eq!(rect.bytes(), (7 * 3 + 3 + 1) * 4);
    assert!(t.placed(SLOTS).is_none());
    let mut dst = [0; PACKET / 4];
    for slot in 0..SLOTS {
        let placed = t.placed(slot).unwrap();
        assert_eq!(Op::CreateImage(placed).encode(1, &mut dst), Some(18));
        assert_eq!(dst[6], 5 + slot as u32);
        assert_eq!(&dst[10..15], &[256, 256, 1, 1, 8]);
        assert_eq!(Op::CreateView(placed).encode(1, &mut dst), Some(15));
        assert_eq!(
            &dst[9..14],
            &[60 + slot as u32, 5 + slot as u32, 67, 0, 8 << 8]
        );
    }
    let pixels = [0xab; CHUNK_BYTES + 4];
    let full = &pixels[..CHUNK_BYTES];
    let n = Op::Upload(t, 0, 192, full).encode(1, &mut dst).unwrap();
    assert_eq!(&dst[15..20], &[192, 0, 256, 64, 1]);
    assert_eq!(dst[n - 1], 0xabababab);
    assert!(
        Op::Upload(t, 0, 192, full)
            .encode(1, &mut dst[..n - 1])
            .is_none()
    );
    for (level, y, input) in [
        (0, 193, full),
        (0, u32::MAX, full),
        (1, 0, &pixels[..1]),
        (8, 0, &pixels[..8]),
        (9, 0, &pixels[..4]),
        (0, 0, &pixels[..]),
        (0, 0, &pixels[..0]),
    ] {
        assert!(Op::Upload(t, level, y, input).encode(1, &mut dst).is_none());
    }
    assert!(
        Op::Upload(t, 8, 0, &pixels[..4])
            .encode(1, &mut dst)
            .is_some()
    );
    assert_eq!(&dst[9..13], &[5, 8, 0, 4]);
}

#[test]
fn virgl_full_textured_lighting_packet_fits_and_reuses_all_streams() {
    use super::virgl::{GEOMETRY_BYTES, Geometry, Lighting, PACKET, Readback, Texture};
    use deados_abi::graphics::{TRIANGLE_GROUPS, TRIANGLE_MULTI_WORDS, TRIANGLE_VERTICES as COUNT};
    let mut groups = [0; TRIANGLE_GROUPS * TRIANGLE_MULTI_WORDS];
    for (i, g) in groups.chunks_exact_mut(TRIANGLE_MULTI_WORDS).enumerate() {
        g[0] = ((i + 1) * COUNT / TRIANGLE_GROUPS) as u32;
        g[36] = 1f32.to_bits();
        g[91] = 1f32.to_bits();
        g[95] = (i as f32 * 0.125).to_bits();
    }
    let mut data = vec![0; COUNT * 10];
    for (i, v) in data[..COUNT * 8].chunks_exact_mut(8).enumerate() {
        v[0] = (i as f32).to_bits();
        v[3] = 1f32.to_bits();
    }
    let mut out = vec![0; PACKET / 4];
    let mut cache = Geometry::new(vec![0; GEOMETRY_BYTES / 4]);
    let screen = Region::full(512, 512);
    for angle in [0f32, 1.] {
        groups[1] = angle.to_bits();
        let mut words = 0;
        cache
            .draw_with_lighting(
                &data,
                Some(Texture::decode(0x101).unwrap()),
                Some((screen, screen)),
                Some(Lighting {
                    groups: &groups,
                    rect: Readback::new(512, 512).unwrap(),
                }),
                |op| {
                    words = op.encode(1, &mut out).unwrap();
                    Ok(())
                },
            )
            .unwrap();
        let stream = &out[8..words];
        assert!(stream.windows(3).any(|p| p == [0x2001f, 70, 0]));
        let packets = stream.windows(99).filter(|p| p[..3] == [0x62000c, 0, 0]);
        assert!(
            packets
                .map(|p| &p[3..])
                .eq(groups.chunks_exact(TRIANGLE_MULTI_WORDS).map(|g| &g[1..]))
        );
        assert_eq!(cache.stats.vertex_bytes, (COUNT * 40) as u64);
        assert_eq!(cache.stats.indexed, 0);
        assert_eq!(words > data.len(), cache.stats.batches == 1);
    }
    assert_eq!(cache.stats.lit_reuses, 1);
    assert_eq!(cache.stats.lit_groups, 2 * TRIANGLE_GROUPS as u64);

    // A fully opaque glyph uses every cursor vertex. Its upload and
    // draw must fit alongside the maximum resident lighting state.
    let id = cache.register(1, &data, true, |_| Ok(())).unwrap().unwrap();
    let frame = frames::Frame {
        count: COUNT,
        dst: screen,
        screen,
        mask: Some(crate::graphics::present::CursorMask {
            x: 8,
            y: 8,
            rows: [0x1fffff; 21],
            ..Default::default()
        }),
    };
    cache
        .draw_buffer(
            1,
            id,
            Some(Texture::decode(0x101).unwrap()),
            Some(&frame),
            Lighting {
                groups: &groups,
                rect: Readback::new(512, 512).unwrap(),
            },
            |op| {
                let n = op.encode(2, &mut out).unwrap();
                assert_eq!(
                    out[8..n]
                        .windows(4)
                        .filter(|w| *w == [0xc0008, 0, 441, 0])
                        .count(),
                    1
                );
                Ok(())
            },
        )
        .unwrap();
}

#[test]
fn virgl_sample_bounds_both_streams_and_restores_plain_shaders() {
    use super::virgl::{PACKET, Texture};
    use deados_abi::graphics::TRIANGLE_VERTICES as COUNT;
    let t = Texture::decode(0x101).unwrap();
    let mut dst = [0; PACKET / 4];
    let mut data = [0; COUNT * 10];
    for v in data[..COUNT * 8].chunks_exact_mut(8) {
        v[3] = 1f32.to_bits();
    }
    data[COUNT * 8] = (-65536f32).to_bits();
    let n = encode_draw(&data, Some(t), None, &mut dst).unwrap();
    assert_eq!(&dst[n - 6..n], &[0x2001f, 7, 0, 0x2001f, 8, 1]);
    let screen = Region::full(512, 512);
    assert_eq!(
        encode_draw(&data, Some(t), Some((screen, screen)), &mut dst),
        Some(n + 22)
    );
    assert!(encode_draw(&data[1..], Some(t), None, &mut dst).is_none());
    for bad in [f32::NAN, f32::INFINITY, -65537.] {
        data[COUNT * 8] = bad.to_bits();
        assert!(encode_draw(&data, Some(t), None, &mut dst).is_none());
    }
}

#[test]
fn cursor_motion_copies_only_the_old_box_and_flushes_both_positions() {
    use super::virgl::{CursorMove, Op, Resource::*};
    use crate::graphics::present::CursorMask;
    let client = Region {
        x: 8,
        y: 17,
        width: 30,
        height: 23,
    };
    let screen = Region::full(120, 80);
    let mut old = CursorMask {
        x: 27,
        y: 19,
        ..Default::default()
    };
    old.rows[3] = 5;
    let mut new = CursorMask {
        x: 2,
        y: 4,
        ..Default::default()
    };
    new.rows[0] = 1;
    let movement = CursorMove::new(client, screen, Some(&old), Some(&new)).unwrap();
    assert_eq!(movement.erased_pixels(), 12);
    assert_eq!(
        movement.damage(),
        Region {
            x: 10,
            y: 21,
            width: 28,
            height: 19
        }
    );
    let mut packet = [0; 256];
    for src in [Color, SecondColor] {
        let n = Op::MoveCursor(src, movement)
            .encode(1, &mut packet)
            .unwrap();
        assert_eq!(packet[8], 0x150010);
        assert_eq!(&packet[15..22], &[35, 40, 0, 3, 4, 1, src as u32]);
        assert_eq!(&packet[24..30], &[27, 23, 0, 3, (-4i32) as u32, 1]);
        assert_eq!(packet[30] & 255, 9);
        assert!(
            Op::MoveCursor(src, movement)
                .encode(2, &mut packet[..n - 1])
                .is_none()
        );
    }
    let leave = CursorMove::new(client, screen, Some(&old), None).unwrap();
    assert_eq!(
        Op::MoveCursor(Color, leave).encode(3, &mut packet),
        Some(30)
    );
    assert!(
        Op::MoveCursor(Depth, leave)
            .encode(4, &mut packet)
            .is_none()
    );
    let enter = CursorMove::new(client, screen, None, Some(&new)).unwrap();
    assert_eq!(enter.erased_pixels(), 0);
    Op::MoveCursor(Color, enter).encode(5, &mut packet).unwrap();
    assert_eq!(packet[8] & 255, 9);
    assert!(CursorMove::new(client, screen, None, None).is_none());
    assert!(CursorMove::new(client, Region::full(37, 40), Some(&old), None).is_none());
    old.x += 1;
    assert!(CursorMove::new(client, screen, Some(&old), None).is_none());
    new.y = u32::MAX;
    assert!(CursorMove::new(client, screen, None, Some(&new)).is_none());
}

#[test]
fn masked_blits_overlay_only_the_opaque_pixels_after_one_complete_copy() {
    use super::virgl::{Op, Resource::SecondColor};
    use crate::graphics::present::CursorMask;
    let client = Region {
        x: 8,
        y: 17,
        width: 30,
        height: 23,
    };
    let screen = Region::full(120, 80);
    let mut packet = vec![0u32; virgl::PACKET / 4];
    for (x, y) in [(0, 0), (4, 1), (9, 2)] {
        let mut mask = CursorMask {
            x,
            y,
            ..Default::default()
        };
        for (i, row) in mask.rows.iter_mut().enumerate() {
            *row = [0x155555, 0xaaaaa, 0, 0x1fffff, 0x1fffff][i % 5];
        }
        mask.white = mask.rows.map(|bits| bits & 0x333333);
        let op = Op::Blit(SecondColor, client, screen, Some(&mask));
        let n = op.encode(1, &mut packet).unwrap();
        assert_eq!(packet[8], 0x150010);
        assert_eq!(&packet[15..17], &[8, 40]);
        assert_eq!(&packet[18..20], &[30, 23]);
        assert_eq!(packet[21], SecondColor as u32);
        let mut pixels = [[None; 30]; 23];
        let count = mask
            .rows
            .iter()
            .map(|r| r.count_ones() as usize)
            .sum::<usize>();
        let upload = &packet[30..];
        assert_eq!(upload[0], 9 | ((11 + 8 * count as u32) << 16));
        assert_eq!(upload[1], virgl::Resource::CursorVertices as u32);
        assert_eq!(upload[9], count as u32 * 32);
        let end = 12 + count * 8;
        let coord = |value| {
            let at = (1. + f32::from_bits(value)) * 4096.;
            assert_eq!(at.fract(), 0.5);
            at as u32
        };
        for vertex in upload[12..end].chunks_exact(8) {
            let x = coord(vertex[0]) - client.x;
            let y = screen.height - 1 - coord(vertex[1]) - client.y;
            let c = vertex[4];
            assert!(c == 0 || c == 1f32.to_bits());
            assert_eq!(&vertex[2..], &[0, 1f32.to_bits(), c, c, c, 1f32.to_bits()]);
            assert_eq!(
                pixels[y as usize][x as usize].replace(if c == 0 { 0 } else { 0xffffff }),
                None
            );
        }
        let commands = &upload[end..n - 30];
        assert_eq!(&commands[..4], &[0x30005, 1, 0, 68]);
        assert_eq!(&commands[18..22], &[0xc0008, 0, count as u32, 0]);
        assert_eq!(
            &commands[commands.len() - 6..],
            &[0x10302, 5, 0x30005, 1, 2, 1]
        );
        for (row, line) in pixels.into_iter().enumerate() {
            for (col, value) in line.into_iter().enumerate() {
                let ink = row >= y as usize
                    && col >= x as usize
                    && mask
                        .rows
                        .get(row - y as usize)
                        .is_some_and(|bits| bits & (1 << (col - x as usize)) != 0);
                assert_eq!(
                    value,
                    ink.then(|| if (col - x as usize) % 4 < 2 {
                        0xffffff
                    } else {
                        0
                    })
                );
            }
        }
        assert!(op.encode(1, &mut packet[..n - 1]).is_none());
        mask.white[0] = u32::MAX;
        assert!(
            Op::Blit(SecondColor, client, screen, Some(&mask))
                .encode(1, &mut packet)
                .is_none()
        );
    }
    for (x, y, bits) in [(30, 0, 1), (0, 23, 1), (29, 0, 2), (0, 0, 1 << 21)] {
        let mut mask = CursorMask {
            x,
            y,
            ..Default::default()
        };
        mask.rows[0] = bits;
        assert!(
            Op::Blit(SecondColor, client, screen, Some(&mask))
                .encode(1, &mut packet)
                .is_none()
        );
    }
}

#[test]
fn virgl_packets_separate_context_resource_and_guest_addresses() {
    use super::virgl::{Op, PLANE, Readback, Resource::*};
    let mut dst = [u32::MAX; 1536];
    let ticket = 0x1234_5678_fedc_ba98;
    assert_eq!(Op::Context.encode(ticket, &mut dst), Some(24));
    assert_eq!(&dst[..8], &[0x200, 1, 0xfedc_ba98, 0x1234_5678, 1, 0, 6, 0]);
    assert_eq!(Op::Create(Depth).encode(ticket, &mut dst), Some(18));
    assert_eq!(&dst[6..12], &[3, 2, 18, 1, 512, 512]);
    assert_eq!(
        Op::Backing(Color, 0x1_8000_0000).encode(ticket, &mut dst),
        Some(12)
    );
    assert_eq!(&dst[6..12], &[2, 1, 0x8000_0000, 1, PLANE as u32, 0]);
    assert!(
        Op::Backing(Color, u64::MAX - 4095)
            .encode(ticket, &mut dst)
            .is_none()
    );
    for (w, h) in [(0, 1), (1, 0), (513, 512), (1, u32::MAX)] {
        assert!(Readback::new(w, h).is_none());
    }
    assert_eq!(Readback::new(512, 512).unwrap().plane_bytes(), PLANE);
    let rect = Readback::new(301, 127).unwrap();
    assert_eq!(rect.plane_bytes(), 301 * 127 * 4);
    assert!(Op::Read(Vertices, rect).encode(ticket, &mut dst).is_none());
    assert_eq!(Op::Read(Color, rect).encode(ticket, &mut dst), Some(18));
    assert_eq!(&dst[6..18], &[0, 0, 0, 301, 127, 1, 0, 0, 2, 0, 1204, 0]);
    assert!(Op::Pipeline.encode(ticket, &mut dst[..24]).is_none());
    let n = Op::Pipeline.encode(ticket, &mut dst).unwrap();
    assert_eq!(dst[6] as usize, (n - 8) * 4);
    assert_eq!(&dst[n - 3..n], &[0x2001f, 8, 1]);
}

#[test]
fn virgl_target_tickets_are_single_use_and_bound_to_owner_and_extent() {
    use virgl::{Readback, Target};
    let mut target = Target::default();
    let rect = Readback::new(64, 48).unwrap();
    let swapped = Readback::new(48, 64).unwrap();
    let start = |resume: bool| {
        assert!(!resume);
        Ok(())
    };
    let first = target.stage(1, 0, rect, start).unwrap().unwrap();
    assert!(target.matches(1, first, rect));
    assert!(!target.matches(2, first, rect));
    assert!(!target.matches(1, first, swapped));
    assert_ne!(first, 0);
    assert!(!target.take(1, first, swapped));
    assert!(!target.discard(2, first));
    assert_eq!(target.stage(2, first, rect, |_| panic!()), Ok(None));
    assert_eq!(target.stage(1, first, swapped, |_| panic!()), Ok(None));
    let second = target
        .stage(1, first, rect, |resume| {
            assert!(resume);
            Ok(())
        })
        .unwrap()
        .unwrap();
    assert_ne!(first, second);
    assert!(!target.take(1, first, rect));
    target.retire(2);
    assert!(target.take(1, second, rect));
    assert!(!target.take(1, second, rect));
    let old = target.stage(1, 0, rect, start).unwrap().unwrap();
    let new = target.stage(2, 0, rect, start).unwrap().unwrap();
    assert_eq!(target.stage(1, old, rect, |_| panic!()), Ok(None));
    assert_eq!(target.stage(2, new, rect, |_| Err("lost")), Err("lost"));
    assert!(!target.take(2, new, rect));
    let exited = target.stage(2, 0, rect, start).unwrap().unwrap();
    target.retire(2);
    assert!(!target.take(2, exited, rect));
    let replaced = target.stage(2, 0, rect, start).unwrap().unwrap();
    target.invalidate();
    assert!(!target.take(2, replaced, rect));
}

#[test]
fn virgl_continuation_omits_only_the_color_and_depth_clear() {
    use virgl::{GEOMETRY_BYTES, Geometry, Op};
    let mut normal = [0; 512];
    let mut resumed = [0; 512];
    Geometry::new(vec![0; GEOMETRY_BYTES / 4])
        .draw(&quad(), None, None, |op| {
            let Op::Draw(draw) = op else { panic!() };
            let n = op.encode(1, &mut normal).unwrap();
            let m = Op::Stage(draw, None).encode(1, &mut resumed).unwrap();
            let clear = [0x80007, 5, 0, 0, 0, 0, 0, 0x3ff00000, 0];
            let at = normal
                .windows(clear.len())
                .position(|v| v == clear)
                .unwrap();
            assert_eq!(n, m + clear.len());
            assert_eq!(&normal[8..at], &resumed[8..at]);
            assert_eq!(&normal[at + clear.len()..n], &resumed[at..m]);
            let rgb = [0.25f32, 0.5, 1.].map(f32::to_bits);
            assert_eq!(Op::Stage(draw, Some(rgb)).encode(1, &mut resumed), Some(n));
            assert_eq!(&resumed[at + 2..at + 5], &rgb);
            assert_eq!(resumed[at + 5], 1f32.to_bits());
            assert_eq!(&normal[at + 6..n], &resumed[at + 6..n]);
            assert!(
                Op::Stage(draw, Some([u32::MAX; 3]))
                    .encode(1, &mut resumed)
                    .is_none()
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn virgl_swap_fits_full_geometry_and_cursor_and_matches_separate_commands() {
    use crate::graphics::present::CursorMask;
    use deados_abi::graphics::TRIANGLE_VERTICES;
    use virgl::{CursorCache, GEOMETRY_BYTES, Geometry, Op, PACKET, Resource::Color};
    let mut vertices = vec![0; TRIANGLE_VERTICES * 8];
    for (i, v) in vertices.chunks_exact_mut(8).enumerate() {
        v[0] = (i as f32 / TRIANGLE_VERTICES as f32).to_bits();
        v[3] = 1f32.to_bits();
    }
    let frame = frames::Frame {
        count: TRIANGLE_VERTICES,
        dst: Region {
            x: 7,
            y: 9,
            width: 512,
            height: 512,
        },
        screen: Region::full(1024, 768),
        mask: Some(CursorMask {
            rows: [(1 << CursorMask::SIDE) - 1; CursorMask::SIDE],
            ..Default::default()
        }),
    };
    let mut combined = vec![0; PACKET / 4];
    let mut draw = combined.clone();
    let mut blit = combined.clone();
    let mut separate = Geometry::new(vec![0; GEOMETRY_BYTES / 4]);
    let mut fused = Geometry::new(vec![0; GEOMETRY_BYTES / 4]);
    let mut original = CursorCache::default();
    let mut cache = CursorCache::default();
    for clear in [Some([0; 3]), None] {
        let mut n = 0;
        separate
            .stage(&vertices, clear, None, |op| {
                n = op.encode(1, &mut draw).unwrap();
                Ok(())
            })
            .unwrap();
        let m = Op::Blit(Color, frame.dst, frame.screen, frame.mask.as_ref())
            .encode_cached(2, &mut blit, &mut original)
            .unwrap();
        fused
            .stage(&vertices, clear, Some(&frame), |op| {
                let k = op.encode_cached(1, &mut combined, &mut cache).unwrap();
                assert_eq!(k, n + m - 8);
                assert_eq!(&combined[8..n], &draw[8..n]);
                assert_eq!(&combined[n..k], &blit[8..m]);
                assert_eq!(combined[6] as usize, (k - 8) * 4);
                Ok(())
            })
            .unwrap();
        assert_eq!(cache.uploads, 1);
    }
    assert_eq!(
        cache.bytes,
        (CursorMask::SIDE * CursorMask::SIDE * 32) as u64
    );
    let mut invalid = frame;
    invalid.dst.x = 800;
    assert!(
        fused
            .stage(&vertices, None, Some(&invalid), |op| {
                op.encode(3, &mut combined)
                    .map(|_| ())
                    .ok_or("outside scanout")
            })
            .is_err()
    );
}

#[test]
fn virgl_second_frame_draws_offscreen_and_blits_from_the_matching_surface() {
    use virgl::{GEOMETRY_BYTES, Geometry, Op, Resource::*};
    let mut dst = [0; 512];
    let mut geometry = Geometry::new(vec![0; GEOMETRY_BYTES / 4]);
    geometry
        .draw(&quad(), None, None, |op| {
            let Op::Draw(draw) = op else { panic!() };
            let n = Op::SecondDraw(draw).encode(5, &mut dst).unwrap();
            assert_eq!(&dst[8..12], &[0x30005, 1, 67, 66]);
            assert_eq!(&dst[n - 4..n], &[0x30005, 1, 2, 1]);
            assert!(!dst[8..n].contains(&0x150010));
            Ok(())
        })
        .unwrap();

    let screen = Region::full(1024, 768);
    let r = Region {
        x: 8,
        y: 16,
        width: 300,
        height: 200,
    };
    for source in [Color, SecondColor] {
        assert_eq!(
            Op::Blit(source, r, screen, None).encode(6, &mut dst),
            Some(30)
        );
        assert_eq!(dst[8], 0x150010);
        assert_eq!(dst[12], 1);
        assert_eq!(&dst[15..17], &[8, 552]);
        assert_eq!(dst[21], source as u32);
        assert_eq!(dst[28], (-200i32) as u32);
    }
    assert!(
        Op::Blit(SecondDepth, r, screen, None)
            .encode(7, &mut dst)
            .is_none()
    );
    assert!(
        Op::Blit(SecondColor, r, Region::full(307, 216), None)
            .encode(8, &mut dst)
            .is_none()
    );
}

#[test]
fn retained_frame_snapshots_color_before_scanout() {
    use super::virgl::{
        Op,
        Resource::{FrameColor, SecondColor},
        SIDE, frame,
    };
    let screen = Region::full(1024, 768);
    let dst = Region {
        x: 200,
        y: 200,
        width: 80,
        height: 64,
    };
    let mut packet = [0; 44];
    let slot = frame::SURFACES - 1;
    let op = Op::PublishFrame(slot, dst, screen, None);
    assert_eq!(op.encode(1, &mut packet), Some(44));
    // Copy exactly the caller's color through the secondary target. The
    // scanout blit, unlike the copy, reverses the source Y direction.
    assert_eq!(packet[8], 0x0d0011);
    assert_eq!(packet[9], SecondColor as u32);
    assert_eq!(packet[14], frame::surface_resource(slot, false));
    assert_eq!(&packet[19..22], &[80, 64, 1]);
    assert_eq!(packet[22], 0x150010);
    assert_eq!(packet[26], 1);
    assert_eq!(&packet[29..31], &[200, 504]);
    assert_eq!(packet[35], SecondColor as u32);
    assert_eq!(packet[42], (-64i32) as u32);
    assert!(op.encode(1, &mut packet[..43]).is_none());
    for (width, height) in [(SIDE + 1, 64), (64, SIDE + 1), (801, 561)] {
        let client = Region {
            width,
            height,
            ..dst
        };
        assert_eq!(
            Op::PublishFrame(slot, client, screen, None).encode(1, &mut packet),
            Some(44)
        );
        assert_eq!(&packet[19..22], &[width, height, 1]);
        assert_eq!(packet[9], packet[35]);
        assert_eq!(packet[9], FrameColor as u32);
        assert!(
            Op::Blit(SecondColor, client, screen, None)
                .encode(1, &mut packet)
                .is_none()
        );
    }
    for (index, client) in [
        (frame::SURFACES, dst),
        (slot, Region { width: 825, ..dst }),
        (slot, Region { x: u32::MAX, ..dst }),
        (slot, Region { y: 710, ..dst }),
        (slot, Region { height: 0, ..dst }),
    ] {
        assert!(
            Op::PublishFrame(index, client, screen, None)
                .encode(1, &mut packet)
                .is_none()
        );
    }
}

#[test]
fn large_frame_snapshot_bounds_backing_transfer_and_cursor_erase() {
    use super::virgl::{CursorMove, Op, Resource::*, Snapshot, frame};
    use crate::graphics::present::CursorMask;
    use deados_abi::graphics::frame::MAX_SIDE;

    let screen = Region::full(1024, 768);
    let extent = Snapshot::for_screen(screen);
    assert_eq!(extent.bytes(), 1024 * 768 * 4);
    for address in [0, 4097, u64::MAX - 4095] {
        assert!(extent.create(address).is_none());
    }
    let id = FrameColor as u32;
    assert!(id < frame::VBO);
    let mut packet = [0; 44];
    let [create, attach, link] = extent.create(0x1_0000_2000).unwrap();
    assert_eq!(create.encode(1, &mut packet), Some(18));
    assert_eq!(&packet[6..12], &[id, 2, 1, 10, 1024, 768]);
    assert_eq!(attach.encode(2, &mut packet), Some(12));
    assert_eq!(&packet[6..12], &[id, 1, 8192, 1, 1024 * 768 * 4, 0]);
    assert_eq!(link.encode(3, &mut packet), Some(8));
    assert_eq!((packet[0], packet[6]), (0x202, id));
    let client = Region {
        x: 64,
        y: 64,
        width: 801,
        height: 601,
    };
    let (read, bytes) = extent.read(client).unwrap();
    assert_eq!(bytes, 801 * 601 * 4);
    assert_eq!(read.encode(4, &mut packet), Some(18));
    assert_eq!(packet[0], 0x206);
    assert_eq!(
        &packet[6..18],
        &[0, 0, 0, 801, 601, 1, 0, 0, id, 0, 3204, 0]
    );
    for (w, h) in [(0, 601), (1025, 400), (1, 769), (512, 512)] {
        assert!(extent.read(Region::full(w, h)).is_none());
    }
    let huge = Region::full(4096, 2160);
    let max = Region::full(MAX_SIDE, MAX_SIDE);
    let large = Snapshot::for_screen(huge);
    assert_eq!(large.bytes(), 4 * (MAX_SIDE as usize).pow(2));
    assert_eq!(large.read(max).unwrap().1, large.bytes());
    assert_eq!(
        Op::PublishFrame(0, max, huge, None).encode(1, &mut packet),
        Some(44)
    );
    assert!(
        Op::PublishFrame(0, Region::full(MAX_SIDE + 1, 1), huge, None)
            .encode(1, &mut packet)
            .is_none()
    );
    let mut old = CursorMask {
        x: 799,
        y: 600,
        ..Default::default()
    };
    old.rows[0] = 3;
    let leave = CursorMove::new(client, screen, Some(&old), None).unwrap();
    assert_eq!(leave.secondary_color(), FrameColor);
    assert_eq!(
        Op::MoveCursor(FrameColor, leave).encode(5, &mut packet),
        Some(30)
    );
    assert_eq!(&packet[15..22], &[863, 103, 0, 2, 1, 1, id]);
    assert_eq!(&packet[24..30], &[799, 601, 0, 2, u32::MAX, 1]);
    for source in [Color, SecondColor] {
        assert!(
            Op::MoveCursor(source, leave)
                .encode(5, &mut packet)
                .is_none()
        );
    }
    old.rows[0] = 7;
    assert!(CursorMove::new(client, screen, Some(&old), None).is_none());
}

#[test]
fn virgl_present_checks_both_planes_and_only_blits_to_scanout() {
    use super::virgl::PACKET;
    use deados_abi::graphics::TRIANGLE_VERTICES;
    let mut vertices = [0; TRIANGLE_VERTICES * 8];
    for v in vertices.chunks_exact_mut(8) {
        v[3] = 1f32.to_bits();
    }
    let screen = Region::full(1024, 768);
    let client = Region {
        x: 724,
        y: 568,
        width: 300,
        height: 200,
    };
    let mut dst = [0; PACKET / 4];
    let n = encode_draw(&vertices, None, Some((client, screen)), &mut dst).unwrap();
    assert_eq!(
        &dst[n - 22..n],
        &[
            0x150010,
            15,
            0,
            0,
            1,
            0,
            2,
            724,
            0,
            0,
            300,
            200,
            1,
            2,
            0,
            1,
            0,
            200,
            0,
            300,
            (-200i32) as u32,
            1
        ]
    );
    for bad in [
        Region {
            x: u32::MAX,
            ..client
        },
        Region { y: 569, ..client },
        Region::full(513, 10),
        Region::full(300, 0),
    ] {
        assert!(encode_draw(&vertices, None, Some((bad, screen)), &mut dst).is_none());
    }
}

#[test]
fn virgl_only_accepts_bounded_complete_clip_space_triangles() {
    use super::virgl::{PACKET, valid};
    use deados_abi::graphics::TRIANGLE_VERTICES;
    let mut input = [0u32; TRIANGLE_VERTICES * 8 + 24];
    for v in input.chunks_exact_mut(8) {
        v[3] = 0x3f800000;
    }
    assert!(!valid(&[]));
    assert!(!valid(&input[..23]));
    assert!(!valid(&input));
    let mut dst = [0; PACKET / 4];
    let n = encode_draw(&input[..TRIANGLE_VERTICES * 8], None, None, &mut dst).unwrap();
    assert_eq!(dst[6] as usize, (n - 8) * 4);
    assert_eq!(dst[n - 13] as usize, TRIANGLE_VERTICES);
    for (index, bits) in [
        (0, 0x7fc00000),
        (1, 0xbf800001),
        (2, 0x7f800000),
        (3, 0),
        (3, 0xbf800000),
        (4, 0x40000000),
        (7, 0xffffffff),
    ] {
        let mut bad = [0; 24];
        bad.copy_from_slice(&input[..24]);
        bad[index] = bits;
        assert!(encode_draw(&bad, None, None, &mut dst).is_none());
    }
}

#[test]
fn pci_capabilities_are_bounded_and_non_overlapping() {
    let mut pci = [0u32; 64];
    pci[0x34 / 4] = 0x40;
    pci[16..20].copy_from_slice(&[0x0110_5009, 2, 0, 4096]);
    pci[20..25].copy_from_slice(&[0x0214_0009, 2, 0x3000, 4096, 4]);
    let parse = |data: &[u32; 64]| Registers::parse(|at| data[at as usize / 4]);
    let registers = parse(&pci).unwrap();
    assert_eq!(registers.doorbell(3), Some(0x300c));
    assert_eq!(registers.doorbell(1024), None);
    assert_eq!(registers.capsets, None);
    let mut device = pci;
    device[20] = 0x0214_6409;
    device[25..29].copy_from_slice(&[0x0410_0009, 2, 0x2000, 16]);
    assert_eq!(parse(&device).unwrap().capsets, Some(0x200c));
    for (index, value) in [
        (26, 4),
        (27, 0),
        (27, 0x2001),
        (27, 0x2ffc),
        (27, 0x4000),
        (28, 15),
    ] {
        let mut bad = device;
        bad[index] = value;
        assert_eq!(parse(&bad).unwrap().capsets, None);
    }
    for (index, value) in [
        (16, 0x0110_4009),
        (16, 0x0110_5109),
        (17, 0),
        (19, 55),
        (20, 0x0210_0009),
        (22, 32),
        (22, 0xffff_f000),
        (23, 4097),
        (24, 3),
    ] {
        let mut bad = pci;
        bad[index] = value;
        assert_eq!(parse(&bad), None);
    }
}

#[test]
fn one_resource_uses_guest_physical_addresses_and_full_row_stride() {
    let mut words = [0; REQUEST_WORDS];
    let mut request = |command: Command| {
        let n = command.encode(1024, 768, 0x1234_5678_fedc_ba98, &mut words)?;
        Some((n, words))
    };
    let (n, w) = request(Command::Create).unwrap();
    assert_eq!(n, 10);
    assert_eq!(
        &w[..n],
        &[0x101, 1, 0xfedc_ba98, 0x1234_5678, 0, 0, 1, 2, 1024, 768]
    );
    let (n, w) = request(Command::Attach(0x12_ffff_f000)).unwrap();
    assert_eq!(&w[6..n], &[1, 1, 0xffff_f000, 0x12, 3 << 20, 0]);
    assert!(request(Command::Attach(u64::MAX)).is_none());
    let r = Region {
        x: 40,
        y: 20,
        width: 1,
        height: 1,
    }
    .include(Region {
        x: 10,
        y: 30,
        width: 2,
        height: 1,
    });
    let (n, w) = request(Command::Transfer(r)).unwrap();
    assert_eq!(&w[6..n], &[10, 20, 31, 11, (20 * 1024 + 10) * 4, 0, 1, 0]);
    let (n, w) = request(Command::Flush(r)).unwrap();
    assert_eq!(&w[6..n], &[10, 20, 31, 11, 1, 0]);
    for invalid in [
        Region { width: 0, ..r },
        Region { x: u32::MAX, ..r },
        Region { y: 758, ..r },
    ] {
        assert!(request(Command::Transfer(invalid)).is_none());
        assert!(request(Command::Flush(invalid)).is_none());
    }
    assert_eq!(request(Command::Bind).unwrap().1[11], 1);
    assert_eq!(request(Command::Disable).unwrap().1[11], 0);
    assert_eq!(request(Command::Detach).unwrap().1[0], 0x107);
    assert_eq!(request(Command::Unref).unwrap().1[0], 0x102);
}

#[test]
fn require_enabled_scanout_complete_response_and_exact_fence() {
    let mut reply = [0; DISPLAY_WORDS];
    reply[..4].copy_from_slice(&[0x1101, 1, 8, 1]);
    let fence = 0x1_0000_0008;
    assert!(!Command::DisplayInfo.completed(fence, &reply));
    reply[10] = 1;
    assert!(Command::DisplayInfo.completed(fence, &reply));
    assert!(!Command::DisplayInfo.completed(fence, &reply[..HEADER]));
    reply[0] = 0x1100;
    assert!(Command::Create.completed(fence, &reply[..HEADER]));
    assert!(!Command::Create.completed(8, &reply[..HEADER]));
    assert!(!Command::Create.completed(fence + 1, &reply[..HEADER]));
    reply[0] = 0x1201;
    assert!(!Command::Create.completed(fence, &reply[..HEADER]));
    reply[0] = 0x1100;
    reply[1] = 0;
    assert!(!Command::Create.completed(fence, &reply[..HEADER]));
}
