use core::{ffi::c_void, ptr};
use deados_win32::{files::*, ntdll::*, *};
const NT: &str = "\\??\\C:\\Windows\\System32\\Config\\SOFTWARE";
const DOS: &str = "C:\\Windows\\System32\\Config\\SOFTWARE\0";
#[repr(C, align(8))]
struct Packet([u8; 64]);
static READ_ONLY: [u64; 4] = [0x5a5a5a5a5a5a5a5a; 4];
macro_rules! check {
    ($condition:expr,$code:expr) => {
        if !$condition {
            ExitProcess($code);
        }
    };
}
pub unsafe fn run() {
    unsafe {
        let path = wide::<{ NT.len() }>(NT);
        let unicode = UnicodeString::from_slice(&path);
        let attributes = ObjectAttributes::new(0, &unicode);
        let mut io = IoStatusBlock {
            status: 0xa5a5a5a5,
            padding: 0x5a5a5a5a,
            information: usize::MAX,
        };
        let mut first = 0;
        check!(
            NtOpenFile(&mut first, 0x80000000, &attributes, &mut io, 0, 0x60) == 0,
            100
        );
        check!(
            io.status == 0 && io.information == 1 && io.padding == 0x5a5a5a5a,
            101
        );
        let mut second = usize::MAX;
        io.status = 0x5a5a5a5a;
        check!(
            NtOpenFile(&mut second, 0x80000000, &attributes, &mut io, 7, 0x60) as u32 == 0xc0000043,
            102
        );
        check!(second == usize::MAX && io.status == 0x5a5a5a5a, 103);
        check!(NtClose(first) == 0, 104);
        check!(
            NtOpenFile(&mut first, 0x80000000, &attributes, &mut io, 7, 0x60) == 0,
            105
        );
        check!(
            NtOpenFile(&mut second, 0x40000000, &attributes, &mut io, 7, 0x60) as u32 == 0xc0000022,
            106
        );
        let mut packet = Packet([0xa5; 64]);
        check!(
            NtQueryInformationFile(first, &mut io, packet.0.as_mut_ptr().cast(), 24, 5) == 0,
            107
        );
        let eof = u64::from_le_bytes(packet.0[8..16].try_into().unwrap());
        check!(eof >= 8192 && eof % 4096 == 0, 108);
        check!(
            packet.0[21] == 0 && packet.0[24] == 0xa5 && io.information == 24,
            109
        );
        check!(
            NtQueryInformationFile(first, &mut io, packet.0.as_mut_ptr().cast(), 24, 59) == 0,
            127
        );
        let id = u64::from_le_bytes(packet.0[8..16].try_into().unwrap());
        check!(id != 0, 128);
        let mut name = Packet([0xa5; 64]);
        check!(
            NtQueryInformationFile(first, &mut io, name.0.as_mut_ptr().cast(), 5, 9) as u32
                == 0x80000005,
            129
        );
        check!(io.information == 4 && name.0[4] == 0xa5, 130);
        let mut all = [0u64; 40];
        check!(
            NtQueryInformationFile(first, &mut io, all.as_mut_ptr().cast(), 320, 18) == 0,
            131
        );
        let wire = core::slice::from_raw_parts(all.as_ptr().cast::<u8>(), 320);
        check!(
            u32::from_le_bytes(wire[88..92].try_into().unwrap()) == 0x20,
            132
        );
        check!(
            u64::from_le_bytes(wire[64..72].try_into().unwrap()) == id && wire[100..102] == [92, 0],
            133
        );
        check!(
            NtReadFile(
                first,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                packet.0.as_mut_ptr().cast(),
                4,
                ptr::null(),
                ptr::null()
            ) == 0,
            110
        );
        check!(
            &packet.0[..4] == b"regf" && io.information == 4 && io.padding == 0x5a5a5a5a,
            111
        );
        let mut position = 0u64;
        check!(
            NtQueryInformationFile(first, &mut io, (&raw mut position).cast(), 8, 14) == 0
                && position == 4,
            112
        );
        let zero = 0u64;
        check!(
            NtSetInformationFile(first, &mut io, (&raw const zero).cast(), 8, 14) == 0,
            113
        );
        check!(
            NtReadFile(
                first,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                READ_ONLY.as_ptr() as *mut c_void,
                4,
                ptr::null(),
                ptr::null()
            ) as u32
                == 0xc0000005,
            114
        );
        check!(
            NtQueryInformationFile(first, &mut io, (&raw mut position).cast(), 8, 14) == 0
                && position == 0,
            115
        );
        let at = (eof - 2) as i64;
        packet.0.fill(0xa5);
        check!(
            NtReadFile(
                first,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                packet.0.as_mut_ptr().cast(),
                8,
                &at,
                ptr::null()
            ) == 0
                && io.information == 2,
            116
        );
        check!(packet.0[2..].iter().all(|b| *b == 0xa5), 117);
        check!(
            NtReadFile(
                first,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                packet.0.as_mut_ptr().cast(),
                8,
                ptr::null(),
                ptr::null()
            ) as u32
                == 0xc0000011
                && io.information == 0,
            118
        );
        check!(
            NtReadFile(
                first,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                ptr::null_mut(),
                0,
                ptr::null(),
                ptr::null()
            ) == 0,
            119
        );
        check!(
            NtClose(first) == 0 && NtClose(first) as u32 == 0xc0000008,
            120
        );
        let dos = wide::<{ DOS.len() }>(DOS);
        let handle = CreateFileW(dos.as_ptr(), 0x80000000, 7, ptr::null(), 3, 0x80, 0);
        check!(handle != usize::MAX, 121);
        let mut size = 0;
        check!(
            GetFileSizeEx(handle, &mut size) != 0 && size == eof as i64,
            122
        );
        let mut count = 0;
        check!(
            ReadFile(
                handle,
                packet.0.as_mut_ptr().cast(),
                4,
                &mut count,
                ptr::null_mut()
            ) != 0
                && count == 4
                && &packet.0[..4] == b"regf",
            123
        );
        let mut seek = 0;
        check!(
            SetFilePointerEx(handle, 0, &mut seek, 0) != 0 && seek == 0,
            124
        );
        check!(GetFileAttributesW(dos.as_ptr()) == 0x21, 125);
        let mut full: FileAttributeData = core::mem::zeroed();
        check!(
            GetFileAttributesExW(dos.as_ptr(), 0, &mut full) != 0
                && full.size_low == eof as u32
                && full.attributes == 0x21,
            126
        );
        // This final real handle is deliberately left open: process teardown must
        // release its description and sharing reservation along with the mappings.
    }
}
