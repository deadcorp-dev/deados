//! Application manifest compatibility levels.
//!
//! Contract: the application manifest `compatibility` section and its
//! `supportedOS` element. NT 10 reports a version no newer than Windows 8 to
//! a process whose manifest names neither Windows 8.1 nor Windows 10.

/// The newest Windows release a process manifest declares support for, as
/// far as version reporting distinguishes them.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Level {
    Windows8 = 1,
    Windows81 = 2,
    Windows10 = 3,
}

impl Level {
    /// The level stored by [`Level::index`], if any.
    pub fn from_index(index: u8) -> Option<Self> {
        match index {
            1 => Some(Level::Windows8),
            2 => Some(Level::Windows81),
            3 => Some(Level::Windows10),
            _ => None,
        }
    }
    /// A nonzero compact form for caching.
    pub fn index(self) -> u8 {
        self as u8
    }
    /// The version reported at this level when the real version is newer.
    pub fn ceiling(self) -> Option<(u32, u32, u32)> {
        match self {
            Level::Windows8 => Some((6, 2, 9200)),
            Level::Windows81 => Some((6, 3, 9600)),
            Level::Windows10 => None,
        }
    }
}

/// Manifest text as single-byte units. A UTF-16LE manifest starts with its
/// byte order mark. Non-ASCII units never match the ASCII syntax read here.
struct Text<'a> {
    bytes: &'a [u8],
    wide: bool,
}

impl Text<'_> {
    fn new(bytes: &[u8]) -> Text<'_> {
        match bytes {
            [0xff, 0xfe, rest @ ..] => Text {
                bytes: rest,
                wide: true,
            },
            [0xef, 0xbb, 0xbf, rest @ ..] => Text {
                bytes: rest,
                wide: false,
            },
            _ => Text { bytes, wide: false },
        }
    }
    fn len(&self) -> usize {
        if self.wide {
            self.bytes.len() / 2
        } else {
            self.bytes.len()
        }
    }
    fn at(&self, index: usize) -> u8 {
        if !self.wide {
            return self.bytes.get(index).copied().unwrap_or(0);
        }
        match self.bytes.get(index * 2..index * 2 + 2) {
            Some(&[low, 0]) => low,
            _ => 0,
        }
    }
    fn starts(&self, index: usize, pattern: &[u8]) -> bool {
        index + pattern.len() <= self.len()
            && pattern
                .iter()
                .enumerate()
                .all(|(i, &b)| self.at(index + i) == b)
    }
    fn find(&self, from: usize, pattern: &[u8]) -> Option<usize> {
        (from..self.len()).find(|&index| self.starts(index, pattern))
    }
    fn eq_ignore_case(&self, start: usize, end: usize, expected: &[u8]) -> bool {
        end - start == expected.len()
            && (start..end).all(|i| self.at(i).eq_ignore_ascii_case(&expected[i - start]))
    }
}

fn space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

/// The highest compatibility level named by `supportedOS` elements outside
/// comments, processing instructions and CDATA sections.
pub fn supported(bytes: &[u8]) -> Level {
    const WINDOWS_10: &[u8] = b"{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}";
    const WINDOWS_81: &[u8] = b"{1f676c76-80e1-4239-95bb-83d0f6d0da78}";
    let text = Text::new(bytes);
    let mut level = Level::Windows8;
    let mut at = 0;
    while let Some(open) = text.find(at, b"<") {
        let skipped = [
            (&b"<!--"[..], &b"-->"[..]),
            (b"<![CDATA[", b"]]>"),
            (b"<?", b"?>"),
        ]
        .into_iter()
        .find(|(start, _)| text.starts(open, start));
        if let Some((_, end)) = skipped {
            match text.find(open, end) {
                Some(close) => at = close + end.len(),
                None => break,
            }
            continue;
        }
        // Element name, ignoring any namespace prefix.
        let mut index = open + 1;
        let name_start = index;
        while index < text.len() && !space(text.at(index)) && !matches!(text.at(index), b'/' | b'>')
        {
            index += 1;
        }
        let local = (name_start..index)
            .rev()
            .find(|&i| text.at(i) == b':')
            .map_or(name_start, |colon| colon + 1);
        let element = index - local == 11 && text.starts(local, b"supportedOS");
        // Attributes until the end of the tag; quoted values may hold '>'.
        loop {
            while index < text.len() && space(text.at(index)) {
                index += 1;
            }
            if index >= text.len() || matches!(text.at(index), b'>' | b'/') {
                break;
            }
            let attribute = index;
            while index < text.len()
                && !space(text.at(index))
                && !matches!(text.at(index), b'=' | b'>')
            {
                index += 1;
            }
            let attribute_end = index;
            while index < text.len() && space(text.at(index)) {
                index += 1;
            }
            if text.at(index) != b'=' {
                continue;
            }
            index += 1;
            while index < text.len() && space(text.at(index)) {
                index += 1;
            }
            let quote = text.at(index);
            if !matches!(quote, b'"' | b'\'') {
                break;
            }
            let value = index + 1;
            let Some(value_end) = (value..text.len()).find(|&i| text.at(i) == quote) else {
                return level;
            };
            index = value_end + 1;
            if element && attribute_end - attribute == 2 && text.starts(attribute, b"Id") {
                if text.eq_ignore_case(value, value_end, WINDOWS_10) {
                    level = level.max(Level::Windows10);
                } else if text.eq_ignore_case(value, value_end, WINDOWS_81) {
                    level = level.max(Level::Windows81);
                }
            }
        }
        at = match text.find(index, b">") {
            Some(close) => close + 1,
            None => break,
        };
    }
    level
}

#[cfg(test)]
mod tests {
    use super::{Level, supported};
    use alloc::{format, string::String, vec::Vec};

    const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">"#;

    fn manifest(body: &str) -> String {
        format!("{HEAD}{body}</assembly>")
    }

    #[test]
    fn manifest_levels_follow_supported_os_entries() {
        assert_eq!(supported(b""), Level::Windows8);
        assert_eq!(
            supported(manifest("<trustInfo/>").as_bytes()),
            Level::Windows8
        );
        let win7 = r#"<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
            <supportedOS Id="{35138b9a-5d96-4fbd-8e2d-a2440225f93a}"/></application></compatibility>"#;
        assert_eq!(supported(manifest(win7).as_bytes()), Level::Windows8);
        let win81 = win7.replace(
            "35138b9a-5d96-4fbd-8e2d-a2440225f93a",
            "1F676C76-80E1-4239-95BB-83D0F6D0DA78",
        );
        assert_eq!(supported(manifest(&win81).as_bytes()), Level::Windows81);
        // Winamp 5.9.2 spelling: prefixed elements, separate end tags.
        let prefixed = r#"<ms_compatibility:compatibility xmlns:ms_compatibility="urn:schemas-microsoft-com:compatibility.v1"><ms_compatibility:application>
            <ms_compatibility:supportedOS Id="{1f676c76-80e1-4239-95bb-83d0f6d0da78}"></ms_compatibility:supportedOS>
            <ms_compatibility:supportedOS Id='{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}'></ms_compatibility:supportedOS>
            </ms_compatibility:application></ms_compatibility:compatibility>"#;
        assert_eq!(supported(manifest(prefixed).as_bytes()), Level::Windows10);
    }

    #[test]
    fn manifest_scan_ignores_comments_and_other_attributes() {
        // The Visual Studio template lists each entry commented out.
        let commented = r#"<compatibility><application>
            <!--<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}" />-->
            <supportedOS Id="{1f676c76-80e1-4239-95bb-83d0f6d0da78}" /></application></compatibility>"#;
        assert_eq!(supported(manifest(commented).as_bytes()), Level::Windows81);
        let other = r#"<description Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
            <supportedOS id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}" note="a > b"/>"#;
        assert_eq!(supported(manifest(other).as_bytes()), Level::Windows8);
        let wide: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain(
                manifest(r#"<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>"#)
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes),
            )
            .collect();
        assert_eq!(supported(&wide), Level::Windows10);
    }
}
