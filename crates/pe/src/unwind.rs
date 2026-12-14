//! Validated AMD64 version-1 and version-2 unwind metadata from the public
//! PE/x64 ABI. Version 2 adds UWOP_EPILOG slots that locate epilogues and
//! carry no stack operation; like Wine (dlls/ntdll/unwind.c), the unwinder
//! ignores them and still recognizes epilogues from their instructions.
//! This decoder owns no mappings, stack memory, registers or exception policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Malformed,
    Unsupported,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    pub begin: u32,
    pub end: u32,
    pub unwind: u32,
}
fn word(bytes: &[u8], at: usize) -> Result<u16, Error> {
    Ok(u16::from_le_bytes(
        bytes
            .get(at..at + 2)
            .ok_or(Error::Malformed)?
            .try_into()
            .unwrap(),
    ))
}
fn dword(bytes: &[u8], at: usize) -> Result<u32, Error> {
    Ok(u32::from_le_bytes(
        bytes
            .get(at..at + 4)
            .ok_or(Error::Malformed)?
            .try_into()
            .unwrap(),
    ))
}
impl Entry {
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let value = Self {
            begin: dword(bytes, 0)?,
            end: dword(bytes, 4)?,
            unwind: dword(bytes, 8)?,
        };
        if value.begin >= value.end || value.unwind & 3 != 0 {
            return Err(Error::Malformed);
        }
        Ok(value)
    }
}
pub fn find(table: &[u8], pc: u32) -> Result<Option<(usize, Entry)>, Error> {
    if table.len() % 12 != 0 {
        return Err(Error::Malformed);
    }
    let mut previous_end = 0;
    for bytes in table.chunks_exact(12) {
        let entry = Entry::parse(bytes)?;
        if entry.begin < previous_end {
            return Err(Error::Malformed);
        }
        previous_end = entry.end;
    }
    find_mapped(table, pc)
}

/// Search a loaded image's sorted .pdata using its half-open ranges.
/// Only decode unwind metadata for a matching range. Dynamic registration
/// still uses find() to validate the entire table before admitting it.
pub fn find_mapped(table: &[u8], pc: u32) -> Result<Option<(usize, Entry)>, Error> {
    if table.len() % 12 != 0 {
        return Err(Error::Malformed);
    }
    let (mut low, mut high) = (0, table.len() / 12);
    while low < high {
        let middle = low + (high - low) / 2;
        let bytes = &table[middle * 12..middle * 12 + 12];
        if pc < dword(bytes, 0)? {
            high = middle;
        } else if pc >= dword(bytes, 4)? {
            low = middle + 1;
        } else {
            return Ok(Some((middle, Entry::parse(bytes)?)));
        }
    }
    Ok(None)
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    Push(u8),
    Allocate(u32),
    SetFrame,
    Save { register: u8, offset: u32 },
    SaveFar { register: u8, offset: u32 },
    SaveXmm { register: u8, offset: u32 },
    MachineFrame { error_code: bool },
    /// A version-2 epilogue descriptor slot; no stack operation.
    Epilog,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Code {
    pub offset: u8,
    pub operation: Operation,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tail {
    None,
    Handler(u32),
    Chain(Entry),
}
pub struct Info<'a> {
    pub version: u8,
    pub flags: u8,
    pub prolog: u8,
    pub frame_register: u8,
    pub frame_offset: u8,
    pub tail: Tail,
    pub tail_offset: usize,
    codes: &'a [u8],
}
impl<'a> Info<'a> {
    pub fn bytes_needed(header: &[u8]) -> Result<usize, Error> {
        if header.len() < 4 {
            return Err(Error::Malformed);
        }
        if !matches!(header[0] & 7, 1 | 2) {
            return Err(Error::Unsupported);
        }
        let flags = header[0] >> 3;
        if flags & !7 != 0 || flags & 4 != 0 && flags & 3 != 0 {
            return Err(Error::Malformed);
        }
        Ok(4 + ((usize::from(header[2]) + 1) & !1) * 2
            + if flags & 4 != 0 {
                12
            } else if flags & 3 != 0 {
                4
            } else {
                0
            })
    }
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        let needed = Self::bytes_needed(bytes)?;
        if bytes.len() < needed {
            return Err(Error::Malformed);
        }
        let flags = bytes[0] >> 3;
        let tail_offset = 4 + ((usize::from(bytes[2]) + 1) & !1) * 2;
        let tail = if flags & 4 != 0 {
            Tail::Chain(Entry::parse(&bytes[tail_offset..])?)
        } else if flags & 3 != 0 {
            Tail::Handler(dword(bytes, tail_offset)?)
        } else {
            Tail::None
        };
        let value = Self {
            version: bytes[0] & 7,
            flags,
            prolog: bytes[1],
            frame_register: bytes[3] & 15,
            frame_offset: bytes[3] >> 4,
            tail,
            tail_offset,
            codes: &bytes[4..4 + usize::from(bytes[2]) * 2],
        };
        if value.frame_register == 0 && value.frame_offset != 0 {
            return Err(Error::Malformed);
        }
        let mut previous = 255;
        for code in value.codes() {
            let code = code?;
            // An epilogue slot's low byte is a size or offset, not a prolog offset.
            if code.operation == Operation::Epilog {
                continue;
            }
            if code.offset > value.prolog || code.offset > previous {
                return Err(Error::Malformed);
            }
            if code.operation == Operation::SetFrame && value.frame_register == 0 {
                return Err(Error::Malformed);
            }
            previous = code.offset;
        }
        Ok(value)
    }
    pub fn codes(&self) -> Codes<'a> {
        Codes {
            bytes: self.codes,
            at: 0,
            version: self.version,
        }
    }
}
pub struct Codes<'a> {
    bytes: &'a [u8],
    at: usize,
    version: u8,
}
impl Iterator for Codes<'_> {
    type Item = Result<Code, Error>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.at >= self.bytes.len() {
            return None;
        }
        let at = self.at;
        let result = (|| {
            let raw = word(self.bytes, at)?;
            let register = (raw >> 12) as u8;
            let opcode = (raw >> 8) & 15;
            let (operation, slots) = match opcode {
                0 => (Operation::Push(register), 1),
                1 if register == 0 => (
                    Operation::Allocate(u32::from(word(self.bytes, at + 2)?) * 8),
                    2,
                ),
                1 if register == 1 => (Operation::Allocate(dword(self.bytes, at + 2)?), 3),
                2 => (Operation::Allocate(u32::from(register) * 8 + 8), 1),
                // OpInfo is reserved for UWOP_SET_FPREG. MSVC stores the frame
                // offset there, so decoders must ignore it rather than reject it.
                3 => (Operation::SetFrame, 1),
                4 => (
                    Operation::Save {
                        register,
                        offset: u32::from(word(self.bytes, at + 2)?) * 8,
                    },
                    2,
                ),
                5 => (
                    Operation::SaveFar {
                        register,
                        offset: dword(self.bytes, at + 2)?,
                    },
                    3,
                ),
                // Every epilogue header and offset slot carries this opcode.
                6 if self.version == 2 => (Operation::Epilog, 1),
                8 => (
                    Operation::SaveXmm {
                        register,
                        offset: u32::from(word(self.bytes, at + 2)?) * 16,
                    },
                    2,
                ),
                9 => (
                    Operation::SaveXmm {
                        register,
                        offset: dword(self.bytes, at + 2)?,
                    },
                    3,
                ),
                10 if register <= 1 => (
                    Operation::MachineFrame {
                        error_code: register != 0,
                    },
                    1,
                ),
                _ => return Err(Error::Malformed),
            };
            self.at += slots * 2;
            Ok(Code {
                offset: raw as u8,
                operation,
            })
        })();
        if result.is_err() {
            self.at = self.bytes.len();
        }
        Some(result)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn table_search_is_half_open_and_validates_the_whole_table() {
        let mut table = [0u8; 24];
        for (index, value) in [0x100u32, 0x120, 0x300, 0x140, 0x180, 0x320]
            .into_iter()
            .enumerate()
        {
            table[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        assert_eq!(find(&table, 0x100).unwrap().unwrap().0, 0);
        assert_eq!(find(&table, 0x17f).unwrap().unwrap().0, 1);
        assert_eq!(find(&table, 0x120), Ok(None));
        assert_eq!(find(&table, 0x180), Ok(None));
        table[12..16].copy_from_slice(&0x110u32.to_le_bytes());
        assert_eq!(find(&table, 0x100), Err(Error::Malformed));
    }
    #[test]
    fn mapped_lookup_does_not_consume_unrelated_unwind_data() {
        let mut table = [0u8; 36];
        for (index, value) in [0x100u32, 0x120, 0x300, 0x140, 0x130, 0x320, 0x180, 0x190, 0x340]
            .into_iter()
            .enumerate()
        {
            table[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        assert_eq!(find_mapped(&table, 0x100).unwrap().unwrap().0, 0);
        assert_eq!(find_mapped(&table, 0x188).unwrap().unwrap().0, 2);
        assert_eq!(find_mapped(&table, 0x120), Ok(None));
        assert_eq!(find_mapped(&table, 0x140), Ok(None));
        assert_eq!(find_mapped(&table[..35], 0x180), Err(Error::Malformed));
        table[32] |= 1;
        assert_eq!(find_mapped(&table, 0x188), Err(Error::Malformed));
    }
    #[test]
    fn decodes_multislot_operations_alignment_and_handlers() {
        let data = [
            9, 12, 5, 0, 12, 0x68, 2, 0, 8, 0x34, 3, 0, 4, 0x32, 0, 0, 0x44, 0x33, 0x22, 0x11,
        ];
        let info = Info::parse(&data).unwrap();
        assert_eq!(info.tail, Tail::Handler(0x11223344));
        let mut codes = info.codes();
        assert_eq!(
            codes.next().unwrap().unwrap().operation,
            Operation::SaveXmm {
                register: 6,
                offset: 32
            }
        );
        assert_eq!(
            codes.next().unwrap().unwrap().operation,
            Operation::Save {
                register: 3,
                offset: 24
            }
        );
        assert_eq!(
            codes.next().unwrap().unwrap().operation,
            Operation::Allocate(32)
        );
        assert!(codes.next().is_none());
    }
    #[test]
    fn malformed_truncated_and_reserved_input_is_not_interpreted() {
        let data = [1, 4, 2, 0, 4, 0x11, 1, 0];
        for length in 0..data.len() {
            assert!(Info::parse(&data[..length]).is_err());
        }
        assert!(Info::parse(&data).is_err()); // alloc-large opinfo=1 needs 3 slots
        assert!(Info::parse(&[1, 2, 1, 0, 2, 0x06, 0, 0]).is_err()); // reserved opcode
        assert!(Info::parse(&[1, 2, 1, 0, 3, 0x02, 0, 0]).is_err()); // code outside prolog
        assert!(Info::parse(&[0x29, 0, 0, 0]).is_err()); // chain and handler flags
        assert!(matches!(
            Info::parse(&[3, 0, 0, 0]),
            Err(Error::Unsupported)
        ));
    }
    #[test]
    fn set_frame_ignores_its_reserved_operation_info() {
        // MSVC 14.44: push rbp; sub rsp, 0xf0; lea rbp, [rsp + 0x20]; mov
        // [rbp + 0xe8], rbx. SET_FPREG carries the frame offset (2) in OpInfo.
        let data = [
            0x19, 0x26, 6, 0x25, 0x15, 0x34, 0x21, 0, 0x0e, 0x23, 9, 1, 0x1e, 0, 2, 0x50, 0xbc,
            0x31, 0, 0,
        ];
        let info = Info::parse(&data).unwrap();
        assert_eq!((info.frame_register, info.frame_offset), (5, 2));
        assert_eq!(info.tail, Tail::Handler(0x31bc));
        let mut codes = info.codes().map(|code| code.unwrap());
        assert_eq!(
            codes.next().map(|code| code.operation),
            Some(Operation::Save { register: 3, offset: 0x108 })
        );
        let frame = codes.next().unwrap();
        assert_eq!((frame.offset, frame.operation), (0x0e, Operation::SetFrame));
        assert_eq!(codes.next().map(|code| code.operation), Some(Operation::Allocate(0xf0)));
        assert_eq!(codes.next().map(|code| code.operation), Some(Operation::Push(5)));
        assert!(codes.next().is_none());
    }
    #[test]
    fn version_two_epilog_slots_are_skipped() {
        // Records emitted by MSVC 14.44 into a /MT AMD64 image: an epilogue
        // header, an offset slot, then ordinary prolog codes.
        let pushes = [2, 2, 4, 0, 3, 0x16, 0, 6, 2, 0x60, 1, 0x70];
        let info = Info::parse(&pushes).unwrap();
        assert_eq!((info.version, info.prolog, info.tail), (2, 2, Tail::None));
        let mut codes = info.codes().map(|code| code.unwrap().operation);
        assert_eq!(codes.next(), Some(Operation::Epilog));
        assert_eq!(codes.next(), Some(Operation::Epilog));
        assert_eq!(codes.next(), Some(Operation::Push(6)));
        assert_eq!(codes.next(), Some(Operation::Push(7)));
        assert_eq!(codes.next(), None);
        // Epilogue header (size 1) and offset (2) slots before a validated
        // ALLOC_SMALL, padded to an even slot count.
        let alloc = [2, 4, 3, 0, 1, 6, 2, 6, 4, 0x42, 0, 0];
        let info = Info::parse(&alloc).unwrap();
        let last = info.codes().last().unwrap().unwrap();
        assert_eq!((last.offset, last.operation), (4, Operation::Allocate(40)));
        // Opcode 6 remains reserved in version 1, and a version-2 prolog code
        // outside the prolog is still rejected.
        assert!(Info::parse(&[1, 2, 1, 0, 2, 0x06, 0, 0]).is_err());
        assert!(Info::parse(&[2, 2, 2, 0, 3, 0x16, 3, 0x60]).is_err());
    }
}
