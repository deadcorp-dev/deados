use super::{link, target};
use crate::{Command::*, INVALID_OPERATION, INVALID_VALUE, Programs};

const UBO: u32 = 0x8a11;
const V: &str = "#version 140\nin vec4 pos; void main(){gl_Position=pos;}";
const F: &str =
    "#version 140\nlayout(std140) uniform Paint {vec4 color;}; void main(){gl_FragColor=color;}";

#[test]
fn mismatches_and_invalid_declarations_fail() {
    let mut p = Programs::default();
    let v =
        "#version 140\nlayout(std140) uniform Paint {vec4 color;}; void main(){gl_Position=color;}";
    for field in [
        "vec3 color;",
        "vec4 tint;",
        "vec4 color[1];",
        "vec4 color; float a;",
    ] {
        let f = alloc::format!(
            "#version 140\nlayout(std140) uniform Paint {{ {field} }}; void main(){{gl_FragColor=vec4(0.0);}}"
        );
        let id = link(&mut p, v, &f);
        assert_eq!(p.query(id, false, 0x8b82), Ok(0));
        assert_eq!(p.block_index(id, "Paint"), Err(INVALID_OPERATION));
    }
    let id = p.create(Some(0x8b30)).unwrap();
    for field in [
        "sampler2D image;",
        "vec4 color; vec4 color;",
        "mat4 colors[257];",
        "",
        "layout(std140) float f;",
    ] {
        let src = alloc::format!(
            "#version 140\nlayout(std140) uniform Paint {{ {field} }}; void main(){{gl_FragColor=vec4(0.0);}}"
        );
        p.source(id, src.into_bytes()).unwrap();
        p.compile(id).unwrap();
        assert_eq!(p.query(id, true, 0x8b81), Ok(0));
    }
}

#[test]
fn std140_padding_arrays_and_stage_references() {
    let mut p = Programs::default();
    let id = link(
        &mut p,
        V,
        r#"#version 140
        layout(std140, row_major) uniform;
        uniform Paint {
            vec3 shade; float a; vec2 origin; float steps[2];
            mat3 t[2]; layout(column_major) mat2 x;
        };
        void main(){gl_FragColor=vec4(shade,a);}"#,
    );
    p.select(id).unwrap();
    let block = p.block_index(id, "Paint").unwrap();
    assert_eq!(p.query(id, false, 0x8a35), Ok(6));
    for (name, offset, array, matrix, row) in [
        ("shade", 0, 0, 0, 0),
        ("a", 12, 0, 0, 0),
        ("origin", 16, 0, 0, 0),
        ("steps", 32, 16, 0, 0),
        ("t[0]", 64, 48, 16, 1),
        ("x", 160, 0, 16, 0),
    ] {
        let index = p.uniform_index(id, name).unwrap();
        assert_eq!(p.location(id, name, true), Ok(-1));
        for (i, v) in [offset, array, matrix, row].into_iter().enumerate() {
            assert_eq!(p.uniform_info(id, index, 0x8a3b + i as u32), Ok(v));
        }
    }
    assert_eq!(
        p.uniform(0, 1, 0x8b51, false, |_| 0.),
        Err(INVALID_OPERATION)
    );
    for (key, expected) in [(0x8a40, 192), (0x8a44, 0), (0x8a46, 1)] {
        let mut got = -1;
        p.block_info(id, block, key, |_, v| got = v).unwrap();
        assert_eq!(got, expected);
    }
    p.bind_block(id, block, 5).unwrap();
    assert_eq!(p.bind_block(id, block, 24), Err(INVALID_VALUE));
    p.block_info(id, block, 0x8a3f, |_, v| assert_eq!(v, 5))
        .unwrap();
    p.link(id).unwrap();
    p.block_info(id, block, 0x8a3f, |_, v| assert_eq!(v, 0))
        .unwrap();
}

#[test]
fn affine_colors_resolve_normal_uniforms_at_draw_time() {
    let mut p = Programs::default();
    let vs = "#version 140\nout vec4 rgb; void main(){rgb=vec4(0.5);gl_Position=vec4(1.0);}";
    let id = link(
        &mut p,
        vs,
        "#version 140\nuniform float gain; uniform vec4 bias; in vec4 rgb; void main(){gl_FragColor=bias+gain*rgb;}",
    );
    p.select(id).unwrap();
    let gain = p.location(id, "gain", true).unwrap();
    let bias = p.location(id, "bias", true).unwrap();
    let colors = [[0.5, 0., 1., 1.]; 3];
    for scale in [0.5, 0.25] {
        p.uniform(gain, 1, 0x1406, false, |_| scale).unwrap();
        p.uniform(bias, 1, 0x8b52, false, |i| [0.25, 0., 0., 1. - scale][i])
            .unwrap();
        assert_eq!(
            p.active().unwrap().affine_colors(|_| colors),
            Some([[0.25 + scale * 0.5, 0., scale, 1.]; 3])
        );
    }
    for value in [f32::NAN, f32::INFINITY, 0.1] {
        p.uniform(bias, 1, 0x8b52, false, |_| value).unwrap();
        assert!(p.active().unwrap().affine_colors(|_| colors).is_none());
    }
}

#[test]
fn buffer_rebind_and_delete_are_context_local() {
    let (mut c, mut s) = target();
    let id = link(&mut c.programs, V, F);
    c.programs.select(id).unwrap();
    c.bind_buffer(UBO, 7);
    c.bind_indexed_buffer(UBO, 0, 7, None);
    c.bind_indexed_buffer(UBO, 4, 7, Some((16, 16)));
    c.bind_indexed_buffer(UBO, 4, 7, Some((4, 16)));
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert_eq!(c.indexed_query(0x8a29, 4).unwrap().0[0], 16);
    c.buffer_data(UBO, 8, 0x88e4, |b| b.fill(0));
    c.submit(&mut s, Begin(4));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(c.primitive, 0);
    c.buffer_data(UBO, 32, 0x88e4, |b| {
        for word in [0, 3, 5, 7] {
            b[word * 4..word * 4 + 4].copy_from_slice(&1f32.to_le_bytes());
        }
    });
    let ptr = c.map_buffer_range(UBO, 0, 16, 1);
    assert!(!ptr.is_null());
    c.submit(&mut s, Begin(4));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert!(c.unmap_buffer(UBO));
    for (index, color) in [(0, 0xff0000), (4, 0x00ff00)] {
        c.programs.bind_block(id, 0, index).unwrap();
        c.submit(&mut s, Begin(4));
        for pos in [[-1., -1., 0., 1.], [1., -1., 0., 1.], [0., 1., 0., 1.]] {
            c.submit(&mut s, Attribute(2, pos));
            c.submit(&mut s, Position(pos));
        }
        c.submit(&mut s, End);
        assert_eq!(c.take_error(), 0);
        assert_eq!(s.pixels()[8 * 16 + 8], color);
    }
    c.delete_buffer(7);
    c.bind_buffer(UBO, 7);
    for slot in [0, 4] {
        assert_eq!(c.indexed_query(0x8a28, slot).unwrap().0[0], 0);
    }
    c.submit(&mut s, Begin(4));
    assert_eq!(c.take_error(), INVALID_OPERATION);
}
