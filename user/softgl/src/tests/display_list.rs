use super::{Context, Surface, target};
use crate::Command::*;

fn setup() -> (Context, Surface) {
    let (mut c, mut s) = target();
    for cap in [0xb44, 0xb50, 0x4000, 0xb71, 0xba1] {
        c.submit(&mut s, Enable(cap, true));
    }
    s.set_list_renderer(16, 36, |v, _, _, groups, buffer, _| {
        assert_eq!(v.len(), groups.last().unwrap()[0] as usize);
        assert!(buffer.is_some());
        false // force CPU replay including the cached vertex data
    });
    s.set_list_buffers(|v, uv| Some(v.len() as u32 + uv.len() as u32), |_| {});
    (c, s)
}

fn record(c: &mut Context, s: &mut Surface, id: u32, x: f32, color: [f32; 4]) {
    c.new_list(id, 0x1300);
    for cmd in [
        Material(0x404, 0x1602, color),
        Shade(0x1d00),
        Normal([0., 0., 1.]),
        Tex([0.75, 0., 0., 1.]),
        Begin(7),
        Vertex([x - 0.25, -0.5, 0.]),
        Vertex([x + 0.25, -0.5, 0.]),
        Vertex([x + 0.25, 0.5, 0.]),
        Vertex([x - 0.25, 0.5, 0.]),
        End,
        Normal([1., 0., 0.]),
        Shade(0x1d01),
        Tex([0.25, 0., 0., 1.]),
    ] {
        c.submit(s, cmd);
    }
    c.end_list();
}

const RED: [f32; 4] = [1., 0., 0., 1.];
const GREEN: [f32; 4] = [0., 1., 0., 1.];

#[test]
fn compiled_lists_refresh_transforms_state_queries_and_replay() {
    let (mut c, mut s) = setup();
    record(&mut c, &mut s, 1, 0., RED);
    c.submit(&mut s, Call(1));
    assert_eq!(s.pixels()[8 * 16 + 8], 0xff0000);
    c.submit(&mut s, Clear(0x4100));
    c.submit(&mut s, Translate([0.5, 0., 0.]));
    c.submit(&mut s, Shade(0x1d00));
    c.submit(&mut s, Normal([0., 1., 0.]));
    c.submit(&mut s, Tex([0.; 4]));
    c.submit(&mut s, Material(0x404, 0x1602, GREEN));
    c.begin_query(0x8c87, 5);
    assert!(c.submit_grouped(&mut s, Call(1)));
    assert!(s.reused_list());
    assert_eq!(c.normal, [1., 0., 0.]);
    assert_eq!(c.texcoord[0], [0.25, 0., 0., 1.]);
    assert_eq!(
        c.lighting_values(crate::LegacyParameter::Material(0x404), 0x1201),
        Some(RED.as_slice())
    );
    assert!(!c.flat);
    assert!(s.present_lists(&c, |v, _, _, g, id| v.len() == 6
        && id == Some(6)
        && g[0][4] == 0.5f32.to_bits()));
    s.finish_list_batch(&mut c);
    c.end_query(0x8c87);
    assert_eq!(c.query_result(5, 0x8866), Some(1));
    assert_eq!(s.list_stats(), (1, 1, 6));
    assert_eq!(s.list_device_stats(), (0, 1, 2));
    assert_eq!(s.pixels()[8 * 16 + 8], 0);
    assert_eq!(s.pixels()[8 * 16 + 12], 0xff0000);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn retained_lists_sum_directional_lights_before_clamping_on_replay() {
    let (mut c, mut s) = setup();
    record(&mut c, &mut s, 1, 0., [1.; 4]);
    c.submit(&mut s, Call(1));
    assert_eq!(s.pixels()[8 * 16 + 8], 0xffffff);
    // The first light plus global ambient exceeds one. A negative
    // contribution from the last slot must still cancel part of it.
    for cmd in [
        Clear(0x4100),
        Enable(0x4007, true),
        Light(0x4007, 0x1203, [3., 0., 4., 0.]),
        Light(0x4007, 0x1201, [-0.75, -0.5, 0., 1.]),
    ] {
        c.submit(&mut s, cmd);
    }
    assert!(c.submit_grouped(&mut s, Call(1)));
    assert!(s.reused_list());
    // Change live state before replay to exercise the group snapshot.
    c.lighting.enabled = 1;
    s.finish_list_batch(&mut c);
    assert_eq!(s.pixels()[8 * 16 + 8], 0x99ccff);
    assert_eq!(s.list_device_stats(), (0, 0, 2));
    assert_eq!(s.list_stats(), (1, 1, 6));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn retained_groups_keep_distinct_materials_with_eight_lights_and_with_none() {
    let (mut c, mut s) = setup();
    record(&mut c, &mut s, 1, -0.5, RED);
    record(&mut c, &mut s, 2, 0.5, GREEN);
    for light in 0x4000..=0x4007 {
        c.submit(&mut s, Enable(light, true));
        c.submit(&mut s, Light(light, 0x1201, [0.05, 0.075, 0., 1.]));
    }
    for (red, green) in [(0x990000, 0x00cc00), (0x330000, 0x003300)] {
        c.submit(&mut s, Clear(0x4100));
        for id in [1, 2] {
            assert!(c.submit_grouped(&mut s, Call(id)));
        }
        s.finish_list_batch(&mut c);
        assert_eq!(s.pixels()[8 * 16 + 4], red);
        assert_eq!(s.pixels()[8 * 16 + 12], green);
        for light in 0x4000..=0x4007 {
            c.submit(&mut s, Enable(light, false));
        }
    }
    assert_eq!(s.list_stats(), (2, 2, 12));
    assert_eq!(s.list_device_stats(), (0, 0, 2));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn resident_prefix_survives_redefinition_and_shorter_draws() {
    let (mut c, mut s) = setup();
    record(&mut c, &mut s, 1, -0.5, RED);
    record(&mut c, &mut s, 2, 0.5, GREEN);
    for id in [1, 2] {
        assert!(c.submit_grouped(&mut s, Call(id)));
    }
    assert!(s.present_lists(&c, |v, _, _, _, id| v.len() == 12 && id == Some(12)));
    c.submit(&mut s, Clear(0x4100));
    c.delete_lists(2, 1);
    record(&mut c, &mut s, 2, 0., GREEN);
    for id in [1, 2] {
        assert!(c.submit_grouped(&mut s, Call(id)));
    }
    assert_eq!(s.list_stats(), (3, 1, 6));
    s.finish_list_batch(&mut c);
    assert_eq!(s.pixels()[8 * 16 + 4], 0xff0000);
    assert_eq!(s.pixels()[8 * 16 + 8], 0x00ff00);
    assert_eq!(s.pixels()[8 * 16 + 12], 0);
    c.submit(&mut s, Clear(0x4100));
    assert!(c.submit_grouped(&mut s, Call(1)));
    assert!(s.present_lists(&c, |v, _, _, _, id| v.len() == 6 && id == Some(6)));
    c.submit(&mut s, Clear(0x4100));
    let (mut other, _) = setup();
    record(&mut other, &mut s, 1, 0.5, GREEN);
    other.submit(&mut s, Call(1));
    assert_eq!(s.pixels()[8 * 16 + 4], 0);
    assert_eq!(s.pixels()[8 * 16 + 12], 0x00ff00);
    assert_eq!(s.list_stats(), (4, 2, 12));
}

#[test]
fn cached_textured_list_keeps_vertex_uv_and_rebinds_pixels() {
    let (mut c, mut s) = setup();
    record(&mut c, &mut s, 4, 0., [1.; 4]);
    c.parameter(0xde1, 0x2801, 0x2600);
    c.parameter(0xde1, 0x2800, 0x2600);
    c.submit(&mut s, Enable(0xde1, true));
    for (color, expected) in [([255, 0, 0, 255], 0xff0000), ([0, 255, 0, 255], 0x00ff00)] {
        c.image(0xde1, 0, 0x8058, [2, 1], 0, |x, _| {
            if x == 0 { [0; 4] } else { color }
        });
        c.submit(&mut s, Clear(0x4100));
        c.submit(&mut s, Call(4));
        assert_eq!(s.pixels()[8 * 16 + 8], expected);
    }
    assert_eq!(s.list_stats(), (1, 1, 6));
    c.submit(&mut s, Enable(0xde1, false));
    c.submit(&mut s, Call(4));
    assert_eq!(s.list_stats(), (2, 1, 6));
}

#[test]
fn inherited_normals_require_fresh_assembly() {
    let (mut c, mut s) = setup();
    c.new_list(1, 0x1300);
    for cmd in [
        Shade(0x1d01),
        Begin(4),
        Vertex([-1., -1., 0.]),
        Vertex([1., -1., 0.]),
        Vertex([0., 1., 0.]),
        End,
    ] {
        c.submit(&mut s, cmd);
    }
    c.end_list();
    c.submit(&mut s, Call(1));
    let bright = s.pixels()[8 * 16 + 8];
    c.submit(&mut s, Clear(0x4100));
    c.submit(&mut s, Normal([0., 0., -1.]));
    c.submit(&mut s, Call(1));
    assert!(bright > s.pixels()[8 * 16 + 8]);
    assert_eq!(s.list_stats(), (2, 0, 0));
}

#[test]
fn independent_swap_replays_cached_geometry_after_context_deletion() {
    let (mut c, mut s) = setup();
    record(&mut c, &mut s, 1, 0., RED);
    c.submit(&mut s, Call(1));
    c.submit(&mut s, Clear(0x4100));
    c.submit(&mut s, Translate([0.5, 0., 0.]));
    assert!(c.submit_grouped(&mut s, Call(1)));
    assert!(s.reused_list());
    assert!(!s.independent_swap());
    assert!(!s.present_lists(&c, |_, _, _, _, _| false));
    assert!(!s.independent_swap());
    assert!(s.present_lists(&c, |_, _, _, _, _| true));
    assert!(c.submit_grouped(&mut s, Fixed(crate::Fixed::Bind(0xde1, 7))));
    assert!(c.submit_grouped(&mut s, Enable(0xde1, true)));
    c.delete_texture(7);
    c.delete_lists(1, 1);
    assert_eq!(c.take_error(), 0);
    drop(c);

    assert!(s.independent_swap());
    assert!(!s.resize(32, 32));
    s.finish_independent_swap(); // setup rejects GPU submission
    assert!(!s.independent_swap());
    assert_eq!(s.pixels()[8 * 16 + 8], 0);
    assert_eq!(s.pixels()[8 * 16 + 12], 0xff0000);
    assert_eq!(s.depth_at(12, 8), 0.5);
    assert_eq!(s.depth_at(8, 8), 1.);

    let (mut other, _) = setup();
    record(&mut other, &mut s, 1, 0.5, GREEN);
    other.submit(&mut s, Call(1));
    assert_eq!(s.pixels()[8 * 16 + 12], 0xff0000); // equal depth fails LESS
    other.submit(&mut s, Clear(0x100));
    other.submit(&mut s, Call(1));
    assert_eq!(s.pixels()[8 * 16 + 12], 0x00ff00);
}

#[test]
fn destroying_independent_swap_releases_the_mesh_without_readback() {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static RELEASES: AtomicU32 = AtomicU32::new(0);
    let (mut c, mut s) = setup();
    s.set_list_renderer(16, 36, |_, _, _, _, _, _| panic!("unobserved swap"));
    s.set_list_buffers(
        |_, _| Some(13),
        |id| {
            assert_eq!(id, 13);
            RELEASES.fetch_add(1, Relaxed);
        },
    );
    record(&mut c, &mut s, 1, 0., RED);
    assert!(c.submit_grouped(&mut s, Call(1)));
    assert!(s.present_lists(&c, |_, _, _, _, id| id == Some(13)));
    drop(c);
    assert!(s.independent_swap());
    assert_eq!(RELEASES.load(Relaxed), 0);
    drop(s);
    assert_eq!(RELEASES.load(Relaxed), 1);
}

#[test]
fn presented_lists_survive_texture_changes_until_a_full_clear() {
    let (mut c, mut s) = setup();
    record(&mut c, &mut s, 1, 0., RED);
    s.set_list_renderer(16, 36, |_, _, _, _, _, _| {
        panic!("a replaced presentation needs no readback")
    });
    let bind = Fixed(crate::Fixed::Bind(0xde1, 7));
    let nearest = Fixed(crate::Fixed::Parameter(0xde1, 0x2801, 0x2600));
    assert!(c.submit_grouped(&mut s, Call(1)));
    assert!(s.present_lists(&c, |_, _, t, _, _| t.is_none()));
    assert!(c.submit_grouped(&mut s, bind));
    c.image(0xde1, 0, 0x8058, [1, 1], 0, |_, _| [255; 4]);
    assert!(c.submit_grouped(&mut s, nearest));
    assert!(c.submit_grouped(&mut s, Enable(0xde1, true)));
    assert!(!c.submit_grouped(&mut s, Clear(0x4100)));
    assert!(c.submit_grouped(&mut s, Call(1)));
    assert!(s.present_lists(&c, |_, _, t, _, _| t.is_some()));
    assert!(c.submit_grouped(
        &mut s,
        Fixed(crate::Fixed::Parameter(0xde1, 0x2801, 0x2601))
    ));
    assert!(c.submit_grouped(&mut s, Enable(0xde1, false)));
    assert!(!c.submit_grouped(&mut s, Clear(0x4100)));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn replay_uses_the_presented_sampler_and_restores_live_state() {
    let (mut c, mut s) = setup();
    record(&mut c, &mut s, 1, 0., [1.; 4]);
    c.bind_texture(0xde1, 42);
    c.image(0xde1, 0, 0x8058, [1, 1], 0, |_, _| [255, 0, 0, 255]);
    c.parameter(0xde1, 0x2800, 0x2600);
    c.parameter(0xde1, 0x2801, 0x2600);
    c.submit(&mut s, Enable(0xde1, true));
    s.set_list_renderer(16, 36, |_, _, texture, _, _, _| {
        let t = texture.unwrap();
        assert_eq!(t.levels[0], &[[255, 0, 0, 255]]);
        assert!(!t.linear && !t.mag_linear && t.clamp == [false, false]);
        false // The software replay must also see the original sampler.
    });
    assert!(c.submit_grouped(&mut s, Call(1)));
    assert!(s.present_lists(&c, |_, _, t, _, _| t.is_some()));
    assert!(!s.can_upload_texture(&c));
    assert!(!s.independent_swap());
    for cmd in [
        Fixed(crate::Fixed::Parameter(0xde1, 0x2800, 0x2601)),
        Fixed(crate::Fixed::Parameter(0xde1, 0x2801, 0x2601)),
        Fixed(crate::Fixed::Parameter(0xde1, 0x2802, 0x812f)),
        Fixed(crate::Fixed::Bind(0xde1, 17)),
        Enable(0xde1, false),
    ] {
        assert!(c.submit_grouped(&mut s, cmd));
    }
    assert!(!s.independent_swap()); // disabling texturing cannot detach a sampled image
    // Insert names before both bindings in the sorted object table.
    c.gen_textures(3, |i, name| assert_eq!(name as usize, i + 1));
    assert!(s.can_upload_texture(&c));
    c.image(0xde1, 0, 0x8058, [1, 1], 0, |_, _| [0, 255, 0, 255]);
    assert!(!s.present_lists(&c, |_, _, _, _, _| panic!("changed sampler")));
    c.submit(&mut s, Clear(0x100));
    assert_eq!(s.pixels()[8 * 16 + 8], 0xff0000);
    assert!(!c.is_enabled(0xde1));
    assert_eq!(c.textures.binding(), 17);
    c.bind_texture(0xde1, 42);
    assert_eq!(c.texture_parameter(0xde1, 0x2800), Some(0x2601));
    assert_eq!(c.texture_parameter(0xde1, 0x2801), Some(0x2601));
    assert_eq!(c.texture_parameter(0xde1, 0x2802), Some(0x812f));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn image_replacement_requires_resolve_even_after_rebinding_the_default_object() {
    let (mut c, mut s) = setup();
    record(&mut c, &mut s, 1, 0., [1.; 4]);
    c.image(0xde1, 0, 0x8058, [1, 1], 0, |_, _| [0, 255, 0, 255]);
    c.parameter(0xde1, 0x2801, 0x2600);
    c.submit(&mut s, Enable(0xde1, true));
    assert!(c.submit_grouped(&mut s, Call(1)));
    assert!(s.present_lists(&c, |_, _, _, _, _| true));
    assert!(c.submit_grouped(&mut s, Fixed(crate::Fixed::Bind(0xde1, 3))));
    assert!(s.can_upload_texture(&c));
    assert!(c.submit_grouped(&mut s, Fixed(crate::Fixed::Bind(0xde1, 0))));
    assert!(!s.can_upload_texture(&c));
    assert!(c.submit_grouped(&mut s, Fixed(crate::Fixed::Parameter(0xde1, 0x2800, 99))));
    assert_eq!(c.take_error(), crate::INVALID_ENUM);
    s.finish_list_batch(&mut c);
    c.image(0xde1, 0, 0x8058, [1, 1], 0, |_, _| [255, 0, 0, 255]);
    assert_eq!(s.pixels()[8 * 16 + 8], 0x00ff00);
    assert_eq!(s.depth_at(8, 7), 0.5);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn untextured_swap_resolves_before_a_draw_using_the_new_binding() {
    let (mut c, mut s) = setup();
    record(&mut c, &mut s, 1, -0.5, RED);
    record(&mut c, &mut s, 2, 0.5, [1.; 4]);
    s.set_list_renderer(16, 36, |_, _, texture, _, _, out| {
        assert!(texture.is_none());
        let (rgb, depth) = out.split_at_mut(16 * 16);
        depth.fill(1f32.to_bits());
        rgb[8 * 16 + 4] = 0xff0000;
        depth[8 * 16 + 4] = 0.5f32.to_bits();
        true
    });
    assert!(c.submit_grouped(&mut s, Call(1)));
    assert!(s.present_lists(&c, |_, _, _, _, _| true));
    assert!(c.submit_grouped(&mut s, Fixed(crate::Fixed::Bind(0xde1, 5))));
    assert!(s.can_upload_texture(&c));
    c.image(0xde1, 0, 0x8058, [1, 1], 0, |_, _| [0, 255, 0, 255]);
    assert!(c.submit_grouped(
        &mut s,
        Fixed(crate::Fixed::Parameter(0xde1, 0x2801, 0x2600))
    ));
    assert!(c.submit_grouped(&mut s, Enable(0xde1, true)));
    assert!(!c.submit_grouped(&mut s, Call(2)));
    assert_eq!(s.pixels()[8 * 16 + 4], 0xff0000);
    assert_eq!(s.pixels()[8 * 16 + 12], 0x00ff00);
    assert!(c.is_enabled(0xde1));
    assert_eq!(c.textures.binding(), 5);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn cached_list_replays_new_light_products_and_both_material_faces() {
    let (mut c, mut s) = setup();
    c.new_list(1, 0x1300);
    for cmd in [
        Material(0x408, 0x1602, [1.; 4]),
        Normal([0., 0., 1.]),
        Shade(0x1d01),
        Begin(4),
        Vertex([-1., -1., 0.]),
        Vertex([1., -1., 0.]),
        Vertex([0., 1., 0.]),
        End,
    ] {
        c.submit(&mut s, cmd);
    }
    c.end_list();
    c.submit(&mut s, Call(1));
    for cmd in [
        Clear(0x4100),
        Enable(0x4000, false),
        Enable(0x4007, true),
        LightModel(0xb53, [0.; 4]),
        Light(0x4007, 0x1200, [0.25, 0., 0., 1.]),
        Light(0x4007, 0x1201, [0., 0.5, 0., 1.]),
        Material(0x404, 0x1600, [0., 0., 0.75, 1.]),
        Material(0x405, 0x1201, RED),
    ] {
        c.submit(&mut s, cmd);
    }
    assert!(c.submit_grouped(&mut s, Call(1)));
    assert!(s.reused_list());
    assert_eq!(
        c.lighting_values(crate::LegacyParameter::Material(0x405), 0x1201)
            .unwrap(),
        [1.; 4]
    );
    // Reject submission and check the CPU replay of the exact device rows.
    s.finish_list_batch(&mut c);
    assert_eq!(s.rgba(8, 8), [64, 128, 191, 255]);
    assert_eq!(s.list_stats(), (1, 1, 3));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn recorded_offsets_follow_redefinitions_and_capture_the_call_base() {
    let (mut c, mut s) = target();
    for (id, value) in [(7, 40), (8, 60), (42, 70), (62, 80)] {
        c.new_list(id, 0x1300);
        c.submit(&mut s, ListBase(value));
        c.end_list();
    }
    let mut ids = [1u8, 2];
    c.submit(&mut s, ListBase(6));
    c.new_list(11, 0x1301);
    // SAFETY: two initialized unsigned byte offsets.
    unsafe { c.call_lists(&mut s, 2, 0x1401, ids.as_ptr()) };
    assert_eq!(c.list_base, 60);
    // The second call observes the base set by the first one.
    unsafe { c.call_lists(&mut s, 1, 0x1401, ids[1..].as_ptr()) };
    c.end_list();
    assert_eq!(c.list_base, 80);
    ids.fill(3);
    c.submit(&mut s, ListBase(6));
    c.submit(&mut s, Call(11));
    assert_eq!(c.list_base, 80);
    c.delete_lists(8, 1);
    c.submit(&mut s, ListBase(6));
    c.submit(&mut s, Call(11));
    assert_eq!(c.list_base, 70);
    c.new_list(8, 0x1300);
    c.submit(&mut s, ListBase(99));
    c.end_list();
    c.submit(&mut s, ListBase(6));
    c.submit(&mut s, Call(11));
    assert_eq!(c.list_base, 99);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn offset_types_sign_extend_truncate_and_wrap() {
    let (mut c, mut s) = target();
    c.new_list(9, 0x1300);
    c.submit(&mut s, ListBase(99));
    c.end_list();
    for (kind, base, data) in [
        (0x1400, 10, [255, 0, 0, 0]),
        (0x1401, 0u32.wrapping_sub(246), [255, 0, 0, 0]),
        (0x1402, 11, (-2i32).to_le_bytes()),
        (0x1403, 10u32.wrapping_sub(65536), [255, 255, 0, 0]),
        (0x1404, 12, (-3i32).to_ne_bytes()),
        (0x1405, 10, u32::MAX.to_ne_bytes()),
        (0x1406, 10, (-1.875f32).to_ne_bytes()),
        (0x1407, 9u32.wrapping_sub(0x1234), [0x12, 0x34, 0, 0]),
        (0x1408, 9u32.wrapping_sub(0x123456), [0x12, 0x34, 0x56, 0]),
        (
            0x1409,
            9u32.wrapping_sub(0x12345678),
            [0x12, 0x34, 0x56, 0x78],
        ),
    ] {
        c.submit(&mut s, ListBase(base));
        let mut bytes = [0; 5];
        bytes[1..].copy_from_slice(&data);
        // SAFETY: a full unaligned element of the selected type fits.
        unsafe { c.call_lists(&mut s, 1, kind, bytes[1..].as_ptr()) };
        assert_eq!(c.list_base, 99, "{kind:x}");
        assert_eq!(c.take_error(), 0);
    }
}

#[test]
fn list_errors_and_failed_replacement_preserve_the_old_definition() {
    let (mut c, mut s) = target();
    let empty = core::ptr::null();
    // SAFETY: no valid element is requested in these error cases.
    unsafe {
        c.call_lists(&mut s, 0, 0x140a, empty);
        assert_eq!(c.take_error(), 0);
        c.call_lists(&mut s, -1, 0x140a, empty);
        assert_eq!(c.take_error(), crate::INVALID_VALUE);
        c.new_list(1, 0x1300);
        c.call_lists(&mut s, 1, 0x140a, empty);
    }
    c.submit(&mut s, ListBase(5));
    c.end_list();
    assert_eq!(c.take_error(), 0);
    c.new_list(1, 0x1300);
    c.submit(&mut s, Begin(4));
    c.recording.as_mut().unwrap().failed = true;
    c.submit(&mut s, End);
    c.end_list();
    assert!(c.recording.is_none());
    c.submit(&mut s, Call(1));
    assert_eq!(c.take_error(), crate::INVALID_ENUM);
    assert_eq!(c.list_base, 5);
    c.submit(&mut s, Call(0));
    assert_eq!(c.take_error(), crate::INVALID_VALUE);
    c.submit(&mut s, Begin(4));
    c.submit(&mut s, ListBase(6));
    c.submit(&mut s, End);
    assert_eq!(c.take_error(), crate::INVALID_OPERATION);
    assert_eq!(c.list_base, 5);
}

#[test]
fn relative_calls_keep_both_resident_ranges_for_fallback() {
    let (mut c, mut s) = setup();
    record(&mut c, &mut s, 6, -0.5, RED);
    record(&mut c, &mut s, 8, 0.5, GREEN);
    c.submit(&mut s, ListBase(5));
    for _ in 0..2 {
        c.submit(&mut s, Clear(0x4100));
        // SAFETY: three byte offsets. The missing middle list is ignored.
        assert!(unsafe { c.call_lists(&mut s, 3, 0x1401, [1u8, 2, 3].as_ptr()) });
        s.finish_list_batch(&mut c);
        assert_eq!(s.pixels()[8 * 16 + 4], 0xff0000);
        assert_eq!(s.pixels()[8 * 16 + 12], 0x00ff00);
    }
    assert_eq!(s.list_stats(), (2, 2, 12));
    assert_eq!(s.list_device_stats(), (0, 0, 2));
}

#[test]
fn relative_vertex_lists_inside_begin_execute_and_replay() {
    let (mut c, mut s) = target();
    for (id, x, y) in [(1, -1., -1.), (2, 1., -1.), (3, 1., 1.), (4, -1., 1.)] {
        c.new_list(id, 0x1300);
        c.submit(&mut s, Vertex([x, y, 0.]));
        c.end_list();
    }
    c.new_list(5, 0x1301);
    c.submit(&mut s, Begin(7));
    // SAFETY: four unsigned byte offsets, each selecting one vertex.
    unsafe { c.call_lists(&mut s, 4, 0x1401, [1u8, 2, 3, 4].as_ptr()) };
    c.submit(&mut s, End);
    c.end_list();
    assert!(s.pixels().iter().all(|&rgb| rgb == 0xffffff));
    c.submit(&mut s, Clear(0x4100));
    c.submit(&mut s, Color([1., 0., 0.]));
    c.submit(&mut s, Call(5));
    assert!(s.pixels().iter().all(|&rgb| rgb == 0xff0000));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn nested_offset_commands_obey_the_reported_limit() {
    let (mut c, mut s) = target();
    let limit = c.query(0xb31).unwrap().0[0] as u32;
    assert_eq!(limit, 64);
    for id in 1..=limit {
        c.new_list(id, 0x1300);
        if id == limit {
            c.submit(&mut s, ListBase(77));
        } else {
            // SAFETY: one native unsigned integer offset.
            unsafe { c.call_lists(&mut s, 1, 0x1405, (id + 1).to_ne_bytes().as_ptr()) };
        }
        c.end_list();
    }
    c.submit(&mut s, Call(1));
    assert_eq!(c.list_base, 77);
    assert_eq!(c.take_error(), 0);
    c.submit(&mut s, ListBase(0));
    c.new_list(limit, 0x1300);
    c.submit(&mut s, Call(1));
    c.end_list();
    c.submit(&mut s, Call(1));
    assert_eq!(c.take_error(), 0x503);
}

#[test]
fn conditional_replay_skips_cached_geometry_but_updates_current_state() {
    let (mut c, mut s) = setup();
    record(&mut c, &mut s, 1, 0., RED);
    c.submit(&mut s, Call(1));
    c.submit(&mut s, Clear(0x4100));
    c.submit(&mut s, Normal([0., 1., 0.]));
    let stats = s.list_stats();
    c.begin_query(0x8914, 1);
    c.end_query(0x8914);
    c.submit(&mut s, BeginConditionalRender(1, 0x8e13));
    assert!(!c.submit_grouped(&mut s, Call(1)));
    assert_eq!(s.list_stats(), stats);
    assert_eq!(c.normal, [1., 0., 0.]);
    assert_eq!(s.pixels()[8 * 16 + 8], 0);
    c.submit(&mut s, EndConditionalRender);
    c.submit(&mut s, Call(1));
    assert_eq!(s.pixels()[8 * 16 + 8], 0xff0000);
    assert_eq!(c.take_error(), 0);
}
