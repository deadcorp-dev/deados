use super::*;

const BRANCH_VERTEX: &[u8] = include_bytes!(env!("DEADOS_BRANCH_VERTEX"));
const BRANCH_PIXEL: &[u8] = include_bytes!(env!("DEADOS_BRANCH_PIXEL"));
const DIVERGE: &[u8] = include_bytes!(env!("DEADOS_DIVERGE"));

#[test]
fn branch_shaders_preserve_bytecode_and_link() {
    let v = VertexProgram::compile(words(BRANCH_VERTEX).into_iter()).unwrap();
    assert_eq!(v.words, words(BRANCH_VERTEX));
    for bytes in [BRANCH_PIXEL, DIVERGE] {
        let p = Program::compile(words(bytes).into_iter()).unwrap();
        assert_eq!(p.words, words(bytes));
        assert!(program::linked(Some(&v), Some(&p), false));
    }
}

const LOOP_VERTEX: &[u8] = include_bytes!(env!("DEADOS_LOOP_VERTEX"));

#[test]
fn indexed_vertex_loop_uses_device_start_and_signed_stride() {
    let v = VertexProgram::compile(words(LOOP_VERTEX).into_iter()).unwrap();
    let mut constants = VertexConstants::default();
    constants.float[255] = [0., 0., 0., 1.];
    for i in 0..4 {
        constants.float[120 + i][i] = 1.;
    }
    for (count, start, step, expected) in [
        (2, 0, 2, [1., 0., 1., 1.]),
        (2, 3, -2, [0., 1., 0., 2.]),
        (1, 1, 1, [0., 1., 0., 1.]),
        (0, 0, 1, [0., 0., 0., 1.]),
        (2, 0, -128, [1., 0., 0., 1.]),
        (2, 255, 1, [0., 0., 0., 1.]),
    ] {
        constants.integer[15] = [count, start, step, 0];
        assert!(v.bounded(&constants));
        let out = v.vertex(&constants, |_| [0.; 4]);
        assert_eq!(out[1], expected);
    }
}

#[test]
fn branch_registers_are_live_and_do_not_mix_stages() {
    use program::{Modulation::After, Tint::Constant};
    let v = VertexProgram::compile(words(BRANCH_VERTEX).into_iter()).unwrap();
    let p = Program::compile(words(BRANCH_PIXEL).into_iter()).unwrap();
    let mut vs = VertexConstants::default();
    let mut ps = PixelConstants::default();
    ps.float[3] = [0.25, 0.5, 0.75, 1.];
    ps.float[4] = [1., 0.5, 1., 1.];
    ps.float[223] = [0.5, 1., 0.5, 1.];
    for (flip, select, count, rgba) in [
        (false, false, 0, [0.25, 0.5, 0.75, 1.]),
        (false, true, 2, [0.25, 0.5, 0.25, 1.]),
        (true, true, 1, [0.5, 0.5, 0.5, 1.]),
        (true, false, 1, [0.125, 0.5, 0.375, 1.]),
    ] {
        vs.boolean[15] = i32::from(flip);
        ps.boolean[15] = i32::from(select);
        ps.integer[15] = [count, -42, 123, 0];
        let [_, color, uv, other] = v.vertex(&vs, |_| [0.25, 0.625, 0., 1.]);
        assert_eq!(color, [0.25, 0.625, 0., 1.]);
        assert_eq!(uv[..2], if flip { [0.75, 0.375] } else { [0.25, 0.625] });
        assert_eq!(other[..2], [0.625, 0.25]);
        assert!(p.bounded(&ps));
        assert_eq!(p.modulation(&ps), Some(After(Constant(rgba))));
        let [r, g, b, a] = rgba;
        assert_eq!(p.shade_linear(&ps, [0.; 4], [[1.; 4]; 2]), [b, g, r, a]);
    }
}

#[test]
fn varying_control_stays_per_pixel_including_equality() {
    let p = Program::compile(words(DIVERGE).into_iter()).unwrap();
    let mut c = PixelConstants::default();
    c.float[3] = [1., 0., 0., 1.];
    c.float[4] = [0., 1., 0., 1.];
    c.float[223] = [0.5, 0.5, 1., 1.];
    assert!(p.modulation(&c).is_none());
    assert!(p.pixel_expression(&c).is_none());
    for (x, y, bgra) in [
        (0., 0., [0., 0., 1., 1.]),
        (0., 0.5, [0., 1., 0., 1.]),
        (0.5, 0., [1., 0.5, 0.5, 1.]),
        (0., 1., [0., 1., 0., 1.]),
    ] {
        assert_eq!(p.shade_linear(&c, [0., y, x, 1.], [[0.; 4]; 2]), bgra);
    }
}

const IF_B0: [u32; 2] = [0x01000028, 0xe0e40800];
const REP_I0: [u32; 2] = [0x01000026, 0xf0e40000];
const LOOP_I0: [u32; 3] = [0x0200001b, 0xf0e40800, 0xf0e40000];
const MOV_OUT: [u32; 3] = [0x02000001, 0x800f0800, 0xa0e40000];
const MOV_R0: [u32; 3] = [0x02000001, 0x800f0000, 0xa0e40000];
const STORE_R0: [u32; 3] = [0x02000001, 0x800f0800, 0x80e40000];
const ENDIF: u32 = 43;
const ELSE: u32 = 42;
const ENDREP: u32 = 39;
const ENDLOOP: u32 = 29;
const BREAK: u32 = 44;

fn shader(parts: &[&[u32]]) -> Vec<u32> {
    let mut code = vec![0xffff0300];
    for part in parts {
        code.extend_from_slice(part);
    }
    code.push(0xffff);
    code
}

#[test]
fn every_comparison_selects_exactly_one_path() {
    for (a, b) in [(-2., 1.), (1., 1.), (4., 1.)] {
        let mut c = PixelConstants::default();
        c.float[0] = [a, b, 0., 0.];
        c.float[1] = [1.; 4];
        for (i, take) in [a > b, a == b, a >= b, a < b, a != b, a <= b]
            .into_iter()
            .enumerate()
        {
            let code = shader(&[
                &[
                    0x02000029 | (((i + 1) as u32) << 16),
                    0xa0000000,
                    0xa0550000,
                ],
                &[0x02000001, 0x800f0800, 0xa0e40001],
                &[ELSE],
                &[0x02000001, 0x800f0800, 0xa0e40002],
                &[ENDIF],
            ]);
            let p = Program::compile(code.into_iter()).unwrap();
            assert_eq!(
                p.shade_linear(&c, [0.; 4], [[0.; 4]; 2]),
                [if take { 1. } else { 0. }; 4]
            );
        }
    }
}

#[test]
fn local_definitions_nested_repeats_and_breaks() {
    // The local b0 and i0 shadow the zeroed device values. Each outer
    // iteration adds one and exits the inner loop. Stop at three.
    let code = shader(&[
        &[
            0x0200002f, 0xe00f0800, 1, 0x05000030, 0xf00f0000, 7, 0, 1, 0,
        ],
        &MOV_R0,
        &IF_B0,
        &REP_I0,
        &REP_I0,
        &[
            0x03000002, 0x800f0000, 0x80e40000, 0xa0e40001, BREAK, ENDREP,
        ],
        &[0x0203002d, 0x80000000, 0xa0000002, ENDREP, ENDIF],
        &STORE_R0,
    ]);
    let p = Program::compile(code.into_iter()).unwrap();
    let mut c = PixelConstants::default();
    c.float[1] = [1.; 4];
    c.float[2] = [3.; 4];
    assert!(p.bounded(&c));
    assert_eq!(p.shade_linear(&c, [0.; 4], [[0.; 4]; 2]), [3.; 4]);
    assert_eq!(c.integer[0], [0; 4]);
    assert_eq!(c.boolean[0], 0);
}

#[test]
fn branch_join_and_zero_trip_require_initialization_on_all_paths() {
    for code in [
        shader(&[&IF_B0, &MOV_OUT, &[ENDIF]]),
        shader(&[&IF_B0, &MOV_R0, &[ENDIF], &STORE_R0]),
        shader(&[&IF_B0, &MOV_R0, &[ELSE], &STORE_R0, &[ENDIF], &MOV_OUT]),
        shader(&[
            &IF_B0,
            &MOV_R0,
            &[ELSE, 0x02000001, 0x80070000, 0xa0e40000, ENDIF],
            &STORE_R0,
        ]),
        shader(&[&REP_I0, &MOV_R0, &[ENDREP], &STORE_R0]),
        shader(&[&LOOP_I0, &MOV_OUT, &[ENDLOOP]]),
    ] {
        invalid(&code);
    }
    let code = shader(&[&MOV_R0, &IF_B0, &MOV_R0, &[ENDIF], &STORE_R0]);
    assert!(Program::compile(code.into_iter()).is_ok());
}

#[test]
fn reject_crossed_blocks_wrong_registers_and_reserved_bits() {
    for block in [
        vec![ENDIF],
        vec![ELSE],
        vec![ENDREP],
        vec![ENDLOOP],
        vec![BREAK],
        vec![0x01000028, 0xe0e40810, ENDIF],
        vec![0x01000028, 0xe0e40800, ELSE, ELSE, ENDIF],
        vec![0x01000028, 0xe0e40800],
        vec![0x01000026, 0xf0e40000, ENDLOOP],
        vec![0x01000026, 0xf0e40010, ENDREP],
        vec![
            0x01000026, 0xf0e40000, 0x01000028, 0xe0e40800, ENDREP, ENDIF,
        ],
        vec![0x02000029, 0xa0000000, 0xa0550000, ENDIF],
        vec![0x02070029, 0xa0000000, 0xa0550000, ENDIF],
        vec![0x02010029, 0xa0e40000, 0xa0550000, ENDIF],
        vec![0x02020029, 0x80000000, 0xa0550000, ENDIF],
        vec![0x0202002d, 0xa0000000, 0xa0550000],
        vec![0x01010028, 0xe0e40800, ENDIF],
        vec![0x01000029, 0xa0000000, ENDIF],
        vec![0x0200002f, 0xe00f0800, 1, 0x0200002f, 0xe00f0800, 0],
        vec![0x0200002f, 0xe00f0810, 1],
        vec![0x05000030, 0xf00f0010, 3, 0, 1, 0],
    ] {
        invalid(&shader(&[&block, &MOV_OUT]));
    }
    let mut sm2 = shader(&[&IF_B0, &MOV_R0, &[ENDIF], &MOV_OUT]);
    sm2[0] = 0xffff0200;
    invalid(&sm2);
}

#[test]
fn nesting_slot_and_expansion_limits_are_independent() {
    for (open, close, limit) in [
        (&IF_B0[..], ENDIF, 24),
        (&[0x02040029, 0xa0000000, 0xa0550000][..], ENDIF, 24),
        (&REP_I0[..], ENDREP, 4),
    ] {
        for n in [limit, limit + 1] {
            let code = shader(&[&open.repeat(n), &[close].repeat(n), &MOV_OUT]);
            assert_eq!(Program::compile(code.into_iter()).is_ok(), n == limit);
        }
    }
    for n in [507, 508] {
        let code = shader(&[&IF_B0, &MOV_R0.repeat(n), &[ENDIF], &MOV_OUT]);
        assert_eq!(Program::compile(code.into_iter()).is_ok(), n == 507);
    }
    let code = shader(&[&REP_I0, &REP_I0, &[ENDREP, ENDREP], &MOV_OUT]);
    let p = Program::compile(code.into_iter()).unwrap();
    let mut c = PixelConstants::default();
    for count in [-1, 0, 1, 254, 255, 256, i32::MAX] {
        c.integer[0][0] = count;
        assert_eq!(p.bounded(&c), (0..=254).contains(&count));
    }
}

#[test]
fn nested_loop_restores_address_and_reads_local_float_definitions() {
    // Add c0 and c1 from the outer loop, after breaking out of a
    // second loop at a different index. c1 is local, c0 is global.
    let mut code = vec![
        0xfffe0300,
        0x05000051,
        0xa00f0001,
        1f32.to_bits(),
        0,
        0,
        0,
        0x0200001f,
        0x80000000,
        0xe00f0000,
        0x02000001,
        0x800f0000,
        0xa0e40002,
    ];
    code.extend(LOOP_I0);
    code.extend([
        0x0200001b, 0xf0e40800, 0xf0e40001, BREAK, ENDLOOP, 0x04000002, 0x800f0000, 0x80e40000,
        0xa0e42000, 0xf0e40800, ENDLOOP, 0x02000001, 0xe00f0000, 0x80e40000, 0xffff,
    ]);
    let v = VertexProgram::compile(code.iter().copied()).unwrap();
    let mut c = VertexConstants::default();
    c.float[0] = [0., 0., 0., 1.];
    c.float[1] = [0.; 4];
    c.integer[0] = [2, 0, 1, 0];
    c.integer[1] = [1, 5, 0, 0];
    assert!(v.bounded(&c));
    assert_eq!(v.vertex(&c, |_| unreachable!())[0], [1., 0., 0., 1.]);
    for invalid in [[1, 256, 1, 0], [1, 0, -129, 0], [1, 0, 128, 0]] {
        c.integer[1] = invalid;
        assert!(!v.bounded(&c));
    }
    for (i, value) in [(0, 0x80e42000), (1, 0xf0e40801)] {
        let mut bad = code.clone();
        let base = code.iter().position(|&w| w == 0xa0e42000).unwrap();
        bad[base + i] = value;
        assert!(VertexProgram::compile(bad.into_iter()).is_err());
    }
}
