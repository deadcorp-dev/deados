// The bindings probe already has a current program and a full-window strip.
// Write a second program's uniforms by number without binding that program.
{
    proc!(glProgramUniform1f, (u32, i32, f32));
    proc!(glProgramUniform4fv, (u32, i32, i32, *const f32));
    proc!(glProgramUniformMatrix2fv, (u32, i32, i32, u8, *const f32));
    let mut limit = 0;
    glGetIntegerv(0x826e, &mut limit);
    check("uniform_limit", limit >= 1024 && glGetError() == 0);
    let (vs, v) = stage(
        0x8b31,
        cr#"#version 430 core
#if __VERSION__ != 430
#error version
#endif
#define BASIS 23
layout(location=0) in vec2 pos;
layout(location=0) uniform vec4 spare[3];
layout(location=BASIS) uniform mat2 basis[2];
uniform float gain;
layout(location=25) uniform vec4 bias;
void main(){
    gl_Position=vec4((basis[0]+basis[1])*pos*gain,0.,1.)+bias;
}"#,
    );
    let (fs, f) = stage(
        0x8b30,
        cr#"#version 430 core
layout(location=25) uniform vec4 bias;
layout(location=68) uniform vec4 colors[2];
layout(location=0) out vec4 paint;
void main(){paint=colors[0]+colors[1]+bias;}"#,
    );
    check("uniform_stages", v && f);
    let program = attached(vs, fs);
    let ok = link(program);
    check("uniform_link", ok && glGetError() == 0);
    if ok {
        let gain = location(program, c"gain");
        check(
            "uniform_automatic",
            (3..limit).contains(&gain) && !(23..=25).contains(&gain) && !(68..=69).contains(&gain),
        );
        check(
            "uniform_matrix_array",
            location(program, c"basis") == 23
                && location(program, c"basis[0]") == 23
                && location(program, c"basis[1]") == 24
                && location(program, c"bias") == 25,
        );
        check(
            "uniform_vector_array",
            location(program, c"colors") == 68 && location(program, c"colors[1]") == 69,
        );
        check(
            "uniform_inactive",
            location(program, c"spare") == -1 && query(program, 0x8b86) == 4,
        );
        glProgramUniform4fv(program, -1, 1, [1.; 4].as_ptr());
        check("uniform_ignore", glGetError() == 0);
        glProgramUniform1f(program, if gain == 75 { 76 } else { 75 }, 4.);
        check("uniform_gap", glGetError() == 0x502);
        glProgramUniform1f(program, gain, 1.);
        glProgramUniformMatrix2fv(
            program,
            23,
            2,
            0,
            [0.5, 0., 0., 0.5, 0.5, 0., 0., 0.5].as_ptr(),
        );
        glProgramUniform4fv(
            program,
            68,
            2,
            [0., 0., 0.25, 0., 0., 0., 0.75, 1.].as_ptr(),
        );
        let mut matrix = [-1.; 4];
        glGetUniformfv(program, 24, matrix.as_mut_ptr());
        check(
            "uniform_read",
            matrix == [0.5, 0., 0., 0.5] && glGetError() == 0,
        );
        let mut current = 0;
        glGetIntegerv(0x8b8d, &mut current);
        check("uniform_preserve", current as u32 == p && glGetError() == 0);
        glUseProgram(program);
        glDrawArrays(5, 0, 4);
        static mut BLUE: [[u8; 4]; 4096] = [[0; 4]; 4096];
        let blue = &mut *(&raw mut BLUE);
        glReadPixels(0, 0, 64, 64, RGBA, BYTE, blue.as_mut_ptr().cast());
        check(
            "uniform_blue",
            blue.iter().all(|pixel| pixel[..3] == [0, 0, 255]) && glGetError() == 0,
        );
        glUseProgram(p);
        check(
            "uniform_relink",
            link(program) && location(program, c"basis[1]") == 24,
        );
        glGetUniformfv(program, 24, matrix.as_mut_ptr());
        check("uniform_reset", matrix == [0.; 4] && glGetError() == 0);
    }
    glDeleteProgram(program);

    let (v, a) = stage(
        0x8b31,
        cr#"#version 330
#extension GL_ARB_explicit_uniform_location : require
#ifndef GL_ARB_explicit_uniform_location
#error extension
#endif
layout(location=91) uniform float scale;
void main(){gl_Position=vec4(scale);}"#,
    );
    let (f, b) = stage(
        0x8b30,
        cr#"#version 430
layout(location=10) uniform sampler2D layers[2];
uniform float scale;
out vec4 c;
void main(){c=texture(layers[1],vec2(.5))*scale;}"#,
    );
    let program = attached(v, f);
    let ok = link(program);
    check("uniform_extension", a && b && ok);
    if ok {
        check("uniform_inherit", location(program, c"scale") == 91);
        check(
            "uniform_sampler",
            location(program, c"layers[1]") == 11
                && unit(program, 10) == 0
                && unit(program, 11) == 0,
        );
    }
    glDeleteProgram(program);

    let rejects = |vertex: &core::ffi::CStr, fragment: &core::ffi::CStr| {
        let (vs, v) = stage(0x8b31, vertex);
        let (fs, f) = stage(0x8b30, fragment);
        let program = attached(vs, fs);
        let bad = !v || !f || !link(program);
        glDeleteProgram(program);
        bad && glGetError() == 0
    };
    let vertex =
        c"#version 430\nlayout(location=3) uniform vec4 v[2]; void main(){gl_Position=v[1];}";
    check(
        "uniform_overlap",
        rejects(
            vertex,
            c"#version 430\nlayout(location=4) uniform vec4 c; out vec4 o; void main(){o=c;}",
        ),
    );
    check(
        "uniform_disagree",
        rejects(
            vertex,
            c"#version 430\nlayout(location=5) uniform vec4 v[2]; out vec4 o; void main(){o=v[1];}",
        ),
    );
    check(
        "uniform_dead_overlap",
        rejects(vertex,c"#version 430\nlayout(location=4) uniform vec4 c; out vec4 o; void main(){o=vec4(1.);}"),
    );
    check(
        "uniform_too_high",
        rejects(vertex,c"#version 430\nlayout(location=2147483647) uniform vec4 c; out vec4 o; void main(){o=c;}"),
    );
}
