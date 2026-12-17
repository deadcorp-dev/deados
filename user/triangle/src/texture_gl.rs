//! Use the same GL draw and software reference on the live GPU and in replay.
use crate::provider::{GL, provider};
use alloc::format;
use deados_softgl::{Command::*, Context, Fixed as State, Surface};

pub(crate) fn draw(expression: &str, gpu: bool) -> Option<Surface> {
    let mut c = Context::new(16, 16);
    let mut s = Surface::default();
    s.resize(16, 16).then_some(())?;
    if gpu {
        s.set_coverage_provider(provider::<GL>());
    }
    let p = c.programs.create(None).ok()?;
    let fragment = format!(
        "#version 140\nuniform sampler2D a,b;uniform vec4 tint;in vec2 uv,vu;out vec4 color;void main(){{color={expression};}}"
    );
    for (stage, src) in [
        (
            0x8b31,
            "#version 140\nin vec2 pos;out vec2 uv,vu;void main(){uv=pos*0.5+0.5; vu=pos.yx*0.5+0.5;gl_Position=vec4(pos,0.0,1.0);}",
        ),
        (0x8b30, fragment.as_str()),
    ] {
        let id = c.programs.create(Some(stage)).ok()?;
        c.programs.source(id, src.into()).ok()?;
        c.programs.compile(id).ok()?;
        c.programs.attach(p, id, true).ok()?;
        c.programs.delete(id, true).ok()?;
    }
    c.programs.bind_attrib(p, 0, "pos").ok()?;
    c.programs.link(p).ok()?;
    c.programs.select(p).ok()?;
    let loc = c.programs.location(p, "b", true).ok()?;
    c.programs.uniform(loc, 1, 0x1404, false, |_| 1.).ok()?;
    let tint = c.programs.location(p, "tint", true).ok()?;
    for unit in 0..2 {
        c.active_texture(0x84c0 + unit);
        c.submit(&mut s, Fixed(State::Bind(0xde1, unit + 1)));
        c.submit(&mut s, Fixed(State::Parameter(0xde1, 0x2800, 0x2600)));
        c.submit(&mut s, Fixed(State::Parameter(0xde1, 0x2801, 0x2600)));
        c.image(0xde1, 0, 4, [4, 4], 0, |x, y| {
            let (x, y) = (x as u8, y as u8);
            if unit == 0 {
                [13 + 30 * x, 35 + 5 * y, 98, 137]
            } else {
                [10 + y, 41, 7 + 26 * x, 62]
            }
        });
    }
    let points = [[-1f32, -1.], [1., -1.], [1., 1.], [-1., 1.]];
    c.attrib_pointer(0, 2, 0x1406, false, 0, points.as_ptr().cast());
    c.enable_attrib(0, true);
    c.submit(&mut s, ClearColor([0.75, 0.5, 0.25]));
    c.submit(&mut s, Clear(0x4000));
    c.submit(&mut s, Enable(0xbe2, true));
    c.submit(&mut s, Fixed(State::Blend(0x302, 0x303)));
    for scale in [[0.35, 0.25, 0.6, 0.3], [1.2, 0.8, 0.5, 0.9]] {
        c.programs
            .uniform(tint, 1, 0x8b52, false, |i| scale[i])
            .ok()?;
        // SAFETY: all four positions remain live for both fan draws.
        unsafe {
            c.draw(&mut s, 6, 0, 4, None);
        }
        (c.take_error() == 0).then_some(())?;
    }
    Some(s)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum DepthCase {
    Raw,
    Shadow,
    Projected,
    Stencil,
}

impl DepthCase {
    pub(crate) fn draw(self, gpu: bool) -> Option<Surface> {
        let mut c = Context::new(16, 16);
        let mut s = Surface::default();
        s.resize(16, 16).then_some(())?;
        if gpu {
            s.set_coverage_provider(provider::<GL>());
        }
        let (ty, coords, sampler, body) = match self {
            Self::Stencil => (
                "vec2",
                "uv",
                "sampler2D",
                "float d=texture(z,tc).r;gl_FragDepth=d;if(gl_FragCoord.x<2.0)discard;color=vec4(1.0)",
            ),
            Self::Raw => (
                "vec2",
                "uv",
                "sampler2D",
                "float d=texture(z,tc).r;gl_FragDepth=d;color=vec4((d-0.5)*1048576.0)",
            ),
            Self::Shadow => (
                "vec3",
                "vec3(uv,0.5)",
                "sampler2DShadow",
                "color=vec4(texture(z,tc))",
            ),
            Self::Projected => (
                "vec4",
                "vec4(uv*2.0,uv.x*2.0,2.0)",
                "sampler2DShadow",
                "color=vec4(textureProj(z,tc))",
            ),
        };
        let p = c.programs.create(None).ok()?;
        for (stage, source) in [
            (
                0x8b31,
                format!(
                    "#version 140\nin vec2 pos;out {ty} tc;void main(){{vec2 uv=pos*0.5+0.5;tc={coords};gl_Position=vec4(pos,0.0,1.0);}}"
                ),
            ),
            (
                0x8b30,
                format!(
                    "#version 140\nuniform {sampler} z;in {ty} tc;out vec4 color;void main(){{{body};}}"
                ),
            ),
        ] {
            let id = c.programs.create(Some(stage)).ok()?;
            c.programs.source(id, source.into_bytes()).ok()?;
            c.programs.compile(id).ok()?;
            c.programs.attach(p, id, true).ok()?;
            c.programs.delete(id, true).ok()?;
        }
        c.programs.bind_attrib(p, 0, "pos").ok()?;
        c.programs.link(p).ok()?;
        c.programs.select(p).ok()?;
        c.submit(&mut s, Fixed(State::Bind(0xde1, 1)));
        for key in [0x2800, 0x2801] {
            c.submit(&mut s, Fixed(State::Parameter(0xde1, key, 0x2600)));
        }
        if !matches!(self, Self::Raw | Self::Stencil) {
            c.submit(&mut s, Fixed(State::Parameter(0xde1, 0x884c, 0x884e)));
            c.submit(&mut s, Fixed(State::Parameter(0xde1, 0x884d, 0x201)));
        }
        // Adjacent binary32 values all quantize to the same 8-bit
        // intensity. The first texel also exercises the high byte.
        c.depth_image(0xde1, 0, 0x8cac, [4, 4], 0, |x, y| {
            let n = (x + 4 * y) as u32;
            if n == 0 {
                0.25
            } else {
                f32::from_bits(0.5f32.to_bits() + n - 1)
            }
        });
        let points = [[-1f32, -1.], [1., -1.], [1., 1.], [-1., 1.]];
        c.attrib_pointer(0, 2, 0x1406, false, 0, points.as_ptr().cast());
        c.enable_attrib(0, true);
        let cutoff = f32::from_bits(0.5f32.to_bits() + 7);
        if self == Self::Stencil {
            let mut f = 0;
            c.gen_framebuffers(1, |_, id| f = id);
            c.bind_framebuffer(0x8d40, f);
            for (point, format) in [(0x8ce0, 0x8058), (0x821a, 0x8cad)] {
                let mut rb = 0;
                c.gen_renderbuffers(1, |_, id| rb = id);
                c.bind_renderbuffer(0x8d41, rb);
                c.renderbuffer_storage(0x8d41, format, 16, 16);
                c.framebuffer_renderbuffer(0x8d40, point, 0x8d41, rb);
            }
            c.submit(&mut s, ClearStencilBuffer(Some(cutoff), 0x52));
            c.submit(&mut s, Fixed(State::Scissor([12, 0, 4, 16])));
            c.submit(&mut s, Enable(0xc11, true));
            c.submit(&mut s, ClearStencilBuffer(None, 0x43));
            c.submit(&mut s, Enable(0xc11, false));
            c.submit(&mut s, Enable(0xb90, true));
            c.submit(&mut s, Fixed(State::StencilFunc(0x408, 0x202, 0x92, 15)));
            c.submit(
                &mut s,
                Fixed(State::StencilOp(0x408, [0x1e02, 0x1e03, 0x1e01])),
            );
        }
        c.submit(&mut s, ClearRgba([1., 0., 1., 1.]));
        c.submit(
            &mut s,
            Enable(0xb71, matches!(self, Self::Raw | Self::Stencil)),
        );
        c.submit(
            &mut s,
            Clear(if self == Self::Stencil {
                0x4000
            } else {
                0x4100
            }),
        );
        // SAFETY: all four vertices remain live until the fan completes.
        unsafe {
            c.draw(&mut s, 6, 0, 4, None);
        }
        if self == Self::Stencil {
            let mut valid = false;
            c.read_surface(&mut s, |image| {
                valid = (0..16).all(|y| {
                    (0..16).all(|x| {
                        let n = x / 4 + 4 * (y / 4);
                        let z = if n == 0 {
                            0.25
                        } else {
                            0.5 + (n - 1) as f32 / 16777216.
                        };
                        // Discard, stencil fail, depth fail, then depth pass.
                        let (index, depth, green) = if x < 2 {
                            (0x52, cutoff, 0)
                        } else if x >= 12 {
                            (0x44, cutoff, 0)
                        } else if n >= 8 {
                            (0x51, cutoff, 0)
                        } else {
                            (0x92, z, 255)
                        };
                        image.stencil_at(x, y) == index
                            && image.depth_at(x, y) == depth
                            && image.rgba(x, y) == [255, green, 255, 255]
                    })
                });
            });
            valid.then_some(())?;
            c.bind_framebuffer(0x8ca9, 0);
            let area = [0, 0, 16, 16];
            c.blit_framebuffer(&mut s, area, area, 0x4000, 0x2600);
        }
        (c.take_error() == 0).then_some(s)
    }

    pub(crate) fn matches(self, surface: &Surface) -> bool {
        (0..16).all(|y| {
            (0..16).all(|x| {
                let n = (x / 4 + 4 * (y / 4)) as u8;
                let expected = match self {
                    Self::Stencil => {
                        let green = if (2..12).contains(&x) && y < 8 {
                            255
                        } else {
                            0
                        };
                        return surface.rgba(x, y)[..3] == [255, green, 255];
                    }
                    Self::Raw => {
                        let depth = if n == 0 {
                            0.25
                        } else {
                            0.5 + f32::from(n - 1) / 16777216.
                        };
                        if surface.depth_at(x, y) != depth {
                            return false;
                        }
                        ((n.saturating_sub(1) as u16 * 255 + 8) / 16) as u8
                    }
                    Self::Shadow => {
                        if n > 1 {
                            255
                        } else {
                            0
                        }
                    }
                    Self::Projected => {
                        if x < if n == 0 { 4 } else { 8 } {
                            255
                        } else {
                            0
                        }
                    }
                };
                surface.rgba(x, y)[..3] == [expected; 3]
            })
        })
    }
}
