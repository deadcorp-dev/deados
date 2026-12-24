use super::*;

const VS: &str = "#version 330\nvoid main(){gl_Position=vec4(0.);}";
const FS: &str = "#version 330\nout vec4 color;void main(){color=vec4(1.);}";

#[test]
fn explicit_matrices_take_precedence_and_fetch_all_columns() {
    let (c, _) = target();
    let mut p = Programs::default();
    let id = link(
        &mut p,
        r#"#version 330 core
        #if !defined(GL_core_profile) || __VERSION__ != 330 || 0xC != 014
        #error version or constant
        #endif
        in vec2 offset;
        layout(location=0xC) in mat2 pos[2];
        layout(location=12) in vec3 unused;
        void main(){gl_Position=vec4(pos[0]*offset,pos[1]*offset);}"#,
        FS,
    );
    assert_eq!(p.query(id, false, 0x8b82), Ok(1));
    assert_eq!(p.query(id, false, 0x8b89), Ok(2));
    assert_eq!(p.query(id, false, 0x8b8a), Ok(7));
    assert_eq!(p.variable(id, 0, false), Ok(("pos[0]", 2, 0x8b5a)));
    assert_eq!(p.location(id, "pos", false), Ok(12));
    assert_eq!(p.location(id, "pos[0]", false), Ok(12));
    assert_eq!(p.location(id, "pos[1]", false), Ok(14));
    for name in [
        "pos[2]",
        "pos[1][0]",
        "pos[]",
        "pos[+1]",
        "pos[-1]",
        "pos[42949672960]",
        "unused",
    ] {
        assert_eq!(p.location(id, name, false), Ok(-1));
    }
    p.bind_attrib(id, 8, "offset").unwrap();
    p.bind_attrib(id, 9, "pos").unwrap();
    p.link(id).unwrap();
    assert_eq!(p.location(id, "offset", false), Ok(8));
    assert_eq!(p.location(id, "pos", false), Ok(12));
    p.select(id).unwrap();
    let draw = |p: &Programs| {
        p.active()
            .unwrap()
            .vertex(
                (&c.textures, &c.buffers),
                0,
                0,
                Default::default(),
                |slot| {
                    Some(match slot {
                        8 => [2., 3., 0., 1.],
                        12 => [1., 2., 0., 1.],
                        13 => [3., 4., 0., 1.],
                        14 => [5., 6., 0., 1.],
                        15 => [7., 8., 0., 1.],
                        _ => panic!(),
                    })
                },
            )
            .unwrap()
            .p
    };
    assert_eq!(draw(&p), [11., 16., 31., 36.]);
    p.bind_attrib(id, 15, "offset").unwrap();
    p.link(id).unwrap();
    assert_eq!(p.query(id, false, 0x8b82), Ok(0));
    assert_eq!(p.location(id, "pos", false), Err(INVALID_OPERATION));
    assert_eq!(draw(&p), [11., 16., 31., 36.]);
}

#[test]
fn output_arrays_preserve_builtins_and_ignore_overridden_api_bindings() {
    let (c, _) = target();
    let mut p = Programs::default();
    let id = link(
        &mut p,
        VS,
        r#"#version 330 compatibility
        layout(index=0,location=06) out vec4 colors[2];
        layout(location=0) out vec4 mainColor;
        void main(){colors[0]=vec4(0.5); colors[1]=gl_FragCoord;
                    mainColor=gl_FrontFacing?colors[0]:vec4(0.);}"#,
    );
    p.bind_fragment(id, 0, "colors").unwrap();
    p.bind_fragment(id, 7, "mainColor").unwrap();
    p.link(id).unwrap();
    assert_eq!(p.fragment_location(id, "colors"), Ok(6));
    assert_eq!(p.fragment_location(id, "colors[0]"), Ok(6));
    assert_eq!(p.fragment_location(id, "colors[1]"), Ok(7));
    assert_eq!(p.fragment_location(id, "colors[2]"), Ok(-1));
    assert_eq!(p.fragment_location(id, "mainColor"), Ok(0));
    p.select(id).unwrap();
    let exe = p.active().unwrap();
    let coord = [0.1, 0.2, 0.3, 1.];
    for front in [true, false] {
        let (rgba, z) = exe
            .fragment((&c.textures, &c.buffers), coord, front, None, |_| panic!())
            .unwrap();
        assert_eq!(rgba, if front { [0.5; 4] } else { [0.; 4] });
        assert_eq!(z, coord[2]);
        assert_eq!(exe.output(6, rgba), [0.5; 4]);
        assert_eq!(exe.output(7, rgba), coord);
    }
}

#[test]
fn explicit_interface_syntax_and_feature_gates() {
    let mut p = Programs::default();
    let id = link(
        &mut p,
        r#"#version 150
        #extension GL_ARB_explicit_attrib_location : require
        #define START 2
        layout(std140) uniform X { vec2 delta; };
        layout(location=START) in vec2 v;
        void main(){gl_Position=vec4(v+delta,0.,1.);}"#,
        r#"#version 150
        #extension GL_ARB_explicit_attrib_location : enable
        layout(location=5) out vec4 col;
        void main(){col=vec4(0.);}"#,
    );
    assert_eq!(p.location(id, "v", false), Ok(2));
    assert_eq!(p.fragment_location(id, "col"), Ok(5));
    for (fragment, source) in [
        (false, "#version 150\nlayout(location=0) in vec2 v;"),
        (
            false,
            "#version 150\n#extension GL_ARB_explicit_attrib_location : enable\n#extension all : disable\nlayout(location=0) in vec2 v;",
        ),
        (false, "#version 140\nin vec2 v[2];"),
        (false, "#version 330 es\nin vec2 v;"),
        (false, "#version 420\nlayout(location=0) uniform vec2 v;"),
        (
            false,
            "#version 330\n#extension GL_ARB_explicit_uniform_location : enable\n#extension all : disable\nlayout(location=0) uniform vec2 v;",
        ),
        (
            true,
            "#version 430\nlayout(location=0) uniform B {vec4 v;};",
        ),
        (
            true,
            "#version 430\nuniform B {layout(location=1) vec4 v;};",
        ),
        (true, "#version 430\nlayout(location=1) uniform;"),
        (true, "#version 430\nlayout(location=-1) uniform float v;"),
        (
            true,
            "#version 430\nlayout(location=0xffffffff) uniform float v;",
        ),
        (true, "#version 430\nlayout(location=4096) uniform vec4 v;"),
        (
            true,
            "#version 430\nlayout(location=4095) uniform mat2 v[2];",
        ),
        (false, "#version 330 core x\nin vec2 v;"),
        (false, "#version 330\nlayout(location=-1) in vec2 v;"),
        (false, "#version 330\nlayout(location=2.5) in vec2 v;"),
        (false, "#version 330\nlayout(location=0x) in vec2 v;"),
        (
            false,
            "#version 330\nlayout(location=1,location=0) in vec2 v;",
        ),
        (false, "#version 330\nlayout(location=0,index=0) in vec2 v;"),
        (false, "#version 330\nlayout(location=0) out vec2 v;"),
        (false, "#version 330\nlayout(location=0) uniform vec2 v;"),
        (true, "#version 330\nlayout(location=0) in vec4 v;"),
        (true, "#version 330\nlayout(index=0) out vec4 v;"),
        (true, "#version 330\nlayout(location=0,index=1) out vec4 v;"),
    ] {
        let id = p
            .create(Some(if fragment { 0x8b30 } else { 0x8b31 }))
            .unwrap();
        p.source(id, alloc::format!("{source}void main(){{}}").into_bytes())
            .unwrap();
        p.compile(id).unwrap();
        assert_eq!(p.query(id, true, 0x8b81), Ok(0), "{source}");
        assert!(!p.text(id, true, false).unwrap().is_empty());
        p.delete(id, true).unwrap();
    }
}

#[test]
fn impossible_location_ranges_fail_at_link_time() {
    let mut p = Programs::default();
    for (vs, fs) in [
        (
            "#version 330\nlayout(location=13) in mat2 a[2];void main(){gl_Position=vec4(a[1][0],a[0][1]);}",
            FS,
        ),
        (
            "#version 330\nlayout(location=2147483647) in vec4 a;void main(){gl_Position=a;}",
            FS,
        ),
        (
            "#version 330\nlayout(location=2) in mat2 a;layout(location=3) in vec2 b;void main(){gl_Position=vec4(a*b,b);}",
            FS,
        ),
        (
            VS,
            "#version 330\nlayout(location=7) out vec4 a[2];void main(){a[1]=vec4(0.);}",
        ),
        (
            VS,
            "#version 330\nlayout(location=2) out vec4 a[2];layout(location=3) out vec4 b;void main(){a[0]=vec4(0.);a[1]=vec4(1.);b=vec4(.5);}",
        ),
    ] {
        let id = link(&mut p, vs, fs);
        assert_eq!(p.query(id, false, 0x8b82), Ok(0));
        assert_eq!(p.select(id), Err(INVALID_OPERATION));
        assert!(!p.text(id, false, false).unwrap().is_empty());
        p.delete(id, false).unwrap();
    }
}

#[test]
fn explicit_uniform_arrays_use_one_location_per_matrix() {
    let mut p = Programs::default();
    let id = link(
        &mut p,
        r#"#version 430 core
        layout(location=0) in vec4 pos;
        layout(location=0) uniform vec4 reserved[3];
        layout(location=4094) uniform mat2x3 basis[2];
        layout(location=17) uniform vec4 tint;
        void main(){gl_Position=pos+vec4(basis[1]*pos.xy,0.);}"#,
        r#"#version 330
        #extension GL_ARB_explicit_uniform_location : require
        #if !defined(GL_ARB_explicit_uniform_location)
        #error missing extension
        #endif
        uniform vec4 tint;
        uniform vec4 automatic;
        layout(location=0) out vec4 paint;
        void main(){paint=tint+automatic;}"#,
    );
    assert_eq!(p.query(id, false, 0x8b82), Ok(1));
    assert_eq!(p.query(id, false, 0x8b86), Ok(3));
    assert_eq!(p.location(id, "pos", false), Ok(0));
    assert_eq!(p.fragment_location(id, "paint"), Ok(0));
    assert_eq!(p.location(id, "reserved", true), Ok(-1));
    assert_eq!(p.location(id, "automatic", true), Ok(3));
    assert_eq!(p.location(id, "tint", true), Ok(17));
    assert_eq!(p.location(id, "basis", true), Ok(4094));
    assert_eq!(p.location(id, "basis[1]", true), Ok(4095));
    assert_eq!(p.location(id, "basis[2]", true), Ok(-1));
    assert_eq!(p.uniform_index(id, "reserved"), Ok(u32::MAX));
    let index = p.uniform_index(id, "basis").unwrap();
    assert_eq!(p.variable(id, index, true), Ok(("basis[0]", 2, 0x8b65)));
    p.program_uniform(id, 4094, 2, 0x8b65, false, |i| (i + 1) as f32)
        .unwrap();
    let mut data = [0.; 6];
    p.read_uniform(id, 4095, Some(24), |i, v| data[i] = v)
        .unwrap();
    assert_eq!(data, [7., 8., 9., 10., 11., 12.]);
    p.select(id).unwrap();
    for loc in 0..3 {
        p.uniform(loc, 1, 0x8b52, false, |_| panic!()).unwrap();
        p.program_uniform(id, loc, 1, 0x8b52, false, |_| panic!())
            .unwrap();
        assert_eq!(
            p.read_uniform(id, loc, None, |_, _| panic!()),
            Err(INVALID_OPERATION)
        );
    }
    for loc in [-2, 4, 4096] {
        assert_eq!(
            p.uniform(loc, 1, 0x8b52, false, |_| panic!()),
            Err(INVALID_OPERATION)
        );
    }
    p.link(id).unwrap();
    p.read_uniform(id, 4095, None, |i, v| data[i] = v).unwrap();
    assert_eq!(data, [0.; 6]);
}

#[test]
fn uniform_locations_and_texture_units_are_independent() {
    let mut p = Programs::default();
    let id = link(
        &mut p,
        r#"#version 430
        layout(location=40) uniform sampler2D s[2];
        layout(location=5) uniform vec4 sharedColor;
        void main(){gl_Position=sharedColor;}"#,
        r#"#version 430
        layout(binding=9,location=40) uniform sampler2D s[2];
        layout(location=5) uniform vec4 sharedColor;
        uniform vec4 simple;
        layout(location=3) uniform float boundary;
        uniform vec4 array[3];
        out vec4 c;
        void main(){c=sharedColor+simple+array[2]*boundary; if(boundary>0.) c=texture(s[1],vec2(.5));}"#,
    );
    p.select(id).unwrap();
    assert_eq!(p.location(id, "s[1]", true), Ok(41));
    assert_eq!(p.location(id, "array[2]", true), Ok(2));
    assert_eq!(p.location(id, "simple", true), Ok(4));
    p.read_uniform(id, 41, None, |_, v| assert_eq!(v, 10.))
        .unwrap();
    p.uniform(41, 1, 0x1404, false, |_| 3.).unwrap();
    p.read_uniform(id, 41, None, |_, v| assert_eq!(v, 3.))
        .unwrap();
    p.uniform(5, 1, 0x8b52, false, |i| i as f32).unwrap();
    let exe = p.active().unwrap();
    let (c, _) = target();
    let v = exe
        .vertex(
            (&c.textures, &c.buffers),
            0,
            0,
            Default::default(),
            |_| panic!(),
        )
        .unwrap();
    let (color, _) = exe
        .fragment((&c.textures, &c.buffers), [0.; 4], true, None, |_| panic!())
        .unwrap();
    assert_eq!(v.p, [0., 1., 2., 3.]);
    assert_eq!(color, v.p);
}

#[test]
fn uniform_collisions_include_inactive_elements_in_both_stages() {
    let mut p = Programs::default();
    let vs = "#version 430\nlayout(location=1) uniform vec4 a[2]; void main(){gl_Position=a[0];}";
    for decl in [
        "layout(location=2) uniform vec4 unused;",
        "layout(location=0) uniform mat4 reserved[2];",
        "layout(location=3) uniform vec4 a[2];",
        "layout(location=1) uniform vec4 a;",
        "layout(location=1) uniform vec2 a[2];",
        "layout(location=17) uniform float x,y;",
    ] {
        let fs = alloc::format!("#version 430\n{decl} void main(){{}}");
        let id = link(&mut p, vs, &fs);
        assert_eq!(p.query(id, false, 0x8b82), Ok(0), "{decl}");
        assert!(!p.text(id, false, false).unwrap().is_empty());
        assert_eq!(p.select(id), Err(INVALID_OPERATION));
    }
    let id = link(
        &mut p,
        VS,
        r#"#version 430
        layout(location=0) uniform float r0[1024];
        layout(location=1024) uniform float r1[1024];
        layout(location=2048) uniform float r2[1024];
        layout(location=3072) uniform float r3[1024];
        uniform vec4 extra;
        out vec4 color;
        void main(){color=extra;}"#,
    );
    assert_eq!(p.query(id, false, 0x8b82), Ok(0));
}
