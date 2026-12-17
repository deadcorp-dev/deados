// SPDX-License-Identifier: GPL-3.0-or-later
// AMD64 and I386 PEB/TEB field adapter derived from Wine include/winternl.h,
// commit 4e9b98f157d13c5a8c86a0eeaf239e1f25553018.
// Copyright (C) the Wine project; Rust adaptation (c) 2026 Patrik Nilsson.
// GPL-3.0-or-later election under LGPL-2.1 section 3; licenses/wine/NOTICE.md.
//! Construct the project's PEB, TEB and Wine-layout process parameters.
//! The page placement and environment reserve are DeadOS ownership policies.
use deados_parameters::{Input, Plan};
pub const BASE: u64 = 0x600000000;
pub const PEB64_PARAMETERS: u64 = 0x20;
pub const TEB: u64 = BASE + 4096;
pub const TEB64_STATIC_TLS: usize = 0x58;
// NT 10 build 26100 _TEB and _TEB32 public symbols, TlsSlots[64].
// The native array occupies the second page, separate from both the
// process parameters and the loader's static TLS vector.
pub const TEB64_TLS_SLOTS: usize = 0x1480;
pub const TEB32_TLS_SLOTS: usize = 0xe10;
pub const BASE_TLS_SLOTS: usize = 64;
pub const TEB_BYTES64: usize = 8192;
const PARAMETER_OFFSET64: usize = 4096 + TEB_BYTES64;
pub const PARAMETERS: u64 = BASE + PARAMETER_OFFSET64 as u64;
pub const CAPACITY: usize = PARAMETER_OFFSET64 + 81920;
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
    let parameter_end = PARAMETER_OFFSET64 + parameters.parameter_bytes() as usize;
    let extent = (parameter_end + ENVIRONMENT_UNITS * 2).next_multiple_of(4096);
    if extent > CAPACITY { return Err(()); }
    parameters.admit(CAPACITY - PARAMETER_OFFSET64, PARAMETERS).map_err(|_| ())?;
    output[..extent].fill(0);
    parameters.build(&mut output[PARAMETER_OFFSET64..extent], PARAMETERS).map_err(|_| ())?;
    // Wine's public win64 PEB fields: ImageBaseAddress, ProcessParameters,
    // NumberOfProcessors, OSMajorVersion, OSMinorVersion and OSPlatformId.
    for (field, value) in [(0x10, image), (PEB64_PARAMETERS as usize, PARAMETERS)] {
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
// The x86 adapter describes only initialized fields, not the complete
// version-dependent Windows PEB/TEB. Offsets follow the licensed PEB32/TEB32
// and NT_TIB declarations; other fields remain zero until their owners exist.
#[repr(C)]
struct Peb32Prefix {
    flags: [u8; 4],
    mutant: u32,
    image: u32,
    loader: u32,
    parameters: u32,
    reserved1: [u32; 20],
    processors: u32,
    reserved2: [u32; 15],
    major: u32,
    minor: u32,
    build: u16,
    csd: u16,
    platform: u32,
}
#[repr(C)]
struct Tib32 {
    exception_list: u32,
    stack_base: u32,
    stack_limit: u32,
    subsystem: u32,
    fiber: u32,
    arbitrary: u32,
    self_pointer: u32,
}
#[repr(C)]
struct Teb32Prefix {
    tib: Tib32,
    environment: u32,
    process_id: u32,
    thread_id: u32,
    rpc: u32,
    tls_pointer: u32,
    peb: u32,
    last_error: u32,
}
const TEB32_DEALLOCATION_STACK: usize = 0xe0c;
pub const PEB32_PARAMETERS: u64 = core::mem::offset_of!(Peb32Prefix, parameters) as u64;
pub const TEB32_STATIC_TLS: usize = core::mem::offset_of!(Teb32Prefix, tls_pointer);
pub const TEB_BYTES32: usize = 8192;
pub const PARAMETER_OFFSET32: usize = 4096 + TEB_BYTES32;
pub const CAPACITY32: usize = 98304;
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Peb32Prefix>() == 0xb4);
    assert!(offset_of!(Peb32Prefix, image) == 8);
    assert!(offset_of!(Peb32Prefix, parameters) == 0x10);
    assert!(offset_of!(Peb32Prefix, processors) == 0x64);
    assert!(offset_of!(Peb32Prefix, major) == 0xa4);
    assert!(offset_of!(Peb32Prefix, minor) == 0xa8);
    assert!(offset_of!(Peb32Prefix, build) == 0xac);
    assert!(offset_of!(Peb32Prefix, platform) == 0xb0);
    assert!(size_of::<Tib32>() == 0x1c);
    assert!(offset_of!(Tib32, self_pointer) == 0x18);
    assert!(size_of::<Teb32Prefix>() == 0x38);
    assert!(offset_of!(Teb32Prefix, process_id) == 0x20);
    assert!(offset_of!(Teb32Prefix, thread_id) == 0x24);
    assert!(TEB32_STATIC_TLS == 0x2c);
    assert!(offset_of!(Teb32Prefix, peb) == 0x30);
    assert!(offset_of!(Teb32Prefix, last_error) == 0x34);
    assert!(TEB32_DEALLOCATION_STACK + 4 == TEB32_TLS_SLOTS);
    assert!(TEB32_TLS_SLOTS + 4 * BASE_TLS_SLOTS <= TEB_BYTES32);
    assert!(TEB64_TLS_SLOTS + 8 * BASE_TLS_SLOTS <= TEB_BYTES64);
    assert!(TEB + TEB_BYTES64 as u64 == PARAMETERS);
};

/// Caller supplies the independently admitted process and stack reservations
/// and the owning process/thread identity. The serializer never creates them.
#[derive(Clone, Copy, Debug)]
pub struct Startup32 {
    pub base: u64,
    pub image: u64,
    pub stack_base: u64,
    pub stack_limit: u64,
    pub stack_top: u64,
    pub version: [u32; 3],
    pub processors: u32,
    pub process_id: u32,
    pub thread_id: u32,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Placement32 {
    pub peb: u32,
    pub teb: u32,
    pub parameters: u32,
    pub bytes: usize,
}

/// Independent thread environment, sharing a process-owned PEB.
#[derive(Clone, Copy, Debug)]
pub struct ThreadStartup32 {
    pub teb: u64,
    pub peb: u64,
    pub stack_base: u64,
    pub stack_limit: u64,
    pub stack_top: u64,
    pub process_id: u32,
    pub thread_id: u32,
}
fn validate_thread32(thread: ThreadStartup32) -> Result<(), ()> {
    use crate::memory::UserLayout;
    let layout = UserLayout::Compat32;
    let stack_bytes = thread.stack_top.checked_sub(thread.stack_base).ok_or(())?;
    if thread.process_id == 0 || thread.thread_id == 0
        || [thread.teb, thread.peb, thread.stack_base, thread.stack_limit, thread.stack_top]
            .iter().any(|address| address & 4095 != 0)
        || !layout.contains(thread.teb, TEB_BYTES32 as u64)
        || !layout.contains(thread.peb, 4096)
        || !layout.contains(thread.stack_base, stack_bytes)
        || thread.stack_limit < thread.stack_base || thread.stack_limit >= thread.stack_top
    {
        return Err(());
    }
    let teb_end = thread.teb + TEB_BYTES32 as u64;
    let peb_end = thread.peb + 4096;
    if (thread.teb < peb_end && thread.peb < teb_end)
        || (thread.teb < thread.stack_top && thread.stack_base < teb_end)
        || (thread.peb < thread.stack_top && thread.stack_base < peb_end)
    {
        return Err(());
    }
    Ok(())
}
fn write_teb32(thread: ThreadStartup32, out: &mut [u8; TEB_BYTES32]) {
    use core::mem::offset_of;
    out.fill(0);
    for (offset, value) in [
        (offset_of!(Tib32, exception_list), u32::MAX),
        (offset_of!(Tib32, stack_base), thread.stack_top as u32),
        (offset_of!(Tib32, stack_limit), thread.stack_limit as u32),
        (offset_of!(Tib32, self_pointer), thread.teb as u32),
        (offset_of!(Teb32Prefix, process_id), thread.process_id),
        (offset_of!(Teb32Prefix, thread_id), thread.thread_id),
        (offset_of!(Teb32Prefix, peb), thread.peb as u32),
        (TEB32_DEALLOCATION_STACK, thread.stack_base as u32),
    ] {
        out[offset..offset+4].copy_from_slice(&value.to_le_bytes());
    }
}
pub fn build_teb32(thread: ThreadStartup32, out: &mut [u8; TEB_BYTES32]) -> Result<(), ()> {
    validate_thread32(thread)?;
    write_teb32(thread, out);
    Ok(())
}

/// Construct normalized PE32 process parameters and selected initial PEB/TEB
/// fields. Validate the complete reserved extent before writing any byte.
/// Two TEB pages are owned; this is not an assertion about Windows allocation
/// size or about fields not implemented by this runtime.
pub fn build32(
    input: Input<'_>,
    startup: Startup32,
    output: &mut [u8; CAPACITY32],
) -> Result<Placement32, ()> {
    use core::mem::offset_of;
    use crate::memory::UserLayout;
    use deados_parameters::PointerWidth;
    let layout = UserLayout::Compat32;
    if input.environment.len() > ENVIRONMENT_UNITS || startup.processors == 0
        || startup.base & 4095 != 0 || startup.image & 4095 != 0
        || !layout.contains(startup.image, 4096)
    {
        return Err(());
    }
    let build_number = u16::try_from(startup.version[2]).map_err(|_| ())?;
    let plan = Plan::new_for_width(input, PointerWidth::Bits32).map_err(|_| ())?;
    let extent = PARAMETER_OFFSET32.checked_add(plan.parameter_bytes() as usize)
        .and_then(|n| n.checked_add(ENVIRONMENT_UNITS * 2))
        .and_then(|n| n.checked_add(4095)).map(|n| n & !4095).ok_or(())?;
    if extent > CAPACITY32 || !layout.contains(startup.base, extent as u64) {
        return Err(());
    }
    let end = startup.base + extent as u64;
    if (startup.base..end).contains(&startup.image)
        || (startup.base < startup.stack_top && startup.stack_base < end)
    {
        return Err(());
    }
    let placement = Placement32 {
        peb: startup.base as u32,
        teb: (startup.base + 4096) as u32,
        parameters: (startup.base + PARAMETER_OFFSET32 as u64) as u32,
        bytes: extent,
    };
    let thread = ThreadStartup32 {
        teb: u64::from(placement.teb), peb: u64::from(placement.peb),
        stack_base: startup.stack_base, stack_limit: startup.stack_limit, stack_top: startup.stack_top,
        process_id: startup.process_id, thread_id: startup.thread_id,
    };
    validate_thread32(thread)?;
    plan.admit(extent - PARAMETER_OFFSET32, u64::from(placement.parameters)).map_err(|_| ())?;
    output[..extent].fill(0);
    plan.build(&mut output[PARAMETER_OFFSET32..extent], u64::from(placement.parameters))
        .expect("admitted normalized PE32 parameters");
    let mut put = |offset: usize, value: u32| {
        output[offset..offset+4].copy_from_slice(&value.to_le_bytes());
    };
    for (offset, value) in [
        (offset_of!(Peb32Prefix, image), startup.image as u32),
        (PEB32_PARAMETERS as usize, placement.parameters),
        (offset_of!(Peb32Prefix, processors), startup.processors),
        (offset_of!(Peb32Prefix, major), startup.version[0]),
        (offset_of!(Peb32Prefix, minor), startup.version[1]),
        (offset_of!(Peb32Prefix, build), u32::from(build_number)),
        (offset_of!(Peb32Prefix, platform), 2),
    ] {
        put(offset, value);
    }
    write_teb32(thread, (&mut output[4096..PARAMETER_OFFSET32]).try_into().unwrap());
    Ok(placement)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_pe32_thread_records_share_peb_but_not_mutable_thread_state() {
        let first = ThreadStartup32 {
            teb: 0x61001000, peb: 0x61000000, stack_base: 0x6fff0000,
            stack_limit: 0x6fffc000, stack_top: 0x70000000, process_id: 8, thread_id: 12,
        };
        let second = ThreadStartup32 {
            teb: 0x62000000, stack_base: 0x6f000000, stack_limit: 0x6f00c000,
            stack_top: 0x6f010000, thread_id: 16, ..first
        };
        let mut a = [0xa5; TEB_BYTES32];
        let mut b = [0x5a; TEB_BYTES32];
        build_teb32(first, &mut a).unwrap();
        build_teb32(second, &mut b).unwrap();
        let word = |bytes: &[u8], at| u32::from_le_bytes(bytes[at..at+4].try_into().unwrap());
        assert_eq!(word(&a, 0x30), word(&b, 0x30));
        assert_ne!(word(&a, 0x18), word(&b, 0x18));
        assert_ne!(word(&a, 0x24), word(&b, 0x24));
        assert_ne!(word(&a, 4), word(&b, 4));
        a[0x34..0x38].copy_from_slice(&42u32.to_le_bytes());
        assert_eq!(word(&b, 0x34), 0);
        let before = b;
        assert!(build_teb32(ThreadStartup32 { teb: second.peb, ..second }, &mut b).is_err());
        assert!(build_teb32(ThreadStartup32 { teb: second.stack_base, ..second }, &mut b).is_err());
        assert_eq!(b, before);
    }

    #[test]
    fn pe32_startup_pointers_and_thread_identity_are_width_correct() {
        let directory = deados_abi::ascii_wide::<3>("C:\\");
        let path = deados_abi::ascii_wide::<8>("C:\\x.exe");
        let command = [65; 32766];
        let input = Input {
            directory: &directory, dll_path: &[], image_path: &path,
            command_line: &command, window_title: &[], desktop: &[],
            shell: &[], environment: &[65, 61, 66, 0, 0],
        };
        let startup = Startup32 {
            base: 0x61000000, image: 0x50000000,
            stack_base: 0x6fff0000, stack_limit: 0x6fffc000, stack_top: 0x70000000,
            version: [10, 0, 26100], processors: 4, process_id: 12, thread_id: 16,
        };
        let mut output = [0xa5; CAPACITY32];
        let mapped = build32(input, startup, &mut output).unwrap();
        assert_eq!((mapped.peb, mapped.teb, mapped.parameters), (0x61000000, 0x61001000, 0x61003000));
        let word = |at| u32::from_le_bytes(output[at..at+4].try_into().unwrap());
        assert_eq!(word(8), startup.image as u32);
        assert_eq!(word(0x10), mapped.parameters);
        assert_eq!(word(0x64), 4);
        assert_eq!(word(0xac), 26100);
        for (offset, value) in [(0, u32::MAX),(4, 0x70000000),(8, 0x6fffc000),
            (0x18, mapped.teb), (0x20,12),(0x24,16),(0x30,mapped.peb),(0x34,0),
            (TEB32_DEALLOCATION_STACK,0x6fff0000)] {
            assert_eq!(word(4096 + offset), value);
        }
        let command_at = (word(PARAMETER_OFFSET32 + 0x44) - mapped.peb) as usize;
        assert_eq!(word(PARAMETER_OFFSET32 + 0x40) & 0xffff, 65532);
        assert_eq!(&output[command_at..command_at+4], &[65,0,65,0]);
        let env_at = (word(PARAMETER_OFFSET32 + 0x48) - mapped.peb) as usize;
        assert!(env_at + ENVIRONMENT_UNITS * 2 <= mapped.bytes);
        assert_eq!(&output[env_at..env_at+10], &[65,0,61,0,66,0,0,0,0,0]);
        assert!(output[mapped.bytes..].iter().all(|&b| b == 0xa5));
        let before = output;
        for invalid in [
            Startup32 { base: 0x7ffdf000, ..startup },
            Startup32 { base: 1<<32, ..startup },
            Startup32 { base: startup.stack_base, ..startup },
            Startup32 { image: 1<<32, ..startup },
            Startup32 { stack_top: 1<<32, ..startup },
            Startup32 { stack_limit: startup.stack_top, ..startup },
            Startup32 { thread_id: 0, ..startup },
            Startup32 { version: [10,0,65536], ..startup },
        ] {
            assert!(build32(input, invalid, &mut output).is_err());
            assert_eq!(output, before);
        }
    }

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
            u16::from_le_bytes(bytes[PARAMETER_OFFSET64 + 0x70..PARAMETER_OFFSET64 + 0x72].try_into().unwrap()),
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
        let slots = 4096 + TEB64_TLS_SLOTS;
        assert!(bytes[slots..slots + 8 * BASE_TLS_SLOTS].iter().all(|&b| b == 0));
        let command_at = (qword(PARAMETER_OFFSET64 + 0x78) - BASE) as usize;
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
        let environment = (qword(PARAMETER_OFFSET64 + 0x80) - BASE) as usize;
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
