//! Standard and extended Win32 dialog templates. The API supplies a pointer,
//! not a byte length; callers must retain a readable complete template while
//! parsing. Reads are bounded individually rather than constructing a fictitious
//! slice extending beyond the caller's actual object.
use core::ffi::c_void;
#[derive(Clone, Copy, Debug)]
pub enum Value {
    Empty,
    Ordinal(u16),
    Text(*const u16),
}
#[derive(Clone, Copy, Debug)]
pub struct Font {
    pub points: u16,
    pub weight: u16,
    pub italic: u8,
    pub charset: u8,
    pub face: *const u16,
}
#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub style: u32,
    pub exstyle: u32,
    pub id: u32,
    pub rect: [i16; 4],
    pub class: Value,
    pub text: Value,
}
impl Item {
    const EMPTY: Self = Self {
        style: 0,
        exstyle: 0,
        id: 0,
        rect: [0; 4],
        class: Value::Empty,
        text: Value::Empty,
    };
}
#[derive(Debug)]
pub struct Template {
    pub style: u32,
    pub exstyle: u32,
    pub rect: [i16; 4],
    pub menu: Value,
    pub class: Value,
    pub title: Value,
    pub font: Option<Font>,
    pub items: [Item; 64],
    pub count: usize,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Truncated,
    Format,
    Capacity,
    CreationData,
}
struct Reader {
    pointer: *const u8,
    offset: usize,
    limit: usize,
}
impl Reader {
    unsafe fn word(&mut self) -> Result<u16, Error> {
        if self
            .offset
            .checked_add(2)
            .is_none_or(|end| end > self.limit)
        {
            return Err(Error::Truncated);
        }
        let value = unsafe { self.pointer.add(self.offset).cast::<u16>().read_unaligned() };
        self.offset += 2;
        Ok(value)
    }
    unsafe fn dword(&mut self) -> Result<u32, Error> {
        Ok(u32::from(unsafe { self.word()? }) | (u32::from(unsafe { self.word()? }) << 16))
    }
    unsafe fn rect(&mut self) -> Result<[i16; 4], Error> {
        Ok([
            unsafe { self.word()? } as i16,
            unsafe { self.word()? } as i16,
            unsafe { self.word()? } as i16,
            unsafe { self.word()? } as i16,
        ])
    }
    unsafe fn value(&mut self) -> Result<Value, Error> {
        let start = self.offset;
        let first = unsafe { self.word()? };
        if first == 0 {
            return Ok(Value::Empty);
        }
        if first == 0xffff {
            return Ok(Value::Ordinal(unsafe { self.word()? }));
        }
        while unsafe { self.word()? } != 0 {}
        Ok(Value::Text(unsafe { self.pointer.add(start).cast() }))
    }
}
/// # Safety
/// Every byte actually described by the template must be readable. `limit`
/// bounds parser work and, for known buffers, also permits truncation checks.
pub unsafe fn parse(pointer: *const c_void, limit: usize) -> Result<Template, Error> {
    if pointer.is_null() || pointer as usize & 3 != 0 {
        return Err(Error::Format);
    }
    let mut read = Reader {
        pointer: pointer.cast(),
        offset: 0,
        limit,
    };
    let first = unsafe { read.word()? };
    let second = unsafe { read.word()? };
    let extended = first == 1 && second == 0xffff;
    let (style, exstyle) = if extended {
        unsafe { read.dword()? };
        let exstyle = unsafe { read.dword()? };
        (unsafe { read.dword()? }, exstyle)
    } else {
        (u32::from(first) | (u32::from(second) << 16), unsafe {
            read.dword()?
        })
    };
    let count = usize::from(unsafe { read.word()? });
    if count > 64 {
        return Err(Error::Capacity);
    }
    let rect = unsafe { read.rect()? };
    let menu = unsafe { read.value()? };
    let class = unsafe { read.value()? };
    let title = unsafe { read.value()? };
    let font = if style & 0x40 != 0 {
        let points = unsafe { read.word()? };
        let (weight, italic, charset) = if extended {
            let weight = unsafe { read.word()? };
            let packed = unsafe { read.word()? };
            (weight, packed as u8, (packed >> 8) as u8)
        } else {
            (400, 0, 1)
        };
        let Value::Text(face) = (unsafe { read.value()? }) else {
            return Err(Error::Format);
        };
        Some(Font {
            points,
            weight,
            italic,
            charset,
            face,
        })
    } else {
        None
    };
    let mut result = Template {
        style,
        exstyle,
        rect,
        menu,
        class,
        title,
        font,
        items: [Item::EMPTY; 64],
        count,
    };
    for item in &mut result.items[..count] {
        read.offset = read.offset.checked_add(3).ok_or(Error::Truncated)? & !3;
        let (style, exstyle) = if extended {
            unsafe { read.dword()? };
            let exstyle = unsafe { read.dword()? };
            (unsafe { read.dword()? }, exstyle)
        } else {
            let style = unsafe { read.dword()? };
            (style, unsafe { read.dword()? })
        };
        let rect = unsafe { read.rect()? };
        let id = if extended {
            unsafe { read.dword()? }
        } else {
            u32::from(unsafe { read.word()? })
        };
        let class = unsafe { read.value()? };
        let text = unsafe { read.value()? };
        if unsafe { read.word()? } != 0 {
            return Err(Error::CreationData);
        }
        *item = Item {
            style,
            exstyle,
            id,
            rect,
            class,
            text,
        };
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn word(bytes: &mut Vec<u8>, n: u16) {
        bytes.extend(n.to_le_bytes());
    }
    fn dword(bytes: &mut Vec<u8>, n: u32) {
        bytes.extend(n.to_le_bytes());
    }
    fn text(bytes: &mut Vec<u8>, s: &str) {
        for n in s.encode_utf16() {
            word(bytes, n);
        }
        word(bytes, 0);
    }
    fn fixture(extended: bool) -> Vec<u8> {
        let mut b = Vec::new();
        if extended {
            word(&mut b, 1);
            word(&mut b, 0xffff);
            dword(&mut b, 0);
            dword(&mut b, 0);
            dword(&mut b, 0x80c800c0);
        } else {
            dword(&mut b, 0x80c80040);
            dword(&mut b, 0);
        }
        word(&mut b, 1);
        for n in [20, 20, 276, 140] {
            word(&mut b, n);
        }
        word(&mut b, 0);
        word(&mut b, 0);
        text(&mut b, "About");
        word(&mut b, 9);
        if extended {
            word(&mut b, 400);
            word(&mut b, 0x100);
        }
        text(&mut b, "Selawik");
        while b.len() % 4 != 0 {
            b.push(0);
        }
        if extended {
            dword(&mut b, 0);
            dword(&mut b, 0);
            dword(&mut b, 0x50010001);
        } else {
            dword(&mut b, 0x50010001);
            dword(&mut b, 0);
        }
        for n in [219, 119, 50, 14] {
            word(&mut b, n);
        }
        if extended {
            dword(&mut b, 1);
        } else {
            word(&mut b, 1);
        }
        word(&mut b, 0xffff);
        word(&mut b, 0x80);
        text(&mut b, "OK");
        word(&mut b, 0);
        b
    }
    #[test]
    fn both_dialog_formats_preserve_font_control_id_style_and_dialog_units() {
        for extended in [false, true] {
            let bytes = fixture(extended);
            let template = unsafe { parse(bytes.as_ptr().cast(), bytes.len()) }.unwrap();
            assert_eq!(template.rect, [20, 20, 276, 140]);
            assert_eq!(template.count, 1);
            let font = template.font.unwrap();
            assert_eq!((font.points, font.weight, font.charset), (9, 400, 1));
            assert_eq!(template.items[0].id, 1);
            assert_eq!(template.items[0].rect, [219, 119, 50, 14]);
            assert!(matches!(template.items[0].class, Value::Ordinal(0x80)));
        }
    }
    #[test]
    fn every_truncation_is_rejected_without_reading_past_the_supplied_extent() {
        let bytes = fixture(true);
        for end in 0..bytes.len() {
            assert!(unsafe { parse(bytes.as_ptr().cast(), end) }.is_err());
        }
    }
}
