use super::{link, target};
use crate::{INVALID_OPERATION, Programs};

const VS: &str = "#version 120\nvoid main(){gl_Position=vec4(0.);}";

#[test]
fn rectangular_products_conversions_and_column_writes() {
    let (c, _) = target();
    let mut p = Programs::default();
    let id = link(
        &mut p,
        VS,
        r#"#version 120
    void main(){
        mat2x3 a=mat2x3(1.,2.,3.,4.,5.,6.);
        mat3x2 b=mat3x2(vec2(1.,2.),vec2(3.,4.),vec2(5.,6.));
        mat2x2 square=b*a;
        mat3x3 other=a*b;
        if(square[1].y!=64. || other[2].z!=51.) discard;
        mat4x3 wide=mat4x3(b);
        if(wide[2].z!=1. || wide[3].x!=0. || wide[2].x!=5.) discard;
        wide[3]=vec3(7.,8.,9.);
        mat3x4 tall=transpose(wide);
        if(tall[2].w!=9. || tall[1].x!=2.) discard;
        mat4x2 diagonal=mat4x2(2.);
        if(diagonal[1].y!=2. || diagonal[3].y!=0.) discard;
        mat2x3 factors=outerProduct(vec3(1.,2.,3.),vec2(4.,5.));
        mat2x3 component=matrixCompMult(a,factors);
        if(component[1].z!=90. || component[0].y!=16.) discard;
        if(a==component || a!=transpose(transpose(a))) discard;
        gl_FragColor=vec4((a*vec2(2.,1.)).yz,vec3(1.,2.,3.)*a);
    }"#,
    );
    p.select(id).unwrap();
    let value =
        p.active()
            .unwrap()
            .fragment((&c.textures, &c.buffers), [0.; 4], true, None, |_| {
                Default::default()
            });
    assert_eq!(value, Some(([9., 12., 14., 32.], 0.)));
}

#[test]
fn rectangular_matrices_require_glsl_120_and_compatible_shapes() {
    let mut p = Programs::default();
    let shader = p.create(Some(0x8b30)).unwrap();
    for src in [
        "#version 110\nvoid main(){mat2x3 a=mat2x3(1.);}",
        "#version 110\nvoid main(){mat3x3 a=mat3x3(1.);}",
        "#version 120\nvoid main(){mat2x3 a; a[2]=vec3(1.);}",
        "#version 120\nvoid main(){mat2x3 a; vec3 v=a*vec3(1.);}",
        "#version 120\nvoid main(){mat2x3 a; mat2x3 v=a*a;}",
        "#version 120\nvoid main(){mat2x3 a; mat4x3 b; mat2x3 v=a+b;}",
        "#version 120\nvoid main(){mat2x3 a; mat2x3 v=matrixCompMult(a,mat3(1.));}",
        "#version 120\nvoid main(){mat2x3 a; vec3 v=a.xyz;}",
    ] {
        p.source(shader, src.into()).unwrap();
        p.compile(shader).unwrap();
        assert_eq!(p.query(shader, true, 0x8b81), Ok(0), "{src}");
    }
}

#[test]
fn rectangular_uniform_arrays_transpose_each_element_in_both_stages() {
    let (c, _) = target();
    let mut p = Programs::default();
    let id = link(
        &mut p,
        "#version 120\nuniform mat3x2 m[2]; void main(){gl_Position=vec4(m[1][2],0.,1.);}",
        "#version 120\nuniform mat3x2 m[2]; void main(){gl_FragColor=vec4(m[0][1],m[1][2]);}",
    );
    p.select(id).unwrap();
    let loc = p.location(id, "m", true).unwrap();
    assert_eq!(
        p.uniform(loc, 2, 0x8b65, false, |_| panic!()),
        Err(INVALID_OPERATION)
    );
    p.uniform(loc, 2, 0x8b67, true, |i| (i + 1) as f32).unwrap();
    let value =
        p.active()
            .unwrap()
            .fragment((&c.textures, &c.buffers), [0.; 4], true, None, |_| {
                Default::default()
            });
    assert_eq!(value, Some(([2., 5., 9., 12.], 0.)));
    let vertex = p
        .active()
        .unwrap()
        .vertex((&c.textures, &c.buffers), 0, 0, Default::default(), |_| {
            None
        })
        .unwrap();
    assert_eq!(vertex.p, [9., 12., 0., 1.]);
    p.select(0).unwrap();
    let mut data = [-1.; 7];
    p.read_uniform(id, loc + 1, Some(24), |i, v| data[i] = v)
        .unwrap();
    assert_eq!(data, [7., 10., 8., 11., 9., 12., -1.]);
    assert_eq!(
        p.read_uniform(id, loc, Some(23), |_, _| panic!()),
        Err(INVALID_OPERATION)
    );
    assert_eq!(
        p.read_uniform(id, -1, None, |_, _| panic!()),
        Err(INVALID_OPERATION)
    );
}

#[test]
fn row_major_rectangular_blocks_have_distinct_array_strides() {
    let mut p = Programs::default();
    let id = link(
        &mut p,
        VS,
        r#"#version 140
        layout(std140,row_major) uniform Paint {
            mat2x3 a[2]; mat4x2 b[2]; layout(column_major) mat2x3 c[2]; float f;
        }; void main(){gl_FragColor=vec4(a[1][1].y,b[1][3].x,c[1][1].z,f);}"#,
    );
    for (name, offset, array, matrix, row) in [
        ("a", 0, 48, 16, 1),
        ("b", 96, 32, 16, 1),
        ("c", 160, 32, 16, 0),
        ("f", 224, 0, 0, 0),
    ] {
        let index = p.uniform_index(id, name).unwrap();
        for (i, v) in [offset, array, matrix, row].into_iter().enumerate() {
            assert_eq!(p.uniform_info(id, index, 0x8a3b + i as u32), Ok(v));
        }
    }

    let (mut c, _) = target();
    p.select(id).unwrap();
    c.bind_buffer(0x8a11, 7);
    c.bind_indexed_buffer(0x8a11, 0, 7, None);
    c.buffer_data(0x8a11, 240, 0x88e4, |b| {
        for (i, offset) in [68, 140, 216, 224].into_iter().enumerate() {
            b[offset..offset + 4].copy_from_slice(&((i + 1) as f32).to_le_bytes());
        }
    });
    let exe = p.active().unwrap();
    exe.load_blocks(&c.buffers).unwrap();
    assert_eq!(
        exe.fragment((&c.textures, &c.buffers), [0.; 4], true, None, |_| {
            Default::default()
        }),
        Some(([1., 2., 3., 4.], 0.))
    );
}

#[test]
fn attributes_reserve_consecutive_columns_and_check_the_end_of_the_range() {
    let (c, _) = target();
    let mut p = Programs::default();
    let id = link(
        &mut p,
        "#version 120\nattribute vec2 pos; attribute mat3x2 transform; void main(){gl_Position=vec4(transform*vec3(pos,1.),0.,1.);}",
        "#version 120\nvoid main(){gl_FragColor=vec4(1.);}",
    );
    assert_eq!(p.location(id, "transform", false), Ok(3));
    for first in [1, 14, 13] {
        p.bind_attrib(id, first, "transform").unwrap();
        p.link(id).unwrap();
        assert_eq!(p.query(id, false, 0x8b82), Ok(i32::from(first == 13)));
    }
    p.select(id).unwrap();
    let v = p
        .active()
        .unwrap()
        .vertex(
            (&c.textures, &c.buffers),
            0,
            0,
            Default::default(),
            |slot| {
                Some(match slot {
                    2 => [2., 3., 0., 1.],
                    13 => [1., 2., 0., 1.],
                    14 => [3., 4., 0., 1.],
                    15 => [5., 6., 0., 1.],
                    _ => panic!(),
                })
            },
        )
        .unwrap();
    assert_eq!(v.p, [16., 22., 0., 1.]);
}

#[test]
fn rectangular_batch_and_interpreter_products_agree() {
    let (mut c, mut s) = target();
    let id = link(
        &mut c.programs,
        "#version 120\nattribute vec2 pos; varying vec2 uv; void main(){gl_Position=vec4(pos,0.,1.); uv=(pos+1.)*0.25;}",
        "#version 120\nvarying vec2 uv; uniform mat2x3 m; void main(){vec3 v=m*uv;gl_FragColor=vec4(v*m,v.z,1.);}",
    );
    c.programs.select(id).unwrap();
    let loc = c.programs.location(id, "m", true).unwrap();
    c.programs
        .uniform(loc, 1, 0x8b65, false, |i| [1., 0., 0.5, 0., 1., 0.25][i])
        .unwrap();
    let verts = [-1f32, -1., 1., -1., 0., 1.];
    c.attrib_pointer(2, 2, 0x1406, false, 0, verts.as_ptr().cast());
    c.enable_attrib(2, true);
    let mut draw = |c: &mut crate::Context| {
        c.submit(&mut s, crate::Command::Clear(0x4000));
        // SAFETY: all three vec2 vertices are still live.
        unsafe { c.draw(&mut s, 4, 0, 3, None) };
        assert_eq!(c.take_error(), 0);
        s.pixels().to_vec()
    };
    let actual = draw(&mut c);
    assert_ne!(actual[8 * 16 + 8], 0);
    c.programs.force_interpreter();
    assert_eq!(actual, draw(&mut c));
}

#[test]
fn varying_transforms_keep_gradients_in_both_product_orders() {
    let (c, _) = target();
    let mut p = Programs::default();
    let id = link(
        &mut p,
        "#version 120\nattribute vec2 pos; varying vec2 uv; void main(){uv=pos;gl_Position=vec4(pos,0.,1.);}",
        r#"#version 120
        varying vec2 uv;
        void main(){
            mat2x3 m=mat2x3(1.,2.,3.,4.,5.,6.);
            vec3 a=m*uv;
            vec3 b=uv*transpose(m);
            mat2x3 t=mat2x3(vec3(uv,1.),vec3(uv.yx,2.));
            vec2 s=vec3(1.,2.,3.)*t;
            gl_FragColor=vec4(dFdx(a).z,dFdy(b).y,dFdx(s).x,dFdy(s).y);
        }"#,
    );
    p.select(id).unwrap();
    let value =
        p.active()
            .unwrap()
            .fragment((&c.textures, &c.buffers), [0.; 4], true, None, |_| {
                ([0.25, 0.5, 0., 0.], [1., 0., 0., 0.], [0., 1., 0., 0.])
            });
    assert_eq!(value, Some(([3., 5., 1., 1.], 0.)));
}
