//! Compile and mutate the same SDK programs that run inside the guest.
extern crate alloc;
#[path = "../../win32/src/d3d9/frequency.rs"]
mod frequency;
#[path = "../../win32/src/d3d9/shader/program.rs"]
mod program;

use program::{Error, PixelConstants, Semantic, VertexConstants};
type Program = program::Program<false>;
type VertexProgram = program::Program<true>;
const POSITION: &[u8] = include_bytes!(env!("DEADOS_POSITION"));
const TINTED: &[u8] = include_bytes!(env!("DEADOS_TINTED"));
const PROJECTED: &[u8] = include_bytes!(env!("DEADOS_PROJECTED"));

fn words(data: &[u8]) -> Vec<u32> {
    data.chunks_exact(4)
        .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
        .collect()
}

fn invalid(data: &[u32]) {
    assert!(matches!(
        Program::compile(data.iter().copied()),
        Err(Error::Invalid)
    ));
}

const DUAL: &[u8] = include_bytes!(env!("DEADOS_DUAL"));
const PAIRED: &[u8] = include_bytes!(env!("DEADOS_PAIRED"));

#[test]
fn unmodified_rgba_pairs_keep_coordinates_and_nonadjacent_samplers() {
    use deados_softgl::PixelOp;
    for (bytes, add) in [
        (include_bytes!(env!("DEADOS_LIGHTMAP")).as_slice(), false),
        (include_bytes!(env!("DEADOS_ADDMAP")).as_slice(), true),
    ] {
        let ps = Program::compile(words(bytes).into_iter()).unwrap();
        let expr = ps.pixel_expression(&PixelConstants::default()).unwrap();
        let (a, b, op) = expr.sample_pair().unwrap();
        assert_eq!(matches!(op, PixelOp::Add), add);
        let mut sources = [a, b].map(|i| {
            let read = ps.reads[i].unwrap();
            (read.slot, read.coord)
        });
        sources.sort();
        assert_eq!(sources, [(0, 0), (15, 1)]);
    }
}

const LAYER_FIRST: &[u8] = include_bytes!(env!("DEADOS_LAYER_FIRST"));
const LAYER_TINT: &[u8] = include_bytes!(env!("DEADOS_LAYER_TINT"));
const LAYER_DEFINED: &[u8] = include_bytes!(env!("DEADOS_LAYER_DEFINED"));
const LAYER_DIFFUSE: &[u8] = include_bytes!(env!("DEADOS_LAYER_DIFFUSE"));
const ONE_TINT: &[u8] = include_bytes!(env!("DEADOS_ONE_TINT"));
const ONE_DIFFUSE: &[u8] = include_bytes!(env!("DEADOS_ONE_DIFFUSE"));

#[test]
fn texture_modulation_keeps_factor_source_and_multiply_order() {
    use program::{Modulation::*, Tint::*};
    let compile = |bytes| Program::compile(words(bytes).into_iter()).unwrap();
    let mut constants = PixelConstants::default();
    let k = [0.288, 0.061, 0.935, 0.5];
    let device = [0.712, 0.939, 0.065, 0.5];
    constants.float[0] = device;
    constants.float[3] = k;
    let ps = compile(LAYER_TINT);
    assert_eq!(ps.modulation(&constants), Some(After(Constant(k))));
    constants.float[3] = device;
    assert_eq!(ps.modulation(&constants), Some(After(Constant(device))));
    assert_eq!(
        compile(LAYER_FIRST).modulation(&constants),
        Some(Before(0, Constant(device)))
    );
    assert_eq!(
        compile(LAYER_DEFINED).modulation(&constants),
        Some(After(Constant(k)))
    );
    assert_eq!(
        compile(LAYER_DIFFUSE).modulation(&constants),
        Some(Before(0, Diffuse(0xe4)))
    );
    assert_eq!(
        compile(ONE_DIFFUSE).modulation(&constants),
        Some(Single(Diffuse(0xe4)))
    );
    let single = compile(ONE_TINT);
    assert_eq!(
        single.reads,
        [Some(program::Read { slot: 15, coord: 1 }), None]
    );
    assert_eq!(
        single.modulation(&constants),
        Some(Single(Constant(device)))
    );
    assert_eq!(Diffuse(0xc6).rgba(k), [k[2], k[1], k[0], k[3]]);
    assert_eq!(Constant(device).rgba(k), device);
    for value in [-0.01, 1.01, f32::NAN, f32::INFINITY, f32::from_bits(1)] {
        constants.float[3][2] = value;
        assert!(ps.modulation(&constants).is_none());
        assert!(single.modulation(&constants).is_none());
    }
}

#[test]
fn single_sample_modulation_matches_interpreter_channel_order() {
    use program::{Modulation::Single, Tint::*};
    let constants = PixelConstants::default();
    let diffuse = [0.125, 0.25, 0.5, 0.875];
    let sample = [0.625, 0.75, 0.375, 0.25];
    let bgra = |[r, g, b, a]: [f32; 4]| [b, g, r, a];
    let check = |code: &[u32], tint: program::Tint| {
        let ps = Program::compile(code.iter().copied()).unwrap();
        assert_eq!(ps.modulation(&constants), Some(Single(tint)));
        let rgba = tint.rgba(diffuse);
        let product = core::array::from_fn(|i| rgba[i] * sample[i]);
        assert_eq!(
            ps.shade_linear(&constants, bgra(diffuse), [bgra(sample), [0.; 4]]),
            bgra(product)
        );
    };
    let mut code = words(ONE_DIFFUSE);
    let at = code
        .windows(4)
        .rposition(|w| w == [0x03000005, 0x800f0000, 0x80e40000, 0x90e40000])
        .unwrap();
    // Select BGRA, then replicate diffuse alpha to all four lanes.
    for mask in [0xc6u8, 0xff] {
        code[at + 3] = 0x90000000 | u32::from(mask) << 16;
        check(&code, Diffuse(mask));
    }
    // Removing the MUL leaves TEXLD followed by MOV oC0, r0.
    code.drain(at..at + 4);
    check(&code, Constant([1.; 4]));
}

#[test]
fn frame_modulation_tracks_overwrites_and_rejects_non_products() {
    use program::{Modulation::*, Tint::*};
    let constants = PixelConstants {
        float: [[0.5; 4]; Program::LIMIT],
        ..Default::default()
    };
    let plan = |code: Vec<u32>| {
        Program::compile(code.into_iter())
            .unwrap()
            .modulation(&constants)
    };
    let code = words(LAYER_FIRST);
    let at = code
        .windows(4)
        .rposition(|w| w == [0x03000005, 0x800f0000, 0x80e40000, 0xa0e40003])
        .unwrap();
    // MUL r0, r1, c3 loses r0. Writing r1 instead keeps both reads
    // and requires swapping the sampler and coordinates together.
    let mut swapped = code.clone();
    swapped[at + 2] = 0x80e40001;
    assert_eq!(plan(swapped.clone()), None);
    swapped[at + 1] = 0x800f0001;
    assert_eq!(plan(swapped), Some(Before(1, Constant([0.5; 4]))));
    for (offset, value) in [
        (1, 0x80070000), // leave alpha from the first TEXLD
        (1, 0x801f0000), // saturate the intermediate
        (2, 0x80c60000), // swizzle the sample
        (2, 0x81e40000), // negate the sample
        (3, 0x80e40000), // square the first sample
    ] {
        let mut changed = code.clone();
        changed[at + offset] = value;
        assert_eq!(plan(changed), None);
    }
    assert_eq!(plan(words(DUAL)), None);
    assert_eq!(plan(words(TINTED)), None);
}

#[test]
fn two_texture_shader_pair() {
    let ps = Program::compile(words(DUAL).into_iter()).unwrap();
    let vs = VertexProgram::compile(words(PAIRED).into_iter()).unwrap();
    assert_eq!(ps.words, words(DUAL));
    assert_eq!(vs.words, words(PAIRED));
    assert_eq!(
        ps.reads,
        [
            Some(program::Read { slot: 0, coord: 0 }),
            Some(program::Read { slot: 15, coord: 1 })
        ]
    );
    let [_, _, a, b] = vs.vertex(&VertexConstants::default(), |input| match input {
        Semantic::Position => [0., 0., 0., 1.],
        Semantic::Texcoord(0) => [0.25, 0.75, 0., 1.],
        _ => panic!(),
    });
    assert_eq!(a[..2], [0.25, 0.75]);
    assert_eq!(b[..2], [0.75, 0.25]);
    let mut constants = PixelConstants::default();
    constants.float[3] = [2., 0.5, 0.25, -1.];
    assert!(
        ps.pixel_expression(&constants)
            .unwrap()
            .sample_pair()
            .is_none()
    );
    assert_eq!(
        ps.shade_linear(
            &constants,
            [0.; 4],
            [[1., 0.5, 0.75, 0.5], [0.25, 0., 0.25, 0.25]]
        ),
        [0.5, 0.25, 1.75, -0.25]
    );
}

#[test]
fn validate_each_declaration_and_read() {
    let code = words(DUAL);
    let sample = code.iter().rposition(|&w| w == 0x03000042).unwrap();
    let find = |token| code.iter().rposition(|&w| w == token).unwrap();
    for (i, bad) in [
        (find(0xb0030001), 0xb0030000),
        (find(0xa00f080f), 0xa00f0800),
        (find(0xa00f080f), 0xa00f0810),
        (find(0xb0030001), 0xb0010001),
        (sample + 1, 0x80070001),
        (sample + 2, 0xb0e40002),
        (sample + 2, 0xb0e10001),
        (sample + 3, 0xa0e40801),
        (sample + 3, 0xa0e40810),
    ] {
        let mut bad_code = code.clone();
        bad_code[i] = bad;
        invalid(&bad_code);
    }
    let mut extra = code.clone();
    extra.splice(sample..sample, code[sample..sample + 4].iter().copied());
    invalid(&extra);
    let mut shared = code;
    shared[sample + 3] = 0xa0e40800;
    let ps = Program::compile(shared.into_iter()).unwrap();
    assert_eq!(ps.reads[1], Some(program::Read { slot: 0, coord: 1 }));
}

#[test]
fn compiler_programs() {
    let mut constants = PixelConstants::default();
    constants.float[0] = [1.0; 4]; // the local definition overrides the device
    constants.float[3] = [2.0, 0.5, 1.0, 1.0];
    let tint = Program::compile(words(TINTED).into_iter()).unwrap();
    assert!(tint.reads[0].is_some());
    assert!(tint.pixel_expression(&constants).is_none());
    let shade = |p: &Program, diffuse: [i32; 4], sample: [i32; 4]| {
        let norm = |v: [i32; 4]| v.map(|c| c as f32 / 255.);
        p.shade_linear(&constants, norm(diffuse), [norm(sample), [0.; 4]])
            .map(|x| (x.clamp(0., 1.) * 255. + 0.5) as i32)
    };
    assert_eq!(tint.words, words(TINTED));
    assert_eq!(
        shade(&tint, [255; 4], [192, 252, 53, 255]),
        [53, 126, 255, 255]
    );
    let project = Program::compile(words(PROJECTED).into_iter()).unwrap();
    assert_eq!(project.reads, [None; 2]);
    assert_eq!(
        shade(&project, [192, 128, 64, 255], [0; 4]),
        [255, 191, 128, 255]
    );
}

#[test]
fn truncation_and_limits() {
    for data in [TINTED, PROJECTED, DUAL] {
        let w = words(data);
        for i in 0..w.len() {
            invalid(&w[..i]);
        }
    }
    let mut comments = vec![0xffff0200];
    for _ in 0..2 {
        comments.push(0x7ffffffe);
        comments.extend([0; 32767]);
    }
    invalid(&comments);
}

#[test]
fn register_bounds_and_initialization() {
    // mov r11,c31 then mov oC0,r11
    let valid = [
        0xffff0200, 0x02000001, 0x800f000b, 0xa0e4001f, 0x02000001, 0x800f0800, 0x80e4000b, 0xffff,
    ];
    assert!(Program::compile(valid.into_iter()).is_ok());
    for (i, bad) in [
        (0, 0xffff0301),
        (1, 0x03000001),
        (1, 0x020000fe),
        (2, 0x800f000c),
        (2, 0x8007000b),
        (3, 0xa0e40020),
        (3, 0xa0e42001),
        (3, 0x90e40000),
        (3, 0x80e4000b),
        (3, 0xafe40000),
        (5, 0x800f0801),
        (6, 0x80e4000c),
        (7, 0x0100ffff),
    ] {
        let mut w = valid;
        w[i] = bad;
        invalid(&w);
    }
}

#[test]
fn rejects_undeclared_samplers_and_dependent_reads() {
    let valid = words(TINTED);
    let sample = valid.iter().rposition(|&w| w == 0x03000042).unwrap();
    for (i, bad) in [(2, 0x80e40000), (3, 0xa0e40801), (0, 0x03010042)] {
        let mut w = valid.clone();
        w[sample + i] = bad;
        invalid(&w);
    }
}

#[test]
fn vertex_outputs_and_independent_constants() {
    let w = words(POSITION);
    let p = VertexProgram::compile(w.iter().copied()).unwrap();
    assert_eq!(p.words, w);
    assert_eq!(p.outputs, [15, 15, 3, 0]);
    assert!(p.inputs.contains(&Some(Semantic::Position)));
    assert!(p.inputs.contains(&Some(Semantic::Color(0))));
    assert!(p.inputs.contains(&Some(Semantic::Texcoord(0))));
    let mut constants = VertexConstants::default();
    constants.float[0] = [99.0; 4];
    constants.float[4] = [0.5, 0.0, 0.0, 0.25];
    constants.float[5] = [0.0, 2.0, 0.0, 0.0];
    constants.float[6] = [0.0, 0.0, 1.0, 0.0];
    constants.float[7] = [0.0, 0.0, 0.0, 1.0];
    constants.float[12] = [-1.0, 1.0, 1.0, 0.25];
    let [p, c, t, _] = p.vertex(&constants, |input| match input {
        Semantic::Position => [1.0, -0.25, 0.5, 7.0],
        Semantic::Color(0) => [0.25, 0.5, 0.75, 1.0],
        Semantic::Texcoord(0) => [0.125, 0.25, 0.0, 1.0],
        _ => panic!(),
    });
    assert_eq!(p, [0.75, -0.5, 0.5, 1.0]);
    assert_eq!(c, [0.75, 0.5, 0.25, 1.0]);
    assert_eq!(t[..2], [0.875, 0.5]);
}

#[test]
fn vertex_validation() {
    let w = words(POSITION);
    for n in 0..w.len() {
        assert!(VertexProgram::compile(w[..n].iter().copied()).is_err());
    }
    invalid(&w);
    assert!(VertexProgram::compile(words(TINTED).into_iter()).is_err());
    // dcl_position v15, mov oPos,v15
    let valid = [
        0xfffe0200, 0x0200001f, 0x80000000, 0x900f000f, 0x02000001, 0xc00f0000, 0x90e4000f, 0xffff,
    ];
    assert!(VertexProgram::compile(valid.into_iter()).is_ok());
    for (i, bad) in [
        (2, 0x80100000),
        (3, 0x900f0010),
        (5, 0xc0070000),
        (5, 0x800f0800),
        (6, 0x90e40010),
        (6, 0x90e4000e),
        (6, 0xa0e40100),
    ] {
        let mut broken = valid;
        broken[i] = bad;
        assert!(VertexProgram::compile(broken.into_iter()).is_err());
    }
    let mut duplicate = valid.to_vec();
    duplicate.splice(4..4, [0x0200001f, 0x80000000, 0x900f0000]);
    assert!(VertexProgram::compile(duplicate.into_iter()).is_err());
}

#[test]
fn instanced_vertex_shader() {
    let code = words(include_bytes!(env!("DEADOS_INSTANCED")));
    let prog = VertexProgram::compile(code.into_iter()).unwrap();
    let [p, c, uv, _] = prog.vertex(&VertexConstants::default(), |input| match input {
        Semantic::Position => [0.375, -0.5, 0.5, 1.],
        Semantic::Color(0) => [1., 0., 0., 1.],
        Semantic::Texcoord(1) => [0.25, 0.75, 0., 1.],
        _ => panic!(),
    });
    assert_eq!(p, [0.625, 0.25, 0.5, 1.]);
    assert_eq!(c, [1., 0., 0., 1.]);
    assert_eq!(uv[..2], [0.25, 0.25]);
}

#[test]
fn arithmetic_programs_keep_masks_and_scalar_sources() {
    let run = |data: &[u8], scale, bias, diffuse| {
        let w = words(data);
        for n in 0..w.len() {
            invalid(&w[..n]);
        }
        let p = Program::compile(w.into_iter()).unwrap();
        let mut constants = PixelConstants::default();
        constants.float[3] = scale;
        constants.float[4] = bias;
        p.shade_linear(&constants, diffuse, [[0.; 4]; 2])
    };
    let channels = include_bytes!(env!("DEADOS_CHANNELS"));
    let metrics = include_bytes!(env!("DEADOS_METRICS"));
    let mix = include_bytes!(env!("DEADOS_MIX_NORMAL"));
    // The pixel entry point uses BGRA while shader constants use RGBA.
    assert_eq!(
        run(channels, [1.25, -0.75, 2.125, -0.5], [0.; 4], [1.; 4]),
        [0.125, 0.75, 0.25, 0.5]
    );
    assert_eq!(
        run(
            metrics,
            [0.25, 0.125, 0.25, 4.],
            [0., 0., -16., 0.],
            [1.; 4]
        ),
        [0.25, 0.25, 0.625, 1.]
    );
    let v = run(mix, [3., 4., 0., 0.], [1., 0., 1., 1.], [0.6, 0.4, 0.2, 1.]);
    for (x, y) in v.into_iter().zip([0.6, 0.48, 0.68, 1.]) {
        assert!((x - y).abs() < 0.000001);
    }
}

#[test]
fn direction_shader_compares_and_swizzles_uv_pairs() {
    let w = words(include_bytes!(env!("DEADOS_DIRECTIONS")));
    for n in 0..w.len() {
        assert!(VertexProgram::compile(w[..n].iter().copied()).is_err());
    }
    let p = VertexProgram::compile(w.into_iter()).unwrap();
    let mut constants = VertexConstants::default();
    constants.float[4] = [0., 1., 0., 0.];
    constants.float[5][3] = 2.;
    constants.float[12] = [0., 3., 4., -2.];
    for [x, y] in [
        [0., 0.],
        [1., 0.],
        [0., 1.],
        [1., 1.],
        [0.8, 0.8],
        [0.25, 0.875],
    ] {
        let [pos, _, uv, other] = p.vertex(&constants, |input| match input {
            Semantic::Position => [1.; 4],
            Semantic::Texcoord(0) => [x, y, 0., 1.],
            _ => panic!(),
        });
        assert_eq!(pos, [1.; 4]);
        assert_eq!(uv[..2], [(x >= 0.8) as u8 as f32, (y >= 0.8) as u8 as f32]);
        assert_eq!(other[..2], [y, x]);
    }
}

#[test]
fn texture_factor_is_recomputed_from_the_current_constants() {
    use program::{Modulation::After, Tint::Constant};
    let p = Program::compile(words(include_bytes!(env!("DEADOS_FRACTION"))).into_iter()).unwrap();
    let mut constants = PixelConstants::default();
    for (c, rgba) in [
        ([-1.25, 2.5, -3.75, 0.5], [0.25, 0.5, 0.75, 0.5]),
        ([2.75, -3.25, 1.5, 0.5], [0.75, 0.25, 0.5, 0.5]),
    ] {
        constants.float[3] = c;
        assert_eq!(p.modulation(&constants), Some(After(Constant(rgba))));
        let bgra = |[r, g, b, a]: [f32; 4]| [b, g, r, a];
        let samples = [[0.125, 1., 0.25, 0.5], [0.25, 0., 1., 1.]];
        let expected = core::array::from_fn(|i| samples[0][i] * samples[1][i] * bgra(rgba)[i]);
        assert_eq!(p.shade_linear(&constants, [0.; 4], samples), expected);
    }
}

#[test]
fn scalar_swizzles_and_fraction_edges() {
    // mov r1.z,c0.z then rcp r0,r1.zzzz
    let mut code = [
        0xffff0200, 0x02000001, 0x80040001, 0xa0e40000, 0x02000006, 0x800f0000, 0x80aa0001,
        0x02000001, 0x800f0800, 0x80e40000, 0xffff,
    ];
    let run = |code: [u32; 11], first| {
        let p = Program::compile(code.into_iter()).unwrap();
        let mut constants = PixelConstants::default();
        constants.float[0] = first;
        p.shade_linear(&constants, [0.; 4], [[0.; 4]; 2])
    };
    assert_eq!(run(code, [-4.; 4]), [-0.25; 4]);
    for op in [6, 7] {
        code[4] = 0x02000000 | op;
        assert_eq!(run(code, [0.; 4]), [f32::INFINITY; 4]);
        for source in [0x80000001, 0x80e40001, 0xa0e40000] {
            let mut bad = code;
            bad[6] = source;
            invalid(&bad);
        }
    }
    assert_eq!(run(code, [-4.; 4]), [0.5; 4]);
    code[4] = 0x02000013; // frc r0,c0
    code[6] = 0xa0e40000;
    assert_eq!(
        run(code, [-1.25, 4.5, -8_388_608., f32::MAX]),
        [0., 0.5, 0.75, 0.]
    );
}

#[test]
fn vector_dependencies_and_aliases() {
    // nrm r1.xyz,r0 needs all of xyz even if only x is written.
    let code = [
        0xffff0200, 0x02000001, 0x80070000, 0xa0e40000, 0x02000024, 0x80070001, 0x80e40000,
        0x02000001, 0x800f0800, 0x80000001, 0xffff,
    ];
    let p = Program::compile(code.into_iter()).unwrap();
    let mut constants = PixelConstants::default();
    constants.float[0] = [3., 4., 0., 1.];
    assert_eq!(p.shade_linear(&constants, [0.; 4], [[0.; 4]; 2]), [0.6; 4]);
    let mut partial = code;
    partial[2] = 0x80030000; // z is missing from the length
    partial[5] = 0x80010001;
    invalid(&partial);
    let mut full = code;
    full[5] = 0x800f0001; // w must be initialized if normalized
    invalid(&full);
    let mut alias = code;
    alias[5] = 0x80070000;
    alias[9] = 0x80000000;
    invalid(&alias);

    // crs r1.x,r0,c1 reads only yz. Neither source can alias r1.
    let cross = [
        0xffff0200, 0x02000001, 0x80060000, 0xa0e40000, 0x03000021, 0x80010001, 0x80e40000,
        0xa0e40001, 0x02000001, 0x800f0800, 0x80000001, 0xffff,
    ];
    constants.float[1] = [0., 0., 1., 0.];
    let p = Program::compile(cross.into_iter()).unwrap();
    assert_eq!(p.shade_linear(&constants, [0.; 4], [[0.; 4]; 2]), [4.; 4]);
    for (i, bad) in [
        (2, 0x80040000),
        (5, 0x80090001),
        (5, 0x80070001),
        (7, 0xa0000001),
    ] {
        let mut changed = cross;
        changed[i] = bad;
        invalid(&changed);
    }
    let mut alias = cross;
    alias[5] = 0x80010000;
    alias[10] = 0x80000000;
    invalid(&alias);
    alias.swap(6, 7);
    invalid(&alias);
}

#[test]
fn distance_vector_and_stage_restrictions() {
    // dst oPos,r0,r1 needs only r0.yz and r1.yw.
    let mut vs = [
        0xfffe0200, 0x02000001, 0x80060000, 0xa0e40000, 0x02000001, 0x800a0001, 0xa0e40001,
        0x03000011, 0xc00f0000, 0x80e40000, 0x80e40001, 0xffff,
    ];
    let mut constants = VertexConstants::default();
    constants.float[0] = [0., 16., 16., 0.];
    constants.float[1] = [0., 0.25, 0., 0.25];
    let p = VertexProgram::compile(vs.into_iter()).unwrap();
    assert_eq!(
        p.vertex(&constants, |_| unreachable!())[0],
        [1., 4., 16., 0.25]
    );
    vs[5] = 0x80020001;
    assert!(VertexProgram::compile(vs.into_iter()).is_err());
    for op in [12, 13, 17] {
        invalid(&[
            0xffff0200,
            0x03000000 | op,
            0x800f0000,
            0xa0e40000,
            0xa0e40000,
            0x02000001,
            0x800f0800,
            0x80e40000,
            0xffff,
        ]);
    }
    for op in [88, 90] {
        let mut shader = [
            0xffff0200,
            0x04000000 | op,
            0x800f0000,
            0xa0e40000,
            0xa0e40000,
            0xa0550000,
            0x02000001,
            0x800f0800,
            0x80e40000,
            0xffff,
        ];
        assert!(Program::compile(shader.into_iter()).is_ok());
        if op == 90 {
            let mut bad = shader;
            bad[5] = 0xa0e40000;
            invalid(&bad);
        }
        shader[0] = 0xfffe0200;
        shader[7] = 0xc00f0000;
        assert!(VertexProgram::compile(shader.into_iter()).is_err());
    }
}

#[test]
fn arithmetic_slot_limits() {
    for vertex in [false, true] {
        let mut code = vec![if vertex { 0xfffe0200 } else { 0xffff0200 }];
        for _ in 0..if vertex { 85 } else { 21 } {
            code.extend([0x02000024, 0x800f0000, 0xa0e40000]);
        }
        code.extend([
            0x02000001,
            if vertex { 0xc00f0000 } else { 0x800f0800 },
            0x80e40000,
            0xffff,
        ]);
        let valid = |code: &[u32]| {
            if vertex {
                VertexProgram::compile(code.iter().copied()).is_ok()
            } else {
                Program::compile(code.iter().copied()).is_ok()
            }
        };
        assert!(valid(&code));
        // The extra MOV overflows the limit. Replacing the first
        // three-slot NRM with a two-slot LRP makes it fit again.
        code.splice(1..1, [0x02000001, 0x800f0001, 0xa0e40001]);
        assert!(!valid(&code));
        code.splice(
            4..7,
            [0x04000012, 0x800f0000, 0x80e40001, 0xa0e40000, 0x80e40001],
        );
        assert!(valid(&code));
        code.splice(1..1, [0x02000001, 0x800f0002, 0xa0e40002]);
        assert!(!valid(&code));
    }
}

#[test]
fn sample_dependent_tint_stays_on_interpreter() {
    let mut code = words(include_bytes!(env!("DEADOS_FRACTION")));
    let abs = code
        .windows(3)
        .rposition(|w| w == [0x02000023, 0x800f0001, 0xa0e40003])
        .unwrap();
    // Replace c3 with the current texture product.
    code[abs + 2] = 0x80e40000;
    let p = Program::compile(code.into_iter()).unwrap();
    let constants = PixelConstants::default();
    assert_eq!(p.modulation(&constants), None);
    assert_eq!(
        p.shade_linear(&constants, [0.; 4], [[0.5; 4], [0.5; 4]]),
        [0.0625; 4]
    );
}

const MAPPED_VERTEX: &[u8] = include_bytes!(env!("DEADOS_MAPPED_VERTEX"));
const MAPPED_PIXEL: &[u8] = include_bytes!(env!("DEADOS_MAPPED_PIXEL"));
const MAPPED_COLOR: &[u8] = include_bytes!(env!("DEADOS_MAPPED_COLOR"));
const MAPPED_RANGE: &[u8] = include_bytes!(env!("DEADOS_MAPPED_RANGE"));

#[test]
fn third_model_routes_vertex_outputs_by_semantic() {
    let code = words(MAPPED_VERTEX);
    for n in 0..code.len() {
        assert!(VertexProgram::compile(code[..n].iter().copied()).is_err());
    }
    let p = VertexProgram::compile(code.iter().copied()).unwrap();
    assert_eq!(p.words, code);
    let mut constants = VertexConstants::default();
    constants.float[255] = [-2., 0.5, 1.5, 1.];
    let [pos, color, uv, other] = p.vertex(&constants, |input| match input {
        Semantic::Position => [1., 2., 3., 4.],
        Semantic::Texcoord(0) => [0.75, 0.25, 0., 1.],
        _ => panic!(),
    });
    assert_eq!(pos, [1., 2., 3., 4.]);
    assert_eq!(color, constants.float[255]);
    assert_eq!(uv[..2], [0.75, 0.25]);
    assert_eq!(other[..2], [0.25, 0.75]);
}

#[test]
fn third_model_routes_pixel_inputs_and_direct_writes() {
    for data in [MAPPED_PIXEL, MAPPED_COLOR, MAPPED_RANGE] {
        let w = words(data);
        for n in 0..w.len() {
            invalid(&w[..n]);
        }
        let p = Program::compile(w.iter().copied()).unwrap();
        assert_eq!(p.words, w);
    }
    let p = Program::compile(words(MAPPED_COLOR).into_iter()).unwrap();
    let [a, b] = p.reads.map(Option::unwrap);
    assert_eq!((a.slot, a.coord, b.slot, b.coord), (15, 1, 0, 0));
    let constants = PixelConstants::default();
    assert_eq!(
        p.modulation(&constants),
        Some(program::Modulation::Before(0, program::Tint::Diffuse(0xe4)))
    );
    assert_eq!(
        p.shade_linear(&constants, [0.25, 0.75, 0.5, 1.], [[0.5; 4], [0.25; 4]]),
        [0.03125, 0.09375, 0.0625, 0.125]
    );
}

#[test]
fn third_model_links_masks_across_independent_register_files() {
    let v = VertexProgram::compile(words(MAPPED_VERTEX).into_iter()).unwrap();
    let p = Program::compile(words(MAPPED_PIXEL).into_iter()).unwrap();
    let old_v = VertexProgram::compile(words(PAIRED).into_iter()).unwrap();
    let old_p = Program::compile(words(DUAL).into_iter()).unwrap();
    use program::linked;
    for software in [false, true] {
        assert!(linked(Some(&v), Some(&p), software));
        assert!(linked(Some(&old_v), Some(&old_p), software));
        assert!(!linked(None, Some(&p), software));
        assert!(!linked(Some(&old_v), Some(&p), software));
        assert!(!linked(Some(&v), None, software));
        assert_eq!(linked(Some(&v), Some(&old_p), software), software);
    }

    // Only the x component of TEXCOORD1 is written, or the semantic
    // is absent altogether. Both are legal until the stages are paired.
    let mut w = words(MAPPED_VERTEX);
    let at = w
        .windows(3)
        .position(|s| s == [0x02000001, 0xe0030000, 0x90e10001])
        .unwrap();
    w[at + 1] = 0xe0010000;
    let partial = VertexProgram::compile(w.iter().copied()).unwrap();
    assert!(!linked(Some(&partial), Some(&p), false));
    w.drain(at..at + 3);
    let dcl = w
        .windows(3)
        .position(|s| s == [0x0200001f, 0x80010005, 0xe0030000])
        .unwrap();
    w.drain(dcl..dcl + 3);
    let missing = VertexProgram::compile(w.into_iter()).unwrap();
    assert!(!linked(Some(&missing), Some(&p), false));
    let range = Program::compile(words(MAPPED_RANGE).into_iter()).unwrap();
    assert!(linked(Some(&missing), Some(&range), false));
}

#[test]
fn third_model_rejects_bad_declarations_and_sources() {
    let vs = words(MAPPED_VERTEX);
    for (old, new) in [
        (0xe00f0001, 0xe00f000c), // o12
        (0xe00f0001, 0xe0070001), // partial position
        (0xe00f0001, 0xe00f0002), // output alias
        (0xe0030000, 0xe0010000), // write outside the declaration
        (0x80010005, 0x80000005), // repeated TEXCOORD0
    ] {
        let mut bad = vs.clone();
        let start = bad
            .windows(3)
            .position(|s| s == [0x0200001f, 0x80010005, 0xe0030000])
            .unwrap();
        *bad[start..].iter_mut().find(|t| **t == old).unwrap() = new;
        assert!(VertexProgram::compile(bad.into_iter()).is_err());
    }
    let ps = words(MAPPED_PIXEL);
    let at = ps
        .windows(3)
        .position(|s| s == [0x0200001f, 0x80000005, 0x90030000])
        .unwrap();
    for (old, new) in [
        (0x90030000, 0x9003000a), // v10
        (0x90030000, 0x90010000), // missing y
        (0x90030000, 0x90030001), // packed inputs
        (0x80010005, 0x80000005),
        (0x90e40001, 0x90e40002), // undeclared v2
        (0x90e40000, 0xb0e40000), // older coordinate register
        (0xa0e400df, 0xa0e400e0), // c224
    ] {
        let mut bad = ps.clone();
        *bad[at..].iter_mut().find(|t| **t == old).unwrap() = new;
        invalid(&bad);
    }
}

#[test]
fn third_model_preserves_range_and_rebinds_high_constants() {
    let mut constants = PixelConstants::default();
    assert_eq!(constants.float.len(), 224);
    let p = Program::compile(words(MAPPED_PIXEL).into_iter()).unwrap();
    let samples = [[0.25, 0.5, 0.75, 1.], [1., 0.5, 0.25, 1.]];
    for rgba in [[0.25, 0.5, 0.75, 1.], [0.75, 0.25, 0.5, 1.]] {
        constants.float[223] = rgba;
        assert_eq!(
            p.modulation(&constants),
            Some(program::Modulation::After(program::Tint::Constant(rgba)))
        );
        let bgra = [rgba[2], rgba[1], rgba[0], rgba[3]];
        assert_eq!(
            p.shade_linear(&constants, [0.; 4], samples),
            core::array::from_fn(|i| samples[0][i] * samples[1][i] * bgra[i])
        );
    }
    let mut w = words(MAPPED_RANGE);
    constants.float[223] = [0.125, 0.25, 0.5, 1.];
    for (modifier, sign) in [(0x9be40000, 1.), (0x9ce40000, -1.)] {
        let n = w.len();
        w[n - 2] = modifier;
        let p = Program::compile(w.iter().copied()).unwrap();
        assert_eq!(p.modulation(&constants), None);
        let c = p.shade_linear(&constants, [1.5, 0.5, -2., 1.], [[0.; 4]; 2]);
        assert_eq!(c, [0.75, 0.125, 0.25, 1.].map(|x| x * sign));
    }
}

#[test]
fn third_model_counts_texture_slots_and_supports_masked_outputs() {
    // r31 is available in SM3. Write the two halves of oC0 separately.
    let code = [
        0xffff0300, 0x02000001, 0x800f001f, 0xa0e400df, 0x02000001, 0x80030800, 0x80e4001f,
        0x02000001, 0x801c0800, 0x80e4001f, 0xffff,
    ];
    let mut constants = PixelConstants::default();
    constants.float[223] = [2., -3., -4., 5.];
    let p = Program::compile(code.into_iter()).unwrap();
    assert_eq!(
        p.shade_linear(&constants, [0.; 4], [[0.; 4]; 2]),
        [0., -3., 2., 1.]
    );
    for (i, bad) in [
        (0, 0xffff0200),
        (2, 0x800f0020),
        (5, 0x80010800),
        (9, 0x80e40020),
    ] {
        let mut w = code;
        w[i] = bad;
        invalid(&w);
    }
    // Two direct TEXLDs plus two MULs, including one straight to oC0.
    let mut w = words(MAPPED_PIXEL);
    let at = w.iter().rposition(|&t| t == 0x03000042).unwrap();
    w.splice(at..at, [0x02000001, 0x800f001f, 0xa0e400df].repeat(508));
    assert!(Program::compile(w.iter().copied()).is_ok());
    w.splice(at..at, [0x02000001, 0x800f001f, 0xa0e400df]);
    invalid(&w);
}

#[test]
fn third_model_local_constant_shadows_the_device_without_mutating_it() {
    // def c223, ... then mov oC0, c223
    let mut w = vec![0xffff0300, 0x05000051, 0xa00f00df];
    w.extend([0.75f32, 0.25, 0.5, 1.].map(f32::to_bits));
    w.extend([0x02000001, 0x800f0800, 0xa0e400df, 0xffff]);
    let mut constants = PixelConstants::default();
    constants.float[223] = [1., 0.125, 0.25, 1.];
    let shade = |code: &[u32]| {
        Program::compile(code.iter().copied())
            .unwrap()
            .shade_linear(&constants, [0.; 4], [[0.; 4]; 2])
    };
    assert_eq!(shade(&w), [0.5, 0.25, 0.75, 1.]);
    let mut bad = w.clone();
    bad[2] = 0xa00f00e0;
    invalid(&bad);
    bad[0] = 0xffff0200;
    bad[2] = 0xa00f0020;
    bad[9] = 0xa0e40000;
    invalid(&bad);
    w.drain(1..7);
    assert_eq!(shade(&w), [0.25, 0.125, 1., 1.]);
}

#[test]
fn third_model_vertex_slots_include_the_position_write() {
    // dcl_position o1 then mov_sat o1,r31. The declaration is free.
    let mut w = vec![0xfffe0300, 0x0200001f, 0x80000000, 0xe00f0001];
    w.extend([0x02000001, 0x800f001f, 0xa0e400ff].repeat(511));
    w.extend([0x02000001, 0xe01f0001, 0x80e4001f, 0xffff]);
    let mut constants = VertexConstants::default();
    constants.float[255] = [-3., 0.25, 2., 1.];
    let p = VertexProgram::compile(w.iter().copied()).unwrap();
    assert_eq!(
        p.vertex(&constants, |_| unreachable!())[0],
        [0., 0.25, 1., 1.]
    );
    w.splice(4..4, [0x02000001, 0x800f0000, 0xa0e40000]);
    assert!(VertexProgram::compile(w.into_iter()).is_err());
}

#[path = "d3d9_program_flow.rs"]
mod flow;
