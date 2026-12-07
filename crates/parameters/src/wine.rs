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
const ALIGNMENT: usize = 8;
const DIRECTORY_CAPACITY: usize = 260 * size_of::<u16>();
const _: () = {
    assert!(HEADER_SIZE == 0x410);
    assert!(offset_of!(Parameters, environment) == 0x80);
    assert!(offset_of!(Parameters, environment_size) == 0x3f0);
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
}
fn aligned(length: usize) -> Result<usize, Error> {
    length.checked_add(ALIGNMENT - 1).map(|v| v & !(ALIGNMENT - 1))
        .ok_or(Error("parameter allocation overflow"))
}
impl<'a> Plan<'a> {
    pub fn new(input: Input<'a>) -> Result<Self, Error> {
        if input.directory.is_empty() || input.directory.last() != Some(&92)
            || input.directory.len() >= 260 {
            return Err(Error("current directory must fit MAX_PATH and end in a separator"));
        }
        if input.environment.len() < 2 || !input.environment.ends_with(&[0, 0])
            || input.environment[..input.environment.len()-1].windows(2).any(|p| p == [0, 0]) {
            return Err(Error("environment must contain one final double NUL"));
        }
        let mut slots = [Slot::default(); 7];
        let mut cursor = HEADER_SIZE;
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
            cursor = cursor.checked_add(aligned(capacity)?).ok_or(Error("parameter allocation overflow"))?;
        }
        let parameters = u32::try_from(cursor).map_err(|_| Error("ULONG allocation overflow"))?;
        let environment = aligned(input.environment.len().checked_mul(2).ok_or(Error("environment overflow"))?)?;
        let total = cursor.checked_add(environment).ok_or(Error("parameter allocation overflow"))?;
        Ok(Self { input, slots, parameters, environment, total })
    }
    pub const fn storage_bytes(self) -> usize { self.total }
    pub const fn parameter_bytes(self) -> u32 { self.parameters }
    pub fn admit(self, capacity: usize, base: u64) -> Result<(), Error> {
        if capacity < self.total || base == 0 || base % ALIGNMENT as u64 != 0
            || base.checked_add(self.total as u64).is_none_or(|end| end > 1 << 47) {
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
        for ((text, slot), field) in self.input.strings().into_iter().zip(self.slots).zip(FIELDS) {
            out[field..field+2].copy_from_slice(&slot.length.to_le_bytes());
            out[field+2..field+4].copy_from_slice(&slot.capacity.to_le_bytes());
            put_pointer(out, field + offset_of!(UnicodeString, buffer), base + slot.offset as u64);
            encode(&mut out[slot.offset..slot.offset+usize::from(slot.length)], text);
        }
        put_pointer(out, offset_of!(Parameters, environment), base + u64::from(self.parameters));
        put_pointer(out, offset_of!(Parameters, environment_size), self.environment as u64);
        encode(&mut out[self.parameters as usize..], self.input.environment);
        Ok(())
    }
}
fn put_pointer(out: &mut [u8], field: usize, value: u64) {
    out[field..field+8].copy_from_slice(&value.to_le_bytes());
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
    fn invalid_ranges_leave_the_callers_buffer_unchanged() {
        let plan=Plan::new(input()).unwrap(); let mut out=[0xa5;2048];
        for base in [0,3,u64::MAX-7,(1<<47)-8] {
            assert!(plan.build(&mut out,base).is_err()); assert!(out.iter().all(|v|*v==0xa5));
        }
        assert!(plan.build(&mut out[..8],0x10000).is_err());
        assert!(Plan::new(Input { environment:&[65,0,0,66,0,0],..input() }).is_err());
    }
}
