use crate::{Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE};
use core::ptr::null_mut;

const PACK: u32 = 0x88eb;
const UNPACK: u32 = 0x88ec;

#[test]
fn separate_row_state_uses_last_pixel_and_skips_no_images_for_2d() {
    let mut c = Context::new(8, 8);
    c.pixel_store(0xd05, 8);
    c.pixel_store(0xd02, 3);
    c.pixel_store(0xd03, 1);
    c.pixel_store(0xd04, 1);
    c.pixel_store(0x806b, 4);
    c.pixel_store(0x806c, 5);
    c.pixel_store(0xd00, -1);
    let p = c.pixel_rows(true, 2, 2, 4).unwrap();
    assert_eq!((p.stride, p.start, p.extent, p.swap), (16, 20, 44, true));
    let p = c.pixel_rows(false, 1, 2, 3).unwrap();
    assert_eq!((p.stride, p.start, p.extent, p.swap), (4, 0, 7, false));
    c.pixel_store(0xcf2, 1);
    let p = c.pixel_rows(false, 4, 3, 3).unwrap();
    // Row lengths less than the width produce overlapping rows.
    assert_eq!((p.stride, p.extent), (4, 20));
    c.pixel_store(0xd02, -1);
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.pixel_store(0xd05, 3);
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.pixel_store(0xd06, 3);
    assert_eq!(c.take_error(), INVALID_ENUM);
    assert_eq!(c.pixel_rows(true, 2, 2, 4).unwrap().extent, 44);
}

#[test]
fn huge_row_ranges_and_zero_sized_rectangles_never_wrap() {
    let mut c = Context::new(8, 8);
    c.pixel_store(0xcf2, i32::MAX);
    c.pixel_store(0xcf3, i32::MAX);
    assert_eq!(c.pixel_rows(false, 0, 10, 8).unwrap().extent, 0);
    assert!(c.pixel_rows(false, -1, 0, 8).is_none());
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert!(c.pixel_rows(false, 1, 1, 8).is_none());
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.bind_buffer(UNPACK, 1);
    assert!(c.pixel_rows(false, 1, 1, 8).is_none());
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert!(
        c.pixel_address(false, usize::MAX as *mut u8, 4, 1, None)
            .is_none()
    );
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

#[test]
fn pixel_buffer_conflicts_include_all_bindings_and_explicit_sizes() {
    let mut c = Context::new(8, 8);
    c.bind_buffer(PACK, 7);
    c.bind_buffer(UNPACK, 7);
    c.bind_buffer(0x8892, 7);
    c.buffer_data(PACK, 12, 0x88e1, |b| b.copy_from_slice(b"testabcdefgh"));
    let four = 4usize as *mut u8;
    let ptr = c.pixel_address(false, four, 8, 1, None).unwrap();
    // SAFETY: this live store contains the eight bytes after offset four.
    assert_eq!(unsafe { core::slice::from_raw_parts(ptr, 8) }, b"abcdefgh");
    assert!(c.pixel_address(true, four, 8, 4, Some(8)).is_some());
    for (offset, bytes, datum, size, err) in [
        (four, 8, 4, Some(7), INVALID_OPERATION),
        (four, 8, 4, Some(-1), INVALID_VALUE),
        (four, 9, 1, None, INVALID_OPERATION),
        (four, 8, 8, None, INVALID_OPERATION),
        (1usize as *mut u8, 2, 2, None, INVALID_OPERATION),
    ] {
        assert!(c.pixel_address(true, offset, bytes, datum, size).is_none());
        assert_eq!(c.take_error(), err);
    }
    assert!(!c.map_buffer(0x8892, 0x88ba).is_null());
    for pack in [false, true] {
        assert!(c.pixel_address(pack, null_mut(), 1, 1, None).is_none());
        assert_eq!(c.take_error(), INVALID_OPERATION);
    }
    assert!(c.unmap_buffer(0x8892));
    c.buffer_sub_data(PACK, 0, 12, |data| assert_eq!(data, b"testabcdefgh"));
    c.delete_buffer(7);
    assert_eq!(
        c.pixel_address(true, null_mut(), 8, 4, None),
        Some(null_mut())
    );
    assert_eq!(c.pixel_address(false, four, 8, 8, None), Some(four));
    assert!(c.pixel_address(true, four, 8, 1, Some(7)).is_none());
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

#[test]
fn texture_queries_return_stored_components_and_validate_planes() {
    let mut c = Context::new(8, 8);
    c.bind_texture(0xde1, 2);
    for (internal, expected) in [
        (0x1906, [0, 0, 0, 44]),
        (0x1909, [11, 0, 0, 255]),
        (0x190a, [11, 0, 0, 44]),
        (0x8049, [11, 0, 0, 255]),
        (0x8c43, [11, 22, 33, 44]),
    ] {
        c.image(0xde1, 2, internal, [1, 1], 0, |_, _| [11, 22, 33, 44]);
        assert_eq!(c.texture_read_size(0xde1, 2, 0x1908), Some([1, 1]));
        assert_eq!(c.texture_read(0xde1, 2).unwrap().color(0), expected);
    }
    assert!(c.texture_read_size(0xde1, 2, 0x1902).is_none());
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.depth_image(0xde1, 2, 0x8cac, [1, 1], 0, |_, _| 0.75);
    assert!(c.texture_read_size(0xde1, 2, 0x84f9).is_none());
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(c.texture_read(0xde1, 2).unwrap().depth(0), 0.75);
    assert_eq!(c.texture_read_size(0xde1, 0, 0x1908), Some([0, 0]));
    assert!(c.texture_read(0xde1, 0).is_none());
    assert_eq!(c.take_error(), 0);
    assert!(c.pixel_address(true, null_mut(), 0, 1, Some(-1)).is_none());
    assert_eq!(c.take_error(), INVALID_VALUE);
}

#[test]
fn raster_capture_survives_changes_and_clipping_suppresses_movement() {
    use crate::Command::*;
    let (mut c, mut s) = super::target();
    for cmd in [
        Translate([0.25, 0., 0.]),
        Rgba([0.5, 0.25, 1.5, 0.75]),
        MultiTex(0x84c3, [0.25, 0.5, 0., 1.]),
        RasterPos([0.25, 1., -0.5, 2.]),
        Color([0.; 3]),
        MultiTex(0x84c3, [0.; 4]),
    ] {
        c.submit(&mut s, cmd);
    }
    assert!(c.raster.valid);
    assert_eq!(c.raster.vertex.p, [11., 12., 0.375, 2.]);
    assert_eq!(c.raster.distance, 0.5);
    assert_eq!(c.raster.vertex.vary[3], [0.25, 0.5, 0., 1.]);
    assert_eq!(c.raster_values(0xb04).unwrap().0, [0.5, 0.25, 1.5, 0.75]);
    c.submit(&mut s, RasterPos([1., 0., 0., 1.]));
    assert!(!c.raster.valid);
    let p = c.raster.vertex.p;
    // SAFETY: this is an empty image, including with large row skips.
    c.pixel_store(0xcf3, i32::MAX);
    unsafe { c.bitmap(&mut s, [0, 7], [0.; 2], [1., 2.], core::ptr::null()) };
    assert_eq!(c.raster.vertex.p, p);
    c.submit(&mut s, WindowPos([-1.25, 16., 3., 1.]));
    // SAFETY: no image data is required for a zero-height bitmap.
    unsafe { c.bitmap(&mut s, [2, 0], [1.; 2], [0.5, -1.], core::ptr::null()) };
    assert_eq!(c.raster.vertex.p, [-0.75, 15., 1., 1.]);
    assert!(c.raster.valid);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn bitmap_unpack_is_bounded_and_list_owns_the_exact_bits() {
    use crate::Command::*;
    let (mut c, mut s) = super::target();
    c.pixel_store(0xcf1, 1);
    c.pixel_store(0xcf2, 19);
    c.pixel_store(0xcf3, 1);
    c.pixel_store(0xcf4, 11);
    c.bind_buffer(UNPACK, 7);
    c.buffer_data(UNPACK, 12, 0x88e4, |b| {
        b.copy_from_slice(&[0, 0, 0, 0, 0, 0, 0xe8, 0x18, 0, 0, 0x78, 0x18]);
    });
    let draw = |c: &mut Context, s: &mut crate::Surface, offset: usize| {
        // SAFETY: all calls use offsets checked against the unpack buffer.
        unsafe { c.bitmap(s, [10, 2], [0.25, 0.75], [2., 3.], offset as *const u8) }
    };
    for offset in [2, usize::MAX] {
        draw(&mut c, &mut s, offset);
        assert_eq!(c.take_error(), INVALID_OPERATION);
    }
    assert!(!c.map_buffer(UNPACK, 0x88ba).is_null());
    draw(&mut c, &mut s, 1);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert!(c.unmap_buffer(UNPACK));
    assert_eq!(c.raster.vertex.p, [0., 0., 0., 1.]);
    c.new_list(1, 0x1301);
    draw(&mut c, &mut s, 1);
    c.end_list();
    // Floor both negative origins. Only the upper row remains visible.
    assert_eq!(c.raster.vertex.p, [2., 3., 0., 1.]);
    assert_eq!(
        &s.pixels()[240..249],
        &[0xffffff, 0xffffff, 0xffffff, 0, 0, 0, 0, 0xffffff, 0xffffff]
    );
    c.buffer_data(UNPACK, 12, 0x88e4, |b| b.fill(0));
    c.delete_buffer(7);
    for name in 0xcf1..=0xcf4 {
        c.pixel_store(name, 0);
    }
    c.submit(&mut s, Clear(0x4000));
    c.submit(&mut s, Color([1., 0., 0.]));
    c.submit(&mut s, WindowPos([4.5, 9.25, 0.25, 1.]));
    c.submit(&mut s, Color([0., 1., 0.]));
    c.submit(&mut s, Call(1));
    assert_eq!(c.raster.vertex.p, [6.5, 12.25, 0.25, 1.]);
    for (row, bits) in [(7, 0b1011100011), (6, 0b1111000011)] {
        for x in 0..10 {
            let red = bits & (512 >> x) != 0;
            assert_eq!(s.pixels()[row * 16 + 4 + x], if red { 0xff0000 } else { 0 });
        }
    }
    c.delete_lists(1, 1);
    c.submit(&mut s, Call(1));
    assert_eq!(c.raster.vertex.p, [6.5, 12.25, 0.25, 1.]);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn bitmap_selects_the_draw_framebuffer_on_replay_and_tests_its_depth() {
    use crate::Command::*;
    let (mut c, mut s) = super::target();
    c.new_list(7, 0x1300);
    // SAFETY: the four pixels occupy the high four bits of the only row.
    unsafe { c.bitmap(&mut s, [4, 1], [0.; 2], [1., 0.], [0xb0u8].as_ptr()) }
    c.end_list();
    let mut fb = 0;
    c.gen_framebuffers(1, |_, name| fb = name);
    c.bind_framebuffer(0x8d40, fb);
    c.submit(&mut s, Call(7));
    assert_eq!(c.take_error(), 0x506);
    assert_eq!(c.raster.vertex.p, [0., 0., 0., 1.]);
    for (point, format) in [(0x8ce0, 0x8058), (0x8d00, 0x81a5)] {
        let mut r = 0;
        c.gen_renderbuffers(1, |_, name| r = name);
        c.bind_renderbuffer(0x8d41, r);
        c.renderbuffer_storage(0x8d41, format, 8, 8);
        c.framebuffer_renderbuffer(0x8d40, point, 0x8d41, r);
    }
    for cmd in [
        Enable(0xb71, true),
        Clear(0x4100),
        Color([1., 0., 0.]),
        WindowPos([4., 1., 0.25, 1.]),
        Call(7),
        Color([0., 1., 0.]),
        WindowPos([5., 1., 0.75, 1.]),
        Call(7),
    ] {
        c.submit(&mut s, cmd);
    }
    c.read_surface(&mut s, |p| {
        assert_eq!(p.rgba(4, 1), [255, 0, 0, 255]);
        assert_eq!(p.rgba(5, 1), [0, 255, 0, 255]);
        assert_eq!(p.rgba(7, 1), [255, 0, 0, 255]);
        assert!((p.depth_at(7, 1) - 0.25).abs() < 0.00001);
    });
    assert!(s.pixels().iter().all(|&p| p == 0));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn raster_lighting_and_texture_coordinates_are_captured_before_bitmap() {
    use crate::Command::*;
    let (mut c, mut s) = super::target();
    c.bind_texture(0xde1, 7);
    c.image(0xde1, 0, 0x8058, [2, 1], 0, |x, _| {
        if x == 0 { [0, 0, 255, 255] } else { [255; 4] }
    });
    c.parameter(0xde1, 0x2800, 0x2600);
    c.parameter(0xde1, 0x2801, 0x2600);
    for cmd in [
        Enable(0xb50, true),
        Enable(0x4000, true),
        Material(0x404, 0x1602, [1., 0., 0., 1.]),
        Mode(0x1702),
        Translate([0.5, 0., 0.]),
        Tex([0.25, 0.5, 0., 1.]),
        Color([0.; 3]),
        RasterPos([0., 0., 0., 1.]),
        Material(0x404, 0x1602, [0., 1., 0., 1.]),
        Enable(0xde1, true),
        Color([1.; 3]),
    ] {
        c.submit(&mut s, cmd);
    }
    let draw = |c: &mut Context, s: &mut crate::Surface| {
        // SAFETY: exactly one source byte is addressed.
        unsafe { c.bitmap(s, [2, 1], [0.; 2], [0.; 2], [0xc0u8].as_ptr()) }
    };
    draw(&mut c, &mut s);
    assert_eq!(s.rgba(8, 8), [255, 0, 0, 255]);
    // WindowPos bypasses lighting and the texture matrix.
    c.submit(&mut s, WindowPos([10., 8., 0., 1.]));
    draw(&mut c, &mut s);
    assert_eq!(s.rgba(10, 8), [0, 0, 255, 255]);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn pixel_zoom_obeys_lower_left_centers_and_overlap_uses_a_snapshot() {
    use crate::Command::*;
    let (mut c, mut s) = super::target();
    let value = |x: usize, _: usize| [(x + 1) as u8, 0, 0, 255];
    c.submit(&mut s, WindowPos([0.5, 0.5, 0., 1.]));
    c.draw_pixels(&mut s, [5, 1], value);
    c.submit(&mut s, WindowPos([1., 0., 0., 1.]));
    c.submit(&mut s, CopyPixels([0, 0, 5, 1], 0x1800));
    assert_eq!(
        (0..6)
            .map(|x| s.rgba(x, 0)[0])
            .collect::<alloc::vec::Vec<_>>(),
        [1, 1, 2, 3, 4, 5]
    );
    c.submit(&mut s, WindowPos([2., 3., 0., 1.]));
    c.submit(&mut s, PixelZoom([-0.5, -1.5]));
    c.draw_pixels(&mut s, [4, 1], value);
    // The sample at x=1.5 belongs to [1.5,2) after reflection.
    assert_eq!(s.rgba(1, 1)[0], 1);
    assert_eq!(s.rgba(0, 2)[0], 3);
    assert_eq!(s.rgba(2, 2)[0], 0);
    c.submit(&mut s, PixelZoom([0., 1.]));
    c.draw_pixels(&mut s, [1, 1], value);
    assert_eq!(s.rgba(2, 3)[0], 0);
    c.draw_pixels(&mut s, [0, i32::MAX], |_, _| -> u8 { panic!() });
    c.draw_pixels(&mut s, [-1, 1], |_, _| -> u8 { panic!() });
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.submit(&mut s, CopyPixels([0, 0, i32::MAX, i32::MAX], 0x1800));
    assert_eq!(c.take_error(), crate::OUT_OF_MEMORY);
    assert_eq!(c.raster.vertex.p, [2., 3., 0., 1.]);
}

#[test]
fn pixel_lists_replay_at_current_position_and_ignore_client_storage_changes() {
    use crate::Command::*;
    let (mut c, mut s) = super::target();
    let mut src = [[255u8, 0, 0, 255], [0, 255, 0, 255]];
    c.new_list(1, 0x1300);
    c.draw_pixels(&mut s, [2, 1], |x, _| src[x]);
    c.end_list();
    src.fill([255; 4]);
    c.submit(&mut s, WindowPos([12., 1., 0., 1.]));
    c.submit(&mut s, PixelZoom([-3., 2.]));
    c.submit(&mut s, Call(1));
    assert_eq!(s.rgba(8, 1), [0, 255, 0, 255]);
    assert_eq!(s.rgba(9, 2), [255, 0, 0, 255]);
    c.submit(&mut s, Begin(4));
    c.submit(&mut s, Call(1));
    c.submit(&mut s, End);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.submit(&mut s, WindowPos([4., 1., 0., 1.]));
    c.submit(&mut s, Call(1));
    assert_eq!(s.rgba(0, 2), [0, 255, 0, 255]);
    assert_eq!(s.rgba(3, 2), [255, 0, 0, 255]);
    assert_eq!(c.take_error(), 0);
}
