use super::{Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, shader::link};
use crate::{Texture::Named, texture::TEXTURE_BUFFER as TB};

const RGBA8: u32 = 0x8058;
const WIDTH: u32 = 0x1000;
const STORE: u32 = 0x8c2d;
const OFFSET: u32 = 0x919d;
const SIZE: u32 = 0x919e;

fn context() -> Context {
    let mut c = Context::new(1, 1);
    c.bind_buffer(TB, 7);
    c.buffer_data(TB, 32, 0x88e4, |b| b.fill(255));
    c.bind_texture(TB, 9);
    c
}

#[test]
fn view_replacement_validates_before_releasing_the_previous_store() {
    let mut c = context();
    c.texture_buffer(TB, RGBA8, 7, Some((16, 15)));
    assert_eq!(c.texture_level(TB, 0, WIDTH), Some(3));
    assert_eq!(c.texture_level(Named(9), 0, SIZE), Some(15));
    assert_eq!(c.texture_level(TB, 0, OFFSET), Some(16));
    assert_eq!(c.texture_level(TB, 0, 0x8c10), Some(0x8c17));
    assert_eq!(c.take_error(), 0);
    for range in [
        (-16, 4),
        (1, 4),
        (0, 0),
        (0, -1),
        (16, 17),
        (16, isize::MAX),
    ] {
        c.texture_buffer(Named(9), 0x8229, 7, Some(range));
        assert_eq!(c.take_error(), INVALID_VALUE);
        assert_eq!(c.texture_level(TB, 0, WIDTH), Some(3));
    }
    let mut reserved = 0;
    c.gen_buffers(1, |_, id| reserved = id);
    c.texture_buffer(TB, RGBA8, reserved, None);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.delete_buffer(reserved);
    c.texture_buffer(TB, 0x8051, 7, None);
    assert_eq!(c.take_error(), INVALID_ENUM);
    c.bind_texture(0xde1, 8);
    c.texture_buffer(Named(8), RGBA8, 7, None);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.texture_buffer(0xde1, RGBA8, 7, None);
    assert_eq!(c.take_error(), INVALID_ENUM);
    c.texture_storage(Named(9), 1, RGBA8, [1, 1]);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(c.texture_level(TB, 1, WIDTH), None);
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert_eq!(c.texture_level(TB, 0, STORE), Some(7));
    assert_eq!(
        c.textures.buffer_fetch(&c.buffers, 0, 2, 0x1406),
        Some([1.; 4])
    );
    for index in [-1, 3, i32::MAX] {
        assert_eq!(c.textures.buffer_fetch(&c.buffers, 0, index, 0x1406), None);
    }
    c.texture_buffer(TB, RGBA8, 0, Some((-16, -1)));
    for key in [STORE, OFFSET, SIZE, WIDTH] {
        assert_eq!(c.texture_level(TB, 0, key), Some(0));
    }
    assert_eq!(c.take_error(), 0);
}

#[test]
fn live_views_follow_updates_without_following_reused_names() {
    let mut c = context();
    c.texture_buffer(TB, RGBA8, 7, None);
    c.bind_texture(TB, 10);
    c.texture_buffer(TB, RGBA8, 7, Some((16, 4)));
    c.bind_texture_unit(1, 9);
    c.buffer_sub_data(TB, 16, 4, |b| b.copy_from_slice(&[0, 255, 0, 255]));
    for (unit, index) in [(0, 0), (1, 4)] {
        assert_eq!(
            c.textures.buffer_fetch(&c.buffers, unit, index, 0x1406),
            Some([0., 1., 0., 1.])
        );
    }
    c.buffer_data(TB, 4, 0x88e4, |b| b.copy_from_slice(&[255, 0, 0, 255]));
    assert_eq!(c.textures.buffer_fetch(&c.buffers, 0, 0, 0x1406), None);
    assert_eq!(c.texture_level(Named(9), 0, WIDTH), Some(1));
    c.delete_buffer(7);
    assert_eq!(c.query(TB).unwrap().0[0], 0);
    assert!(!c.is_buffer(7));
    c.bind_buffer(TB, 7);
    c.buffer_data(TB, 16, 0x88e4, |b| b.fill(0));
    assert_eq!(
        c.textures.buffer_fetch(&c.buffers, 1, 0, 0x1406),
        Some([1., 0., 0., 1.])
    );
    c.delete_buffer(7);
    c.delete_texture(10);
    assert!(!c.buffers.shareable_empty());
    c.delete_texture(9);
    assert!(c.buffers.shareable_empty());
    assert_eq!(c.take_error(), 0);
}

#[test]
fn parked_texture_and_default_views_retain_only_their_own_generation() {
    let mut a = context();
    let mut b = Context::new(1, 1);
    a.texture_buffer(TB, RGBA8, 7, None);
    a.active_texture(0x84cf);
    a.texture_buffer(TB, 0x8229, 7, None);
    a.bind_buffer(TB, 0);
    // SAFETY: exactly one context owns and uses the tables at each step.
    unsafe { a.transfer_shared(&mut b, false) };
    b.delete_texture(9);
    b.delete_buffer(7);
    b.bind_buffer(TB, 7);
    b.buffer_data(TB, 4, 0x88e4, |v| v.fill(0));
    b.bind_texture(TB, 9);
    b.texture_buffer(TB, RGBA8, 7, None);
    unsafe { b.transfer_shared(&mut a, false) };
    assert_eq!(a.textures.buffer_size(&a.buffers, 15), 32);
    assert_eq!(
        a.textures.buffer_fetch(&a.buffers, 0, 0, 0x1406),
        Some([1.; 4])
    );
    a.bind_texture_unit(0, 0);
    assert_eq!(a.textures.buffer_size(&a.buffers, 0), 32);
    unsafe { a.transfer_shared(&mut b, true) };
    assert_eq!(
        b.textures.buffer_fetch(&b.buffers, 0, 0, 0x1406),
        Some([0.; 4])
    );
    b.delete_texture(9);
    b.delete_buffer(7);
    assert!(b.buffers.shareable_empty());
    assert_eq!(b.take_error(), 0);
}

#[test]
fn formats_select_component_width_numeric_conversion_and_missing_channels() {
    let mut c = context();
    // Every format from table 8.16, grouped by the scalar representation.
    for (bits, ty, formats) in [
        (8, 0x8c17, [0x8229, 0x822b, 0, 0x8058]),
        (16, 0x8c17, [0x822a, 0x822c, 0, 0x805b]),
        (16, 0x1406, [0x822d, 0x822f, 0, 0x881a]),
        (32, 0x1406, [0x822e, 0x8230, 0x8815, 0x8814]),
        (8, 0x1404, [0x8231, 0x8237, 0, 0x8d8e]),
        (8, 0x1405, [0x8232, 0x8238, 0, 0x8d7c]),
        (16, 0x1404, [0x8233, 0x8239, 0, 0x8d88]),
        (16, 0x1405, [0x8234, 0x823a, 0, 0x8d76]),
        (32, 0x1404, [0x8235, 0x823b, 0x8d83, 0x8d82]),
        (32, 0x1405, [0x8236, 0x823c, 0x8d71, 0x8d70]),
    ] {
        let (raw, value) = match (bits, ty) {
            (16, 0x1406) => (0xc100u32, -2.5),
            (32, 0x1406) => (2.5f32.to_bits(), 2.5),
            (8, 0x1404) => (0x80, f32::from_bits((-128i32) as u32)),
            (16, 0x1404) => (0x8001, f32::from_bits((-32767i32) as u32)),
            (32, 0x1404) => (0xfeffffff, f32::from_bits(0xfeffffff)),
            (8, 0x1405) => (245, f32::from_bits(245)),
            (16, 0x1405) => (0xffff, f32::from_bits(65535)),
            (32, 0x1405) => (0x7f800001, f32::from_bits(0x7f800001)),
            _ => (u32::MAX, 1.),
        };
        c.buffer_sub_data(TB, 0, 32, |b| {
            for dst in b.chunks_exact_mut(bits as usize / 8) {
                dst.copy_from_slice(&raw.to_ne_bytes()[..dst.len()]);
            }
        });
        for (i, format) in formats.into_iter().enumerate() {
            if format == 0 {
                continue;
            }
            c.texture_buffer(TB, format, 7, None);
            let one = if matches!(ty, 0x1404 | 0x1405) {
                1
            } else {
                1f32.to_bits()
            };
            let mut expected = [0, 0, 0, one];
            expected[..=i].fill(value.to_bits());
            let width = 32 * 8 / (bits * (i + 1) as i32);
            assert_eq!(c.texture_level(TB, 0, WIDTH), Some(width));
            assert_eq!(c.texture_level(TB, 0, 0x805c + i as u32), Some(bits));
            assert_eq!(c.texture_level(TB, 0, 0x8c10 + i as u32), Some(ty));
            let component = if ty == 0x8c17 { 0x1406 } else { ty as u32 };
            for other in [0x1404, 0x1405, 0x1406] {
                if other != component {
                    assert_eq!(c.textures.buffer_fetch(&c.buffers, 0, 0, other), None);
                }
            }
            assert_eq!(
                c.textures
                    .buffer_fetch(&c.buffers, 0, width - 1, component)
                    .map(|v| v.map(f32::to_bits)),
                Some(expected),
                "{format:#x}"
            );
            assert_eq!(c.take_error(), 0);
        }
    }
}

#[test]
fn buffer_sampler_types_units_and_shader_stages() {
    let mut c = context();
    c.texture_buffer(TB, 0x8d8e, 7, None);
    c.bind_texture(TB, 10);
    c.texture_buffer(TB, 0x8d7c, 7, Some((16, 4)));
    c.bind_texture_unit(1, 10);
    c.bind_texture_unit(0, 9);
    let p = &mut c.programs;
    let id = link(
        p,
        "#version 140\nuniform isamplerBuffer a;void main(){ivec4 x=texelFetch(a,gl_VertexID);gl_Position=vec4(x);}",
        "#version 140\nuniform usamplerBuffer b;out vec4 color;void main(){uvec4 x=texelFetch(b,textureSize(b)-1);color=vec4(x);}",
    );
    p.select(id).unwrap();
    assert!(!p.active().unwrap().valid());
    let loc = p.location(id, "b", true).unwrap();
    assert_eq!(
        p.uniform(loc, 1, 0x1406, false, |_| 1.),
        Err(INVALID_OPERATION)
    );
    p.uniform(loc, 1, 0x1404, false, |_| 1.).unwrap();
    let exe = p.active().unwrap();
    assert!(exe.valid());
    let inputs = (&c.textures, &c.buffers);
    let v = exe
        .vertex(inputs, 2, 0, Default::default(), |_| None)
        .unwrap();
    assert_eq!(v.p, [-1.; 4]);
    let frag = exe.fragment(inputs, [0.; 4], true, None, |_| Default::default());
    assert_eq!(frag, Some(([255.; 4], 0.)));
}

#[test]
fn buffer_samplers_require_glsl_140_integer_coordinates_and_no_lod() {
    let mut c = context();
    let p = &mut c.programs;
    for (version, expr) in [
        ("130", "texelFetch(a,0)"),
        ("140", "texelFetch(a,0.0)"),
        ("140", "texelFetch(a,0,0)"),
        ("140", "texture(a,0.0)"),
        ("140", "vec4(textureSize(a,0))"),
    ] {
        let id = p.create(Some(0x8b30)).unwrap();
        p.source(
            id,
            alloc::format!(
                "#version {version}\nuniform samplerBuffer a;out vec4 c;void main(){{c={expr};}}"
            )
            .into_bytes(),
        )
        .unwrap();
        p.compile(id).unwrap();
        assert_eq!(p.query(id, true, 0x8b81), Ok(0), "{version}: {expr}");
    }
}

#[test]
fn device_colors_capture_one_address_and_defer_varying_reads() {
    use crate::{Vertex, shader::Special};
    let mut c = context();
    c.texture_buffer(TB, RGBA8, 7, Some((16, 8)));
    let id = link(
        &mut c.programs,
        "#version 330 core\nvoid main(){gl_Position=vec4(0.);}",
        "#version 330 core\nuniform samplerBuffer records;out vec4 color;
        void main(){color=texelFetch(records,textureSize(records)-1);}",
    );
    c.programs.select(id).unwrap();
    let tri = [Vertex::default(); 3];
    let draw = |c: &Context| {
        let exe = c.programs.active().unwrap();
        let Some(Special::Draw(draw)) = exe.specialize((&c.textures, &c.buffers), &tri, true, 0)
        else {
            panic!("constant buffer index should lower to device colors")
        };
        assert!(draw.texture.is_none());
        draw.colors
    };
    let before = draw(&c);
    c.buffer_sub_data(TB, 20, 4, |b| b.copy_from_slice(&[0, 255, 0, 255]));
    assert_eq!(draw(&c), [[0., 1., 0., 1.]; 3]);
    assert_eq!(before, [[1.; 4]; 3]);
    let id = link(
        &mut c.programs,
        "#version 330 core\nvoid main(){gl_Position=vec4(0.);}",
        "#version 330 core\nuniform samplerBuffer records;out vec4 color;
        void main(){color=texelFetch(records,int(gl_FragCoord.x));}",
    );
    c.programs.select(id).unwrap();
    let exe = c.programs.active().unwrap();
    let inputs = (&c.textures, &c.buffers);
    assert!(exe.specialize(inputs, &tri, true, 0).is_none());
    for (x, color) in [(0.5, [1.; 4]), (1.5, [0., 1., 0., 1.])] {
        let out = exe.fragment(inputs, [x, 0.5, 0., 1.], true, None, |_| Default::default());
        assert_eq!(out, Some((color, 0.)));
    }
}

#[test]
fn device_colors_use_numeric_unsigned_texels() {
    use crate::{Vertex, shader::Special};
    let mut c = context();
    c.buffer_sub_data(TB, 4, 4, |v| v.copy_from_slice(&[0, 255, 0, 255]));
    c.texture_buffer(TB, 0x8d7c, 7, None);
    let id = link(
        &mut c.programs,
        "#version 330 core\nvoid main(){gl_Position=vec4(0.);}",
        "#version 330 core\nuniform usamplerBuffer records;out vec4 color;
        void main(){uvec4 v=texelFetch(records,1);color=vec4(v)/255.;}",
    );
    c.programs.select(id).unwrap();
    let exe = c.programs.active().unwrap();
    let Some(Special::Draw(draw)) =
        exe.specialize((&c.textures, &c.buffers), &[Vertex::default(); 3], true, 0)
    else {
        panic!("direct unsigned read and scale");
    };
    assert_eq!(draw.colors, [[0., 1., 0., 1.]; 3]);
}

#[test]
fn signed_and_unsigned_words_survive_both_stages_and_live_updates() {
    use crate::{Vertex, shader::Special};
    let mut c = context();
    c.texture_buffer(TB, 0x8d83, 7, Some((0, 12)));
    c.bind_texture(TB, 10);
    c.texture_buffer(TB, 0x8d70, 7, Some((16, 16)));
    c.bind_texture_unit(1, 10);
    c.bind_texture_unit(0, 9);
    let id = link(
        &mut c.programs,
        "#version 330 core\nuniform isamplerBuffer a;
        void main(){
            ivec4 x=texelFetch(a,gl_VertexID);
            gl_Position=vec4(float(x.x==-16777217),float(x.y==2147483647),
                             float(x.z==int(2147483648u)),float(x.w));
        }",
        "#version 330 core\nuniform usamplerBuffer b;out vec4 color;
        void main(){
            uvec4 v=texelFetch(b,textureSize(b)-1);
            color=vec4(float(v.x & 1u),float(v.y==2139095041u),
                       float(v.z==4286578688u),float(v.w==4294967295u));
        }",
    );
    c.programs.select(id).unwrap();
    let loc = c.programs.location(id, "b", true).unwrap();
    c.programs.uniform(loc, 1, 0x1404, false, |_| 1.).unwrap();
    let words = [
        (-16777217i32) as u32,
        i32::MAX as u32,
        i32::MIN as u32,
        0xdeadbeef,
        16777217,
        0x7f800001,
        0xff800000,
        u32::MAX,
    ];
    c.buffer_data(TB, 32, 0x88e4, |b| {
        for (dst, word) in b.chunks_exact_mut(4).zip(words) {
            dst.copy_from_slice(&word.to_ne_bytes());
        }
    });
    for low in [1, 0] {
        if low == 0 {
            c.buffer_sub_data(TB, 16, 1, |b| b[0] = 0);
            c.delete_buffer(7);
        }
        let e = c.programs.active().unwrap();
        let inputs = (&c.textures, &c.buffers);
        let expected = [low as f32, 1., 1., 1.];
        assert_eq!(
            e.vertex(inputs, 0, 0, Default::default(), |_| None)
                .unwrap()
                .p,
            [1.; 4]
        );
        assert_eq!(
            e.fragment(inputs, [0.; 4], true, None, |_| unreachable!()),
            Some((expected, 0.))
        );
        let Some(Special::Draw(draw)) = e.specialize(inputs, &[Vertex::default(); 3], true, 0)
        else {
            panic!("expected device colors")
        };
        assert_eq!(draw.colors, [expected; 3]);
    }
    c.delete_texture(9);
    c.delete_texture(10);
    assert!(c.buffers.shareable_empty());
    assert_eq!(c.take_error(), 0);
}

#[test]
fn integer_texels_at_varying_addresses_stay_per_fragment() {
    let mut c = context();
    c.buffer_sub_data(TB, 16, 8, |b| {
        b[..4].copy_from_slice(&0x80000001u32.to_ne_bytes());
        b[4..].copy_from_slice(&0x80000002u32.to_ne_bytes());
    });
    c.texture_buffer(TB, 0x8236, 7, Some((16, 8)));
    let id = link(
        &mut c.programs,
        "#version 330 core\nvoid main(){gl_Position=vec4(0.);}",
        "#version 330 core\nuniform usamplerBuffer b;out vec4 color;
        void main(){uvec4 v=texelFetch(b,int(gl_FragCoord.x));color=vec4(v & 3u);}",
    );
    c.programs.select(id).unwrap();
    let e = c.programs.active().unwrap();
    let inputs = (&c.textures, &c.buffers);
    assert!(
        e.specialize(inputs, &[crate::Vertex::default(); 3], true, 0)
            .is_none()
    );
    for (x, v) in [(0.5, 1.), (1.5, 2.)] {
        assert_eq!(
            e.fragment(inputs, [x, 0., 0., 1.], true, None, |_| unreachable!()),
            Some(([v, 0., 0., 1.], 0.))
        );
    }
}
