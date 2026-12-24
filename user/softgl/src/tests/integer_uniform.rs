//! Integer uniforms and draw-invariant fragment instructions.
use super::{Context, shader::link};
use crate::{INVALID_OPERATION, INVALID_VALUE, Vertex, shader::Special};

const V: &str = "#version 330 core\nvoid main(){gl_Position=vec4(0.);}";

#[test]
fn vector_updates_validate_before_access_and_preserve_unwritten_elements() {
    let mut c = Context::new(1, 1);
    let p = &mut c.programs;
    let id = link(
        p,
        V,
        "#version 330 core\nuniform uvec3 data[2]; out vec4 color;
        void main(){color=vec4(data[0]+data[1],1.);}",
    );
    let loc = p.location(id, "data", true).unwrap();
    let data = [0xffff_ffff, 0x8000_0000, 0x7f80_0001, 0, 1, 2];
    p.uniform_integer(Some(id), loc, 2, 0x8dc7, |i| data[i])
        .unwrap();
    p.select(id).unwrap();
    for (at, count, t, error) in [
        (loc, -1, 0x8dc7, INVALID_VALUE),
        (loc, 1, 0x8b54, INVALID_OPERATION),
        (loc, 1, 0x8dc8, INVALID_OPERATION),
        (loc + 2, 1, 0x8dc7, INVALID_OPERATION),
    ] {
        assert_eq!(
            p.uniform_integer(None, at, count, t, |_| panic!()),
            Err(error)
        );
    }
    p.uniform_integer(None, -1, 2, 0x8dc7, |_| panic!())
        .unwrap();
    p.uniform_integer(Some(id), loc, 0, 0x8dc7, |_| panic!())
        .unwrap();
    p.uniform_integer(None, loc + 1, 2, 0x8dc7, |i| [4, 5, 6][i])
        .unwrap();
    assert_eq!(
        p.read_uniform_uint(id, loc, Some(11), |_, _| panic!()),
        Err(INVALID_OPERATION)
    );
    assert_eq!(
        p.read_uniform_int(id, loc, Some(-1), |_, _| panic!()),
        Err(INVALID_VALUE)
    );
    for (index, expected) in [data[..3].try_into().unwrap(), [4, 5, 6]]
        .into_iter()
        .enumerate()
    {
        let mut v = [9; 3];
        p.read_uniform_uint(id, loc + index as i32, Some(12), |i, w| v[i] = w)
            .unwrap();
        assert_eq!(v, expected);
    }
    let mut f = [0.; 3];
    p.read_uniform(id, loc, None, |i, x| f[i] = x).unwrap();
    assert_eq!(f, [data[0] as f32, data[1] as f32, data[2] as f32]);
    p.link(id).unwrap();
    let loc = p.location(id, "data", true).unwrap();
    let mut reset = [9; 3];
    p.read_uniform_uint(id, loc, None, |i, v| reset[i] = v)
        .unwrap();
    assert_eq!(reset, [0; 3]);
}

#[test]
fn shared_uniform_and_std140_vectors_agree_in_both_stages() {
    let mut c = Context::new(1, 1);
    let id = link(
        &mut c.programs,
        "#version 330 core\nlayout(std140) uniform U {ivec3 scale; uint low; uvec2 mask[2];};
        uniform ivec4 delta;void main(){gl_Position=vec4(scale+delta.xyz,float(low & mask[1].y));}",
        "#version 330 core\nlayout(std140) uniform U {ivec3 scale; uint low; uvec2 mask[2];};
        uniform ivec4 delta;out vec4 color;
        void main(){color=vec4(scale+delta.xyz,float(low & mask[1].y));}",
    );
    let p = &mut c.programs;
    p.select(id).unwrap();
    for (name, offset) in [("scale", 0), ("low", 12), ("mask[0]", 16)] {
        let field = p.uniform_index(id, name).unwrap();
        assert_eq!(p.uniform_info(id, field, 0x8a3b), Ok(offset));
    }
    let loc = p.location(id, "delta", true).unwrap();
    let delta = [-16777217i32, i32::MIN, 12, -3];
    p.uniform_integer(None, loc, 1, 0x8b55, |i| delta[i] as u32)
        .unwrap();
    let mut saved = [0; 4];
    p.read_uniform_int(id, loc, Some(16), |i, x| saved[i] = x)
        .unwrap();
    assert_eq!(saved, delta);
    c.bind_buffer(0x8a11, 1);
    c.buffer_data(0x8a11, 48, 0x88e4, |b| {
        for (i, x) in [
            16777218u32,
            i32::MAX as u32,
            0xffff_fff4,
            0x8000_0001,
            0,
            0,
            0,
            0,
            0,
            1,
            0,
            0,
        ]
        .into_iter()
        .enumerate()
        {
            b[i * 4..i * 4 + 4].copy_from_slice(&x.to_le_bytes());
        }
    });
    c.bind_indexed_buffer(0x8a11, 0, 1, None);
    let e = c.programs.active().unwrap();
    e.load_blocks(&c.buffers).unwrap();
    let inputs = (&c.textures, &c.buffers);
    let out = [1., -1., 0., 1.];
    assert_eq!(
        e.vertex(inputs, 0, 0, Default::default(), |_| None)
            .unwrap()
            .p,
        out
    );
    assert_eq!(
        e.fragment(inputs, [0.; 4], true, None, |_| unreachable!()),
        Some((out, 0.))
    );
}

#[test]
fn device_specialization_preserves_nonfinite_bit_patterns_and_splats() {
    let mut c = Context::new(1, 1);
    let id = link(
        &mut c.programs,
        V,
        "#version 330 core\nuniform uvec4 data;out vec4 color;
        void main(){
            uint bias=(data.x ^ 4294967294u);
            uvec4 v=bias + (data & uvec4(1u));
            bool ok=data.w==2147483648u && data.y==2139095041u;
            color=ok ? vec4(v-1u) : vec4(0.);
        }",
    );
    let loc = c.programs.location(id, "data", true).unwrap();
    c.programs.select(id).unwrap();
    for z in [0x80000000, 0x80000001] {
        let data = [u32::MAX, 0x7f800001, z, 0x80000000];
        c.programs
            .uniform_integer(Some(id), loc, 1, 0x8dc8, |i| data[i])
            .unwrap();
        let e = c.programs.active().unwrap();
        let inputs = (&c.textures, &c.buffers);
        let expected = [1., 1., (z & 1) as f32, 0.];
        assert_eq!(
            e.fragment(inputs, [0.; 4], true, None, |_| unreachable!()),
            Some((expected, 0.))
        );
        let Some(Special::Draw(draw)) = e.specialize(inputs, &[Vertex::default(); 3], true, 0)
        else {
            panic!("expected device colors");
        };
        assert_eq!(draw.colors, [expected; 3]);
    }
}

#[test]
fn fragment_coordinate_dependent_integer_math_is_never_frozen() {
    let mut c = Context::new(1, 1);
    let id = link(
        &mut c.programs,
        V,
        "#version 330 core\nuniform uvec2 shift;out vec4 color;
        void main(){uint bit=(shift.x >> uint(gl_FragCoord.x)) & shift.y;color=vec4(float(bit));}",
    );
    c.programs.select(id).unwrap();
    let loc = c.programs.location(id, "shift", true).unwrap();
    c.programs
        .uniform_integer(None, loc, 1, 0x8dc6, |i| [0x80000001, 1][i])
        .unwrap();
    let e = c.programs.active().unwrap();
    let inputs = (&c.textures, &c.buffers);
    for (x, v) in [(0.5, 1.), (1.5, 0.), (31.5, 1.)] {
        assert_eq!(
            e.fragment(inputs, [x, 0., 0., 1.], true, None, |_| unreachable!()),
            Some(([v; 4], 0.))
        );
        assert!(
            e.specialize(inputs, &[Vertex::default(); 3], true, 0)
                .is_none()
        );
    }
}
