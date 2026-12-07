extern crate std;
use super::*;
use std::{vec, vec::Vec};
fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn put64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}
fn fixture() -> Vec<u8> {
    let mut b = vec![0; 0x600];
    b[..2].copy_from_slice(b"MZ");
    put32(&mut b, 0x3c, 0x80);
    b[0x80..0x84].copy_from_slice(b"PE\0\0");
    put16(&mut b, 0x84, 0x8664);
    put16(&mut b, 0x86, 2);
    put16(&mut b, 0x94, 240);
    put16(&mut b, 0x96, 0x22);
    let o = 0x98;
    put16(&mut b, o, 0x20b);
    put32(&mut b, o + 16, 0x1000);
    put64(&mut b, o + 24, 0x140000000);
    put32(&mut b, o + 32, 0x1000);
    put32(&mut b, o + 36, 0x200);
    put32(&mut b, o + 56, 0x3000);
    put32(&mut b, o + 60, 0x200);
    put16(&mut b, o + 68, 2);
    put32(&mut b, o + 108, 16);
    let t = o + 240;
    b[t..t + 5].copy_from_slice(b".text");
    put32(&mut b, t + 8, 0x300);
    put32(&mut b, t + 12, 0x1000);
    put32(&mut b, t + 16, 0x200);
    put32(&mut b, t + 20, 0x200);
    put32(&mut b, t + 36, 0x60000020);
    let t = t + 40;
    b[t..t + 6].copy_from_slice(b".reloc");
    put32(&mut b, t + 8, 12);
    put32(&mut b, t + 12, 0x2000);
    put32(&mut b, t + 16, 0x200);
    put32(&mut b, t + 20, 0x400);
    put32(&mut b, t + 36, 0x42000040);
    put32(&mut b, o + 112 + 5 * 8, 0x2000);
    put32(&mut b, o + 116 + 5 * 8, 12);
    b[0x200] = 0xc3;
    put64(&mut b, 0x210, 0x140001080);
    put32(&mut b, 0x400, 0x1000);
    put32(&mut b, 0x404, 12);
    put16(&mut b, 0x408, 0xa010);
    b
}
#[test]
fn pe32_resource_layout_does_not_admit_x86_execution() {
    let mut raw = fixture();
    put16(&mut raw, 0x84, 0x14c);
    let optional = 0x98;
    put16(&mut raw, optional, 0x10b);
    put32(&mut raw, optional + 28, 0x400000);
    // PE32 data directories start sixteen bytes earlier than PE32+.
    raw.copy_within(optional + 112..optional + 240, optional + 96);
    put32(&mut raw, optional + 92, 16);
    put32(&mut raw, optional + 96 + 16, 0x2000);
    put32(&mut raw, optional + 96 + 20, 12);
    assert_eq!(File::parse(&raw).unwrap_err(), Error::Machine);
    let data = ResourceFile::parse(&raw).unwrap();
    assert_eq!(data.image_bytes(), 0x3000);
    assert_eq!(
        data.directory(2),
        Some(Directory {
            rva: 0x2000,
            bytes: 12
        })
    );
    assert_eq!(data.file_offset(0x2000, 12), Ok(0x400));
    assert_eq!(data.at_rva(0x2000, 12).unwrap(), &raw[0x400..0x40c]);
    assert_eq!(data.at_rva(0x1200, 1), Err(Error::Address));
}
#[test]
fn resource_only_view_ignores_entry_but_retains_checked_section_bounds() {
    let mut raw = fixture();
    put32(&mut raw, 0x98 + 16, 0xffffffff);
    assert_eq!(File::parse(&raw).unwrap_err(), Error::Address);
    assert!(ResourceFile::parse(&raw).is_ok());
    put32(&mut raw, 0x98 + 240 + 20, 0xfffffe00);
    assert!(ResourceFile::parse(&raw).is_err());
}
#[test]
fn constructs_zero_fill_and_relocates_actual_pointer_fields() {
    let raw = fixture();
    let pe = File::parse(&raw).unwrap();
    let mut storage = vec![0xa5; 0x3100];
    let image = pe.map(&mut storage, 0x180000000).unwrap();
    assert_eq!(image.entry(), Some(0x180001000));
    assert_eq!(image.bytes()[0x1000], 0xc3);
    assert_eq!(u64_at(image.bytes(), 0x1010).unwrap(), 0x180001080);
    assert!(image.bytes()[0x1200..0x2000].iter().all(|b| *b == 0));
    assert_eq!(&storage[0x3000..], &[0xa5; 0x100]);
}
#[test]
fn empty_fixup_table_and_stripped_preferred_base_have_distinct_contracts() {
    let mut raw = fixture();
    put32(&mut raw, 0x98 + 112 + 5 * 8, 0);
    put32(&mut raw, 0x98 + 116 + 5 * 8, 0);
    let mut storage = vec![0xa5; 0x3000];
    File::parse(&raw)
        .unwrap()
        .map(&mut storage, 0x180000000)
        .unwrap();
    assert_eq!(
        u64_at(&storage, 0x1010).unwrap(),
        0x140001080,
        "no declared fixup changes literal bytes"
    );
    put16(&mut raw, 0x96, 0x23);
    storage.fill(0xa5);
    assert_eq!(
        File::parse(&raw)
            .unwrap()
            .map(&mut storage, 0x180000000)
            .unwrap_err(),
        Error::MissingRelocations
    );
    assert!(storage.iter().all(|v| *v == 0xa5));
}
#[test]
fn unsupported_relocations_and_small_storage_never_modify_output() {
    let mut raw = fixture();
    put16(&mut raw, 0x408, 0x3010);
    let pe = File::parse(&raw).unwrap();
    let mut storage = vec![0xa5; 0x3000];
    assert_eq!(
        pe.map(&mut storage, 0x180000000).unwrap_err(),
        Error::Unsupported
    );
    assert!(storage.iter().all(|b| *b == 0xa5));
    assert_eq!(
        pe.map(&mut storage[..0x2000], 0x140000000).unwrap_err(),
        Error::Storage
    );
}
#[test]
fn malformed_headers_and_overlapping_sections_refuse() {
    let raw = fixture();
    for end in 0..raw.len() {
        let _ = File::parse(&raw[..end]);
    }
    let mut changed = raw.clone();
    put32(&mut changed, 0x98 + 240 + 40 + 12, 0x1000);
    assert_eq!(File::parse(&changed).unwrap_err(), Error::Overlap);
    let mut changed = raw;
    put32(&mut changed, 0x98 + 16, 0x2100);
    assert_eq!(File::parse(&changed).unwrap_err(), Error::Address);
}

fn imported_fixture() -> Vec<u8> {
    let mut raw = fixture();
    put32(&mut raw, 0x98 + 112 + 8, 0x1100);
    put32(&mut raw, 0x98 + 116 + 8, 40);
    put32(&mut raw, 0x300, 0x1180);
    put32(&mut raw, 0x30c, 0x1150);
    put32(&mut raw, 0x310, 0x11a0);
    raw[0x350..0x363].copy_from_slice(b"deados-runtime.dll\0");
    put64(&mut raw, 0x380, 0x11b0);
    put64(&mut raw, 0x388, (1 << 63) | 17);
    raw[0x3b2..0x3b9].copy_from_slice(b"NtTest\0");
    raw
}
#[test]
fn import_resolution_is_atomic_and_bound_to_the_actual_source_file() {
    let raw = imported_fixture();
    let file = File::parse(&raw).unwrap();
    let mut storage = vec![0; 0x3000];
    let mut mapped = file.map(&mut storage, file.preferred_base).unwrap();
    let before = mapped.bytes().to_vec();
    let mut scratch = [Binding::EMPTY; 2];
    let mut calls = 0;
    let result = file.resolve_imports(&mut scratch, |library, symbol| {
        calls += 1;
        assert_eq!(library, "deados-runtime.dll");
        match symbol {
            Symbol::Name("NtTest") => Ok(0x70001000),
            _ => Err(Error::Unresolved),
        }
    });
    assert_eq!(result.unwrap_err(), Error::Unresolved);
    assert_eq!(calls, 2);
    assert_eq!(mapped.bytes(), before);
    let imports = file
        .resolve_imports(&mut scratch, |_, symbol| {
            Ok(match symbol {
                Symbol::Name("NtTest") => 0x70001000,
                Symbol::Ordinal(17) => 0x70002000,
                _ => return Err(Error::Unresolved),
            })
        })
        .unwrap();
    imports.apply(&mut mapped).unwrap();
    assert_eq!(u64_at(mapped.bytes(), 0x11a0).unwrap(), 0x70001000);
    assert_eq!(u64_at(mapped.bytes(), 0x11a8).unwrap(), 0x70002000);
    let other = raw.clone();
    let other = File::parse(&other).unwrap();
    let mut second = vec![0; 0x3000];
    let mut second = other.map(&mut second, other.preferred_base).unwrap();
    assert_eq!(imports.apply(&mut second), Err(Error::Import));
}

#[test]
fn exports_distinguish_callable_addresses_from_explicit_forwarders() {
    let mut raw = fixture();
    put32(&mut raw, 0x98 + 112, 0x1100);
    put32(&mut raw, 0x98 + 116, 0x100);
    put32(&mut raw, 0x310, 10);
    put32(&mut raw, 0x314, 2);
    put32(&mut raw, 0x318, 1);
    put32(&mut raw, 0x31c, 0x1140);
    put32(&mut raw, 0x320, 0x1150);
    put32(&mut raw, 0x324, 0x1160);
    put32(&mut raw, 0x340, 0x1000);
    put32(&mut raw, 0x344, 0x1180);
    put32(&mut raw, 0x350, 0x1170);
    raw[0x370..0x377].copy_from_slice(b"NtTest\0");
    raw[0x380..0x38f].copy_from_slice(b"deados.NtOther\0");
    let file = File::parse(&raw).unwrap();
    assert_eq!(
        file.export(Symbol::Name("NtTest")),
        Ok(Export::Address(0x1000))
    );
    assert_eq!(
        file.export(Symbol::Ordinal(11)),
        Ok(Export::Forwarder("deados.NtOther"))
    );
    assert_eq!(file.export(Symbol::Ordinal(9)), Err(Error::Unresolved));
}
