use super::*;
use deados_bootinfo::Firmware;
use std::{vec, vec::Vec};

fn put(buf: &mut [u8], at: usize, value: usize) {
    buf[at..at + 8].copy_from_slice(&value.to_le_bytes());
}
fn sample() -> Vec<u8> {
    let mut data = vec![0u8; 4 * PAGE];
    data[..8].copy_from_slice(b"DBPK0001");
    put(&mut data, 8, 4 * PAGE | (PAGE << 32));
    put(&mut data, 16, 1 | (5 << 32));
    data[24..27].copy_from_slice(b"abc");
    let elf = &mut data[PAGE..2 * PAGE];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    put(elf, 16, 0x1003e0002);
    put(elf, 32, 64);
    put(elf, 52, 0x200380040);
    for (i, flags, offset, base, len, mem) in [
        (64, 5, 256, BASE, 64, PAGE),
        (120, 6, 320, BASE + PAGE, 0, TABLES + PAGE),
    ] {
        put(elf, i, 1 | (flags << 32));
        put(elf, i + 8, offset);
        put(elf, i + 16, if flags == 5 { base } else { IMAGE + base });
        put(elf, i + 24, base);
        put(elf, i + 32, len);
        put(elf, i + 40, mem);
        put(elf, i + 48, 1);
    }
    elf[256..264].copy_from_slice(b"DEADK001");
    put(elf, 264, BASE + 32);
    put(elf, 272, BASE + PAGE);
    put(elf, 280, BASE + PAGE + TABLES);
    put(&mut data, 2 * PAGE, 123 | (3 << 32));
    data[2 * PAGE + 8..2 * PAGE + 11].copy_from_slice(b"dll");
    data
}
const FB: Framebuffer = Framebuffer {
    rgb: false,
    address: 0xe0000000,
    pitch: 4096,
    width: 1024,
    height: 768,
};
const RAM: Region = Region {
    base: BASE as u64,
    length: 512 << 20,
    kind: 1,
};

#[test]
fn relocated_entry_bss_and_page_links() {
    let data = sample();
    let kernel = Package::parse(&data).unwrap().kernel;
    let mut memory = vec![0x77; kernel.size + 1];
    let slide = 3 * LARGE;
    let launch = kernel.load(&mut memory, BASE + slide).unwrap();
    let root = BASE + PAGE + slide;
    assert_eq!(launch.entry, BASE + 32 + slide);
    assert_eq!(launch.root, root);
    assert_eq!(launch.slide, slide);
    assert_eq!(&memory[..8], b"DEADK001");
    assert_eq!(memory[kernel.size - 1], 0);
    assert_eq!(memory[kernel.size], 0x77);
    assert_eq!(quad(&memory, PAGE), Ok(root + PAGE + 3));
    assert_eq!(
        quad(&memory, PAGE + 256 * 8),
        Ok((root + PAGE + 3) | (1 << 63))
    );
    assert_eq!(quad(&memory, 4 * PAGE), Ok(0x83));
    assert_eq!(quad(&memory, 8 * PAGE), Ok(slide | 0x83));
    assert_eq!(quad(&memory, 8 * PAGE + 8), Ok(0));
    assert!(kernel.load(&mut memory, BASE + PAGE).is_err());
    assert!(kernel.load(&mut memory, BASE + (1usize << 32)).is_err());
    assert!(kernel.load(&mut memory[..kernel.size - 1], BASE).is_err());
}

#[test]
fn native_handoff_replaces_stale_map_and_preserves_modules() {
    for firmware in [Firmware::Bios, Firmware::Uefi] {
        let data = sample();
        let package = Package::parse(&data).unwrap();
        assert_eq!(package.timeout, 5);
        let mut info = [0xa5; 1024];
        let mut out =
            Handoff::new(&mut info, package.default, FB, firmware, Some(&[42; 36])).unwrap();
        package.modules(&mut out, LARGE).unwrap();
        out.desktop((1366, 768)).unwrap();
        let long = out.finish([RAM, RAM].into_iter()).unwrap();
        let n = out.finish([RAM].into_iter()).unwrap();
        assert_eq!(long, n + 24);
        assert!(BootInfo::parse(&info[..n]).is_err());
        let boot = BootInfo::native(&info[..n]).unwrap();
        assert_eq!(boot.command(), "abc");
        assert_eq!(boot.firmware(), firmware);
        assert_eq!(boot.desktop(), Some((1366, 768)));
        assert_eq!(boot.framebuffer(), Some(FB));
        assert_eq!(boot.acpi_rsdp(), Some(&[42u8; 36][..]));
        assert!(boot.regions().eq([RAM]));
        let m = boot.modules().next().unwrap();
        assert_eq!(m.command, "dll");
        assert_eq!(m.start, (LARGE + 3 * PAGE) as u64);
        assert_eq!(m.end, m.start + 123);
        info[4] = 0;
        assert!(BootInfo::native(&info[..n]).is_err());
    }
}

#[test]
fn desktop_tag_is_optional_bounded_and_unique() {
    for sizes in [
        &[][..],
        &[(0, 768)],
        &[(1366, 8193)],
        &[(1366, 768), (1366, 768)],
    ] {
        let mut info = [0; 1024];
        let mut out = Handoff::new(&mut info, "", FB, Firmware::Bios, None).unwrap();
        for &size in sizes {
            out.desktop(size).unwrap();
        }
        let result = out.finish([RAM].into_iter());
        if sizes.is_empty() {
            let boot = BootInfo::native(&info[..result.unwrap()]).unwrap();
            assert_eq!(boot.desktop(), None);
        } else {
            assert_eq!(result, Err("invalid boot handoff"));
        }
    }
}

#[test]
fn reject_truncation_overflow_and_untrusted_tables() {
    let data = sample();
    for n in 0..data.len() {
        assert!(Package::parse(&data[..n]).is_err());
    }
    for (at, value) in [
        (0, 0),
        (8, usize::MAX),
        (16, 0),
        (16, 1 | (61 << 32)),
        (PAGE + 16, 0),
        (PAGE + 32, usize::MAX),
        (PAGE + 64 + 8, usize::MAX),
        (PAGE + 64 + 32, PAGE + 1),
        (PAGE + 120 + 24, BASE),
        (PAGE + 120 + 40, usize::MAX),
        (PAGE + 120, 1 | (4 << 32)),
        (PAGE + 120 + 48, 3),
        (PAGE + 64 + 48, PAGE),
        (PAGE + 264, BASE + 64),
        (PAGE + 272, BASE),
        (PAGE + 280, BASE + PAGE),
    ] {
        let mut bad = data.clone();
        put(&mut bad, at, value);
        assert!(Package::parse(&bad).is_err(), "field {at}");
    }
}

#[test]
fn reject_bad_modules_and_exhausted_buffers() {
    let mut info = [0; 512];
    assert!(Handoff::new(&mut info[..40], "", FB, Firmware::Bios, None).is_err());
    for field in [3 << 32, 1, (4 << 32) | 1, (3 << 32) | (PAGE + 1)] {
        let mut data = sample();
        put(&mut data, 2 * PAGE, field);
        let package = Package::parse(&data).unwrap();
        let mut out = Handoff::new(&mut info, "", FB, Firmware::Bios, None).unwrap();
        assert!(package.modules(&mut out, LARGE).is_err());
    }
    let data = sample();
    let package = Package::parse(&data).unwrap();
    for addr in [1, 1 << 32, usize::MAX] {
        let mut out = Handoff::new(&mut info, "", FB, Firmware::Bios, None).unwrap();
        assert!(package.modules(&mut out, addr).is_err());
    }
    let mut out = Handoff::new(&mut info, "", FB, Firmware::Bios, None).unwrap();
    assert!(out.finish([RAM; 32].into_iter()).is_err());
}

#[test]
fn bios_skips_holes_and_overlapping_reservations() {
    let hole = Region {
        base: (BASE + PAGE) as u64,
        length: PAGE as u64,
        kind: 2,
    };
    assert_eq!(bios_range(&[RAM, hole], BASE, INFO), Ok(BASE + LARGE));
    assert_eq!(bios_range(&[RAM, hole], BASE, PAGE), Ok(BASE));
    assert!(bios_range(&[RAM], BASE, 1usize << 32).is_err());
    assert!(bios_range(&[RAM], BASE + 1, PAGE).is_err());
    assert!(bios_range(&[hole], BASE, PAGE).is_err());
}
