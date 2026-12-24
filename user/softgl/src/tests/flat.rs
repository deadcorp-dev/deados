use super::{shader::link, target};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

#[test]
fn clipped_strip_and_line_keep_original_provoking_words() {
    let (mut c, mut s) = target();
    let id = link(
        &mut c.programs,
        "#version 330 core\nin vec2 pos;
        flat out uvec4 data;flat out int tag[2];out float u;
        void main(){
            gl_Position=vec4(pos,0.,1.);
            data=uvec4(2139095041u,4294967295u,2147483648u,uint(gl_VertexID)+16777217u);
            tag[0]=-16777217;tag[1]=gl_VertexID;
            u=pos.x;
        }",
        "#version 330 core\nflat in uvec4 data;flat in int tag[2];in float u;out vec4 color;
        void main(){
            bool ok=data.xyz==uvec3(2139095041u,4294967295u,2147483648u);
            ok=ok && tag[0]==-16777217 && data.w==16777217u+uint(tag[1]);
            bool red=tag[1]==2 || tag[1]==5;
            color=ok ? vec4(float(red),float(!red),float(u>0.),1.) : vec4(0.);
        }",
    );
    c.programs.select(id).unwrap();
    let pos = [
        [-1f32, -1.],
        [1., -1.],
        [-1., 3.],
        [1., 3.],
        [-1., 0.],
        [3., 0.],
    ];
    c.attrib_pointer(2, 2, 0x1406, false, 0, pos.as_ptr().cast());
    c.enable_attrib(2, true);
    // SAFETY: the first four positions supply two triangles. Their last
    // vertices both lie above the top clip plane.
    unsafe { c.draw(&mut s, 5, 0, 4, None) };
    assert_eq!(s.rgba(1, 2), RED);
    // At x=14.5 the shared edge crosses y=3 in GL window coordinates.
    assert_eq!(s.rgba(14, 1), [255, 0, 255, 255]);
    assert_eq!(s.rgba(14, 7), [0, 255, 255, 255]);
    // SAFETY: the last two positions form a line with a clipped end.
    unsafe { c.draw(&mut s, 1, 4, 2, None) };
    assert_eq!(s.rgba(14, 7), [255, 0, 255, 255]);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn flat_and_smooth_values_use_separate_interpolation_rules() {
    let (mut c, mut s) = target();
    let id = link(
        &mut c.programs,
        "#version 130\nin vec2 pos;flat out float flag;out float u;
        void main(){gl_Position=vec4(pos,0.,1.);flag=pos.y;u=pos.x;}",
        "#version 130\nflat in float flag;in float u;out vec4 color;
        void main(){color=vec4(float(u<0.),float(u>=0.),abs(dFdx(flag))+abs(flag-3.),1.);}",
    );
    c.programs.select(id).unwrap();
    let pos = [[-1f32, -1.], [3., -1.], [-1., 3.]];
    c.attrib_pointer(2, 2, 0x1406, false, 0, pos.as_ptr().cast());
    c.enable_attrib(2, true);
    // SAFETY: pos contains three tightly packed vec2 values.
    unsafe { c.draw(&mut s, 4, 0, 3, None) };
    assert_eq!(s.rgba(1, 2), RED);
    assert_eq!(s.rgba(14, 2), GREEN);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn flat_inputs_require_valid_declarations_and_matching_outputs() {
    let (mut c, _) = target();
    let p = &mut c.programs;
    for (stage, src) in [
        (
            0x8b30,
            "#version 130\nin uint x;out vec4 c;void main(){c=vec4(x);}",
        ),
        (0x8b30, "#version 130\nflat in int x;void main(){x=2;}"),
        (
            0x8b31,
            "#version 130\nflat in ivec2 x;void main(){gl_Position=vec4(x,x);}",
        ),
        (0x8b31, "#version 120\nflat varying int x;void main(){x=2;}"),
        (0x8b31, "#version 130\nout int x;void main(){x=2;}"),
    ] {
        let id = p.create(Some(stage)).unwrap();
        p.source(id, src.into()).unwrap();
        p.compile(id).unwrap();
        assert_eq!(p.query(id, true, 0x8b81), Ok(0), "{src}");
        p.delete(id, true).unwrap();
    }
    for (vs, fs) in [
        ("out float v;", "flat in float v;"),
        ("flat out float v;", "in float v;"),
        ("flat out uint v;", "flat in int v;"),
        ("flat out ivec2 v;", "flat in int v;"),
    ] {
        let id = link(
            p,
            &alloc::format!("#version 330 core\n{vs}void main(){{gl_Position=vec4(0.);}}"),
            &alloc::format!("#version 330 core\n{fs}out vec4 c;void main(){{c=vec4(v);}}"),
        );
        assert_eq!(p.query(id, false, 0x8b82), Ok(0), "{vs} {fs}");
        p.delete(id, false).unwrap();
    }
}

#[test]
fn flat_index_selects_one_live_texel_per_device_triangle() {
    use crate::{Vertex, shader::Special, texture::TEXTURE_BUFFER as TB};
    let (mut c, _) = target();
    c.bind_buffer(TB, 7);
    c.buffer_data(TB, 8, 0x88e4, |b| {
        b[..4].copy_from_slice(&0x80000001u32.to_ne_bytes());
        b[4..].copy_from_slice(&0x80000002u32.to_ne_bytes());
    });
    c.bind_texture(TB, 8);
    c.texture_buffer(TB, 0x8236, 7, None);
    let id = link(
        &mut c.programs,
        "#version 330 core\nflat out int index;
        void main(){gl_Position=vec4(0.);index=gl_VertexID;}",
        "#version 330 core\nflat in int index;uniform usamplerBuffer b;out vec4 color;
        void main(){
            uint word=texelFetch(b,index).x;
            color=vec4(float(word==2147483649u),float(word==2147483650u),0.,1.);
        }",
    );
    c.programs.select(id).unwrap();
    let e = c.programs.active().unwrap();
    let inputs = (&c.textures, &c.buffers);
    let mut tri = [Vertex::default(); 3];
    for (index, expected) in [(1, [0., 1., 0., 1.]), (0, [1., 0., 0., 1.])] {
        let source = e
            .vertex(inputs, index, 0, Default::default(), |_| None)
            .unwrap();
        e.apply_flat(&mut tri, &source);
        let Some(Special::Draw(draw)) = e.specialize(inputs, &tri, true, 0) else {
            panic!("expected a device draw")
        };
        assert_eq!(draw.colors, [expected; 3]);
    }
}
