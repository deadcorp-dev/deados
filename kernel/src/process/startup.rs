// SPDX-License-Identifier: GPL-3.0-or-later
// AMD64 PEB/TEB field adapter derived from Wine include/winternl.h,
// commit 4e9b98f157d13c5a8c86a0eeaf239e1f25553018.
// Copyright (C) the Wine project; Rust adaptation (c) 2026 Patrik Nilsson.
// GPL-3.0-or-later election under LGPL-2.1 section 3; licenses/wine/NOTICE.md.
//! Construct the project's PEB, TEB and Wine-layout process parameters.
//! The page placement and environment reserve are DeadOS ownership policies.
use deados_parameters::{Input, Plan};
pub const BASE: u64 = 0x600000000;
pub const TEB: u64 = BASE + 4096;
pub const PARAMETERS: u64 = BASE + 8192;
pub const CAPACITY: usize = 90112;
pub const ENVIRONMENT_UNITS: usize = 4096;

pub fn build(
    input: Input<'_>, image: u64, stack: u64, stack_bytes: u64,
    version: [u32; 3], processors: u32, output: &mut [u8; CAPACITY],
) -> Result<usize, ()> {
    if input.environment.len() > ENVIRONMENT_UNITS || processors == 0 { return Err(()); }
    let stack_top = stack.checked_add(stack_bytes).ok_or(())?;
    let build_number = u16::try_from(version[2]).map_err(|_| ())?;
    let parameters = Plan::new(input).map_err(|_| ())?;
    // Reserve capacity for later process-owned environment updates. This is
    // unrelated to a reference process allocation or native heap slack.
    let parameter_end = 8192 + parameters.parameter_bytes() as usize;
    let extent = (parameter_end + ENVIRONMENT_UNITS * 2).next_multiple_of(4096);
    if extent > CAPACITY { return Err(()); }
    parameters.admit(CAPACITY - 8192, PARAMETERS).map_err(|_| ())?;
    output[..extent].fill(0);
    parameters.build(&mut output[8192..extent], PARAMETERS).map_err(|_| ())?;
    // Wine's public win64 PEB fields: ImageBaseAddress, ProcessParameters,
    // NumberOfProcessors, OSMajorVersion, OSMinorVersion and OSPlatformId.
    for (field, value) in [(0x10, image), (0x20, PARAMETERS)] {
        output[field..field+8].copy_from_slice(&value.to_le_bytes());
    }
    for (field, value) in [(0xb8, processors), (0x118, version[0]), (0x11c, version[1]), (0x124, 2)] {
        output[field..field+4].copy_from_slice(&value.to_le_bytes());
    }
    output[0x120..0x122].copy_from_slice(&build_number.to_le_bytes());
    // NT_TIB: ExceptionList, StackBase, StackLimit, Self; TEB: Peb.
    for (field, value) in [(0, u64::MAX), (8, stack_top), (16, stack), (0x30, TEB), (0x60, BASE)] {
        output[4096+field..4096+field+8].copy_from_slice(&value.to_le_bytes());
    }
    Ok(extent)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maximum_command_fits_owned_pages_and_overflow_never_changes_the_buffer() {
        let directory = deados_abi::ascii_wide::<3>("C:\\");
        let image = deados_abi::ascii_wide::<8>("C:\\x.exe");
        let command = [65; 32766];
        let input = Input {
            directory: &directory,
            dll_path: &[],
            image_path: &image,
            command_line: &command,
            window_title: &[],
            desktop: &[],
            shell: &[],
            environment: &[0, 0],
        };
        let mut bytes = [0xa5; CAPACITY];
        let count = build(
            input,
            0x140000000,
            0x700000000,
            262144,
            [10, 0, 65535],
            4,
            &mut bytes,
        )
        .unwrap();
        assert!(count <= CAPACITY);
        assert_eq!(u32::from_le_bytes(bytes[0xb8..0xbc].try_into().unwrap()),4);
        assert_eq!(
            u16::from_le_bytes(bytes[8192 + 0x70..8192 + 0x72].try_into().unwrap()),
            65532
        );
        let before = bytes;
        assert!(build(input, 0, u64::MAX, 1, [10, 0, 0], 4, &mut bytes).is_err());
        assert_eq!(bytes, before);
    }
    #[test]
    fn process_parameters_and_teb_point_into_the_same_owned_allocation() {
        let directory = deados_abi::ascii_wide::<3>("C:\\");
        let image = deados_abi::ascii_wide::<8>("C:\\x.exe");
        let command = [34, 67, 58, 92, 120, 46, 101, 120, 101, 34, 32, 47, 120];
        let input = Input {
            directory: &directory,
            dll_path: &[],
            image_path: &image,
            command_line: &command,
            window_title: &[],
            desktop: &[],
            shell: &[],
            environment: &[65, 61, 66, 0, 0],
        };
        let mut bytes = [0xa5; CAPACITY];
        let length = build(
            input,
            0x140000000,
            0x700000000,
            32768,
            [10, 0, 0],
            1,
            &mut bytes,
        )
        .unwrap();
        let qword = |at| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        assert_eq!(qword(0x20), PARAMETERS);
        assert_eq!(qword(4096 + 0x60), BASE);
        assert_eq!(qword(4096 + 0x30), TEB);
        let command_at = (qword(8192 + 0x78) - BASE) as usize;
        for (index, unit) in command.into_iter().enumerate() {
            assert_eq!(
                u16::from_le_bytes(
                    bytes[command_at + index * 2..command_at + index * 2 + 2]
                        .try_into()
                        .unwrap()
                ),
                unit
            );
        }
        let environment = (qword(8192 + 0x80) - BASE) as usize;
        assert!(environment + ENVIRONMENT_UNITS * 2 <= length);
        assert!(bytes[length..].iter().all(|b| *b == 0xa5));
        let before = bytes;
        assert!(
            build(
                Input {
                    directory: &[],
                    ..input
                },
                0,
                0,
                0,
                [10, 0, 0],
                1,
                &mut bytes
            )
            .is_err()
        );
        assert_eq!(bytes, before);
    }
}
