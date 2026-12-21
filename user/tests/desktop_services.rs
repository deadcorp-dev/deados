//! Native/guest probe for the public read-only PnP, tree and console APIs.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::{format, vec};
use core::ptr::{null, null_mut};
use win32::{cfgmgr32::*, comctl32::*, runtime::wide, *};
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn devices() {
    unsafe {
        let mut size = 0;
        require(
            CM_Get_Device_ID_List_SizeW(&mut size, null(), CM_GETIDLIST_FILTER_PRESENT) == 0
                && size > 1,
            10,
        );
        let mut ids = vec![0u16; size as usize];
        require(
            CM_Get_Device_ID_ListW(null(), ids.as_mut_ptr(), size, CM_GETIDLIST_FILTER_PRESENT)
                == 0,
            11,
        );
        require(ids.contains(&0) && ids[0] != 0, 12);
        let mut node = 0;
        require(CM_Locate_DevNodeW(&mut node, ids.as_ptr(), 0) == 0, 13);
        let (mut status, mut problem) = (0, 0);
        require(
            CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) == 0,
            14,
        );
        let (mut bytes, mut kind) = (0, 0);
        require(
            CM_Get_DevNode_Registry_PropertyW(
                node,
                CM_DRP_DEVICEDESC,
                &mut kind,
                null_mut(),
                &mut bytes,
                0,
            ) == CR_BUFFER_SMALL
                && bytes >= 2
                && bytes % 2 == 0,
            15,
        );
        let mut text = vec![0u16; bytes as usize / 2];
        require(
            CM_Get_DevNode_Registry_PropertyW(
                node,
                CM_DRP_DEVICEDESC,
                &mut kind,
                text.as_mut_ptr().cast(),
                &mut bytes,
                0,
            ) == 0
                && kind == 1
                && text[0] != 0,
            16,
        );
        require(
            CM_Locate_DevNodeW(&mut node, wide("DEADOS\\NO-SUCH-DEVICE\\99").as_ptr(), 0)
                == CR_NO_SUCH_DEVNODE,
            17,
        );
    }
}
/// QEMU fixture: an unbound Ethernet endpoint behind a PCI bridge,
/// AHCI and xHCI, together with the supported RTL8139 and block devices.
unsafe fn pci_fixture(sata: bool) {
    unsafe {
        let mut size = 0;
        require(
            CM_Get_Device_ID_List_SizeW(&mut size, null(), CM_GETIDLIST_FILTER_PRESENT) == 0,
            70,
        );
        let mut ids = vec![0u16; size as usize];
        require(
            CM_Get_Device_ID_ListW(null(), ids.as_mut_ptr(), size, CM_GETIDLIST_FILTER_PRESENT)
                == 0,
            71,
        );
        let mut pos = 0;
        let mut seen = 0;
        let mut blocks = 0;
        let mut satadisks = 0;
        let mut optical = 0;
        while pos < ids.len() && ids[pos] != 0 {
            let len = ids[pos..].iter().position(|&u| u == 0).unwrap();
            let id = win32::runtime::string(&ids[pos..pos + len]);
            let mut node = 0;
            require(
                CM_Locate_DevNodeW(&mut node, ids[pos..].as_ptr(), 0) == 0,
                72,
            );
            let (mut status, mut problem) = (0, 0);
            require(
                CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) == 0,
                73,
            );
            let mut bytes = 0;
            let mut kind = 0;
            require(
                CM_Get_DevNode_Registry_PropertyW(
                    node,
                    CM_DRP_HARDWAREID,
                    &mut kind,
                    null_mut(),
                    &mut bytes,
                    0,
                ) == CR_BUFFER_SMALL
                    && kind == 7,
                74,
            );
            let mut text = vec![0u16; bytes as usize / 2];
            require(
                CM_Get_DevNode_Registry_PropertyW(
                    node,
                    CM_DRP_HARDWAREID,
                    &mut kind,
                    text.as_mut_ptr().cast(),
                    &mut bytes,
                    0,
                ) == 0
                    && text.ends_with(&[0, 0]),
                75,
            );
            let hardware = win32::runtime::string(&text);
            let expected = match hardware.as_str() {
                "PCI\\VEN_8086&DEV_100E" | "PCI\\VEN_8086&DEV_10D3" => {
                    require(!id.contains("\\B00") && id.contains("\\B"), 76);
                    Some((1, "Net"))
                }
                "PCI\\VEN_8086&DEV_2922" => {
                    require(status & DN_STARTED != 0 && problem == 0, 85);
                    require(seen & 2 == 0, 86);
                    seen |= 2;
                    let mut service = [0u16; 32];
                    let mut size = 64;
                    require(
                        CM_Get_DevNode_Registry_PropertyW(
                            node,
                            CM_DRP_SERVICE,
                            &mut kind,
                            service.as_mut_ptr().cast(),
                            &mut size,
                            0,
                        ) == 0
                            && win32::runtime::string(&service) == "ahci",
                        87,
                    );
                    None
                }
                "DEADOS\\AHCI_SATA_DISK" if sata => {
                    require(
                        id.starts_with("AHCI\\S") && status & DN_STARTED != 0 && problem == 0,
                        88,
                    );
                    let mut model = [0u16; 64];
                    let mut size = 128;
                    require(
                        CM_Get_DevNode_Registry_PropertyW(
                            node,
                            CM_DRP_DEVICEDESC,
                            &mut kind,
                            model.as_mut_ptr().cast(),
                            &mut size,
                            0,
                        ) == 0
                            && win32::runtime::string(&model) == "QEMU HARDDISK",
                        91,
                    );
                    satadisks += 1;
                    None
                }
                "DEADOS\\AHCI_ATAPI" => {
                    require(status & DN_STARTED == 0 && problem == 28, 89);
                    optical += 1;
                    None
                }
                "PCI\\VEN_1B36&DEV_000D" => Some((4, "USB")),
                "PCI\\VEN_10EC&DEV_8139" => {
                    require(status & DN_STARTED != 0 && problem == 0, 77);
                    seen |= 8;
                    None
                }
                "PCI\\VEN_1AF4&DEV_1001" => {
                    require(status & DN_STARTED != 0 && problem == 0, 78);
                    blocks += 1;
                    None
                }
                _ => None,
            };
            if let Some((bit, class)) = expected {
                require(
                    status & 0x400 != 0 && status & DN_STARTED == 0 && problem == 28,
                    79,
                );
                require(seen & bit == 0, 80);
                seen |= bit;
                let mut bytes = 0;
                require(
                    CM_Get_DevNode_Registry_PropertyW(
                        node,
                        CM_DRP_SERVICE,
                        &mut kind,
                        null_mut(),
                        &mut bytes,
                        0,
                    ) == CR_NO_SUCH_VALUE,
                    81,
                );
                require(
                    CM_Get_DevNode_Registry_PropertyW(
                        node,
                        CM_DRP_CLASS,
                        &mut kind,
                        null_mut(),
                        &mut bytes,
                        0,
                    ) == CR_BUFFER_SMALL
                        && kind == 1,
                    82,
                );
                let mut text = vec![0u16; bytes as usize / 2];
                require(
                    CM_Get_DevNode_Registry_PropertyW(
                        node,
                        CM_DRP_CLASS,
                        &mut kind,
                        text.as_mut_ptr().cast(),
                        &mut bytes,
                        0,
                    ) == 0
                        && win32::runtime::string(&text) == class,
                    83,
                );
            }
            pos += len + 1;
        }
        require(
            seen == 15
                && if sata {
                    blocks == 0 && satadisks == 5
                } else {
                    blocks == 5
                },
            84,
        );
        if sata {
            require(optical <= 1, 90);
        }
    }
}
/// Independently authored partition-image fixture: use public PnP identity,
/// description, class, service and status, and verify mount exclusion.
unsafe fn partition_fixture(legacy: bool) {
    unsafe {
        let mut size = 0;
        require(
            CM_Get_Device_ID_List_SizeW(&mut size, null(), CM_GETIDLIST_FILTER_PRESENT) == 0,
            100,
        );
        let mut ids = vec![0u16; size as usize];
        require(
            CM_Get_Device_ID_ListW(null(), ids.as_mut_ptr(), size, CM_GETIDLIST_FILTER_PRESENT)
                == 0,
            101,
        );
        let mut pos = 0;
        let mut mbr = 0u32;
        let mut gpt = 0u32;
        let mut backup = 0u32;
        let mut rejected = 0;
        let mut seen = alloc::vec::Vec::new();
        while pos < ids.len() && ids[pos] != 0 {
            let len = ids[pos..].iter().position(|&c| c == 0).unwrap();
            let id = win32::runtime::string(&ids[pos..pos + len]);
            if id.contains("\\PART") {
                require(!seen.contains(&id), 102);
                let mut node = 0;
                require(
                    CM_Locate_DevNodeW(&mut node, ids[pos..].as_ptr(), 0) == 0,
                    103,
                );
                let property = |prop| {
                    let mut out = [0u16; 128];
                    let mut size = 256;
                    let mut kind = 0;
                    require(
                        CM_Get_DevNode_Registry_PropertyW(
                            node,
                            prop,
                            &mut kind,
                            out.as_mut_ptr().cast(),
                            &mut size,
                            0,
                        ) == 0,
                        104,
                    );
                    win32::runtime::string(&out)
                };
                require(
                    property(CM_DRP_CLASS) == "Volume" && property(CM_DRP_SERVICE) == "partmgr",
                    105,
                );
                let desc = property(CM_DRP_DEVICEDESC);
                let (mut status, mut problem) = (0, 0);
                require(
                    CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) == 0,
                    106,
                );
                if id.ends_with("PARTTABLE") {
                    require(
                        !legacy
                            && desc == "Invalid or ambiguous partition table (not mounted)"
                            && status & DN_STARTED == 0
                            && problem == 10,
                        107,
                    );
                    rejected += 1;
                } else {
                    require(status & DN_STARTED != 0 && problem == 0, 108);
                    // A prefix is published only after actual filesystem admission.
                    let letter = if desc.as_bytes().get(1) == Some(&b':') {
                        Some(desc.as_bytes()[0])
                    } else {
                        None
                    };
                    let desc = if letter.is_some() {
                        &desc[3..]
                    } else {
                        desc.as_str()
                    };
                    let m = match desc {
                        "MBR 1 FAT (FAT16) 32 MiB" => 1,
                        "MBR 5 FAT32 (FAT32) 64 MiB" => 2,
                        "MBR 6 Data (exFAT) 64 MiB" => 4,
                        _ => 0,
                    };
                    let prefix = if desc.starts_with("GPT backup ") {
                        "GPT backup "
                    } else {
                        "GPT "
                    };
                    let g = match desc.strip_prefix(prefix) {
                        Some("1 EFI System (FAT16) 32 MiB") => 1,
                        Some("2 MS reserved (unknown) 16 MiB") => 2,
                        Some("3 Basic data (NTFS) 64 MiB") => 4,
                        Some("4 Recovery (unknown) 16 MiB") => 8,
                        Some("5 Basic data (FAT16) 32 MiB") => 16,
                        _ => 0,
                    };
                    require(m != 0 || g != 0, 109);
                    let expected = if m != 0 {
                        Some(if legacy {
                            match m {
                                1 => b'D',
                                2 => b'H',
                                _ => b'I',
                            }
                        } else {
                            match m {
                                1 => b'E',
                                2 => b'F',
                                _ => b'H',
                            }
                        })
                    } else if g == 4 && prefix == "GPT " {
                        Some(if legacy { b'J' } else { b'D' })
                    } else {
                        None
                    };
                    require(letter == expected, 117);
                    if m != 0 {
                        require(mbr & m == 0, 110);
                        mbr |= m;
                    } else if prefix == "GPT backup " {
                        require(backup & g == 0, 111);
                        backup |= g;
                    } else {
                        require(gpt & g == 0, 112);
                        gpt |= g;
                    }
                }
                seen.push(id);
            }
            pos += len + 1;
        }
        require(
            mbr == 7
                && gpt == 31
                && if legacy {
                    backup == 0 && rejected == 0
                } else {
                    backup == 31 && rejected == 1
                },
            113,
        );
        let mask = GetLogicalDrives();
        require(mask & 0x7f8 == if legacy { 0x3f8 } else { 0xf8 }, 114);
        let unavailable = if legacy { b'K' } else { b'I' };
        let root = [u16::from(unavailable), 58, 92, 0];
        require(GetDriveTypeW(root.as_ptr()) == 1, 115);
        require(
            GetVolumeInformationW(
                root.as_ptr(),
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                0,
            ) == 0,
            116,
        );
    }
}
const VOLUME_LEN: usize = 8193;
fn volume_text(source: u8) -> [u8; VOLUME_LEN] {
    let mut bytes = core::array::from_fn(|i| {
        if i % 64 == 63 {
            b'\n'
        } else {
            b'A' + ((i + usize::from(source)) % 26) as u8
        }
    });
    let text = b"DeadOS read-only partition verification. Source volume: ";
    bytes[..text.len()].copy_from_slice(text);
    bytes[text.len()] = source;
    bytes[text.len() + 1] = b'\n';
    bytes
}
unsafe fn volume_seed() {
    unsafe {
        for source in b'D'..=b'G' {
            let path = wide(&format!("{}:\\VOLTEST.TXT", source as char));
            let f = CreateFileW(path.as_ptr(), 0xc0000000, 3, null(), 1, 0x80, null_mut());
            require(f as isize != -1, 120);
            let content = volume_text(source);
            let mut done = 0;
            require(
                WriteFile(
                    f,
                    content.as_ptr().cast(),
                    VOLUME_LEN as u32,
                    &mut done,
                    null_mut(),
                ) != 0
                    && done as usize == VOLUME_LEN,
                121,
            );
            require(FlushFileBuffers(f) != 0 && CloseHandle(f) != 0, 122);
        }
    }
}
unsafe fn volume_fixture(legacy: bool) {
    let assignments = if legacy {
        [
            (b'D', b'D', "FAT"),
            (b'H', b'E', "FAT32"),
            (b'I', b'G', "exFAT"),
            (b'J', b'F', "NTFS"),
        ]
    } else {
        [
            (b'D', b'F', "NTFS"),
            (b'E', b'D', "FAT"),
            (b'F', b'E', "FAT32"),
            (b'H', b'G', "exFAT"),
        ]
    };
    unsafe {
        volume_files(&assignments, legacy);
    }
}
unsafe fn volume_files(assignments: &[(u8, u8, &str)], legacy: bool) {
    unsafe {
        let mut drive_strings = [0u16; 128];
        let n = GetLogicalDriveStringsW(128, drive_strings.as_mut_ptr());
        require(n != 0 && n < 128, 123);
        for &(letter, source, filesystem) in assignments {
            let root = wide(&format!("{}:\\", letter as char));
            require(
                drive_strings[..n as usize]
                    .chunks_exact(4)
                    .any(|s| s == &root[..4]),
                124,
            );
            let mut flags = 0;
            let mut fs = [0u16; 32];
            require(
                GetDriveTypeW(root.as_ptr()) == 3
                    && GetVolumeInformationW(
                        root.as_ptr(),
                        null_mut(),
                        0,
                        null_mut(),
                        null_mut(),
                        &mut flags,
                        fs.as_mut_ptr(),
                        32,
                    ) != 0
                    && flags & 0x80000 != 0
                    && win32::runtime::string(&fs) == filesystem,
                125,
            );
            require(GetFileAttributesW(root.as_ptr()) & 16 != 0, 126);
            let path = wide(&format!("{}:\\VOLTEST.TXT", letter as char));
            require(GetFileAttributesW(path.as_ptr()) != u32::MAX, 127);
            let mut find: win32::FindData = core::mem::zeroed();
            let search = FindFirstFileW(path.as_ptr(), &mut find);
            require(
                search as isize != -1
                    && win32::runtime::string(&find.file_name).eq_ignore_ascii_case("VOLTEST.TXT"),
                128,
            );
            require(FindClose(search) != 0, 129);
            let f = CreateFileW(path.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
            require(f as isize != -1, 130);
            let mut len = 0;
            require(
                GetFileSizeEx(f, &mut len) != 0 && len == VOLUME_LEN as i64,
                131,
            );
            let expected = volume_text(source);
            let mut content = [0u8; VOLUME_LEN];
            let mut done = 0;
            require(
                ReadFile(
                    f,
                    content.as_mut_ptr().cast(),
                    VOLUME_LEN as u32,
                    &mut done,
                    null_mut(),
                ) != 0
                    && done as usize == VOLUME_LEN
                    && content == expected,
                132,
            );
            require(
                ReadFile(f, content.as_mut_ptr().cast(), 1, &mut done, null_mut()) != 0
                    && done == 0,
                133,
            );
            require(
                SetFilePointerEx(f, 4093, null_mut(), 0) != 0
                    && ReadFile(f, content.as_mut_ptr().cast(), 17, &mut done, null_mut()) != 0
                    && done == 17
                    && content[..17] == expected[4093..4110],
                134,
            );
            // Section/page-in path must use the same read-only partition owner.
            let mapping = CreateFileMappingW(f, null(), 2, 0, 0, null());
            require(!mapping.is_null(), 135);
            let view = MapViewOfFile(mapping, 4, 0, 0, 0);
            require(!view.is_null(), 136);
            require(
                core::slice::from_raw_parts(view.cast::<u8>(), VOLUME_LEN) == &expected,
                137,
            );
            require(MapViewOfFile(mapping, 2, 0, 0, 0).is_null(), 138);
            require(UnmapViewOfFile(view) != 0 && CloseHandle(mapping) != 0, 139);
            require(
                CreateFileMappingW(f, null(), 4, 0, 0, null()).is_null(),
                140,
            );
            require(
                WriteFile(f, b"x".as_ptr().cast(), 1, &mut done, null_mut()) == 0
                    && SetEndOfFile(f) == 0,
                141,
            );
            require(CloseHandle(f) != 0, 142);
            for (access, disposition) in [(0x40000000, 3), (0x40000000, 2), (0x40000000, 5)] {
                require(
                    CreateFileW(
                        path.as_ptr(),
                        access,
                        3,
                        null(),
                        disposition,
                        0x80,
                        null_mut(),
                    ) as isize
                        == -1,
                    143,
                );
            }
            let fresh = wide(&format!("{}:\\DENIED.TXT", letter as char));
            require(
                CreateFileW(fresh.as_ptr(), 0x40000000, 3, null(), 1, 0x80, null_mut()) as isize
                    == -1,
                144,
            );
            require(
                DeleteFileW(path.as_ptr()) == 0
                    && MoveFileExW(path.as_ptr(), fresh.as_ptr(), 0) == 0
                    && CreateDirectoryW(fresh.as_ptr(), null()) == 0,
                145,
            );
            require(
                GetFileAttributesW(fresh.as_ptr()) == u32::MAX
                    && GetFileAttributesW(path.as_ptr()) != u32::MAX,
                146,
            );
        }
        let raw = wide(if legacy { "E:\\" } else { "G:\\" });
        let mut flags = 0;
        require(
            GetVolumeInformationW(
                raw.as_ptr(),
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                &mut flags,
                null_mut(),
                0,
            ) != 0
                && flags & 0x80000 == 0,
            147,
        );
    }
}
unsafe fn fat_tree_fixture(legacy: bool) {
    unsafe {
        let assignments = if legacy {
            [
                (b'D', b'D', "FAT"),
                (b'H', b'E', "FAT32"),
                (b'I', b'G', "exFAT"),
                (b'J', b'F', "NTFS"),
                (b'K', b'L', "FAT"),
            ]
        } else {
            [
                (b'D', b'F', "NTFS"),
                (b'E', b'L', "FAT"),
                (b'H', b'D', "FAT"),
                (b'I', b'E', "FAT32"),
                (b'J', b'G', "exFAT"),
            ]
        };
        volume_files(&assignments, legacy);
        if !legacy {
            // The malformed FAT12 partition occupies a candidate slot but
            // publishes neither a logical drive nor a namespace root.
            require(GetLogicalDrives() & (1 << (b'F' - b'A')) == 0, 150);
        }
        let trees = if legacy {
            [(b'K', b'1'), (b'D', b'2'), (b'H', b'3')]
        } else {
            [(b'E', b'1'), (b'H', b'2'), (b'I', b'3')]
        };
        for (letter, source) in trees {
            let base = format!("{}:\\Project notes", letter as char);
            let reports = format!("{base}\\Reports 2026");
            let empty = format!("{base}\\Empty");
            let leaf = format!("{reports}\\Read me.txt");
            for dir in [&base, &reports, &empty] {
                let attrs = GetFileAttributesW(wide(dir).as_ptr());
                require(attrs != u32::MAX && attrs & 16 != 0, 151);
            }
            let pattern = wide(&format!("{reports}\\*"));
            let mut find: win32::FindData = core::mem::zeroed();
            let search = FindFirstFileW(pattern.as_ptr(), &mut find);
            require(search as isize != -1, 152);
            let mut seen = 0u32;
            loop {
                let name = win32::runtime::string(&find.file_name);
                let index = if name.eq_ignore_ascii_case("Read me.txt") {
                    require(
                        find.attributes & 16 == 0 && find.size_low as usize == VOLUME_LEN,
                        153,
                    );
                    Some(10)
                } else if name.eq_ignore_ascii_case("Hidden.txt") {
                    require(find.attributes & 0x27 == 0x27 && find.size_low == 0, 154);
                    Some(11)
                } else if name == "." || name == ".." {
                    None
                } else {
                    let bytes = name.as_bytes();
                    require(
                        bytes.len() == 6
                            && bytes[0] == b'F'
                            && bytes[1].is_ascii_digit()
                            && bytes[2..].eq_ignore_ascii_case(b".TXT")
                            && find.size_low == 0,
                        155,
                    );
                    Some(u32::from(bytes[1] - b'0'))
                };
                if let Some(index) = index {
                    require(seen & (1 << index) == 0, 156);
                    seen |= 1 << index;
                }
                if FindNextFileW(search, &mut find) == 0 {
                    break;
                }
            }
            require(
                GetLastError() == 18 && seen == 0xfff && FindClose(search) != 0,
                157,
            );
            let hidden = wide(&format!("{reports}\\Hidden.txt"));
            let attrs = GetFileAttributesW(hidden.as_ptr());
            require(attrs != u32::MAX && attrs & 0x27 == 0x27, 158);
            let path = wide(&leaf.to_ascii_lowercase());
            let f = CreateFileW(path.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
            require(f as isize != -1, 159);
            let expected = volume_text(source);
            let mut content = [0; VOLUME_LEN];
            let mut done = 0;
            require(
                ReadFile(
                    f,
                    content.as_mut_ptr().cast(),
                    VOLUME_LEN as u32,
                    &mut done,
                    null_mut(),
                ) != 0
                    && done as usize == VOLUME_LEN
                    && content == expected,
                160,
            );
            let mapping = CreateFileMappingW(f, null(), 2, 0, 0, null());
            require(!mapping.is_null(), 161);
            let view = MapViewOfFile(mapping, 4, 0, 0, 0);
            require(
                !view.is_null()
                    && core::slice::from_raw_parts(view.cast::<u8>(), VOLUME_LEN) == &expected,
                162,
            );
            require(
                MapViewOfFile(mapping, 2, 0, 0, 0).is_null()
                    && UnmapViewOfFile(view) != 0
                    && CloseHandle(mapping) != 0
                    && CloseHandle(f) != 0,
                163,
            );
            // A second file with the same basename in a different parent
            // cannot resolve to the nested file's identity.
            let other = wide(&format!("{base}\\Read me.txt"));
            let f = CreateFileW(other.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
            let mut length = -1;
            require(
                f as isize != -1
                    && GetFileSizeEx(f, &mut length) != 0
                    && length == 0
                    && CloseHandle(f) != 0,
                164,
            );
            let fresh = wide(&format!("{reports}\\NEW.TXT"));
            require(
                CreateFileW(fresh.as_ptr(), 0x40000000, 3, null(), 1, 0x80, null_mut()) as isize
                    == -1,
                165,
            );
            require(
                CreateFileW(path.as_ptr(), 0x40000000, 3, null(), 5, 0x80, null_mut()) as isize
                    == -1,
                166,
            );
            require(
                DeleteFileW(path.as_ptr()) == 0
                    && MoveFileExW(path.as_ptr(), fresh.as_ptr(), 0) == 0
                    && CreateDirectoryW(fresh.as_ptr(), null()) == 0,
                167,
            );
            let empty_path = wide(&empty);
            let dir = CreateFileW(
                empty_path.as_ptr(),
                0x100001,
                7,
                null(),
                3,
                0x02000000,
                null_mut(),
            );
            require(dir as isize != -1 && CloseHandle(dir) != 0, 169);
            // DELETE access must be refused even for an empty directory.
            require(
                CreateFileW(
                    empty_path.as_ptr(),
                    0x10000,
                    7,
                    null(),
                    3,
                    0x02000000,
                    null_mut(),
                ) as isize
                    == -1,
                170,
            );
            require(
                GetFileAttributesW(fresh.as_ptr()) == u32::MAX
                    && GetFileAttributesW(wide(&empty).as_ptr()) & 16 != 0,
                168,
            );
        }
    }
}
unsafe fn exfat_tree_fixture(legacy: bool) {
    unsafe {
        // Retain the previous FAT/NTFS/root-volume and read-only API checks.
        fat_tree_fixture(legacy);
        let letter = if legacy { 'I' } else { 'J' };
        if !legacy {
            require(GetLogicalDrives() & (1 << (b'K' - b'A')) == 0, 171);
            require(GetFileAttributesW(wide("K:\\").as_ptr()) == u32::MAX, 172);
        }
        extended_tree_fixture(letter, 12, 160, b'4', false);
    }
}
unsafe fn ntfs_tree_fixture(legacy: bool) {
    unsafe {
        exfat_tree_fixture(legacy);
        extended_tree_fixture(if legacy { 'J' } else { 'D' }, 20, 70, b'5', true);
    }
}
unsafe fn fat_lazy_fixture(legacy: bool) {
    unsafe {
        ntfs_tree_fixture(legacy);
        lazy_bulk_fixture(if legacy { 'H' } else { 'I' }, "FAT");
    }
}
unsafe fn exfat_lazy_fixture(legacy: bool) {
    unsafe {
        fat_lazy_fixture(legacy);
        let fat = if legacy { 'H' } else { 'I' };
        let exfat = if legacy { 'I' } else { 'J' };
        lazy_bulk_fixture(exfat, "exFAT");
        // Shared lazy quota must not evict pinned files on another volume.
        let path = wide(&format!("{fat}:\\Bulk\\FILE0000.TXT"));
        let held = CreateFileW(path.as_ptr(), 0x80000000, 0, null(), 3, 0x80, null_mut());
        require(held as isize != -1, 229);
        for n in 0..120 {
            let attrs =
                GetFileAttributesW(wide(&format!("{exfat}:\\Bulk\\FILE{n:04}.TXT")).as_ptr());
            require(attrs != u32::MAX, 230);
        }
        let blocked = CreateFileW(path.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
        require(
            blocked as isize == -1 && GetLastError() == 32 && CloseHandle(held) != 0,
            231,
        );
        let reopened = CreateFileW(path.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
        require(reopened as isize != -1 && CloseHandle(reopened) != 0, 232);
    }
}
// Verify wide enumeration, actual bytes and sharing across alternate casing
// on the independently authored Unicode NTFS fixture attached as D:.
// Same focused public API checks as the native Windows NTFS reference.
// Verify the file object's identity independently of the opened link.
unsafe fn ntfs_hardlink_fixture() {
    unsafe {
        let paths = [
            "D:\\Components\\Shared.bin",
            "D:\\Components\\Second.bin",
            "D:\\System\\Shared.bin",
        ];
        let mut found: win32::FindData = core::mem::zeroed();
        let search = FindFirstFileW(wide("D:\\Components\\*").as_ptr(), &mut found);
        require(search as isize != -1, 206);
        let mut seen = [false; 2];
        loop {
            match win32::runtime::string(&found.file_name).as_str() {
                "Second.bin" => {
                    require(!seen[0] && found.size_low == 8193, 207);
                    seen[0] = true;
                }
                "Shared.bin" => {
                    require(!seen[1] && found.size_low == 8193, 207);
                    seen[1] = true;
                }
                "." | ".." => {}
                _ => require(false, 207),
            }
            if FindNextFileW(search, &mut found) == 0 {
                break;
            }
        }
        require(
            seen.iter().all(|&v| v) && GetLastError() == 18 && FindClose(search) != 0,
            208,
        );
        let open = |path: &str, share| {
            CreateFileW(
                wide(path).as_ptr(),
                0x80000000,
                share,
                null(),
                3,
                0x80,
                null_mut(),
            )
        };
        let held = open(paths[0], 0);
        require(held as isize != -1, 209);
        for path in &paths[1..] {
            require(open(path, 3) as isize == -1 && GetLastError() == 32, 210);
        }
        require(CloseHandle(held) != 0, 211);
        let mut handles = [null_mut(); 3];
        let mut id = 0u64;
        // Keep all handles live: queries must not report the first opened
        // spelling for the other two, and the read positions are separate.
        for (i, path) in paths.iter().enumerate() {
            let file = open(path, 3);
            require(file as isize != -1, 212);
            handles[i] = file;
            let mut io = IoStatusBlock::default();
            let mut info = FileStandardInformation::default();
            require(
                NtQueryInformationFile(
                    file,
                    &mut io,
                    (&mut info as *mut FileStandardInformation).cast(),
                    24,
                    5,
                ) == 0
                    && info.number_of_links == 3
                    && info.end_of_file == 8193
                    && info.directory == 0
                    && info.delete_pending == 0,
                213,
            );
            let mut actual = 0u64;
            require(
                NtQueryInformationFile(file, &mut io, (&mut actual as *mut u64).cast(), 8, 6) == 0
                    && actual != 0,
                214,
            );
            if i == 0 {
                id = actual;
            } else {
                require(id == actual, 215);
            }
            let mut name = [0u64; 128];
            require(
                NtQueryInformationFile(file, &mut io, name.as_mut_ptr().cast(), 1024, 9) == 0,
                216,
            );
            let wire = core::slice::from_raw_parts(name.as_ptr().cast::<u8>(), 1024);
            let size = u32::from_le_bytes(wire[0..4].try_into().unwrap()) as usize;
            require(
                size <= 1020
                    && size % 2 == 0
                    && wire[4..4 + size]
                        .chunks_exact(2)
                        .map(|u| u16::from_le_bytes([u[0], u[1]]))
                        .eq(path[2..].encode_utf16()),
                217,
            );
            let mut bytes = [0u8; 8193];
            let mut read = 0;
            require(
                ReadFile(file, bytes.as_mut_ptr().cast(), 8193, &mut read, null_mut()) != 0
                    && read == 8193
                    && bytes
                        .iter()
                        .enumerate()
                        .all(|(i, &b)| b == (i * 17 + 3) as u8),
                218,
            );
        }
        let mapping = CreateFileMappingW(handles[0], null(), 2, 0, 0, null());
        require(!mapping.is_null(), 219);
        let view = MapViewOfFile(mapping, 4, 0, 0, 0);
        require(!view.is_null(), 220);
        require(CloseHandle(mapping) != 0, 221);
        for file in handles {
            require(CloseHandle(file) != 0, 222);
        }
        // Force the on-demand namespace past its sixteen-node capacity
        // while a view pins this file's shared backing.
        for n in 0..24 {
            let f = open(&format!("D:\\System\\FILL{n:02}.TXT"), 3);
            require(f as isize != -1 && CloseHandle(f) != 0, 223);
        }
        require(
            core::slice::from_raw_parts(view.cast::<u8>(), 8193)
                .iter()
                .enumerate()
                .all(|(i, &b)| b == (i * 17 + 3) as u8),
            224,
        );
        let file = open(paths[2], 3);
        require(file as isize != -1, 225);
        let mut actual = 0u64;
        let mut io = IoStatusBlock::default();
        require(
            NtQueryInformationFile(file, &mut io, (&mut actual as *mut u64).cast(), 8, 6) == 0
                && actual == id
                && CloseHandle(file) != 0
                && UnmapViewOfFile(view) != 0,
            226,
        );
        let denied = CreateFileW(
            wide(paths[1]).as_ptr(),
            0x40000000,
            3,
            null(),
            3,
            0x80,
            null_mut(),
        );
        require(denied as isize == -1, 227);
    }
}

unsafe fn ntfs_alias_fixture() {
    unsafe {
        let mut data: win32::FindData = core::mem::zeroed();
        let found = FindFirstFileW(wide("D:\\PROJEC~1").as_ptr(), &mut data);
        require(found as isize != -1, 192);
        require(
            win32::runtime::string(&data.file_name) == "Project Documents"
                && win32::runtime::string(&data.alternate_name) == "PROJEC~1"
                && FindClose(found) != 0,
            193,
        );
        let found = FindFirstFileW(wide("D:\\projec~1\\*").as_ptr(), &mut data);
        require(found as isize != -1, 194);
        let mut count = 0;
        let mut seen = [false; 3];
        loop {
            let name = win32::runtime::string(&data.file_name);
            let short = win32::runtime::string(&data.alternate_name);
            if name != "." && name != ".." {
                count += 1;
                require(!name.contains('~'), 195);
                for (i, (long, alias, size)) in [
                    ("Quarterly report.txt", "QUARTE~1.TXT", 32),
                    ("Different report.txt", "DIFFER~1.TXT", 15),
                    ("PLAIN.TXT", "", 23),
                ]
                .into_iter()
                .enumerate()
                {
                    if name == long {
                        require(!seen[i] && short == alias && data.size_low == size, 196);
                        seen[i] = true;
                    }
                }
            }
            if FindNextFileW(found, &mut data) == 0 {
                break;
            }
        }
        require(
            GetLastError() == 18 && count == 27 && seen.iter().all(|&v| v) && FindClose(found) != 0,
            197,
        );
        let found = FindFirstFileW(wide("D:\\PROJEC~1\\quarte~?.txt").as_ptr(), &mut data);
        require(
            found as isize != -1
                && win32::runtime::string(&data.file_name) == "Quarterly report.txt"
                && win32::runtime::string(&data.alternate_name) == "QUARTE~1.TXT",
            198,
        );
        require(
            FindNextFileW(found, &mut data) == 0 && GetLastError() == 18 && FindClose(found) != 0,
            199,
        );
        let alias = wide("D:\\projec~1\\quarte~1.txt");
        let long = wide("D:\\Project Documents\\Quarterly report.txt");
        require(GetFileAttributesW(alias.as_ptr()) != u32::MAX, 200);
        let file = CreateFileW(alias.as_ptr(), 0x80000000, 0, null(), 3, 0x80, null_mut());
        require(file as isize != -1, 201);
        let blocked = CreateFileW(long.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
        require(blocked as isize == -1 && GetLastError() == 32, 202);
        let mut bytes = [0; 64];
        let mut read = 0;
        require(
            ReadFile(file, bytes.as_mut_ptr().cast(), 64, &mut read, null_mut()) != 0
                && &bytes[..read as usize] == b"Native NTFS DOS alias contents\r\n"
                && CloseHandle(file) != 0,
            203,
        );
        let file = CreateFileW(long.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
        require(file as isize != -1 && CloseHandle(file) != 0, 204);
        let denied = CreateFileW(alias.as_ptr(), 0x40000000, 3, null(), 3, 0x80, null_mut());
        require(denied as isize == -1, 205);
    }
}

unsafe fn ntfs_unicode_fixture() {
    unsafe {
        let mut found: win32::FindData = core::mem::zeroed();
        let search = FindFirstFileW(wide("D:\\CAF\u{c9}\\*").as_ptr(), &mut found);
        require(search as isize != -1, 181);
        let expected = [
            (
                "\u{c5}ngstr\u{f6}m.txt",
                "\u{e5}NGSTR\u{d6}M.TXT",
                "Nordic names\r\n",
            ),
            ("\u{3a9}mega.txt", "\u{3c9}MEGA.TXT", "Greek names\r\n"),
            (
                "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}.txt",
                "\u{43f}\u{420}\u{418}\u{412}\u{415}\u{422}.TXT",
                "Cyrillic names\r\n",
            ),
            (
                "\u{6587}\u{4ef6}.txt",
                "\u{6587}\u{4ef6}.TXT",
                "CJK names\r\n",
            ),
            (
                "Smile\u{1f642}.txt",
                "SMILE\u{1f642}.TXT",
                "Supplementary names\r\n",
            ),
            ("e\u{301}.txt", "E\u{301}.TXT", "Decomposed\r\n"),
            ("\u{e9}.txt", "\u{c9}.TXT", "Composed\r\n"),
        ];
        let mut seen = [false; 7];
        let mut count = 0;
        loop {
            let units = found.file_name.iter().position(|&u| u == 0).unwrap();
            for (i, (name, _, bytes)) in expected.iter().enumerate() {
                if found.file_name[..units]
                    .iter()
                    .copied()
                    .eq(name.encode_utf16())
                {
                    require(!seen[i] && found.size_low as usize == bytes.len(), 182);
                    seen[i] = true;
                }
            }
            count += 1;
            if FindNextFileW(search, &mut found) == 0 {
                break;
            }
        }
        require(
            count == 31 && seen.iter().all(|&v| v) && FindClose(search) != 0,
            183,
        );
        for (name, query, expected) in expected {
            let path = wide(&format!("D:\\CAF\u{c9}\\{query}"));
            let exact = wide(&format!("D:\\Caf\u{e9}\\{name}"));
            require(GetFileAttributesW(path.as_ptr()) != u32::MAX, 184);
            let held = CreateFileW(path.as_ptr(), 0x80000000, 0, null(), 3, 0x80, null_mut());
            require(held as isize != -1, 185);
            let blocked = CreateFileW(exact.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
            require(blocked as isize == -1 && GetLastError() == 32, 186);
            let mut bytes = [0; 64];
            let mut read = 0;
            require(
                ReadFile(held, bytes.as_mut_ptr().cast(), 64, &mut read, null_mut()) != 0
                    && &bytes[..read as usize] == expected.as_bytes()
                    && CloseHandle(held) != 0,
                187,
            );
            let reopened = CreateFileW(exact.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
            require(reopened as isize != -1 && CloseHandle(reopened) != 0, 188);
            let denied = CreateFileW(exact.as_ptr(), 0x40000000, 3, null(), 3, 0x80, null_mut());
            require(denied as isize == -1, 189);
        }
        let long = wide(&format!("D:\\{}.txt", "\u{754c}".repeat(70)));
        let file = CreateFileW(long.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
        require(file as isize != -1, 190);
        let mut data = [0; 64];
        let mut read = 0;
        require(
            ReadFile(file, data.as_mut_ptr().cast(), 64, &mut read, null_mut()) != 0
                && &data[..read as usize] == b"Long unicode name\r\n"
                && CloseHandle(file) != 0,
            191,
        );
    }
}

unsafe fn ntfs_lazy_fixture(legacy: bool) {
    unsafe {
        exfat_lazy_fixture(legacy);
        let ntfs = if legacy { 'J' } else { 'D' };
        let fat = if legacy { 'H' } else { 'I' };
        let exfat = if legacy { 'I' } else { 'J' };
        lazy_bulk_fixture(ntfs, "NTFS");
        // Pin an NTFS stream while both other owners replace idle nodes.
        let path = wide(&format!("{ntfs}:\\Bulk\\FILE0000.TXT"));
        let held = CreateFileW(path.as_ptr(), 0x80000000, 0, null(), 3, 0x80, null_mut());
        require(held as isize != -1, 233);
        let mapping = CreateFileMappingW(held, null(), 2, 0, 0, null());
        require(!mapping.is_null(), 234);
        let view = MapViewOfFile(mapping, 4, 0, 0, 0);
        require(!view.is_null(), 235);
        for n in 0..120 {
            for letter in [fat, exfat] {
                let attrs =
                    GetFileAttributesW(wide(&format!("{letter}:\\Bulk\\FILE{n:04}.TXT")).as_ptr());
                require(attrs != u32::MAX, 236);
            }
        }
        let blocked = CreateFileW(path.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
        require(
            blocked as isize == -1 && GetLastError() == 32 && CloseHandle(held) != 0,
            237,
        );
        let expected = b"NTFS lazy file 000\r\n";
        require(
            core::slice::from_raw_parts(view.cast::<u8>(), expected.len()) == expected
                && UnmapViewOfFile(view) != 0
                && CloseHandle(mapping) != 0,
            238,
        );
    }
}
unsafe fn fat_geometry_fixture(legacy: bool) {
    unsafe {
        ntfs_lazy_fixture(legacy);
        let letter = if legacy { 'H' } else { 'I' };
        // The independently authored FAT32 fixture puts this directory
        // above cluster 10 million. Its children have high parent IDs.
        let path = wide(&format!("{letter}:\\bulk\\dir11\\empty019.txt"));
        let attrs = GetFileAttributesW(path.as_ptr());
        require(attrs != u32::MAX && attrs & 16 == 0, 239);
        let file = CreateFileW(path.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
        require(file as isize != -1, 240);
        let mut length = -1;
        let mut byte = 0xa5u8;
        let mut done = 1;
        require(
            GetFileSizeEx(file, &mut length) != 0
                && length == 0
                && ReadFile(
                    file,
                    (&mut byte as *mut u8).cast(),
                    1,
                    &mut done,
                    null_mut(),
                ) != 0
                && done == 0
                && byte == 0xa5
                && CloseHandle(file) != 0,
            241,
        );
    }
}
unsafe fn lazy_bulk_fixture(letter: char, source: &str) {
    unsafe {
        let bulk = format!("{letter}:\\Bulk");
        let filename = |n: usize| format!("{bulk}\\FILE{n:04}.TXT");
        let expected = |n: usize| format!("{source} lazy file {n:03}\r\n");
        let mut first: win32::FindData = core::mem::zeroed();
        let mut second: win32::FindData = core::mem::zeroed();
        let a = FindFirstFileW(wide(&format!("{bulk}\\FILE*.TXT")).as_ptr(), &mut first);
        require(a as isize != -1, 201);
        let b = FindFirstFileW(wide(&format!("{bulk}\\FILE*.TXT")).as_ptr(), &mut second);
        require(b as isize != -1, 202);
        let mut seen = [false; 120];
        for i in 0..120 {
            require(first.file_name == second.file_name, 203);
            let name = win32::runtime::string(&first.file_name);
            let n = name
                .get(4..8)
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(120);
            require(
                n < 120 && !seen[n] && first.size_low as usize == expected(n).len(),
                204,
            );
            seen[n] = true;
            // Repeated metadata and data accesses can invalidate the single
            // backend working set without altering either directory cursor.
            let path = wide(&filename(n).to_ascii_lowercase());
            require(GetFileAttributesW(path.as_ptr()) != u32::MAX, 205);
            let file = CreateFileW(path.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
            require(file as isize != -1, 206);
            let mut actual = [0; 64];
            let mut count = 0;
            require(
                ReadFile(file, actual.as_mut_ptr().cast(), 64, &mut count, null_mut()) != 0
                    && &actual[..count as usize] == expected(n).as_bytes()
                    && CloseHandle(file) != 0,
                207,
            );
            if i != 119 {
                require(
                    FindNextFileW(a, &mut first) != 0 && FindNextFileW(b, &mut second) != 0,
                    208,
                );
            }
        }
        require(
            FindNextFileW(a, &mut first) == 0
                && GetLastError() == 18
                && FindNextFileW(b, &mut second) == 0
                && GetLastError() == 18
                && FindClose(a) != 0
                && FindClose(b) != 0
                && seen.iter().all(|&v| v),
            209,
        );
        // 240 more files below separate directories, no namespace preload.
        for folder in 0..12 {
            let sub = format!("{bulk}\\DIR{folder:02}");
            let search = FindFirstFileW(wide(&format!("{sub}\\*")).as_ptr(), &mut first);
            require(search as isize != -1, 210);
            let mut count = 0;
            loop {
                require(first.attributes & 16 == 0 && first.size_low == 0, 211);
                count += 1;
                if FindNextFileW(search, &mut first) == 0 {
                    break;
                }
            }
            require(
                count == 20 && GetLastError() == 18 && FindClose(search) != 0,
                212,
            );
        }
        let held = CreateFileW(
            wide(&filename(0)).as_ptr(),
            0x80000000,
            0,
            null(),
            3,
            0x80,
            null_mut(),
        );
        require(held as isize != -1, 213);
        // Section and file-description ownership survive cache pressure.
        let mapping = CreateFileMappingW(held, null(), 2, 0, 0, null());
        require(!mapping.is_null(), 214);
        let view = MapViewOfFile(mapping, 4, 0, 0, 0);
        require(!view.is_null(), 215);
        for n in 1..120 {
            require(
                GetFileAttributesW(wide(&filename(n)).as_ptr()) != u32::MAX,
                216,
            );
        }
        let blocked = CreateFileW(
            wide(&filename(0)).as_ptr(),
            0x80000000,
            3,
            null(),
            3,
            0x80,
            null_mut(),
        );
        require(blocked as isize == -1 && GetLastError() == 32, 217);
        require(CloseHandle(held) != 0, 218);
        for n in (1..120).rev() {
            require(
                GetFileAttributesW(wide(&filename(n)).as_ptr()) != u32::MAX,
                219,
            );
        }
        require(
            core::slice::from_raw_parts(view.cast::<u8>(), expected(0).len())
                == expected(0).as_bytes()
                && UnmapViewOfFile(view) != 0
                && CloseHandle(mapping) != 0,
            220,
        );
        let mut handles = [null_mut(); 16];
        for (n, handle) in handles.iter_mut().enumerate() {
            *handle = CreateFileW(
                wide(&filename(n)).as_ptr(),
                0x80000000,
                3,
                null(),
                3,
                0x80,
                null_mut(),
            );
            require(*handle as isize != -1, 221);
        }
        let open_extra = || {
            CreateFileW(
                wide(&filename(16)).as_ptr(),
                0x80000000,
                3,
                null(),
                3,
                0x80,
                null_mut(),
            )
        };
        require(open_extra() as isize == -1, 222);
        require(CloseHandle(handles[0]) != 0, 223);
        let extra = open_extra();
        require(extra as isize != -1 && CloseHandle(extra) != 0, 224);
        for handle in handles[1..].iter() {
            require(CloseHandle(*handle) != 0, 225);
        }
        require(
            GetFileAttributesW(wide(&format!("{bulk}\\MISSING.TXT")).as_ptr()) == u32::MAX
                && GetLastError() == 2,
            226,
        );
        require(
            GetFileAttributesW(wide(&format!("{bulk}\\MISSING\\A.TXT")).as_ptr()) == u32::MAX
                && GetLastError() == 3,
            227,
        );
        require(
            DeleteFileW(wide(&filename(119)).as_ptr()) == 0 && GetLastError() == 5,
            228,
        );
    }
}
unsafe fn extended_tree_fixture(
    letter: char,
    filler: usize,
    width: usize,
    source: u8,
    resident: bool,
) {
    unsafe {
        let project = format!("{letter}:\\Project notes");
        let reports = format!("{project}\\Reports 2026");
        let empty = format!("{project}\\Empty");
        for dir in [&project, &reports, &empty] {
            let attrs = GetFileAttributesW(wide(dir).as_ptr());
            require(attrs != u32::MAX && attrs & 16 != 0, 173);
        }
        let mut find: win32::FindData = core::mem::zeroed();
        let search = FindFirstFileW(wide(&format!("{reports}\\*")).as_ptr(), &mut find);
        require(search as isize != -1, 174);
        let mut seen = 0u32;
        loop {
            let name = win32::runtime::string(&find.file_name);
            let index = if name.eq_ignore_ascii_case("Read me.txt") {
                require(find.size_low as usize == VOLUME_LEN, 175);
                filler
            } else if name.eq_ignore_ascii_case("Blocker.bin") {
                require(find.size_low == 4096, 176);
                filler + 1
            } else if name.eq_ignore_ascii_case("Tail.bin") {
                require(find.size_low == 8195 && find.attributes & 0x27 == 0x27, 177);
                filler + 2
            } else if resident && name.eq_ignore_ascii_case("Small.txt") {
                require(find.size_low == 24, 195);
                filler + 3
            } else {
                let match_index =
                    (0..filler).find(|i| name == format!("Entry {i:02} {}.txt", "x".repeat(width)));
                require(match_index.is_some() && find.size_low == 0, 178);
                match_index.unwrap()
            };
            require(seen & (1 << index) == 0 && find.attributes & 16 == 0, 179);
            seen |= 1 << index;
            if FindNextFileW(search, &mut find) == 0 {
                break;
            }
        }
        require(
            GetLastError() == 18
                && seen == (1u32 << (filler + 3 + usize::from(resident))) - 1
                && FindClose(search) != 0,
            180,
        );
        let path = wide(&format!("{reports}\\Read me.txt").to_ascii_lowercase());
        let tail = wide(&format!("{reports}\\Tail.bin"));
        let attrs = GetFileAttributesW(tail.as_ptr());
        require(attrs != u32::MAX && attrs & 0x27 == 0x27, 181);
        let mut tail_bytes = [0u8; 8195];
        tail_bytes[..4096].fill(b'A');
        tail_bytes[4096..4101].fill(b'B');
        let note = volume_text(source);
        let small = wide(&format!("{reports}\\Small.txt"));
        let samples: [(_, &[u8]); 3] = [
            (&path, &note[..]),
            (&tail, &tail_bytes[..]),
            (&small, b"Resident NTFS contents\r\n"),
        ];
        for &(name, expected) in &samples[..2 + usize::from(resident)] {
            let f = CreateFileW(name.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
            require(f as isize != -1, 182);
            let mut length = 0;
            require(
                GetFileSizeEx(f, &mut length) != 0 && length == expected.len() as i64,
                183,
            );
            let mut actual = [0xa5u8; 8195];
            let mut done = 0;
            require(
                ReadFile(
                    f,
                    actual.as_mut_ptr().cast(),
                    actual.len() as u32,
                    &mut done,
                    null_mut(),
                ) != 0
                    && done as usize == expected.len()
                    && &actual[..done as usize] == expected,
                184,
            );
            if expected.len() >= 4110 {
                require(
                    SetFilePointerEx(f, 4093, null_mut(), 0) != 0
                        && ReadFile(f, actual.as_mut_ptr().cast(), 17, &mut done, null_mut()) != 0
                        && done == 17
                        && actual[..17] == expected[4093..4110],
                    185,
                );
            }
            let mapping = CreateFileMappingW(f, null(), 2, 0, 0, null());
            require(!mapping.is_null(), 186);
            let view = MapViewOfFile(mapping, 4, 0, 0, 0);
            require(
                !view.is_null()
                    && core::slice::from_raw_parts(view.cast::<u8>(), expected.len()) == expected,
                187,
            );
            require(
                MapViewOfFile(mapping, 2, 0, 0, 0).is_null()
                    && UnmapViewOfFile(view) != 0
                    && CloseHandle(mapping) != 0,
                188,
            );
            require(
                WriteFile(f, b"x".as_ptr().cast(), 1, &mut done, null_mut()) == 0
                    && SetEndOfFile(f) == 0
                    && CloseHandle(f) != 0,
                189,
            );
        }
        let other = wide(&format!("{project}\\Read me.txt"));
        let long = wide(&format!(
            "{reports}\\Entry {:02} {}.txt",
            filler - 1,
            "x".repeat(width)
        ));
        for name in [&other, &long] {
            let f = CreateFileW(name.as_ptr(), 0x80000000, 3, null(), 3, 0x80, null_mut());
            let mut length = -1;
            require(
                f as isize != -1
                    && GetFileSizeEx(f, &mut length) != 0
                    && length == 0
                    && CloseHandle(f) != 0,
                190,
            );
        }
        let fresh = wide(&format!("{reports}\\NEW.TXT"));
        require(
            CreateFileW(fresh.as_ptr(), 0x40000000, 3, null(), 1, 0x80, null_mut()) as isize == -1
                && CreateFileW(path.as_ptr(), 0x40000000, 3, null(), 5, 0x80, null_mut()) as isize
                    == -1,
            191,
        );
        require(
            DeleteFileW(path.as_ptr()) == 0
                && MoveFileExW(path.as_ptr(), fresh.as_ptr(), 0) == 0
                && CreateDirectoryW(fresh.as_ptr(), null()) == 0,
            192,
        );
        let empty = wide(&empty);
        let dir = CreateFileW(
            empty.as_ptr(),
            0x100001,
            7,
            null(),
            3,
            0x02000000,
            null_mut(),
        );
        require(dir as isize != -1 && CloseHandle(dir) != 0, 193);
        require(
            CreateFileW(
                empty.as_ptr(),
                0x10000,
                7,
                null(),
                3,
                0x02000000,
                null_mut(),
            ) as isize
                == -1,
            194,
        );
    }
}
// Exercise lazy population during the synchronous expansion callback. The
// first request is vetoed, so a second attempt must still notify the owner.
static mut EXPANSIONS: u32 = 0;
static mut EXPANDED: bool = false;
unsafe extern "system" fn parent(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == 0x4e && lp != 0 {
            let header = &*(lp as *const NotifyHeader);
            if matches!(header.code, TVN_ITEMEXPANDINGW | TVN_ITEMEXPANDEDW) {
                let note = &*(lp as *const TreeNotification);
                if note.new.parameter == 33 && note.action == TVE_EXPAND as u32 {
                    if header.code == TVN_ITEMEXPANDINGW {
                        EXPANSIONS += 1;
                        if EXPANSIONS == 1 {
                            return 1;
                        }
                        let mut label = wide("Lazy child");
                        let mut entry: TreeInsert = core::mem::zeroed();
                        entry.parent = note.new.item;
                        entry.after = TVI_LAST as Handle;
                        entry.item.mask = TVIF_TEXT;
                        entry.item.text = label.as_mut_ptr();
                        require(
                            SendMessageW(
                                header.window,
                                TVM_INSERTITEMW,
                                0,
                                (&raw const entry) as isize,
                            ) != 0,
                            31,
                        );
                    } else {
                        EXPANDED = true;
                    }
                }
            }
        }
        DefWindowProcW(w, msg, wp, lp)
    }
}
unsafe fn tree() {
    unsafe {
        require(
            InitCommonControlsEx(&InitCommonControls {
                size: 8,
                classes: ICC_TREEVIEW_CLASSES,
            }) != 0,
            20,
        );
        let class = wide("DeadOS.TreeProbe");
        let instance = GetModuleHandleW(null());
        require(
            RegisterClassExW(&WindowClass {
                size: size_of::<WindowClass>() as u32,
                style: 0,
                procedure: Some(parent),
                class_extra: 0,
                window_extra: 0,
                instance,
                icon: null_mut(),
                cursor: null_mut(),
                background: GetSysColorBrush(15),
                menu_name: null(),
                class_name: class.as_ptr(),
                small_icon: null_mut(),
            }) != 0,
            21,
        );
        let root = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("Tree probe").as_ptr(),
            0x00cf0000,
            10,
            10,
            300,
            220,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        require(!root.is_null(), 22);
        let tree = CreateWindowExW(
            0x200,
            wide("SysTreeView32").as_ptr(),
            null(),
            0x50000027,
            0,
            0,
            240,
            180,
            root,
            1usize as Handle,
            instance,
            null(),
        );
        require(!tree.is_null(), 23);
        let insert = |parent: Handle, label: &str, value: isize| {
            let mut label = wide(label);
            let mut entry: TreeInsert = core::mem::zeroed();
            entry.parent = parent;
            entry.after = TVI_LAST as Handle;
            entry.item.mask = TVIF_TEXT | TVIF_PARAM;
            entry.item.text = label.as_mut_ptr();
            entry.item.parameter = value;
            SendMessageW(tree, TVM_INSERTITEMW, 0, (&raw const entry) as isize) as Handle
        };
        let a = insert(TVI_ROOT as Handle, "Root", 11);
        let b = insert(a, "Child", 22);
        require(
            !a.is_null() && !b.is_null() && SendMessageW(tree, TVM_GETCOUNT, 0, 0) == 2,
            24,
        );
        require(
            SendMessageW(tree, TVM_GETNEXTITEM, TVGN_ROOT, 0) == a as isize
                && SendMessageW(tree, TVM_GETNEXTITEM, TVGN_CHILD, a as isize) == b as isize,
            25,
        );
        require(
            SendMessageW(tree, TVM_EXPAND, TVE_EXPAND, a as isize) != 0,
            26,
        );
        require(
            SendMessageW(tree, TVM_SELECTITEM, TVGN_CARET, b as isize) != 0
                && SendMessageW(tree, TVM_GETNEXTITEM, TVGN_CARET, 0) == b as isize,
            27,
        );
        let mut output = [0u16; 32];
        let mut item: TreeItem = core::mem::zeroed();
        item.mask = TVIF_TEXT | TVIF_PARAM;
        item.item = b;
        item.text = output.as_mut_ptr();
        item.text_max = 32;
        require(
            SendMessageW(tree, TVM_GETITEMW, 0, (&raw mut item) as isize) != 0
                && item.parameter == 22
                && output[..6] == wide("Child")[..],
            28,
        );
        require(
            SendMessageW(tree, TVM_DELETEITEM, 0, a as isize) != 0
                && SendMessageW(tree, TVM_GETCOUNT, 0, 0) == 0,
            29,
        );
        let mut label = wide("Lazy root");
        let mut lazy: TreeInsert = core::mem::zeroed();
        lazy.parent = TVI_ROOT as Handle;
        lazy.after = TVI_LAST as Handle;
        lazy.item.mask = TVIF_TEXT | TVIF_PARAM | TVIF_CHILDREN;
        lazy.item.text = label.as_mut_ptr();
        lazy.item.parameter = 33;
        lazy.item.children = 1;
        let root_item = SendMessageW(tree, TVM_INSERTITEMW, 0, (&raw const lazy) as isize);
        require(root_item != 0, 32);
        item.mask = TVIF_CHILDREN;
        item.item = root_item as Handle;
        require(
            SendMessageW(tree, TVM_GETITEMW, 0, (&raw mut item) as isize) != 0
                && item.children == 1,
            33,
        );
        require(
            SendMessageW(tree, TVM_EXPAND, TVE_EXPAND, root_item) == 0
                && EXPANSIONS == 1
                && !EXPANDED,
            34,
        );
        require(
            SendMessageW(tree, TVM_EXPAND, TVE_EXPAND, root_item) != 0
                && EXPANSIONS == 2
                && EXPANDED,
            35,
        );
        require(SendMessageW(tree, TVM_GETCOUNT, 0, 0) == 2, 36);
        require(
            SendMessageW(tree, TVM_EXPAND, TVE_COLLAPSE, root_item) != 0
                && SendMessageW(tree, TVM_EXPAND, TVE_EXPAND, root_item) != 0
                && EXPANSIONS == 2,
            37,
        );
        let leaf = insert(TVI_ROOT as Handle, "Empty", 44);
        item.item = leaf;
        item.children = 1;
        require(
            SendMessageW(tree, TVM_SETITEMW, 0, (&raw const item) as isize) != 0,
            38,
        );
        item.children = 0;
        require(
            SendMessageW(tree, TVM_SETITEMW, 0, (&raw const item) as isize) != 0
                && SendMessageW(tree, TVM_EXPAND, TVE_EXPAND, leaf as isize) == 0,
            39,
        );
        require(DestroyWindow(root) != 0, 30);
    }
}
unsafe fn console() {
    unsafe {
        require(AllocConsole() != 0, 40);
        let input = GetStdHandle(-10i32 as u32);
        let output = GetStdHandle(-11i32 as u32);
        require(
            !input.is_null() && !output.is_null() && input as isize != -1 && output as isize != -1,
            41,
        );
        let mut mode = 0;
        require(GetConsoleMode(input, &mut mode) != 0 && mode & 7 == 7, 42);
        require(GetConsoleMode(output, &mut mode) != 0 && mode & 3 == 3, 43);
        let mut info = ConsoleScreenBufferInfo::default();
        require(
            GetConsoleScreenBufferInfo(output, (&raw mut info).cast()) != 0
                && info.size.x >= 3
                && info.size.y >= 1,
            44,
        );
        require(SetConsoleCursorPosition(output, 0) != 0, 45);
        let mut actual = 0;
        let text = wide("ABC");
        require(
            WriteConsoleW(output, text.as_ptr(), 3, &mut actual, null_mut()) != 0 && actual == 3,
            46,
        );
        require(
            GetConsoleScreenBufferInfo(output, (&raw mut info).cast()) != 0
                && info.cursor.x == 3
                && info.cursor.y == 0,
            47,
        );
        require(
            FillConsoleOutputCharacterW(output, 32, 3, 0, &mut actual) != 0 && actual == 3,
            48,
        );
        require(
            FillConsoleOutputAttribute(output, 7, 3, 0, &mut actual) != 0 && actual == 3,
            49,
        );
        require(SetConsoleCursorPosition(output, 0) != 0, 50);
        require(FreeConsole() != 0, 51);
        require(
            WriteConsoleW(output, text.as_ptr(), 3, &mut actual, null_mut()) == 0,
            52,
        );
    }
}
unsafe fn directory() {
    unsafe {
        require(SetCurrentDirectoryW(wide("C:\\Windows").as_ptr()) != 0, 60);
        let mut buf = [0u16; 260];
        let n = GetCurrentDirectoryW(260, buf.as_mut_ptr());
        require(n == 10 && buf[..11] == wide("C:\\Windows")[..], 61);
        require(
            SetCurrentDirectoryW(wide("C:\\DeadOS-Does-Not-Exist-3924").as_ptr()) == 0,
            62,
        );
        require(
            GetCurrentDirectoryW(260, buf.as_mut_ptr()) == 10
                && buf[..11] == wide("C:\\Windows")[..],
            63,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let tail = win32::command::command_tail(win32::command::command_line());
        let (mode, _) = win32::command::argument(tail);
        if mode.iter().copied().eq("tree".encode_utf16()) {
            tree();
            ExitProcess(0);
        }
        if mode.iter().copied().eq("volume-seed".encode_utf16()) {
            volume_seed();
            ExitProcess(0);
        }
        if mode.iter().copied().eq("fat-tree-fixture".encode_utf16()) {
            fat_tree_fixture(false);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("fat-tree-legacy".encode_utf16()) {
            fat_tree_fixture(true);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("exfat-tree-fixture".encode_utf16()) {
            exfat_tree_fixture(false);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("exfat-tree-legacy".encode_utf16()) {
            exfat_tree_fixture(true);
            ExitProcess(0);
        }
        if mode
            .iter()
            .copied()
            .eq("fat-geometry-fixture".encode_utf16())
        {
            fat_geometry_fixture(false);
            ExitProcess(0);
        }
        if mode
            .iter()
            .copied()
            .eq("fat-geometry-legacy".encode_utf16())
        {
            fat_geometry_fixture(true);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("ntfs-links-fixture".encode_utf16()) {
            ntfs_hardlink_fixture();
            ExitProcess(0);
        }
        if mode.iter().copied().eq("ntfs-alias-fixture".encode_utf16()) {
            ntfs_alias_fixture();
            ExitProcess(0);
        }
        if mode
            .iter()
            .copied()
            .eq("ntfs-unicode-fixture".encode_utf16())
        {
            ntfs_unicode_fixture();
            ExitProcess(0);
        }
        if mode.iter().copied().eq("ntfs-lazy-fixture".encode_utf16()) {
            ntfs_lazy_fixture(false);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("ntfs-lazy-legacy".encode_utf16()) {
            ntfs_lazy_fixture(true);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("exfat-lazy-fixture".encode_utf16()) {
            exfat_lazy_fixture(false);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("exfat-lazy-legacy".encode_utf16()) {
            exfat_lazy_fixture(true);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("fat-lazy-fixture".encode_utf16()) {
            fat_lazy_fixture(false);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("fat-lazy-legacy".encode_utf16()) {
            fat_lazy_fixture(true);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("ntfs-tree-fixture".encode_utf16()) {
            ntfs_tree_fixture(false);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("ntfs-tree-legacy".encode_utf16()) {
            ntfs_tree_fixture(true);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("volume-fixture".encode_utf16()) {
            partition_fixture(false);
            volume_fixture(false);
            ExitProcess(0);
        }
        if mode
            .iter()
            .copied()
            .eq("volume-legacy-fixture".encode_utf16())
        {
            partition_fixture(true);
            volume_fixture(true);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("partition-fixture".encode_utf16()) {
            partition_fixture(false);
            ExitProcess(0);
        }
        if mode
            .iter()
            .copied()
            .eq("partition-legacy-fixture".encode_utf16())
        {
            partition_fixture(true);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("ahci-fixture".encode_utf16()) {
            pci_fixture(true);
            ExitProcess(0);
        }
        if mode.iter().copied().eq("pci-fixture".encode_utf16()) {
            pci_fixture(false);
            ExitProcess(0);
        }
        devices();
        tree();
        console();
        directory();
        ExitProcess(0)
    }
}
