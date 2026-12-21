extern crate std;
use super::*;
use std::vec::Vec;

pub(super) fn table(id: &[u8; 4], code: &[u8]) -> Vec<u8> {
    let mut block = std::vec![0;36];
    block[..4].copy_from_slice(id);
    block[4..8].copy_from_slice(&((36 + code.len()) as u32).to_le_bytes());
    block[8] = 2;
    block.extend_from_slice(code);
    block[9] = block.iter().copied().fold(0u8, u8::wrapping_sub);
    block
}

#[test]
fn sleep_packages_require_root_namespace_and_complete_encoding() {
    let literal = b"\x08_S5_\x12\x06\x02\x0a\x05\x0a\x06";
    for n in 1..literal.len() {
        assert!(Namespace::dsdt(&table(b"DSDT", &literal[..n])).is_err());
    }
    let dsdt = table(b"DSDT", literal);
    assert_eq!(Namespace::dsdt(&dsdt).unwrap().sleep_types(5), Some([5, 6]));
    for bad in [
        &b"\x08_S5_\x12\x04\x02\x0a\x08"[..],
        b"\x08_S5_\x12\x03\x02\x00",
        b"\x08_S5_\x12\x05\x02\x01\x00\x00",
        b"\x08_S5_\x12\x50\x00",
        b"\x08_S5_\x12\x05\x02\x0a\x08\x01",
    ] {
        assert!(Namespace::dsdt(&table(b"DSDT", bad)).is_err());
    }
    for prefix in [
        &b"\x08BUFF\x11\x0f\x0a\x0c"[..],
        b"\x10\x11_DEV",
        b"\x14\x12METH\x00",
    ] {
        let mut code = prefix.to_vec();
        code.extend_from_slice(literal);
        assert_eq!(
            Namespace::dsdt(&table(b"DSDT", &code))
                .unwrap()
                .sleep_types(5),
            None
        );
    }
    let code = [literal.as_slice(), literal.as_slice()].concat();
    assert!(matches!(
        Namespace::dsdt(&table(b"DSDT", &code)),
        Err(Error::Duplicate)
    ));
    let mut corrupt = dsdt;
    corrupt[9] ^= 1;
    assert!(matches!(Namespace::dsdt(&corrupt), Err(Error::Table)));
}

#[test]
fn root_scope_and_extended_package_length() {
    let mut body = b"\x10\x40\x04\\\0\x08\\_S3_\x12\x06\x04\x01\x01\x00\x00".to_vec();
    body.resize(65, 0xa3);
    let bytes = table(b"DSDT", &body);
    assert_eq!(
        Namespace::dsdt(&bytes).unwrap().sleep_types(3),
        Some([1, 1])
    );
}

#[test]
fn field_layout_counts_bits_and_stays_within_the_region() {
    let body = b"\x5b\x80REGN\x00\x00\x0a\x20\x5b\x81\x0eREGN\x10\x00\x40\x08DATA\x04";
    let dsdt = table(b"DSDT", body);
    let ns = Namespace::dsdt(&dsdt).unwrap();
    assert_eq!(
        ns.field(*b"DATA"),
        Ok(Some(Field {
            region: *b"REGN",
            space: 0,
            flags: 16,
            bit: 128,
            width: 4
        }))
    );
    assert_eq!(ns.field(*b"NONE"), Ok(None));
    let mut bad = body.to_vec();
    bad[9] = 16;
    let dsdt = table(b"DSDT", &bad);
    assert_eq!(
        Namespace::dsdt(&dsdt).unwrap().field(*b"DATA"),
        Err(Error::Encoding)
    );
}

#[test]
fn lid_needs_the_expected_path_and_a_read_only_method() {
    let device=b"\x5b\x82\x31LID_\x08_HID\x0cA\xd0\x0c\r\x14\x21_LID\x00\x70\\/\x05_SB_PCI0LPCBEC0_CLID\x60\xa4\x60";
    let aml = [&b"\x10\x39\\_SB_"[..], device].concat();
    let dsdt = table(b"DSDT", &aml);
    let lid = Namespace::dsdt(&dsdt).unwrap().lid().unwrap().unwrap();
    assert_eq!([lid.open(false), lid.open(true)], [false, true]);
    for name in [b"CLID", b"_HID", b"_LID"] {
        let mut bad = aml.clone();
        let pos = bad.windows(4).position(|w| w == name).unwrap();
        bad[pos] = b'X';
        let dsdt = table(b"DSDT", &bad);
        assert!(Namespace::dsdt(&dsdt).unwrap().lid().is_err());
    }
}

#[test]
fn supplemental_tables_cannot_add_regions_or_shadow_sleep() {
    let dsdt = table(b"DSDT", b"\x08_S5_\x12\x04\x02\x01\x00");
    for code in [
        &b"\x5b\x80REGN\x00\x00\x01"[..],
        b"\x08_S5_\x00",
        b"\x10\x05_SB_",
    ] {
        let ssdt = table(b"SSDT", code);
        assert!(Namespace::dsdt(&dsdt).unwrap().extend(&ssdt).is_err());
    }
}
