// Included in the framebuffer probe with the same VAO, FBO and WGL context.
{
    proc!(glBindBufferBase, (u32, u32, u32));
    proc!(glBindBufferRange, (u32, u32, u32, isize, isize));
    proc!(glBufferSubData, (u32, isize, isize, *const u8));
    proc!(glGetUniformBlockIndex,(u32,*const u8)->u32);
    proc!(glGetActiveUniformBlockiv, (u32, u32, u32, *mut i32));
    proc!(
        glGetActiveUniformBlockName,
        (u32, u32, i32, *mut i32, *mut u8)
    );
    proc!(glUniformBlockBinding, (u32, u32, u32));
    proc!(glGetUniformIndices, (u32, i32, *const *const u8, *mut u32));
    proc!(glGetActiveUniformsiv, (u32, i32, *const u32, u32, *mut i32));
    proc!(glGetActiveUniformName, (u32, u32, i32, *mut i32, *mut u8));
    const UBO: u32 = 0x8a11;
    let bind = get(0x8a2f);
    let align = get(0x8a34);
    check(
        "ubo_limits",
        bind >= 24 && get(0x8a30) >= 16384 && align.is_power_of_two() && align <= 256,
    );
    let p=link(
        c"#version 140\nlayout(std140,row_major) uniform Frame { mat2 basis; vec2 delta; float gain; int choice; vec4 colors[2]; }; in vec3 pos; void main(){ gl_Position=vec4(basis*pos.xy+delta,pos.z,1.0); }",
        c"#version 140\nlayout(std140,row_major) uniform Frame { mat2 basis; vec2 delta; float gain; int choice; vec4 colors[2]; }; uniform vec4 mask; void main(){gl_FragColor=colors[choice]*gain*mask;}"
    );
    check("ubo_link", p != 0);
    if p == 0 {
        ExitProcess(252)
    }
    let block = glGetUniformBlockIndex(p, c"Frame".as_ptr().cast());
    let info = |key| {
        let mut v = -1;
        glGetActiveUniformBlockiv(p, block, key, &mut v);
        v
    };
    let mut total = 0;
    glGetProgramiv(p, 0x8a36, &mut total);
    check(
        "ubo_block",
        total == 1
            && block == 0
            && info(0x8a3f) == 0
            && info(0x8a40) == 80
            && info(0x8a41) == 6
            && info(0x8a42) == 5
            && info(0x8a44) == 1
            && info(0x8a46) == 1,
    );
    let mut name = [0u8; 16];
    let mut len = -1;
    glGetActiveUniformBlockName(p, block, 4, &mut len, name.as_mut_ptr());
    check(
        "ubo_name",
        len == 3
            && &name[..4] == b"Fra\0"
            && glGetUniformBlockIndex(p, c"Missing".as_ptr().cast()) == u32::MAX,
    );
    let keys = [
        c"basis",
        c"delta",
        c"gain",
        c"choice",
        c"colors[0]",
        c"mask",
        c"absent",
    ]
    .map(|s| s.as_ptr().cast());
    let mut indices = [u32::MAX; 7];
    glGetUniformIndices(p, 7, keys.as_ptr(), indices.as_mut_ptr());
    let mut members = [-1; 6];
    glGetActiveUniformBlockiv(p, block, 0x8a43, members.as_mut_ptr());
    check(
        "ubo_members",
        indices[6] == u32::MAX
            && members[5] == -1
            && indices[..5]
                .iter()
                .all(|i| *i < 6 && members[..5].contains(&(*i as i32)))
            && indices[5] < 6,
    );
    let data = |key| {
        let mut v = [-2; 6];
        glGetActiveUniformsiv(p, 6, indices.as_ptr(), key, v.as_mut_ptr());
        v
    };
    check(
        "ubo_offsets",
        data(0x8a3b) == [0, 32, 40, 44, 48, -1] && data(0x8a3a) == [0, 0, 0, 0, 0, -1],
    );
    check(
        "ubo_strides",
        data(0x8a3c) == [0, 0, 0, 0, 16, -1]
            && data(0x8a3d) == [16, 0, 0, 0, 0, -1]
            && data(0x8a3e) == [1, 0, 0, 0, 0, 0],
    );
    check(
        "ubo_types",
        data(0x8a37) == [0x8b5a, 0x8b50, 0x1406, 0x1404, 0x8b52, 0x8b52]
            && data(0x8a38) == [1, 1, 1, 1, 2, 1],
    );
    glGetActiveUniformName(p, indices[4], 16, &mut len, name.as_mut_ptr());
    check(
        "ubo_member_name",
        len == 9 && &name[..10] == b"colors[0]\0" && glGetUniformLocation(p, keys[4]) == -1,
    );
    let slot = 3;
    let index = |key| {
        let mut v = -1;
        glGetIntegeri_v(key, slot, &mut v);
        v
    };
    glUniformBlockBinding(p, block, slot);
    let mut id = 0;
    glGenBuffers(1, &mut id);
    glBindBuffer(UBO, id);
    let mut words = [0f32; 84];
    words[0] = 1.;
    words[5] = 1.;
    words[10] = 1.;
    words[12] = 1.;
    words[15] = 1.;
    words[64] = 1.;
    words[65] = 0.5;
    words[69] = 1.;
    words[74] = 1.;
    words[75] = f32::from_bits(1);
    words[81] = 1.;
    words[83] = 1.;
    glBufferData(UBO, 336, words.as_ptr().cast(), 0x88e8);
    glBindBufferRange(UBO, slot, id, 256, 80);
    check(
        "ubo_range",
        info(0x8a3f) == 3
            && index(0x8a28) == id as i32
            && index(0x8a29) == 256
            && index(0x8a2a) == 80
            && glGetError() == 0,
    );
    glBindBufferRange(UBO, slot, id, 0, 0);
    check(
        "ubo_invalid_size",
        glGetError() == 0x501 && index(0x8a29) == 256,
    );
    glUniformBlockBinding(p, block, bind);
    check(
        "ubo_invalid_slot",
        glGetError() == 0x501 && info(0x8a3f) == 3,
    );
    glBindBuffer(UBO, 0);
    glUseProgram(p);
    glUniform4f(glGetUniformLocation(p, keys[5]), 1., 1., 1., 1.);
    glClearColor(0., 0., 0., 0.);
    glClear(0x4000);
    draw(1);
    check(
        "ubo_range_pixels",
        pixel(64, 64) == [0, 255, 0, 255]
            && pixel(5, 117) == [0; 4]
            && pixel(117, 5) == [0; 4]
            && glGetError() == 0,
    );
    glBindBufferBase(UBO, slot, id);
    check(
        "ubo_base",
        get(0x8a28) == id && index(0x8a29) == 0 && index(0x8a2a) == 0,
    );
    draw(1);
    check("ubo_base_pixels", pixel(5, 117) == [255, 0, 0, 255]);
    glBufferSubData(UBO, 48, 16, [0f32, 0., 1., 1.].as_ptr().cast());
    draw(1);
    check(
        "ubo_update",
        pixel(5, 117) == [0, 0, 255, 255] && glGetError() == 0,
    );
    let ramp = link(
        c"#version 140\nin vec3 pos; out vec4 rgb; void main(){ vec2 p=pos.xy*0.5+0.5; rgb=vec4(p.x,p.y,1.0-p.x,1.0); gl_Position=vec4(pos,1.0); }",
        c"#version 140\nlayout(std140) uniform Tone { vec4 scale; vec4 bias; }; in vec4 rgb; out vec4 c; void main(){c=rgb*scale+bias;}"
    );
    check("ubo_ramp_link", ramp != 0);
    if ramp == 0 {
        ExitProcess(252);
    }
    glUseProgram(ramp);
    glUniformBlockBinding(
        ramp,
        glGetUniformBlockIndex(ramp, c"Tone".as_ptr().cast()),
        slot,
    );
    for pass in 0..2 {
        let scale = if pass == 0 {
            [0.5f32, 1., 1., 1.]
        } else {
            [1., 0.5, 1., 1.]
        };
        let bias = if pass == 0 {
            [0.25f32, 0., 0., 0.]
        } else {
            [0., 0.25, 0., 0.]
        };
        glBufferData(UBO, 32, [scale, bias].as_ptr().cast(), 0x88e8);
        draw(1);
        let exact = gradient_matches(pass);
        check(
            if pass == 0 {
                "ubo_ramp_red"
            } else {
                "ubo_ramp_green"
            },
            exact && glGetError() == 0,
        );
    }
    glUseProgram(0);
    glDeleteProgram(ramp);
    glDeleteBuffers(1, &id);
    check(
        "ubo_release",
        get(0x8a28) == 0 && index(0x8a28) == 0 && index(0x8a29) == 0 && index(0x8a2a) == 0,
    );
    glUseProgram(0);
    glDeleteProgram(p);
}
