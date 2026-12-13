//! Checked VS_VERSIONINFO block traversal. All offsets are relative to the
//! beginning of the root. Binary lengths are bytes, text lengths UTF-16 units.
//! https://learn.microsoft.com/windows/win32/menurc/vs-versioninfo

struct Block<'a> {
    key: &'a [u8],
    value: usize,
    length: usize,
    children: usize,
    end: usize,
}

fn word(bytes: &[u8], pos: usize) -> Option<usize> {
    Some(u16::from_le_bytes(bytes.get(pos..pos + 2)?.try_into().ok()?) as usize)
}

impl<'a> Block<'a> {
    fn parse(bytes: &'a [u8], start: usize) -> Option<Self> {
        let end = start + word(bytes, start)?;
        let bytes = bytes.get(..end)?;
        let length = word(bytes, start + 2)?;
        let unit = match word(bytes, start + 4)? {
            0 => 1,
            1 => 2,
            _ => return None,
        };
        let mut stop = start + 6;
        while word(bytes, stop)? != 0 {
            stop += 2;
        }
        let key = &bytes[start + 6..stop];
        let value = (stop + 2).next_multiple_of(4);
        let limit = value + length * unit;
        if length > 0 && limit > end {
            return None;
        }
        Some(Self {
            key,
            value: value.min(end),
            length,
            children: limit.next_multiple_of(4),
            end,
        })
    }

    fn matches(&self, name: impl Iterator<Item = u16>) -> bool {
        let fold = |c: u16| if (97..=122).contains(&c) { c - 32 } else { c };
        self.key
            .chunks_exact(2)
            .map(|p| fold(u16::from_le_bytes([p[0], p[1]])))
            .eq(name.map(fold))
    }
}

/// Return the byte offset and original wValueLength of a named value.
/// Each child must fit inside its parent, including the complete UTF-16 key.
pub fn query(data: &[u8], path: &[u16]) -> Option<(usize, usize)> {
    let mut node = Block::parse(data, 0)?;
    if !node.matches("VS_VERSION_INFO".encode_utf16()) {
        return None;
    }
    for component in path.split(|&v| v == 92).filter(|s| !s.is_empty()) {
        let mut at = node.children;
        loop {
            let child = Block::parse(data.get(..node.end)?, at)?;
            if child.matches(component.iter().copied()) {
                node = child;
                break;
            }
            at = child.end.next_multiple_of(4);
        }
    }
    Some((node.value, node.length))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;
    fn block(name: &str, value: &[u8], text: bool, children: &[Vec<u8>]) -> Vec<u8> {
        let mut out = std::vec![
            0,
            0,
            (value.len() >> (text as usize)) as u8,
            0,
            text as u8,
            0
        ];
        for u in name.encode_utf16().chain([0]) {
            out.extend(u.to_le_bytes());
        }
        out.resize(out.len().next_multiple_of(4), 0);
        out.extend(value);
        for child in children {
            out.resize(out.len().next_multiple_of(4), 0);
            out.extend(child);
        }
        let len = (out.len() as u16).to_le_bytes();
        out[..2].copy_from_slice(&len);
        out
    }
    #[test]
    fn version_paths_respect_units_alignment_and_parent_bounds() {
        let string = block("ProductName", b"A\0B\0\0\0", true, &[]);
        let table = block("040904b0", &[], true, &[string]);
        let strings = block("StringFileInfo", &[], true, &[table]);
        let pairs = block("Translation", &[9, 4, 176, 4], false, &[]);
        let vars = block("VarFileInfo", &[], true, &[pairs]);
        let mut data = block("VS_VERSION_INFO", &[3; 52], false, &[strings, vars]);
        let path = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        assert_eq!(query(&data, &[92]), Some((40, 52)));
        let (p, n) = query(&data, &path(r"\StringFileInfo\040904B0\ProductName")).unwrap();
        assert_eq!(n, 3);
        assert_eq!(&data[p..p + 6], b"A\0B\0\0\0");
        let (p, n) = query(&data, &path(r"\VarFileInfo\Translation")).unwrap();
        assert_eq!(&data[p..p + n], &[9, 4, 176, 4]);
        assert!(query(&data, &path(r"\Missing")).is_none());
        for len in 0..data.len() {
            assert!(query(&data[..len], &[92]).is_none());
        }
        data[92..94].copy_from_slice(&0u16.to_le_bytes());
        assert!(query(&data, &path(r"\VarFileInfo")).is_none());
        data[92..94].copy_from_slice(&u16::MAX.to_le_bytes());
        assert!(query(&data, &path(r"\VarFileInfo")).is_none());
    }
}
