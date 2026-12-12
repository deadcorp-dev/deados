//! Shell lightweight utility providers. These APIs interpret DOS paths as
//! text. Filesystem queries go through the shared Win32 file provider.
mod path;
mod strings;
mod url;

const MAX_PATH: usize = 260;

/// A caller-owned terminated string that fits the legacy path buffers.
unsafe fn wide_path<'a>(input: *const u16) -> Option<&'a [u16]> {
    unsafe { crate::process::units(input, MAX_PATH - 1) }
}

/// An ANSI path is processed bytewise for the single-byte ANSI profile.
unsafe fn bytes<'a>(input: *const u8, capacity: usize) -> Option<&'a [u8]> {
    if input.is_null() {
        return None;
    }
    let length = (0..capacity).find(|&at| unsafe { input.add(at).read() } == 0)?;
    Some(unsafe { core::slice::from_raw_parts(input, length) })
}
