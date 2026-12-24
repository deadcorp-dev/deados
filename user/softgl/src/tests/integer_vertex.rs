use super::{Context, shader::link};

fn evaluate(src: &str, word: [u32; 4]) -> [f32; 4] {
    let mut c = Context::new(1, 1);
    let p = &mut c.programs;
    let id = link(
        p,
        src,
        "#version 330 core\nout vec4 color; void main(){color=vec4(1.);}",
    );
    p.select(id).unwrap();
    p.active()
        .unwrap()
        .vertex(
            (&c.textures, &c.buffers),
            0,
            0,
            Default::default(),
            |slot| {
                assert_eq!(slot, 2);
                Some(word.map(f32::from_bits))
            },
        )
        .unwrap()
        .p
}

#[test]
fn signed_input_keeps_the_low_bit_until_conversion() {
    assert_eq!(
        evaluate(
            "#version 330 core\nin int pos;void main(){gl_Position=vec4(float(pos-16777216));}",
            [16777217; 4]
        ),
        [1.; 4]
    );
}

#[test]
fn signed_shifts_division_and_integer_vector_arithmetic() {
    let bits = [(-19i32) as u32, 0x80000000, 16777217, 2];
    let position = evaluate(
        r#"#version 330 core
    in ivec4 pos;
    void main(){
        ivec3 result=ivec3(pos.x >> 2, pos.x / 3, pos.z % 4);
        int n=(pos.y >> 31) + (pos.z - 16777216);
        gl_Position=vec4(result,n);
    }"#,
        bits,
    );
    assert_eq!(position, [-5., -6., 1., 0.]);
}

#[test]
fn unsigned_word_operations_and_scalar_broadcast() {
    let position = evaluate(
        r#"#version 330 core
    in uvec3 pos;
    void main(){
        uvec2 x=pos.yx^uvec2(0xffu,0x80000000u);
        uint v=(~pos.x & 7u) + ((pos.z << 2) | 2u);
        gl_Position=vec4(x+1u, v, pos.x >> 31u);
    }"#,
        [0x80000005, 0xfe, 3, 1],
    );
    assert_eq!(position, [2., 6., 16., 1.]);
}

#[test]
fn integer_constructors_cast_components_and_index_vectors() {
    let position = evaluate(
        r#"#version 330 core
    in ivec4 pos;
    void main(){
        uvec2 a=uvec2(pos.w, 2.8);
        ivec3 b=clamp(ivec3(pos.z, pos.y, -9.5),-5,5);
        int values[2]=int[2](pos.z,pos.y);
        gl_Position=vec4(a[1],b[pos.x],values[pos.x],uint(pos.w)==4294967295u);
    }"#,
        [1, 7, 3, u32::MAX],
    );
    assert_eq!(position, [2., 5., 7., 1.]);
}

#[test]
fn pure_integer_words_survive_feedback_and_disabled_input_replacement() {
    use crate::Command::{Enable, IntegerAttribute};
    let (mut c, mut s) = super::target();
    let p = &mut c.programs;
    let id = p.create(None).unwrap();
    let vs = p.create(Some(0x8b31)).unwrap();
    p.source(vs,b"#version 330 core\nlayout(location=4) in uvec4 data;flat out uvec4 words;void main(){words=data.wzyx;gl_Position=vec4(0.,0.,0.,1.);}".to_vec()).unwrap();
    p.compile(vs).unwrap();
    p.attach(id, vs, true).unwrap();
    p.delete(vs, true).unwrap();
    p.feedback_varyings(id, 1, 0x8c8c, |_| Ok("words")).unwrap();
    p.link(id).unwrap();
    p.select(id).unwrap();
    c.bind_buffer(0x8c8e, 1);
    c.buffer_data(0x8c8e, 32, 0x88e8, |b| b.fill(0));
    c.bind_indexed_buffer(0x8c8e, 0, 1, None);
    c.submit(&mut s, Enable(0x8c89, true));
    let a = [u32::MAX, 0x80000001, 0x01000001, 0x7f800001];
    let b = [0x80000000, 0x01000002, 0xff800001, 0xaaaa5555];
    c.begin_feedback(0);
    for words in [a, b] {
        c.submit(&mut s, IntegerAttribute(4, words, false));
        assert_eq!(c.current_attrib(4).unwrap().map(f32::to_bits), words);
        // SAFETY: all inputs are disabled and therefore use context values.
        unsafe { c.draw(&mut s, 0, 0, 1, None) }
    }
    c.end_feedback();
    c.buffer_sub_data(0x8c8e, 0, 32, |bytes| {
        for (word, expected) in bytes
            .chunks_exact(4)
            .zip(a.into_iter().rev().chain(b.into_iter().rev()))
        {
            assert_eq!(word, expected.to_le_bytes());
        }
    });
    assert_eq!(c.take_error(), 0);
}

#[test]
fn integer_shader_rejections() {
    let mut c = Context::new(1, 1);
    for src in [
        "#version 120\nattribute int p; void main(){gl_Position=vec4(p);}",
        "#version 130\nin uvec3 p; void main(){gl_Position=vec4(p & 1);}",
        "#version 130\nin ivec4 p; void main(){gl_Position=vec4(1 << p);}",
        "#version 130\nin ivec4 p; void main(){gl_Position=vec4(p < p);}",
        "#version 130\nin vec4 p; void main(){gl_Position=vec4(~p);}",
        "#version 130\nin ivec4 p; void main(){gl_Position=vec4(p.x+4294967296u);}",
    ] {
        let p = &mut c.programs;
        let id = p.create(Some(0x8b31)).unwrap();
        p.source(id, src.into()).unwrap();
        p.compile(id).unwrap();
        assert_eq!(p.query(id, true, 0x8b81), Ok(0), "{src}");
        p.delete(id, true).unwrap();
    }
}
