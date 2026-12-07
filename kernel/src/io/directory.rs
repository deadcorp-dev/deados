//! Directory expressions and native records over genuine filesystem children.
use super::{Completion, FileError, Info, Kind, Node, Volume};
use deados_filename::matches;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Class {
    Directory,
    Full,
    Both,
    Names,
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
    pattern: [u16; 128],
    length: usize,
    next: usize,
    queried: bool,
}
impl Scan {
    pub fn new(pattern: Option<&[u16]>) -> Result<Self, FileError> {
        let pattern = pattern.unwrap_or(&[42]);
        if pattern.len() > 128 {
            return Err(FileError::Capacity);
        }
        if pattern
            .iter()
            .any(|u| *u == 0 || *u > 127 || matches!(*u, 92 | 47))
        {
            return Err(FileError::Unsupported);
        }
        let mut scan = Self {
            pattern: [0; 128],
            length: pattern.len(),
            next: 0,
            queried: false,
        };
        scan.pattern[..pattern.len()].copy_from_slice(pattern);
        Ok(scan)
    }
    pub fn query<const N: usize>(
        &mut self,
        volume: &Volume<'_, N>,
        directory: Node<'_>,
        class: Class,
        flags: u32,
        output: &mut [u8],
    ) -> Result<Completion, FileError> {
        if flags & !0x1b != 0 {
            return Err(FileError::Unsupported);
        }
        if directory.kind() != Kind::Directory {
            return Err(FileError::NotDirectory);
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
        while let Some((node, name)) = volume
            .child(directory, pending.next)
            .map_err(|_| FileError::Stale)?
        {
            if !matches(&pending.pattern[..pending.length], name) {
                pending.next += 1;
                continue;
            }
            let size = class.header() + name.len() * 2;
            let start = used.next_multiple_of(8);
            let info = volume.info(node).map_err(|_| FileError::Stale)?;
            let allocation = volume
                .capacity(node)
                .map(|bytes| bytes as u64)
                .unwrap_or(info.length.unwrap_or(0));
            if size > output.len().saturating_sub(start) {
                exhausted = false;
                if used == 0 && initial {
                    serialize(info, name, class, allocation, output);
                    used = output.len();
                    status = 0x80000005;
                }
                break;
            }
            output[used..start].fill(0);
            serialize(
                info,
                name,
                class,
                allocation,
                &mut output[start..start + size],
            );
            if let Some(at) = previous {
                output[at..at + 4].copy_from_slice(&((start - at) as u32).to_le_bytes());
            }
            previous = Some(start);
            used = start + size;
            pending.next += 1;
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
fn serialize(info: Info, name: &[u16], class: Class, allocation: u64, output: &mut [u8]) {
    output.fill(0);
    let header = class.header();
    let length_at = if class == Class::Names { 8 } else { 60 };
    output[length_at..length_at + 4].copy_from_slice(&((name.len() * 2) as u32).to_le_bytes());
    if class != Class::Names {
        for (index, time) in info.basic.times.into_iter().enumerate() {
            output[8 + index * 8..16 + index * 8].copy_from_slice(&time.to_le_bytes());
        }
        let length = info.length.unwrap_or(0);
        output[40..48].copy_from_slice(&length.to_le_bytes());
        output[48..56].copy_from_slice(&allocation.to_le_bytes());
        output[56..60].copy_from_slice(&info.basic.attributes.to_le_bytes());
    }
    for (index, byte) in output[header..].iter_mut().enumerate() {
        *byte = name[index / 2].to_le_bytes()[index % 2];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        io::{Basic, FileDescription},
        security::{Sid, Token},
    };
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
