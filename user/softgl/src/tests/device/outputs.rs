//! Sparse draw buffers share fragment visibility and one depth/stencil update.
use super::*;
use crate::{Context, Surface};

fn targets() -> (Context, Surface) {
    let (mut c, mut s) = target();
    s.enable_device(&API);
    let mut fb = 0;
    c.gen_framebuffers(1, |_, id| fb = id);
    c.bind_framebuffer(0x8d40, fb);
    for (point, format, width) in [
        (0x8ce0, 0x8058, 18),
        (0x8ce1, 0x8058, 16),
        (0x821a, 0x88f0, 19),
    ] {
        let mut rb = 0;
        c.gen_renderbuffers(1, |_, id| rb = id);
        c.bind_renderbuffer(0x8d41, rb);
        c.renderbuffer_storage(0x8d41, format, width, 16);
        c.framebuffer_renderbuffer(0x8d40, point, 0x8d41, rb);
    }
    let mut modes = [0; crate::DRAW_BUFFERS];
    modes[1] = 0x8ce1;
    modes[7] = 0x8ce0;
    c.submit(&mut s, Fixed(Fixed::DrawBuffers(modes)));
    c.submit(&mut s, ClearRgba([0., 0., 1., 0.]));
    c.submit(&mut s, Fixed(Fixed::ClearStencil(5)));
    c.submit(&mut s, Clear(0x4500));
    c.submit(&mut s, Enable(0xb71, true));
    c.submit(&mut s, Enable(0xb90, true));
    c.submit(
        &mut s,
        Fixed(Fixed::StencilOp(0x408, [0x1e00, 0x1e00, 0x1e02])),
    );
    c.submit(&mut s, Fixed(Fixed::BlendAt(1, true)));
    c.submit(&mut s, Fixed(Fixed::BlendSeparateAt(1, [1, 1, 0, 1])));
    c.submit(
        &mut s,
        Fixed(Fixed::ColorMaskAt(7, [true, true, true, false])),
    );
    assert_eq!(c.take_error(), 0);
    (c, s)
}

fn draw(c: &mut Context, s: &mut Surface, fs: &str) {
    let program = super::super::shader::link(
        &mut c.programs,
        "attribute vec2 pos;void main(){gl_Position=vec4(pos,0.,1.);}",
        fs,
    );
    c.programs.select(program).unwrap();
    let xy = [[-1f32, -1.], [1., -1.], [0., 1.]];
    c.attrib_pointer(2, 2, 0x1406, false, 0, xy.as_ptr().cast());
    c.enable_attrib(2, true);
    // SAFETY: the three position pairs remain live for the draw.
    unsafe { c.draw(s, 4, 0, 3, None) }
    c.enable_attrib(2, false);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn offscreen_outputs_share_depth_and_replay_together_after_the_last_read_fails() {
    let _serial = begin();
    for fail in [0, 6] {
        let (mut c, mut s) = targets();
        FAIL_OFFSCREEN.store(fail, Relaxed);
        draw(
            &mut c,
            &mut s,
            "void main(){gl_FragData[1]=vec4(1.,0.,0.,1.);gl_FragData[7]=vec4(0.,1.,0.,1.);}",
        );
        let calls = take();
        let [
            Call::CreateSurface24(16, 16),
            Call::Write(h, f::COLOR, 1024),
            Call::Write(_, f::DEPTH, 1024),
            Call::Submit(a, first),
            Call::Read(_, f::COLOR),
            Call::Write(_, f::COLOR, 1024),
            Call::Write(_, f::DEPTH, 1024),
            Call::Submit(b, second),
            Call::Read(_, f::COLOR),
            Call::Read(_, f::DEPTH),
            tail @ ..,
        ] = &calls[..]
        else {
            panic!("{calls:?}");
        };
        assert_eq!((*a, *b), (*h, *h));
        for (stream, color, blend, mask) in [
            (first, 0xff0000ff, true, 15),
            (second, 0xff00ff00, false, 7),
        ] {
            let parts = commands(stream);
            let [(f::STATE, state), (f::TRIANGLES, tri)] = &parts[..] else {
                panic!("{parts:?}")
            };
            assert_eq!(state[0] & f::BLEND != 0, blend);
            assert_eq!(state[0] >> f::COLOR_MASK_SHIFT & 15, mask);
            assert_eq!(tri[4], color);
        }
        let device = [0x30, 0x20, 0x10, 255];
        for (point, fallback) in [(0x8ce0, [0, 255, 0, 0]), (0x8ce1, [255, 0, 255, 0])] {
            c.read_buffer(point);
            c.read_surface(&mut s, |p| {
                assert_eq!(p.rgba(8, 8), if fail == 0 { device } else { fallback });
                if fail != 0 {
                    assert_eq!(p.rgba(0, 15), [0, 0, 255, 0]);
                    assert_eq!(p.stencil_at(8, 8), 6);
                    assert_eq!(p.stencil_at(0, 15), 5);
                    assert_eq!(p.depth_at(8, 8), 8388608. / 16777215.);
                }
            });
        }
        assert_eq!(c.take_error(), 0);
        drop(s);
        let release = [Call::ReleaseSurface(*h)];
        if fail == 0 {
            assert!(tail.is_empty());
            assert_eq!(take(), release);
        } else {
            assert_eq!(tail, release);
            assert!(take().is_empty());
        }
    }
}

#[test]
fn offscreen_outputs_skip_masked_slots_and_keep_the_slot_zero_alpha_test() {
    let _serial = begin();
    let (mut c, mut s) = targets();
    c.submit(&mut s, Enable(0xbc0, true));
    c.submit(&mut s, Fixed(Fixed::Alpha(0x204, 0.5)));
    let fs = "void main(){gl_FragData[0]=vec4(0.);gl_FragData[1]=vec4(1.);gl_FragData[7]=vec4(0.,1.,0.,1.);}";
    draw(&mut c, &mut s, fs);
    assert!(take().is_empty());
    c.read_surface(&mut s, |p| {
        assert_eq!(p.rgba(8, 8), [0, 0, 255, 0]);
        assert_eq!(p.stencil_at(8, 8), 5);
    });
    c.submit(&mut s, Enable(0xbc0, false));
    c.submit(&mut s, Fixed(Fixed::ColorMaskAt(1, [false; 4])));
    draw(&mut c, &mut s, fs);
    let (state, tri) = submitted(f::TRIANGLES);
    assert_eq!(state[0] & f::BLEND, 0);
    assert_eq!(tri[4], 0xff00ff00);
    c.read_buffer(0x8ce1);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(8, 8), [0, 0, 255, 0]));
}

#[test]
fn offscreen_outputs_preserve_all_planes_when_a_later_expression_needs_the_cpu() {
    let _serial = begin();
    let (mut c, mut s) = targets();
    draw(
        &mut c,
        &mut s,
        "void main(){
        gl_FragData[1]=vec4(1.,0.,0.,1.);
        gl_FragData[7]=vec4(0.,gl_FragCoord.x/16.,0.,1.);
    }",
    );
    c.read_surface(&mut s, |p| {
        assert_eq!(p.rgba(8, 8), [0, 135, 0, 0]);
        assert_eq!(p.stencil_at(8, 8), 6);
        assert_eq!(p.rgba(0, 15), [0, 0, 255, 0]);
    });
    c.read_buffer(0x8ce1);
    c.read_surface(&mut s, |p| {
        assert_eq!(p.rgba(8, 8), [255, 0, 255, 0]);
        assert_eq!(p.rgba(0, 15), [0, 0, 255, 0]);
    });
    assert_eq!(c.take_error(), 0);
    // The following fixed-function draw must upload the CPU result and
    // use both slots again, without losing the window's transport.
    take();
    c.programs.select(0).unwrap();
    triangle(&mut c, &mut s, -0.5, [0., 1., 0.]);
    let calls = take();
    assert_eq!(
        calls
            .iter()
            .filter(|v| matches!(v, Call::Submit(..)))
            .count(),
        2
    );
    assert_eq!(c.take_error(), 0);
}
