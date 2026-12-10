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
pub const GUI_SERVICE: u64 = 0x1000;
pub const FILE_REPLACE_SERVICE: u64 = 0x1001;
pub const TICK_SERVICE: u64 = 0x1002;
pub const MODULE_SERVICE: u64 = 0x1003;
// Clock values only: operation 0 UTC FILETIME, 1 performance count, 2 frequency.
pub const CLOCK_SERVICE: u64 = 0x1004;
// Current-process error-mode state: operation 0 read, 1 replace, returning old.
pub const ERROR_MODE_SERVICE: u64 = 0x1005;
/// Process snapshot transport, exclusively between KERNEL32 and the kernel.
pub const PROCESS_SNAPSHOT_SERVICE: u64 = 0x1006;
pub const SYSTEM_TIMES_SERVICE: u64 = 0x1007;
/// NtQuerySystemInformation's processor-performance subset.
pub const PROCESSOR_TIMES_SERVICE: u64 = 0x100d;
/// Private thread creation, current-thread exit and exit-status query.
pub const THREAD_SERVICE: u64 = 0x100e;
/// CPU-local query; no World or user argument buffers are accessed.
pub const CURRENT_PROCESSOR_SERVICE: u64 = 0x100f;
/// Private KERNEL32-to-executive dispatcher object transport.
pub const SYNC_SERVICE: u64 = 0x1010;
pub const SYNC_CREATE: u64 = 0;
pub const SYNC_SET_EVENT: u64 = 1;
pub const SYNC_RESET_EVENT: u64 = 2;
pub const SYNC_RELEASE_MUTEX: u64 = 3;
pub const SYNC_RELEASE_SEMAPHORE: u64 = 4;
pub const SYNC_OPEN: u64 = 5;
pub const WAIT_MANY_SERVICE: u64 = 0x1011;
pub const ADDRESS_WAIT_SERVICE: u64 = 0x1012;
pub const ADDRESS_WAKE_SERVICE: u64 = 0x1013;
pub const AFFINITY_SERVICE: u64 = 0x1014;
pub const MEMORY_PROTECT_SERVICE: u64 = 0x1015;
pub const MEMORY_QUERY_SERVICE: u64 = 0x1016;
pub const SECTION_SERVICE: u64 = 0x1017;
/// Private KERNEL32 working-set trim transport; 0=quota trim, 1=PSAPI trim.
pub const WORKING_SET_SERVICE: u64 = 0x1018;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SectionCreate {
    pub output: u64,
    pub desired: u32,
    pub protection: u32,
    pub attributes: u64,
    pub maximum_size: u64,
    pub allocation: u32,
    pub reserved: u32,
    pub file: u64,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SectionOpen {
    pub output: u64,
    pub attributes: u64,
    pub desired: u32,
    pub reserved: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SectionMap {
    pub section: u64,
    pub process: u64,
    pub base: u64,
    pub zero_bits: u64,
    pub commit_size: u64,
    pub offset: u64,
    pub size: u64,
    pub inherit: u32,
    pub allocation: u32,
    pub protection: u32,
    pub reserved: u32,
}
const _: () = {
    assert!(core::mem::size_of::<SectionCreate>() == 48);
    assert!(core::mem::offset_of!(SectionCreate, file) == 40);
    assert!(core::mem::size_of::<SectionOpen>() == 24);
    assert!(core::mem::size_of::<SectionMap>() == 72);
    assert!(core::mem::offset_of!(SectionMap, inherit) == 56);
};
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
/// Capacity of the private PnP snapshot, including SATA and partition child nodes.
pub const DEVICE_NODE_LIMIT: usize = 511;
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
pub const NETWORK_INFO_SERVICE: u64 = 0x100b;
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
    pub gateway: u32, // none, resolving, awaiting echo, reachable, timeout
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
const _: () = assert!(core::mem::offset_of!(NetworkInfo, pci_vendor) == 28);
const _: () = assert!(core::mem::offset_of!(NetworkInfo, pci_device) == 30);
const _: () = assert!(core::mem::offset_of!(NetworkInfo, lease_obtained) == 32);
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
    // (flags 0 commit, 1 rollback), 9 begin process detach, 10 loader phase;
    // 11 mapped module containing the address in name (zero when absent).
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
pub const CREATE: u64 = 1;
pub const SHOW: u64 = 2;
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
pub fn system_color(index: u32) -> u32 {
    let rgb = SYSTEM_COLORS_RGB.get(index as usize).copied().unwrap_or(0);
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
    pub background: u32,
    pub parent: u64,
    pub class_style: u32,
    pub reserved: u32,
}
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
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Spawn {
    pub application: u64,
    pub application_units: u32,
    pub flags: u32,
    pub command: u64,
    pub command_units: u32,
    pub reserved: u32,
    pub directory: u64,
    pub directory_units: u32,
    pub reserved2: u32,
    pub environment: u64,
    pub environment_units: u32,
    pub reserved3: u32,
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
