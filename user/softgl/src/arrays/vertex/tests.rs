use super::VertexInput::{Float, Integer, Long};
use super::{Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE};
use core::ptr::null;

const ARRAY: u32 = 0x8892;
const ELEMENT: u32 = 0x8893;
const COPY: u32 = 0x8f36;

fn arrays(c: &mut Context) -> [u32; 2] {
    let mut names = [0; 2];
    c.gen_vertex_arrays(2, |i, name| names[i] = name);
    assert_eq!(c.take_error(), 0);
    names
}

#[test]
fn reserved_names_are_local_and_invalid_binds_preserve_state() {
    let mut c = Context::new(8, 8);
    let [a, b] = arrays(&mut c);
    assert!(!c.is_vertex_array(a));
    c.bind_vertex_array(a);
    c.bind_buffer(ELEMENT, 49);
    c.bind_vertex_array(a);
    c.delete_vertex_arrays(4, |i| [0, b, b, 999][i]);
    assert_eq!(c.take_error(), 0);
    c.bind_vertex_array(b);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(c.query(0x85b5).unwrap().0[0], a as i32);
    assert_eq!(c.query(0x8895).unwrap().0[0], 49);
    let mut other = Context::new(8, 8);
    assert!(!other.is_vertex_array(a));
    other.bind_vertex_array(a);
    assert_eq!(other.take_error(), INVALID_OPERATION);
    c.delete_vertex_arrays(-1, |_| panic!("negative count read a name"));
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert!(c.is_vertex_array(a));
    c.delete_vertex_arrays(1, |_| a);
    assert_eq!(c.query(0x85b5).unwrap().0[0], 0);
    assert_eq!(c.query(0x8895).unwrap().0[0], 0);
    assert!(c.is_buffer(49));
}

#[test]
fn reused_element_name_keeps_old_mapping_and_copies_independent() {
    let mut c = Context::new(8, 8);
    let [a, b] = arrays(&mut c);
    c.bind_vertex_array(a);
    c.bind_buffer(ELEMENT, 1);
    c.buffer_data(ELEMENT, 4, 0x88e4, |bytes| bytes.copy_from_slice(b"old!"));
    let old = c.buffers.active.element;
    c.bind_vertex_array(b);
    c.delete_buffer(1);
    assert!(!c.is_buffer(1));
    c.gen_buffers(1, |_, name| assert_eq!(name, 1));
    c.bind_buffer(COPY, 1);
    c.buffer_data(COPY, 4, 0x88e4, |bytes| bytes.fill(1));
    c.bind_vertex_array(a);
    assert_eq!(c.query(0x8895).unwrap().0[0], 1);
    assert_eq!(c.query(COPY).unwrap().0[0], 1);
    assert!(!c.map_buffer(COPY, 0x88b8).is_null());
    c.buffer_sub_data(ELEMENT, 0, 4, |bytes| assert_eq!(bytes, b"old!"));
    assert_eq!(c.take_error(), 0);
    assert!(c.unmap_buffer(COPY));
    // Same name and overlapping offsets, but separate stores.
    c.copy_buffer_sub_data(ELEMENT, COPY, 0, 0, 4);
    c.buffer_sub_data(COPY, 0, 4, |bytes| assert_eq!(bytes, b"old!"));
    assert_eq!(c.take_error(), 0);
    c.bind_buffer(ELEMENT, 1);
    assert_ne!(old, c.buffers.active.element);
    assert_eq!(c.buffers.objects[old - 1].bytes.capacity(), 0);
}

#[test]
fn last_disabled_pointer_releases_a_deleted_store() {
    let mut c = Context::new(8, 8);
    let [a, b] = arrays(&mut c);
    c.bind_buffer(ARRAY, 81);
    c.buffer_data(ARRAY, 32, 0x88e4, |bytes| bytes.fill(3));
    let slot = c.buffers.array;
    c.bind_vertex_array(a);
    c.attrib_pointer(2, 4, 0x1401, true, 0, null());
    c.bind_vertex_array(b);
    c.pointer(0x8074, 2, 0x1406, 8, null());
    c.bind_buffer(ELEMENT, 81);
    c.bind_vertex_array(0);
    c.delete_buffer(81);
    c.delete_vertex_arrays(1, |_| b);
    c.bind_vertex_array(a);
    assert_eq!(c.attrib_parameter(2, 0x889f), Some(81));
    assert_eq!(c.attrib_parameter(2, 0x886a), Some(1));
    assert_eq!(c.attrib_parameter(2, 0x8622), Some(0));
    assert_eq!(c.buffers.objects[slot - 1].bytes.len(), 32);
    c.attrib_pointer(2, 3, 0x1406, false, 0, null());
    assert_eq!(c.buffers.objects[slot - 1].bytes.capacity(), 0);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn named_arrays_reject_client_pointers_and_invalid_queries() {
    let mut c = Context::new(8, 8);
    let [a, _] = arrays(&mut c);
    let p = [0f32; 2];
    c.pointer(0x8074, 2, 0x1406, 0, p.as_ptr().cast());
    c.bind_vertex_array(a);
    assert_eq!(c.take_error(), 0);
    c.pointer(0x8074, 2, 0x1406, 0, p.as_ptr().cast());
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert!(c.buffers.active.fixed[0].ptr.is_null());
    assert_eq!(c.attrib_pointer_value(16, 0x8645), None);
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert_eq!(c.attrib_parameter(0, 0x8645), None);
    assert_eq!(c.take_error(), INVALID_ENUM);
    c.bind_vertex_array(0);
    assert_eq!(c.buffers.active.fixed[0].ptr, p.as_ptr().cast());
}

const SOURCE: u32 = 0x8f4f;
const OFFSET: u32 = 0x82d7;
const STRIDE: u32 = 0x82d8;

fn fetch(c: &Context, attr: usize, vertex: usize, instance: u32, base: u32) -> Option<[f32; 4]> {
    // Tests use buffer storage, except for the explicitly borrowed slice below.
    let values = unsafe { c.buffers.fetch(attr, vertex, instance, base, [0.; 4]) }?;
    // These binding tests compare small numeric values. The unaligned
    // field test below checks the full register words directly.
    let f = c.buffers.active.attributes[attr].format;
    Some(if f.input == Integer {
        values.map(|v| v.to_bits() as f32)
    } else {
        values
    })
}

#[test]
fn named_integer_formats_share_one_binding_without_switching_arrays() {
    let mut c = Context::new(8, 8);
    let mut vao = 0;
    c.create_vertex_arrays(1, |_, id| vao = id);
    assert!(c.is_vertex_array(vao));
    c.bind_buffer(ARRAY, 12);
    c.buffer_data(ARRAY, 12, 0x88e4, |b| {
        b.copy_from_slice(&[99, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10])
    });
    c.vertex_buffer(Some(vao), 11, 12, 2, 4);
    c.vertex_divisor(Some(vao), 11, 2);
    for (index, relative) in [(0, 0), (2, 2)] {
        c.vertex_format(Some(vao), index, 2, 0x1401, Integer, relative);
        c.vertex_attrib_binding(Some(vao), index, 11);
        c.enable_vertex_attrib(Some(vao), index, true);
        assert_eq!(c.named_attrib_parameter(vao, index, 0x88fd), Some(1));
        assert_eq!(c.named_attrib_parameter(vao, index, 0x88fe), Some(2));
        assert_eq!(c.named_attrib_parameter(vao, index, 0x889f), Some(12));
        assert_eq!(c.attrib_parameter(index, 0x88fd), Some(0));
    }
    assert_eq!(c.query(0x85b5).unwrap().0[0], 0);
    c.bind_vertex_array(vao);
    assert_eq!(fetch(&c, 0, 99, 1, 0), Some([1., 2., 0., 1.]));
    assert_eq!(fetch(&c, 2, 99, 1, 1), Some([7., 8., 0., 1.]));
    assert_eq!(fetch(&c, 0, 99, 2, 0), Some([5., 6., 0., 1.]));
    assert_eq!(fetch(&c, 2, 0, 4, 0), None);
    assert_eq!(fetch(&c, 0, 0, 2, u32::MAX), None);
    // A real zero stride is a constant source, independent of the divisor.
    c.vertex_buffer(None, 11, 12, 8, 0);
    assert_eq!(fetch(&c, 0, 0, 100, 0), Some([7., 8., 0., 1.]));
    assert_eq!(fetch(&c, 2, 0, 100, 0), Some([9., 10., 0., 1.]));
    c.attrib_divisor(0, 0);
    assert_eq!(fetch(&c, 0, 0, 0, 0), None);
    assert_eq!(c.attrib_parameter(2, 0x88fe), Some(2));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn multi_bind_skips_invalid_entries_and_never_creates_objects() {
    let mut c = Context::new(8, 8);
    c.vertex_buffers(None, 15, 2, |_| panic!("out of range"));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.vertex_buffers(None, 0, -1, |_| panic!("negative count"));
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.vertex_buffers(Some(888), 0, 1, |_| panic!("missing array"));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    let mut pending = 0;
    c.gen_buffers(1, |_, n| pending = n);
    c.vertex_buffer(None, 0, 80, 0, 4);
    c.vertex_buffer(None, 1, 81, 1, 5);
    c.vertex_buffer(None, 2, 82, 2, 6);
    c.vertex_buffers(None, 0, 3, |i| [(81, 3, 6), (pending, 4, 7), (80, 5, 8)][i]);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert!(!c.is_buffer(pending));
    assert_eq!(c.vertex_binding_parameter(None, 0, SOURCE), Some(81));
    assert_eq!(c.vertex_binding_parameter(None, 1, OFFSET), Some(1));
    assert_eq!(c.vertex_binding_parameter(None, 2, STRIDE), Some(8));
    c.vertex_buffers(None, 0, 3, |i| [(82, 7, 9), (81, -1, 1), (82, 8, 0)][i]);
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert_eq!(c.vertex_binding_parameter(None, 0, OFFSET), Some(7));
    assert_eq!(c.vertex_binding_parameter(None, 1, STRIDE), Some(5));
    assert_eq!(c.vertex_binding_parameter(None, 2, STRIDE), Some(0));
    c.vertex_buffer(None, 1, 89, 0, 2049);
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert!(!c.is_buffer(89));
    assert_eq!(c.vertex_binding_parameter(None, 1, SOURCE), Some(81));
    assert_eq!(c.query(0x8894).unwrap().0[0], 0);
}

#[test]
fn deleted_stores_survive_unreferenced_bindings_and_context_parking() {
    let mut c = Context::new(8, 8);
    let mut other = Context::new(8, 8);
    assert!(other.can_join_group());
    let mut vao = 0;
    c.create_vertex_arrays(1, |_, name| vao = name);
    c.bind_buffer(ARRAY, 1);
    c.buffer_data(ARRAY, 4, 0x88e4, |b| b.copy_from_slice(&[1, 2, 3, 4]));
    let old = c.buffers.array;
    c.vertex_buffer(Some(vao), 3, 1, 0, 4);
    c.vertex_buffer(Some(vao), 8, 1, 0, 0);
    c.vertex_attrib_binding(Some(vao), 3, 0);
    c.vertex_attrib_binding(Some(vao), 8, 0);
    c.bind_buffer(ARRAY, 0);
    // SAFETY: single-threaded ownership follows the tables on each switch.
    unsafe { c.transfer_shared(&mut other, false) };
    assert_eq!(other.buffers.objects[old - 1].parked, 2);
    other.delete_buffer(1);
    other.bind_buffer(ARRAY, 1);
    other.buffer_data(ARRAY, 4, 0x88e4, |b| b.fill(9));
    assert_ne!(other.buffers.array, old);
    unsafe { other.transfer_shared(&mut c, true) };
    drop(other);
    c.bind_vertex_array(vao);
    c.vertex_format(None, 2, 4, 0x1401, Integer, 0);
    c.enable_attrib(2, true);
    c.vertex_attrib_binding(None, 2, 8);
    assert_eq!(fetch(&c, 2, 600, 0, 0), Some([1., 2., 3., 4.]));
    c.vertex_buffer(None, 8, 1, 0, 0);
    assert_eq!(fetch(&c, 2, 600, 0, 0), Some([9.; 4]));
    assert_eq!(c.buffers.objects[old - 1].bytes.len(), 4);
    c.vertex_buffer(None, 3, 0, 0, 16);
    assert_eq!(c.buffers.objects[old - 1].bytes.capacity(), 0);
    c.delete_buffer(1);
    assert_eq!(fetch(&c, 2, 0, 0, 0), None);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn legacy_arguments_are_stable_across_rebinding_and_detach() {
    let mut c = Context::new(8, 8);
    let data = [1u8, 2, 3, 4, 5, 6, 7, 8];
    c.attrib_pointer(2, 2, 0x1401, false, 0, data.as_ptr());
    c.enable_attrib(2, true);
    assert_eq!(fetch(&c, 2, 1, 0, 0), Some([3., 4., 0., 1.]));
    c.vertex_format(None, 2, 2, 0x1401, Integer, 1);
    assert_eq!(fetch(&c, 2, 1, 0, 0), Some([4., 5., 0., 1.]));
    assert_eq!(c.attrib_parameter(2, 0x8624), Some(0));
    assert_eq!(c.vertex_binding_parameter(None, 2, STRIDE), Some(2));
    c.vertex_buffer(None, 2, 0, 1024, 16);
    assert_eq!(c.attrib_pointer_value(2, 0x8645), Some(data.as_ptr()));
    assert_eq!(fetch(&c, 2, 0, 0, 0), None);
    c.vertex_buffer(None, 2, 7, isize::MAX, 2048);
    assert_eq!(fetch(&c, 2, usize::MAX, 0, 0), None);
    assert_eq!(fetch(&c, 2, 0, 0, 0), None);
    assert_eq!(
        c.vertex_binding_parameter(None, 2, OFFSET),
        Some(isize::MAX as i64)
    );
    assert_eq!(c.take_error(), 0);
}

#[test]
fn packed_and_converted_fields_use_their_encoded_byte_width() {
    let mut c = Context::new(8, 8);
    c.bind_buffer(ARRAY, 21);
    c.enable_attrib(1, true);
    let mut decode = |kind, size, norm, word: u32| {
        c.buffer_data(ARRAY, 5, 0x88e4, |b| {
            b[1..].copy_from_slice(&word.to_le_bytes())
        });
        c.attrib_pointer(1, size, kind, norm, 0, 1usize as *const u8);
        assert_eq!(c.vertex_binding_parameter(None, 1, STRIDE), Some(4));
        assert_eq!(c.take_error(), 0);
        fetch(&c, 1, 0, 0, 0).unwrap()
    };
    assert_eq!(decode(0x1401, 0x80e1, true, 0xff0000ff), [0., 0., 1., 1.]);
    assert_eq!(decode(0x8368, 0x80e1, true, 0xc00003ff), [0., 0., 1., 1.]);
    assert_eq!(
        decode(0x8d9f, 4, true, 0x80000000 | (511 << 10) | 512),
        [-1., 1., 0., -1.]
    );
    assert_eq!(decode(0x8d9f, 4, false, 0xffffffff), [-1.; 4]);
    assert_eq!(
        decode(0x8c3b, 3, true, (15 << 6) | (16 << 17) | (14 << 27)),
        [1., 2., 0.5, 1.]
    );
    assert_eq!(
        decode(0x140c, 1, true, (-98304i32) as u32),
        [-1.5, 0., 0., 1.]
    );
    assert_eq!(
        decode(0x140b, 2, true, 0xbc000001),
        [f32::from_bits(103 << 23), -1., 0., 1.]
    );
    let v = decode(0x140b, 2, false, 0x7e007c00);
    assert!(v[0].is_infinite() && v[1].is_nan());
    c.vertex_format(None, 1, 4, 0x1401, Long, 0);
    assert_eq!(c.take_error(), INVALID_ENUM);
    c.vertex_format(None, 1, 0x80e1, 0x1401, Float(false), 0);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.vertex_format(None, 1, 4, 0x8c3b, Float(false), 0);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(c.attrib_parameter(1, 0x8625), Some(0x140b));
}

#[test]
fn named_commands_require_an_initialized_array_and_preserve_the_current_one() {
    let mut c = Context::new(8, 8);
    let [a, b] = arrays(&mut c);
    c.bind_vertex_array(a);
    c.enable_vertex_attrib(Some(b), 7, true);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert!(!c.is_vertex_array(b));
    c.bind_vertex_array(b);
    c.bind_vertex_array(a);
    c.vertex_format(Some(b), 7, 2, 0x1402, Integer, 0);
    c.vertex_buffer(Some(b), 5, 90, 12, 16);
    c.vertex_attrib_binding(Some(b), 7, 5);
    assert_eq!(c.attrib_parameter(7, 0x88fd), Some(0));
    assert_eq!(c.named_attrib_parameter(b, 7, 0x88fd), Some(1));
    assert_eq!(c.named_attrib_parameter(b, 7, 0x8623), Some(2));
    assert_eq!(c.named_attrib_parameter(b, 7, 0x8625), Some(0x1402));
    assert_eq!(c.named_attrib_parameter(b, 5, SOURCE), Some(90));
    assert_eq!(c.named_attrib_parameter(b, 7, 0x889f), Some(90));
    assert_eq!(c.take_error(), 0);
    c.vertex_array_element(b, 999);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.vertex_array_element(0, 90);
    assert_eq!(c.vertex_array_parameter(0, 0x8895), Some(90));
    assert_eq!(c.query(0x8895).unwrap().0[0], 0);
    assert_eq!(c.vertex_binding_parameter(Some(b), 5, STRIDE), None);
    assert_eq!(c.take_error(), INVALID_ENUM);
    assert_eq!(c.named_attrib_parameter(b, 5, OFFSET), None);
    assert_eq!(c.take_error(), INVALID_ENUM);
    c.delete_vertex_arrays(1, |_| b);
    assert_eq!(c.named_attrib_parameter(b, 7, 0x8623), None);
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

#[test]
fn mapped_input_validation_follows_the_selected_binding() {
    let mut c = Context::new(8, 8);
    let mut s = crate::Surface::default();
    assert!(s.resize(8, 8));
    c.bind_buffer(ARRAY, 12);
    c.buffer_data(ARRAY, 16, 0x88e4, |b| b.fill(0));
    c.vertex_buffer(None, 7, 12, 0, 16);
    c.vertex_attrib_binding(None, 2, 7);
    c.enable_attrib(2, true);
    assert!(!c.map_buffer(ARRAY, 0x88b8).is_null());
    // SAFETY: all enabled arrays refer to checked buffer storage.
    unsafe {
        c.draw(&mut s, 0, 0, 1, None);
    }
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.enable_attrib(2, false);
    unsafe {
        c.draw(&mut s, 0, 0, 1, None);
    }
    assert_eq!(c.take_error(), 0);
    assert!(c.unmap_buffer(ARRAY));
    c.enable_attrib(2, true);
    assert_eq!(fetch(&c, 2, 0, 0, 0), Some([0.; 4]));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn interleaved_validation_is_atomic_and_disabled_fields_retain_deleted_stores() {
    let mut c = Context::new(8, 8);
    let [a, b] = arrays(&mut c);
    c.bind_vertex_array(a);
    c.bind_buffer(ARRAY, 81);
    c.buffer_data(ARRAY, 128, 0x88e4, |bytes| bytes.fill(3));
    let slot = c.buffers.array;
    c.interleaved_arrays(0x2a2d, 0, null());
    c.bind_vertex_array(b);
    c.delete_buffer(81);
    c.bind_vertex_array(a);
    assert_eq!(c.take_error(), 0);
    // Offset zero is allowed for the first field but not the other
    // fields of a client array on this named VAO. No partial updates.
    c.interleaved_arrays(0x2a29, 0, null());
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(c.array_pointer(0x808e).unwrap() as usize, 44);
    assert!(c.is_enabled(0x8075));
    assert_eq!(c.array_query(0x889a), 81);
    c.bind_buffer(ARRAY, 82);
    c.interleaved_arrays(0x2a21, 0, null());
    assert_eq!(c.array_query(0x8896), 82);
    assert_eq!(c.array_query(0x8898), 81);
    assert!(!c.is_enabled(0x8076));
    assert_eq!(c.buffers.objects[slot - 1].bytes.len(), 128);
    c.interleaved_arrays(0x2a2c, 0, null());
    assert_eq!(c.buffers.objects[slot - 1].bytes.capacity(), 0);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn interleaving_does_not_modify_other_texture_units_or_allow_wrapping_offsets() {
    let mut c = Context::new(8, 8);
    c.bind_buffer(ARRAY, 7);
    c.interleaved_arrays(0x2a29, 32, 12 as *const u8);
    c.client_active_texture(0x84c2);
    c.interleaved_arrays(0x2a28, 0, 20 as *const u8);
    assert_eq!(c.array_pointer(0x8092).unwrap() as usize, 20);
    assert_eq!(c.array_query(0x8088), 4);
    c.interleaved_arrays(0x2a2d, 0, (usize::MAX - 15) as *const u8);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert_eq!(c.array_pointer(0x8092).unwrap() as usize, 20);
    c.client_active_texture(0x84c0);
    assert_eq!(c.array_pointer(0x8092).unwrap() as usize, 12);
    assert_eq!(c.array_query(0x808a), 32);
    assert!(c.is_enabled(0x8078));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn exact_unaligned_integer_fields_and_default_lanes() {
    let mut c = Context::new(1, 1);
    c.bind_buffer(0x8892, 1);
    c.enable_attrib(3, true);
    for (kind, bits, expected) in [
        (0x1400, 0x80u32, 0xffffff80),
        (0x1401, 0x80, 0x80),
        (0x1402, 0x8001, 0xffff8001),
        (0x1403, 0xffff, 0xffff),
        (0x1404, 0xff000001, 0xff000001),
        (0x1405, 0xffffffff, 0xffffffff),
    ] {
        let size = crate::arrays::width(kind);
        c.buffer_data(0x8892, (size + 1) as isize, 0x88e4, |b| {
            b[1..].copy_from_slice(&bits.to_le_bytes()[..size])
        });
        c.vertex_pointer(3, 1, kind, Integer, 0, 1usize as *const u8);
        // SAFETY: this VAO uses only a checked buffer binding.
        let fetch = |i| unsafe { c.buffers.fetch(3, i, 0, 0, [0.; 4]) };
        assert_eq!(fetch(0).unwrap().map(f32::to_bits), [expected, 0, 0, 1]);
        assert_eq!(fetch(1), None);
    }
}
