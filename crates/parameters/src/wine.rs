// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from Wine dlls/ntdll/env.c and include/winternl.h at
// 4e9b98f157d13c5a8c86a0eeaf239e1f25553018.
// Copyright 1996, 1998 Alexandre Julliard; Copyright 2003 Eric Pouech.
// Copyright (C) the Wine project (NT declarations).
// Rust adaptation Copyright (c) 2026 Patrik Nilsson.
// This copy elects GPL-3.0-or-later under LGPL-2.1 section 3.
// See LICENSE and licenses/wine/NOTICE.md for changes and original licensing.

//! Explicit-input adaptation of Wine's normalized process-parameter allocation.
//! The caller supplies storage; heap allocation, inheritance and directory
//! handles are outside this adapter. No native capture can be imported.
use core::{fmt, mem::{offset_of, size_of}};

#[repr(C)]
struct UnicodeString { length: u16, maximum: u16, buffer: u64 }
#[repr(C)]
struct Directory { path: UnicodeString, handle: u64 }
#[repr(C)]
struct DriveDirectory { flags: u16, length: u16, timestamp: u32, path: UnicodeString }
/// Wine's published AMD64 declaration, using fixed-width pointer slots.
#[repr(C)]
struct Parameters {
    allocation: u32, size: u32, flags: u32, debug_flags: u32,
    console: u64, console_flags: u32,
    input: u64, output: u64, error: u64,
    current: Directory, dll: UnicodeString, image: UnicodeString,
    command: UnicodeString, environment: u64,
    window: [u32; 9], title: UnicodeString, desktop: UnicodeString,
    shell: UnicodeString, runtime: UnicodeString,
    drives: [DriveDirectory; 32], environment_size: u64,
    environment_version: u64, package: u64, group: u32, loader_threads: u32,
}
pub const HEADER_SIZE: usize = size_of::<Parameters>();
const FIELDS: [usize; 7] = [
    offset_of!(Parameters, current), offset_of!(Parameters, dll),
    offset_of!(Parameters, image), offset_of!(Parameters, command),
    offset_of!(Parameters, title), offset_of!(Parameters, desktop),
    offset_of!(Parameters, shell),
];
/// Wine's explicit RTL_USER_PROCESS_PARAMETERS32 declaration. All pointer
/// fields are fixed-width and independent of the Rust compilation target.
#[repr(C)]
struct UnicodeString32 { length: u16, maximum: u16, buffer: u32 }
#[repr(C)]
struct Directory32 { path: UnicodeString32, handle: u32 }
#[repr(C)]
struct DriveDirectory32 { flags: u16, length: u16, timestamp: u32, path: UnicodeString32 }
#[repr(C)]
struct Parameters32 {
    allocation: u32, size: u32, flags: u32, debug_flags: u32,
    console: u32, console_flags: u32,
    input: u32, output: u32, error: u32,
    current: Directory32, dll: UnicodeString32, image: UnicodeString32,
    command: UnicodeString32, environment: u32,
    window: [u32; 9], title: UnicodeString32, desktop: UnicodeString32,
    shell: UnicodeString32, runtime: UnicodeString32,
    drives: [DriveDirectory32; 32], environment_size: u32,
    environment_version: u32, package: u32, group: u32, loader_threads: u32,
}
pub const HEADER_SIZE32: usize = size_of::<Parameters32>();
const FIELDS32: [usize; 7] = [
    offset_of!(Parameters32, current), offset_of!(Parameters32, dll),
    offset_of!(Parameters32, image), offset_of!(Parameters32, command),
    offset_of!(Parameters32, title), offset_of!(Parameters32, desktop),
    offset_of!(Parameters32, shell),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerWidth {
    Bits32,
    Bits64,
}
impl PointerWidth {
    pub const fn bytes(self) -> usize {
        match self { Self::Bits32 => 4, Self::Bits64 => 8 }
    }
    pub const fn header_size(self) -> usize {
        match self { Self::Bits32 => HEADER_SIZE32, Self::Bits64 => HEADER_SIZE }
    }
    fn fields(self) -> [usize; 7] {
        match self { Self::Bits32 => FIELDS32, Self::Bits64 => FIELDS }
    }
    pub const fn standard_offsets(self) -> [usize; 3] {
        match self {
            Self::Bits32 => [offset_of!(Parameters32, input), offset_of!(Parameters32, output), offset_of!(Parameters32, error)],
            Self::Bits64 => [offset_of!(Parameters, input), offset_of!(Parameters, output), offset_of!(Parameters, error)],
        }
    }
    pub const fn window_flags_offset(self) -> usize {
        let start = match self {
            Self::Bits32 => offset_of!(Parameters32, window),
            Self::Bits64 => offset_of!(Parameters, window),
        };
        start + 7 * 4
    }
    pub fn current_directory_offset(self) -> usize {
        self.fields()[0]
    }
    pub fn buffer_offset(self) -> usize {
        match self {
            Self::Bits32 => offset_of!(UnicodeString32, buffer),
            Self::Bits64 => offset_of!(UnicodeString, buffer),
        }
    }
    pub fn environment_fields(self) -> (usize, usize) {
        match self {
            Self::Bits32 => (offset_of!(Parameters32, environment), offset_of!(Parameters32, environment_size)),
            Self::Bits64 => (offset_of!(Parameters, environment), offset_of!(Parameters, environment_size)),
        }
    }
    fn address_end(self) -> u64 {
        match self { Self::Bits32 => 1 << 32, Self::Bits64 => 1 << 47 }
    }
}
const DIRECTORY_CAPACITY: usize = 260 * size_of::<u16>();
const _: () = {
    assert!(HEADER_SIZE == 0x410);
    assert!(offset_of!(Parameters, environment) == 0x80);
    assert!(offset_of!(Parameters, environment_size) == 0x3f0);
    assert!(size_of::<UnicodeString32>() == 8);
    assert!(offset_of!(UnicodeString32, buffer) == 4);
    assert!(size_of::<Directory32>() == 12);
    assert!(size_of::<DriveDirectory32>() == 16);
    assert!(PointerWidth::Bits32.standard_offsets()[0] == 0x18);
    assert!(PointerWidth::Bits32.standard_offsets()[2] == 0x20);
    assert!(PointerWidth::Bits64.standard_offsets()[0] == 0x20);
    assert!(PointerWidth::Bits64.standard_offsets()[2] == 0x30);
    assert!(PointerWidth::Bits32.window_flags_offset() == 0x68);
    assert!(PointerWidth::Bits64.window_flags_offset() == 0xa4);
    assert!(HEADER_SIZE32 == 0x2a4);
    assert!(offset_of!(Parameters32, current) == 0x24);
    assert!(offset_of!(Parameters32, image) == 0x38);
    assert!(offset_of!(Parameters32, command) == 0x40);
    assert!(offset_of!(Parameters32, environment) == 0x48);
    assert!(offset_of!(Parameters32, environment_size) == 0x290);
    assert!(offset_of!(Parameters, flags) == offset_of!(Parameters32, flags));
    assert!(offset_of!(Parameters, allocation) == offset_of!(Parameters32, allocation));
    assert!(offset_of!(Parameters, size) == offset_of!(Parameters32, size));
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Error(&'static str);
impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { out.write_str(self.0) }
}
impl core::error::Error for Error {}

#[derive(Clone, Copy, Debug)]
pub struct Input<'a> {
    pub directory: &'a [u16], pub dll_path: &'a [u16],
    pub image_path: &'a [u16], pub command_line: &'a [u16],
    pub window_title: &'a [u16], pub desktop: &'a [u16],
    pub shell: &'a [u16], pub environment: &'a [u16],
}
impl<'a> Input<'a> {
    fn strings(self) -> [&'a [u16]; 7] {
        [self.directory, self.dll_path, self.image_path, self.command_line,
         self.window_title, self.desktop, self.shell]
    }
}
#[derive(Clone, Copy, Debug, Default)]
struct Slot { offset: usize, length: u16, capacity: u16 }
#[derive(Clone, Copy, Debug)]
pub struct Plan<'a> {
    input: Input<'a>, slots: [Slot; 7], parameters: u32,
    environment: usize, total: usize,
    width: PointerWidth,
}
fn aligned(length: usize, width: PointerWidth) -> Result<usize, Error> {
    let alignment = width.bytes();
    length.checked_add(alignment - 1).map(|v| v & !(alignment - 1))
        .ok_or(Error("parameter allocation overflow"))
}
impl<'a> Plan<'a> {
    pub fn new(input: Input<'a>) -> Result<Self, Error> {
        Self::new_for_width(input, PointerWidth::Bits64)
    }
    pub fn new_for_width(input: Input<'a>, width: PointerWidth) -> Result<Self, Error> {
        if input.directory.is_empty() || input.directory.last() != Some(&92)
            || input.directory.len() >= 260 {
            return Err(Error("current directory must fit MAX_PATH and end in a separator"));
        }
        if input.environment.len() < 2 || !input.environment.ends_with(&[0, 0])
            || input.environment[..input.environment.len()-1].windows(2).any(|p| p == [0, 0]) {
            return Err(Error("environment must contain one final double NUL"));
        }
        let mut slots = [Slot::default(); 7];
        let mut cursor = width.header_size();
        // Wine alloc_process_params / append_unicode_string: the published
        // header, independently aligned descriptor capacities, then environment.
        for (index, text) in input.strings().into_iter().enumerate() {
            if text.contains(&0) { return Err(Error("startup string contains NUL")); }
            let length = text.len().checked_mul(2).ok_or(Error("string length overflow"))?;
            let capacity = if index == 0 { DIRECTORY_CAPACITY }
                           else { length.checked_add(2).ok_or(Error("string length overflow"))? };
            slots[index] = Slot {
                offset: cursor,
                length: u16::try_from(length).map_err(|_| Error("UNICODE_STRING length overflow"))?,
                capacity: u16::try_from(capacity).map_err(|_| Error("UNICODE_STRING capacity overflow"))?,
            };
            cursor = cursor.checked_add(aligned(capacity, width)?).ok_or(Error("parameter allocation overflow"))?;
        }
        let parameters = u32::try_from(cursor).map_err(|_| Error("ULONG allocation overflow"))?;
        let environment = aligned(input.environment.len().checked_mul(2).ok_or(Error("environment overflow"))?, width)?;
        let total = cursor.checked_add(environment).ok_or(Error("parameter allocation overflow"))?;
        Ok(Self { input, slots, parameters, environment, total, width })
    }
    pub const fn storage_bytes(self) -> usize { self.total }
    pub const fn parameter_bytes(self) -> u32 { self.parameters }
    pub fn admit(self, capacity: usize, base: u64) -> Result<(), Error> {
        if capacity < self.total || base == 0 || base % self.width.bytes() as u64 != 0
            || base.checked_add(self.total as u64).is_none_or(|end| end > self.width.address_end()) {
            Err(Error("invalid backing storage or normalized user range"))
        } else { Ok(()) }
    }
    /// Validate first; failure never partially publishes startup bytes.
    pub fn build(self, destination: &mut [u8], base: u64) -> Result<(), Error> {
        self.admit(destination.len(), base)?;
        let out = &mut destination[..self.total];
        out.fill(0);
        for field in [offset_of!(Parameters, allocation), offset_of!(Parameters, size)] {
            out[field..field+4].copy_from_slice(&self.parameters.to_le_bytes());
        }
        out[offset_of!(Parameters, flags)..offset_of!(Parameters, flags)+4]
            .copy_from_slice(&1u32.to_le_bytes());
        for ((text, slot), field) in self.input.strings().into_iter().zip(self.slots).zip(self.width.fields()) {
            out[field..field+2].copy_from_slice(&slot.length.to_le_bytes());
            out[field+2..field+4].copy_from_slice(&slot.capacity.to_le_bytes());
            put_pointer(out, field + self.width.buffer_offset(), base + slot.offset as u64, self.width);
            encode(&mut out[slot.offset..slot.offset+usize::from(slot.length)], text);
        }
        let (environment, environment_size) = self.width.environment_fields();
        put_pointer(out, environment, base + u64::from(self.parameters), self.width);
        put_pointer(out, environment_size, self.environment as u64, self.width);
        encode(&mut out[self.parameters as usize..], self.input.environment);
        Ok(())
    }
}
fn put_pointer(out: &mut [u8], field: usize, value: u64, width: PointerWidth) {
    // Admission verifies the complete allocation fits in the pointer range.
    let bytes = width.bytes();
    out[field..field+bytes].copy_from_slice(&value.to_le_bytes()[..bytes]);
}
fn encode(out: &mut [u8], text: &[u16]) {
    for (bytes, unit) in out.chunks_exact_mut(2).zip(text) { bytes.copy_from_slice(&unit.to_le_bytes()); }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input() -> Input<'static> {
        Input { directory: &[67,58,92], dll_path: &[], image_path: &[67,58,92,120],
            command_line: &[120,32,97], window_title: &[], desktop: &[], shell: &[],
            environment: &[65,61,66,0,0] }
    }
    #[test]
    fn public_wine_header_and_normalized_fields_describe_owned_strings() {
        let plan=Plan::new(input()).unwrap(); let mut out=[0xa5;2048];
        plan.build(&mut out,0x10000).unwrap();
        let word=|at|u64::from_le_bytes(out[at..at+8].try_into().unwrap());
        assert_eq!(HEADER_SIZE,0x410);
        assert_eq!(word(0x40),0x10410);
        assert_eq!(&out[0x410..0x418],&[67,0,58,0,92,0,0,0]);
        let command=(word(0x78)-0x10000) as usize;
        assert_eq!(&out[command..command+8],&[120,0,32,0,97,0,0,0]);
        let env=(word(0x80)-0x10000) as usize;
        assert_eq!(&out[env..env+10],&[65,0,61,0,66,0,0,0,0,0]);
        assert_eq!(word(0x3f0),16);
        assert!(out[plan.storage_bytes()..].iter().all(|v|*v==0xa5));
    }
    #[test]
    fn pe32_parameters_have_four_byte_pointers_and_transactional_range_checks() {
        let plan = Plan::new_for_width(input(), PointerWidth::Bits32).unwrap();
        let mut out = [0xa5; 2048];
        let base = 0x61002000;
        plan.build(&mut out, base).unwrap();
        let word = |at| u32::from_le_bytes(out[at..at+4].try_into().unwrap());
        assert_eq!(word(0), plan.parameter_bytes());
        assert_eq!(word(4), plan.parameter_bytes());
        assert_eq!(word(8), 1);
        assert_eq!(word(0x28), base as u32 + HEADER_SIZE32 as u32);
        assert_eq!(word(0x2c), 0); // CurrentDirectory.Handle, not a high pointer word.
        assert_eq!(word(0x3c) & 3, 0);
        let command = (word(0x44) - base as u32) as usize;
        assert_eq!(&out[command..command+8], &[120,0,32,0,97,0,0,0]);
        let env = (word(0x48) - base as u32) as usize;
        assert_eq!(env, plan.parameter_bytes() as usize);
        assert_eq!(word(0x290), 12);
        assert_eq!(&out[env..env+12], &[65,0,61,0,66,0,0,0,0,0,0,0]);
        assert!(out[plan.storage_bytes()..].iter().all(|v| *v == 0xa5));
        let before = out;
        for invalid in [0, 2, 0xffff_fffc, 1<<32, u64::MAX-3] {
            assert!(plan.build(&mut out, invalid).is_err());
            assert_eq!(out, before);
        }
        assert!(plan.build(&mut out[..plan.storage_bytes()-1], base).is_err());
        assert_eq!(out, before);
    }

    #[test]
    fn invalid_ranges_leave_the_callers_buffer_unchanged() {
        let plan=Plan::new(input()).unwrap(); let mut out=[0xa5;2048];
        for base in [0,3,u64::MAX-7,(1<<47)-8] {
            assert!(plan.build(&mut out,base).is_err()); assert!(out.iter().all(|v|*v==0xa5));
        }
        assert!(plan.build(&mut out[..8],0x10000).is_err());
        assert!(Plan::new(Input { environment:&[65,0,0,66,0,0],..input() }).is_err());
    }
}
