//! RFC 1035 IPv4 stub resolver. One unicast question per exchange.
//! No cache. Ignore unrelated, malformed and truncated datagrams.
use super::{Ip, unicast, wire::be16};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    Address(Ip),
    NotFound,
    Retry,
}

#[derive(Clone, Copy)]
struct Name {
    bytes: [u8; 255],
    len: usize,
}

impl Name {
    const fn new() -> Self {
        Self {
            bytes: [0; 255],
            len: 0,
        }
    }

    fn push(&mut self, label: &[u8]) -> Option<()> {
        if label.is_empty() || label.len() > 63 || self.len + label.len() + 2 > 255 {
            return None;
        }
        self.bytes[self.len] = label.len() as u8;
        self.len += 1;
        self.bytes[self.len..self.len + label.len()].copy_from_slice(label);
        self.len += label.len();
        Some(())
    }

    fn read(data: &[u8], at: &mut usize) -> Option<Self> {
        let mut name = Self::new();
        let mut pos = *at;
        let mut end = None;
        // A pointer must point back to a prior occurrence. Also bound
        // total hops so a pointer into an earlier label cannot loop.
        for _ in 0..144 {
            let size = usize::from(*data.get(pos)?);
            if size == 0 {
                *at = end.unwrap_or(pos + 1);
                return Some(name);
            }
            if size & 0xc0 == 0xc0 {
                let target = usize::from(be16(data, pos)? & 0x3fff);
                if target < 12 || target >= pos {
                    return None;
                }
                end.get_or_insert(pos + 2);
                pos = target;
            } else {
                pos += 1;
                name.push(data.get(pos..pos + size)?)?;
                pos += size;
            }
        }
        None
    }

    fn matches(&self, other: &Self) -> bool {
        self.bytes[..self.len].eq_ignore_ascii_case(&other.bytes[..other.len])
    }
}

pub(super) struct Question {
    id: u16,
    name: Name,
}

impl Question {
    pub fn new(id: u16, text: &[u8]) -> Option<Self> {
        let mut name = Name::new();
        for label in text
            .strip_suffix(b".")
            .unwrap_or(text)
            .split(|b| *b == b'.')
        {
            if label.starts_with(b"-")
                || label.ends_with(b"-")
                || !label
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
            {
                return None;
            }
            name.push(label)?;
        }
        Some(Self { id, name })
    }

    pub fn encode(&self, out: &mut [u8]) -> Option<usize> {
        let n = 12 + self.name.len + 1;
        let out = out.get_mut(..n + 4)?;
        out.fill(0);
        out[..2].copy_from_slice(&self.id.to_be_bytes());
        out[2] = 1;
        out[5] = 1;
        out[12..n - 1].copy_from_slice(&self.name.bytes[..self.name.len]);
        out[n..].copy_from_slice(&[0, 1, 0, 1]);
        Some(out.len())
    }

    pub fn decode(&self, data: &[u8]) -> Option<Answer> {
        let flags = be16(data, 2)?;
        if data.len() > 512
            || be16(data, 0)? != self.id
            || flags & 0xfa40 != 0x8000
            || be16(data, 4)? != 1
        {
            return None;
        }
        let mut at = 12;
        if !self.name.matches(&Name::read(data, &mut at)?) || data.get(at..at + 4)? != [0, 1, 0, 1]
        {
            return None;
        }
        at += 4;
        match flags & 15 {
            0 => {}
            3 => return Some(Answer::NotFound),
            _ => return Some(Answer::Retry),
        }
        let mut expected = self.name;
        let mut answer = None;
        for _ in 0..be16(data, 6)? {
            let owner = Name::read(data, &mut at)?;
            let kind = be16(data, at)?;
            let class = be16(data, at + 2)?;
            let len = usize::from(be16(data, at + 8)?);
            at += 10;
            let value = data.get(at..at + len)?;
            if class == 1 && owner.matches(&expected) {
                match kind {
                    1 if answer.is_none() => {
                        let ip: Ip = value.try_into().ok()?;
                        if unicast(ip) || ip[0] == 127 {
                            answer = Some(Answer::Address(ip));
                        }
                    }
                    5 if answer.is_none() => {
                        let mut cursor = at;
                        expected = Name::read(data, &mut cursor)?;
                        if cursor != at + len {
                            return None;
                        }
                    }
                    _ => {}
                }
            }
            at += len;
        }
        Some(answer.unwrap_or(Answer::NotFound))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_question_compression_and_bounds() {
        let q = Question::new(73, b"dev.example.").unwrap();
        let mut message = [0; 512];
        let n = q.encode(&mut message).unwrap();
        assert_eq!(&message[12..n], b"\x03dev\x07example\0\0\x01\0\x01");
        message[2] = 0x81;
        message[7] = 2;
        let records = b"\xc0\x0c\0\x05\0\x01\0\0\0\x04\0\x06\x03lab\xc0\x10\x03lab\xc0\x10\0\x01\0\x01\0\0\0\x04\0\x04\x0a\0\x02\x02";
        let end = n + records.len();
        message[n..end].copy_from_slice(records);
        for size in 0..end {
            assert_eq!(q.decode(&message[..size]), None);
        }
        assert_eq!(
            q.decode(&message[..end]),
            Some(Answer::Address([10, 0, 2, 2]))
        );
        message[n + 1] = n as u8;
        assert_eq!(q.decode(&message[..end]), None);
        message[n + 1] = 12;
        for offset in [0, 2, 13, n + 1] {
            message[offset] ^= 2;
            assert_eq!(q.decode(&message[..end]), None);
            message[offset] ^= 2;
        }
        assert!(Question::new(0, &[b'x'; 64]).is_none());
        assert!(Question::new(0, b"x..y").is_none());
    }
}
