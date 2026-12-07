//! Standard MENU and MENUEX templates from the public Win32 resource formats.
extern crate alloc;
use alloc::vec::Vec;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Item {
    pub flags: u32,
    pub id: u32,
    pub text: Vec<u16>,
    pub children: Option<Vec<Item>>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Error {
    Format,
    Capacity,
}
struct Reader {
    pointer: *const u8,
    length: usize,
    at: usize,
    extended: bool,
    items: usize,
}
impl Reader {
    unsafe fn word(&mut self) -> Result<u16, Error> {
        if self.at.checked_add(2).is_none_or(|end| end > self.length) {
            return Err(Error::Format);
        }
        let value = unsafe { self.pointer.add(self.at).cast::<u16>().read_unaligned() };
        self.at += 2;
        Ok(value)
    }
    unsafe fn dword(&mut self) -> Result<u32, Error> {
        Ok(u32::from(unsafe { self.word() }?) | (u32::from(unsafe { self.word() }?) << 16))
    }
    fn align(&mut self) -> Result<(), Error> {
        self.at = self.at.checked_add(3).ok_or(Error::Format)? & !3;
        if self.at > self.length {
            return Err(Error::Format);
        }
        Ok(())
    }
    unsafe fn text(&mut self) -> Result<Vec<u16>, Error> {
        let mut result = Vec::new();
        loop {
            let unit = unsafe { self.word() }?;
            if unit == 0 {
                return Ok(result);
            }
            if result.len() >= 32767 {
                return Err(Error::Capacity);
            }
            result.try_reserve(1).map_err(|_| Error::Capacity)?;
            result.push(unit);
        }
    }
    unsafe fn list(&mut self, depth: usize) -> Result<Vec<Item>, Error> {
        if depth >= 32 {
            return Err(Error::Capacity);
        }
        let mut result = Vec::new();
        loop {
            if self.items >= 256 {
                return Err(Error::Capacity);
            }
            self.items += 1;
            let (mut flags, id, popup, last) = if self.extended {
                self.align()?;
                let kind = unsafe { self.dword() }?;
                let state = unsafe { self.dword() }?;
                let id = unsafe { self.dword() }?;
                let info = unsafe { self.word() }?;
                if info & !0x81 != 0 {
                    return Err(Error::Format);
                }
                (kind | state, id, info & 1 != 0, info & 0x80 != 0)
            } else {
                let options = unsafe { self.word() }?;
                let popup = options & 0x10 != 0;
                let id = if popup {
                    u32::MAX
                } else {
                    u32::from(unsafe { self.word() }?)
                };
                (u32::from(options & !0x90), id, popup, options & 0x80 != 0)
            };
            let text = unsafe { self.text() }?;
            // The standard resource format encodes a separator as an empty
            // item; windres emits no MF_SEPARATOR bit for MENUITEM SEPARATOR.
            if !self.extended && !popup && text.is_empty() {
                flags |= 0x800;
            }
            let children = if popup {
                if self.extended {
                    self.align()?;
                    let _help = unsafe { self.dword() }?;
                }
                Some(unsafe { self.list(depth + 1) }?)
            } else {
                None
            };
            result.try_reserve(1).map_err(|_| Error::Capacity)?;
            result.push(Item {
                flags,
                id,
                text,
                children,
            });
            if last {
                return Ok(result);
            }
        }
    }
}

/// # Safety
/// The caller retains a readable complete template. `limit` is its known size
/// for a resource, or the API's parsing bound for an indirect caller. Reads
/// occur word by word; no fictitious full-bound slice is constructed.
pub(crate) unsafe fn parse(pointer: *const u8, limit: usize) -> Result<Vec<Item>, Error> {
    if pointer.is_null() || limit < 4 {
        return Err(Error::Format);
    }
    let mut reader = Reader {
        pointer,
        length: limit,
        at: 0,
        extended: false,
        items: 0,
    };
    let version = unsafe { reader.word() }?;
    if version > 1 {
        return Err(Error::Format);
    }
    let offset = usize::from(unsafe { reader.word() }?);
    reader.extended = version == 1;
    if reader.extended && offset < 4 {
        return Err(Error::Format);
    }
    reader.at = 4usize
        .checked_add(offset)
        .filter(|n| *n <= limit)
        .ok_or(Error::Format)?;
    unsafe { reader.list(0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn words(data: &[u16]) -> Vec<u8> {
        data.iter().flat_map(|u| u.to_le_bytes()).collect()
    }
    #[test]
    fn standard_nested_menu_separators_and_flags() {
        let data = words(&[
            0, 0, 0x90, 84, 0, 0, 201, 82, 0, 0x800, 0, 0, 0x81, 202, 68, 0,
        ]);
        let items = unsafe { parse(data.as_ptr(), data.len()) }.unwrap();
        assert_eq!(items.len(), 1);
        let child = items[0].children.as_ref().unwrap();
        assert_eq!(child.len(), 3);
        assert_eq!(child[0].id, 201);
        assert_eq!(child[1].flags, 0x800);
        assert_eq!(child[2].flags, 1);
        for end in 0..data.len() {
            assert!(unsafe { parse(data.as_ptr(), end) }.is_err());
        }
    }
    #[test]
    fn extended_ids_alignment_and_state() {
        // Header, one popup (empty text + help ID), and its final command.
        let data = words(&[
            1, 4, 0, 0, 0, 0, 0, 0, 42, 0, 0x81, 0, 0, 0, 0, 0, 8, 0, 0x1234, 1, 0x80, 65, 66, 0,
        ]);
        let items = unsafe { parse(data.as_ptr(), data.len()) }.unwrap();
        assert_eq!(items[0].id, 42);
        let child = items[0].children.as_ref().unwrap();
        assert_eq!(child[0].id, 0x11234);
        assert_eq!(child[0].flags, 8);
        assert_eq!(child[0].text, [65, 66]);
    }
    #[test]
    fn missing_terminators_invalid_versions_and_depth_are_errors() {
        for data in [words(&[2, 0]), words(&[1, 0]), words(&[0, 0, 0, 1, 65])] {
            assert!(unsafe { parse(data.as_ptr(), data.len()) }.is_err());
        }
        let mut nested = words(&[0, 0]);
        for _ in 0..33 {
            nested.extend(words(&[0x90, 0]));
        }
        assert_eq!(
            unsafe { parse(nested.as_ptr(), nested.len()) },
            Err(Error::Capacity)
        );
    }
}
