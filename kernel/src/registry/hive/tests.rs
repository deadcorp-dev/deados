//! New REGF inventory, names, values and bounded semantic-reference traversal.
//! Existing project-authored synthetic fixtures are retained as regression
//! inputs for the public-format replacement reader. They are not imported
//! Windows hive bytes or a new source-blind authorship claim.
//! Format cross-reference: msuhanov/regf 88e878de51bae393143b0ac8daae6c2dfc256bf7;
//! see licenses/reactos/NOTICE.md for scope and history.
extern crate std;
use crate::registry::hive::{self, Error, Hive};
use std::{vec, vec::Vec};

const BASE: usize = 4096;
const NIL: u32 = u32::MAX;

fn put16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}
fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}
fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}
fn refresh_header(bytes: &mut [u8]) {
    // Independent fixture construction from the REGF header contract.
    let sum = bytes[..508].chunks_exact(4).fold(0u32, |sum, word| {
        sum ^ u32::from_le_bytes(word.try_into().unwrap())
    });
    put32(
        bytes,
        508,
        match sum {
            0 => 1,
            u32::MAX => u32::MAX - 1,
            other => other,
        },
    );
}

struct File {
    bytes: Vec<u8>,
    at: usize,
}
impl File {
    fn new() -> Self {
        let mut bytes = vec![0; 2 * BASE];
        bytes[..4].copy_from_slice(b"regf");
        put32(&mut bytes, 4, 7);
        put32(&mut bytes, 8, 7);
        put32(&mut bytes, 20, 1);
        put32(&mut bytes, 24, 5);
        put32(&mut bytes, 32, 1);
        put32(&mut bytes, 40, BASE as u32);
        put32(&mut bytes, 44, 1);
        bytes[BASE..BASE + 4].copy_from_slice(b"hbin");
        put32(&mut bytes, BASE + 8, BASE as u32);
        Self {
            bytes,
            at: BASE + 32,
        }
    }
    fn cell(&mut self, payload: &[u8]) -> u32 {
        let size = (payload.len() + 4 + 7) & !7;
        assert!(self.at + size + 8 <= self.bytes.len());
        let index = (self.at - BASE) as u32;
        put32(&mut self.bytes, self.at, (-(size as i32)) as u32);
        self.bytes[self.at + 4..self.at + 4 + payload.len()].copy_from_slice(payload);
        self.at += size;
        index
    }
    fn field(&mut self, cell: u32, offset: usize, value: u32) {
        put32(&mut self.bytes, BASE + cell as usize + 4 + offset, value);
    }
    fn finish(mut self, root: u32) -> Vec<u8> {
        put32(&mut self.bytes, 36, root);
        let remaining = self.bytes.len() - self.at;
        put32(&mut self.bytes, self.at, remaining as u32);
        refresh_header(&mut self.bytes);
        self.bytes
    }
}

fn nk(name: &[u8], compressed: bool, parent: u32) -> Vec<u8> {
    let mut data = vec![0; 76 + name.len()];
    data[..2].copy_from_slice(b"nk");
    put16(&mut data, 2, if compressed { 0x20 } else { 0 });
    data[4..12].copy_from_slice(&0x0123_4567_89ab_cdefu64.to_le_bytes());
    put32(&mut data, 16, parent);
    for offset in [28, 32, 40, 44, 48] {
        put32(&mut data, offset, NIL);
    }
    put16(&mut data, 72, name.len() as u16);
    data[76..].copy_from_slice(name);
    data
}
fn vk(name: &[u8], compressed: bool, kind: u32, length: u32, data: u32) -> Vec<u8> {
    let mut value = vec![0; 20 + name.len()];
    value[..2].copy_from_slice(b"vk");
    put16(&mut value, 2, name.len() as u16);
    put32(&mut value, 4, length);
    put32(&mut value, 8, data);
    put32(&mut value, 12, kind);
    put16(&mut value, 16, u16::from(compressed));
    value[20..].copy_from_slice(name);
    value
}
fn index(signature: &[u8; 2], cells: &[u32]) -> Vec<u8> {
    let stride = if matches!(signature, b"lh" | b"lf") {
        8
    } else {
        4
    };
    let mut data = vec![0; 4 + cells.len() * stride];
    data[..2].copy_from_slice(signature);
    put16(&mut data, 2, cells.len() as u16);
    for (at, cell) in cells.iter().enumerate() {
        put32(&mut data, 4 + at * stride, *cell);
        if stride == 8 {
            // Deliberately useless hint/hash: the actual NK name remains owner.
            put32(&mut data, 8 + at * stride, 0xdead_beef);
        }
    }
    data
}

struct Tree {
    bytes: Vec<u8>,
    root: u32,
    first: u32,
    value: u32,
}
fn tree() -> Tree {
    let mut file = File::new();
    let root = file.cell(&nk(b"ROOT", true, NIL));
    let first = file.cell(&nk(b"ASCII", true, root));
    let unicode = file.cell(&nk(&wide("\u{3a9}mega"), false, root));
    let latin = file.cell(&nk(b"caf\xe9", true, root));
    let li = file.cell(&index(b"li", &[first]));
    let lh = file.cell(&index(b"lh", &[unicode]));
    let lf = file.cell(&index(b"lf", &[latin]));
    let ri = file.cell(&index(b"ri", &[li, lh, lf]));
    file.field(root, 20, 3);
    file.field(root, 28, ri);
    // On-disk volatile metadata is not stable file storage.
    file.field(root, 24, 12);
    file.field(root, 32, 0x8000_0020);
    let default = file.cell(&vk(b"", true, 4, 0x8000_0004, 0x1234_5678));
    let payload = wide("Windows\0");
    let data = file.cell(&payload);
    let value = file.cell(&vk(
        &wide("\u{7248}\u{672c}"),
        false,
        1,
        payload.len() as u32,
        data,
    ));
    let binary = file.cell(&vk(b"caf\xe9", true, 0xdead_beef, 0x8000_0003, 0x00ff_7f00));
    let empty = file.cell(&vk(b"Empty", true, 3, 0, NIL));
    let list: Vec<_> = [default, value, binary, empty]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let list = file.cell(&list);
    file.field(root, 36, 4);
    file.field(root, 40, list);
    Tree {
        bytes: file.finish(root),
        root,
        first,
        value,
    }
}

#[test]
fn borrowed_hive_navigates_all_index_forms_and_preserves_names_and_value_bytes() {
    let file = tree();
    let hive = Hive::parse(&file.bytes).unwrap();
    assert_eq!(hive.header().signature, *b"regf");
    assert_eq!(hive.header().root_cell, file.root);
    assert_eq!(
        hive.header().checksum,
        hive::header_checksum(&file.bytes).unwrap()
    );
    assert_eq!(hive.bytes().as_ptr(), file.bytes.as_ptr());
    let root = hive.root().unwrap();
    assert_eq!(root.last_write_time(), 0x0123_4567_89ab_cdef);
    assert_eq!(root.parent_cell(), None);
    assert_eq!(root.volatile_subkey_count(), 12);
    let keys: Vec<_> = root.subkeys().unwrap().map(Result::unwrap).collect();
    assert_eq!(keys.len(), 3);
    assert_eq!(keys[0].cell(), file.first);
    assert!(keys[1].name().eq_utf16(&utf16("\u{3a9}mega")));
    assert!(keys[2].name().eq_utf16(&utf16("caf\u{e9}")));
    assert!(root.find(&utf16("ASCII")).unwrap().is_some());
    assert!(root.find(&utf16("ascii")).unwrap().is_none()); // explicitly exact API
    let mut decoded = [0xcccc; 8];
    assert_eq!(keys[2].name().copy_to(&mut decoded).unwrap(), 4);
    assert_eq!(&decoded[..4], &utf16("caf\u{e9}"));
    assert_eq!(decoded[4], 0xcccc);
    let mut short = [0xcccc; 2];
    assert_eq!(keys[2].name().copy_to(&mut short), Err(Error::Capacity));
    assert_eq!(short, [0xcccc; 2]);
    let values: Vec<_> = root.values().unwrap().map(Result::unwrap).collect();
    assert_eq!(values.len(), 4);
    assert!(values[0].name().is_empty());
    assert_eq!(
        root.find_value(&[]).unwrap().unwrap().data(),
        &0x1234_5678u32.to_le_bytes()
    );
    let text = root
        .find_value(&utf16("\u{7248}\u{672c}"))
        .unwrap()
        .unwrap();
    assert_eq!(text.cell(), file.value);
    assert_eq!(text.kind(), 1);
    assert_eq!(text.data(), wide("Windows\0"));
    assert_eq!(values[2].kind(), 0xdead_beef); // full DWORD type, not narrowed
    assert_eq!(values[2].data(), [0, 0x7f, 0xff]);
    assert!(values[3].data().is_empty());
    assert!(root.find_value(&utf16("absent")).unwrap().is_none());
    assert_eq!(&hive.allocated_cell(file.root).unwrap()[..2], b"nk");
    assert_eq!(hive.allocated_cell(file.root + 8), Err(Error::Cell));
}

#[test]
fn parse_checks_clean_header_and_complete_late_bin_cell_inventory() {
    let file = tree();
    let mut bytes = file.bytes.clone();
    bytes.resize(3 * BASE, 0);
    put32(&mut bytes, 40, (2 * BASE) as u32);
    bytes[2 * BASE..2 * BASE + 4].copy_from_slice(b"hbin");
    put32(&mut bytes, 2 * BASE + 4, BASE as u32);
    put32(&mut bytes, 2 * BASE + 8, BASE as u32);
    put32(&mut bytes, 2 * BASE + 32, (BASE - 32) as u32);
    refresh_header(&mut bytes);
    let hive = Hive::parse(&bytes).unwrap();
    assert_eq!(hive.bin_count(), 2);
    assert_eq!(
        hive.allocated_cell((BASE + 32) as u32),
        Err(Error::FreeCell)
    );
    let mut late = bytes.clone();
    // The root and entire first bin remain valid; the last cell crosses its bin.
    put32(&mut late, 2 * BASE + 32, BASE as u32);
    assert_eq!(Hive::parse(&late).unwrap_err(), Error::Geometry);
    put32(&mut late, 2 * BASE + 32, i32::MIN as u32);
    assert_eq!(Hive::parse(&late).unwrap_err(), Error::Geometry);
    let mut dirty = bytes.clone();
    put32(&mut dirty, 8, 8);
    refresh_header(&mut dirty);
    assert_eq!(Hive::parse(&dirty).unwrap_err(), Error::Dirty);
    let mut checksum = bytes.clone();
    checksum[12] ^= 1;
    assert_eq!(Hive::parse(&checksum).unwrap_err(), Error::Checksum);
    let mut offset = bytes.clone();
    put32(&mut offset, 2 * BASE + 4, 0);
    assert_eq!(Hive::parse(&offset).unwrap_err(), Error::Geometry);
    let mut future = bytes.clone();
    put32(&mut future, 24, 6);
    refresh_header(&mut future);
    assert_eq!(Hive::parse(&future).unwrap().header().minor, 6);
    put32(&mut future, 24, 7);
    refresh_header(&mut future);
    assert_eq!(Hive::parse(&future).unwrap_err(), Error::Version);
    assert_eq!(
        Hive::parse(&bytes[..bytes.len() - 1]).unwrap_err(),
        Error::Truncated
    );
}

#[test]
fn compressed_symbols_survive_insensitive_lookup_without_folding_latin_letters() {
    use crate::registry::{Error, Registry};

    let mut file = File::new();
    let root = file.cell(&nk(b"ROOT", true, NIL));
    let child = file.cell(&nk(b"Product\xae", true, root));
    let list = file.cell(&index(b"li", &[child]));
    file.field(root, 20, 1);
    file.field(root, 28, list);
    let bytes = file.finish(root);
    let mount = utf16("\\Registry\\Machine\\Software");
    let mut registry = Registry::<1>::new().unwrap();
    registry.mount(&mount, &bytes).unwrap();
    let key = registry.open(None, &mount, true).unwrap();
    let found = registry.open(Some(key), &utf16("PRODUCT\u{ae}"), true).unwrap();
    assert_eq!(found.view().cell(), child);
    assert!(registry.open(Some(key), &utf16("PRODUCT\u{ae}"), false).is_err());
    assert!(matches!(
        registry.open(Some(key), &utf16("caf\u{e9}"), true),
        Err(Error::Unsupported)
    ));
}

#[test]
fn registry_mount_identity_relative_lookup_and_key_grants_preserve_the_same_hive() {
    use crate::{
        objects::{HandleFlags, HandleTable, ObjectStore},
        registry::{READ, Registry},
        security::{Sid, Token},
    };
    let file = tree();
    let mount = utf16("\\Registry\\Machine\\Software");
    let mut registry = Registry::<1>::new().unwrap();
    registry.mount(&mount, &file.bytes).unwrap();
    let root = registry
        .open(None, &utf16("\\registry\\machine\\software"), true)
        .unwrap();
    let child = registry.open(Some(root), &utf16("ascii"), true).unwrap();
    assert_eq!(child.view().cell(), file.first);
    let mut name = [0; 80];
    let n = registry.full_name(child, &mut name).unwrap();
    assert_eq!(&name[..n], &utf16("\\Registry\\Machine\\Software\\ASCII"));
    assert!(registry.open(Some(root), &utf16("\\ASCII"), true).is_err());
    let mut foreign = Registry::<1>::new().unwrap();
    foreign.mount(&mount, &file.bytes).unwrap();
    assert!(foreign.open(Some(root), &utf16("ASCII"), true).is_err());
    let mut keys = ObjectStore::<_, 2>::new().unwrap();
    let key = keys.create(root).unwrap();
    let mut handles = HandleTable::<2>::new();
    let token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
    assert!(
        handles
            .open(&mut keys, &key, &token, 2, HandleFlags::default())
            .is_err()
    );
    let handle = handles
        .open(&mut keys, &key, &token, READ, HandleFlags::default())
        .unwrap();
    keys.release(key).unwrap();
    assert_eq!(
        keys.inspect(handles.reference(handle, 1).unwrap())
            .unwrap()
            .value(&[], true)
            .unwrap()
            .data()
            .as_slice(),
        Some(&0x12345678u32.to_le_bytes()[..])
    );
    assert!(handles.close(&mut keys, handle).unwrap().is_some());
    assert_eq!(keys.statistics().objects, 0);
}

#[test]
fn native_value_packets_preserve_short_buffers_odd_names_and_actual_data_windows() {
    use crate::registry::query::{Class, Information};
    let file = tree();
    let hive = Hive::parse(&file.bytes).unwrap();
    let root = hive.root().unwrap();
    let mut values = root.file_values().unwrap();
    let value = values.next().unwrap().unwrap();
    let information = Information::new(value, Class::Partial).unwrap();
    let packet = [0, 0, 0, 0, 4, 0, 0, 0, 4, 0, 0, 0, 0x78, 0x56, 0x34, 0x12];
    for supplied in 0..=20 {
        let mut out = [0xa5; 24];
        let count = information.copy_window(supplied, 0, &mut out).unwrap();
        assert_eq!(count, if supplied < 12 { 0 } else { supplied.min(16) });
        assert_eq!(&out[..count], &packet[..count]);
        assert!(out[count..].iter().all(|b| *b == 0xa5));
        assert_eq!(
            information.status(supplied),
            if supplied < 12 {
                0xc0000023
            } else if supplied < 16 {
                0x80000005
            } else {
                0
            }
        );
    }
    let unicode = values.next().unwrap().unwrap();
    let information = Information::new(unicode, Class::Basic).unwrap();
    let mut out = [0xa5; 20];
    assert_eq!(information.copy_window(15, 0, &mut out).unwrap(), 15);
    assert_eq!(&out[12..15], &[0x48, 0x72, 0]);
    assert_eq!(out[15], 0xa5);
    let information = Information::new(unicode, Class::Full).unwrap();
    let mut out = [0xa5; 48];
    let count = information.copy_window(48, 0, &mut out).unwrap();
    assert_eq!(u32::from_le_bytes(out[8..12].try_into().unwrap()), 24);
    assert_eq!(&out[24..count], &wide("Windows\0"));
    assert_eq!(out[count], 0xa5);
    let mut window = [0xa5; 6];
    assert_eq!(unicode.data().copy_window(3, &mut window).unwrap(), 6);
    assert_eq!(&window, &wide("Windows\0")[3..9]);
}

#[test]
fn segmented_values_copy_logical_windows_across_cell_boundaries_without_cell_padding() {
    use crate::registry::query::{Class, Information};
    const SEGMENT: usize = 0x3fd8;
    let mut file = File::new();
    file.bytes.resize(17 * BASE, 0);
    put32(&mut file.bytes, 40, (16 * BASE) as u32);
    put32(&mut file.bytes, BASE + 8, (16 * BASE) as u32);
    let root = file.cell(&nk(b"ROOT", true, NIL));
    let a = file.cell(&vec![0x11; SEGMENT]);
    let b = file.cell(&vec![0x22; SEGMENT]);
    let c = file.cell(&[0x33; 33]);
    let list = file.cell(
        &[a, b, c]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    let mut db = [0; 8];
    db[..2].copy_from_slice(b"db");
    put16(&mut db, 2, 3);
    put32(&mut db, 4, list);
    let db = file.cell(&db);
    let value = file.cell(&vk(b"Large", true, 3, (SEGMENT * 2 + 33) as u32, db));
    let values = file.cell(&value.to_le_bytes());
    file.field(root, 36, 1);
    file.field(root, 40, values);
    let bytes = file.finish(root);
    let value = Hive::parse(&bytes)
        .unwrap()
        .root()
        .unwrap()
        .file_values()
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    let mut output = [0xa5; 12];
    assert_eq!(value.data().copy_window(SEGMENT - 3, &mut output), Ok(12));
    assert_eq!(&output[..3], &[0x11; 3]);
    assert_eq!(&output[3..], &[0x22; 9]);
    let info = Information::new(value, Class::Partial).unwrap();
    assert_eq!(
        info.copy_window(info.needed() as usize, 12 + SEGMENT * 2 + 30, &mut output),
        Ok(3)
    );
    assert_eq!(&output[..3], &[0x33; 3]);
    assert_eq!(&output[3..], &[0x22; 9]);
}

#[test]
fn index_cycles_bad_parent_and_count_mismatch_are_errors_not_missing_keys() {
    let mut file = File::new();
    let root = file.cell(&nk(b"ROOT", true, NIL));
    let ri = file.cell(&index(b"ri", &[0]));
    file.field(ri, 4, ri);
    file.field(root, 20, 1);
    file.field(root, 28, ri);
    let bytes = file.finish(root);
    let key = Hive::parse(&bytes).unwrap().root().unwrap();
    let mut subkeys = key.subkeys().unwrap();
    assert_eq!(subkeys.next().unwrap().unwrap_err(), Error::Cycle);
    assert!(subkeys.next().is_none());
    assert_eq!(key.find(&utf16("missing")).unwrap_err(), Error::Cycle);

    let mut file = File::new();
    let root = file.cell(&nk(b"ROOT", true, NIL));
    let child = file.cell(&nk(b"Child", true, root));
    let leaf = file.cell(&index(b"li", &[child]));
    file.field(root, 20, 2);
    file.field(root, 28, leaf);
    let bytes = file.finish(root);
    let mut keys = Hive::parse(&bytes)
        .unwrap()
        .root()
        .unwrap()
        .subkeys()
        .unwrap();
    assert_eq!(keys.next().unwrap().unwrap().cell(), child);
    assert_eq!(keys.next().unwrap().unwrap_err(), Error::Count);
    assert!(keys.next().is_none());
    let mut wrong_parent = bytes.clone();
    put32(&mut wrong_parent, BASE + child as usize + 4 + 16, NIL);
    let key = Hive::parse(&wrong_parent).unwrap().root().unwrap();
    assert_eq!(
        key.subkeys().unwrap().next().unwrap().unwrap_err(),
        Error::Cycle
    );

    let mut file = File::new();
    let root = file.cell(&nk(b"ROOT", true, NIL));
    let child = file.cell(&nk(b"Child", true, root));
    let mut index_cell = file.cell(&index(b"li", &[child]));
    for _ in 0..hive::MAX_INDEX_DEPTH {
        index_cell = file.cell(&index(b"ri", &[index_cell]));
    }
    file.field(root, 20, 1);
    file.field(root, 28, index_cell);
    let bytes = file.finish(root);
    let key = Hive::parse(&bytes).unwrap().root().unwrap();
    assert_eq!(key.find(&utf16("missing")).unwrap_err(), Error::Capacity);
}

#[test]
fn unsupported_segmented_and_corrupt_value_references_never_become_empty_data() {
    let mut file = File::new();
    let root = file.cell(&nk(b"ROOT", true, NIL));
    let db = file.cell(&[b'd', b'b', 1, 0, 0xff, 0xff, 0xff, 0xff]);
    let value = file.cell(&vk(b"Large", true, 3, 0x3fd9, db));
    let list = file.cell(&value.to_le_bytes());
    file.field(root, 36, 1);
    file.field(root, 40, list);
    let bytes = file.finish(root);
    let key = Hive::parse(&bytes).unwrap().root().unwrap();
    let mut values = key.values().unwrap();
    assert_eq!(
        values.next().unwrap().unwrap_err(),
        Error::Unsupported("segmented value data")
    );
    assert!(values.next().is_none());
    assert_eq!(
        key.find_value(&utf16("Large")).unwrap_err(),
        Error::Unsupported("segmented value data")
    );
    let mut inline = bytes.clone();
    put32(&mut inline, BASE + value as usize + 4 + 4, 0x8000_0005);
    let key = Hive::parse(&inline).unwrap().root().unwrap();
    assert_eq!(
        key.values().unwrap().next().unwrap().unwrap_err(),
        Error::Geometry
    );
    let mut interior = bytes.clone();
    put32(&mut interior, BASE + list as usize + 4, value + 8);
    let key = Hive::parse(&interior).unwrap().root().unwrap();
    assert_eq!(
        key.values().unwrap().next().unwrap().unwrap_err(),
        Error::Cell
    );
    let mut odd_name = bytes;
    put16(&mut odd_name, BASE + value as usize + 4 + 2, 1);
    put16(&mut odd_name, BASE + value as usize + 4 + 16, 0);
    let key = Hive::parse(&odd_name).unwrap().root().unwrap();
    assert_eq!(
        key.values().unwrap().next().unwrap().unwrap_err(),
        Error::Name
    );
}
