//! Handles and structures shared by several DLLs.
use core::ffi::c_void;

pub type Handle = *mut c_void;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Coord {
    pub x: i16,
    pub y: i16,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SmallRect {
    pub left: i16,
    pub top: i16,
    pub right: i16,
    pub bottom: i16,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ConsoleScreenBufferInfo {
    pub size: Coord,
    pub cursor: Coord,
    pub attributes: u16,
    pub window: SmallRect,
    pub maximum_window_size: Coord,
}
const _: () = assert!(
    size_of::<Coord>() == 4
        && size_of::<ConsoleScreenBufferInfo>() == 22
        && core::mem::offset_of!(ConsoleScreenBufferInfo, window) == 10
);

/// WIN32_FIND_DATAW.
#[repr(C)]
pub struct FindData {
    pub attributes: u32,
    pub created: [u32; 2],
    pub accessed: [u32; 2],
    pub written: [u32; 2],
    pub size_high: u32,
    pub size_low: u32,
    pub reserved0: u32,
    pub reserved1: u32,
    pub file_name: [u16; 260],
    pub alternate_name: [u16; 14],
}

const _: () = assert!(size_of::<FindData>() == 592);

/// FILETIME, stored as two DWORDs even on a 64-bit target.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FileTime {
    pub low: u32,
    pub high: u32,
}

/// TIME_ZONE_INFORMATION.
#[repr(C)]
pub struct TimeZoneInformation {
    pub bias: i32,
    pub standard_name: [u16; 32],
    pub standard_date: SystemTime,
    pub standard_bias: i32,
    pub daylight_name: [u16; 32],
    pub daylight_date: SystemTime,
    pub daylight_bias: i32,
}

/// DYNAMIC_TIME_ZONE_INFORMATION (timezoneapi.h).
#[repr(C)]
pub struct DynamicTimeZoneInformation {
    pub bias: i32,
    pub standard_name: [u16; 32],
    pub standard_date: SystemTime,
    pub standard_bias: i32,
    pub daylight_name: [u16; 32],
    pub daylight_date: SystemTime,
    pub daylight_bias: i32,
    pub time_zone_key_name: [u16; 128],
    pub dynamic_daylight_time_disabled: u8,
}

const _: () = {
    use core::mem::{align_of, offset_of};
    assert!(size_of::<TimeZoneInformation>() == 172);
    assert!(offset_of!(TimeZoneInformation, daylight_bias) == 168);
    assert!(size_of::<DynamicTimeZoneInformation>() == 432);
    assert!(align_of::<DynamicTimeZoneInformation>() == 4);
    assert!(offset_of!(DynamicTimeZoneInformation, standard_name) == 4);
    assert!(offset_of!(DynamicTimeZoneInformation, standard_date) == 68);
    assert!(offset_of!(DynamicTimeZoneInformation, daylight_name) == 88);
    assert!(offset_of!(DynamicTimeZoneInformation, daylight_date) == 152);
    assert!(offset_of!(DynamicTimeZoneInformation, time_zone_key_name) == 172);
    assert!(offset_of!(DynamicTimeZoneInformation, dynamic_daylight_time_disabled) == 428);
};

impl FileTime {
    pub fn ticks(self) -> u64 {
        u64::from(self.low) | (u64::from(self.high) << 32)
    }
}

/// PROCESSENTRY32W.
#[repr(C)]
pub struct ProcessEntry {
    pub size: u32,
    pub usage: u32,
    pub pid: u32,
    pub heap: usize,
    pub module_id: u32,
    pub threads: u32,
    pub parent_pid: u32,
    pub base_priority: i32,
    pub flags: u32,
    pub image: [u16; 260],
}

/// PROCESSENTRY32 (ANSI).
#[repr(C)]
pub struct ProcessEntryA {
    pub size: u32,
    pub usage: u32,
    pub pid: u32,
    pub heap: usize,
    pub module_id: u32,
    pub threads: u32,
    pub parent_pid: u32,
    pub base_priority: i32,
    pub flags: u32,
    pub image: [u8; 260],
}

/// TIMECAPS.
#[repr(C)]
pub struct TimeCaps {
    pub minimum: u32,
    pub maximum: u32,
}

/// CHAR_INFO with the ANSI member of the character union selected.
#[repr(C, align(2))]
pub struct CharInfoA {
    pub ascii: u8,
    pub padding: u8,
    pub attributes: u16,
}

const _: () = assert!(
    size_of::<TimeCaps>() == 8
        && size_of::<CharInfoA>() == 4
        && core::mem::offset_of!(CharInfoA, attributes) == 2
        && core::mem::offset_of!(ProcessEntryA, image) == core::mem::offset_of!(ProcessEntry, image)
        && size_of::<ProcessEntryA>() == if cfg!(target_pointer_width = "64") { 304 } else { 296 }
);


/// PROCESS_MEMORY_COUNTERS.
#[repr(C)]
pub struct ProcessMemory {
    pub size: u32,
    pub page_faults: u32,
    pub peak_working_set: usize,
    pub working_set: usize,
    pub peak_paged_pool: usize,
    pub paged_pool: usize,
    pub peak_nonpaged_pool: usize,
    pub nonpaged_pool: usize,
    pub pagefile: usize,
    pub peak_pagefile: usize,
}

/// PERFORMANCE_INFORMATION (PSAPI).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PerformanceInformation {
    pub size: u32,
    pub commit_total: usize,
    pub commit_limit: usize,
    pub commit_peak: usize,
    pub physical_total: usize,
    pub physical_available: usize,
    pub system_cache: usize,
    pub kernel_total: usize,
    pub kernel_paged: usize,
    pub kernel_nonpaged: usize,
    pub page_size: usize,
    pub handle_count: u32,
    pub process_count: u32,
    pub thread_count: u32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(
    size_of::<PerformanceInformation>() == 104
        && core::mem::offset_of!(PerformanceInformation, commit_total) == 8
        && core::mem::offset_of!(PerformanceInformation, handle_count) == 88
);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(
    size_of::<PerformanceInformation>() == 56
        && core::mem::offset_of!(PerformanceInformation, commit_total) == 4
        && core::mem::offset_of!(PerformanceInformation, handle_count) == 44
);
/// MEMORYSTATUS uses SIZE_T for the six byte counts.
#[repr(C)]
pub struct LegacyMemoryStatus {
    pub size: u32,
    pub load: u32,
    pub total_physical: usize,
    pub available_physical: usize,
    pub total_pagefile: usize,
    pub available_pagefile: usize,
    pub total_virtual: usize,
    pub available_virtual: usize,
}

const _: () = assert!(
    size_of::<LegacyMemoryStatus>() == 8 + 6 * size_of::<usize>()
        && core::mem::offset_of!(LegacyMemoryStatus, total_physical) == 8
        && core::mem::offset_of!(LegacyMemoryStatus, available_virtual) == 8 + 5 * size_of::<usize>()
);

/// MEMORYSTATUSEX.
#[repr(C)]
pub struct MemoryStatus {
    pub size: u32,
    pub load: u32,
    pub total_physical: u64,
    pub available_physical: u64,
    pub total_pagefile: u64,
    pub available_pagefile: u64,
    pub total_virtual: u64,
    pub available_virtual: u64,
    pub available_extended_virtual: u64,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(
    size_of::<FileTime>() == 8
        && size_of::<ProcessEntry>() == 568
        && core::mem::offset_of!(ProcessEntry, heap) == 16
        && core::mem::offset_of!(ProcessEntry, image) == 44
        && size_of::<ProcessMemory>() == 72
        && size_of::<MemoryStatus>() == 64
);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(
    size_of::<FileTime>() == 8
        && size_of::<ProcessEntry>() == 556
        && core::mem::offset_of!(ProcessEntry, heap) == 12
        && core::mem::offset_of!(ProcessEntry, image) == 36
        && size_of::<ProcessMemory>() == 40
        && size_of::<MemoryStatus>() == 64
);
/// DLGPROC.
pub type DialogProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;
/// WNDPROC.
pub type HookProc = unsafe extern "system" fn(i32, usize, isize) -> isize;
pub type WindowProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;
#[repr(C)]
pub struct ComboBoxInfo {
    pub size: u32,
    pub item: Rect,
    pub button: Rect,
    pub state: u32,
    pub combo: Handle,
    pub edit: Handle,
    pub list: Handle,
}
/// TIMERPROC.
pub type TimerProc = unsafe extern "system" fn(Handle, u32, usize, u32);

/// POINT.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// MINMAXINFO.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MinMaxInfo {
    pub reserved: Point,
    pub maximum_size: Point,
    pub maximum_position: Point,
    pub minimum_track_size: Point,
    pub maximum_track_size: Point,
}
const _: () = assert!(
    size_of::<MinMaxInfo>() == 40
        && core::mem::offset_of!(MinMaxInfo, minimum_track_size) == 24
        && core::mem::offset_of!(MinMaxInfo, maximum_track_size) == 32
);

/// MEASUREITEMSTRUCT (owner-drawn menus/controls).
#[repr(C)]
pub struct MeasureItem {
    pub control_type: u32,
    pub control_id: u32,
    pub item_id: u32,
    pub width: u32,
    pub height: u32,
    pub data: usize,
}
/// DRAWITEMSTRUCT.
#[repr(C)]
pub struct DrawItem {
    pub control_type: u32,
    pub control_id: u32,
    pub item_id: u32,
    pub action: u32,
    pub state: u32,
    pub window: Handle,
    pub dc: Handle,
    pub rect: Rect,
    pub data: usize,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(
    size_of::<MeasureItem>() == 32
        && core::mem::offset_of!(MeasureItem, data) == 24
        && size_of::<DrawItem>() == 64
        && core::mem::offset_of!(DrawItem, window) == 24
        && core::mem::offset_of!(DrawItem, rect) == 40
        && core::mem::offset_of!(DrawItem, data) == 56
);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(
    size_of::<MeasureItem>() == 24
        && core::mem::offset_of!(MeasureItem, data) == 20
        && size_of::<DrawItem>() == 48
        && core::mem::offset_of!(DrawItem, window) == 20
        && core::mem::offset_of!(DrawItem, rect) == 28
        && core::mem::offset_of!(DrawItem, data) == 44
);
/// WNDCLASSEXW.
#[repr(C)]
pub struct WindowClass {
    pub size: u32,
    pub style: u32,
    pub procedure: Option<WindowProc>,
    pub class_extra: i32,
    pub window_extra: i32,
    pub instance: Handle,
    pub icon: Handle,
    pub cursor: Handle,
    pub background: Handle,
    pub menu_name: *const u16,
    pub class_name: *const u16,
    pub small_icon: Handle,
}

/// MSG.
#[repr(C)]
pub struct Message {
    pub window: Handle,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub point: Point,
}

impl Message {
    pub const fn new() -> Self {
        Self {
            window: core::ptr::null_mut(),
            message: 0,
            wparam: 0,
            lparam: 0,
            time: 0,
            point: Point { x: 0, y: 0 },
        }
    }
}

impl Default for Message {
    fn default() -> Self {
        Self::new()
    }
}

/// SYSTEMTIME.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SystemTime {
    pub year: u16,
    pub month: u16,
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub milliseconds: u16,
}

/// LOGFONTW.
#[repr(C)]
pub struct LogFont {
    pub height: i32,
    pub width: i32,
    pub escapement: i32,
    pub orientation: i32,
    pub weight: i32,
    pub italic: u8,
    pub underline: u8,
    pub strike_out: u8,
    pub charset: u8,
    pub out_precision: u8,
    pub clip_precision: u8,
    pub quality: u8,
    pub pitch_and_family: u8,
    pub face: [u16; 32],
}

/// TEXTMETRICW.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TextMetricW {
    pub height: i32,
    pub ascent: i32,
    pub descent: i32,
    pub internal_leading: i32,
    pub external_leading: i32,
    pub average_width: i32,
    pub max_width: i32,
    pub weight: i32,
    pub overhang: i32,
    pub aspect_x: i32,
    pub aspect_y: i32,
    pub first_char: u16,
    pub last_char: u16,
    pub default_char: u16,
    pub break_char: u16,
    pub italic: u8,
    pub underlined: u8,
    pub struck_out: u8,
    pub pitch_and_family: u8,
    pub charset: u8,
}
pub type FontEnumProcW =
    unsafe extern "system" fn(*const LogFont, *const TextMetricW, u32, isize) -> i32;
const _: () = {
    assert!(size_of::<TextMetricW>() == 60);
    assert!(core::mem::offset_of!(TextMetricW, first_char) == 44);
    assert!(core::mem::offset_of!(TextMetricW, charset) == 56);
    assert!(size_of::<LogFont>() == 92);
    assert!(core::mem::offset_of!(LogFont, face) == 28);
};

impl LogFont {
    /// A font of `height` (negative: the character height in pixels) and
    /// `weight` in the named face, with every other field at its default.
    pub const fn new(height: i32, weight: i32, face: &str) -> Self {
        let bytes = face.as_bytes();
        let mut units = [0u16; 32];
        let mut index = 0;
        while index < bytes.len() && index < 31 {
            units[index] = bytes[index] as u16;
            index += 1;
        }
        Self {
            height,
            width: 0,
            escapement: 0,
            orientation: 0,
            weight,
            italic: 0,
            underline: 0,
            strike_out: 0,
            charset: 1,
            out_precision: 0,
            clip_precision: 0,
            quality: 0,
            pitch_and_family: 0,
            face: units,
        }
    }
}

/// SYSTEM_INFO. The first two words overlay dwOemId.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemInfo {
    pub architecture: u16,
    pub reserved: u16,
    pub page_size: u32,
    pub minimum_address: usize,
    pub maximum_address: usize,
    pub active_mask: usize,
    pub processors: u32,
    pub processor_type: u32,
    pub allocation_granularity: u32,
    pub level: u16,
    pub revision: u16,
}

/// Opaque SLIST_HEADER storage.
#[repr(C)]
#[cfg_attr(target_pointer_width = "64", repr(align(16)))]
#[cfg_attr(target_pointer_width = "32", repr(align(8)))]
pub struct SListHeader {
    pub words: [usize; 2],
}

const _: () = {
    let width = size_of::<usize>();
    assert!(size_of::<SystemInfo>() == 24 + 3 * width);
    assert!(align_of::<SystemInfo>() == width);
    assert!(core::mem::offset_of!(SystemInfo, active_mask) == 8 + 2 * width);
    assert!(core::mem::offset_of!(SystemInfo, revision) == 22 + 3 * width);
    assert!(size_of::<SListHeader>() == 2 * width && align_of::<SListHeader>() == 2 * width);
    assert!(size_of::<StartupInfoA>() == size_of::<StartupInfo>());
    assert!(core::mem::offset_of!(StartupInfoA, flags) == 28 + 4 * width);
};

pub type StartupInfoA = StartupInfoRecord<u8>;
pub type StartupInfo = StartupInfoRecord<u16>;

/// Shared layout of STARTUPINFOA and STARTUPINFOW.
#[repr(C)]
pub struct StartupInfoRecord<T> {
    pub size: u32,
    pub reserved: *mut T,
    pub desktop: *mut T,
    pub title: *mut T,
    pub x: u32,
    pub y: u32,
    pub x_size: u32,
    pub y_size: u32,
    pub x_count_chars: u32,
    pub y_count_chars: u32,
    pub fill_attribute: u32,
    pub flags: u32,
    pub show_window: u16,
    pub reserved2_size: u16,
    pub reserved2: *mut u8,
    pub standard_input: Handle,
    pub standard_output: Handle,
    pub standard_error: Handle,
}

impl<T> StartupInfoRecord<T> {
    pub const fn new() -> Self {
        let null = core::ptr::null_mut();
        Self {
            size: size_of::<Self>() as u32,
            reserved: null,
            desktop: null,
            title: null,
            x: 0,
            y: 0,
            x_size: 0,
            y_size: 0,
            x_count_chars: 0,
            y_count_chars: 0,
            fill_attribute: 0,
            flags: 0,
            show_window: 0,
            reserved2_size: 0,
            reserved2: core::ptr::null_mut(),
            standard_input: core::ptr::null_mut(),
            standard_output: core::ptr::null_mut(),
            standard_error: core::ptr::null_mut(),
        }
    }
}

impl<T> Default for StartupInfoRecord<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// PROCESS_INFORMATION.
#[repr(C)]
pub struct ProcessInformation {
    pub process: Handle,
    pub thread: Handle,
    pub process_id: u32,
    pub thread_id: u32,
}

impl ProcessInformation {
    pub const fn new() -> Self {
        Self {
            process: core::ptr::null_mut(),
            thread: core::ptr::null_mut(),
            process_id: 0,
            thread_id: 0,
        }
    }
}

impl Default for ProcessInformation {
    fn default() -> Self {
        Self::new()
    }
}

// The x64 layouts the system DLLs read.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(
    size_of::<WindowClass>() == 80
        && size_of::<Message>() == 48
        && core::mem::offset_of!(Message, wparam) == 16
        && core::mem::offset_of!(Message, point) == 36
        && size_of::<LogFont>() == 92
        && size_of::<StartupInfo>() == 104
        && size_of::<ProcessInformation>() == 24
        && size_of::<SystemTime>() == 16
);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(
    size_of::<WindowClass>() == 48
        && size_of::<Message>() == 28
        && core::mem::offset_of!(Message, wparam) == 8
        && core::mem::offset_of!(Message, point) == 20
        && size_of::<LogFont>() == 92
        && size_of::<StartupInfo>() == 68
        && size_of::<ProcessInformation>() == 16
        && size_of::<SystemTime>() == 16
);

/// SIZE.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Size {
    pub width: i32,
    pub height: i32,
}

/// RECT.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// PAINTSTRUCT.
#[repr(C)]
pub struct PaintStruct {
    pub dc: Handle,
    pub erase: i32,
    pub paint: Rect,
    pub restore: i32,
    pub incremental: i32,
    pub reserved: [u8; 32],
}

impl PaintStruct {
    pub const fn new() -> Self {
        Self {
            dc: core::ptr::null_mut(),
            erase: 0,
            paint: Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            restore: 0,
            incremental: 0,
            reserved: [0; 32],
        }
    }
}

impl Default for PaintStruct {
    fn default() -> Self {
        Self::new()
    }
}

/// BITMAPINFOHEADER. With BI_RGB and 32 bits per pixel it is the whole
/// BITMAPINFO: such a DIB has no color table.
#[repr(C)]
pub struct BitmapInfoHeader {
    pub size: u32,
    pub width: i32,
    pub height: i32,
    pub planes: u16,
    pub bit_count: u16,
    pub compression: u32,
    pub size_image: u32,
    pub x_pixels_per_meter: i32,
    pub y_pixels_per_meter: i32,
    pub colors_used: u32,
    pub colors_important: u32,
}

impl BitmapInfoHeader {
    /// A 32bpp BI_RGB DIB of `width` x `height` pixels whose rows run from
    /// the top down.
    pub const fn top_down_32(width: i32, height: i32) -> Self {
        Self {
            size: size_of::<Self>() as u32,
            width,
            height: -height,
            planes: 1,
            bit_count: 32,
            compression: crate::BI_RGB,
            size_image: 0,
            x_pixels_per_meter: 0,
            y_pixels_per_meter: 0,
            colors_used: 0,
            colors_important: 0,
        }
    }
}

/// PALETTEENTRY.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PaletteEntry {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub flags: u8,
}

/// LOGPALETTE includes the first entry of the variable-sized array.
#[repr(C)]
pub struct LogPalette {
    pub version: u16,
    pub count: u16,
    pub entries: [PaletteEntry; 1],
}
const _: () = {
    assert!(size_of::<PaletteEntry>() == 4);
    assert!(size_of::<LogPalette>() == 8);
    assert!(core::mem::offset_of!(LogPalette, entries) == 4);
};

/// RGBQUAD.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RgbQuad {
    pub blue: u8,
    pub green: u8,
    pub red: u8,
    pub reserved: u8,
}

/// BITMAP.
#[repr(C)]
#[derive(Default)]
pub struct Bitmap {
    pub kind: i32,
    pub width: i32,
    pub height: i32,
    pub width_bytes: i32,
    pub planes: u16,
    pub bits_pixel: u16,
    pub bits: *mut c_void,
}

/// TRACKMOUSEEVENT.
#[repr(C)]
#[derive(Default)]
pub struct MouseTracking {
    pub size: u32,
    pub flags: u32,
    pub window: Handle,
    pub hover_time: u32,
}
/// FLASHWINFO.
#[repr(C)]
#[derive(Default)]
pub struct FlashWindowInfo {
    pub size: u32,
    pub window: Handle,
    pub flags: u32,
    pub count: u32,
    pub timeout: u32,
}
const _: () = {
    let wide = size_of::<Handle>() == 8;
    assert!(size_of::<MouseTracking>() == if wide { 24 } else { 16 });
    assert!(core::mem::offset_of!(MouseTracking, window) == 8);
    assert!(size_of::<FlashWindowInfo>() == if wide { 32 } else { 20 });
    assert!(core::mem::offset_of!(FlashWindowInfo, flags) == if wide { 16 } else { 8 });
};

/// ICONINFO.
#[repr(C)]
#[derive(Default)]
pub struct IconInfo {
    pub icon: i32,
    pub x_hotspot: u32,
    pub y_hotspot: u32,
    pub mask: Handle,
    pub color: Handle,
}
const _: () = {
    assert!(size_of::<BitmapInfoHeader>() == 40);
    assert!(size_of::<RgbQuad>() == 4);
    let wide = size_of::<Handle>() == 8;
    assert!(size_of::<Bitmap>() == if wide { 32 } else { 24 });
    assert!(core::mem::offset_of!(Bitmap, bits) == if wide { 24 } else { 20 });
    assert!(size_of::<IconInfo>() == if wide { 32 } else { 20 });
    assert!(core::mem::offset_of!(IconInfo, mask) == if wide { 16 } else { 12 });
};

/// RTL_OSVERSIONINFOW.
#[repr(C)]
pub struct OsVersionInfo {
    pub size: u32,
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    pub platform: u32,
    pub service_pack: [u16; 128],
}

impl OsVersionInfo {
    pub const fn new() -> Self {
        Self {
            size: size_of::<Self>() as u32,
            major: 0,
            minor: 0,
            build: 0,
            platform: 0,
            service_pack: [0; 128],
        }
    }
}

impl Default for OsVersionInfo {
    fn default() -> Self {
        Self::new()
    }
}

/// OSVERSIONINFOA.
#[repr(C)]
pub struct OsVersionInfoA {
    pub size: u32,
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    pub platform: u32,
    pub service_pack: [u8; 128],
}

/// RTL_OSVERSIONINFOEXW, also OSVERSIONINFOEXW.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OsVersionInfoEx {
    pub size: u32,
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    pub platform: u32,
    pub service_pack: [u16; 128],
    pub service_pack_major: u16,
    pub service_pack_minor: u16,
    pub suite_mask: u16,
    pub product_type: u8,
    pub reserved: u8,
}

/// OSVERSIONINFOEXA.
#[repr(C)]
pub struct OsVersionInfoExA {
    pub size: u32,
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    pub platform: u32,
    pub service_pack: [u8; 128],
    pub service_pack_major: u16,
    pub service_pack_minor: u16,
    pub suite_mask: u16,
    pub product_type: u8,
    pub reserved: u8,
}

const _: () = assert!(
    size_of::<OsVersionInfo>() == 276
        && size_of::<OsVersionInfoA>() == 148
        && size_of::<OsVersionInfoEx>() == 284
        && core::mem::offset_of!(OsVersionInfoEx, service_pack_major) == 276
        && core::mem::offset_of!(OsVersionInfoEx, suite_mask) == 280
        && core::mem::offset_of!(OsVersionInfoEx, product_type) == 282
        && size_of::<OsVersionInfoExA>() == 156
        && core::mem::offset_of!(OsVersionInfoExA, service_pack_major) == 148
        && core::mem::offset_of!(OsVersionInfoExA, product_type) == 154
);

/// VerifyVersionInfo type mask bits and VerSetConditionMask conditions.
pub const VER_MINORVERSION: u32 = 0x0000_0001;
pub const VER_MAJORVERSION: u32 = 0x0000_0002;
pub const VER_BUILDNUMBER: u32 = 0x0000_0004;
pub const VER_PLATFORMID: u32 = 0x0000_0008;
pub const VER_SERVICEPACKMINOR: u32 = 0x0000_0010;
pub const VER_SERVICEPACKMAJOR: u32 = 0x0000_0020;
pub const VER_SUITENAME: u32 = 0x0000_0040;
pub const VER_PRODUCT_TYPE: u32 = 0x0000_0080;
pub const VER_EQUAL: u8 = 1;
pub const VER_GREATER: u8 = 2;
pub const VER_GREATER_EQUAL: u8 = 3;
pub const VER_LESS: u8 = 4;
pub const VER_LESS_EQUAL: u8 = 5;
pub const VER_AND: u8 = 6;
pub const VER_OR: u8 = 7;

/// COLORREF from its components.
pub const fn rgb(red: u8, green: u8, blue: u8) -> u32 {
    red as u32 | (green as u32) << 8 | (blue as u32) << 16
}

/// RTL_CRITICAL_SECTION, AMD64 public WDK layout. State is opaque to callers.
#[repr(C)]
pub struct CriticalSection {
    pub debug_info: usize,
    pub lock_count: i32,
    pub recursion_count: i32,
    pub owning_thread: usize,
    pub lock_semaphore: usize,
    pub spin_count: usize,
}
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(core::mem::size_of::<CriticalSection>() == 24);
    assert!(core::mem::offset_of!(CriticalSection, lock_count) == 4);
    assert!(core::mem::offset_of!(CriticalSection, owning_thread) == 12);
    assert!(core::mem::offset_of!(CriticalSection, spin_count) == 20);
    assert!(core::mem::size_of::<SrwLock>() == 4);
};
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(core::mem::size_of::<CriticalSection>() == 40);
    assert!(core::mem::align_of::<CriticalSection>() == 8);
    assert!(core::mem::offset_of!(CriticalSection, lock_count) == 8);
    assert!(core::mem::offset_of!(CriticalSection, owning_thread) == 16);
    assert!(core::mem::offset_of!(CriticalSection, spin_count) == 32);
};
/// RTL_SRWLOCK, one pointer-sized word.
#[repr(C)]
pub struct SrwLock {
    pub ptr: usize,
}
#[cfg(target_pointer_width = "64")]
const _: () =
    assert!(core::mem::size_of::<SrwLock>() == 8 && core::mem::align_of::<SrwLock>() == 8);

/// MEMORY_BASIC_INFORMATION; PartitionId exists only in the 64-bit SDK.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MemoryBasicInformation {
    pub base_address: *mut c_void,
    pub allocation_base: *mut c_void,
    pub allocation_protect: u32,
    #[cfg(target_pointer_width = "64")]
    pub partition_id: u16,
    #[cfg(target_pointer_width = "64")]
    pub reserved: u16,
    pub region_size: usize,
    pub state: u32,
    pub protect: u32,
    pub kind: u32,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(
    size_of::<MemoryBasicInformation>() == 28
        && core::mem::offset_of!(MemoryBasicInformation, region_size) == 12
        && core::mem::offset_of!(MemoryBasicInformation, kind) == 24
);
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<MemoryBasicInformation>() == 48);
    assert!(core::mem::offset_of!(MemoryBasicInformation, region_size) == 24);
    assert!(core::mem::offset_of!(MemoryBasicInformation, kind) == 40);
};

/// MENUITEMINFOW, including the bitmap member added in Windows 2000.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MenuItemInfo {
    pub size: u32,
    pub mask: u32,
    pub kind: u32,
    pub state: u32,
    pub id: u32,
    pub submenu: Handle,
    pub checked: Handle,
    pub unchecked: Handle,
    pub data: usize,
    pub text: *mut u16,
    pub count: u32,
    pub bitmap: Handle,
}
const _: () = {
    use core::mem::offset_of;
    assert!(align_of::<MenuItemInfo>() == size_of::<usize>());
    if cfg!(target_pointer_width = "64") {
        assert!(size_of::<MenuItemInfo>() == 80);
        assert!(offset_of!(MenuItemInfo, submenu) == 24);
        assert!(offset_of!(MenuItemInfo, text) == 56);
        assert!(offset_of!(MenuItemInfo, bitmap) == 72);
    } else {
        assert!(size_of::<MenuItemInfo>() == 48);
        assert!(offset_of!(MenuItemInfo, submenu) == 20);
        assert!(offset_of!(MenuItemInfo, text) == 36);
        assert!(offset_of!(MenuItemInfo, bitmap) == 44);
    }
};

/// MONITORINFO and the two MONITORINFOEX layouts.
#[repr(C)]
#[derive(Default)]
pub struct MonitorInfo {
    pub size: u32,
    pub monitor: Rect,
    pub work: Rect,
    pub flags: u32,
}
#[repr(C)]
#[derive(Default)]
pub struct MonitorInfoExA {
    pub info: MonitorInfo,
    pub device: [u8; 32],
}
#[repr(C)]
#[derive(Default)]
pub struct MonitorInfoExW {
    pub info: MonitorInfo,
    pub device: [u16; 32],
}

/// WNDCLASSW. The extended form is WindowClass.
#[repr(C)]
#[derive(Default)]
pub struct WndClassW {
    pub style: u32,
    pub procedure: Option<WindowProc>,
    pub class_extra: i32,
    pub window_extra: i32,
    pub instance: Handle,
    pub icon: Handle,
    pub cursor: Handle,
    pub background: Handle,
    pub menu_name: *const u16,
    pub class_name: *const u16,
}

const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<MonitorInfo>() == 40);
    assert!(offset_of!(MonitorInfo, flags) == 36);
    assert!(size_of::<MonitorInfoExA>() == 72);
    assert!(size_of::<MonitorInfoExW>() == 104);
    assert!(offset_of!(MonitorInfoExW, device) == 40);
    assert!(
        size_of::<WndClassW>()
            == if cfg!(target_pointer_width = "64") {
                72
            } else {
                40
            }
    );
    assert!(offset_of!(WndClassW, class_name) == size_of::<WndClassW>() - size_of::<Handle>());
};

/// LOGBRUSH.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LogBrush {
    pub style: u32,
    pub color: u32,
    pub hatch: usize,
}
const _: () = {
    assert!(core::mem::size_of::<LogBrush>() == 8 + core::mem::size_of::<usize>());
    assert!(core::mem::offset_of!(LogBrush, hatch) == 8);
};

/// MSGBOXPARAMSW.
#[repr(C)]
#[derive(Default)]
pub struct MsgBoxParamsW {
    pub size: u32,
    pub owner: Handle,
    pub instance: Handle,
    pub text: *const u16,
    pub caption: *const u16,
    pub style: u32,
    pub icon: *const u16,
    pub context: usize,
    pub callback: Option<unsafe extern "system" fn(*mut HelpInfo)>,
    pub language: u32,
}

/// HELPINFO.
#[repr(C)]
pub struct HelpInfo {
    pub size: u32,
    pub context_type: i32,
    pub control_id: i32,
    pub item: Handle,
    pub context: usize,
    pub mouse: Point,
}

const _: () = {
    use core::mem::{offset_of, size_of};
    let x64 = size_of::<Handle>() == 8;
    assert!(size_of::<MsgBoxParamsW>() == if x64 { 80 } else { 40 });
    assert!(offset_of!(MsgBoxParamsW, style) == if x64 { 40 } else { 20 });
    assert!(offset_of!(MsgBoxParamsW, language) == if x64 { 72 } else { 36 });
    assert!(size_of::<HelpInfo>() == if x64 { 40 } else { 28 });
    assert!(offset_of!(HelpInfo, mouse) == if x64 { 32 } else { 20 });
};
