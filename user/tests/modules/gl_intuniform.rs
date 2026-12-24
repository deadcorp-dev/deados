//! Default-block integers, std140 data and per-triangle specialization.
use super::*;

#[inline(never)]
pub(super) unsafe fn verify(
    check: &mut impl FnMut(&str, bool),
    link: impl Fn(&'static core::ffi::CStr, &'static core::ffi::CStr) -> (u32, bool),
    exact: impl Fn([[u8; 4]; 2]) -> bool,
    previous: u32,
) {
    const R: [u8; 4] = [255, 0, 0, 255];
    const G: [u8; 4] = [0, 255, 0, 255];
    const UBO: u32 = 0x8a11;
    // SAFETY: the current VAO supplies a half-screen strip at slot zero.
    // The local arrays outlive all client reads and have room for the queried vectors.
    unsafe {
        macro_rules! proc {
            ($name:ident, $($sig:tt)+)=>{
                let address=wglGetProcAddress(concat!(stringify!($name),"\0").as_ptr());
                if address<4||address==usize::MAX{check(stringify!($name),false);ExitProcess(253)}
                #[allow(non_snake_case)]
                let $name=core::mem::transmute::<usize,unsafe extern "system" fn $($sig)+>(address);
            }
        }

        proc!(glUniform3i, (i32, i32, i32, i32));
        proc!(glUniform3iv, (i32, i32, *const i32));
        proc!(glProgramUniform3i, (u32, i32, i32, i32, i32));
        proc!(glProgramUniform3iv, (u32, i32, i32, *const i32));
        proc!(glUniform4i, (i32, i32, i32, i32, i32));
        proc!(glUniform4iv, (i32, i32, *const i32));
        proc!(glProgramUniform4i, (u32, i32, i32, i32, i32, i32));
        proc!(glProgramUniform4iv, (u32, i32, i32, *const i32));
        proc!(glUniform2ui, (i32, u32, u32));
        proc!(glUniform2uiv, (i32, i32, *const u32));
        proc!(glProgramUniform2ui, (u32, i32, u32, u32));
        proc!(glProgramUniform2uiv, (u32, i32, i32, *const u32));
        proc!(glUniform3ui, (i32, u32, u32, u32));
        proc!(glUniform3uiv, (i32, i32, *const u32));
        proc!(glProgramUniform3ui, (u32, i32, u32, u32, u32));
        proc!(glProgramUniform3uiv, (u32, i32, i32, *const u32));
        proc!(glUniform4ui, (i32, u32, u32, u32, u32));
        proc!(glUniform4uiv, (i32, i32, *const u32));
        proc!(glProgramUniform4ui, (u32, i32, u32, u32, u32, u32));
        proc!(glProgramUniform4uiv, (u32, i32, i32, *const u32));
        proc!(glUniform1i, (i32, i32));
        proc!(glUniform1ui, (i32, u32));
        proc!(glUniform2i, (i32, i32, i32));
        proc!(glUseProgram, (u32));
        proc!(glDeleteProgram, (u32));
        proc!(glGetUniformLocation,(u32,*const u8)->i32);
        proc!(glGetUniformiv, (u32, i32, *mut i32));
        proc!(glGetUniformuiv, (u32, i32, *mut u32));
        proc!(glGetUniformfv, (u32, i32, *mut f32));
        proc!(glGetnUniformiv, (u32, i32, i32, *mut i32));
        proc!(glGetnUniformuiv, (u32, i32, i32, *mut u32));
        proc!(
            glGetActiveUniform,
            (u32, u32, i32, *mut i32, *mut i32, *mut u32, *mut u8)
        );
        proc!(glGetProgramiv, (u32, u32, *mut i32));
        proc!(glDrawArraysInstanced, (u32, i32, i32, i32));
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glDeleteBuffers, (i32, *const u32));
        proc!(glBindBufferBase, (u32, u32, u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        let (p, ok) = link(
            cr#"#version 330 core
layout(location=0) in vec2 pos;
uniform ivec3 delta[2];
uniform ivec4 bias;
uniform uvec2 pair;
uniform int small;
uniform ivec2 offset;
uniform uint high;
layout(std140) uniform Limits { uvec4 bounds[2]; ivec4 tag; };
out vec4 paint;
void main(){
    gl_Position=vec4(pos+vec2(float(gl_InstanceID),0.),0.,1.);
    bool ok=delta[gl_InstanceID].x + small == gl_InstanceID;
    ok=ok && bias==ivec4(2147483647,-7,4,0) && pair.x==4294967295u;
    ok=ok && high==2147483649u && offset==ivec2(-16777217,2147483647);
    ok=ok && bounds[0].x==4294967295u && bounds[1].y==2147483649u && tag.y==-16777217;
    paint=ok ? vec4(float(gl_InstanceID==0),float(gl_InstanceID==1),0.,1.) : vec4(0.,0.,1.,1.);
}"#,
            cr#"#version 330 core
uniform ivec3 delta[2];
uniform uvec2 pair;
uniform uvec3 triple;
uniform uvec4 flags;
layout(std140) uniform Limits { uvec4 bounds[2]; ivec4 tag; };
in vec4 paint;
out vec4 color;
void main(){
    bool ok=delta[0].x==-16777217 && delta[1].z==2147483647;
    ok=ok && pair.y==16777217u && triple.z==4294967295u;
    uint key=(flags.y >> 24u) ^ (flags.z & 255u);
    ok=ok && key==254u && flags.w==2147483648u;
    ok=ok && bounds[1].y==2147483649u && tag.x==2147483647;
    color=ok ? ((flags.x & 1u)==0u ? paint : paint.grba) : vec4(0.,0.,1.,1.);
}"#,
        );
        check("iu_link", ok && glGetError() == 0);
        if !ok {
            ExitProcess(252)
        }
        let loc = |s: &core::ffi::CStr| glGetUniformLocation(p, s.as_ptr().cast());
        let [a, b, c, d, e] = [
            loc(c"delta"),
            loc(c"bias"),
            loc(c"pair"),
            loc(c"triple"),
            loc(c"flags"),
        ];
        let last = loc(c"delta[1]");
        check(
            "iu_locations",
            [a, b, c, d, e, last].iter().all(|&l| l >= 0) && last == a + 1,
        );
        let mut count = 0;
        glGetProgramiv(p, 0x8b86, &mut count);
        let mut seen = 0;
        for i in 0..count {
            let (mut n, mut ty) = (0, 0);
            let mut s = [0u8; 48];
            glGetActiveUniform(p, i as u32, 48, null_mut(), &mut n, &mut ty, s.as_mut_ptr());
            let l = glGetUniformLocation(p, s.as_ptr());
            for (j, (location, t, size)) in [
                (a, 0x8b54, 2),
                (b, 0x8b55, 1),
                (c, 0x8dc6, 1),
                (d, 0x8dc7, 1),
                (e, 0x8dc8, 1),
            ]
            .into_iter()
            .enumerate()
            {
                if l == location && ty == t && size == n {
                    seen |= 1 << j;
                }
            }
        }
        check("iu_reflection", seen == 31 && glGetError() == 0);
        let signed = |l| {
            let mut v = [9; 4];
            glGetUniformiv(p, l, v.as_mut_ptr());
            v
        };
        let unsigned = |l| {
            let mut v = [9; 4];
            glGetUniformuiv(p, l, v.as_mut_ptr());
            v
        };
        check(
            "iu_zero",
            signed(a) == [0, 0, 0, 9] && unsigned(e) == [0; 4],
        );
        glProgramUniform3i(p, a, -1, 2, -3);
        glProgramUniform4i(p, b, 4, 5, 6, 7);
        glProgramUniform2ui(p, c, 8, 9);
        glProgramUniform3ui(p, d, 10, 11, 12);
        glProgramUniform4ui(p, e, 13, 14, 15, 16);
        let mut current = 0;
        glGetIntegerv(0x8b8d, &mut current);
        check(
            "iu_named",
            current as u32 == previous
                && signed(a) == [-1, 2, -3, 9]
                && signed(b) == [4, 5, 6, 7]
                && unsigned(c) == [8, 9, 9, 9]
                && unsigned(d) == [10, 11, 12, 9]
                && unsigned(e) == [13, 14, 15, 16]
                && glGetError() == 0,
        );
        glUseProgram(p);
        glUniform3i(a, -4, -5, -6);
        glUniform4i(b, -7, -8, -9, -10);
        glUniform2ui(c, 11, 12);
        glUniform3ui(d, 13, 14, 15);
        glUniform4ui(e, 16, 17, 18, 19);
        check(
            "iu_current",
            signed(a) == [-4, -5, -6, 9]
                && signed(b) == [-7, -8, -9, -10]
                && unsigned(c) == [11, 12, 9, 9]
                && unsigned(d) == [13, 14, 15, 9]
                && unsigned(e) == [16, 17, 18, 19]
                && glGetError() == 0,
        );
        let delta = [-16777217, 2, 3, -16777216, 5, i32::MAX];
        let bias = [i32::MAX, -7, 4, 0];
        let pair = [2147483647, 16777217];
        let triple = [1, 2, 2147483647];
        let flags = [0, 0x7f000000, 0x40000001, 0x7fffffff];
        glUniform3iv(a, 2, delta.as_ptr());
        glUniform4iv(b, 1, bias.as_ptr());
        glUniform2uiv(c, 1, pair.as_ptr());
        glUniform3uiv(d, 1, triple.as_ptr());
        glUniform4uiv(e, 1, flags.as_ptr());
        let values = || {
            signed(a) == [-16777217, 2, 3, 9]
                && signed(last) == [-16777216, 5, i32::MAX, 9]
                && signed(b) == bias
                && unsigned(c) == [2147483647, 16777217, 9, 9]
                && unsigned(d) == [1, 2, 2147483647, 9]
                && unsigned(e) == flags
        };
        check("iu_vectors", values() && glGetError() == 0);
        check(
            "iu_cross",
            signed(c) == [2147483647, 16777217, 9, 9]
                && unsigned(b)[0] == 2147483647
                && glGetError() == 0,
        );
        glUniform3ui(a, 1, 2, 3);
        check("iu_sign", glGetError() == 0x502 && values());
        glProgramUniform4i(p, e, 1, 2, 3, 4);
        check("iu_unsigned", glGetError() == 0x502 && values());
        glUniform3ui(e, 1, 2, 3);
        check("iu_width", glGetError() == 0x502 && values());
        glProgramUniform4iv(p, b, 2, [0; 8].as_ptr());
        check("iu_nonarray", glGetError() == 0x502 && values());
        glUniform3iv(a, -1, delta.as_ptr());
        check("iu_negative", glGetError() == 0x501 && values());
        glUniform4uiv(-1, 1, null());
        glProgramUniform3iv(p, a, 0, null());
        check("iu_ignore", glGetError() == 0 && values());
        let mut guard = [-6; 4];
        glGetnUniformiv(p, last, 11, guard.as_mut_ptr());
        check("iu_short", glGetError() == 0x502 && guard == [-6; 4]);
        let mut result = [0; 4];
        glGetnUniformuiv(p, e, 16, result.as_mut_ptr());
        check("iu_bounded", result == flags && glGetError() == 0);
        let mut float = [0.; 4];
        glGetUniformfv(p, c, float.as_mut_ptr());
        check(
            "iu_float",
            float == [2147483647u32 as f32, 16777217u32 as f32, 0., 0.] && glGetError() == 0,
        );
        glUniform3i(last, 0, 0, 0);
        glUniform4i(b, 0, 0, 0, 0);
        glUniform2ui(c, 0, 0);
        glUniform3ui(d, 0, 0, 0);
        glUniform4ui(e, 0, 0, 0, 0);
        // Ignore the part of the update past the array end.
        glProgramUniform3iv(p, last, 2, [delta[3], delta[4], delta[5], 9, 9, 9].as_ptr());
        glProgramUniform4iv(p, b, 1, bias.as_ptr());
        glProgramUniform2uiv(p, c, 1, pair.as_ptr());
        glProgramUniform3uiv(p, d, 1, triple.as_ptr());
        glProgramUniform4uiv(p, e, 1, flags.as_ptr());
        check("iu_named_vectors", values() && glGetError() == 0);
        let small = loc(c"small");
        let high = loc(c"high");
        let offset = loc(c"offset");
        glUniform1i(small, 16777217);
        glUniform1ui(high, 16777217);
        glUniform2i(offset, -16777217, i32::MAX);
        check(
            "iu_scalar",
            signed(small)[0] == 16777217
                && unsigned(high)[0] == 16777217
                && signed(offset) == [-16777217, i32::MAX, 9, 9]
                && glGetError() == 0,
        );
        // Some drivers return zero through unsigned getters for high-bit
        // values even when both shaders read the original bits.
        let flags = [0, 0xff000000, 0x80000001, 0x80000000];
        glUniform1ui(high, 0x80000001);
        glUniform2ui(c, u32::MAX, 16777217);
        glUniform3ui(d, 1, 2, u32::MAX);
        glProgramUniform4uiv(p, e, 1, flags.as_ptr());
        glGetnUniformuiv(p, e, 16, result.as_mut_ptr());
        let read = [unsigned(high)[0], unsigned(c)[0], unsigned(d)[2]];
        let zero = read == [0; 3] && result == [0; 4] && unsigned(e) == [0; 4];
        check(
            if zero { "iu_high_zero" } else { "iu_high_bits" },
            (zero
                || read == [0x80000001, u32::MAX, u32::MAX]
                    && result == flags
                    && unsigned(e) == flags)
                && glGetError() == 0,
        );
        glGetUniformfv(p, c, float.as_mut_ptr());
        check(
            if float[0] == -1. {
                "iu_float_signed"
            } else {
                "iu_float_unsigned"
            },
            (float[0] == -1. || float[0] == u32::MAX as f32)
                && float[1] == 16777217u32 as f32
                && glGetError() == 0,
        );
        let block = [
            u32::MAX,
            0,
            0,
            0,
            0,
            0x80000001,
            0,
            0,
            i32::MAX as u32,
            (-16777217i32) as u32,
            0,
            0,
        ];
        let mut buf = 0;
        glGenBuffers(1, &mut buf);
        glBindBufferBase(UBO, 0, buf);
        glBufferData(UBO, 48, block.as_ptr().cast(), 0x88e4);
        glDrawArraysInstanced(5, 0, 4, 2);
        check("iu_colors", exact([R, G]) && glGetError() == 0);
        glProgramUniform4ui(p, e, 1, flags[1], flags[2], flags[3]);
        glDrawArraysInstanced(5, 0, 4, 2);
        check("iu_changed", exact([G, R]) && glGetError() == 0);
        glDeleteBuffers(1, &buf);
        glDeleteProgram(p);
        glUseProgram(previous);
        check("iu_release", glGetError() == 0);
    }
}
