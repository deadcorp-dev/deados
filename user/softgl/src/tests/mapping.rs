use super::{Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, Surface};
use core::ptr::{null, null_mut};

const ARRAY: u32 = 0x8892;
const READ: u32 = 0x8f36;
const WRITE: u32 = 0x8f37;

fn buffers() -> Context {
    let mut c = Context::new(8, 8);
    c.bind_buffer(READ, 1);
    c.bind_buffer(WRITE, 2);
    c.bind_buffer(ARRAY, 1);
    c.buffer_data(READ, 8, 0x88e4, |b| b.copy_from_slice(b"abcdefgh"));
    c.buffer_data(WRITE, 8, 0x88e4, |b| b.fill(0));
    assert_eq!(c.take_error(), 0);
    c
}

#[test]
fn mapping_follows_storage_through_rebind_growth_and_explicit_flush() {
    let mut c = buffers();
    let p = c.map_buffer_range(READ, 4, 3, 0x12);
    assert!(!p.is_null());
    c.bind_buffer(READ, 2);
    c.gen_buffers(128, |_, _| {});
    assert_eq!(c.buffer_pointer(READ, 0x88bd), Some(null_mut()));
    assert_eq!(c.buffer_pointer(ARRAY, 0x88bd), Some(p));
    // SAFETY: the three-byte write mapping is still live on object 1.
    unsafe { p.add(1).write(b'X') };
    c.flush_mapped_buffer_range(ARRAY, 1, 2);
    assert_eq!(c.take_error(), 0);
    c.flush_mapped_buffer_range(ARRAY, 4, 1);
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert!(c.unmap_buffer(ARRAY));
    c.buffer_sub_data(ARRAY, 5, 1, |b| assert_eq!(b, b"X"));
    assert_eq!(c.buffer_parameter(ARRAY, 0x88bb), Some(0x88b9));
    for key in [0x88bc, 0x911f, 0x9120, 0x9121] {
        assert_eq!(c.buffer_parameter(ARRAY, key), Some(0));
    }
    assert_eq!(c.take_error(), 0);
}

#[test]
fn mapped_sources_reject_access_until_replaced_or_deleted() {
    let mut c = buffers();
    let mut s = Surface::default();
    assert!(s.resize(8, 8));
    c.attrib_pointer(0, 2, 0x1406, false, 0, null());
    c.enable_attrib(0, true);
    c.pointer(0x8074, 2, 0x1406, 0, null());
    c.bind_buffer(ARRAY, 0);
    let p = c.map_buffer(READ, 0x88b8);
    assert!(!p.is_null());
    for generic in [true, false] {
        c.enable_attrib(0, generic);
        c.client(0x8074, !generic);
        // SAFETY: both descriptors refer to a buffer containing one vec2.
        unsafe { c.draw(&mut s, 0, 0, 1, None) };
        assert_eq!(c.take_error(), INVALID_OPERATION);
    }
    c.buffer_sub_data(READ, 0, 4, |_| panic!("unexpected transfer"));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.copy_buffer_sub_data(WRITE, READ, 0, 0, 1);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.buffer_data(READ, -1, 0x88e4, |_| panic!("unexpected replacement"));
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert_eq!(c.buffer_pointer(READ, 0x88bd), Some(p));
    c.buffer_data(READ, 16, 0x88e4, |b| b.fill(17));
    assert_eq!(c.buffer_pointer(READ, 0x88bd), Some(null_mut()));
    assert_eq!(c.buffer_parameter(READ, 0x88bb), Some(0x88ba));
    assert!(!c.map_buffer(READ, 0x88ba).is_null());
    c.bind_buffer(WRITE, 1);
    c.delete_buffer(1);
    assert_eq!(c.buffers.copy_read, 0);
    assert_eq!(c.buffers.copy_write, 0);
    assert_eq!(c.take_error(), 0);
    assert!(!c.unmap_buffer(WRITE));
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

#[test]
fn invalid_maps_and_copies_do_not_modify_either_store() {
    let mut c = buffers();
    assert!(c.map_buffer(READ, 0).is_null());
    assert_eq!(c.take_error(), INVALID_ENUM);
    for flags in [0, 5, 9, 17, 33, 64] {
        assert!(c.map_buffer_range(READ, 0, 1, flags).is_null());
        assert_eq!(
            c.take_error(),
            if flags == 64 {
                INVALID_VALUE
            } else {
                INVALID_OPERATION
            }
        );
    }
    for (offset, len) in [(-1, 1), (0, -1), (8, 1), (1, isize::MAX)] {
        assert!(c.map_buffer_range(READ, offset, len, 1).is_null());
        assert_eq!(c.take_error(), INVALID_VALUE);
        c.copy_buffer_sub_data(READ, WRITE, 0, offset, len);
        assert_eq!(c.take_error(), INVALID_VALUE);
    }
    c.copy_buffer_sub_data(READ, ARRAY, 0, 1, 5);
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.copy_buffer_sub_data(READ, ARRAY, 8, 8, 0);
    c.buffer_sub_data(READ, 0, 8, |b| assert_eq!(b, b"abcdefgh"));
    c.buffer_sub_data(WRITE, 0, 8, |b| assert_eq!(b, &[0; 8]));
    c.copy_buffer_sub_data(READ, WRITE, 1, 0, 4);
    c.copy_buffer_sub_data(WRITE, READ, 0, 4, 4);
    c.buffer_sub_data(READ, 0, 8, |b| assert_eq!(b, b"abcdbcde"));
    assert_eq!(c.take_error(), 0);
}
