//! The versioned private transport between the selected Win32 provider and
//! kernel services. Public application entry points retain Win32 signatures.
#![no_std]
pub const fn ascii_wide<const N: usize>(text: &str) -> [u16; N] {
    let bytes = text.as_bytes();
    assert!(bytes.len() == N);
    let mut output = [0; N];
    let mut i = 0;
    while i < N {
        assert!(bytes[i] <= 127);
        output[i] = bytes[i] as u16;
        i += 1;
    }
    output
}
pub mod registry;
pub const REGISTRY_SERVICE: u64 = 0x1020;
pub const ADMIN_MEMBERSHIP_SERVICE: u64 = 0x1021;
pub const GUI_SERVICE: u64 = 0x1000;
pub const FILE_REPLACE_SERVICE: u64 = 0x1001;
pub const TICK_SERVICE: u64 = 0x1002;
pub const MODULE_SERVICE: u64 = 0x1003;
pub const PROCESS_MODULE_CAPACITY: usize = 96;
/// Module-service status: another thread owns the process loader. The caller
/// waits with thread service 13 and retries; it never reaches applications.
pub const LOADER_BUSY: u32 = 0xffff_0001;
// Clock values: operation 0 UTC FILETIME, 1 performance count, 2 frequency.
pub const CLOCK_SERVICE: u64 = 0x1004;
// Timer resolution uses 100 ns units. Set takes desired, enable, output.
// Query takes three output pointers. Both return NTSTATUS.
pub const CLOCK_SET_RESOLUTION: u64 = 3;
pub const CLOCK_QUERY_RESOLUTION: u64 = 4;
// Current-process error-mode state: operation 0 read, 1 replace, returning old.
pub const ERROR_MODE_SERVICE: u64 = 0x1005;
/// Process snapshot transport, exclusively between KERNEL32 and the kernel.
pub const PROCESS_SNAPSHOT_SERVICE: u64 = 0x1006;
/// Private station/desktop transport. Operations 25..=32 use no native
/// pointers inside the request, including for a 32-bit caller.
pub const INTERACTIVE_STATION: u32 = 0x5c000000;
pub const DEFAULT_DESKTOP: u32 = INTERACTIVE_STATION + 1;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UserObjectInfo {
    pub name: [u16; 128],
    pub dacl: [u8; 512],
    pub access: u32,
    pub flags: u32,
}
const _: () = assert!(core::mem::size_of::<UserObjectInfo>() == 776);

/// Width-independent transfer from the loader catalogue to the Win32 provider.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ModuleSnapshotEntry {
    pub base: u64,
    pub entry: u64,
    pub usage: u64,
    pub bytes: u32,
    pub pid: u32,
    pub path: [u16; 512],
}
const _: () = assert!(core::mem::size_of::<ModuleSnapshotEntry>() == 1056);
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PrimaryTokenInfo {
    pub session: u32,
    pub sid: [u8; 68],
}
const _: () = assert!(core::mem::size_of::<PrimaryTokenInfo>() == 72);
/// TOKEN_STATISTICS has the same layout on i686 and AMD64.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TokenStatistics {
    pub id: u64,
    pub authentication: u64,
    pub expiration: i64,
    pub kind: u32,
    pub level: u32,
    pub charged: u32,
    pub available: u32,
    pub groups: u32,
    pub privileges: u32,
    pub modified: u64,
}
const _: () = {
    assert!(core::mem::size_of::<TokenStatistics>() == 56);
    assert!(core::mem::offset_of!(TokenStatistics, kind) == 24);
    assert!(core::mem::offset_of!(TokenStatistics, modified) == 48);
};
/// Internal, pointer-free transfer of captured SID bytes on both PE machines.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TokenFilter {
    pub remove_privileges: u64,
    pub disable: u32,
    pub restrict: u32,
    pub disabled: [[u8; 68]; 17],
    pub restricting: [[u8; 68]; 8],
    pub reserved: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TokenGroupList {
    pub count: u32,
    pub flags: u32,
    pub attributes: [u32; 16],
    pub sids: [[u8; 68]; 16],
}
const _: () = {
    assert!(core::mem::size_of::<TokenFilter>() == 1720);
    assert!(core::mem::size_of::<TokenGroupList>() == 1160);
};
pub const SYSTEM_TIMES_SERVICE: u64 = 0x1007;
/// NtQuerySystemInformation's processor-performance subset.
pub const PROCESSOR_TIMES_SERVICE: u64 = 0x100d;
/// Private thread creation, current-thread exit and exit-status query;
/// operation 0 takes a ThreadStart pointer and a group-zero affinity mask
/// (zero inherits the process mask).
/// operation 13 waits while another thread owns the process loader.
pub const THREAD_SERVICE: u64 = 0x100e;
/// Thread operations 29 and 30 exchange a terminated UTF-16 buffer.
pub const THREAD_DESCRIPTION_UNITS: usize = 512;
/// CPU-local query; no World or user argument buffers are accessed.
pub const CURRENT_PROCESSOR_SERVICE: u64 = 0x100f;
/// Private KERNEL32-to-executive dispatcher object transport.
pub const SYNC_SERVICE: u64 = 0x1010;
/// SYNC_CREATE and SYNC_CREATE_EX pass a SyncCreate pointer, the optional
/// access mask and an optional caller-width absolute security descriptor.
pub const SYNC_CREATE: u64 = 0;
pub const SYNC_SET_EVENT: u64 = 1;
pub const SYNC_RESET_EVENT: u64 = 2;
pub const SYNC_RELEASE_MUTEX: u64 = 3;
pub const SYNC_RELEASE_SEMAPHORE: u64 = 4;
pub const SYNC_OPEN: u64 = 5;
pub const SYNC_SET_TIMER: u64 = 6;
pub const SYNC_CANCEL_TIMER: u64 = 7;
pub const SYNC_CREATE_EX: u64 = 8;
pub const SYNC_FLUSH_WRITES: u64 = 9;
pub const SYNC_YIELD: u64 = 10;
pub const SYNC_SIGNAL: u64 = 11;
pub const THREAD_TERMINATE: u64 = 31;
pub const WAIT_MANY_SERVICE: u64 = 0x1011;
pub const WAIT_ALL: u64 = 1;
pub const WAIT_ALERTABLE: u64 = 2;
pub const WAIT_MESSAGES: u64 = 4;
pub const WAIT_INPUT_AVAILABLE: u64 = 8;
pub const WAIT_QUEUE_MASK: u64 = 0xffff_0000;
pub const WAIT_IO_COMPLETION: u32 = 0xc0;
pub const ADDRESS_WAIT_SERVICE: u64 = 0x1012;
pub const ADDRESS_WAKE_SERVICE: u64 = 0x1013;
pub const AFFINITY_SERVICE: u64 = 0x1014;
pub const MEMORY_PROTECT_SERVICE: u64 = 0x1015;
pub const MEMORY_QUERY_SERVICE: u64 = 0x1016;
pub const SECTION_SERVICE: u64 = 0x1017;
/// Private KERNEL32 working-set trim transport; 0=quota trim, 1=PSAPI trim.
pub const WORKING_SET_SERVICE: u64 = 0x1018;
/// Private NTDLL exception transport. Operation 0 is NtContinue (context,
/// alert); operation 1 is NtRaiseException (record, context, first chance).
/// Records and contexts use the caller's own machine layout. A successful
/// call resumes the thread at the context or its exception dispatcher.
pub const EXCEPTION_SERVICE: u64 = 0x101a;
/// Same-process user APC transport. Operation 0 queues (thread, callback,
/// data). Operation 1 copies and removes the current thread's first APC.
pub const APC_SERVICE: u64 = 0x101b;
/// Global string atom service. Operations 0 and 1 add and look up a
/// counted UTF-16 name. Operation 2 drops a reference to an atom ID.
pub const ATOM_SERVICE: u64 = 0x101c;
/// Counted application diagnostics for the system serial debug sink.
pub const DEBUG_STRING_SERVICE: u64 = 0x101d;
pub const DEBUG_STRING_UNITS: usize = 512;
/// Process handle, source, destination, length and optional caller-sized count.
pub const HANDLE_SERVICE: u64 = 0x101e;
pub const HANDLE_DUPLICATE: u64 = 0;
pub const HANDLE_GET_INFORMATION: u64 = 1;
pub const HANDLE_SET_INFORMATION: u64 = 2;
pub const HANDLE_QUERY_OBJECT: u64 = 3;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ObjectQuery {
    pub attributes: u32,
    pub access: u32,
    pub handles: u32,
    pub references: u32,
    pub kind: [u16; 24],
    pub units: u32,
    pub name: [u16; 512],
}
const _: () = assert!(core::mem::size_of::<ObjectQuery>() == 1092);
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HandleDuplicate {
    pub source_process: u64,
    pub source: u64,
    pub target_process: u64,
    pub output: u64,
    pub desired_access: u32,
    pub inherit: u32,
    pub options: u32,
    pub reserved: u32,
}
const _: () = {
    assert!(core::mem::size_of::<HandleDuplicate>() == 48);
    assert!(core::mem::offset_of!(HandleDuplicate, output) == 24);
    assert!(core::mem::offset_of!(HandleDuplicate, desired_access) == 32);
};
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct UserApc {
    pub callback: u64,
    pub data: u64,
}
/// Extended private alertable-wait delivery. Kind 1 is a user APC and
/// kind 2 is a Win32 file completion with the original OVERLAPPED pointer.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ApcDelivery {
    pub routine: UserApc,
    pub status: u32,
    pub bytes: u32,
    pub kind: u32,
    pub reserved: u32,
}
const _: () = {
    assert!(core::mem::size_of::<ApcDelivery>() == 32);
    assert!(core::mem::offset_of!(ApcDelivery, status) == 16);
};
/// Byte offset of the exception record from RSP at the native dispatcher entry.
pub const NATIVE_EXCEPTION_RECORD_OFFSET: u64 = 0x4f0;
/// Byte offset of the machine frame (Rip, Cs, EFlags, Rsp, Ss) that follows
/// the record, from RSP at the native dispatcher entry.
pub const NATIVE_EXCEPTION_MACHINE_FRAME_OFFSET: u64 = NATIVE_EXCEPTION_RECORD_OFFSET + 0xa0;
/// Private transport for the native section query. The output layouts
/// below are independent of the syscall packet.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SectionQuery {
    pub section: u64,
    pub class: u32,
    pub reserved: u32,
    pub information: u64,
    pub length: u64,
    pub returned: u64,
}
const _: () = {
    assert!(core::mem::size_of::<SectionQuery>() == 40);
    assert!(core::mem::offset_of!(SectionQuery, information) == 16);
    assert!(core::mem::offset_of!(SectionQuery, returned) == 32);
};

/// Native AMD64 section query classes (NtQuerySection).
pub const SECTION_BASIC_INFORMATION_CLASS: u32 = 0;
pub const SECTION_IMAGE_INFORMATION_CLASS: u32 = 1;
pub const SECTION_RELOCATION_INFORMATION_CLASS: u32 = 2;
pub const SECTION_ORIGINAL_BASE_INFORMATION_CLASS: u32 = 3;

/// SECTION_BASIC_INFORMATION. The ABI padding is not a returned field.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct SectionBasicInformation {
    pub base_address: u64,
    pub allocation_attributes: u32,
    pub padding: u32,
    pub maximum_size: i64,
}

/// SECTION_IMAGE_INFORMATION, x64 Windows NT 10 (build 26100 symbols).
/// The flag byte contains the native image-information bit fields.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct SectionImageInformation {
    pub transfer_address: u64,
    pub zero_bits: u32,
    pub padding: u32,
    pub maximum_stack_size: u64,
    pub committed_stack_size: u64,
    pub subsystem_type: u32,
    pub subsystem_minor_version: u16,
    pub subsystem_major_version: u16,
    pub os_major_version: u16,
    pub os_minor_version: u16,
    pub image_characteristics: u16,
    pub dll_characteristics: u16,
    pub machine: u16,
    pub image_contains_code: u8,
    pub image_flags: u8,
    pub loader_flags: u32,
    pub image_file_size: u32,
    pub checksum: u32,
}
const _: () = {
    assert!(core::mem::size_of::<SectionBasicInformation>() == 24);
    assert!(core::mem::align_of::<SectionBasicInformation>() == 8);
    assert!(core::mem::offset_of!(SectionBasicInformation, allocation_attributes) == 8);
    assert!(core::mem::offset_of!(SectionBasicInformation, maximum_size) == 16);
    assert!(core::mem::size_of::<SectionImageInformation>() == 64);
    assert!(core::mem::align_of::<SectionImageInformation>() == 8);
    assert!(core::mem::offset_of!(SectionImageInformation, maximum_stack_size) == 16);
    assert!(core::mem::offset_of!(SectionImageInformation, committed_stack_size) == 24);
    assert!(core::mem::offset_of!(SectionImageInformation, subsystem_type) == 32);
    assert!(core::mem::offset_of!(SectionImageInformation, subsystem_minor_version) == 36);
    assert!(core::mem::offset_of!(SectionImageInformation, os_major_version) == 40);
    assert!(core::mem::offset_of!(SectionImageInformation, image_characteristics) == 44);
    assert!(core::mem::offset_of!(SectionImageInformation, machine) == 48);
    assert!(core::mem::offset_of!(SectionImageInformation, image_flags) == 51);
    assert!(core::mem::offset_of!(SectionImageInformation, loader_flags) == 52);
    assert!(core::mem::offset_of!(SectionImageInformation, image_file_size) == 56);
    assert!(core::mem::offset_of!(SectionImageInformation, checksum) == 60);
};

/// I386 MEMORY_BASIC_INFORMATION (winnt.h). No PartitionId on I386.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MemoryBasicInformation32 {
    pub base: u32,
    pub allocation_base: u32,
    pub allocation_protection: u32,
    pub region_size: u32,
    pub state: u32,
    pub protection: u32,
    pub kind: u32,
}
const _: () = {
    assert!(core::mem::size_of::<MemoryBasicInformation32>() == 28);
    assert!(core::mem::align_of::<MemoryBasicInformation32>() == 4);
    assert!(core::mem::offset_of!(MemoryBasicInformation32, region_size) == 12);
    assert!(core::mem::offset_of!(MemoryBasicInformation32, kind) == 24);
};

/// AMD64 MemoryBasicInformation output. Padding is explicitly initialized.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MemoryBasicInformation {
    pub base: u64,
    pub allocation_base: u64,
    pub allocation_protection: u32,
    pub partition_id: u16,
    pub reserved: u16,
    pub region_size: u64,
    pub state: u32,
    pub protection: u32,
    pub kind: u32,
    pub padding: u32,
}
const _: () = {
    assert!(core::mem::size_of::<MemoryBasicInformation>() == 48);
    assert!(core::mem::offset_of!(MemoryBasicInformation, region_size) == 24);
    assert!(core::mem::offset_of!(MemoryBasicInformation, kind) == 40);
};
pub const MAX_WAIT_OBJECTS: usize = 64;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SyncCreate {
    pub kind: u32,  // event=0, mutex=1, semaphore=2
    pub flags: u32, // manual event (create) or desired access (open)
    pub initial: i32,
    pub maximum: i32,
    pub name: u64,
    pub output: u64, // writable HANDLE-sized slot
}
const _: () = {
    assert!(core::mem::size_of::<SyncCreate>() == 32);
    assert!(core::mem::offset_of!(SyncCreate, name) == 16);
    assert!(core::mem::offset_of!(SyncCreate, output) == 24);
};
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ThreadStart {
    pub wrapper: u64,
    pub entry: u64,
    pub parameter: u64,
    pub stack_bytes: u64,
    pub flags: u64,
    pub tid: u64,
}
const _: () = {
    assert!(core::mem::size_of::<ThreadStart>() == 48);
    assert!(core::mem::offset_of!(ThreadStart, entry) == 8);
    assert!(core::mem::offset_of!(ThreadStart, stack_bytes) == 24);
    assert!(core::mem::offset_of!(ThreadStart, tid) == 40);
};
pub const MEMORY_STATUS_SERVICE: u64 = 0x1008;
pub const PERFORMANCE_INFO_SERVICE: u64 = 0x1009;
/// Read-only PnP node enumeration. Operation argument is a zero-based index;
/// result 1 publishes a node, 0 ends enumeration, MAX reports capture failure.
pub const DEVICE_QUERY_SERVICE: u64 = 0x100a;
/// Given a one-based devinst, return its parent devinst or MAX for an invalid node.
pub const DEVICE_PARENT_SERVICE: u64 = 0x1037;
/// Capacity of the private PnP snapshot, including SATA and partition child nodes.
pub const DEVICE_NODE_LIMIT: usize = 511;
pub const DEVICE_ROOT: u32 = DEVICE_NODE_LIMIT as u32 + 1;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DeviceQuery {
    pub devinst: u32,
    pub present: u32,
    pub status: u32,
    pub problem: u32,
    pub instance: [u16; 128],
    pub hardware: [u16; 128],
    pub service: [u16; 32],
    pub description: [u16; 64],
    pub class: [u16; 32],
}
const _: () = assert!(core::mem::size_of::<DeviceQuery>() == 784);
/// Read-only snapshot of the started Ethernet adapter. Result 0 means no
/// adapter, 1 publishes the snapshot; MAX indicates invalid output memory.
/// IPv4 DNS exchange. Operation 0 submits an ASCII host, 1 consumes the
/// result. The request nonce and process ID identify the caller.
pub const DNS_SERVICE: u64 = 0x1034;
pub const DNS_ADDRESS: u64 = 1 << 32;
/// Active TCP endpoint. Socket token and caller PID must both match.
pub const TCP_SERVICE: u64 = 0x1035;
/// Private development images only. No raw device or address selection.
pub const LAB_SERVICE: u64 = 0x1036;
pub const LAB_RANDOM: u64 = 0;
pub const LAB_LOG: u64 = 1;
pub const LAB_SCREEN: u64 = 2;
/// Private development operation. Cursor selects a fixed scene or carries
/// three XY pairs in unsigned eighth-pixel units under LAB_TRIANGLE_TAG.
/// The driver returns verified top-down RGB, or tagged BGRA for shading and texture requests.
pub const LAB_RENDER_SCENE: u64 = 4;
pub const LAB_TRIANGLE_TAG: u64 = 1 << 48;
pub const LAB_TRIANGLE_SCENE: u32 = 3;
/// Cursor bits 8..9 select a tile, bits 0..7 give the face count.
/// The first 320 bytes of rgb hold the little-endian input before readback.
pub const LAB_BATCH_TAG: u64 = 2 << 48;
pub const LAB_BATCH_SCENE: u32 = 4;
/// One full 64x64 image. Only the low eight count bits accompany the tag.
/// Input uses the same fixed LabFaces snapshot as LAB_BATCH_TAG.
pub const LAB_CANVAS_TAG: u64 = 3 << 48;
pub const LAB_CANVAS_SCENE: u32 = 5;
/// Exactly this cursor selects one clipped coverage triangle. The first
/// 24 bytes of LabRenderCanvas.rgb hold signed little-endian 24.8 XY.
pub const LAB_RASTER_TAG: u64 = 4 << 48;
pub const LAB_RASTER_SCENE: u32 = 6;
pub type LabRaster = [[i32; 2]; 3];
/// One fixed affine RGB shader, with signed Q16 slopes and intercepts.
/// Input at rgb[0]. Output is BGRA, with 0 for covered and 255 for
/// uncovered in the fourth byte, independent of application alpha.
pub const LAB_SHADE_TAG: u64 = 5 << 48;
pub const LAB_SHADE_SCENE: u32 = 7;
pub type LabShadedCanvas = LabRenderScene<{ 64 * 64 * 4 }>;
#[derive(Clone, Copy)]
#[repr(C)]
pub struct LabShade {
    pub points: LabRaster,
    pub planes: [[i32; 3]; 3],
}
/// One 16x16 BGRA8 window. The first two planes are U and V in
/// texel units. The last plane must be zero. No addresses cross the ABI.
pub const LAB_TEXTURE_TAG: u64 = 6 << 48;
pub const LAB_TEXTURE_SCENE: u32 = 8;
/// Same snapshot as LAB_TEXTURE_TAG, with bilinear filtering. The
/// device requires exactly representable 1/256-texel coordinates.
pub const LAB_LINEAR_TAG: u64 = 7 << 48;
pub const LAB_LINEAR_SCENE: u32 = 9;
/// Same input as LabTexture, with unrestricted application alpha.
/// 4096 BGRA8 samples followed by 64 little-endian coverage rows.
pub const LAB_RGBA_TAG: u64 = 8 << 48;
pub const LAB_RGBA_SCENE: u32 = 10;
pub const LAB_RGBA_LINEAR_TAG: u64 = 9 << 48;
pub const LAB_RGBA_LINEAR_SCENE: u32 = 11;
/// LabRgbaCanvas with Q16 U/W, V/W and 1/W in LabTexture.
pub const LAB_PROJECT_TAG: u64 = 10 << 48;
pub const LAB_PROJECT_SCENE: u32 = 12;
/// Homogeneous planes as in LAB_PROJECT_TAG. Bilinear weights use
/// eight fractional bits after division, rounded or truncated.
pub const LAB_PROJECT_LINEAR_TAG: u64 = 13 << 48;
pub const LAB_PROJECT_LINEAR_SCENE: u32 = 15;
pub const LAB_PROJECT_TRUNC_TAG: u64 = 14 << 48;
pub const LAB_PROJECT_TRUNC_SCENE: u32 = 16;
/// Input at byte 24 of LabShadedCanvas. Results occupy the upper-left
/// 16 by 16 words with a row pitch of 64 words.
pub const LAB_WORDS_TAG: u64 = 11 << 48;
pub const LAB_WORDS_SCENE: u32 = 13;
/// A contiguous prefix may update B in place before A consumes it.
/// The prefix reads only immediates or the dispatch index as its RHS.
pub const WORD_WRITE_SECOND: u32 = 1 << 10;
#[derive(Clone, Copy)]
#[repr(C)]
pub struct LabWords {
    pub base: u32,
    /// (operation, immediate), zero padded. Bits 0..6 hold a DXBC
    /// opcode. Bit 7 selects binary32 ADD or MUL for the whole chain.
    /// Bit 8 selects dispatch X for integer operations only.
    pub operations: [[u32; 2]; 8],
    pub values: [u32; 256],
}

impl LabWords {
    /// Validate the complete instruction stream before either GPU encoder
    /// uses it. Bits 8 and 9 are mutually exclusive RHS selectors.
    pub fn program(base: u32, operations: &[[u32; 2]; 8], paired: bool) -> Option<&[[u32; 2]]> {
        Self::validate_program(base, operations, paired, false)
    }

    /// VirGL also handles integer extrema, dispatch-index products,
    /// signed right shifts, variable shifts and integer comparisons.
    /// Gen6 rejects these.
    pub fn virgl_program(
        base: u32,
        operations: &[[u32; 2]; 8],
        paired: bool,
    ) -> Option<&[[u32; 2]]> {
        Self::validate_program(base, operations, paired, true)
    }

    fn validate_program(
        base: u32,
        operations: &[[u32; 2]; 8],
        paired: bool,
        virgl: bool,
    ) -> Option<&[[u32; 2]]> {
        let n = operations.iter().position(|v| *v == [0, 0]).unwrap_or(8);
        if n == 0
            || operations[n..].iter().any(|v| *v != [0, 0])
            || base % 256 != 0
            || base >= 1 << 20
        {
            return None;
        }
        let ops = &operations[..n];
        let floating = ops[0][0] & 128;
        let mut prefix = true;
        let mut reads_second = false;
        for &[kind, value] in ops {
            if kind & WORD_WRITE_SECOND != 0 {
                if !prefix || !paired || kind & 512 != 0 {
                    return None;
                }
            } else {
                prefix = false;
            }
            reads_second |= kind & 512 != 0;
            if kind & 128 != floating {
                return None;
            }
            match kind & !WORD_WRITE_SECOND {
                128 | 184 if Self::float_operand(value) => (),
                640 | 696 if value == 0 => (),
                1 | 30 | 60 | 82 | 87 => (),
                32..=34 | 36 | 37 | 39 | 79 | 80 | 83 | 84 if virgl => (),
                288..=290 | 295 | 335 | 336 | 544..=546 | 551 | 591 | 592
                    if virgl && value == 0 =>
                {
                    ()
                }
                42 if virgl && value < 32 => (),
                292 | 293 | 297 | 298 | 338..=341 | 548 | 549 | 553 | 554 | 595..=597
                    if virgl && value == 0 =>
                {
                    ()
                }
                41 | 85 if value < 32 => (),
                257 | 286 | 316 | 343 | 513 | 542 | 572 | 594 | 599 if value == 0 => (),
                _ => return None,
            }
        }
        (reads_second == paired).then_some(ops)
    }

    pub fn float_operand(bits: u32) -> bool {
        bits & 0x7fff_ffff == 0 || matches!((bits >> 23) & 255, 1..=254)
    }
}
const _: () = {
    assert!(size_of::<LabWords>() == 1092 && align_of::<LabWords>() == 4);
    assert!(
        core::mem::offset_of!(LabWords, operations) == 4
            && core::mem::offset_of!(LabWords, values) == 68
    );
};
/// Bit 9 of a paired operation selects the second column.
pub const LAB_PAIR_TAG: u64 = 12 << 48;
pub const LAB_PAIR_SCENE: u32 = 14;
#[derive(Clone, Copy)]
#[repr(C)]
pub struct LabWordPair {
    pub first: LabWords,
    pub second: [u32; 256],
}
const _: () = {
    assert!(size_of::<LabWordPair>() == 2116 && align_of::<LabWordPair>() == 4);
    assert!(
        core::mem::offset_of!(LabWordPair, first) == 0
            && core::mem::offset_of!(LabWordPair, second) == 1092
    );
};
pub type LabRgbaCanvas = LabRenderScene<{ 64 * 64 * 4 + 64 * 8 }>;
#[derive(Clone, Copy)]
#[repr(C)]
pub struct LabTexture {
    pub shade: LabShade,
    pub texels: [u32; 256],
}
pub type LabRenderCanvas = LabRenderScene<{ 64 * 64 * 3 }>;
pub type LabFaces = [[u16; 8]; 20];
#[derive(Clone, Copy)]
#[repr(C)]
pub struct LabRenderScene<const N: usize = { 32 * 32 * 3 }> {
    pub frequency: u64,
    pub ticks: u64,
    pub sequence: u32,
    pub scene: u32,
    pub rgb: [u8; N],
}
const _: () = {
    use core::mem::{align_of, offset_of, size_of};
    assert!(size_of::<LabRenderScene>() == 3096 && align_of::<LabRenderScene>() == 8);
    assert!(offset_of!(LabRenderScene, ticks) == 8);
    assert!(offset_of!(LabRenderScene, sequence) == 16);
    assert!(offset_of!(LabRenderScene, scene) == 20);
    assert!(offset_of!(LabRenderScene, rgb) == 24);
    assert!(size_of::<LabRenderCanvas>() == 12312 && align_of::<LabRenderCanvas>() == 8);
    assert!(offset_of!(LabRenderCanvas, ticks) == 8);
    assert!(offset_of!(LabRenderCanvas, sequence) == 16);
    assert!(offset_of!(LabRenderCanvas, scene) == 20);
    assert!(offset_of!(LabRenderCanvas, rgb) == 24);
    assert!(size_of::<LabTexture>() == 1084 && align_of::<LabTexture>() == 4);
    assert!(offset_of!(LabTexture, texels) == 60);
    assert!(size_of::<LabShade>() == 60 && align_of::<LabShade>() == 4);
    assert!(offset_of!(LabShade, planes) == 24);
    assert!(size_of::<LabShadedCanvas>() == 16408 && align_of::<LabShadedCanvas>() == 8);
    assert!(offset_of!(LabShadedCanvas, rgb) == 24);
    assert!(size_of::<LabRgbaCanvas>() == 16920 && align_of::<LabRgbaCanvas>() == 8);
    assert!(offset_of!(LabRgbaCanvas, rgb) == 24);
    assert!(size_of::<LabRaster>() == 24 && align_of::<LabRaster>() == 4);
    assert!(size_of::<LabFaces>() == 320 && align_of::<LabFaces>() == 2);
};
/// One timed replay of retained pixels per path. Cursor bit 0 selects GPU
/// first, bit 1 selects the centered window instead of the whole desktop.
pub const LAB_DISPLAY_COPY: u64 = 3;
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct LabDisplayCopy {
    pub frequency: u64,
    pub cpu_ticks: u64,
    pub accelerated_ticks: u64,
    pub width: u32,
    pub height: u32,
    pub copy_width: u32,
    pub copy_height: u32,
    pub gpu_rows: u32,
    pub submissions: u32,
}
const _: () = {
    use core::mem::{align_of, offset_of, size_of};
    assert!(size_of::<LabDisplayCopy>() == 48 && align_of::<LabDisplayCopy>() == 8);
    assert!(offset_of!(LabDisplayCopy, width) == 24);
    assert!(offset_of!(LabDisplayCopy, gpu_rows) == 40);
    assert!(offset_of!(LabDisplayCopy, submissions) == 44);
};
pub const TCP_OPEN: u64 = 0;
pub const TCP_STATUS: u64 = 1;
pub const TCP_SEND: u64 = 2;
pub const TCP_RECV: u64 = 3;
pub const TCP_PEEK: u64 = 4;
pub const TCP_SHUTDOWN: u64 = 5;
pub const TCP_CLOSE: u64 = 6;
// Private TCP_SERVICE operation modifier. The loopback table belongs to
// the session, independent of adapters. Addresses pack IPv4 in bits 0..31
// (network bytes in memory) and a host-order port in bits 32..47.
pub const TCP_LOOPBACK: u64 = 0x100;
pub const TCP_LISTEN: u64 = 7;
pub const TCP_CONNECT: u64 = 8;
pub const TCP_ACCEPT: u64 = 9;
pub const TCP_NAME: u64 = 10;
pub const TCP_PEER: u64 = 11;
pub const TCP_RECV_LIMIT: u64 = 12;
/// After the stream token, pass 0 to disable, 1 for the defaults, or 2
/// with idle milliseconds in the low DWORD and probe interval in the high.
pub const TCP_KEEPALIVE: u64 = 13;
/// Copy the session's TCP endpoints in one operation. The caller supplies
/// an array of TCP_ENDPOINTS entries and its byte length. Return the count.
pub const TCP_SNAPSHOT: u64 = 14;
/// Nonzero after the stream token sends short segments at once (TCP_NODELAY).
pub const TCP_NODELAY: u64 = 15;
/// Signal an event, whose handle follows an unused token, when a stream of the
/// calling process changes. The kernel keeps one event for each process, and
/// signals it at once in case something changed before. It can also signal
/// without a reason.
pub const TCP_WATCH: u64 = 16;
/// Block until one of the entries of a TcpWait holds. Its address is followed
/// by the number of entries and the size of the word that it names. Return 0
/// after a change or wake of that word, 1 if an entry holds and 0x102 after
/// the timeout.
pub const TCP_WAIT: u64 = 17;
pub const TCP_WAIT_LIMIT: usize = 64;
/// An entry has the token in its low half and one or more of these conditions.
pub const TCP_WAIT_READ: u64 = 1 << 32;
pub const TCP_WAIT_WRITE: u64 = 1 << 33;
pub const TCP_WAIT_CONNECTED: u64 = 1 << 34;
/// The stream failed, its loopback peer is gone, or the token is not valid.
pub const TCP_WAIT_ERROR: u64 = 1 << 35;
/// The token belongs to a DNS query, which has ended.
pub const TCP_WAIT_DNS: u64 = 1 << 36;
/// The token belongs to a loopback stream.
pub const TCP_WAIT_LOCAL: u64 = 1 << 37;

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct TcpWait {
    /// A word of user memory, or 0. ADDRESS_WAKE_SERVICE ends the wait, and it
    /// does not begin unless the word still has the value `seen`.
    pub address: u64,
    pub seen: u64,
    /// Milliseconds, or u64::MAX.
    pub timeout: u64,
    pub entries: [u64; TCP_WAIT_LIMIT],
}
const _: () = assert!(core::mem::size_of::<TcpWait>() == 24 + 8 * TCP_WAIT_LIMIT);
pub const TCP_LOCAL_LIMIT: usize = 256;
pub const TCP_ADAPTER_LIMIT: usize = 8;
pub const TCP_ENDPOINTS: usize = TCP_LOCAL_LIMIT + NETWORK_LIMIT * TCP_ADAPTER_LIMIT;

/// Private snapshot. Addresses are network bytes, ports are host order and
/// state uses the MIB_TCP_STATE values in tcpmib.h. No socket tokens cross
/// the process boundary.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct TcpEndpoint {
    pub local: [u8; 4],
    pub remote: [u8; 4],
    pub local_port: u16,
    pub remote_port: u16,
    pub owner: u32,
    pub state: u32,
}
const _: () = {
    assert!(core::mem::size_of::<TcpEndpoint>() == 20);
    assert!(core::mem::offset_of!(TcpEndpoint, owner) == 12);
};
pub const TCP_ERROR: u64 = 1 << 63;
pub const TCP_EOF: u64 = 1 << 32;
pub const TCP_WRITABLE: u64 = 1 << 33;
pub const NETWORK_INFO_SERVICE: u64 = 0x100b;
// Private, fixed-size snapshots. Legacy callers still see the first started NIC.
pub const NETWORK_LIST_SERVICE: u64 = 0x102f;
pub const ADAPTER_DIAGNOSTICS_SERVICE: u64 = 0x1030;
pub const WLAN_INVENTORY_SERVICE: u64 = 0x1031;
pub const WLAN_RESUME_SERVICE: u64 = 0x1032;
pub const WLAN_LAB_SERVICE: u64 = 0x1033;
pub const WLAN_LAB_REPORT: u32 = 0;
pub const WLAN_LAB_TESTS: usize = 6;
pub const WLAN_LAB_RESET: u32 = 7;
pub const WLAN_LAB_BEGIN: u32 = 8;
// Alternative passive discovery actions share the last scan result slot.
pub const WLAN_LAB_LISTEN_2G: u32 = 9;
pub const WLAN_LAB_LISTEN_5G: u32 = 10;
pub const WLAN_LAB_FIND_2G: u32 = 11;
pub const WLAN_LAB_FIND_5G: u32 = 12;
pub const WLAN_LAB_STATION_2G: u32 = 13;
pub const WLAN_LAB_STATION_5G: u32 = 14;
pub const WLAN_LAB_LINK_2G: u32 = 15;
pub const WLAN_LAB_LINK_5G: u32 = 16;
pub const WLAN_LAB_AUTH_2G: u32 = 17;
pub const WLAN_LAB_ASSOC_2G: u32 = 18;
pub const WLAN_LAB_EAPOL_2G: u32 = 19;
pub const WLAN_LAB_WPA2_2G: u32 = 20;
pub const WLAN_LAB_CONNECT_2G: u32 = 21;
pub const WLAN_LAB_LINK_STATUS: u32 = 22;
pub const WLAN_LAB_DISCONNECT: u32 = 23;
pub const WLAN_LAB_DHCP: u32 = 24;
/// Operations on the desktop Wi-Fi boot profile, separate from lab sessions.
pub const WIFI_STATUS: u32 = 25;
pub const WIFI_SCAN: u32 = 26;
pub const WIFI_JOIN: u32 = 27;
pub const WIFI_LEAVE: u32 = 28;
/// Registered shell only. The profile file is opaque to user mode.
pub const WIFI_LIST: u32 = 29;
pub const WIFI_IMPORT: u32 = 30;
pub const WIFI_EXPORT: u32 = 31;
pub const WIFI_REMEMBER: u32 = 32;
pub const WIFI_REJOIN: u32 = 33;
pub const WIFI_FORGET: u32 = 34;
pub const WIFI_AUTO: u32 = 35;
pub const WIFI_FILE_BYTES: usize = 296;
pub const WIFI_LIMIT: usize = 4;
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct WifiList {
    pub count: u8,
    pub pending: u8,
    pub drive: u8,
    /// An automatic attempt is scheduled, including during backoff.
    pub scheduled: u8,
    pub names: [WlanName; WIFI_LIMIT],
}
const _: () = {
    assert!(core::mem::size_of::<WifiList>() == 140);
    assert!(core::mem::offset_of!(WifiList, scheduled) == 3);
    assert!(core::mem::offset_of!(WifiList, names) == 4);
    assert!(core::mem::size_of::<WlanName>() == 34);
};

/// Input only. The caller and kernel each erase their own copy.
#[repr(C)]
pub struct WifiJoin {
    pub ssid: [u8; 32],
    pub ssid_len: u32,
    pub pass: [u8; 64],
    pub pass_len: u32,
}
impl WifiJoin {
    pub const EMPTY: Self = Self {
        ssid: [0; 32],
        ssid_len: 0,
        pass: [0; 64],
        pass_len: 0,
    };
}
const _: () = {
    assert!(core::mem::size_of::<WifiJoin>() == 104);
    assert!(core::mem::align_of::<WifiJoin>() == 4);
    assert!(core::mem::offset_of!(WifiJoin, pass) == 36);
    assert!(core::mem::offset_of!(WifiJoin, pass_len) == 100);
};

/// One isolated wireless DHCP client. Addresses use network byte order.
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct WlanDhcp {
    pub phase: u32,
    pub gateway: u32,
    pub offers: u32,
    pub acks: u32,
    pub tx_ok: u32,
    pub tx_failed: u32,
    pub address: [u8; 4],
    pub mask: [u8; 4],
    pub router: [u8; 4],
    pub dns: [u8; 4],
    pub lease_seconds: u32,
}
const _: () = {
    assert!(core::mem::size_of::<WlanDhcp>() == 44);
    assert!(core::mem::align_of::<WlanDhcp>() == 4);
    assert!(core::mem::offset_of!(WlanDhcp, tx_ok) == 16);
    assert!(core::mem::offset_of!(WlanDhcp, address) == 24);
    assert!(core::mem::offset_of!(WlanDhcp, lease_seconds) == 40);
};

pub const WLAN_LINK_IDLE: u32 = 0;
pub const WLAN_LINK_ACTIVE: u32 = 1;
pub const WLAN_LINK_LOST: u32 = 2;
pub const WLAN_LINK_BLOCKED: u32 = 3;
pub const WLAN_LINK_FAULT: u32 = 4;
pub const WLAN_LINK_STOP_FAILED: u32 = 5;

/// Current or last retained association. No frame or key bytes.
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct WlanLink {
    pub state: u32,
    pub aid: u16,
    pub channel: u8,
    pub reserved: u8,
    pub beacons: u32,
    pub accepted: u32,
    pub dropped: u32,
}
const _: () = {
    assert!(core::mem::size_of::<WlanLink>() == 20);
    assert!(core::mem::align_of::<WlanLink>() == 4);
    assert!(core::mem::offset_of!(WlanLink, aid) == 4);
    assert!(core::mem::offset_of!(WlanLink, channel) == 6);
    assert!(core::mem::offset_of!(WlanLink, beacons) == 8);
    assert!(core::mem::offset_of!(WlanLink, dropped) == 16);
};

/// One synchronous private lab exchange. PMK and fresh client nonce
/// are input only. Never return them in reports or completion records.
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct WlanHandshake {
    pub lookup: WlanLookup,
    pub pmk: [u8; 32],
    pub nonce: [u8; 32],
}

/// One synchronous lookup or client diagnostic. Input is only name[..len]. A nonzero
/// channel describes the first validated match, never a connection.
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct WlanLookup {
    pub name: [u8; 32],
    pub len: u32,
    pub bssid: [u8; 6],
    pub channel: u8,
    pub reserved: u8,
    pub interval: u16,
    pub capability: u16,
    pub flags: u32,
}
pub const WLAN_MATCH_MULTIPLE: u32 = 1;
pub const WLAN_MATCH_REJECTED: u32 = 2;
pub const WLAN_MATCH_RSN: u32 = 4;
pub const WLAN_MATCH_GROUP_CCMP: u32 = 8;
pub const WLAN_MATCH_PAIRWISE_CCMP: u32 = 16;
pub const WLAN_MATCH_PSK: u32 = 32;
pub const WLAN_MATCH_SAE: u32 = 64;
pub const WLAN_MATCH_MFPC: u32 = 128;
pub const WLAN_MATCH_MFPR: u32 = 256;
/// Both table entries were acknowledged before verified teardown.
pub const WLAN_MATCH_STATION_ACK: u32 = 512;
/// Retry tables and management queue ready. Only LINK reports basic rate.
pub const WLAN_MATCH_LINK_READY: u32 = 1024;
pub const WLAN_MATCH_RATE_SHIFT: u32 = 16;
/// AUTH/ASSOC upper half holds firmware or AP status, or AID on association.
pub const WLAN_AUTH_SHIFT: u32 = 11;
pub const WLAN_AUTH_STATUS_SHIFT: u32 = 16;
pub const WLAN_AUTH_RESTRICTED: u32 = 1;
pub const WLAN_AUTH_NO_BEACON: u32 = 2;
pub const WLAN_AUTH_NO_COMPLETION: u32 = 3;
pub const WLAN_AUTH_TX_FAILED: u32 = 4;
pub const WLAN_AUTH_NO_REPLY: u32 = 5;
pub const WLAN_AUTH_RESPONSE: u32 = 6;
pub const WLAN_ASSOC_NO_COMPLETION: u32 = 7;
pub const WLAN_ASSOC_TX_FAILED: u32 = 8;
pub const WLAN_ASSOC_NO_REPLY: u32 = 9;
pub const WLAN_ASSOC_REFUSED: u32 = 10;
pub const WLAN_ASSOC_ACCEPTED: u32 = 11;
/// EAPOL action only. Both states retain the AID in the upper half.
pub const WLAN_FIRST_KEY: u32 = 12;
pub const WLAN_NO_FIRST_KEY: u32 = 13;
pub const WLAN_KEY_TIMEOUT: u32 = 14;
pub const WLAN_KEY_TX_TIMEOUT: u32 = 15;
pub const WLAN_KEY_TX_FAILED: u32 = 16;
pub const WLAN_HANDSHAKE: u32 = 17;
pub const WLAN_ASSOC_RETAINED: u32 = 18;

const _: () = {
    assert!(core::mem::size_of::<WlanHandshake>() == 116);
    assert!(core::mem::align_of::<WlanHandshake>() == 4);
    assert!(core::mem::offset_of!(WlanHandshake, lookup) == 0);
    assert!(core::mem::offset_of!(WlanHandshake, pmk) == 52);
    assert!(core::mem::offset_of!(WlanHandshake, nonce) == 84);
    assert!(core::mem::size_of::<WlanLookup>() == 52);
    assert!(core::mem::align_of::<WlanLookup>() == 4);
    assert!(core::mem::offset_of!(WlanLookup, bssid) == 36);
    assert!(core::mem::offset_of!(WlanLookup, flags) == 48);
};
pub const NETWORK_LIMIT: usize = 4;
/// NetworkInfo.reserved identifies USB ECM when both PCI IDs are zero.
pub const NETWORK_USB_ECM: u8 = 1;
pub const WLAN_LIMIT: usize = 8;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NetworkList {
    pub active: u32,
    pub reserved: u32,
    pub slots: [NetworkInfo; NETWORK_LIMIT],
}
const _: () = {
    assert!(core::mem::size_of::<NetworkList>() == 200);
    assert!(core::mem::offset_of!(NetworkList, slots) == 8);
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanDevice {
    pub vendor: u16,
    pub device: u16,
    pub segment: u16,
    pub bus: u8,
    pub slot: u8,
    pub function: u8,
    pub revision: u8,
    pub recognized: u8,
    pub reserved: u8,
    pub firmware_bytes: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanInventory {
    pub count: u32,
    pub omitted: u32,
    pub devices: [WlanDevice; WLAN_LIMIT],
}
/// Optional diagnostic extension. The original request length still returns
/// just the inventory prefix. Status is per slot, never a connection claim.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanRadio {
    pub mac: [u8; 6],
    pub nvm_version: u16,
    pub radio: u16,
    pub calibration: u8,
    pub channels_2g: u8,
    pub channels_5g: u8,
    pub rf_switch: u8,
    pub firmware: u8,
    pub calibration_records: u8,
}
pub const WLAN_RF_ALLOWED: u8 = 1;
pub const WLAN_RF_BLOCKED: u8 = 2;
pub const WLAN_FW_REJECTED: u8 = 1;
pub const WLAN_FW_VERIFIED: u8 = 2;
pub const WLAN_FW_FAILED: u8 = 3;
pub const WLAN_FW_DEFERRED: u8 = 4;
pub const WLAN_FW_INIT_IRQ: u8 = 5;
pub const WLAN_FW_INIT_REPLY: u8 = 6;
pub const WLAN_FW_INIT_TIMEOUT: u8 = 7;
pub const WLAN_FW_BAD_REPLY: u8 = 8;
pub const WLAN_FW_RX_FAILED: u8 = 9;
pub const WLAN_FW_INIT_ERROR: u8 = 10;
pub const WLAN_FW_NO_REPLY: u8 = 11;
pub const WLAN_FW_CALIB_COMPLETE: u8 = 12;
pub const WLAN_FW_COMMAND_FAILED: u8 = 13;
pub const WLAN_FW_COMMAND_TIMEOUT: u8 = 14;
pub const WLAN_FW_CALIB_TIMEOUT: u8 = 15;
pub const WLAN_FW_CALIB_INVALID: u8 = 16;
pub const WLAN_FW_RUNTIME_ACK: u8 = 17;
pub const WLAN_FW_RUNTIME_QUEUE: u8 = 18;
pub const WLAN_FW_RUNTIME_NO_REPLY: u8 = 19;
pub const WLAN_FW_RUNTIME_FAILED: u8 = 20;
pub const WLAN_FW_REPLAY_TIMEOUT: u8 = 21;
pub const WLAN_FW_REPLAY_REJECTED: u8 = 22;
pub const WLAN_FW_SCAN_COMPLETE: u8 = 23;
pub const WLAN_FW_SCAN_TIMEOUT: u8 = 24;
pub const WLAN_FW_SCAN_INVALID: u8 = 25;
pub const WLAN_FW_COEX_FAILED: u8 = 26;
pub const WLAN_FW_CRYSTAL_FAILED: u8 = 27;
pub const WLAN_FW_CALIB_EMPTY: u8 = 28;
pub const WLAN_FW_CALIB_FULL: u8 = 29;
// Probe failures use WlanRadio.firmware even before NVM is available.
pub const WLAN_PROBE_PROFILE: u8 = 30;
pub const WLAN_PROBE_PNP: u8 = 31;
pub const WLAN_PROBE_MAP: u8 = 32;
pub const WLAN_PROBE_PCI: u8 = 33;
pub const WLAN_PROBE_TIMER: u8 = 34;
pub const WLAN_PROBE_REMOVED: u8 = 35;
pub const WLAN_PROBE_REVISION: u8 = 36;
pub const WLAN_PROBE_BUSY: u8 = 37;
pub const WLAN_PROBE_READY: u8 = 38;
pub const WLAN_PROBE_CLOCK: u8 = 39;
pub const WLAN_PROBE_SIGNATURE: u8 = 40;
pub const WLAN_PROBE_LOCK: u8 = 41;
pub const WLAN_PROBE_READ: u8 = 42;
pub const WLAN_PROBE_ECC: u8 = 43;
pub const WLAN_PROBE_IDENTITY: u8 = 44;
pub const WLAN_PROBE_LAYOUT: u8 = 45;
pub const WLAN_PROBE_MAC: u8 = 46;
pub const WLAN_PROBE_RADIO: u8 = 47;
pub const WLAN_PROBE_TRIM: u8 = 48;
pub const WLAN_PROBE_RESTORE: u8 = 49;
pub const WLAN_PROBE_QUIESCE: u8 = 50;
pub const WLAN_PROBE_FAILED: u8 = 51;
pub const WLAN_FW_RF_INTERRUPTED: u8 = 52;
pub const WLAN_FW_RECEIVER_SETUP: u8 = 53;
pub const WLAN_FW_RECEIVER_CONFIG: u8 = 54;
pub const WLAN_FW_RECEIVER_PENDING: u8 = 55;
pub const WLAN_FW_LAB_READY: u8 = 56;
pub const WLAN_FW_RECEIVER_READY: u8 = 57;
pub const WLAN_PROBE_HBUS: u8 = 58;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanInventoryV2 {
    pub inventory: WlanInventory,
    pub radios: [WlanRadio; WLAN_LIMIT],
}
/// Distinct broadcast names from the first radio to finish passive discovery.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct WlanName {
    pub ssid: [u8; 32],
    pub len: u8,
    pub bands: u8, // bits 0/1 denote observations on 2.4/5 GHz
}
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct WlanScan {
    pub slot: u8, // one based, zero if no scan completed
    pub count: u8,
    pub truncated: u8,
    pub channels: u8,
    pub entries: [WlanName; 12],
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanInventoryV3 {
    pub v2: WlanInventoryV2,
    pub scan: WlanScan,
}
/// Last firmware startup stage only. No raw frame data or bus addresses.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanStartup {
    pub ids: [u8; 16],
    pub received: u8,
    pub stage: u8, // 1 INIT, 2 runtime
    pub command: u8,
    pub index: u8,
    pub reply: u8,
    pub flags: u8,
    pub length: u16,
    pub word: u32,
    pub operations: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanInventoryV4 {
    pub v3: WlanInventoryV3,
    pub startup: [WlanStartup; WLAN_LIMIT],
}
/// Control replies and failed stop checks from the last firmware stage.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanProgress {
    pub interrupt: u32,
    pub status: u32,
    pub stop: u16,
    pub length: u16,
    pub cause: u8, // WLAN_FW_* or WLAN_PROBE_* before teardown
    pub index: u8,
    pub band: u8, // 0 no scan, 2 for 2.4 GHz or 5 for 5 GHz
    pub expected: u8,
    pub results: u8,
    pub flags: u8,
    pub last: u8, // Scan control ID, or queued RX ID for WLAN_FW_RECEIVER_PENDING.
    pub channel: u8,
}
pub const WLAN_STOP_HALT: u16 = 1 << 0;
pub const WLAN_STOP_TX: u16 = 1 << 1;
pub const WLAN_STOP_QUEUE: u16 = 1 << 2;
pub const WLAN_STOP_SCHEDULER: u16 = 1 << 3;
pub const WLAN_STOP_RX: u16 = 1 << 4;
pub const WLAN_STOP_DRAIN: u16 = 1 << 5;
pub const WLAN_STOP_PCI: u16 = 1 << 6;
pub const WLAN_STOP_RESET: u16 = 1 << 7;
pub const WLAN_SCAN_POSTED: u8 = 1;
pub const WLAN_SCAN_ACK: u8 = 2;
pub const WLAN_SCAN_STARTED: u8 = 4;
pub const WLAN_SCAN_DONE: u8 = 8;
/// RXON dwell counts in results/expected, matched PHY/MPDU pairs in status.
pub const WLAN_SCAN_LISTEN: u8 = 16;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanInventoryV5 {
    pub v4: WlanInventoryV4,
    pub progress: [WlanProgress; WLAN_LIMIT],
}

/// Selected firmware error metadata. No device addresses or packet data.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanFirmwareFault {
    pub valid: u32,
    pub id: u32,
    pub line: u32,
    pub command: u32,
}

/// Private, boot-local hardware diagnostics. No addresses, frames or SSIDs.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanLabRow {
    pub startup: WlanStartup,
    pub progress: WlanProgress,
    pub fault: WlanFirmwareFault,
    pub firmware: u8, // zero for unattempted tests
    pub profile: u8,
    pub records: u8,
    pub names: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanLabReport {
    pub slot: u32,
    pub stopped: u32,
    pub rows: [WlanLabRow; WLAN_LAB_TESTS],
}
/// Control state for the most recent posted lab scan. The v1 prefix
/// remains readable using its original byte count.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanLabReportV2 {
    pub v1: WlanLabReport,
    pub before: u32,
    pub after: u32,
    pub closed_before: u32,
    pub closed_after: u32,
    pub gp: u32,
    pub mailbox: u32,
    pub tx_error: u32,
    pub tx_status: u32,
    pub queue: u32,
    pub scheduler: u32,
}
/// Post-publication samples for the last band. Times are observations,
/// measured from the scan doorbell, not firmware timestamps.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanLabReportV3 {
    pub v2: WlanLabReportV2,
    pub samples: u32,
    pub last_good_us: u32,
    pub last_pointer: u32,
    pub first_bad_us: u32,
    pub first_gp: u32,
    pub first_interrupt: u32,
    pub fault: u32,    // 0 none, 1 TX status, 2 queue pointer, 3 clock, 4 TX error
    pub recovery: u32, // 0 unconfirmed, 1 during scan, 2 only after processor hold
}
/// Test 6 command and pre-shutdown DMA state. DMA fields are meaningful
/// only on a posted command with a hardware-error interrupt (bit 29).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanLabReportV4 {
    pub v3: WlanLabReportV3,
    pub command_bytes: u32,
    pub completed_channels: u32,
    pub dma_us: u32,
    pub fh_interrupt: u32,
    pub dma_error: u32,
    pub dma_status: u32,
    pub dma_credit: u32,
    pub dma_buffer: u32,
}
const _: () = {
    assert!(core::mem::offset_of!(WlanLabReportV4, v3) == 0);
    assert!(core::mem::offset_of!(WlanLabReportV4, command_bytes) == 512);
    assert!(core::mem::offset_of!(WlanLabReportV4, fh_interrupt) == 524);
    assert!(core::mem::size_of::<WlanLabReportV4>() == 544);
    assert!(core::mem::align_of::<WlanLabReportV4>() == 4);
    assert!(core::mem::offset_of!(WlanLabReportV3, v2) == 0);
    assert!(core::mem::offset_of!(WlanLabReportV3, samples) == 480);
    assert!(core::mem::size_of::<WlanLabReportV3>() == 512);
    assert!(core::mem::align_of::<WlanLabReportV3>() == 4);
    assert!(core::mem::offset_of!(WlanLabReportV2, v1) == 0);
    assert!(core::mem::offset_of!(WlanLabReportV2, before) == 440);
    assert!(core::mem::size_of::<WlanLabReportV2>() == 480);
    assert!(core::mem::align_of::<WlanLabReportV2>() == 4);
    assert!(core::mem::size_of::<WlanLabRow>() == 72);
    assert!(core::mem::offset_of!(WlanLabRow, firmware) == 68);
    assert!(core::mem::offset_of!(WlanLabReport, rows) == 8);
    assert!(core::mem::size_of::<WlanLabReport>() == 440);
    assert!(core::mem::align_of::<WlanLabReport>() == 4);
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WlanInventoryV6 {
    pub v5: WlanInventoryV5,
    pub faults: [WlanFirmwareFault; WLAN_LIMIT],
}
const _: () = {
    assert!(core::mem::size_of::<WlanFirmwareFault>() == 16);
    assert!(core::mem::offset_of!(WlanFirmwareFault, command) == 12);
    assert!(core::mem::offset_of!(WlanInventoryV6, faults) == 1092);
    assert!(core::mem::size_of::<WlanInventoryV6>() == 1220);
    assert!(core::mem::align_of::<WlanInventoryV6>() == 4);
    assert!(core::mem::size_of::<WlanProgress>() == 20);
    assert!(core::mem::offset_of!(WlanProgress, stop) == 8);
    assert!(core::mem::offset_of!(WlanProgress, cause) == 12);
    assert!(core::mem::offset_of!(WlanProgress, channel) == 19);
    assert!(core::mem::offset_of!(WlanInventoryV5, progress) == 932);
    assert!(core::mem::size_of::<WlanInventoryV5>() == 1092);
    assert!(core::mem::align_of::<WlanInventoryV5>() == 4);
    assert!(core::mem::size_of::<WlanStartup>() == 32);
    assert!(core::mem::offset_of!(WlanStartup, length) == 22);
    assert!(core::mem::offset_of!(WlanStartup, word) == 24);
    assert!(core::mem::offset_of!(WlanInventoryV4, startup) == 676);
    assert!(core::mem::size_of::<WlanInventoryV4>() == 932);
    assert!(core::mem::align_of::<WlanInventoryV4>() == 4);
    assert!(core::mem::size_of::<WlanName>() == 34);
    assert!(core::mem::offset_of!(WlanName, bands) == 33);
    assert!(core::mem::size_of::<WlanScan>() == 412);
    assert!(core::mem::offset_of!(WlanScan, entries) == 4);
    assert!(core::mem::offset_of!(WlanInventoryV3, scan) == 264);
    assert!(core::mem::size_of::<WlanInventoryV3>() == 676);
    assert!(core::mem::align_of::<WlanInventoryV3>() == 4);
    assert!(core::mem::size_of::<WlanRadio>() == 16);
    assert!(core::mem::offset_of!(WlanRadio, calibration_records) == 15);
    assert!(core::mem::offset_of!(WlanRadio, nvm_version) == 6);
    assert!(core::mem::offset_of!(WlanInventoryV2, radios) == 136);
    assert!(core::mem::size_of::<WlanInventoryV2>() == 264);
    assert!(core::mem::size_of::<WlanDevice>() == 16);
    assert!(core::mem::offset_of!(WlanDevice, firmware_bytes) == 12);
    assert!(core::mem::offset_of!(WlanInventory, devices) == 8);
    assert!(core::mem::size_of::<WlanInventory>() == 136);
};

/// Private native diagnostic snapshot; no Windows structure or raw DMA addresses.
pub const NETWORK_DIAGNOSTICS_SERVICE: u64 = 0x1019;
pub const NET_DIAG_INTEL: u32 = 1;
pub const NET_DIAG_PHY_VALID: u32 = 2;
pub const NET_DIAG_LINK_UP: u32 = 4;
pub const NET_DIAG_FULL_DUPLEX: u32 = 8;
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct NetworkDiagnostics {
    pub flags: u32,
    pub speed_mbps: u32,
    pub dhcp_phase: u32, // disconnected, discover, request, probe, bound, conflict
    pub gateway: u32,    // none, resolving, awaiting echo, reachable, timeout
    pub received: u64,
    pub submitted: u64,
    pub dropped: u64,
    pub completed: u64,
    pub mac_received: u64,
    pub mac_transmitted: u64,
    pub crc_errors: u64,
    pub dhcp_offers: u64,
    pub dhcp_acks: u64,
    pub rx_head: u32,
    pub rx_tail: u32,
    pub tx_head: u32,
    pub tx_tail: u32,
    pub mac_status: u32,
    pub rx_control: u32,
    pub tx_control: u32,
    pub phy_status: u16,
    pub phy_control: u16,
}
const _: () = assert!(core::mem::size_of::<NetworkDiagnostics>() == 120);
const _: () = assert!(core::mem::offset_of!(NetworkDiagnostics, received) == 16);
const _: () = assert!(core::mem::offset_of!(NetworkDiagnostics, rx_head) == 88);
const _: () = assert!(core::mem::offset_of!(NetworkDiagnostics, phy_status) == 116);

/// Sized extension of the native v1 snapshot, retaining all original offsets.
/// Register values are read-only diagnostic data, never DMA addresses.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct NetworkDiagnosticsV2 {
    pub base: NetworkDiagnostics,
    pub tx_desc_control: [u32; 2],
    pub tx_arbitration: [u32; 2],
    pub tx_ring_bytes: u32,
    pub tx_ring_matches: u32,
    pub extended_control: u32,
    pub tx_delay: u32,
    pub tx_absolute_delay: u32,
    pub reserved: u32,
}
const _: () = assert!(core::mem::size_of::<NetworkDiagnosticsV2>() == 160);
const _: () = assert!(core::mem::offset_of!(NetworkDiagnosticsV2, base) == 0);
const _: () = assert!(core::mem::offset_of!(NetworkDiagnosticsV2, tx_desc_control) == 120);
const _: () = assert!(core::mem::offset_of!(NetworkDiagnosticsV2, tx_ring_bytes) == 136);

pub const NET_DIAG_PCH: u32 = 1;
pub const NET_DIAG_PHY_RESET: u32 = 2;
pub const NET_DIAG_PHY_POWER_VALID: u32 = 4;
/// PCH bring-up diagnostics, appended without changing older sized records.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct NetworkDiagnosticsV3 {
    pub v2: NetworkDiagnosticsV2,
    pub chipset_flags: u32,
    pub packet_buffer_before: u32,
    pub packet_buffer: u32,
    pub packet_buffer_size: u32,
    pub dma_control: u32,
    pub firmware_status: u32,
    pub nvm_config: u32,
    pub phy_power: u32,
    pub pending_descriptor: u32, // low16 length; command and status bytes
    pub pending_valid: u32,
}
const _: () = assert!(core::mem::size_of::<NetworkDiagnosticsV3>() == 200);
const _: () = assert!(core::mem::offset_of!(NetworkDiagnosticsV3, v2) == 0);
const _: () = assert!(core::mem::offset_of!(NetworkDiagnosticsV3, chipset_flags) == 160);

/// Logical drive query: operation 0 returns assigned-letter bitmask;
/// operation ASCII uppercase letter writes the retained volume descriptor.
pub const VOLUME_QUERY_SERVICE: u64 = 0x100c;
/// Returns the boot namespace total and available 512-byte units.
pub const BOOT_SPACE_SERVICE: u64 = 0x1022;
/// Private synchronous stream transport. Successful transfers return
/// (bytes available before the read, bytes transferred) in the two halves.
pub const STREAM_SERVICE: u64 = 0x1023;
pub const MEMORY_RESIDENCY_SERVICE: u64 = 0x1024;
pub const PROCESS_POLICY_SERVICE: u64 = 0x1025;
pub const POWER_REQUEST_SERVICE: u64 = 0x1026;
pub const JOB_SERVICE: u64 = 0x1027;
pub const PROTECTION_KEY_SERVICE: u64 = 0x1028;
pub const COMPLETION_SERVICE: u64 = 0x1029;
/// Completion operation: wait (port, milliseconds) until the port holds a
/// packet. Returns 0 or STATUS_TIMEOUT and dequeues nothing.
pub const COMPLETION_WAIT: u64 = 11;
/// Winsock owns socket identities within a process. The kernel retains
/// the bound port and reserves packet space before an overlapped transfer.
pub const COMPLETION_SOCKET_BIND: u64 = 12;
/// Begin a transfer (endpoint, OVERLAPPED pointer, notification modes).
pub const COMPLETION_SOCKET_BEGIN: u64 = 13;
pub const COMPLETION_SOCKET_INLINE: u64 = 14;
pub const COMPLETION_SOCKET_FINISH: u64 = 15;
pub const COMPLETION_SOCKET_CLOSE: u64 = 16;
pub const CHANNEL_SERVICE: u64 = 0x102a;
pub const CHANNEL_CREATE_UNNAMED: u64 = 0x100;
pub const SELF_PROCESS_SERVICE: u64 = 0x102b;
pub const CONSOLE_SERVICE: u64 = 0x102c;
pub const VOLUME_EJECT_SERVICE: u64 = 0x102d;
/// Private external volume query. Letter and output [total clusters,
/// free clusters, sectors per cluster] as three u64s. Returns a Win32 error.
pub const VOLUME_SPACE_SERVICE: u64 = 0x102e;

/// WinBase DCB, shared with the local serial device. The DWORD bit fields
/// are transported as a single word in little-endian bit order.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SerialDcb {
    pub length: u32,
    pub baud: u32,
    pub flags: u32,
    pub reserved: u16,
    pub xon_limit: u16,
    pub xoff_limit: u16,
    pub bits: u8,
    pub parity: u8,
    pub stop: u8,
    pub xon: u8,
    pub xoff: u8,
    pub error: u8,
    pub eof: u8,
    pub event: u8,
    pub reserved1: u16,
}
const _: () = {
    assert!(core::mem::size_of::<SerialDcb>() == 28);
    assert!(core::mem::offset_of!(SerialDcb, bits) == 18);
    assert!(core::mem::offset_of!(SerialDcb, reserved1) == 26);
};

/// The most processes that one job can hold.
pub const JOB_PROCESSES: usize = 24;
/// Private, width-independent job snapshot. Counts precede the PID list.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct JobSnapshot {
    pub flags: u32,
    pub limit: u32,
    pub total: u32,
    pub active: u32,
    pub terminated: u32,
    pub faults: u32,
    pub time: [u64; 2],
    pub pids: [u32; JOB_PROCESSES],
    pub process_memory: u64,
    pub peak_process: u64,
    pub peak_job: u64,
}
pub const PIPE_CREATE: u64 = 0;
pub const PIPE_QUERY: u64 = 1;
pub const PIPE_READ: u64 = 2;
pub const PIPE_WRITE: u64 = 3;
pub const PIPE_PEEK: u64 = 4;
pub const RANGE_SHARED: u64 = 5;
pub const RANGE_EXCLUSIVE: u64 = 6;
pub const RANGE_UNLOCK: u64 = 7;
pub const STREAM_OPEN_NULL: u64 = 8;
pub const STREAM_ERROR: u64 = 1 << 63;
pub const STREAM_WAIT: u64 = u64::MAX;
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VolumeQuery {
    pub letter: u32,
    pub format: u32, // 0 unknown, 1 FAT12, 2 FAT16, 3 FAT32, 4 NTFS, 5 exFAT, 6 DOSFS
    pub mounted: u32,
    pub writable: u32,
    pub sectors: u64,
    pub serial: u32,
    pub maximum_component: u32,
    pub label: [u16; 32],
}
const _: () = assert!(core::mem::size_of::<VolumeQuery>() == 96);
const _: () = assert!(core::mem::offset_of!(VolumeQuery, sectors) == 16);
const _: () = assert!(core::mem::offset_of!(VolumeQuery, label) == 32);
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct NetworkInfo {
    pub mac: [u8; 6],
    pub link_up: u8,
    pub reserved: u8,
    pub address: [u8; 4],
    pub mask: [u8; 4],
    pub router: [u8; 4],
    pub dns: [u8; 4],
    pub server: [u8; 4],
    pub pci_vendor: u16,
    pub pci_device: u16,
    pub lease_obtained: i64,
    pub lease_expires: i64,
}
const _: () = assert!(core::mem::size_of::<NetworkInfo>() == 48);
const _: () = assert!(core::mem::offset_of!(NetworkInfo, reserved) == 7);
const _: () = assert!(core::mem::offset_of!(NetworkInfo, pci_vendor) == 28);
const _: () = assert!(core::mem::offset_of!(NetworkInfo, pci_device) == 30);
const _: () = assert!(core::mem::offset_of!(NetworkInfo, lease_obtained) == 32);
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ThreadSnapshotEntry {
    pub tid: u32,
    pub pid: u32,
    pub priority: i32,
}
const _: () = assert!(core::mem::size_of::<ThreadSnapshotEntry>() == 12);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ProcessSnapshotEntry {
    pub pid: u32,
    pub parent: u32,
    pub threads: u32,
    pub priority: i32,
    pub image: [u16; 260],
}
const _: () = assert!(core::mem::size_of::<ProcessSnapshotEntry>() == 536);
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ModuleRequest {
    // 0 handle, 1 load, 2 export, 3 release; 4 checked mapped RVA range,
    // 5 PE metadata (ordinal 0..15 directories, 16 size, 17 entry);
    // 6 next callback (flags 0 attach, 1 detach; name points to ModuleInitialization),
    // 7 acknowledge callback (module, flags success), 8 finish/abort transaction
    // (flags 0 commit, 1 rollback), 9 begin process detach, 10 loader phase
    // owned by the caller; 11 mapped module containing the address in name
    // (zero when absent); 12 module path; 13 startup TLS; 14 begin a thread
    // notification pass (flags 0 attach, 1 detach; result 0 when none is
    // due); 15 disable thread notifications for module; 16 DLL search
    // directory (name 0 restores the default search, otherwise name/units
    // address caller-owned text kept until replaced; zero units only removes
    // the current directory).
    pub operation: u32,
    pub flags: u32,
    pub module: u64,
    pub name: u64,
    pub units: u32,
    pub ordinal: u32,
    pub output: u64,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ModuleInitialization {
    pub module: u64,
    pub entry: u64,
    pub reason: u32,
    pub static_load: u32,
}
/// Internal loader packet for a startup module with static TLS.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ModuleTls {
    pub module: u64,
    pub template_rva: u32,
    pub initialized: u32,
    pub index_rva: u32,
    pub block_offset: u32,
    pub callbacks_rva: u32,
    pub callback_count: u32,
}
const _: () = {
    assert!(core::mem::size_of::<ModuleTls>() == 32);
    assert!(core::mem::offset_of!(ModuleTls, block_offset) == 20);
};
/// Fixed file security policy for the single-account guest. The kernel
/// checks the same ACL that ADVAPI32 copies into file descriptors.
pub const FILE_DEFAULT_DACL: [u8; 28] = [
    2, 0, 28, 0, 1, 0, 0, 0, // ACL_REVISION, one ACE
    0, 0, 20, 0, 0xff, 0x01, 0x1f, 0, // ACCESS_ALLOWED_ACE, FILE_ALL_ACCESS
    1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0, // S-1-5-18 (LocalSystem)
];
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FilePath {
    pub address: u64,
    pub units: u32,
    pub reserved: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FileReplace {
    pub version: u32,
    pub flags: u32,
    pub destination: FilePath,
    pub source: FilePath,
    pub backup: FilePath,
    pub reserved: u64,
}
const _: () = assert!(core::mem::size_of::<FileReplace>() == 64);
pub const SCREEN: u64 = 0;
/// Private SCREEN query. No register values, addresses or kernel pointers.
pub const SCREEN_DIAGNOSTICS: u64 = 3;
/// Read the session appearance from any GUI thread.
pub const SCREEN_APPEARANCE: u64 = 4;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DisplayDiagnostics {
    pub firmware: [u32; 3], // width, height, pitch in bytes
    pub output: [u32; 3],   // zero if no confirmed output
    pub desktop: [u32; 2],
    pub viewport: [u32; 2],
    pub pipe: u32, // 0 unavailable, 1 A, 2 B
    pub panel: [u32; 2],
    pub linear_pages: u32,
    pub required_pages: u32,
    pub last_change_failed: u32,
    pub probe: [u8; 64], // zero-padded ASCII
}
const _: () = {
    assert!(core::mem::size_of::<DisplayDiagnostics>() == 128);
    assert!(core::mem::align_of::<DisplayDiagnostics>() == 4);
    assert!(core::mem::offset_of!(DisplayDiagnostics, output) == 12);
    assert!(core::mem::offset_of!(DisplayDiagnostics, probe) == 64);
};
pub const CREATE: u64 = 1;
pub const SHOW: u64 = 2;
/// `b` is one for a window destroyed as part of its parent's destruction.
pub const DESTROY: u64 = 3;
pub const RECEIVE: u64 = 4;
pub const POST: u64 = 5;
pub const BEGIN_PAINT: u64 = 6;
pub const END_PAINT: u64 = 7;
pub const FILL: u64 = 8;
pub const TEXT: u64 = 9;
pub const CLIENT_RECT: u64 = 10;
pub const SPAWN: u64 = 11;
pub const CLOSE: u64 = 12;
pub const IMAGE_BASE: u64 = 13;
pub const INVALIDATE: u64 = 14;
pub const CREATE_FONT: u64 = 15;
pub const SELECT_FONT: u64 = 16;
pub const CREATE_BRUSH: u64 = 17;
pub const DELETE_OBJECT: u64 = 18;
pub const TEXT_COLOR: u64 = 19;
pub const CLOCK: u64 = 20;
pub const TIMER: u64 = 21;
pub const POWER: u64 = 22;
pub const ADJUST_PRIVILEGE: u64 = 23;
pub const BLIT: u64 = 24;
pub const TEXT_EXTENT: u64 = 25;
pub const ENABLE_WINDOW: u64 = 26;
pub const GET_FOCUS: u64 = 27;
pub const SET_FOCUS: u64 = 28;
pub const GET_CAPTURE: u64 = 29;
pub const SET_CAPTURE: u64 = 30;
pub const RELEASE_CAPTURE: u64 = 31;
pub const KEY_STATE: u64 = 32;
pub const WINDOW_RECT: u64 = 33;
pub const BACKGROUND_COLOR: u64 = 34;
pub const BACKGROUND_MODE: u64 = 35;
pub const FONT_EXTENT: u64 = 36;
pub const SET_TITLE: u64 = 37;
pub const FOCUS_RECT: u64 = 38;
pub const TEXT_CLIPPED: u64 = 39;
pub const IS_VISIBLE: u64 = 40;
pub const CLIPBOARD_READ: u64 = 41;
pub const CLIPBOARD_WRITE: u64 = 42;
pub const KILL_TIMER: u64 = 43;
pub const MOVE_WINDOW: u64 = 44;
pub const TRACK_POPUP: u64 = 45;
pub const CLOSE_ENABLED: u64 = 46;
/// DefWindowProc WM_NCACTIVATE: owned HWND, active boolean, redraw boolean.
pub const CAPTION_ACTIVE: u64 = 47;
pub const GET_DC: u64 = 48;
pub const RELEASE_DC: u64 = 49;
pub const STOCK_OBJECT: u64 = 50;
pub const CURRENT_OBJECT: u64 = 51;
/// Selected font underline geometry and current text color for USER layout.
pub const TEXT_DECORATION: u64 = 52;
/// Private USER session window table and full enumeration buffer capacity.
/// ENUM_WINDOWS accepts this capacity in its second argument; zero requests
/// the legacy 64-entry snapshot.
pub const WINDOW_CAPACITY: usize = 256;
pub const ENUM_WINDOWS: u64 = 53;
pub const WINDOW_INFO: u64 = 54;
/// WINDOW_INFO subquery. Write the normal Rect and return the state bits.
pub const WINDOW_NORMAL_BOUNDS: u64 = 1;
/// WINDOW_INFO subquery. Write the class name and return its units.
/// A name longer than CLASS_NAME_UNITS fails instead of being shortened.
pub const WINDOW_CLASS: u64 = 2;
/// WINDOW_INFO subquery. Return the style, with the extended style above it.
pub const WINDOW_STYLES: u64 = 3;
/// WINDOW_INFO operation. Replace the owner's retained style with argument b.
pub const WINDOW_RESTYLE: u64 = 4;
pub const CLASS_NAME_UNITS: usize = 64;
pub const WINDOW_STATE_MINIMIZED: u64 = 1;
pub const WINDOW_STATE_MAXIMIZED: u64 = 2;
pub const FOREGROUND_WINDOW: u64 = 55;
pub const SET_FOREGROUND_WINDOW: u64 = 56;
pub const SET_MENU_BAR: u64 = 57;
pub const MENU_DC: u64 = 58;
pub const REGISTER_HOTKEY: u64 = 59;
pub const UNREGISTER_HOTKEY: u64 = 60;
/// Private display mode query (index), and checked 32-bpp change/test.
pub const DISPLAY_MODE: u64 = 61;
pub const DISPLAY_CHANGE: u64 = 62;
/// Replace an owned caption's 16x16 mask/XOR image. A null image clears it.
/// Each pixel stores AND in bit 31 and RGB XOR in bits 0..23.
pub const CAPTION_ICON: u64 = 63;
pub const KEYBOARD_STATE: u64 = 64;
pub const ASYNC_KEY_STATE: u64 = 65;
pub const WINDOW_GEOMETRY: u64 = 66;
pub const CURSOR_POSITION: u64 = 67;
pub const WINDOW_AT_POINT: u64 = 68;
pub const CHILD_AT_POINT: u64 = 69;
pub const READ_PIXEL: u64 = 70;
pub const WRITE_PIXEL: u64 = 71;
pub const DRAW_ICON: u64 = 72;
pub const WINDOW_PROPERTY: u64 = 73;
pub const MOVE_WINDOWS: u64 = 74;
pub const CLASS_DOUBLE_CLICKS: u64 = 75;
pub const DOUBLE_CLICK_MS: u32 = 500;
pub const WINDOW_REGION: u64 = 76;
pub const SOLID_BRUSH_COLOR: u64 = 77;
pub const RAISE_CHILD: u64 = 78;
pub const PEEK_MESSAGE: u64 = 79;
pub const GUI_THREAD: u64 = 80;
pub const CLIPBOARD_CONTROL: u64 = 81;
pub const STRETCH_MODE: u64 = 82;
pub const CURSOR_MOVE: u64 = 83;
pub const CURSOR_SHAPE: u64 = 84;
pub const CURSOR_COUNT: u64 = 85;
pub const MOUSE_TRACKING: u64 = 86;
pub const FLASH_CAPTION: u64 = 87;
pub const FONT_DETAILS: u64 = 88;
pub const DC_BACKGROUND: u64 = 89;
pub const PAINT_STATE: u64 = 90;
pub const REPARENT: u64 = 91;
pub const INPUT_LINK: u64 = 92;
pub const ALERT_TONE: u64 = 93;
pub const SHELL_HOST: u64 = 94;
/// Private graphics transport. Input consists of checked 32-bit words.
/// Results pack NTSTATUS in the high word and a value in the low word.
pub const GRAPHICS: u64 = 96;
pub const COMPOSITOR: u64 = 97;
pub const FONT_SOURCE: u64 = 98;
pub const LAST_INPUT_TIME: u64 = 99;
pub const QUEUE_STATUS: u64 = 100;
pub const GUI_RESOURCES: u64 = 101;
pub const SCREEN_DC: u64 = 102;
pub const DELETE_DISPLAY_DC: u64 = 103;
pub const LAST_MESSAGE: u64 = 104;
/// Live pointer capabilities: bit 0 mouse present, bit 1 vertical wheel.
pub const POINTER_CAPS: u64 = 105;
pub const ADD_FONT_FILE: u64 = 106;
/// Render an abi::Text run into a fixed tile of 8-bit coverage for a memory DC.
pub const FONT_MASK: u64 = 107;
pub const MASK_WIDTH: usize = 128;
pub const MASK_HEIGHT: usize = 32;
pub type FontMask = [u8; MASK_WIDTH * MASK_HEIGHT];
/// Register one raw input collection for the caller: a = usage page |
/// usage << 16 | RIDEV flags << 32, b = target window. Returns a Win32 error
/// code, or zero.
pub const RAW_INPUT: u64 = 108;
/// Capture (c=0) or restore (c=1) the session-owned part of a DC.
/// a is the DC handle and b points to DcAttributes.
pub const DC_ATTRIBUTES: u64 = 109;
/// Read a process-owned window DC into tightly packed top-down BGRX rows.
/// a is the DC handle and b points to a Blit with writable pixel storage.
pub const READ_BLIT: u64 = 110;
/// Register, remove, raise and query session-wide WinEvents.
pub const WIN_EVENT: u64 = 111;
/// b points to a WinEventHook. Return a hook handle or a Win32 error code,
/// which is always below WIN_EVENT_HANDLES.
pub const WIN_EVENT_HOOK: u64 = 1;
/// b is a hook handle created by the calling thread. Return its removal.
pub const WIN_EVENT_UNHOOK: u64 = 2;
/// b is HWND | event << 32 and c is object | child << 32.
pub const WIN_EVENT_NOTIFY: u64 = 3;
/// b is an event. Return whether any hook on the caller's desktop covers it.
pub const WIN_EVENT_INSTALLED: u64 = 4;
pub const WIN_EVENT_HANDLES: u32 = 0x6600_0000;
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct DcAttributes {
    pub font: u32,
    pub text_color: u32,
    pub background_color: u32,
    pub background_mode: u32,
    pub stretch_mode: u32,
}
const _: () = {
    assert!(size_of::<DcAttributes>() == 20);
    assert!(core::mem::offset_of!(DcAttributes, stretch_mode) == 16);
};
/// The HRAWINPUT that WM_INPUT carries for one keyboard packet. It holds the
/// whole packet below bit 31, so a 32-bit LPARAM carries it unchanged.
pub mod raw_input {
    const TAG: u32 = 0x52 << 24;
    const SPARE: u32 = 0x7ff << 21;
    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    pub struct Keyboard {
        pub scan: u8,
        /// RI_KEY_BREAK, RI_KEY_E0 and RI_KEY_E1.
        pub flags: u8,
        pub virtual_key: u8,
        /// WM_SYSKEYDOWN or WM_SYSKEYUP rather than WM_KEYDOWN or WM_KEYUP.
        pub system: bool,
        /// Delivered with RIM_INPUTSINK while another process is foreground.
        pub sink: bool,
    }
    impl Keyboard {
        pub const fn handle(self) -> u32 {
            TAG | self.scan as u32
                | ((self.flags & 7) as u32) << 8
                | (self.virtual_key as u32) << 11
                | (self.system as u32) << 19
                | (self.sink as u32) << 20
        }
        pub const fn from_handle(handle: u64) -> Option<Self> {
            if handle > u32::MAX as u64 || handle as u32 & SPARE != TAG {
                return None;
            }
            let h = handle as u32;
            Some(Self {
                scan: h as u8,
                flags: (h >> 8) as u8 & 7,
                virtual_key: (h >> 11) as u8,
                system: h & 1 << 19 != 0,
                sink: h & 1 << 20 != 0,
            })
        }
        /// The legacy message this packet stands for.
        pub const fn message(self) -> u32 {
            0x100 + 4 * self.system as u32 + (self.flags & 1) as u32
        }
    }
}
/// Fixed session defaults shared by physical input and USER32 queries.
pub const MOUSE_PARAMETERS: [i32; 3] = [6, 10, 1];
pub const MOUSE_SPEED: i32 = 10;
pub const WHEEL_LINES: i32 = 3;
pub mod compositor;
pub mod graphics {
    pub const COUNT: u64 = 1;
    pub const INFO: u64 = 2;
    pub const OPEN: u64 = 3;
    pub const CLOSE: u64 = 4;
    pub const DEVICE: u64 = 5;
    pub const DESTROY_DEVICE: u64 = 6;
    pub const CONTEXT: u64 = 7;
    pub const DESTROY_CONTEXT: u64 = 8;
    pub const ALLOCATE: u64 = 9;
    pub const DESTROY_ALLOCATION: u64 = 10;
    pub const FENCE: u64 = 11;
    pub const DESTROY_FENCE: u64 = 12;
    pub const SIGNAL: u64 = 13;
    pub const WAIT: u64 = 14;
    pub const PRESENT: u64 = 15;
    pub const FILL: u64 = 16;
    pub const BLIT: u64 = 17;
    pub const MAX_WORDS: usize = 16;
    pub const CONTEXT_SLOTS: usize = 16;
    pub const CONTEXT_INDEX: u64 = 18;
    pub const QUEUED: u64 = 19;
    pub const ADAPTER_TYPE: u64 = 20;
    // Private synchronous renderer. Query with no words. Submit one
    // fixed tile as [tag_low, tag_high, frame_low, frame_high, bytes].
    // The existing LabRenderScene layouts are shared with replay.
    pub const TILE_VERSION: u64 = 21;
    pub const RENDER_TILE: u64 = 22;
    pub const TILE_V1: u32 = 1;
    // Optional immutable 16x16 BGRA8 window. Upload takes the low/high
    // source pointer, release takes the returned handle. The draw takes
    // RENDER_TILE's five words followed by the handle, with LabShade input.
    pub const CREATE_TEXTURE_WINDOW: u64 = 23;
    pub const RELEASE_TEXTURE_WINDOW: u64 = 24;
    pub const RENDER_TEXTURE_WINDOW: u64 = 25;
    // Private opaque triangle lists. A vertex contains clip XYZW and
    // RGBA as eight binary32 words. Output is BGRX then binary32 depth.
    pub const TRIANGLE_LIMIT: u64 = 26;
    pub const DRAW_TRIANGLES: u64 = 27;
    pub const PRESENT_TRIANGLES: u64 = 28;
    // Private immutable object geometry. Creation takes vertex pointer,
    // count and optional UV pointer. Draws replace the vertex pointer
    // with [handle, 0] and remove the UV pointer from the texture suffix.
    pub const CREATE_GEOMETRY: u64 = 29;
    pub const RELEASE_GEOMETRY: u64 = 30;
    pub const DRAW_GEOMETRY: u64 = 31;
    pub const PRESENT_GEOMETRY: u64 = 32;
    // Register the same pixel pointer pair and descriptor used by draws.
    // With TEXTURE_HANDLE a draw instead takes [image handle, 0, descriptor].
    pub const CREATE_IMAGE: u64 = 33;
    pub const RELEASE_IMAGE: u64 = 34;
    // Plain triangle lists only. Stage [lo, hi, count, width, height, previous]
    // returns a one-use ticket. Zero previous starts with cleared targets.
    // Read [ticket, dst_lo, dst_hi, bytes, width, height] consumes the ticket.
    // Discard takes just the ticket.
    pub const STAGE_TRIANGLES: u64 = 35;
    pub const READ_TRIANGLES: u64 = 36;
    pub const DISCARD_TRIANGLES: u64 = 37;
    // Stage an optional last packet and publish to an unobstructed client.
    pub const PRESENT_TARGET: u64 = 38;
    // Private synchronous word transforms. Query availability with no
    // arguments. [WORD_WRITE_SECOND] queries instruction encoding
    // support independently of device availability for both backends.
    // Submit a LabWordPair pointer, output pointer (both as
    // low/high DWORDs), and whether the second input is used. Success
    // writes 256 DWORDs and returns a nonzero completion sequence.
    pub const COMPUTE_WORDS: u64 = 50;
    /// Immutable process-owned uint streams. Create from a dense upload
    /// or a previous stream, consume as vertices or read at CPU visibility.
    pub const WORD_STREAM: u64 = 51;
    pub const STREAM_WORDS: u32 = 65536;
    pub const STREAM_VERTICES: u32 = 8192;
    /// RUN with a resident source and READ accept an optional final
    /// source word offset. Without it, the full extent must match.
    /// Instead of that offset, a two-word [start, length] suffix
    /// transforms a subset of a full resident source. Lane numbers
    /// start at zero there. Preserve all words outside the subset.
    /// A three-word RUN suffix [first, second handle, second offset]
    /// combines two resident ranges of the dispatch length. The
    /// program uses the same paired instructions as LabWordPair.
    /// A zero primary handle uses the upload pointer and first=0.
    /// [first, 0, lo, hi] supplies another upload of count words.
    /// [0, 1, 0, 0] uses the first upload for both columns.
    pub const STREAM_RUN: u32 = 1;
    pub const STREAM_READ: u32 = 2;
    pub const STREAM_RELEASE: u32 = 3;
    pub const STREAM_DRAW: u32 = 4;
    pub const STREAM_WAIT: u32 = 5;
    /// [source, first word, width, height, destination or zero] ->
    /// one-level RGBA8 texture. A nonzero destination must be a live
    /// stream image of exactly the same shape. An optional [x, y]
    /// suffix updates a contained rectangle in an existing image.
    /// Optional final layout word gives the row pitch in pixels.
    /// Its high bit selects BGRA byte order. Omission means tight RGBA.
    pub const STREAM_IMAGE: u32 = 6;
    pub const STREAM_BGRA: u32 = 1 << 31;
    /// Capture the last accepted frame batch. Zero means already complete.
    pub const STREAM_FENCE: u32 = 7;
    /// [ticket, timeout_ns_lo, timeout_ns_hi]. Returns 0 on timeout, 1
    /// for a completed batch or 2 after waking on completion.
    pub const STREAM_POLL: u32 = 8;
    /// [source, first, count, destination offset, length, data_lo, data_hi]
    /// writes a new generation of a word view with a replaced interval.
    pub const STREAM_PATCH: u32 = 9;
    /// Like PATCH with a resident donor handle and word offset in place
    /// of the data pointer. Both source generations remain immutable.
    /// An optional trailing [ops_lo, ops_hi] applies the RUN program
    /// to the donor interval with lane zero at the donor offset.
    /// Following the program pointer, [second handle, second offset]
    /// supplies a second resident input covering exactly that length.
    pub const STREAM_COPY: u32 = 10;
    /// Optional STREAM_DRAW suffix: position handle, first word, mode.
    /// An indexed draw adds an index handle, first element and byte width.
    /// An optional final pair bounds indexed fetches by exclusive
    /// position and varying word ends in the underlying allocations.
    /// Winding names refer to D3D clip coordinates before viewport inversion.
    #[derive(Clone, Copy, PartialEq, Eq)]
    #[repr(u32)]
    pub enum StreamClip {
        Gl = 0,
        D3d = 1,
        D3dCullClockwise = 2,
        D3dCullCounterclockwise = 3,
    }

    impl StreamClip {
        pub fn decode(mode: u32) -> Option<Self> {
            Some(match mode {
                0 => Self::Gl,
                1 => Self::D3d,
                2 => Self::D3dCullClockwise,
                3 => Self::D3dCullCounterclockwise,
                _ => return None,
            })
        }
    }
    pub const TRIANGLE_SIDE: usize = 512;
    pub const TRIANGLE_VERTICES: usize = 3072;
    // Optional lit group table: exclusive vertex end and ten vec4s
    // (MVP rows, normal rows, light, ambient product, diffuse).
    pub const TRIANGLE_GROUPS: usize = 8;
    pub const TRIANGLE_GROUP_WORDS: usize = 41;
    // Bit 31 of the group count extends each record with seven more
    // direction / diffuse vec4 pairs. Unused pairs are zero.
    pub const TRIANGLE_MULTI_LIGHT: u32 = 1 << 31;
    pub const TRIANGLE_LIGHTS: usize = 8;
    pub const TRIANGLE_MULTI_WORDS: usize = TRIANGLE_GROUP_WORDS + 8 * (TRIANGLE_LIGHTS - 1);

    pub fn triangle_group_words(encoded: usize) -> Option<usize> {
        let count = encoded & !(TRIANGLE_MULTI_LIGHT as usize);
        if count > TRIANGLE_GROUPS || count == 0 && encoded != 0 {
            return None;
        }
        let stride = if encoded == count {
            TRIANGLE_GROUP_WORDS
        } else {
            TRIANGLE_MULTI_WORDS
        };
        Some(count * stride)
    }

    // The optional UV and RGBA8 pointer pairs precede the dimensions and
    // sampler flags. With mip filtering the image pointer addresses an
    // array of u64 pixel pointers ordered from level zero down to 1x1.
    pub const TRIANGLE_TEXTURE_SIDE: usize = 256;
    pub const TRIANGLE_TEXTURE_LEVELS: usize = TRIANGLE_TEXTURE_SIDE.ilog2() as usize + 1;
    pub const TEXTURE_LINEAR: u32 = 1 << 16;
    pub const TEXTURE_EDGE_S: u32 = 1 << 17;
    pub const TEXTURE_EDGE_T: u32 = 1 << 18;
    pub const TEXTURE_MAG_DIFFERENT: u32 = 1 << 19;
    pub const TEXTURE_MIP_NEAREST: u32 = 1 << 20;
    pub const TEXTURE_MIP_LINEAR: u32 = 2 << 20;
    // Keep the original low bytes for small, single-level requests.
    pub const TEXTURE_WIDTH_256: u32 = 1 << 22;
    pub const TEXTURE_HEIGHT_256: u32 = 1 << 23;
    pub const TEXTURE_HANDLE: u32 = 1 << 24;

    /// Device-independent retained rendering. A surface keeps color and
    /// depth on the device between submissions. Handles belong to the
    /// calling process. Each call returns an NTSTATUS on failure.
    pub mod frame {
        /// No words returns the largest surface and texture side, or zero.
        /// [COLOR_BORDER] returns one for programmable sampler borders.
        pub const LIMITS: u64 = 39;
        pub const COLOR_BORDER: u32 = 1;
        /// LIMITS [ADDRESS_MODES] returns the supported coordinate limits.
        pub const ADDRESS_MODES: u32 = 2;
        /// LIMITS [COLOR_PRODUCT] returns one for COMBINE_PRODUCT.
        pub const COLOR_PRODUCT: u32 = 3;
        /// LIMITS [TEXTURE_PAIR] returns one for two-view sums and products.
        pub const TEXTURE_PAIR: u32 = 4;
        /// LIMITS [FILTER_PRECISION] returns one for FILTER_UNORM8.
        pub const FILTER_PRECISION: u32 = 5;
        /// LIMITS [SAMPLER_PAIR] returns one for SEPARATE_SAMPLERS.
        pub const SAMPLER_PAIR: u32 = 6;
        /// LIMITS [TINTED_PAIR] adds both color-modulated two-view products.
        pub const TINTED_PAIR: u32 = 7;
        /// LIMITS [COLOR_COPY] supports copies between retained color planes.
        pub const COLOR_COPY: u32 = 8;
        /// LIMITS [MIP_PAIR] allows MIP_NEAREST in SEPARATE_SAMPLERS.
        pub const MIP_PAIR: u32 = 9;
        /// LIMITS [FILTERED_PAIR] adds MIP_LINEAR and per-unit LOD limits.
        pub const FILTERED_PAIR: u32 = 10;
        /// LIMITS [DIRECTIONAL_LIGHTS] returns one for TRIANGLES_LIT.
        pub const DIRECTIONAL_LIGHTS: u32 = 11;
        /// LIMITS [FLOAT_LIGHTING] adds unquantized TRIANGLES_LIT colors.
        pub const FLOAT_LIGHTING: u32 = 12;
        /// After CREATE_SURFACE, LIMITS [SURFACE_SAMPLING] allows a draw
        /// to sample a different live color surface of the same process.
        pub const SURFACE_SAMPLING: u32 = 13;
        /// Only in STATE texture fields. The low 31 bits name the source
        /// surface. This borrow cannot be uploaded to or released as a texture.
        pub const SURFACE_VIEW: u32 = 1 << 31;
        pub const MIRROR_ONCE: u32 = 1;
        pub const LEGACY_CLAMP: u32 = 2;
        /// ADDRESS_MODES bit for per-unit limits and distinct border
        /// colors with SEPARATE_SAMPLERS.
        pub const PAIR_ADDRESS: u32 = 4;
        /// [width, height] -> surface handle. Contents start undefined.
        /// Append DEPTH16 or DEPTH24_STENCIL8 for fixed-point storage.
        /// Packed words hold stencil in the low byte, then 24 depth bits.
        pub const CREATE_SURFACE: u64 = 40;
        pub const DEPTH16: u32 = 16;
        pub const DEPTH24_STENCIL8: u32 = 24;

        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum DepthFormat {
            #[default]
            Float32,
            Unorm16,
            Unorm24Stencil8,
        }

        impl DepthFormat {
            pub const fn bytes(self) -> u32 {
                match self {
                    Self::Float32 | Self::Unorm24Stencil8 => 4,
                    Self::Unorm16 => 2,
                }
            }
        }

        pub const RELEASE_SURFACE: u64 = 41;
        /// [width, height, levels] -> texture handle. RGBA8, GL row order.
        /// Append the format selector for other encodings. An unsupported
        /// format returns failure before a handle is allocated.
        pub const CREATE_TEXTURE: u64 = 42;
        pub const SRGB: u32 = 1;
        pub const RG16_UNORM: u32 = 2;
        pub const RG32_FLOAT: u32 = 3;
        pub const RGBA16_UNORM: u32 = 4;
        pub const RGBA16_FLOAT: u32 = 5;
        pub const RGB10A2_UNORM: u32 = 6;
        pub const RG11B10_FLOAT: u32 = 7;

        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum TextureFormat {
            #[default]
            Rgba8,
            Srgba8,
            Rg16Unorm,
            Rg32Float,
            Rgba16Unorm,
            Rgba16Float,
            Rgb10a2Unorm,
            Rg11b10Float,
        }

        impl TextureFormat {
            pub const fn rgba8(srgb: bool) -> Self {
                if srgb { Self::Srgba8 } else { Self::Rgba8 }
            }

            pub const fn words(self) -> u32 {
                match self {
                    Self::Rg32Float | Self::Rgba16Unorm | Self::Rgba16Float => 2,
                    _ => 1,
                }
            }
        }

        /// [handle, level, lo, hi, words]. One complete level of tightly
        /// packed little-endian rows. Legacy requests omit the word count.
        pub const UPLOAD_TEXTURE: u64 = 43;
        pub const RELEASE_TEXTURE: u64 = 44;
        /// [surface, lo, hi, words]. Executes one stream of commands. A
        /// stream must set STATE before its first TRIANGLES, and the whole
        /// stream is rejected before any command reaches the device.
        pub const SUBMIT: u64 = 45;
        /// [surface, plane, lo, hi, bytes]. Whole plane, top row first.
        /// Color is BGRA8 including stored alpha, depth uses the chosen
        /// format with tightly packed little-endian rows.
        /// X8 drawables initialize alpha to one and mask alpha writes.
        pub const READ: u64 = 46;
        pub const WRITE: u64 = 47;
        /// [surface, window]. Copies color to the window's unobstructed
        /// client area, which must have the surface's size. STATUS_RETRY
        /// means a desktop publication must complete first. Busy leaves
        /// the caller to read and present this frame; Unsupported means
        /// the display never presents frames.
        pub const PRESENT: u64 = 48;
        /// [source, x, y, width, height, destination, dx, dy] copies between
        /// distinct color surfaces, returning zero. Omit the last three words
        /// to create an immutable single-level texture and return its handle.
        /// Coordinates are top-down. Both rectangles must fit completely.
        pub const COPY_COLOR: u64 = 49;

        pub const COLOR: u32 = 0;
        pub const DEPTH: u32 = 1;
        pub const MAX_SIDE: u32 = 2048;
        pub const MAX_WORDS: usize = 256 * 1024;
        pub const MAX_LEVELS: u32 = MAX_SIDE.ilog2() + 1;

        /// Each command is one header word, `op | payload_words << 8`,
        /// followed by its payload.
        pub const STATE: u32 = 1;
        /// Payload: buffers (1 color, 2 depth, 4 stencil with the value
        /// in bits 8..15), RGBA binary32, depth binary64 low and high
        /// word. Clears the selected planes of the whole surface.
        pub const CLEAR: u32 = 2;
        /// Whole triangles of three vertices with VERTEX_WORDS per vertex.
        /// Each vertex starts with clip XYZW for a full-surface viewport
        /// with y = -1 at the top row and z = -1 at depth zero. RGBA8
        /// with red in the low byte and binary32 texture STRQ follow.
        /// Two-dimensional sampling ignores R. With FOG it is the fog
        /// factor, clamped to [0, 1] per fragment, where 1 keeps the
        /// color and 0 is the fog color.
        pub const TRIANGLES: u32 = 3;
        pub const VERTEX_WORDS: usize = 9;
        /// Same position and STRQ as TRIANGLES, with four binary32
        /// components in [0, 1] instead of one packed color word.
        pub const TRIANGLES_F32: u32 = 4;
        pub const FLOAT_VERTEX_WORDS: usize = 12;
        /// Twenty binary32 vectors of four components, then whole triangles
        /// in FLOAT_VERTEX_WORDS layout with normal XYZ and zero replacing
        /// RGBA. The first three vectors transform the normal by dot product.
        /// Vector 0.w enables normalization (0 or 1). Vector 3 is base RGBA.
        /// Eight pairs follow, each a direction towards a light and its
        /// diffuse RGB contribution. Unused sources are zero. Clamp and
        /// round the resulting color to UNORM8 before interpolation unless
        /// vector 1.w is 1 instead of 0 (requires FLOAT_LIGHTING).
        pub const TRIANGLES_LIT: u32 = 5;
        pub const DIRECTIONAL_WORDS: usize = 20 * 4;

        /// Bound normal, matrix and lighting inputs by magnitude 2^16
        /// without touching the kernel's floating point state.
        pub const fn lighting_value(bits: u32) -> bool {
            bits & 0x7fff_ffff <= 0x4780_0000
        }

        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum VertexColor {
            #[default]
            Unorm8,
            Float32,
        }

        impl VertexColor {
            pub const fn words(self) -> usize {
                match self {
                    Self::Unorm8 => VERTEX_WORDS,
                    Self::Float32 => FLOAT_VERTEX_WORDS,
                }
            }

            pub const fn opcode(self) -> u32 {
                match self {
                    Self::Unorm8 => TRIANGLES,
                    Self::Float32 => TRIANGLES_F32,
                }
            }
        }

        pub const MAX_PAYLOAD: usize = (1 << 24) - 1;

        /// STATE payload. Word 0 holds these flags.
        /// The original fourteen words omit stencil and disable it.
        pub const BASE_STATE_WORDS: usize = 14;
        /// Seventeen words include stencil and default to transparent black.
        pub const BORDER_COLOR: usize = BASE_STATE_WORDS + 3;
        /// Append four finite linear RGBA binary32 values for WRAP_BORDER.
        pub const STATE_WORDS: usize = BORDER_COLOR + 4;
        /// Optional word for SEPARATE_SAMPLERS. Each half contains
        /// the upper 16 bits of the corresponding sampler in word 8.
        /// Omit when both ranges are unrestricted and borders shared.
        pub const PAIR_LIMITS: usize = STATE_WORDS;
        /// SECOND_BORDER appends four RGBA binary32 values after
        /// PAIR_LIMITS, including when that limits word is zero.
        pub const SECOND_BORDER_COLOR: usize = PAIR_LIMITS + 1;
        pub const MAX_STATE_WORDS: usize = SECOND_BORDER_COLOR + 4;

        /// Shortest full STATE payload for the requested sampler data.
        pub const fn state_words(flags: u32, limits: u32) -> usize {
            if flags & SECOND_BORDER != 0 {
                MAX_STATE_WORDS
            } else if limits != 0 {
                PAIR_LIMITS + 1
            } else {
                STATE_WORDS
            }
        }

        /// Clockwise then counterclockwise in top-down pixel space.
        /// Both words are zero for no stencil test. Otherwise bit 0
        /// enables each face. Compare uses the same codes as depth.
        pub const STENCIL_CW: usize = BASE_STATE_WORDS;
        pub const STENCIL_CCW: usize = STENCIL_CW + 1;
        /// Low byte for clockwise, next byte for counterclockwise.
        pub const STENCIL_REFS: usize = STENCIL_CW + 2;
        /// Operations: keep, zero, replace, saturating increment and
        /// decrement, wrapping increment and decrement, invert.
        pub const fn stencil_face(
            compare: u32,
            [fail, zfail, pass]: [u32; 3],
            read: u8,
            write: u8,
        ) -> u32 {
            1 | (compare & 7) << 1
                | (fail & 7) << 4
                | (pass & 7) << 7
                | (zfail & 7) << 10
                | (read as u32) << 13
                | (write as u32) << 21
        }

        pub const DEPTH_TEST: u32 = 1;
        pub const DEPTH_WRITE: u32 = 2;
        /// NEVER, LESS, EQUAL, LEQUAL, GREATER, NOTEQUAL, GEQUAL, ALWAYS.
        pub const DEPTH_FUNC_SHIFT: u32 = 2;
        pub const BLEND: u32 = 1 << 5;
        pub const ALPHA_TEST: u32 = 1 << 6;
        pub const ALPHA_FUNC_SHIFT: u32 = 7;
        pub const SCISSOR: u32 = 1 << 10;
        pub const OFFSET: u32 = 1 << 11;
        /// Red, green, blue and alpha write enables, low bit first.
        pub const COLOR_MASK_SHIFT: u32 = 12;
        pub const COMBINE_SHIFT: u32 = 16;
        /// Blend RGB toward the fog color after combining. Alpha is kept.
        pub const FOG: u32 = 1 << 20;
        /// Limit the projected coordinate after measuring its footprint.
        /// With WRAP_MIRROR restrict to [-1, 1] for a single reflection.
        /// With linear WRAP_BORDER restrict to [0, 1] for GL_CLAMP.
        pub const LIMIT_S: u32 = 1 << 21;
        pub const LIMIT_T: u32 = 1 << 22;
        /// Round base-level bilinear weights to 1/256 and the filtered
        /// texel to normalized bytes before fixed-function combination.
        pub const FILTER_UNORM8: u32 = 1 << 23;
        /// Word 8 holds the first sampler in bits 0..15 and the second
        /// in bits 16..31. Each has its own wrap, spatial filters and
        /// signed bias. MIP_PAIR permits nearest-level selection per
        /// unit. FILTERED_PAIR also permits linear mip interpolation
        /// and the optional PAIR_LIMITS word. Without either feature
        /// both mip fields must be zero.
        /// The units share a border unless SECOND_BORDER is set.
        pub const SEPARATE_SAMPLERS: u32 = 1 << 24;
        /// PAIR_ADDRESS keeps LIMIT_S/T for the first lookup. Each
        /// axis of the second lookup uses the same rules independently.
        pub const SECOND_LIMIT_S: u32 = 1 << 25;
        pub const SECOND_LIMIT_T: u32 = 1 << 26;
        pub const SECOND_BORDER: u32 = 1 << 27;
        pub const FLAGS_MASK: u32 = (1 << 28) - 1;
        /// Word 1: source and destination RGB, source and destination
        /// alpha factors in four bits each, then RGB and alpha equations
        /// in three bits each.
        pub const ZERO: u32 = 0;
        pub const ONE: u32 = 1;
        pub const SRC_COLOR: u32 = 2;
        pub const INV_SRC_COLOR: u32 = 3;
        pub const SRC_ALPHA: u32 = 4;
        pub const INV_SRC_ALPHA: u32 = 5;
        pub const DST_ALPHA: u32 = 6;
        pub const INV_DST_ALPHA: u32 = 7;
        pub const DST_COLOR: u32 = 8;
        pub const INV_DST_COLOR: u32 = 9;
        pub const SRC_ALPHA_SATURATE: u32 = 10;
        pub const CONST_COLOR: u32 = 11;
        pub const INV_CONST_COLOR: u32 = 12;
        pub const CONST_ALPHA: u32 = 13;
        pub const INV_CONST_ALPHA: u32 = 14;
        pub const ADD: u32 = 0;
        pub const SUBTRACT: u32 = 1;
        pub const REVERSE_SUBTRACT: u32 = 2;
        pub const MIN: u32 = 3;
        pub const MAX: u32 = 4;
        /// Fragment color: vertex color only, or combined with texel T.
        pub const COMBINE_COLOR: u32 = 0;
        pub const COMBINE_MODULATE: u32 = 1;
        pub const COMBINE_REPLACE: u32 = 2;
        /// Texel RGB with fragment alpha, or fragment RGB with texel alpha.
        pub const COMBINE_REPLACE_RGB: u32 = 3;
        pub const COMBINE_REPLACE_ALPHA: u32 = 4;
        /// RGB mixes fragment and texel by texel alpha, alpha unchanged.
        pub const COMBINE_DECAL: u32 = 5;
        /// RGB is fragment * (1 - texel), alpha is multiplied.
        pub const COMBINE_BLEND: u32 = 6;
        /// Fragment RGB with fragment alpha * texel alpha.
        pub const COMBINE_MODULATE_ALPHA: u32 = 7;
        /// Multiply the two perspective-interpolated RGBA vectors. The
        /// second occupies STRQ, so there is no texture or fog factor.
        pub const COMBINE_PRODUCT: u32 = 8;
        /// Sample two views. Unless SEPARATE_SAMPLERS is set,
        /// both units share a base-level sampler. STRQ holds
        /// (u0, v0, u1, v1), with perspective interpolation but no TXP.
        /// STATE word 13 holds the second texture handle instead of fog.
        pub const COMBINE_TEXTURE_ADD: u32 = 9;
        pub const COMBINE_TEXTURE_MUL: u32 = 10;
        /// Saturated RGB sum with multiplied alpha, before tests and blending.
        pub const COMBINE_TEXTURE_ADD_RGB: u32 = 11;
        /// (First sample * interpolated RGBA) * second sample.
        pub const COMBINE_MODULATE_TEXTURE: u32 = 12;
        /// (First sample * second sample) * interpolated RGBA.
        pub const COMBINE_TEXTURE_MUL_COLOR: u32 = 13;
        pub const SECOND_TEXTURE: usize = 13;
        pub const COMBINES: u32 = 14;
        pub const fn tinted_pair(combine: u32) -> bool {
            matches!(
                combine,
                COMBINE_MODULATE_TEXTURE | COMBINE_TEXTURE_MUL_COLOR
            )
        }
        pub const fn texture_pair(combine: u32) -> bool {
            matches!(
                combine,
                COMBINE_TEXTURE_ADD | COMBINE_TEXTURE_MUL | COMBINE_TEXTURE_ADD_RGB
            ) || tinted_pair(combine)
        }
        pub const fn samples_texture(combine: u32) -> bool {
            combine != COMBINE_COLOR && combine != COMBINE_PRODUCT
        }
        // Word 2 alpha reference, 3 scissor left | top << 16, 4 scissor
        // right | bottom << 16 (exclusive, top-down rows), 5 offset factor,
        // 6 offset units, 7 texture handle or zero, 8 sampler, 9..13 blend
        // color, 13 second texture for a pair or fog color as RGB8 with
        // red in the low byte and the top byte zero. Every binary32 must be finite.
        /// Sampler word: wrap S and T in two bits each, then linear
        /// minification, linear magnification, the mip mode and a signed
        /// LOD bias in sixteenths. The last two bytes hold unsigned
        /// minimum and maximum LODs in sixteenths, relative to the
        /// uploaded view. Store max + 1 so zero keeps the full range.
        pub const WRAP_REPEAT: u32 = 0;
        pub const WRAP_EDGE: u32 = 1;
        /// Use the sampler border color outside the image.
        pub const WRAP_BORDER: u32 = 2;
        /// Repeat the image with every other period reflected.
        pub const WRAP_MIRROR: u32 = 3;
        pub const fn uses_border(sampler: u32) -> bool {
            sampler & 3 == WRAP_BORDER || sampler >> 2 & 3 == WRAP_BORDER
        }
        pub const MIN_LINEAR: u32 = 1 << 4;
        pub const MAG_LINEAR: u32 = 1 << 5;
        pub const MIP_SHIFT: u32 = 6;
        pub const MIP_NONE: u32 = 0;
        pub const MIP_NEAREST: u32 = 1;
        pub const MIP_LINEAR: u32 = 2;
        pub const LOD_BIAS_SHIFT: u32 = 8;
        pub const LOD_MIN_SHIFT: u32 = 16;
        pub const LOD_MAX_SHIFT: u32 = 24;
        pub const LAST_LOD: u32 = (MAX_LEVELS - 1) * 16;
        const _: () = assert!(LAST_LOD < 255);

        pub const fn lod_min(sampler: u32) -> u32 {
            (sampler >> LOD_MIN_SHIFT) & 255
        }

        pub const fn lod_max(sampler: u32) -> u32 {
            match sampler >> LOD_MAX_SHIFT {
                0 => LAST_LOD,
                n => n - 1,
            }
        }

        pub const fn valid_sampler(word: u32) -> bool {
            match word >> MIP_SHIFT & 3 {
                MIP_NONE => word >> LOD_MIN_SHIFT == 0,
                MIP_NEAREST | MIP_LINEAR => {
                    lod_min(word) <= lod_max(word) && lod_max(word) <= LAST_LOD
                }
                _ => false,
            }
        }

        /// LOD bias of a sampler word, in sixteenths.
        pub const fn lod_bias(sampler: u32) -> i32 {
            (sampler >> LOD_BIAS_SHIFT) as u8 as i8 as i32
        }
    }
}
// Private PCM transport. Results are zero on refusal, otherwise 1 + padding.
pub const AUDIO_RENDER: u64 = 95;
pub const AUDIO_PRESENT: u64 = 0;
pub const AUDIO_OPEN: u64 = 1;
pub const AUDIO_CLOSE: u64 = 2;
pub const AUDIO_START: u64 = 3;
pub const AUDIO_STOP: u64 = 4;
pub const AUDIO_RESET: u64 = 5;
pub const AUDIO_PADDING: u64 = 6;
pub const AUDIO_WRITE: u64 = 7;
pub const AUDIO_EVENT: u64 = 8;

// The input direction has independent ownership. Reads copy one complete
// packet to the provider, which retains it through ReleaseBuffer.
pub const AUDIO_INPUT: u64 = 0x100;
pub const AUDIO_READ: u64 = 9;
pub const AUDIO_POSITION: u64 = 10;
pub const CAPTURE_FRAMES: usize = 480;
#[derive(Clone, Copy)]
#[repr(C)]
pub struct CapturePacket {
    pub position: u64,
    pub qpc: u64,
    pub flags: u32,
    pub samples: [[i16; 2]; CAPTURE_FRAMES],
    pub reserved: u32,
}
const _: () = {
    assert!(core::mem::offset_of!(CapturePacket, samples) == 20);
    assert!(core::mem::size_of::<CapturePacket>() == 1944);
};
/// Maximum queued stereo frames, one second at the hardware rate.
pub const AUDIO_FRAMES: u32 = 48_000;
pub const SHELL_POS: u64 = 5;
pub const SHELL_SELECT: u64 = 6;
pub const SHELL_REFRESH: u64 = 7;
pub const SHELL_NOTIFY: u64 = 8;
pub const SHELL_AUDIO: u64 = 9;
pub const SHELL_TASK_ICON: u64 = 10;
pub const SHELL_DESKTOP: u64 = 11;
pub const SHELL_INSTALL: u64 = 12;
/// Registered taskbar only. Mounted USB volume mask, bit zero is A:.
pub const SHELL_USB_DRIVES: u64 = 13;
/// Registered shell only. Read, dim or brighten (0, 1, 2). Returns
/// the confirmed percentage plus one, or zero when unavailable.
pub const SHELL_BRIGHTNESS: u64 = 14;
/// Registered shell only. 0 queries support, 1 suspends until wake.
/// Return one for supported or resumed, zero for unavailable or refused.
pub const SHELL_SLEEP: u64 = 15;
/// Registered shell camera. Query, start, read into a fixed YUY2 buffer,
/// or stop. Zero means failure, one success, two a fresh frame.
pub const SHELL_CAMERA: u64 = 16;
pub const CAMERA_BYTES: usize = 320 * 240 * 2;
/// Shell Bluetooth panel. Scalar queries and user-initiated actions only.
pub const SHELL_BLUETOOTH: u64 = 17;
/// Private shell operation. Query, disable or enable external mirroring (0, 1, 2).
pub const SHELL_PROJECT: u64 = 18;
/// Only the registered host may change the session appearance.
pub const SHELL_APPEARANCE: u64 = 19;
/// Power off or restart (NtShutdownSystem actions) with SeShutdownPrivilege.
/// A third argument of one abandons mapped-file changes that cannot be written.
/// Returns only on refusal: zero, or one if such changes caused it.
pub const SHELL_SHUTDOWN: u64 = 21;

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectionStatus {
    Unavailable = 0,
    Off = 1,
    Mirroring = 2,
    NoMonitor = 3,
    UnsupportedTiming = 4,
    WrongMode = 5,
    LinkFailed = 6,
    ReadFailed = 7,
    Busy = 8,
    StopFailed = 9,
    DisplayPort = 10,
    Hdmi = 11,
    Dvi = 12,
    UnsupportedLink = 13,
}
pub const INSTALL_TARGETS: usize = 5;
/// The DOSFS partition that Setup creates after the system volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallStore {
    pub sectors: u64,
    pub files: u32,
    pub file_mib: u32,
}
/// 1 MiB prefix and 64 MiB system volume.
pub const INSTALL_STORE_START: u64 = 65 * 2048;
/// Two DOSFS roots and paired extents, largest volume first.
pub const INSTALL_STORES: [InstallStore; 3] = [
    InstallStore { sectors: 20_976_896, files: 640, file_mib: 8 },
    InstallStore { sectors: 1_313_536, files: 320, file_mib: 1 },
    InstallStore { sectors: 123_136, files: 30, file_mib: 1 },
];
/// The largest store that fits a disk, or none on a system-only target.
pub fn install_store(disk_sectors: u64) -> Option<InstallStore> {
    let available = disk_sectors.checked_sub(INSTALL_STORE_START)?;
    INSTALL_STORES.into_iter().find(|store| store.sectors <= available)
}
pub const INSTALL_ATA: u32 = 1;
pub const INSTALL_AHCI: u32 = 2;
pub const INSTALL_VIRTIO: u32 = 3;

/// Private shell contract. Query returns a slot-bound target. To install,
/// return the same record with fat_bits set to 16 or 32. No user LBAs.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct InstallTarget {
    pub sectors: u64,
    pub slot: u32,
    pub transport: u32,
    pub fat_bits: u32,
    pub reserved: u32,
}
const _: () = {
    assert!(core::mem::size_of::<InstallTarget>() == 24);
    assert!(core::mem::offset_of!(InstallTarget, fat_bits) == 16);
};
pub type ShellPath = [u16; 260];
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ShellIcon {
    pub window: u32,
    pub id: u32,
    pub flags: u32,
    pub callback: u32,
    pub pixels: CaptionIcon,
}
const _: () = assert!(size_of::<ShellIcon>() == 1040);

/// Private physical face information. USER converts it to the caller's
/// TEXTMETRICW and LOGFONTW layouts.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FontDetails {
    pub name: [u16; 32],
    pub height: i32,
    pub ascent: i32,
    pub pixels: i32,
    pub line_gap: i32,
    pub average: i32,
    pub maximum: i32,
    pub weight: i32,
    pub first: u16,
    pub last: u16,
    pub default_char: u16,
    pub break_char: u16,
    pub pitch: u8,
    pub bitmap: u8,
    pub glyphs: u16,
}
const _: () = assert!(core::mem::size_of::<FontDetails>() == 104);

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct CursorGlyph {
    pub hot_x: u16,
    pub hot_y: u16,
    pub opaque: [u16; 16],
    pub white: [u16; 16],
}
const _: () = assert!(core::mem::size_of::<CursorGlyph>() == 68);

pub const CLIP_OPEN: u64 = 1;
pub const CLIP_CLOSE: u64 = 2;
pub const CLIP_EMPTY: u64 = 3;
pub const CLIP_ACCESS: u64 = 4;
pub const CLIP_PUBLISH: u64 = 5;
pub const CLIP_SEQUENCE: u64 = 6;
pub const CLIP_HAS_TEXT: u64 = 7;
pub const CLIP_OWNER: u64 = 8;
pub const ASYNC_SHOW: u32 = 1;
/// Message::padding value of a WinEvent callback packet: message is the
/// event, wparam the callback, lparam object | child << 32, point the hook
/// handle and source thread. Only the kernel can create one.
pub const WIN_EVENT_PACKET: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct WinEventHook {
    pub first: u32,
    pub last: u32,
    /// Zero observes every process or thread on the desktop.
    pub process: u32,
    pub thread: u32,
    pub callback: u64,
    /// WINEVENT_SKIPOWNTHREAD and WINEVENT_SKIPOWNPROCESS.
    pub flags: u32,
    pub reserved: u32,
}
const _: () = assert!(core::mem::size_of::<WinEventHook>() == 32);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MessageFilter {
    pub window: u32,
    pub first: u32,
    pub last: u32,
    pub flags: u32,
}
const _: () = assert!(core::mem::size_of::<MessageFilter>() == 16);

pub const MAX_MOVES: usize = 64;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Placement {
    pub window: u32,
    pub position: MoveWindow,
}
const _: () = assert!(core::mem::size_of::<Placement>() == 24);

pub const PROP_GET: u64 = 0;
pub const PROP_SET: u64 = 1;
pub const PROP_REMOVE: u64 = 2;
pub const PROP_NEXT: u64 = 3;
pub const READ_USER_NAME: u64 = 4;
pub const READ_GLOBAL_ATOM: u64 = 5;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PropertyRequest {
    pub name: u64,
    pub length: u64,
    pub value: u64,
}
const _: () = assert!(core::mem::size_of::<PropertyRequest>() == 24);

pub const TASKBAR_HEIGHT: i32 = 28;
pub const MODERN_TASKBAR_HEIGHT: i32 = 48;
pub const MODERN_BUTTON_WIDTH: i32 = 46;

/// Session appearance IDs also occupy the original reserved byte in DOD1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Appearance {
    #[default]
    Classic = 0,
    Light = 1,
    Dark = 2,
}

impl Appearance {
    pub const fn from_id(id: u64) -> Option<Self> {
        match id {
            0 => Some(Self::Classic),
            1 => Some(Self::Light),
            2 => Some(Self::Dark),
            _ => None,
        }
    }

    pub const fn modern(self) -> bool {
        !matches!(self, Self::Classic)
    }
}

pub const fn taskbar_height(modern: bool) -> i32 {
    if modern {
        MODERN_TASKBAR_HEIGHT
    } else {
        TASKBAR_HEIGHT
    }
}

/// Read-only USER geometry in screen coordinates. WINDOW_INFO retains its
/// original buffer size for existing clients.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WindowGeometry {
    pub bounds: Rect,
    pub client: Rect,
    pub parent: u32,
    pub owner: u32,
    pub enabled: u32,
    pub popup: u32,
}
const _: () = assert!(core::mem::size_of::<WindowGeometry>() == 48);
pub type CaptionIcon = [u32; 16 * 16];
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WindowInfo {
    pub pid: u32,
    pub tid: u32,
    pub visible: u32,
    pub minimized: u32,
    pub maximized: u32,
    pub owner_window: u32,
    pub title: [u16; 64],
}
const _: () = assert!(core::mem::size_of::<WindowInfo>() == 152);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct TextDecoration {
    pub underline: i32,
    pub thickness: i32,
    pub color: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MoveWindow {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub repaint: u32,
}
/// Flags in the internal MoveWindow repaint field. Bit zero keeps its original meaning.
pub const MOVE_REPAINT: u32 = 1;
pub const MOVE_DISCARD: u32 = 2;
pub const MOVE_CLIENT_ONLY: u32 = 4;
pub const FRAME_BORDER: i32 = 3;
pub const CAPTION_HEIGHT: i32 = 19;
pub const MENU_BAR_HEIGHT: i32 = 19;
pub const CAPTION_BUTTON_WIDTH: i32 = 18;
/// Hit-test the sizing band of a restored, resizable top-level window.
/// Coordinates are outer-window relative; corner zones extend along the
/// border without consuming the caption buttons or client contents.
pub fn sizing_hit(width: i32, height: i32, border: i32, x: i32, y: i32) -> u32 {
    if x < 0 || y < 0 || x >= width || y >= height || border <= 0 {
        return 0;
    }
    let corner = 16;
    let left = x < border;
    let right = x >= width - border;
    let top = y < border;
    let bottom = y >= height - border;
    if (top && x < corner) || (left && y < corner) {
        13
    } else if (top && x >= width - corner) || (right && y < corner) {
        14
    } else if (bottom && x < corner) || (left && y >= height - corner) {
        16
    } else if (bottom && x >= width - corner) || (right && y >= height - corner) {
        17
    } else if left {
        10
    } else if right {
        11
    } else if top {
        12
    } else if bottom {
        15
    } else {
        0
    }
}
/// ReactOS classic system colors (stockobj.c); RGB, not COLORREF.
/// See licenses/reactos/NOTICE.md for the source revision and attribution.
pub const SYSTEM_COLORS_RGB: [u32; 31] = [
    0xd4d0c8, 0x3a6ea5, 0x0a246a, 0x808080, 0xd4d0c8, 0xffffff, 0, 0, 0, 0xffffff, 0xd4d0c8,
    0xd4d0c8, 0x808080, 0x0a246a, 0xffffff, 0xd4d0c8, 0x808080, 0x808080, 0, 0xd4d0c8, 0xffffff,
    0x404040, 0xd4d0c8, 0, 0xffffe1, 0xb5b5b5, 0x000080, 0xa6caf0, 0xc0c0c0, 0x316ac5, 0xece9d8,
];
/// Light shell surfaces and contrast colors in the same index order.
/// See DESIGN-REFERENCES.txt for the LiberNT light palette reference.
const LIGHT_COLORS_RGB: [u32; 31] = [
    0xf3f3f3, 0x3a6ea5, 0xf3f3f3, 0xf9f9f9, 0xf8f8f8, 0xffffff, 0xb9bec4, 0x1a1a1a,
    0x1a1a1a, 0x1a1a1a, 0x818991, 0xb9bec4, 0xe8e8e8, 0x0060be, 0xffffff, 0xf3f3f3,
    0xcccccc, 0x838383, 0x1a1a1a, 0x898989, 0xffffff, 0x999999, 0xfbfbfb, 0x1a1a1a,
    0xf9f9f9, 0xb5b5b5, 0x003e7b, 0xf3f3f3, 0xf9f9f9, 0x0060be, 0xf8f8f8,
];

/// Dark window, content and toolbar surfaces follow the same reference.
const DARK_COLORS_RGB: [u32; 31] = [
    0x202020, 0x3a6ea5, 0x202020, 0x282828, 0x2b2b2b, 0x191919, 0x565656, 0xffffff,
    0xffffff, 0xffffff, 0x656565, 0x444444, 0x202020, 0x79baff, 0x101010, 0x202020,
    0x4a4a4a, 0x898989, 0xffffff, 0xaaaaaa, 0x383838, 0x121212, 0x2d2d2d, 0xffffff,
    0x2b2b2b, 0x4a4a4a, 0xb3d4f6, 0x202020, 0x282828, 0x79baff, 0x2b2b2b,
];

pub fn system_colors_rgb(appearance: Appearance) -> &'static [u32; 31] {
    match appearance {
        Appearance::Classic => &SYSTEM_COLORS_RGB,
        Appearance::Light => &LIGHT_COLORS_RGB,
        Appearance::Dark => &DARK_COLORS_RGB,
    }
}

pub fn system_color(index: u32, appearance: Appearance) -> u32 {
    let rgb = system_colors_rgb(appearance)
        .get(index as usize)
        .copied()
        .unwrap_or(0);
    (rgb & 0xff) << 16 | rgb & 0xff00 | (rgb >> 16) & 0xff
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Size {
    pub width: i32,
    pub height: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct LogicalFont {
    pub height: i32,
    pub width: i32,
    pub escapement: i32,
    pub orientation: i32,
    pub weight: i32,
    pub italic: u8,
    pub underline: u8,
    pub strikeout: u8,
    pub charset: u8,
    pub output_precision: u8,
    pub clip_precision: u8,
    pub quality: u8,
    pub pitch_family: u8,
    pub face: [u16; 32],
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Blit {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub bottom_up: u32,
    pub pixels: u64,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemTime {
    pub year: u16,
    pub month: u16,
    pub weekday: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub milliseconds: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Message {
    pub window: u64,
    pub message: u32,
    pub padding: u32,
    pub wparam: u64,
    pub lparam: i64,
    pub time: u32,
    pub point: Point,
    pub private: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Create {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub style: u32,
    pub exstyle: u32,
    pub title: u64,
    pub title_units: u32,
    /// COLORREF or the private system brush tag (0x80000000 | color index).
    pub background: u32,
    pub parent: u64,
    pub class_style: u32,
    /// The complete class name length, which can exceed CLASS_NAME_UNITS.
    pub class_units: u32,
    pub class_name: u64,
}
const _: () = assert!(core::mem::size_of::<Create>() == 64);
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Text {
    pub x: i32,
    pub y: i32,
    pub text: u64,
    pub units: u32,
    pub reserved: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ClippedText {
    pub text: Text,
    pub clip: Rect,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Fill {
    pub rect: Rect,
    pub brush: u64,
}
/// Optional second argument to SPAWN. Handles use kernel table values on both ABIs.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SpawnOptions {
    pub startup_flags: u32,
    pub show: u32,
    pub handle_count: u32,
    pub handles: [u32; 32],
    pub job: u32,
    pub suspended: u32,
    pub token: u32,
    pub desktop: u64,
    pub desktop_units: u32,
    /// One-based indices into the explicit inherited handle list.
    /// Zero means no stream. INVALID_STREAM preserves INVALID_HANDLE_VALUE
    /// as startup data without requesting an object transfer.
    pub standard: [u8; 3],
    pub detached: u8,
}
impl SpawnOptions {
    pub const INVALID_STREAM: u8 = u8::MAX;

    pub fn valid_window(&self) -> bool {
        self.detached <= 1
            && self.startup_flags & !0x181 == 0
            // With STARTF_USESHOWWINDOW accept SW_HIDE or SW_SHOWNORMAL.
            // Otherwise the unused show field must remain zero.
            && self.show <= (self.startup_flags & 1)
            && self.standard.iter().all(|&index| {
                index == 0
                    || self.startup_flags & 0x100 != 0
                        && (index == Self::INVALID_STREAM || u32::from(index) <= self.handle_count)
            })
    }
}
const _: () = {
    assert!(core::mem::size_of::<SpawnOptions>() == 168);
    assert!(core::mem::offset_of!(SpawnOptions, handles) == 12);
    assert!(core::mem::offset_of!(SpawnOptions, desktop) == 152);
    assert!(core::mem::offset_of!(SpawnOptions, standard) == 164);
};

/// Win32 priority-class bits carried unchanged in Spawn.flags.
pub const PRIORITY_CLASS_MASK: u32 = 0x20 | 0x40 | 0x80 | 0x100 | 0x4000 | 0x8000;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Spawn {
    pub application: u64,
    pub application_units: u32,
    pub flags: u32,
    pub command: u64,
    pub command_units: u32,
    /// Expand the explicit standard stream list with every other
    /// inheritable handle while the parent handle table is stopped.
    pub inherit_all: u32,
    pub directory: u64,
    pub directory_units: u32,
    /// PROCESS_CREATION_CHILD_PROCESS_RESTRICTED or zero. This uses a
    /// formerly reserved word so existing callers still request no change.
    pub child_policy: u32,
    pub environment: u64,
    pub environment_units: u32,
    pub reserved3: u32,
    /// Points to Spawned32 for a 32-bit caller or Spawned for a 64-bit caller.
    pub output: u64,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Spawned {
    pub process: u64,
    pub thread: u64,
    pub pid: u32,
    pub tid: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Spawned32 {
    pub process: u32,
    pub thread: u32,
    pub pid: u32,
    pub tid: u32,
}

const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Spawn>() == 72);
    assert!(offset_of!(Spawn, child_policy) == 44);
    assert!(offset_of!(Spawn, output) == 64);
    assert!(size_of::<Spawned>() == 24);
    assert!(offset_of!(Spawned, thread) == 8);
    assert!(offset_of!(Spawned, pid) == 16);
    assert!(size_of::<Spawned32>() == 16);
    assert!(offset_of!(Spawned32, thread) == 4);
    assert!(offset_of!(Spawned32, pid) == 8);
};
