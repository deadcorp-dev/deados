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
fn section_query_metadata_matches_retained_full_and_compact_headers() {
    let mut raw = fixture();
    let opt = 0x98;
    put32(&mut raw, opt + 4, 0x200);
    put16(&mut raw, opt + 40, 10);
    put16(&mut raw, opt + 42, 1);
    put16(&mut raw, opt + 48, 6);
    put16(&mut raw, opt + 50, 3);
    put32(&mut raw, opt + 64, 0x1234abcd);
    put16(&mut raw, opt + 70, 0x140);
    put32(&mut raw, opt + 104, 0x01020304);
    let file = File::parse(&raw).unwrap();
    let expected = ImageMetadata {
        machine: 0x8664,
        dll_characteristics: 0x140,
        subsystem_major: 6,
        subsystem_minor: 3,
        os_major: 10,
        os_minor: 1,
        code_bytes: 0x200,
        loader_flags: 0x01020304,
        checksum: 0x1234abcd,
    };
    assert_eq!(file.image_metadata(), Ok(expected));
    let mut bitmap = vec![0; file.metadata_bitmap_bytes()];
    let bytes = file.select_metadata(&mut bitmap).unwrap();
    let mut packed = vec![0; bytes];
    file.pack_metadata(&bitmap, &mut packed).unwrap();
    let compact = File::parse_compact(&packed, raw.len()).unwrap();
    assert_eq!(compact.image_metadata(), Ok(expected));
    assert_eq!(compact.raw_length(), raw.len());
    assert_eq!(compact.preferred_base, file.preferred_base);
    assert_eq!(compact.entry_rva, file.entry_rva);
}
fn to_x86(mut raw: Vec<u8>) -> Vec<u8> {
    let optional = 0x98;
    put16(&mut raw, 0x84, 0x14c);
    put16(&mut raw, optional, 0x10b);
    put32(&mut raw, optional + 28, 0x400000);
    put32(&mut raw, optional + 72, 0x100000);
    put32(&mut raw, optional + 76, 0x1000);
    // PE32 directories and the section table start sixteen bytes earlier.
    raw.copy_within(optional + 112..optional + 240, optional + 96);
    raw.copy_within(optional + 240..optional + 320, optional + 224);
    put16(&mut raw, 0x94, 224);
    put32(&mut raw, optional + 92, 16);
    put32(&mut raw, 0x210, 0x401080);
    put32(&mut raw, 0x214, 0xaabbccdd);
    put16(&mut raw, 0x408, 0x3010);
    raw
}

#[test]
fn pe32_executable_and_resource_layouts_share_validated_geometry() {
    let mut raw = to_x86(fixture());
    let optional = 0x98;
    put32(&mut raw, optional + 96 + 16, 0x2000);
    put32(&mut raw, optional + 96 + 20, 12);
    let pe = File::parse(&raw).unwrap();
    assert_eq!(pe.machine(), Machine::I386);
    assert_eq!(pe.stack_reserve, 0x100000);
    assert_eq!(pe.stack_commit, 0x1000);
    assert_eq!(pe.preferred_base, 0x400000);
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
fn subpage_resource_views_require_matching_file_and_image_layouts() {
    let mut raw = to_x86(fixture());
    let opt = 0x98;
    let table = opt + 224;
    put32(&mut raw, opt + 32, 16);
    put32(&mut raw, opt + 36, 16);
    put32(&mut raw, opt + 56, 0x600);
    put32(&mut raw, table + 8, 0x200);
    put32(&mut raw, table + 12, 0x200);
    put32(&mut raw, table + 52, 0x400);
    let file = ResourceFile::parse(&raw).unwrap();
    assert_eq!(file.file_offset(0x410, 16), Ok(0x410));
    assert_eq!(File::parse(&raw).unwrap_err(), Error::Alignment);
    put32(&mut raw, opt + 36, 8);
    assert_eq!(ResourceFile::parse(&raw).unwrap_err(), Error::Alignment);
    put32(&mut raw, opt + 36, 16);
    put32(&mut raw, opt + 56, 0x700);
    put32(&mut raw, table + 52, 0x410);
    assert_eq!(ResourceFile::parse(&raw).unwrap_err(), Error::Section);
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
fn x86_imported_fixture() -> Vec<u8> {
    let mut raw = to_x86(imported_fixture());
    put32(&mut raw, 0x380, 0x11b0);
    put32(&mut raw, 0x384, 0x80000011);
    put32(&mut raw, 0x388, 0);
    put32(&mut raw, 0x38c, 0);
    put32(&mut raw, 0x3a8, 0x11223344);
    raw
}

#[test]
fn pe32_mapping_and_imports_use_only_four_byte_words() {
    let raw = x86_imported_fixture();
    let file = File::parse(&raw).unwrap();
    let mut memory = vec![0xa5; 0x3000];
    let mut mapped = file.map(&mut memory, 0x500000).unwrap();
    assert_eq!(mapped.entry(), Some(0x501000));
    assert_eq!(u32_at(mapped.bytes(), 0x1010), Ok(0x501080));
    assert_eq!(u32_at(mapped.bytes(), 0x1014), Ok(0xaabbccdd));
    let mut bindings = [Binding::EMPTY; 2];
    let mut seen = Vec::new();
    file.imports(|dll, symbol, rva| {
        assert_eq!(dll, "deados-runtime.dll");
        seen.push((symbol, rva));
        Ok(())
    })
    .unwrap();
    assert_eq!(
        seen,
        [
            (Symbol::Name("NtTest"), 0x11a0),
            (Symbol::Ordinal(17), 0x11a4)
        ]
    );
    let before = mapped.bytes().to_vec();
    assert_eq!(
        file.resolve_imports(&mut bindings, |_, _| Ok(1u64 << 32))
            .unwrap_err(),
        Error::Address
    );
    assert_eq!(mapped.bytes(), before);
    file.resolve_imports(&mut bindings, |_, symbol| {
        Ok(match symbol {
            Symbol::Name("NtTest") => 0x70001000,
            Symbol::Ordinal(17) => 0x70002000,
            _ => unreachable!(),
        })
    })
    .unwrap()
    .apply(&mut mapped)
    .unwrap();
    assert_eq!(u32_at(mapped.bytes(), 0x11a0), Ok(0x70001000));
    assert_eq!(u32_at(mapped.bytes(), 0x11a4), Ok(0x70002000));
    assert_eq!(u32_at(mapped.bytes(), 0x11a8), Ok(0x11223344));
    let mut refused = vec![0xa5; 0x3000];
    assert_eq!(
        file.map(&mut refused, 0x100000000).unwrap_err(),
        Error::Address
    );
    assert!(refused.iter().all(|b| *b == 0xa5));
    // Rebase downward: HIGHLOW arithmetic is modulo 2^32.
    let down = file.map(&mut refused, 0x300000).unwrap();
    assert_eq!(u32_at(down.bytes(), 0x1010), Ok(0x301080));
}

#[test]
fn riscv64_images_bind_relocate_and_check_instruction_alignment() {
    let mut raw = imported_fixture();
    put16(&mut raw, 0x84, 0x5064);
    let pe = File::parse(&raw).unwrap();
    assert_eq!(pe.machine(), Machine::Riscv64);
    let mut memory = vec![0; 0x3000];
    let mut image = pe.map(&mut memory, 0x180000000).unwrap();
    assert_eq!(u64_at(image.bytes(), 0x1010), Ok(0x180001080));
    let mut bindings = [Binding::EMPTY; 2];
    pe.resolve_imports(&mut bindings, |_, _| Ok(0x1_1234_5678))
        .unwrap()
        .apply(&mut image)
        .unwrap();
    assert_eq!(u64_at(image.bytes(), 0x11a0), Ok(0x1_1234_5678));
    // Compressed instructions make every even address a valid entry.
    put32(&mut raw, 0x98 + 16, 0x1002);
    assert_eq!(File::parse(&raw).unwrap().entry_rva, 0x1002);
    put32(&mut raw, 0x98 + 16, 0x1001);
    assert_eq!(File::parse(&raw).unwrap_err(), Error::Address);
}

#[test]
fn arm64_pe32plus_and_machine_format_mismatches() {
    let mut raw = imported_fixture();
    put16(&mut raw, 0x84, 0xaa64);
    raw[0x200..0x204].copy_from_slice(&0xd65f03c0u32.to_le_bytes()); // RET
    let pe = File::parse(&raw).unwrap();
    assert_eq!(pe.machine(), Machine::Arm64);
    assert_eq!(pe.image_metadata().unwrap().machine, 0xaa64);
    let mut memory = vec![0; 0x3000];
    let mut image = pe.map(&mut memory, 0x180000000).unwrap();
    assert_eq!(image.entry(), Some(0x180001000));
    assert_eq!(u64_at(image.bytes(), 0x1010), Ok(0x180001080));
    let mut bindings = [Binding::EMPTY; 2];
    pe.resolve_imports(&mut bindings, |_, _| Ok(0x1_1234_5678))
        .unwrap()
        .apply(&mut image)
        .unwrap();
    assert_eq!(u64_at(image.bytes(), 0x11a0), Ok(0x1_1234_5678));
    assert!(ResourceFile::parse(&raw).is_ok());
    let mut invalid = raw.clone();
    put32(&mut invalid, 0x98 + 16, 0x1001);
    assert_eq!(File::parse(&invalid).unwrap_err(), Error::Address);
    put16(&mut raw, 0x98, 0x10b);
    assert_eq!(File::parse(&raw).unwrap_err(), Error::OptionalHeader);
    put16(&mut raw, 0x84, 0xa641); // ARM64EC is not plain ARM64.
    assert_eq!(File::parse(&raw).unwrap_err(), Error::Machine);
    let mut x86 = to_x86(fixture());
    put16(&mut x86, 0x98, 0x20b);
    assert_eq!(File::parse(&x86).unwrap_err(), Error::OptionalHeader);
    put16(&mut x86, 0x98, 0x10b);
    put32(&mut x86, 0x98 + 28, 0xfffff000);
    assert_eq!(File::parse(&x86).unwrap_err(), Error::Address);
}

#[test]
fn pe32_and_arm64_compact_discovery_preserve_machine_and_patch_width() {
    struct Overlay(std::collections::BTreeMap<u32, [u8; 4096]>);
    impl PatchOverlay for Overlay {
        type Error = Error;
        fn page(&self, rva: u32) -> Option<&[u8; 4096]> {
            self.0.get(&rva)
        }
        fn page_mut(&mut self, rva: u32, prefix: &[u8]) -> Result<&mut [u8; 4096], Error> {
            Ok(self.0.entry(rva).or_insert_with(|| {
                let mut page = [0; 4096];
                page[..prefix.len()].copy_from_slice(prefix);
                page
            }))
        }
    }
    let mut arm = imported_fixture();
    put16(&mut arm, 0x84, 0xaa64);
    let mut riscv = imported_fixture();
    put16(&mut riscv, 0x84, 0x5064);
    for (raw, machine, base) in [
        (x86_imported_fixture(), Machine::I386, 0x500000),
        (arm, Machine::Arm64, 0x180000000),
        (riscv, Machine::Riscv64, 0x180000000),
    ] {
        let original = File::parse(&raw).unwrap();
        let mut staged = vec![0; raw.len()];
        let mut bitmap = vec![0; original.metadata_bitmap_bytes()];
        let size = loop {
            match discover_metadata(&staged, &bitmap) {
                Ok(n) => break n,
                Err(DiscoveryError::Need { offset, length }) => {
                    for page in offset / 4096..(offset + length).div_ceil(4096) {
                        let start = page * 4096;
                        let end = (start + 4096).min(raw.len());
                        staged[start..end].copy_from_slice(&raw[start..end]);
                        bitmap[page / 8] |= 1 << (page % 8);
                    }
                }
                Err(e) => panic!("{e:?}"),
            }
        };
        let mut packed = vec![0; size];
        pack_discovered_metadata(&staged, &bitmap, &mut packed).unwrap();
        let compact = File::parse_compact(&packed, raw.len()).unwrap();
        assert_eq!(compact.machine(), machine);
        let resolve = |_: &str, symbol| {
            Ok(match symbol {
                Symbol::Name(_) => 0x70001000,
                Symbol::Ordinal(_) => 0x70002000,
            })
        };
        let mut full = vec![0; original.image_bytes as usize];
        let mut bindings = [Binding::EMPTY; 2];
        original
            .resolve_imports(&mut bindings, resolve)
            .unwrap()
            .apply(&mut original.map(&mut full, base).unwrap())
            .unwrap();
        let mut bindings = [Binding::EMPTY; 2];
        let plan = compact
            .stream_layout(base)
            .unwrap()
            .bind(
                compact
                    .resolve_stream_imports(&mut bindings, resolve)
                    .unwrap(),
            )
            .unwrap();
        let mut pages = Overlay(Default::default());
        plan.patch_from(&mut pages, |rva, buffer| {
            let prefix = original.image_page_prefix(rva).ok_or(Error::Address)?;
            buffer.fill(0);
            buffer[..prefix.len()].copy_from_slice(prefix);
            Ok(())
        })
        .unwrap();
        for (rva, page) in pages.0 {
            assert_eq!(&page[..], &full[rva as usize..rva as usize + 4096]);
        }
    }
}

#[test]
fn wrong_machine_relocation_and_invalid_pe32_ordinal_refuse() {
    let mut raw = x86_imported_fixture();
    put16(&mut raw, 0x408, 0xa010);
    let file = File::parse(&raw).unwrap();
    let mut memory = vec![0xa5; 0x3000];
    assert_eq!(
        file.map(&mut memory, 0x500000).unwrap_err(),
        Error::Unsupported
    );
    assert!(memory.iter().all(|b| *b == 0xa5));
    put32(&mut raw, 0x384, 0x80010011);
    let file = File::parse(&raw).unwrap();
    assert_eq!(file.imports(|_, _, _| Ok(())), Err(Error::Import));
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

#[test]
fn prepared_exports_preserve_names_ordinals_and_partial_tables() {
    let mut raw = fixture();
    put32(&mut raw, 0x98 + 112, 0x1100);
    put32(&mut raw, 0x98 + 116, 0x100);
    put32(&mut raw, 0x310, 10);
    put32(&mut raw, 0x314, 3);
    put32(&mut raw, 0x318, 3);
    put32(&mut raw, 0x31c, 0x1140);
    put32(&mut raw, 0x320, 0x1150);
    put32(&mut raw, 0x324, 0x1160);
    for i in 0..3 {
        put32(&mut raw, 0x340 + i * 4, 0x1000 + i as u32);
        put32(&mut raw, 0x350 + i * 4, 0x1170 + i as u32 * 2);
        put16(&mut raw, 0x360 + i * 2, (2 - i) as u16);
    }
    raw[0x370..0x376].copy_from_slice(b"A\0C\0E\0");
    for last in [0x1174, 0x1170, 0x1172, u32::MAX] {
        put32(&mut raw, 0x358, last);
        let file = File::parse(&raw).unwrap();
        let prepared = file.prepare_exports();
        assert_eq!(prepared.sorted_exports, last == 0x1174);
        for name in ["", "A", "B", "C", "E", "F", "a"] {
            let symbol = Symbol::Name(name);
            assert_eq!(prepared.export(symbol), file.export(symbol));
        }
        assert_eq!(prepared.export(Symbol::Ordinal(11)), Ok(Export::Address(0x1001)));
        assert_eq!(prepared.export(Symbol::Name("A")), Ok(Export::Address(0x1002)));
    }
}

#[test]
fn sparse_patch_plan_matches_full_image_with_cross_page_and_overlapping_words() {
    // Raw data crosses a 4 KiB boundary; the remainder of the section is
    // virtual zero-fill. The relocation records deliberately overlap in
    // file order and the import writes overwrite their original targets.
    let mut raw = imported_fixture();
    let reloc = raw[0x400..0x600].to_vec();
    raw.resize(0x1600, 0);
    raw[0x400..0x1400].fill(0);
    raw[0x1400..0x1600].copy_from_slice(&reloc);
    let opt = 0x98;
    let text = opt + 240;
    let relocation = text + 40;
    put32(&mut raw, opt + 56, 0x4000);
    put32(&mut raw, text + 8, 0x2000);
    put32(&mut raw, text + 16, 0x1200);
    put32(&mut raw, relocation + 8, 28);
    put32(&mut raw, relocation + 12, 0x3000);
    put32(&mut raw, relocation + 20, 0x1400);
    put32(&mut raw, opt + 112 + 5 * 8, 0x3000);
    put32(&mut raw, opt + 116 + 5 * 8, 28);
    put32(&mut raw, 0x310, 0x1ffc); // IAT straddles the page
    raw[0x11fc..0x120c].copy_from_slice(&[0xb7; 16]);
    put32(&mut raw, 0x1400, 0x1000);
    put32(&mut raw, 0x1404, 16);
    for (i, entry) in [0xaff9, 0xa010, 0xaffe, 0xaff9].into_iter().enumerate() {
        put16(&mut raw, 0x1408 + 2 * i, entry);
    }
    put32(&mut raw, 0x1410, 0x2000);
    put32(&mut raw, 0x1414, 12);
    put16(&mut raw, 0x1418, 0xa004);
    put16(&mut raw, 0x141a, 0);
    let file = File::parse(&raw).unwrap();
    struct Overlay {
        pages: std::collections::BTreeMap<u32, [u8; 4096]>,
        limit: usize,
    }
    impl PatchOverlay for Overlay {
        type Error = Error;
        fn page(&self, rva: u32) -> Option<&[u8; 4096]> {
            self.pages.get(&rva)
        }
        fn page_mut(&mut self, rva: u32, prefix: &[u8]) -> Result<&mut [u8; 4096], Error> {
            if !self.pages.contains_key(&rva) && self.pages.len() == self.limit {
                return Err(Error::Storage);
            }
            Ok(self.pages.entry(rva).or_insert_with(|| {
                let mut page = [0; 4096];
                page[..prefix.len()].copy_from_slice(prefix);
                page
            }))
        }
    }
    for base in [file.preferred_base, 0x180010000, 0x100000000] {
        let mut binding = [Binding::EMPTY; 2];
        let imports = file
            .resolve_imports(&mut binding, |_, symbol| {
                Ok(match symbol {
                    Symbol::Name("NtTest") => 0x701001000,
                    Symbol::Ordinal(17) => 0x702002000,
                    _ => panic!("unexpected import"),
                })
            })
            .unwrap();
        let mut expected = vec![0; file.image_bytes as usize];
        let mut complete = file.map(&mut expected, base).unwrap();
        imports.apply(&mut complete).unwrap();
        let plan = file.layout(base).unwrap().bind(imports).unwrap();
        let mut overlay = Overlay {
            pages: Default::default(),
            limit: 1,
        };
        assert_eq!(plan.patch(&mut overlay), Err(Error::Storage));
        assert_eq!(overlay.pages.len(), 1);
        overlay.pages.clear();
        overlay.limit = 2;
        plan.patch(&mut overlay).unwrap();
        assert_eq!(overlay.pages.len(), 2, "only fixup/IAT target pages staged");
        for rva in (0..file.image_bytes).step_by(4096) {
            let mut actual = [0; 4096];
            if let Some(page) = overlay.page(rva) {
                actual.copy_from_slice(page);
            } else {
                let raw = plan.page_prefix(rva).unwrap();
                actual[..raw.len()].copy_from_slice(raw);
            }
            assert_eq!(
                &actual,
                &complete.bytes()[rva as usize..rva as usize + 4096]
            );
        }
    }
    // Without IAT overwrites both halves of the overlapping relocated
    // words must match the reference, including the high-dword carry.
    let mut reloc_only = raw.clone();
    put32(&mut reloc_only, opt + 112 + 8, 0);
    put32(&mut reloc_only, opt + 116 + 8, 0);
    let reloc_only = File::parse(&reloc_only).unwrap();
    let base = 0x240010000;
    let mut expected = vec![0; reloc_only.image_bytes as usize];
    let complete = reloc_only.map(&mut expected, base).unwrap();
    let plan = reloc_only
        .layout(base)
        .unwrap()
        .bind(
            reloc_only
                .resolve_imports(&mut [], |_, _| unreachable!())
                .unwrap(),
        )
        .unwrap();
    let mut overlay = Overlay {
        pages: Default::default(),
        limit: 2,
    };
    plan.patch(&mut overlay).unwrap();
    for (rva, page) in &overlay.pages {
        assert_eq!(page, &complete.bytes()[*rva as usize..*rva as usize + 4096]);
    }
    assert_eq!(overlay.pages.len(), 2);
    let mut raw2 = raw.clone();
    let other_file = File::parse(&raw2).unwrap();
    let mut scratch = [Binding::EMPTY; 2];
    let imports = other_file
        .resolve_imports(&mut scratch, |_, _| Ok(1))
        .unwrap();
    assert_eq!(
        file.layout(file.preferred_base)
            .unwrap()
            .bind(imports)
            .unwrap_err(),
        Error::Import
    );
    put16(&mut raw2, 0x1408, 0x3ffc);
    let invalid = File::parse(&raw2).unwrap();
    assert_eq!(
        invalid.layout(invalid.preferred_base).unwrap_err(),
        Error::Unsupported
    );
}

#[test]
fn compact_source_preserves_metadata_but_refuses_unretained_raw_bytes_and_mapping() {
    // Non-page-aligned raw sections, metadata strings spanning raw pages,
    // and a retained header separated from the metadata by a file hole.
    let base = imported_fixture();
    let mut raw = vec![0x5a; 0x8600];
    raw[..0x200].copy_from_slice(&base[..0x200]);
    raw[0x3e00..0x4000].copy_from_slice(&base[0x200..0x400]);
    raw[0x8400..0x8600].copy_from_slice(&base[0x400..0x600]);
    let o = 0x98;
    let t = o + 240;
    put32(&mut raw, o + 56, 0x6000);
    put32(&mut raw, t + 8, 0x3800);
    put32(&mut raw, t + 16, 0x3800);
    put32(&mut raw, t + 20, 0x3e00);
    put32(&mut raw, t + 40 + 12, 0x5000);
    put32(&mut raw, t + 40 + 20, 0x8400);
    put32(&mut raw, o + 112 + 5 * 8, 0x5000);
    // Exports elsewhere in the same large raw/text section.
    put32(&mut raw, o + 112, 0x4200);
    put32(&mut raw, o + 116, 0x100);
    let export = 0x7000; // rva 0x4200 -> 0x7000
    raw[export..export + 0x100].fill(0);
    put32(&mut raw, export + 16, 10);
    put32(&mut raw, export + 20, 2);
    put32(&mut raw, export + 24, 1);
    put32(&mut raw, export + 28, 0x4240);
    put32(&mut raw, export + 32, 0x4250);
    put32(&mut raw, export + 36, 0x4260);
    put32(&mut raw, export + 0x40, 0x1000);
    put32(&mut raw, export + 0x44, 0x4280);
    put32(&mut raw, export + 0x50, 0x4270);
    raw[export + 0x70..export + 0x77].copy_from_slice(b"NtTest\0");
    raw[export + 0x80..export + 0x8f].copy_from_slice(b"deados.NtOther\0");
    let file = File::parse(&raw).unwrap();
    let mut bitmap = vec![0; file.metadata_bitmap_bytes()];
    let need = file.select_metadata(&mut bitmap).unwrap();
    let mut packed = vec![0; need];
    file.pack_metadata(&bitmap, &mut packed).unwrap();
    let metadata = file.metadata_view(&packed).unwrap();
    assert!(metadata.full_bytes().is_none());
    assert_eq!(metadata.raw_length(), raw.len());
    assert_eq!(
        metadata.sections().collect::<Vec<_>>(),
        file.sections().collect::<Vec<_>>()
    );
    let imports = |file: File<'_>| {
        let mut found = Vec::new();
        file.imports(|library, symbol, rva| {
            found.push((
                std::string::String::from(library),
                std::format!("{symbol:?}"),
                rva,
            ));
            Ok(())
        })
        .unwrap();
        found
    };
    assert_eq!(imports(file), imports(metadata));
    for symbol in [
        Symbol::Ordinal(10),
        Symbol::Ordinal(11),
        Symbol::Name("NtTest"),
        Symbol::Name("Unknown"),
    ] {
        assert_eq!(file.export(symbol), metadata.export(symbol));
    }
    let range = metadata.image_page_range(0x3000).unwrap();
    assert_eq!(range, (0x5e00, 4096));
    assert_eq!(metadata.raw_range(range.0, range.1), Err(Error::Storage));
    assert_eq!(metadata.raw_range(0, 0x4000), Err(Error::Storage));
    assert_eq!(metadata.image_page_range(0x5000), Some((0x8400, 512)));
    assert_eq!(
        metadata.layout(file.preferred_base).unwrap_err(),
        Error::Storage
    );
    let mut out = vec![0xa5; file.image_bytes as usize];
    assert_eq!(
        metadata.map(&mut out, file.preferred_base).unwrap_err(),
        Error::Storage
    );
    assert!(out.iter().all(|b| *b == 0xa5));
    // Start with unrelated staging contents. Discovery may only inspect
    // pages fed by this loader loop, not any bytes left in the scratch area.
    let mut staged = vec![0xcc; raw.len()];
    let mut discovered = vec![0; file.metadata_bitmap_bytes()];
    let mut reads = 0;
    let packed_size = loop {
        match discover_metadata(&staged, &discovered) {
            Ok(size) => break size,
            Err(DiscoveryError::Need { offset, length }) => {
                let mut progress = false;
                for index in offset / 4096..(offset + length).div_ceil(4096) {
                    let mask = 1 << (index % 8);
                    if discovered[index / 8] & mask == 0 {
                        let start = index * 4096;
                        let end = (start + 4096).min(raw.len());
                        staged[start..end].copy_from_slice(&raw[start..end]);
                        discovered[index / 8] |= mask;
                        reads += 1;
                        progress = true;
                    }
                }
                assert!(progress);
            }
            Err(e) => panic!("unexpected discovery error {e:?}"),
        }
    };
    assert!(reads < raw.len().div_ceil(4096));
    assert_eq!(staged[0x5e00], 0xcc);
    let mut stream = vec![0; packed_size];
    pack_discovered_metadata(&staged, &discovered, &mut stream).unwrap();
    let streamed = File::parse_compact(&stream, raw.len()).unwrap();
    assert_eq!(imports(streamed), imports(file));
    assert_eq!(
        streamed.export(Symbol::Ordinal(11)),
        file.export(Symbol::Ordinal(11))
    );
    assert_eq!(streamed.raw_range(0x5e00, 4096), Err(Error::Storage));
    assert!(streamed.stream_layout(0x180000000).is_ok());
    assert_eq!(
        streamed.image_page_prefix(0x5000).unwrap(),
        file.image_page_prefix(0x5000).unwrap()
    );
    let mut scratch = [Binding::EMPTY; 2];
    let imports = streamed
        .resolve_stream_imports(&mut scratch, |_, _| Ok(0x70001000))
        .unwrap();
    assert!(
        streamed
            .stream_layout(0x180000000)
            .unwrap()
            .bind(imports)
            .is_ok()
    );
    let other = stream.clone();
    let other = File::parse_compact(&other, raw.len()).unwrap();
    let imports = other
        .resolve_stream_imports(&mut scratch, |_, _| Ok(1))
        .unwrap();
    assert_eq!(
        streamed
            .stream_layout(0x180000000)
            .unwrap()
            .bind(imports)
            .unwrap_err(),
        Error::Import
    );
    packed[file.metadata_bitmap_bytes()] ^= 1;
    assert_eq!(file.metadata_view(&packed).unwrap_err(), Error::Storage);
    // A broken unused export string must not be silently replaced by a
    // missing raw page: selection refuses and keeps the complete source.
    raw[export + 0x70] = 0;
    let file = File::parse(&raw).unwrap();
    assert!(file.select_metadata(&mut bitmap).is_err());
    // Streaming can retain malformed unused lookup data rather than
    // recapturing the complete file. Both lookup errors and the separate
    // ordinal forwarder remain identical to the full-source decoder.
    staged[export + 0x70] = 0;
    let size = discover_metadata(&staged, &discovered).unwrap();
    pack_discovered_metadata(&staged, &discovered, &mut stream[..size]).unwrap();
    let streamed = File::parse_compact(&stream[..size], raw.len()).unwrap();
    for symbol in [
        Symbol::Name("NtTest"),
        Symbol::Ordinal(10),
        Symbol::Ordinal(11),
    ] {
        assert_eq!(streamed.export(symbol), file.export(symbol));
    }
}
