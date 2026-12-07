//! Owned CPL3 boundary checks: real native arguments, mappings and handles.
#![no_std]
#![no_main]
use core::{arch::asm, ptr};
use deados_win32::{ntdll::*, *};
#[repr(C, align(8))]
struct Packet([u8; 512]);
static READ_ONLY: [u64; 4] = [0x5a5a5a5a5a5a5a5a; 4];
const PATH: &str = "\\Registry\\Machine\\Software\\Microsoft\\Windows NT\\CurrentVersion";
mod association;
mod directory;
mod files;
mod fonts;
mod process;
mod storage;
mod storage_create;
mod storage_names;
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let cs: u16;
        asm!("mov {value:x}, cs",value=out(reg)cs);
        assert_eq!(cs, 0x23);
        let expected_pid = GetCurrentProcessId();
        // A permitted user data-selector load must not poison the native
        // return's TEB base or a subsequently dispatched process.
        asm!("mov ax, 0x1b","mov gs, ax",out("ax") _,options(nostack,preserves_flags));
        let mut basic = [0u64; 6];
        let mut basic_bytes = 0;
        assert_eq!(
            ntdll::NtQueryInformationProcess(
                usize::MAX,
                0,
                basic.as_mut_ptr().cast(),
                48,
                &mut basic_bytes
            ),
            0
        );
        assert_eq!(basic_bytes, 48);
        assert_eq!(GetCurrentProcessId(), expected_pid);
        assert_eq!(basic[4] as u32, expected_pid);
        files::run();
        storage::run();
        fonts::run();
        process::run();
        association::run();
        directory::run();
        let path = deados_win32::wide::<{ PATH.len() }>(PATH);
        let unicode = UnicodeString::from_slice(&path);
        let attributes = ObjectAttributes::new(0, &unicode);
        let mut denied = usize::MAX;
        assert_eq!(NtOpenKey(&mut denied, 2, &attributes) as u32, 0xc0000022);
        assert_eq!(denied, 0);
        for desired in [0x40000000, 0x10000000] {
            denied = usize::MAX;
            assert_eq!(
                NtOpenKey(&mut denied, desired, &attributes) as u32,
                0xc0000022
            );
            assert_eq!(denied, 0);
        }
        let mut generic_read = 0;
        assert_eq!(NtOpenKey(&mut generic_read, 0x80000000, &attributes), 0);
        assert_eq!(NtClose(generic_read), 0);
        let key = open_key(0, &path, 0x20019).unwrap();
        let name = deados_win32::wide::<25>("CurrentMajorVersionNumber");
        let name = UnicodeString::from_slice(&name);
        let mut returned = 0x5a5a5a5a;
        assert_eq!(
            NtQueryValueKey(key, &name, 2, ptr::null_mut(), 0, &mut returned) as u32,
            0xc0000023
        );
        assert_eq!(returned, 16);
        let mut packet = Packet([0xa5; 512]);
        assert_eq!(
            NtQueryValueKey(
                key,
                &name,
                2,
                packet.0.as_mut_ptr().cast(),
                14,
                &mut returned
            ) as u32,
            0x80000005
        );
        assert_eq!(
            &packet.0[..14],
            &[0, 0, 0, 0, 4, 0, 0, 0, 4, 0, 0, 0, 10, 0]
        );
        assert_eq!(packet.0[14], 0xa5);
        assert_eq!(
            NtQueryValueKey(
                key,
                &name,
                2,
                packet.0.as_mut_ptr().cast(),
                16,
                &mut returned
            ),
            0
        );
        assert_eq!(u32::from_le_bytes(packet.0[12..16].try_into().unwrap()), 10);
        for class in [3, 4] {
            for offset in [1, 2] {
                packet.0.fill(0xa5);
                returned = 0x5a5a5a5a;
                assert_eq!(
                    NtQueryValueKey(
                        key,
                        &name,
                        class,
                        packet.0.as_mut_ptr().add(offset).cast(),
                        128,
                        &mut returned
                    ) as u32,
                    0x80000002
                );
                assert_eq!(returned, 0x5a5a5a5a);
                assert!(packet.0.iter().all(|b| *b == 0xa5));
            }
            for offset in [0, 4] {
                packet.0.fill(0xa5);
                assert_eq!(
                    NtQueryValueKey(
                        key,
                        &name,
                        class,
                        packet.0.as_mut_ptr().add(offset).cast(),
                        128,
                        &mut returned
                    ),
                    0
                );
                let info = &packet.0[offset..];
                let data = if class == 3 {
                    assert_eq!(returned, 76);
                    assert_eq!(u32::from_le_bytes(info[4..8].try_into().unwrap()), 4);
                    u32::from_le_bytes(info[8..12].try_into().unwrap()) as usize
                } else {
                    assert_eq!(returned, 12);
                    assert_eq!(u32::from_le_bytes(info[..4].try_into().unwrap()), 4);
                    8
                };
                assert_eq!(
                    u32::from_le_bytes(info[data..data + 4].try_into().unwrap()),
                    10
                );
                assert_eq!(info[returned as usize], 0xa5);
            }
        }
        // Ordinary partial information admits a four-byte-aligned buffer.
        packet.0.fill(0xa5);
        assert_eq!(
            NtQueryValueKey(
                key,
                &name,
                2,
                packet.0.as_mut_ptr().add(4).cast(),
                16,
                &mut returned
            ),
            0
        );
        assert_eq!(&packet.0[..4], &[0xa5; 4]);
        assert_eq!(u32::from_le_bytes(packet.0[16..20].try_into().unwrap()), 10);
        assert_eq!(
            NtQueryValueKey(
                key,
                &name,
                2,
                READ_ONLY.as_ptr() as *mut _,
                16,
                &mut returned
            ) as u32,
            0xc0000005
        );
        assert_eq!(returned, 16);
        assert_eq!(READ_ONLY[0], 0x5a5a5a5a5a5a5a5a);
        let odd = UnicodeString {
            length: 3,
            maximum: 3,
            padding: 0,
            buffer: name.buffer,
        };
        returned = 0x5a5a5a5a;
        assert_eq!(
            NtQueryValueKey(
                key,
                &odd,
                2,
                packet.0.as_mut_ptr().cast(),
                16,
                &mut returned
            ) as u32,
            0xc000000d
        );
        assert_eq!(returned, 0x5a5a5a5a);
        assert_eq!(
            NtQueryValueKey(key, &name, 2, 1 as *mut _, 16, &mut returned) as u32,
            0x80000002
        );
        assert_eq!(
            NtQueryKey(key, 3, packet.0.as_mut_ptr().cast(), 512, &mut returned),
            0
        );
        assert_eq!(
            u32::from_le_bytes(packet.0[..4].try_into().unwrap()) as usize,
            path.len() * 2
        );
        for (pair, unit) in packet.0[4..4 + path.len() * 2].chunks_exact(2).zip(path) {
            assert_eq!(u16::from_le_bytes([pair[0], pair[1]]), unit);
        }
        let child = open_key(key, &deados_win32::wide::<15>("FontSubstitutes"), 1).unwrap();
        assert_eq!(NtClose(child), 0);
        assert_eq!(NtClose(key), 0);
        assert_eq!(NtClose(key) as u32, 0xc0000008);
        assert_eq!(
            NtQueryValueKey(key, ptr::null(), 2, ptr::null_mut(), 0, ptr::null_mut()) as u32,
            0xc0000008
        );
        let empty = open_key(0, &path, 0).unwrap();
        assert_eq!(
            NtQueryKey(empty, 3, packet.0.as_mut_ptr().cast(), 512, &mut returned) as u32,
            0xc0000022
        );
        assert_eq!(NtClose(empty), 0);
        ExitProcess(0);
    }
}
