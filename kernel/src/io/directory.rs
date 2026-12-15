//! Directory expressions and native records over genuine filesystem children.
use super::{Basic, Completion, FileError, Node, Volume};
use deados_filename::{MAX_EXPRESSION, matches};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Class {
    Directory,
    Full,
    Both,
    Names,
}

/// One provider-owned directory result. The continuation cursor belongs
/// to the provider, not a resident namespace node or another open handle.
pub struct Item {
    name: [u16; 1024],
    units: usize,
    short: [u16; 12],
    short_units: usize,
    basic: Basic,
    length: u64,
    allocation: u64,
    next: usize,
}
impl Item {
    pub fn new(
        name: &[u16],
        basic: Basic,
        length: u64,
        allocation: u64,
        next: usize,
    ) -> Result<Self, FileError> {
        if name.is_empty() || name.len() > 1024 {
            return Err(FileError::Capacity);
        }
        let mut item = Self {
            name: [0; 1024],
            units: name.len(),
            short: [0; 12],
            short_units: 0,
            basic,
            length,
            allocation,
            next,
        };
        item.name[..name.len()].copy_from_slice(name);
        Ok(item)
    }
    pub fn with_short_name(mut self, short: &[u16]) -> Result<Self, FileError> {
        if short.len() > self.short.len() || short.contains(&0) {
            return Err(FileError::Capacity);
        }
        self.short.fill(0);
        self.short[..short.len()].copy_from_slice(short);
        self.short_units = short.len();
        Ok(self)
    }
    pub fn namespace_with_short<const N: usize>(
        volume: &Volume<'_, N>,
        directory: Node<'_>,
        ordinal: usize,
        short_name: impl FnOnce(u64) -> Result<[u16; 12], FileError>,
    ) -> Result<Option<Self>, FileError> {
        let Some((node, name)) = volume
            .child(directory, ordinal)
            .map_err(|_| FileError::Stale)?
        else {
            return Ok(None);
        };
        let info = volume.info(node).map_err(|_| FileError::Stale)?;
        let length = info.length.unwrap_or(0);
        let allocation = volume.capacity(node).map(|n| n as u64).unwrap_or(length);
        let short = short_name(node.identifier())?;
        let len = short
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(short.len());
        Ok(Some(
            Self::new(
                name,
                info.basic,
                length,
                allocation,
                ordinal.checked_add(1).ok_or(FileError::Capacity)?,
            )?
            .with_short_name(&short[..len])?,
        ))
    }
}
impl Class {
    pub fn from_native(value: u32) -> Result<Self, FileError> {
        match value {
            1 => Ok(Self::Directory),
            2 => Ok(Self::Full),
            3 => Ok(Self::Both),
            12 => Ok(Self::Names),
            _ => Err(FileError::Unsupported),
        }
    }
    pub fn header(self) -> usize {
        match self {
            Self::Directory => 64,
            Self::Full => 68,
            Self::Both => 94,
            Self::Names => 12,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Scan {
    pattern: [u16; MAX_EXPRESSION],
    length: usize,
    next: usize,
    queried: bool,
}
impl Scan {
    pub fn new(pattern: Option<&[u16]>) -> Result<Self, FileError> {
        let pattern = pattern.unwrap_or(&[42]);
        if pattern.len() > MAX_EXPRESSION {
            return Err(FileError::Capacity);
        }
        if pattern.iter().any(|u| matches!(*u, 0 | 92 | 47))
            || core::char::decode_utf16(pattern.iter().copied()).any(|c| c.is_err())
        {
            return Err(FileError::Unsupported);
        }
        let mut scan = Self {
            pattern: [0; MAX_EXPRESSION],
            length: pattern.len(),
            next: 0,
            queried: false,
        };
        scan.pattern[..pattern.len()].copy_from_slice(pattern);
        Ok(scan)
    }
    pub fn query(
        &mut self,
        class: Class,
        flags: u32,
        output: &mut [u8],
        mut next: impl FnMut(usize) -> Result<Option<Item>, FileError>,
    ) -> Result<Completion, FileError> {
        if flags & !0x1b != 0 {
            return Err(FileError::Unsupported);
        }
        let mut pending = *self;
        if flags & 0x11 != 0 {
            pending.next = 0;
        }
        if output.len() < class.header() {
            return Ok(Completion {
                status: 0xc0000023,
                bytes: 0,
            });
        }
        let initial = !pending.queried;
        pending.queried = true;
        let mut used = 0usize;
        let mut previous = None;
        let mut exhausted = true;
        let mut status = 0;
        while let Some(item) = next(pending.next)? {
            if item.next <= pending.next {
                return Err(FileError::Stale);
            }
            let name = &item.name[..item.units];
            let pattern = &pending.pattern[..pending.length];
            if !matches(pattern, name)
                && (item.short_units == 0 || !matches(pattern, &item.short[..item.short_units]))
            {
                pending.next = item.next;
                continue;
            }
            let size = class.header() + name.len() * 2;
            let start = used.next_multiple_of(8);
            if size > output.len().saturating_sub(start) {
                exhausted = false;
                if used == 0 && initial {
                    serialize(&item, class, output);
                    used = output.len();
                    status = 0x80000005;
                }
                break;
            }
            output[used..start].fill(0);
            serialize(&item, class, &mut output[start..start + size]);
            if let Some(at) = previous {
                output[at..at + 4].copy_from_slice(&((start - at) as u32).to_le_bytes());
            }
            previous = Some(start);
            used = start + size;
            pending.next = item.next;
            if flags & 2 != 0 {
                exhausted = false;
                break;
            }
        }
        if used == 0 && exhausted {
            status = if initial { 0xc000000f } else { 0x80000006 };
        }
        if flags & 16 == 0 {
            *self = pending;
        }
        Ok(Completion {
            status,
            bytes: used,
        })
    }
}
fn serialize(item: &Item, class: Class, output: &mut [u8]) {
    let name = &item.name[..item.units];
    output.fill(0);
    let header = class.header();
    let length_at = if class == Class::Names { 8 } else { 60 };
    output[length_at..length_at + 4].copy_from_slice(&((name.len() * 2) as u32).to_le_bytes());
    if class != Class::Names {
        for (index, time) in item.basic.times.into_iter().enumerate() {
            output[8 + index * 8..16 + index * 8].copy_from_slice(&time.to_le_bytes());
        }
        output[40..48].copy_from_slice(&item.length.to_le_bytes());
        output[48..56].copy_from_slice(&item.allocation.to_le_bytes());
        output[56..60].copy_from_slice(&item.basic.attributes.to_le_bytes());
    }
    if class == Class::Both {
        output[68] = (item.short_units * 2) as u8;
        for (pair, unit) in output[70..94].chunks_exact_mut(2).zip(item.short) {
            pair.copy_from_slice(&unit.to_le_bytes());
        }
    }
    for (index, byte) in output[header..].iter_mut().enumerate() {
        *byte = name[index / 2].to_le_bytes()[index % 2];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        io::{Basic, FileDescription, Kind},
        security::{Sid, Token},
    };
    #[test]
    fn full_length_query_preserves_last_units_and_rejects_invalid_masks() {
        let mut name = [97; 255];
        name[253..].copy_from_slice(&[0xd83d, 0xde00]);
        assert_eq!(Scan::new(Some(&[97; 256])), Err(FileError::Capacity));
        assert_eq!(Scan::new(Some(&name[..254])), Err(FileError::Unsupported));
        let mut scan = Scan::new(Some(&name)).unwrap();
        let basic = Basic {
            times: [0; 4],
            attributes: 32,
        };
        let mut output = [0xaa; 608];
        let result = scan
            .query(Class::Both, 2, &mut output, |cursor| {
                assert_eq!(cursor, 0);
                Ok(Some(Item::new(&name, basic, 0, 0, 1)?))
            })
            .unwrap();
        assert_eq!(result.status, 0);
        assert_eq!(result.bytes, 604);
        assert_eq!(
            &output[600..],
            &[0x3d, 0xd8, 0, 0xde, 0xaa, 0xaa, 0xaa, 0xaa]
        );
        assert_eq!(
            scan.query(Class::Both, 2, &mut output, |cursor| {
                assert_eq!(cursor, 1);
                Ok(None)
            })
            .unwrap()
            .status,
            0x80000006
        );
    }

    #[test]
    fn short_name_matches_once_and_serializes_both_directory_fields() {
        let long = deados_abi::ascii_wide::<20>("Quarterly report.txt");
        let short = deados_abi::ascii_wide::<12>("QUARTE~1.TXT");
        let mask = deados_abi::ascii_wide::<12>("quarte~?.txt");
        let mut scan = Scan::new(Some(&mask)).unwrap();
        let basic = Basic {
            times: [0; 4],
            attributes: 32,
        };
        let mut output = [0xaa; 256];
        let result = scan
            .query(Class::Both, 0, &mut output, |cursor| {
                if cursor == 0 {
                    Ok(Some(
                        Item::new(&long, basic, 5, 8, 1)?.with_short_name(&short)?,
                    ))
                } else {
                    Ok(None)
                }
            })
            .unwrap();
        assert_eq!(result.bytes, 94 + long.len() * 2);
        assert_eq!(output[68], 24);
        assert_eq!(output[69], 0);
        assert!(
            output[70..94]
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes(p.try_into().unwrap()))
                .eq(short)
        );
        assert!(
            output[94..result.bytes]
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes(p.try_into().unwrap()))
                .eq(long)
        );
        assert_eq!(
            scan.query(Class::Both, 0, &mut output, |_| Ok(None))
                .unwrap()
                .status,
            0x80000006
        );
    }

    #[test]
    fn scan_publication_stale_plans_partial_names_and_direct_children_follow_the_same_owner() {
        const ROOT: [u16; 2] = [92, 86];
        const ONE: [u16; 10] = deados_abi::ascii_wide("\\V\\one.txt");
        const TWO: [u16; 10] = deados_abi::ascii_wide("\\V\\two.exe");
        const HIDDEN: [u16; 17] = deados_abi::ascii_wide("\\V\\sub\\hidden.exe");
        let mut owned_name = [0; 32];
        let mut owned_data = [0; 64];
        let mut volume = Volume::<8>::new(&ROOT).unwrap();
        for name in [&ONE[..], &TWO[..], &HIDDEN[..]] {
            volume
                .add_file(
                    name,
                    &[1, 2, 3],
                    Basic {
                        times: [1, 2, 3, 4],
                        attributes: 0x21,
                    },
                )
                .unwrap();
        }
        let directory = volume.lookup(None, &ROOT, false).unwrap();
        let token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let mut file = FileDescription::new(&volume, directory, &token, 0x100001, 7, 0x21).unwrap();
        let mut short = [0xa5; 16];
        let stale = file
            .prepare_directory(&volume, Class::Names, 2, None, &mut short[..13])
            .unwrap();
        assert_eq!(
            stale.completion(),
            Completion {
                status: 0x80000005,
                bytes: 13
            }
        );
        assert_eq!(u32::from_le_bytes(short[8..12].try_into().unwrap()), 14);
        assert_eq!(&short[13..], &[0xa5; 3]);
        let mut output = [0xa5; 256];
        let first = file
            .prepare_directory(&volume, Class::Both, 2, None, &mut output)
            .unwrap();
        assert_eq!(
            &output[94..108],
            &[111, 0, 110, 0, 101, 0, 46, 0, 116, 0, 120, 0, 116, 0]
        );
        assert_eq!(u64::from_le_bytes(output[40..48].try_into().unwrap()), 3);
        file.complete_directory(first).unwrap();
        assert_eq!(file.complete_directory(stale), Err(FileError::Stale));
        let next = file
            .prepare_directory(&volume, Class::Names, 2, Some(&[88]), &mut output)
            .unwrap();
        assert_eq!(output[12], 116);
        file.complete_directory(next).unwrap();
        let independent =
            FileDescription::new(&volume, directory, &token, 0x100001, 7, 0x21).unwrap();
        let filtered = independent
            .prepare_directory(
                &volume,
                Class::Names,
                0,
                Some(&deados_abi::ascii_wide::<5>("*.exe")),
                &mut output,
            )
            .unwrap();
        assert_eq!(filtered.completion().bytes, 26);
        assert_eq!(
            &output[12..26],
            &[116, 0, 119, 0, 111, 0, 46, 0, 101, 0, 120, 0, 101, 0]
        );
        volume
            .donate(super::super::Buffers {
                name: &mut owned_name,
                data: &mut owned_data,
            })
            .unwrap();
        let owned = deados_abi::ascii_wide::<11>("\\V\\live.bin");
        let node = volume
            .install_owned(
                &owned,
                Kind::File,
                Basic {
                    times: [0; 4],
                    attributes: 32,
                },
                b"abc",
                None,
            )
            .unwrap();
        let scan = FileDescription::new(&volume, directory, &token, 0x100001, 7, 0x21).unwrap();
        scan.prepare_directory(&volume, Class::Directory, 2, Some(&owned[3..]), &mut output)
            .unwrap();
        let file = FileDescription::new(&volume, node, &token, 0x100001, 7, 0x20).unwrap();
        let standard = file.standard_information(&volume).unwrap();
        assert_eq!(&output[40..48], &3u64.to_le_bytes());
        assert_eq!(&output[48..56], &64u64.to_le_bytes());
        assert_eq!(&output[48..56], &standard[..8]);
    }
    #[test]
    fn physical_cursors_advance_only_on_successful_publication() {
        let mut scan = Scan::new(None).unwrap();
        let basic = Basic {
            times: [0; 4],
            attributes: 32,
        };
        let provider = |cursor| match cursor {
            0 => Item::new(&[65], basic, 1, 512, 7).map(Some),
            7 => Item::new(&[66], basic, 2, 512, 19).map(Some),
            19 => Ok(None),
            _ => Err(FileError::Stale),
        };
        let mut out = [0; 80];
        assert_eq!(
            scan.query(Class::Directory, 2, &mut out[..65], provider)
                .unwrap()
                .status,
            0x80000005
        );
        assert_eq!(scan.next, 0);
        let first = scan.query(Class::Directory, 2, &mut out, provider).unwrap();
        assert_eq!(first.bytes, 66);
        assert_eq!(out[64], 65);
        assert_eq!(&out[48..56], &512u64.to_le_bytes());
        assert_eq!(scan.next, 7);
        assert_eq!(
            scan.query(Class::Directory, 2, &mut out, provider)
                .unwrap()
                .bytes,
            66
        );
        assert_eq!(out[64], 66);
        assert_eq!(scan.next, 19);
        assert_eq!(
            scan.query(Class::Directory, 2, &mut out, provider)
                .unwrap()
                .status,
            0x80000006
        );
        scan.query(Class::Directory, 3, &mut out, provider).unwrap();
        assert_eq!(out[64], 65);
        assert_eq!(scan.next, 7);
    }
    #[test]
    fn nt_filename_expressions_handle_dos_tokens_and_final_periods() {
        fn matches(pattern: &str, name: &str) -> bool {
            extern crate std;
            super::matches(
                &pattern.encode_utf16().collect::<std::vec::Vec<_>>(),
                &name.encode_utf16().collect::<std::vec::Vec<_>>(),
            )
        }
        for (pattern, name) in [
            ("*", "Windows"),
            ("w?ndows", "WINDOWS"),
            ("*.dll", "alpha.DLL"),
            ("<.txt", "a.b.txt"),
            ("<", "no_extension"),
            ("a>>.txt", "a.txt"),
            ("a>>.txt", "abc.txt"),
            ("a\"", "a"),
            ("a\"", "a."),
            (">>>", "a"),
        ] {
            assert!(matches(pattern, name), "{pattern}/{name}");
        }
        for (pattern, name) in [
            ("<", "a.txt"),
            ("a>>.txt", "abcd.txt"),
            ("?", "ab"),
            ("*.exe", "alpha.dll"),
            ("a\"", "ab"),
        ] {
            assert!(!matches(pattern, name), "{pattern}/{name}");
        }
    }
}
