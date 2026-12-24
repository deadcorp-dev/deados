use super::target;
use crate::Command::*;

#[test]
fn spotlight_uses_half_angles_and_clamps_the_inner_region() {
    use crate::SpotCone;
    use core::f32::consts::PI;
    let cone = |exponent| SpotCone::new(2.0943951, 2.8066965, exponent).unwrap();
    let rho = 1. / 3.;
    for (power, expected) in [(0., 1.), (1., 0.5), (2., 0.25), (0.5, 0.5f32.sqrt())] {
        assert!((cone(power).factor(rho) - expected).abs() < 0.00001);
        assert_eq!(cone(power).factor(0.1), 0.);
        assert_eq!(cone(power).factor(0.6), 1.);
    }
    let hard = SpotCone::new(2.7, 2.7, 1.).unwrap();
    assert_eq!(hard.factor(rho), 1.);
    assert_eq!(hard.factor(0.), 0.);
    assert_eq!(SpotCone::new(0., PI, 1.).unwrap().factor(0.), 0.);
    assert_eq!(SpotCone::new(2.6, 2.9, 1.).unwrap().factor(rho), 1.);
    for (inner, outer, power) in [
        (-0.1, 1., 1.),
        (2., 1., 1.),
        (1., 4., 1.),
        (1., f32::NAN, 1.),
        (1., 2., f32::INFINITY),
    ] {
        assert!(SpotCone::new(inner, outer, power).is_none());
    }
}

#[test]
fn lit_alpha_comes_from_diffuse_even_when_current_alpha_is_zero() {
    let (mut c, mut s) = target();
    for cmd in [
        Enable(0xb50, true),
        Enable(0x4000, true),
        Enable(0xbc0, true),
        Fixed(crate::Fixed::Alpha(0x204, 0.5)),
        Rgba([0.; 4]),
        Material(0x404, 0x1602, [1., 0., 0., 1.]),
        Rect([-1., -1., 1., 1.]),
        Rgba([1.; 4]),
        Material(0x404, 0x1602, [0., 1., 0., 0.]),
        Rect([-1., -1., 1., 1.]),
    ] {
        c.submit(&mut s, cmd);
    }
    assert_eq!(c.take_error(), 0);
    assert_eq!(s.rgba(8, 8), [255, 0, 0, 255]);
}

#[test]
fn clipped_back_face_interpolates_its_own_colors_and_retains_flat_source() {
    let (mut c, mut s) = target();
    for cmd in [
        Enable(0xb50, true),
        Enable(0x4000, true),
        LightModel(0xb52, [1.; 4]),
        LightModel(0xb53, [0.; 4]),
        Material(0x404, 0x1600, [0., 0., 1., 1.]),
        Normal([0., 0., -1.]),
    ] {
        c.submit(&mut s, cmd);
    }
    let draw = |c: &mut crate::Context, s: &mut crate::Surface| {
        for cmd in [
            Begin(4),
            Material(0x405, 0x1201, [1., 0., 0., 1.]),
            Vertex([-1., -1., 0.]),
            Vertex([-1., 1., 0.]),
            Material(0x405, 0x1201, [0., 1., 0., 1.]),
            Vertex([2., 0., 0.]),
            End,
        ] {
            c.submit(s, cmd);
        }
    };
    draw(&mut c, &mut s);
    // The clipped apex lay at x=24. Its weight is 8.5/24 here.
    assert_eq!(s.rgba(8, 8), [165, 90, 0, 255]);
    c.submit(&mut s, Shade(0x1d00));
    draw(&mut c, &mut s);
    assert_eq!(s.rgba(8, 8), [0, 255, 0, 255]);
    c.submit(&mut s, LightModel(0xb52, [0.; 4]));
    draw(&mut c, &mut s);
    assert_eq!(s.rgba(8, 8), [0, 0, 255, 255]);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn light_mask_and_material_state_are_local_and_invalid_writes_are_atomic() {
    use crate::LegacyParameter::{Light as L, Material as M};
    let (mut c, mut s) = target();
    let (mut other, _) = target();
    for cmd in [
        Enable(0xb50, true),
        LightModel(0xb53, [0.; 4]),
        Material(0x408, 0x1602, [1.; 4]),
        Material(0x405, 0x1601, [12.; 4]),
    ] {
        c.submit(&mut s, cmd);
    }
    for id in 0x4000..=0x4007 {
        c.submit(&mut s, Enable(id, true));
        c.submit(&mut s, Light(id, 0x1201, [0.125, 0., 0., 1.]));
    }
    c.submit(&mut s, Rect([-1., -1., 1., 1.]));
    assert_eq!(s.rgba(8, 8), [255, 0, 0, 255]);
    c.submit(&mut s, Enable(0x4003, false));
    c.submit(&mut s, Rect([-1., -1., 1., 1.]));
    assert_eq!(s.rgba(8, 8), [223, 0, 0, 255]);
    assert!(!other.is_enabled(0x4007));
    assert_eq!(
        other.lighting_values(L(0x4007), 0x1201).unwrap(),
        [0., 0., 0., 1.]
    );
    c.submit(&mut s, Material(0x408, 0x1601, [129.; 4]));
    assert_eq!(c.take_error(), crate::INVALID_VALUE);
    assert_eq!(c.lighting_values(M(0x404), 0x1601).unwrap(), [0.]);
    assert_eq!(c.lighting_values(M(0x405), 0x1601).unwrap(), [12.]);
    assert!(c.lighting_values(L(0x4008), 0x1203).is_none());
    assert_eq!(c.take_error(), crate::INVALID_ENUM);
    assert_eq!(other.take_error(), 0);
}

#[test]
fn retained_vertex_program_rejects_lighting_it_cannot_express() {
    let (mut c, mut s) = target();
    for cmd in [
        Enable(0x4001, true),
        Enable(0x4007, true),
        Light(0x4007, 0x1201, [1.; 4]),
        Light(0x4007, 0x1202, [1.; 4]),
    ] {
        c.submit(&mut s, cmd);
    }
    for (on, off) in [
        (
            Light(0x4007, 0x1203, [0., 0., 1., 1.]),
            Light(0x4007, 0x1203, [0., 0., 1., 0.]),
        ),
        (
            Light(0x4007, 0x1206, [90.; 4]),
            Light(0x4007, 0x1206, [180.; 4]),
        ),
        (
            Material(0x404, 0x1202, [1.; 4]),
            Material(0x404, 0x1202, [0.; 4]),
        ),
        (
            Material(0x404, 0x1201, [0.5; 4]),
            Material(0x404, 0x1201, [1.; 4]),
        ),
    ] {
        assert!(c.lighting.list_rows(None).is_some());
        c.submit(&mut s, on);
        assert!(c.lighting.list_rows(None).is_none());
        c.submit(&mut s, off);
    }
    assert!(c.lighting.list_rows(None).is_some());
    assert_eq!(c.take_error(), 0);
}
