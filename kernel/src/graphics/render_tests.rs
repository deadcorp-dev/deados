use super::*;

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

#[test]
fn rejects_bad_layout_and_source_before_mutation() {
    for (w, h, p) in [
        (0, 1, 16),
        (8193, 1, 32772),
        (4, 2, 12),
        (1, 3, 7),
        (4, 2, usize::MAX - 3),
    ] {
        assert_eq!(Layout::new(w, h, p, Format::Bgrx), Err(Error::Geometry));
    }
    let mut dst = [43; 32];
    let mut output = Surface::new(&mut dst, 3, 2, 16).unwrap();
    let mut op = Blit {
        source: rect(-1, 0, 2, 1),
        target: rect(0, 0, 2, 1),
        op: RasterOp::Copy,
    };
    assert_eq!(output.blit_within(op, &mut []), Err(Error::Geometry));
    op.source = rect(1, 0, 1, 1);
    assert_eq!(output.blit_within(op, &mut [0; 3]), Err(Error::Storage));
    assert_eq!(
        output.blit(&[0; 31], output.layout(), op),
        Err(Error::Storage)
    );
    assert_eq!(dst, [43; 32]);
}

#[test]
fn stretch_preserves_phase_when_clipped_and_converts_x_to_opaque() {
    let source = [1, 2, 3, 0, 4, 5, 6, 127, 11, 12, 13, 14];
    let layout = Layout::new(2, 1, 12, Format::Bgrx).unwrap();
    let mut bytes = [0xaa; 32];
    let mut dst = Surface::bind(&mut bytes, Layout::new(3, 2, 16, Format::Bgra).unwrap()).unwrap();
    let op = Blit {
        source: rect(0, 0, 2, 1),
        target: rect(-1, -1, 4, 3),
        op: RasterOp::Copy,
    };
    assert_eq!(dst.blit(&source, layout, op), Ok(6));
    for row in bytes.chunks_exact(16) {
        assert_eq!(
            row,
            &[1, 2, 3, 255, 4, 5, 6, 255, 4, 5, 6, 255, 170, 170, 170, 170]
        );
    }
}

#[test]
fn source_over_handles_transparency_opaque_and_global_opacity() {
    let layout = Layout::new(1, 1, 4, Format::Bgra).unwrap();
    let mut bytes = [0; 4];
    let mut dst = Surface::new(&mut bytes, 1, 1, 4).unwrap();
    for (src, opacity, want) in [
        ([0, 0, 0, 0], 255, 0xff),
        ([0, 0, 128, 128], 255, 0x80007f),
        ([0, 0, 255, 255], 128, 0x80007f),
        ([0, 0, 255, 255], 0, 0xff),
        ([0, 0, 255, 255], 255, 0xff0000),
    ] {
        dst.fill(rect(0, 0, 1, 1), 0xff);
        dst.blit(
            &src,
            layout,
            Blit {
                source: rect(0, 0, 1, 1),
                target: rect(0, 0, 1, 1),
                op: RasterOp::SourceOver { opacity },
            },
        )
        .unwrap();
        assert_eq!(dst.pixel(0, 0), Some(want));
    }
}

#[test]
fn overlapping_copies_match_immutable_sources_in_every_direction() {
    let mut original = [0; 8 * 36];
    for (i, b) in original.iter_mut().enumerate() {
        *b = (i * 17) as u8;
    }
    let layout = Layout::new(8, 8, 36, Format::Bgra).unwrap();
    for op in [
        RasterOp::Copy,
        RasterOp::And,
        RasterOp::Or,
        RasterOp::Xor,
        RasterOp::SourceOver { opacity: 111 },
    ] {
        for x in -2..6 {
            for y in -2..6 {
                for w in [3, 5, 8] {
                    let command = Blit {
                        source: rect(1, 1, 5, 5),
                        target: rect(x, y, w, 5),
                        op,
                    };
                    let mut expected = original;
                    let mut actual = original;
                    Surface::bind(&mut expected, layout)
                        .unwrap()
                        .blit(&original, layout, command)
                        .unwrap();
                    Surface::bind(&mut actual, layout)
                        .unwrap()
                        .blit_within(command, &mut [0; 100])
                        .unwrap();
                    assert_eq!(actual, expected);
                }
            }
        }
    }
}
