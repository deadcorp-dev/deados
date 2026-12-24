use super::{link, stage, target};
use crate::{Command::*, INVALID_OPERATION, INVALID_VALUE, Programs};

const VS: &str = "#version 420\nin vec4 pos;void main(){gl_Position=pos;}";
const FS: &str = "#version 420\nout vec4 color;void main(){color=vec4(1.);}";

fn unit(p: &mut Programs, id: u32, name: &str) -> i32 {
    let loc = p.location(id, name, true).unwrap();
    let mut value = -1.;
    p.read_uniform(id, loc, Some(4), |i, v| {
        assert_eq!(i, 0);
        value = v;
    })
    .unwrap();
    value as i32
}

fn binding(p: &mut Programs, id: u32, name: &str) -> i32 {
    let block = p.block_index(id, name).unwrap();
    let mut value = -1;
    p.block_info(id, block, 0x8a3f, |_, v| value = v).unwrap();
    value
}

#[test]
fn resource_bindings_require_a_supported_version_type_and_range() {
    let mut p = Programs::default();
    let shader = p.create(Some(0x8b30)).unwrap();
    for declaration in [
        "#version 410\nlayout(binding=1) uniform sampler2D s;",
        "#version 330\n#extension GL_ARB_shading_language_420pack : enable\n#extension all : disable\nlayout(binding=1) uniform sampler2D s;",
        "#version 120\n#extension GL_ARB_shading_language_420pack : enable\nlayout(binding=1) uniform sampler2D s;",
        "#version 420 es\n",
        "#version 420\nlayout(binding=1) uniform;",
        "#version 420\nuniform B {layout(binding=1) float x;};",
        "#version 420\nlayout(binding=1) uniform vec4 x;",
        "#version 420\nlayout(std140,binding=1) uniform sampler2D s;",
        "#version 420\nlayout(binding=-1) uniform sampler2D s;",
        "#version 420\nlayout(binding=1.5) uniform sampler2D s;",
        "#version 420\nlayout(binding=0xffffffff) uniform sampler2D s[2];",
        "#version 420\nlayout(binding=16) uniform sampler2D s;",
        "#version 420\nlayout(binding=15) uniform sampler2DShadow s[2];",
        "#version 420\nlayout(binding=24) uniform B {vec4 v;};",
        "#version 420\nlayout(binding=23) uniform B {vec4 v;} b[2];",
        "#version 420\nuniform B {vec4 v;} b[12]; uniform Extra {float f;};",
        "#version 420\nuniform B {vec4 v;} b; uniform vec2 b;",
        "#version 420\nuniform B {vec4 v;} b; uniform C {vec4 x;} b;",
        "#version 420\nuniform B {vec4 v;} b[2]; void bad(){vec4 c=b[2].v;}",
        "#version 420\nuniform B {vec4 v;} b[2]; void bad(){vec4 c=b[1.].v;}",
        "#version 420\nuniform B {vec4 v;} b; void bad(){vec4 c=v;}",
        "#version 420\nuniform B {vec4 v;} b; void bad(){b.v=vec4(1.);}",
    ] {
        p.source(
            shader,
            alloc::format!("{declaration}void main(){{}}").into_bytes(),
        )
        .unwrap();
        p.compile(shader).unwrap();
        assert_eq!(p.query(shader, true, 0x8b81), Ok(0), "{declaration}");
        assert!(!p.text(shader, true, false).unwrap().is_empty());
    }
}

#[test]
fn last_binding_wins_and_arrays_fit_the_highest_slots() {
    let mut p = Programs::default();
    let id = link(
        &mut p,
        VS,
        r#"#version 420 compatibility
        layout(std140, row_major) uniform;
        layout(binding=1) uniform layout(binding=0xE) sampler2D s[2];
        layout(binding=2,binding=22) uniform B {vec4 v;} b[2];
        out vec4 paint;
        void main(){paint=texture(s[1],vec2(.5))*b[0].v*b[1].v;}"#,
    );
    assert_eq!(unit(&mut p, id, "s[0]"), 14);
    assert_eq!(unit(&mut p, id, "s[1]"), 15);
    assert_eq!(binding(&mut p, id, "B"), 22);
    assert_eq!(binding(&mut p, id, "B[1]"), 23);
    assert_eq!(p.block_index(id, "B[2]"), Ok(u32::MAX));
    let zero = p.block_index(id, "B[0]").unwrap();
    let one = p.block_index(id, "B[1]").unwrap();
    assert_eq!(p.block_name(id, one), Ok("B[1]"));
    assert_eq!(p.query(id, false, 0x8b86), Ok(2));
    let member = p.uniform_index(id, "B.v").unwrap();
    assert_eq!(p.uniform_info(id, member, 0x8a3a), Ok(zero as i32));
    assert_eq!(p.uniform_index(id, "b.v"), Ok(u32::MAX));
    assert_eq!(p.uniform_index(id, "B[0].v"), Ok(u32::MAX));
    for index in [zero, one] {
        p.block_info(id, index, 0x8a43, |i, v| {
            assert_eq!((i, v), (0, member as i32))
        })
        .unwrap();
    }
    p.bind_block(id, one, 4).unwrap();
    assert_eq!(binding(&mut p, id, "B[0]"), 22);
    assert_eq!(binding(&mut p, id, "B[1]"), 4);
    p.link(id).unwrap();
    assert_eq!(binding(&mut p, id, "B[1]"), 23);
}

#[test]
fn sampler_initializers_belong_to_the_linked_program() {
    let mut p = Programs::default();
    let f = stage(
        &mut p,
        0x8b30,
        r#"#version 330
        #extension GL_ARB_shading_language_420pack : require
        uniform sampler2D s[2];
        out vec4 c;
        void main(){c=texture(s[1],vec2(.5));}"#,
    );
    let mut ids = [0; 2];
    for (i, id) in ids.iter_mut().enumerate() {
        // Only the fragment shader reads this sampler. The declaration
        // in the vertex shader still fixes the initial texture unit.
        let v = stage(
            &mut p,
            0x8b31,
            &alloc::format!(
                "#version 420\nlayout(binding={}) uniform sampler2D s[2];void main(){{gl_Position=vec4(1.);}}",
                i + 3
            ),
        );
        *id = p.create(None).unwrap();
        p.attach(*id, v, true).unwrap();
        p.attach(*id, f, true).unwrap();
        p.delete(v, true).unwrap();
        p.link(*id).unwrap();
    }
    let [a, b] = ids;
    p.delete(f, true).unwrap();
    p.select(a).unwrap();
    assert_eq!(unit(&mut p, a, "s[1]"), 4);
    assert_eq!(unit(&mut p, b, "s[1]"), 5);
    let loc = p.location(b, "s", true).unwrap();
    p.program_uniform(b, loc, 2, 0x1404, false, |i| [1., 9.][i])
        .unwrap();
    assert_eq!(p.current_id(), a);
    assert_eq!(unit(&mut p, a, "s[1]"), 4);
    assert_eq!(unit(&mut p, b, "s[1]"), 9);
    for invalid in [-1., 16.] {
        assert_eq!(
            p.program_uniform(b, loc, 2, 0x1404, false, |i| [2., invalid][i]),
            Err(INVALID_VALUE)
        );
        assert_eq!(unit(&mut p, b, "s"), 1);
        assert_eq!(unit(&mut p, b, "s[1]"), 9);
    }
    assert_eq!(
        p.read_uniform(b, loc, Some(3), |_, _| panic!()),
        Err(INVALID_OPERATION)
    );
    assert_eq!(
        p.read_uniform(b, loc, Some(-1), |_, _| panic!()),
        Err(INVALID_VALUE)
    );
    assert_eq!(
        p.program_uniform(f, loc, 1, 0x1404, false, |_| panic!()),
        Err(INVALID_OPERATION)
    );
    assert_eq!(
        p.program_uniform(0, loc, 1, 0x1404, false, |_| panic!()),
        Err(INVALID_VALUE)
    );
    p.link(b).unwrap();
    assert_eq!(unit(&mut p, b, "s[1]"), 5);
}

#[test]
fn block_arrays_share_indices_but_load_each_instance_at_draw_time() {
    let (mut c, mut s) = target();
    let id = link(
        &mut c.programs,
        r#"#version 420
        layout(std140,binding=4) uniform Colors {vec4 color; float bias;} vertex[2];
        in vec4 pos;
        void main(){gl_Position=pos+vec4(vertex[0].bias);}"#,
        r#"#version 420
        layout(binding=4,std140) uniform Colors {vec4 color; float bias;} fragment[2];
        uniform int pick;
        out vec4 result;
        void main(){result=fragment[pick].color+vec4(fragment[1].bias);}"#,
    );
    c.programs.select(id).unwrap();
    let loc = c.programs.location(id, "pick", true).unwrap();
    for i in 0..2 {
        c.bind_buffer(0x8a11, i + 1);
        c.buffer_data(0x8a11, 32, 0x88e4, |b| {
            b.fill(0);
            let at = i as usize * 4;
            b[at..at + 4].copy_from_slice(&1f32.to_le_bytes());
        });
        c.bind_indexed_buffer(0x8a11, i + 4, i + 1, None);
    }
    for (pick, expected) in [(0., 0xff0000), (1., 0x00ff00), (0., 0xff0000)] {
        c.programs.uniform(loc, 1, 0x1404, false, |_| pick).unwrap();
        c.submit(&mut s, Begin(4));
        for pos in [[-1., -1., 0., 1.], [1., -1., 0., 1.], [0., 1., 0., 1.]] {
            c.submit(&mut s, Attribute(2, pos));
            c.submit(&mut s, Position(pos));
        }
        c.submit(&mut s, End);
        assert_eq!(c.take_error(), 0);
        assert_eq!(s.pixels()[8 * 16 + 8], expected);
    }
    c.delete_buffer(2);
    c.submit(&mut s, Begin(4));
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

#[test]
fn conflicting_bindings_and_instance_layouts_reject_the_link() {
    let mut p = Programs::default();
    let v = "#version 420\nlayout(binding=3) uniform B {vec4 c;} a[2]; void main(){gl_Position=a[0].c;}";
    for decl in [
        "layout(binding=4) uniform B {vec4 c;} b[2];",
        "layout(binding=3) uniform B {vec4 c;} b;",
        "layout(binding=3) uniform B {vec4 c;};",
        "layout(binding=3) uniform B {vec4 c;} b[1];",
    ] {
        let id = link(
            &mut p,
            v,
            &alloc::format!("#version 420\n{decl} void main(){{}}"),
        );
        assert_eq!(p.query(id, false, 0x8b82), Ok(0));
    }
    let id = link(
        &mut p,
        "#version 420\nlayout(binding=0) uniform sampler2D s;void main(){gl_Position=texture(s,vec2(.5));}",
        "#version 420\nlayout(binding=1) uniform sampler2D s;out vec4 c;void main(){c=texture(s,vec2(.5));}",
    );
    assert_eq!(p.query(id, false, 0x8b82), Ok(0));
    assert_eq!(
        p.program_uniform(id, 0, 1, 0x1404, false, |_| panic!()),
        Err(INVALID_OPERATION)
    );
    let ok = link(&mut p, VS, FS);
    assert_eq!(p.query(ok, false, 0x8b82), Ok(1));
}
