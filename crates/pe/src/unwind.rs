//! Validated AMD64 version-1 unwind metadata from the public PE/x64 ABI.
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
        if header[0] & 7 != 1 {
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
        }
    }
}
pub struct Codes<'a> {
    bytes: &'a [u8],
    at: usize,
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
                3 if register == 0 => (Operation::SetFrame, 1),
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
            Info::parse(&[2, 0, 0, 0]),
            Err(Error::Unsupported)
        ));
    }
}
