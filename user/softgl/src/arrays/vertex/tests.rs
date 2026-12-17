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
