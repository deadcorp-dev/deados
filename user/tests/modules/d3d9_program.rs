//! Compile and mutate the same SDK programs that run inside the guest.
extern crate alloc;
#[path = "../../win32/src/d3d9/frequency.rs"]
mod frequency;
#[path = "../../win32/src/d3d9/shader/program.rs"]
mod program;

use program::{Error, Semantic};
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
    let [_, _, a, b] = vs.vertex(&[[0.; 4]; 256], |input| match input {
        Semantic::Position => [0., 0., 0., 1.],
        Semantic::Texcoord(0) => [0.25, 0.75, 0., 1.],
        _ => panic!(),
    });
    assert_eq!(a[..2], [0.25, 0.75]);
    assert_eq!(b[..2], [0.75, 0.25]);
    let mut constants = [[0.; 4]; 32];
    constants[3] = [2., 0.5, 0.25, -1.];
    assert!(ps.pixel_expression(&constants).is_some());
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
    let mut constants = [[0.0; 4]; 32];
    constants[0] = [1.0; 4]; // the local definition overrides the device
    constants[3] = [2.0, 0.5, 1.0, 1.0];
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
        (0, 0xffff0300),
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
    let mut constants = [[0.0; 4]; 256];
    constants[0] = [99.0; 4];
    constants[4] = [0.5, 0.0, 0.0, 0.25];
    constants[5] = [0.0, 2.0, 0.0, 0.0];
    constants[6] = [0.0, 0.0, 1.0, 0.0];
    constants[7] = [0.0, 0.0, 0.0, 1.0];
    constants[12] = [-1.0, 1.0, 1.0, 0.25];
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
    let [p, c, uv, _] = prog.vertex(&[[0.; 4]; 256], |input| match input {
        Semantic::Position => [0.375, -0.5, 0.5, 1.],
        Semantic::Color(0) => [1., 0., 0., 1.],
        Semantic::Texcoord(1) => [0.25, 0.75, 0., 1.],
        _ => panic!(),
    });
    assert_eq!(p, [0.625, 0.25, 0.5, 1.]);
    assert_eq!(c, [1., 0., 0., 1.]);
    assert_eq!(uv[..2], [0.25, 0.25]);
}
