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
    for flags in [0, 5, 9, 17, 33, 64, 65, 129, 256] {
        assert!(c.map_buffer_range(READ, 0, 1, flags).is_null());
        assert_eq!(
            c.take_error(),
            if flags == 256 {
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

// OpenGL 4.6 sections 6.2 and 6.3. Some Intel drivers accept the
// mutable persistent map and whole-store write tested here.
#[test]
fn storage_permissions_and_failed_replacements_preserve_the_old_map() {
    use crate::BufferTarget::Named;
    let mut c = buffers();
    assert_eq!(c.buffer_parameter(READ, 0x8220), Some(0x103));
    assert!(c.map_buffer_range(READ, 0, 4, 0x41).is_null());
    assert_eq!(c.take_error(), INVALID_OPERATION);
    let p = c.map_buffer(READ, 0x88b8);
    assert!(!p.is_null());
    for (n, flags) in [(0, 1), (-1, 1), (3, 16), (4, 64), (9, 129)] {
        c.buffer_storage(Named(1), n, flags, |_| panic!("invalid storage"));
        assert_eq!(c.take_error(), INVALID_VALUE);
        assert_eq!(c.buffer_pointer(ARRAY, 0x88bd), Some(p));
        assert_eq!(c.buffer_parameter(ARRAY, 0x821f), Some(0));
    }
    // A block allocation rounded up from isize::MAX exceeds Layout's
    // maximum size. Failure must not unmap or retire the original bytes.
    c.buffer_storage(READ, isize::MAX, 0, |_| panic!("overflow"));
    assert_eq!(c.take_error(), crate::OUT_OF_MEMORY);
    assert_eq!(c.buffer_pointer(ARRAY, 0x88bd), Some(p));
    c.buffer_storage(READ, 8, 1, |b| {
        // SAFETY: this is the still-live read map of the previous store.
        b.copy_from_slice(unsafe { core::slice::from_raw_parts(p, 8) })
    });
    assert_eq!(c.buffer_pointer(READ, 0x88bd), Some(null_mut()));
    assert_eq!(c.buffer_parameter(ARRAY, 0x821f), Some(1));
    assert_eq!(c.buffer_parameter(ARRAY, 0x8220), Some(1));
    assert!(c.map_buffer(Named(1), 0x88b9).is_null());
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.buffer_data(ARRAY, 0, 0x88e4, |_| panic!("immutable"));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.buffer_sub_data(READ, 0, 4, |_| panic!("no dynamic storage"));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.get_buffer_sub_data(READ, 0, 8, |b| assert_eq!(b, b"abcdefgh"));
    c.get_buffer_sub_data(READ, 7, 2, |_| panic!("block padding visible"));
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.copy_buffer_sub_data(WRITE, READ, 0, 2, 2);
    c.get_buffer_sub_data(Named(1), 0, 8, |b| assert_eq!(b, b"ab\0\0efgh"));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn persistent_access_depends_on_the_map_and_preserves_a_live_pointer() {
    use crate::BufferTarget::Named;
    let mut c = buffers();
    c.buffer_storage(READ, 70, 0x1c3, |b| b.fill(9));
    let p = c.map_buffer_range(READ, 3, 65, 3);
    assert!(!p.is_null());
    c.get_buffer_sub_data(READ, 3, 1, |_| panic!("ordinary map"));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert!(c.unmap_buffer(READ));
    let p = c.map_buffer_range(READ, 3, 65, 0xc3);
    assert!(!p.is_null());
    assert_eq!((p.addr() - 3) % 64, 0);
    c.create_buffers(64, |_, _| {});
    c.buffer_sub_data(READ, 4, 2, |b| b.copy_from_slice(b"ok"));
    c.copy_buffer_sub_data(Named(1), Named(2), 3, 0, 3);
    c.copy_buffer_sub_data(WRITE, READ, 0, 64, 3);
    c.copy_buffer_sub_data(READ, READ, 4, 16, 2);
    c.memory_barrier(0x4000);
    assert_eq!(c.buffer_pointer(READ, 0x88bd), Some(p));
    assert_eq!(c.take_error(), 0);
    // SAFETY: the live read/write mapping covers bytes 3 through 67.
    // These CPU reads follow the synchronous transfers above.
    unsafe {
        assert_eq!(p.add(13).cast::<[u8; 2]>().read_unaligned(), *b"ok");
        assert_eq!(
            p.add(61).cast::<[u8; 3]>().read_unaligned(),
            [9, b'o', b'k']
        );
        p.add(64).write(7);
    }
    c.get_buffer_sub_data(READ, 67, 1, |b| assert_eq!(b, &[7]));
    c.memory_barrier(0xffff_ffff);
    assert_eq!(c.take_error(), 0);
    c.memory_barrier(16);
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.delete_buffer(1);
    assert_eq!(c.buffer_parameter(Named(1), 0x8764), None);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert!(!c.is_buffer(1));
    c.gen_buffers(1, |_, n| assert_eq!(n, 1));
    c.buffer_storage(Named(1), 4, 0, |_| panic!("reserved only"));
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.bind_buffer(READ, 1);
    assert_eq!(c.buffer_parameter(Named(1), 0x821f), Some(0));
    assert_eq!(c.buffer_parameter(Named(1), 0x8220), Some(0));
    assert_eq!(c.buffer_pointer(Named(1), 0x88bd), Some(null_mut()));
}

#[test]
fn indexed_buffer_spans_check_bounds_before_reading_and_keep_valid_neighbors() {
    let mut c = Context::new(1, 1);
    let mut names = [0; 4];
    c.create_buffers(3, |i, id| names[i] = id);
    c.gen_buffers(1, |_, id| names[3] = id);
    let [a, b, d, reserved] = names;
    for (target, key, max) in [
        (0x90d2, 0x90d3, 0x90dd),
        (0x92c0, 0x92c1, 0x92dc),
        (0x8a11, 0x8a28, 0x8a2f),
        (0x8c8e, 0x8c8f, 0x8c8b),
    ] {
        let n = c.integer_values(max).unwrap().0[0] as u32;
        for (start, count, error) in [
            (0, -1, INVALID_VALUE),
            (n - 1, 2, INVALID_OPERATION),
            (u32::MAX, 1, INVALID_OPERATION),
        ] {
            c.bind_indexed_buffers(target, start, count, |_| unreachable!());
            assert_eq!(c.take_error(), error);
        }
        c.bind_indexed_buffers(target, n, 0, |_| unreachable!());
        c.bind_indexed_buffer(target, 1, b, Some((16, 20)));
        c.bind_buffer(target, a);
        assert_eq!(c.take_error(), 0);
        c.bind_indexed_buffers(target, 0, 3, |i| ([d, reserved, d][i], None));
        assert_eq!(c.take_error(), INVALID_OPERATION);
        assert!(!c.is_buffer(reserved));
        c.bind_indexed_buffers(target, 0, 3, |i| (a, Some(([0, 1, 32][i], 4))));
        assert_eq!(c.take_error(), INVALID_VALUE);
        for (i, id) in [a, b, a].into_iter().enumerate() {
            assert_eq!(c.indexed_query(key, i as u32).unwrap().0[0] as u32, id);
        }
        assert_eq!(c.integer_values(key).unwrap().0[0] as u32, a);
        c.bind_indexed_buffers(target, 0, 3, |_| (0, None));
        assert_eq!(c.indexed_query(key, 1).unwrap().0[0], 0);
        assert_eq!(c.integer_values(key).unwrap().0[0] as u32, a);
        c.bind_indexed_buffer(target, n, b, None);
        assert_eq!(c.take_error(), INVALID_VALUE);
    }
    c.bind_indexed_buffers(ARRAY, 0, 1, |_| unreachable!());
    assert_eq!(c.take_error(), INVALID_ENUM);
}

#[test]
fn indexed_offsets_preserve_pointer_width_and_invalid_ranges_preserve_state() {
    let mut c = Context::new(1, 1);
    c.gen_buffers(1, |_, id| assert_eq!(id, 1));
    let offset = isize::MAX & !255;
    c.bind_indexed_buffer(0x90d2, 0, 1, Some((offset, isize::MAX)));
    assert!(c.is_buffer(1));
    for (start, size) in [(-4, 4), (0, -1), (0, 0), (1, 17)] {
        c.bind_indexed_buffer(0x90d2, 0, 1, Some((start, size)));
        assert_eq!(c.take_error(), INVALID_VALUE);
        assert_eq!(c.indexed_query64(0x90d4, 0).unwrap().0[0], offset as i64);
        assert_eq!(
            c.indexed_query64(0x90d5, 0).unwrap().0[0],
            isize::MAX as i64
        );
    }
    assert_eq!(
        c.indexed_query(0x90d4, 0).unwrap().0[0],
        offset.min(i32::MAX as isize) as i32
    );
    assert_eq!(c.indexed_query(0x90d5, 0).unwrap().0[0], i32::MAX);
    c.bind_indexed_buffer(0x90d2, 0, 0, Some((-4, 0)));
    assert_eq!(c.take_error(), INVALID_VALUE);
    assert_eq!(c.indexed_query(0x90d3, 0).unwrap().0[0], 1);
    c.bind_indexed_buffer(0x90d2, 0, 0, Some((0, 0)));
    assert_eq!(c.take_error(), 0);
    assert_eq!(c.indexed_query64(0x90d4, 0).unwrap().0[0], 0);
}
