use super::target;
use crate::{INVALID_OPERATION, INVALID_VALUE, Programs};

fn stage(p: &mut Programs, t: u32, src: &str) -> u32 {
    let id = p.create(Some(t)).unwrap();
    p.source(id, src.into()).unwrap();
    p.compile(id).unwrap();
    assert_eq!(
        p.query(id, true, 0x8b81),
        Ok(1),
        "{:?}",
        core::str::from_utf8(p.text(id, true, false).unwrap())
    );
    id
}
pub(super) fn link(p: &mut Programs, v: &str, f: &str) -> u32 {
    let id = p.create(None).unwrap();
    for (t, s) in [(0x8b31, v), (0x8b30, f)] {
        let shader = stage(p, t, s);
        p.attach(id, shader, true).unwrap();
        p.delete(shader, true).unwrap();
    }
    p.bind_attrib(id, 2, "pos").unwrap();
    p.link(id).unwrap();
    id
}
mod bindings;
mod blocks;
mod locations;
mod matrices;

#[test]
fn pending_shader_is_visible_until_its_last_program_releases_it() {
    let mut p = Programs::default();
    let a = p.create(None).unwrap();
    let b = p.create(None).unwrap();
    let s = p.create(Some(0x8b31)).unwrap();
    assert_eq!(p.attached_shaders(a).unwrap(), &[] as &[u32]);
    assert_eq!(p.attached_shaders(s), Err(INVALID_OPERATION));
    p.attach(a, s, true).unwrap();
    p.attach(b, s, true).unwrap();
    p.delete(s, true).unwrap();
    assert_eq!(p.attached_shaders(a).unwrap(), &[s]);
    p.attach(a, s, false).unwrap();
    assert!(p.attached_shaders(a).unwrap().is_empty());
    assert_eq!(p.attached_shaders(b).unwrap(), &[s]);
    assert!(p.exists(s, true));
    p.delete(b, false).unwrap();
    assert_eq!(p.attached_shaders(b), Err(INVALID_VALUE));
    assert!(!p.exists(s, true));
}

#[test]
fn batch_depth_test_uses_the_attached_row_and_precision() {
    use crate::{Command::*, Context, Surface};
    let mut c = Context::new(8, 8);
    let mut s = Surface::default();
    assert!(s.resize(8, 8));
    let mut f = 0;
    c.gen_framebuffers(1, |_, name| f = name);
    c.bind_framebuffer(0x8d40, f);
    for (point, format) in [(0x8ce0, 0x8058), (0x8d00, 0x81a5)] {
        let mut r = 0;
        c.gen_renderbuffers(1, |_, name| r = name);
        c.bind_renderbuffer(0x8d41, r);
        c.renderbuffer_storage(0x8d41, format, 8, 8);
        c.framebuffer_renderbuffer(0x8d40, point, 0x8d41, r);
    }
    let id = link(
        &mut c.programs,
        "attribute vec3 pos; void main(){gl_Position=vec4(pos,1.0);}",
        "uniform vec4 tint; void main(){gl_FragColor=tint;}",
    );
    c.programs.select(id).unwrap();
    assert!(c.programs.active().unwrap().runner().is_some());
    let tint = c.programs.location(id, "tint", true).unwrap();
    c.submit(&mut s, Enable(0xb71, true));
    c.submit(&mut s, Clear(0x4100));
    c.enable_attrib(2, true);
    let mut draw = |top: f32, z: f32, color: [f32; 4]| {
        let quad = [-1., -1., z, 1., -1., z, 1., top, z, -1., top, z];
        c.attrib_pointer(2, 3, 0x1406, false, 0, quad.as_ptr().cast());
        c.programs
            .uniform(tint, 1, 0x8b52, false, |i| color[i])
            .unwrap();
        // SAFETY: quad supplies four tightly packed vec3 attributes.
        unsafe { c.draw(&mut s, 6, 0, 4, None) };
        assert_eq!(c.take_error(), 0);
    };
    draw(0., -0.5, [1., 0., 0., 1.]);
    draw(1., 0.5, [0., 1., 0., 1.]);
    // The third quad is slightly nearer in float but ties the first in D16.
    draw(0., -0.500001, [0., 0., 1., 1.]);
    c.read_surface(&mut s, |p| {
        assert_eq!(p.rgba(3, 6), [0, 255, 0, 255]);
        assert_eq!(p.rgba(3, 1), [255, 0, 0, 255]);
        assert!((p.depth_at(3, 1) - 0.25).abs() < 0.00001);
        assert!((p.depth_at(3, 6) - 0.75).abs() < 0.00001);
    });
}

#[test]
fn explicit_fetch_checks_sampler_types_and_reads_base_relative_levels() {
    let (mut c, mut s) = target();
    c.bind_texture(0xde1, 8);
    c.image(0xde1, 1, 0x8058, [4, 2], 0, |_, _| [255, 0, 0, 255]);
    c.image(0xde1, 2, 0x8058, [2, 1], 0, |x, _| {
        [0, 255 * x as u8, 0, 255]
    });
    c.parameter(0xde1, 0x813c, 1);
    c.parameter(0xde1, 0x813d, 2);
    c.active_texture(0x84c1);
    c.bind_texture(0x9100, 4);
    c.multisample_image(0x9100, 2, 0x8058, [3, 5], true);
    let p = &mut c.programs;
    let id = link(
        p,
        "#version 150\nvoid main(){gl_Position=vec4(0.);}",
        "#version 150 core\nuniform sampler2D a; uniform sampler2DMS b; uniform ivec2 offset;
         out vec4 result; void main(){
            ivec2 size=textureSize(b);
            ivec2 coords=ivec2(0.9,0.9)+offset;
            result=vec4(texelFetch(a,coords,1).g,float(textureSize(a,1).x),vec2(size));}",
    );
    p.select(id).unwrap();
    p.validate(id).unwrap();
    assert_eq!(p.query(id, false, 0x8b83), Ok(0));
    unsafe { c.draw(&mut s, 4, 0, 3, None) };
    assert_eq!(c.take_error(), INVALID_OPERATION);
    let p = &mut c.programs;
    let b = p.location(id, "b", true).unwrap();
    let offset = p.location(id, "offset", true).unwrap();
    p.uniform(b, 1, 0x1404, false, |_| 1.).unwrap();
    p.uniform(offset, 1, 0x8b53, false, |i| [1., 0.][i])
        .unwrap();
    p.validate(id).unwrap();
    assert_eq!(p.query(id, false, 0x8b83), Ok(1));
    let value =
        p.active()
            .unwrap()
            .fragment((&c.textures, &c.buffers), [0.; 4], true, None, |_| {
                Default::default()
            });
    assert_eq!(value, Some(([1., 2., 3., 5.], 0.)));
    assert!(c.textures.fetch_level(0, [0, 0], -1).is_none());
    assert!(c.textures.fetch_multisample(1, [0, 0], 2).is_none());
    assert!(c.textures.fetch_multisample(1, [-1, 0], 0).is_none());
    assert!(c.textures.fetch_multisample(1, [3, 0], 1).is_none());
}

#[test]
fn rectangle_pixel_coordinates_size_fetch_and_signature_checks() {
    let (mut c, _) = target();
    let rect = crate::texture::TEXTURE_RECTANGLE;
    c.bind_texture(rect, 9);
    c.image(rect, 0, 0x8058, [4, 2], 0, |x, y| {
        [255 * u8::from(x == 1), 255 * y as u8, 0, 255]
    });
    c.parameter(rect, 0x2800, 0x2600);
    c.parameter(rect, 0x2801, 0x2600);
    c.bind_texture(0xde1, 2);
    c.bind_texture(rect, 9);
    assert_eq!(c.texture_value(rect, 0x2801).unwrap().integers()[0], 0x2600);
    assert_eq!(c.take_error(), 0);
    let p = &mut c.programs;
    let id=link(p,"#version 140\nvoid main(){gl_Position=vec4(0.);}",
        "#version 140\nuniform sampler2DRect a; out vec4 result;
        void main(){result=vec4(texture(a,vec2(1.5,0.5)).r,texelFetch(a,ivec2(2,1)).g,vec2(textureSize(a)));}");
    p.select(id).unwrap();
    let value =
        p.active()
            .unwrap()
            .fragment((&c.textures, &c.buffers), [0.; 4], true, None, |_| {
                Default::default()
            });
    assert_eq!(value, Some(([1., 1., 4., 2.], 0.)));
    for (version, expr) in [
        (130, "texture(a,vec2(0.))"),
        (140, "texture(a,0.)"),
        (140, "texture2D(a,vec2(0.))"),
        (140, "texelFetch(a,ivec2(0),0)"),
        (140, "texelFetch(a,vec2(0.))"),
        (140, "vec4(textureSize(a,0),0.,1.)"),
    ] {
        let shader = p.create(Some(0x8b30)).unwrap();
        p.source(
            shader,
            alloc::format!(
                "#version {version}\nuniform sampler2DRect a;out vec4 c;void main(){{c={expr};}}"
            )
            .into_bytes(),
        )
        .unwrap();
        p.compile(shader).unwrap();
        assert_eq!(p.query(shader, true, 0x8b81), Ok(0), "{expr}");
    }
}

#[test]
fn rectangle_validation_and_parked_generation_on_last_unit() {
    let (mut a, mut window) = target();
    let rect = crate::texture::TEXTURE_RECTANGLE;
    a.active_texture(0x84cf);
    a.bind_texture(rect, 7);
    a.image(rect, 0, 0x8058, [2, 1], 0, |_, _| [255; 4]);
    assert_eq!(a.take_error(), 0);
    for (key, value) in [
        (0x2802, 0x2901),
        (0x2803, 0x8370),
        (0x8072, 0x2901),
        (0x2801, 0x2701),
        (0x813c, 1),
    ] {
        a.parameter(rect, key, value);
        assert_eq!(a.take_error(), crate::INVALID_ENUM);
    }
    a.texture_storage(rect, 2, 0x8058, [4, 4]);
    assert_eq!(a.take_error(), INVALID_OPERATION);
    a.generate_mipmap(&mut window, rect);
    assert_eq!(a.take_error(), crate::INVALID_ENUM);
    a.image(rect, 1, 0x8058, [1, 1], 0, |_, _| panic!());
    assert_eq!(a.take_error(), INVALID_VALUE);
    let mut b = crate::Context::new(1, 1);
    // SAFETY: only one context accesses the shared table at a time.
    unsafe { a.transfer_shared(&mut b, false) };
    b.delete_texture(7);
    b.bind_texture(rect, 7);
    b.image(rect, 0, 0x8058, [1, 1], 0, |_, _| [0; 4]);
    unsafe { b.transfer_shared(&mut a, false) };
    let unit = crate::texture::TextureUnit::rectangle(15);
    assert_eq!(a.textures.fetch_level(unit, [1, 0], 0), Some([1.; 4]));
    a.bind_texture_unit(15, 0);
    assert_eq!(a.textures.rect_binding(), 0);
    unsafe { a.transfer_shared(&mut b, true) };
    let unit = crate::texture::TextureUnit::rectangle(0);
    assert_eq!(b.textures.fetch_level(unit, [0, 0], 0), Some([0.; 4]));
    assert_eq!(b.take_error(), 0);
}

#[test]
fn line_sampler_versions_dimensions_and_base_relative_reads() {
    let (mut c, _) = target();
    let line = 0xde0;
    c.bind_texture(line, 8);
    c.image(line, 1, 0x8058, [4, 1], 0, |_, _| [255, 0, 0, 255]);
    c.image(line, 2, 0x8058, [2, 1], 0, |x, _| {
        [0, 255 * x as u8, 0, 255]
    });
    c.parameter(line, 0x813c, 1);
    c.parameter(line, 0x813d, 2);
    c.bind_texture(0xde1, 5);
    c.image(0xde1, 0, 0x8058, [1, 1], 0, |_, _| [0, 0, 255, 255]);
    let p = &mut c.programs;
    let legacy = link(
        p,
        "#version 120\nvoid main(){gl_Position=vec4(0.);}",
        "#version 120\nuniform sampler1D strip; void main(){gl_FragColor=texture1D(strip,0.5);}",
    );
    p.select(legacy).unwrap();
    let value =
        p.active()
            .unwrap()
            .fragment((&c.textures, &c.buffers), [0.; 4], true, None, |_| {
                Default::default()
            });
    assert_eq!(value, Some(([1., 0., 0., 1.], 0.)));
    let id = link(
        p,
        "#version 130\nvoid main(){gl_Position=vec4(0.);}",
        "#version 130\nuniform sampler1D a; uniform sampler2D b;
         out vec4 result; void main(){result=vec4(texelFetch(a,1,1).g,float(textureSize(a,1)),
            float(textureSize(a,0)),texture(b,vec2(0.)).b);}",
    );
    p.select(id).unwrap();
    p.validate(id).unwrap();
    assert_eq!(p.query(id, false, 0x8b83), Ok(0));
    let unit = p.location(id, "b", true).unwrap();
    p.uniform(unit, 1, 0x1404, false, |_| 3.).unwrap();
    c.bind_texture_unit(3, 5);
    let p = &mut c.programs;
    p.validate(id).unwrap();
    assert_eq!(p.query(id, false, 0x8b83), Ok(1));
    let value =
        p.active()
            .unwrap()
            .fragment((&c.textures, &c.buffers), [0.; 4], true, None, |_| {
                Default::default()
            });
    assert_eq!(value, Some(([1., 2., 4., 1.], 0.)));
    for expr in [
        "texture(a,vec2(0.))",
        "texture2D(a,vec2(0.))",
        "texelFetch(a,ivec2(0),0)",
        "texelFetch(a,0.0,0)",
        "vec4(textureSize(a))",
    ] {
        let shader = p.create(Some(0x8b30)).unwrap();
        p.source(
            shader,
            alloc::format!("#version 130\nuniform sampler1D a;out vec4 c;void main(){{c={expr};}}")
                .into_bytes(),
        )
        .unwrap();
        p.compile(shader).unwrap();
        assert_eq!(p.query(shader, true, 0x8b81), Ok(0), "{expr}");
    }
}

#[test]
fn sample_fetch_rejects_filtered_and_mistyped_operands() {
    let mut p = Programs::default();
    for (version, expr) in [
        ("140", "texelFetch(s, ivec2(0), 0)"),
        ("150", "texture(s, vec2(0.0))"),
        ("150", "texelFetch(s, vec2(0.0), 0)"),
        ("150", "texelFetch(s, ivec2(0), 0.0)"),
        ("150", "vec4(textureSize(s, 0))"),
        ("150", "texelFetch(s, ivec2(0))"),
    ] {
        let id = p.create(Some(0x8b30)).unwrap();
        p.source(
            id,
            alloc::format!(
                "#version {version}\nuniform sampler2DMS s;out vec4 c;void main(){{c={expr};}}"
            )
            .into_bytes(),
        )
        .unwrap();
        p.compile(id).unwrap();
        assert_eq!(p.query(id, true, 0x8b81), Ok(0), "{expr}");
    }
    stage(
        &mut p,
        0x8b30,
        "#version 140\n#extension GL_ARB_texture_multisample : require\nuniform sampler2DMS s;
        out vec4 c;void main(){c=texelFetch(s,ivec2(0),0);}",
    );
}

#[test]
fn shadow_lookups_check_sampler_type_version_and_projection() {
    let (mut c, _) = target();
    c.depth_image(0xde1, 0, 0x8cac, [2, 1], 0, |x, _| {
        if x == 0 { 0.25 } else { 0.75 }
    });
    c.parameter(0xde1, 0x2801, 0x2601);
    c.parameter(0xde1, 0x884c, 0x884e);
    let mut p = Programs::default();
    for source in [
        "#version 110\nuniform sampler2DShadow z;void main(){gl_FragColor=shadow2D(z,vec3(0.5,0.5,0.5));}",
        "#version 110\nuniform sampler2DShadow z;void main(){gl_FragColor=shadow2DProj(z,vec4(1.,1.,1.,2.));}",
    ] {
        let id = link(
            &mut p,
            "#version 110\nattribute vec2 pos;void main(){gl_Position=vec4(pos,0.,1.);}",
            source,
        );
        p.select(id).unwrap();
        let value =
            p.active()
                .unwrap()
                .fragment((&c.textures, &c.buffers), [0.; 4], true, None, |_| {
                    Default::default()
                });
        assert_eq!(value, Some(([0.5, 0.5, 0.5, 1.], 0.)));
    }
    let id = link(
        &mut p,
        "#version 140\nin vec2 pos;void main(){gl_Position=vec4(pos,0.,1.);}",
        "#version 140\nuniform sampler2DShadow z;out vec4 color;void main(){color=vec4(texture(z,vec3(0.5)),textureProj(z,vec4(1.,1.,1.,2.)),texture(z,vec3(0.25,0.5,0.5)),1.);}",
    );
    p.select(id).unwrap();
    let value =
        p.active()
            .unwrap()
            .fragment((&c.textures, &c.buffers), [0.; 4], true, None, |_| {
                Default::default()
            });
    assert_eq!(value, Some(([0.5, 0.5, 0., 1.], 0.)));
    for expr in [
        "shadow2D(z,vec2(0.))",
        "shadow2DProj(z,vec3(0.))",
        "texture2D(z,vec2(0.))",
        "texture(z,vec3(0.))",
    ] {
        let id = p.create(Some(0x8b30)).unwrap();
        p.source(
            id,
            alloc::format!(
                "#version 110\nuniform sampler2DShadow z;void main(){{gl_FragColor={expr};}}"
            )
            .into_bytes(),
        )
        .unwrap();
        p.compile(id).unwrap();
        assert_eq!(p.query(id, true, 0x8b81), Ok(0));
    }
}

#[test]
fn texture_readbacks_feed_the_fragment_program() {
    let mut p = Programs::default();
    let id = link(
        &mut p,
        "attribute vec2 pos; varying vec2 uv; void main(){uv=pos;gl_Position=vec4(pos,0.0,1.0);}",
        "uniform sampler2D a,b; varying vec2 uv; void main(){gl_FragColor=texture2D(a,uv)*0.5+texture2D(b,uv);}",
    );
    p.select(id).unwrap();
    let b = p.location(id, "b", true).unwrap();
    p.uniform(b, 1, 0x1404, false, |_| 3.).unwrap();
    let program = p.active().unwrap();
    let mut coverage = crate::CoverageSource::default().with_sampler(|_, _, src, out| {
        let color = src[0];
        out.fill(color);
        Some(crate::Coverage {
            sequence: if color == 0xffff0000 { 1 } else { 2 },
            rows: [1; 64],
        })
    });
    let tiles = coverage
        .sample_inputs(program.sample_inputs(), |source, (unit, k, _)| {
            assert_eq!(k, 0);
            assert!(unit == crate::texture::TextureUnit::from(unit.unit));
            let color = match unit.unit {
                0 => 0xffff0000,
                3 => 0x0000ff00,
                _ => panic!(),
            };
            source.sample([[0., 0.], [8., 0.], [0., 8.]], [[0.; 2]; 3], |_, _| color)
        })
        .unwrap();
    // With no texture objects bound, re-sampling would yield black.
    let color = program.fragment(
        (&Default::default(), &Default::default()),
        [0.; 4],
        true,
        Some((&tiles, 0, 0)),
        |_| Default::default(),
    );
    let color = color.map(|(rgba, _)| rgba);
    assert_eq!(color, Some([0.5, 1., 0., 0.5]));
    use core::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(3);
    let mut coverage = coverage.with_words(|base, ops, a, b, out| {
        assert_eq!(base, 0);
        assert_eq!(ops[..3], [[184, 0.5f32.to_bits()], [640, 0], [0; 2]]);
        for (i, dst) in out.iter_mut().enumerate() {
            *dst = (f32::from_bits(a[i]) * 0.5 + f32::from_bits(b.unwrap()[i])).to_bits();
        }
        Some(NEXT.fetch_add(1, Ordering::Relaxed))
    });
    let pixels = coverage
        .pixel_colors(Some(&tiles), || program.pixel_expression())
        .unwrap();
    assert_eq!(pixels.color(0, 0), color);
    assert_eq!(pixels.color(1, 0), None);
    assert_eq!(coverage.stats(), (6, 6));
}

#[test]
fn failure_logs_and_program_lifetime() {
    let mut p = Programs::default();
    let shader = p.create(Some(0x8b31)).unwrap();
    for src in [
        "void main(){gl_Position=;}",
        "void main(){gl_Position=vec4(0.0).xx;}",
        "#if 1\nvoid main(){}",
        "void main(){float a=unknown;}",
    ] {
        p.source(shader, src.into()).unwrap();
        p.compile(shader).unwrap();
        assert_eq!(p.query(shader, true, 0x8b81), Ok(0));
        assert!(!p.text(shader, true, false).unwrap().is_empty())
    }
    p.delete(shader, true).unwrap();
    assert_eq!(p.compile(shader), Err(INVALID_VALUE));
    let v = "varying vec3 c; void main(){c=vec3(0.0);gl_Position=vec4(1.0);}";
    let id = link(&mut p, v, "varying vec4 c; void main(){gl_FragColor=c;}");
    assert_eq!(p.query(id, false, 0x8b82), Ok(0));
    assert_eq!(p.select(id), Err(INVALID_OPERATION));
    p.delete(id, false).unwrap();
    let id = link(
        &mut p,
        v,
        "varying vec3 c; void main(){gl_FragColor=vec4(c,1.0);}",
    );
    p.select(id).unwrap();
    p.delete(id, false).unwrap();
    assert!(p.exists(id, false));
    p.select(0).unwrap();
    assert!(!p.exists(id, false))
}

#[test]
fn preprocessor_integer_conditions_and_transpose() {
    let (c, _) = target();
    let mut p = Programs::default();
    let id = link(
        &mut p,
        "#version 120\nattribute vec2 pos;void main(){gl_Position=vec4(pos,0.,1.);}",
        r#"#version 120
        #define TWO 2
        #if __VERSION__ == 120 && (1 << 3) == 8 && -TWO < 0 && 7 % 4 == 3 && (0x10 | 1) == 17 && UNDEFINED == 0
        #define PASS 1
        #elif 1
        #define PASS 0
        #endif
        #if __VERSION__ >= 130
        unknown
        #elif PASS * TWO == 2
        void main(){
            mat2 t = transpose(mat2(0.25, 0.5, 0.75, 1.0));
            mat3 u = transpose(mat3(1., 2., 3., 4., 5., 6., 7., 8., 9.));
            if (u[2].x != 3. || u[0].z != 7. || u[1].y != 5.) discard;
            gl_FragColor = vec4(t[0], t[1]);
        }
        #endif"#,
    );
    p.select(id).unwrap();
    let value =
        p.active()
            .unwrap()
            .fragment((&c.textures, &c.buffers), [0.; 4], true, None, |_| {
                Default::default()
            });
    assert_eq!(value, Some(([0.25, 0.75, 0.5, 1.], 0.)));
    let shader = p.create(Some(0x8b30)).unwrap();
    for src in [
        "#if 1 / 0\n#endif\nvoid main(){}",
        "#if 2 +\n#endif\nvoid main(){}",
        "#if 1 << 32\n#endif\nvoid main(){}",
        "#version 110\nvoid main(){gl_FragColor=vec4(transpose(mat2(1.))[0],0.,1.);}",
    ] {
        p.source(shader, src.into()).unwrap();
        p.compile(shader).unwrap();
        assert_eq!(p.query(shader, true, 0x8b81), Ok(0), "{src}");
    }
}

#[test]
fn program_draws_from_buffers_with_matrix_loop_and_two_samplers() {
    let (mut c, mut s) = target();
    let id = link(
        &mut c.programs,
        r#"#version 120
        attribute vec2 pos;
        uniform mat4 transform;
        varying vec2 uv;
        void main(){gl_Position=transform*vec4(pos,0.0,1.0); uv=pos;}"#,
        r#"#version 120
        #define STEPS 2
        #define LERP(a,b,t) mix(a,b,t)
        #if defined(STEPS) && !defined(OFF)
        uniform sampler2D a,b;
        uniform float weights[STEPS];
        varying vec2 uv;
        float sum(){float total=0.0;for(int i=0;i<STEPS;++i){total+=weights[i];}return total;}
        void main(){
            if(uv.x<0.0)discard;
            gl_FragColor=LERP(texture2D(a,uv),texture2D(b,uv),sum());
        }
        #else
        unknown
        #endif"#,
    );
    let p = &mut c.programs;
    p.select(id).unwrap();
    assert_eq!(p.location(id, "pos", false), Ok(2));
    // A branch and discard precede both reads. Keep those reads in the VM.
    assert!(p.active().unwrap().sample_inputs().next().is_none());
    assert!(p.active().unwrap().pixel_expression().is_none());
    assert_eq!(p.location(id, "weights[2]", true), Ok(-1));
    let matrix = p.location(id, "transform", true).unwrap();
    let weights = p.location(id, "weights", true).unwrap();
    let b = p.location(id, "b", true).unwrap();
    p.uniform(
        matrix,
        1,
        0x8b5c,
        false,
        |i| if i % 5 == 0 { 1. } else { 0. },
    )
    .unwrap();
    p.uniform(weights, 2, 0x1406, false, |_| 0.125).unwrap();
    p.uniform(b, 1, 0x1404, false, |_| 3.).unwrap();
    assert_eq!(
        p.uniform(b, 1, 0x1406, false, |_| 0.),
        Err(INVALID_OPERATION)
    );
    for (unit, name, color) in [(0, 9, [255, 0, 0, 255]), (3, 2, [0, 0, 255, 255])] {
        c.active_texture(0x84c0 + unit);
        c.bind_texture(0xde1, name);
        c.parameter(0xde1, 0x2801, 0x2600);
        c.image(0xde1, 0, 4, [3, 2], 0, |_, _| color)
    }
    let verts = [-1f32, -1., 3., -1., -1., 3.];
    c.bind_buffer(0x8892, 1);
    c.buffer_data(0x8892, 24, 0x88e4, |dst| {
        for (v, d) in verts.into_iter().zip(dst.chunks_exact_mut(4)) {
            d.copy_from_slice(&v.to_ne_bytes())
        }
    });
    c.enable_attrib(2, true);
    c.attrib_pointer(2, 2, 0x1406, false, 0, core::ptr::null());
    c.bind_buffer(0x8892, 0);
    c.bind_buffer(0x8893, 2);
    c.buffer_data(0x8893, 3, 0x88e4, |d| d.copy_from_slice(&[0, 1, 2]));
    // SAFETY: the draw references only owned buffer objects at byte offset zero.
    let draw = |c: &mut crate::Context, s: &mut crate::Surface| unsafe {
        c.draw(s, 4, 0, 3, Some((0x1401, core::ptr::null())))
    };
    draw(&mut c, &mut s);
    assert_eq!(c.take_error(), 0);
    assert_eq!(s.pixels()[131], 0);
    assert_eq!(s.pixels()[139], 0xbf0040);
    c.buffer_sub_data(0x8893, 2, 1, |b| b[0] = 4);
    draw(&mut c, &mut s);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.delete_buffer(1);
    c.delete_buffer(2);
    assert!(!c.is_buffer(1));
    c.delete_texture(2);
    c.active_texture(0x84c0);
    assert_eq!(c.query(0x8069).unwrap().0[0], 9);
}

#[test]
fn batches_and_interpreter_agree_on_clipping_discard_and_partial_packets() {
    let (mut c, mut s) = target();
    let id = link(
        &mut c.programs,
        "attribute vec4 pos; varying vec4 v; void main(){v=pos;gl_Position=pos;}",
        r#"varying vec4 v;
           uniform sampler2D image;
           uniform float level;
           vec3 shade(vec3 x){
               vec3 n=normalize(x);
               return mix(abs(n),vec3(dot(n,n)),0.25);
           }
           void main(){
               vec4 t=texture2D(image,v.xy);
               if(level>0.0){if(v.y<0.0) discard;}
               else if(v.x>0.0) discard;
               vec3 n=gl_FrontFacing ? v.xyz : -v.xyz;
               mat3 m=mat3(n, t.rgb, vec3(0.1,0.2,0.3));
               gl_FragColor=vec4(shade(m*t.rgb),1.0);
           }"#,
    );
    c.programs.select(id).unwrap();
    let loc = c.programs.location(id, "level", true).unwrap();
    c.parameter(0xde1, 0x2801, 0x2703);
    for l in 0..4 {
        c.image(0xde1, l, 4, [8 >> l, 8 >> l], 0, |x, y| {
            [x as u8 * 30, y as u8 * 30, 40 + l as u8 * 50, 255]
        });
    }
    let verts = [
        [-1.4f32, -1., 0.2, 1.],
        [1.2, -1., 0.4, 1.5],
        [0., 1.1, 0.3, 1.],
    ];
    c.attrib_pointer(2, 4, 0x1406, false, 0, verts.as_ptr().cast());
    c.enable_attrib(2, true);
    let draw = |c: &mut crate::Context, s: &mut crate::Surface, indices: &[u8; 3]| {
        c.submit(s, crate::Command::Clear(0x4100));
        c.begin_query(0x8914, 8);
        // SAFETY: the three supplied indices refer to the live array above.
        unsafe { c.draw(s, 4, 0, 3, Some((0x1401, indices.as_ptr()))) };
        c.end_query(0x8914);
        let count = c.query_result(8, 0x8866).unwrap();
        assert!(count > 0 && count < 256);
        assert_eq!(c.take_error(), 0);
        (count, s.pixels().to_vec())
    };
    let both = |c: &mut crate::Context, s: &mut crate::Surface| {
        [(0., [0, 1, 2]), (1., [0, 2, 1])].map(|(level, indices)| {
            c.programs
                .uniform(loc, 1, 0x1406, false, |_| level)
                .unwrap();
            draw(c, s, &indices)
        })
    };
    let actual = both(&mut c, &mut s);
    c.programs.force_interpreter();
    let expected = both(&mut c, &mut s);
    assert_eq!(actual, expected);
}

#[test]
fn fragment_depth_controls_line_and_triangle_visibility_after_shading() {
    use crate::{Command::*, Fixed as State};
    let (mut c, mut s) = target();
    let id = link(
        &mut c.programs,
        "#version 130\nin vec2 pos;void main(){gl_Position=vec4(pos,0.,1.);}",
        "#version 130\nout vec4 col;void main(){col=vec4(1.);gl_FragDepth=gl_FragCoord.x*0.125-0.5;}",
    );
    c.programs.select(id).unwrap();
    let exe = c.programs.active().unwrap();
    assert!(exe.writes_depth());
    assert!(exe.runner().is_none());
    let pos = [
        [-1f32, 0.],
        [1., 0.],
        [-1., -1.],
        [1., -1.],
        [1., 1.],
        [-1., 1.],
    ];
    c.attrib_pointer(2, 2, 0x1406, false, 0, pos.as_ptr().cast());
    c.enable_attrib(2, true);
    for cmd in [
        Enable(0xb71, true),
        Fixed(State::DepthRange(0.75, 1.)),
        Fixed(State::ClearDepth(0.5)),
    ] {
        c.submit(&mut s, cmd);
    }
    let mut id = 0;
    c.gen_queries(1, |_, name| id = name);
    for (mode, first, n, rows) in [(1, 0, 2, 1), (6, 2, 4, 16)] {
        for (func, passed) in [(0x201, 8), (0x207, 16)] {
            c.submit(&mut s, Fixed(State::DepthFunc(func)));
            c.submit(&mut s, Clear(0x4100));
            c.begin_query(0x8914, id);
            // SAFETY: the array holds both the segment and the full-screen fan.
            unsafe {
                c.draw(&mut s, mode, first, n, None);
            }
            c.end_query(0x8914);
            assert_eq!(c.query_result(id, 0x8866), Some(rows * passed));
            assert_eq!(s.depth_at(1, 7), 0.);
            assert_eq!(s.depth_at(5, 7), 0.1875);
            assert_eq!(s.depth_at(14, 7), if passed == 8 { 0.5 } else { 1. });
            assert_eq!(c.take_error(), 0);
        }
    }
}

#[test]
fn visibility_tracks_depth_and_masks_and_resets_each_draw() {
    use crate::{Command::*, Fixed as State, INVALID_ENUM};
    let (mut c, mut s) = target();
    let mut ids = [0; 2];
    let target = 0x8914;
    c.gen_queries(2, |i, id| ids[i] = id);
    let [id, next] = ids;
    assert_ne!(id, next);
    assert!(!c.is_query(id));
    c.begin_query(target, id);
    c.begin_query(target, next);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(c.query_info(target, 0x8865), Some(id));
    assert_eq!(c.query_result(id, 0x8866), None);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    for cmd in [
        Clear(0x4100),
        Enable(0xb71, true),
        Fixed(State::ColorMask([false; 4])),
    ] {
        c.submit(&mut s, cmd)
    }
    super::triangle(&mut c, &mut s, 0., [1.; 3]);
    c.end_query(target);
    assert_eq!(c.query_result(id, 0x8866), Some(128));
    assert!(s.pixels().iter().all(|&p| p == 0));
    c.begin_query(target, id);
    super::triangle(&mut c, &mut s, 0.5, [1.; 3]);
    c.end_query(target);
    assert_eq!(c.query_result(id, 0x8866), Some(0));
    assert_eq!(c.query_result(id, 0x8867), Some(1));
    c.begin_query(0, id);
    assert_eq!(c.take_error(), INVALID_ENUM);
    c.delete_queries(2, |i| ids[i]);
    assert!(!c.is_query(id));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn disabled_attributes_use_context_values_across_vertex_arrays() {
    use crate::Command::{Attribute, Clear};
    let (mut c, mut s) = target();
    let id = link(
        &mut c.programs,
        "attribute vec2 pos; attribute vec2 shift; void main(){gl_Position=vec4(pos+shift,0.0,1.0);}",
        "void main(){gl_FragColor=vec4(1.0);}",
    );
    c.programs.bind_attrib(id, 4, "shift").unwrap();
    c.programs.link(id).unwrap();
    c.programs.select(id).unwrap();
    let pos = [-1f32, -1., 0., -1., 0., 1., -1., 1.];
    let zero = [0f32; 8];
    let indices = [0u8, 1, 2, 0, 2, 3];
    c.attrib_pointer(2, 2, 0x1406, false, 0, pos.as_ptr().cast());
    c.attrib_pointer(4, 2, 0x1406, false, 0, zero.as_ptr().cast());
    c.enable_attrib(2, true);
    let mut array = 0;
    c.gen_vertex_arrays(1, |_, name| array = name);
    c.bind_vertex_array(array);
    c.submit(&mut s, Attribute(4, [1., 0., 0., 1.]));
    c.bind_vertex_array(0);
    assert_eq!(c.current_attrib(4), Some([1., 0., 0., 1.]));
    for enabled in [false, true] {
        c.enable_attrib(4, enabled);
        c.submit(&mut s, Clear(0x4000));
        // SAFETY: all six indices address both live four-element arrays.
        unsafe { c.draw(&mut s, 4, 0, 6, Some((0x1401, indices.as_ptr()))) };
        assert_eq!(s.pixels()[131] == 0xffffff, enabled);
        assert_eq!(s.pixels()[139] == 0xffffff, !enabled);
    }
    assert_eq!(c.take_error(), 0);
    c.submit(&mut s, Attribute(16, [0.; 4]));
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert_eq!(c.current_attrib(0), None);
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

#[test]
fn vertex_reuse_ends_at_draw_boundary() {
    let (mut c, mut s) = target();
    let id = link(
        &mut c.programs,
        "attribute vec2 pos; uniform float offset; void main(){gl_Position=vec4(pos.x+offset,pos.y,0.0,1.0);}",
        "void main(){gl_FragColor=vec4(1.0);}",
    );
    c.programs.select(id).unwrap();
    let loc = c.programs.location(id, "offset", true).unwrap();
    let pos = [-1f32, -1., 0., -1., 0., 1., -1., 1.];
    let indices = [0u8, 1, 2, 0, 2, 3];
    c.attrib_pointer(2, 2, 0x1406, false, 0, pos.as_ptr().cast());
    c.enable_attrib(2, true);
    for i in [0, 1] {
        c.submit(&mut s, crate::Command::Clear(0x4000));
        c.programs
            .uniform(loc, 1, 0x1406, false, |_| i as f32)
            .unwrap();
        // SAFETY: all six indices refer to the four live vertex records.
        unsafe { c.draw(&mut s, 4, 0, 6, Some((0x1401, indices.as_ptr()))) };
        assert_eq!(s.pixels()[131], if i == 0 { 0xffffff } else { 0 });
        assert_eq!(s.pixels()[139], if i == 1 { 0xffffff } else { 0 });
    }
    assert_eq!(c.take_error(), 0);
}

#[test]
fn versioned_shader_inputs_and_outputs() {
    let mut p = Programs::default();
    for (kind, src) in [
        (
            0x8b31,
            "#version 120\nin vec4 a; void main(){gl_Position=a;}",
        ),
        (
            0x8b31,
            "#version 120\nvoid main(){gl_Position=vec4(float(gl_VertexID));}",
        ),
        (
            0x8b31,
            "#version 130\nvoid main(){gl_Position=vec4(float(gl_InstanceID));}",
        ),
        (0x8b31, "#version 140\nvoid main(){gl_InstanceID=0;}"),
        (0x8b31, "#version 140\nvoid main(){gl_VertexID=0;}"),
        (
            0x8b31,
            "#version 150\nvoid main(){gl_Position=vec4(float(gl_DrawIDARB));}",
        ),
        (
            0x8b31,
            "#version 150\n#extension GL_ARB_shader_draw_parameters : enable\nvoid main(){gl_BaseInstanceARB=1;}",
        ),
        (
            0x8b31,
            "#version 150\n#extension GL_ARB_shader_draw_parameters : require\n#extension GL_ARB_shader_draw_parameters : disable\nvoid main(){gl_Position=vec4(float(gl_BaseVertexARB));}",
        ),
        (
            0x8b30,
            "#version 150\n#extension GL_ARB_shader_draw_parameters : require\nout vec4 a; void main(){a=vec4(float(gl_DrawIDARB));}",
        ),
        (
            0x8b30,
            "#version 140\nout vec4 a; out vec4 a; void main(){a=vec4(0.);}",
        ),
        (
            0x8b30,
            "#version 140\nout vec4 a; void main(){gl_FragColor=a;}",
        ),
        (
            0x8b30,
            "#version 140\nout vec4 a; void main(){a=vec4(float(gl_InstanceID));}",
        ),
    ] {
        let id = p.create(Some(kind)).unwrap();
        p.source(id, src.into()).unwrap();
        p.compile(id).unwrap();
        assert_eq!(p.query(id, true, 0x8b81), Ok(0), "{src}");
        p.delete(id, true).unwrap();
    }
    let id = link(
        &mut p,
        "#version 130\nin vec2 pos;out vec2 uv;void main(){uv=pos;gl_Position=vec4(pos,float(gl_VertexID),1.0);}",
        "#version 130\nuniform sampler2D s; in vec2 uv;out vec4 color;void main(){color=texture(s,uv);}",
    );
    p.select(id).unwrap();
}

#[test]
fn instanced_cache_and_divided_buffer_bounds() {
    let (mut c, mut s) = target();
    let id = link(
        &mut c.programs,
        "#version 120\n#extension GL_ARB_draw_instanced : require\nattribute vec2 pos;void main(){gl_Position=vec4(pos.x+float(gl_InstanceIDARB),pos.y,0.0,1.0);}",
        "#version 120\nvoid main(){gl_FragColor=vec4(1.0);}",
    );
    c.programs.select(id).unwrap();
    let pos = [-1f32, -1., 0., -1., 0., 1., -1., 1.];
    let indices = [0u8, 1, 2, 0, 2, 3];
    c.bind_buffer(0x8892, 1);
    c.buffer_data(0x8892, 32, 0x88e4, |dst| {
        for (v, d) in pos.into_iter().zip(dst.chunks_exact_mut(4)) {
            d.copy_from_slice(&v.to_ne_bytes());
        }
    });
    c.attrib_pointer(2, 2, 0x1406, false, 0, core::ptr::null());
    c.enable_attrib(2, true);
    // SAFETY: index storage lives through each call. The context checks
    // vertex references against its own buffer, including divided inputs.
    let draw = |c: &mut crate::Context, s: &mut crate::Surface, n| unsafe {
        c.draw_instanced(s, 4, 0, 6, Some((0x1401, indices.as_ptr())), n)
    };
    draw(&mut c, &mut s, 2);
    assert_eq!(c.take_error(), 0);
    assert!(s.pixels().iter().all(|&p| p == 0xffffff));
    c.attrib_divisor(2, 2);
    draw(&mut c, &mut s, 8);
    assert_eq!(c.take_error(), 0);
    draw(&mut c, &mut s, 9);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    // Failure must close the primitive, including its partially filled cache.
    c.attrib_divisor(2, 0);
    c.submit(&mut s, crate::Command::Clear(0x4000));
    draw(&mut c, &mut s, 1);
    assert_eq!(c.take_error(), 0);
    assert_eq!(s.pixels()[131], 0xffffff);
    assert_eq!(s.pixels()[139], 0);
}

#[test]
fn programmable_draw_uses_mask_then_falls_back_after_failure() {
    let mut surface = crate::Surface::default();
    assert!(surface.resize(64, 64));
    let mut c = crate::Context::new(64, 64);
    let id = link(
        &mut c.programs,
        "#version 140\nin vec2 pos;void main(){gl_Position=vec4(pos,0.0,1.0);}",
        "#version 140\nout vec4 color;void main(){color=vec4(0.0,1.0,0.0,1.0);}",
    );
    c.programs.select(id).unwrap();
    let verts = [[1f32, 8.], [253., 9.], [9., 254.]].map(|[x, y]| [x / 256. - 1., 1. - y / 256.]);
    c.attrib_pointer(2, 2, 0x1406, false, 0, verts.as_ptr().cast());
    c.enable_attrib(2, true);
    surface.set_coverage_source(Some(|_| {
        let mut rows = [0; 64];
        rows[7] = 1 << 5;
        Some(crate::Coverage { sequence: 1, rows })
    }));
    for i in 0..3 {
        c.submit(&mut surface, crate::Command::Clear(0x4000));
        // SAFETY: all three vertex pairs remain live.
        unsafe {
            c.draw(&mut surface, 4, 0, 3, None);
        }
        assert_eq!(surface.pixels()[7 * 64 + 5], 0x00ff00);
        let count = surface.pixels().iter().filter(|&&p| p != 0).count();
        if i == 0 {
            assert_eq!(count, 1);
        } else {
            assert!(count > 400);
        }
        assert_eq!(surface.coverage_stats(), (1, 1));
        assert_eq!(c.take_error(), 0);
    }
}

#[test]
fn fragment_outputs_are_bound_at_link_time_and_retire_with_the_program() {
    let mut p = Programs::default();
    let shader = "#version 130\nout vec4 a; out vec4 b; out vec4 unused; void main(){a=vec4(0.);b=vec4(1.);}";
    let id = link(&mut p, "void main(){gl_Position=vec4(1.);}", shader);
    assert_eq!(p.fragment_location(id, "unused"), Ok(-1));
    let before = p.fragment_location(id, "b").unwrap();
    p.bind_fragment(id, 0, "b").unwrap();
    p.bind_fragment(id, 0, "unused").unwrap();
    assert_eq!(p.fragment_location(id, "b"), Ok(before));
    p.link(id).unwrap();
    p.select(id).unwrap();
    assert_eq!(p.fragment_location(id, "a"), Ok(1));
    assert_eq!(p.fragment_location(id, "b"), Ok(0));
    assert_eq!(p.fragment_location(id, "unused"), Ok(-1));
    assert_eq!(p.bind_fragment(id, 8, "a"), Err(INVALID_VALUE));
    assert_eq!(
        p.bind_fragment(id, 3, "gl_reserved"),
        Err(INVALID_OPERATION)
    );
    p.bind_fragment(id, 0, "a").unwrap();
    p.link(id).unwrap();
    assert_eq!(p.query(id, false, 0x8b82), Ok(0));
    assert!(p.active().is_some());
    assert_eq!(p.fragment_location(id, "a"), Err(INVALID_OPERATION));
    p.bind_fragment(id, 7, "a").unwrap();
    p.link(id).unwrap();
    assert_eq!(p.fragment_location(id, "a"), Ok(7));
    p.delete(id, false).unwrap();
    assert_eq!(p.fragment_location(id, "a"), Ok(7));
    p.select(0).unwrap();
    assert_eq!(p.fragment_location(id, "a"), Err(INVALID_OPERATION));
}

#[test]
fn linker_rejects_excess_active_fragment_outputs() {
    let mut p = Programs::default();
    let mut src = alloc::string::String::from("#version 140\n");
    for i in 0..=crate::DRAW_BUFFERS {
        src.push_str(&alloc::format!("out vec4 c{i};"));
    }
    src.push_str("void main(){");
    for i in 0..=crate::DRAW_BUFFERS {
        src.push_str(&alloc::format!("c{i}=vec4(1.);"));
    }
    src.push('}');
    let id = link(&mut p, "void main(){gl_Position=vec4(0.);}", &src);
    assert_eq!(p.query(id, false, 0x8b82), Ok(0));
    assert!(!p.text(id, false, false).unwrap().is_empty());
}

#[test]
fn varying_shader_consumes_returned_samples_and_retires_stale_color() {
    use crate::{Command::*, CoverageSource};
    let (mut c, mut s) = target();
    let vs = "#version 130\nin vec2 pos;out vec4 rgb;void main(){rgb=vec4(pos*0.5+0.5,0.,1.);gl_Position=vec4(pos,0.,1.);}";
    for fs in [
        "#version 130\nin vec4 rgb;out vec4 c;void main(){c=rgb*rgb;}",
        "#version 130\nin vec4 rgb;out vec4 c;void main(){if(rgb.x<0.5)discard;c=rgb;}",
        "#version 130\nin vec4 rgb;out vec4 c;out vec4 d;void main(){c=rgb;d=rgb;}",
    ] {
        let id = link(&mut c.programs, vs, fs);
        c.programs.select(id).unwrap();
        let exe = c.programs.active().unwrap();
        assert_eq!(exe.color_varying(), None);
        assert!(
            exe.affine_colors(|_| panic!("unsupported fragment program"))
                .is_none()
        );
    }
    let id = link(
        &mut c.programs,
        vs,
        "#version 130\nin vec4 rgb;out vec4 c;void main(){c=rgb;}",
    );
    c.programs.select(id).unwrap();
    let points = [[-1f32, 1.], [1., 1.], [-1., -1.]];
    c.attrib_pointer(2, 2, 0x1406, false, 0, points.as_ptr().cast());
    c.enable_attrib(2, true);
    s.set_coverage_provider(CoverageSource::new(None).with_shader(|_, planes, pixels| {
        assert_eq!(planes, [[4096, 0, 2048], [0, -4096, 63488], [0, 0, 0]]);
        // Same RGB as the diagnostic background. The tag is authoritative.
        pixels[2 * 64 + 3] = 0x00112233;
        Some(7)
    }));
    for i in 0..3 {
        c.submit(&mut s, Clear(0x4000));
        // SAFETY: the three vertex attribute pairs remain live.
        unsafe {
            c.draw(&mut s, 4, 0, 3, None);
        }
        let lit = s.pixels().iter().filter(|&&p| p != 0).count();
        if i == 0 {
            assert_eq!(lit, 1);
            assert_eq!(s.pixels()[2 * 16 + 3], 0x00112233);
        } else {
            assert_eq!(lit, 120);
        }
        assert_eq!(s.coverage_stats(), (1, 7));
        assert_eq!(c.take_error(), 0);
    }
}

#[test]
fn same_image_uses_independent_sampler_objects_in_one_fragment() {
    use crate::SamplerValue::Integer;
    let (mut c, _) = target();
    let mut ids = [0; 2];
    c.gen_samplers(2, |i, id| ids[i] = id);
    for (unit, id) in ids.into_iter().enumerate() {
        c.active_texture(0x84c0 + unit as u32);
        c.bind_texture(0xde1, 7);
        c.bind_sampler(unit as u32, id);
        c.sampler_parameter(id, 0x2801, Integer(0x2600));
    }
    c.sampler_parameter(ids[1], 0x2802, Integer(0x812f));
    c.image(0xde1, 0, 4, [2, 1], 0, |x, _| {
        if x == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 255, 0, 255]
        }
    });
    let p = &mut c.programs;
    let id = link(
        p,
        "void main(){gl_Position=vec4(0.);}",
        "uniform sampler2D a,b;
         void main(){ vec2 uv=vec2(1.25,0.5);
            gl_FragColor=vec4(texture2D(a,uv).rg,texture2D(b,uv).rg); }",
    );
    p.select(id).unwrap();
    let b = p.location(id, "b", true).unwrap();
    p.uniform(b, 1, 0x1404, false, |_| 1.).unwrap();
    let read = |c: &crate::Context| {
        c.programs
            .active()
            .unwrap()
            .fragment((&c.textures, &c.buffers), [0.; 4], true, None, |_| {
                Default::default()
            })
            .unwrap()
            .0
    };
    assert_eq!(read(&c), [1., 0., 0., 1.]);
    c.bind_sampler(0, ids[1]);
    c.bind_sampler(1, ids[0]);
    assert_eq!(read(&c), [0., 1., 1., 0.]);
    c.delete_sampler(ids[0]);
    assert_eq!(read(&c), [0., 1., 0., 0.]);
    assert_eq!(c.take_error(), 0);
}
