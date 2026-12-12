//! Expected digests are FNV-1a hashes of the same result streams recorded
//! from Windows 11 24H2 build 26100 (AMD64).

extern crate alloc;

use super::*;
use alloc::vec::Vec;

const SINGLE_DECODE: u64 = 0xc134392a57fcfd58;
const SINGLE_ENCODE: u64 = 0x2b44571bc3cdf045;
const UTF8_DECODE: u64 = 0x4d680f6f005ac816;
const COMPOSITE: u64 = 0xef8b92130a7a746a;
const DISCARD_AFTER_A: u64 = 0xac57b665f8696f7c;

const PAGES: [Page; 2] = [Page::Single(&WINDOWS_1252), Page::Single(&OEM_437)];

struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Self(0xcbf29ce484222325)
    }
    fn bytes(&mut self, data: &[u8]) {
        for &byte in data {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    fn u32(&mut self, value: u32) {
        self.bytes(&value.to_le_bytes());
    }
    fn wide(&mut self, result: Result<usize, Error>, output: &[u16]) {
        match result {
            Ok(length) => {
                self.u32(length as u32);
                for unit in &output[..length] {
                    self.bytes(&unit.to_le_bytes());
                }
            }
            Err(error) => {
                self.u32(u32::MAX);
                self.u32(error.code());
            }
        }
    }
    fn multibyte(&mut self, encoded: Encoded, output: &[u8]) {
        match encoded.result {
            Ok(length) => {
                self.u32(length as u32);
                self.bytes(&output[..length]);
            }
            Err(error) => {
                self.u32(u32::MAX);
                self.u32(error.code());
            }
        }
        self.bytes(&[encoded.used_default.map_or(0x55, u8::from)]);
    }
}

fn wide(page: Page, flags: u32, input: &[u8]) -> Result<Vec<u16>, Error> {
    let mut output = [0; 64];
    to_wide(page, flags, input, &mut output[..]).map(|length| output[..length].to_vec())
}

fn narrow(page: Page, flags: u32, input: &[u16]) -> (Result<Vec<u8>, Error>, Option<bool>) {
    let mut output = [0; 64];
    let encoded = to_multibyte(page, flags, input, &mut output[..], None);
    (
        encoded.result.map(|length| output[..length].to_vec()),
        encoded.used_default,
    )
}

#[test]
fn single_byte_decoding_matches_windows() {
    let mut hash = Fnv::new();
    let mut output = [0; 8];
    for flag_sets in [[0, 2, 4, 8, 6], [3, 5, 9, 0xa, 0xe]] {
        for page in PAGES {
            for flags in flag_sets {
                for byte in 0..=255 {
                    let result = to_wide(page, flags, &[byte][..], &mut output[..]);
                    hash.wide(result, &output);
                }
            }
        }
    }
    assert_eq!(hash.0, SINGLE_DECODE);
}

#[test]
fn single_byte_encoding_matches_windows() {
    let mut hash = Fnv::new();
    let mut output = [0; 8];
    for page in PAGES {
        for flags in [0, WC_NO_BEST_FIT_CHARS] {
            for unit in 0..=u16::MAX {
                let encoded = to_multibyte(page, flags, &[unit][..], &mut output[..], None);
                hash.multibyte(encoded, &output);
            }
        }
    }
    assert_eq!(hash.0, SINGLE_ENCODE);
}

fn utf8_corpus() -> Vec<Vec<u8>> {
    let mut corpus = Vec::new();
    for a in 0x80..=0xff {
        corpus.push([a].to_vec());
        corpus.push([a, 0x41].to_vec());
        for b in 0..=0xff {
            corpus.push([a, b, 0x41].to_vec());
        }
    }
    for a in 0xe0..0xf0 {
        for b in [0x7f, 0x80, 0x9f, 0xa0, 0xbf, 0xc0] {
            for c in [0x7f, 0x80, 0xbf, 0xc0] {
                corpus.push([a, b, c, 0x41].to_vec());
                corpus.push([a, b].to_vec());
            }
        }
    }
    for a in 0xf0..=0xff {
        for b in [0x7f, 0x80, 0x8f, 0x90, 0xbf, 0xc0] {
            for c in [0x80, 0xc0] {
                for d in [0x80, 0xc0] {
                    corpus.push([a, b, c, d, 0x41].to_vec());
                    corpus.push([a, b, c].to_vec());
                }
            }
        }
    }
    let extra: [&[u8]; 10] = [
        &[0xed, 0xa0, 0x80],
        &[0xed, 0xbf, 0xbf],
        &[0xef, 0xbf, 0xbe],
        &[0xef, 0xbf, 0xbf],
        &[0xf4, 0x8f, 0xbf, 0xbf],
        &[0xf4, 0x90, 0x80, 0x80],
        &[0xc0, 0x80],
        &[0xc1, 0xbf],
        &[0xe0, 0x80, 0x80],
        &[0xf0, 0x80, 0x80, 0x80],
    ];
    corpus.extend(extra.iter().map(|sequence| sequence.to_vec()));
    corpus
}

#[test]
fn utf8_decoding_matches_windows() {
    let mut hash = Fnv::new();
    let mut output = [0; 16];
    for sequence in utf8_corpus() {
        for flags in [0, MB_ERR_INVALID_CHARS] {
            let result = to_wide(Page::Utf8, flags, &sequence[..], &mut output[..]);
            hash.wide(result, &output);
        }
    }
    assert_eq!(hash.0, UTF8_DECODE);
}

fn cluster_corpus() -> Vec<Vec<u16>> {
    let alphabet = [
        0x61, 0x41, 0xe9, 0x3b1, 0x20, 0x0, 0x300, 0x301, 0x308, 0x304, 0x323, 0x30b, 0x5b0,
        0xd800, 0xdc00, 0x200d, 0xc5,
    ];
    let small = [0x61, 0x300, 0x308, 0x30b, 0x304, 0xd83d, 0xde00];
    let mut corpus = Vec::new();
    for length in 1..=3 {
        product(&alphabet, length, &mut Vec::new(), &mut corpus);
    }
    product(&small, 4, &mut Vec::new(), &mut corpus);
    let extra: [&[u16]; 5] = [
        &[0xd83d, 0xde00],
        &[0x61, 0xd83d, 0xde00],
        &[0xd83d, 0xde00, 0x301],
        &[0xd83d],
        &[0xde00, 0x301],
    ];
    corpus.extend(extra.iter().map(|sequence| sequence.to_vec()));
    corpus
}

fn product(alphabet: &[u16], length: usize, prefix: &mut Vec<u16>, out: &mut Vec<Vec<u16>>) {
    if prefix.len() == length {
        out.push(prefix.clone());
        return;
    }
    for &unit in alphabet {
        prefix.push(unit);
        product(alphabet, length, prefix, out);
        prefix.pop();
    }
}

#[test]
fn composite_clusters_match_windows() {
    let mut flag_sets = Vec::from([0, WC_NO_BEST_FIT_CHARS]);
    for strict in [0, WC_NO_BEST_FIT_CHARS] {
        for options in [0, 0x10, 0x20, 0x40, 0x30, 0x50, 0x60, 0x70] {
            flag_sets.push(WC_COMPOSITECHECK | strict | options);
        }
    }
    let corpus = cluster_corpus();
    let mut hash = Fnv::new();
    let mut output = [0; 64];
    for page in PAGES {
        for &flags in &flag_sets {
            for sequence in &corpus {
                let encoded = to_multibyte(page, flags, &sequence[..], &mut output[..], None);
                hash.multibyte(encoded, &output);
            }
        }
    }
    assert_eq!(hash.0, COMPOSITE);
}

#[test]
fn discarded_marks_match_windows() {
    let mut hash = Fnv::new();
    for unit in 0..=u16::MAX {
        let (result, _) = narrow(
            Page::Single(&WINDOWS_1252),
            WC_COMPOSITECHECK | WC_DISCARDNS,
            &[0x61, unit],
        );
        let bytes = result.unwrap();
        hash.u32(bytes.len() as u32);
        hash.bytes(&bytes);
    }
    assert_eq!(hash.0, DISCARD_AFTER_A);
}

#[test]
fn flags_follow_the_page() {
    let probes = (0..16).chain((4..32).map(|bit| 1 << bit));
    for flags in probes.clone() {
        let single = flags & !0xf == 0 && flags & 3 != 3;
        for page in PAGES {
            assert_eq!(wide(page, flags, b"A").is_ok(), single, "{flags:#x}");
        }
        assert_eq!(wide(Page::Utf8, flags, b"A").is_ok(), flags & !0xf == 0);
    }
    let single = [
        0, 0x200, 0x210, 0x220, 0x230, 0x240, 0x250, 0x260, 0x270, 0x400, 0x600,
    ];
    let utf8 = [
        0, 0x10, 0x20, 0x40, 0x80, 0x200, 0x210, 0x220, 0x230, 0x240, 0x250, 0x260, 0x270, 0x280,
        0x400, 0x480, 0x600,
    ];
    let extra = [
        0x210, 0x220, 0x240, 0x230, 0x250, 0x260, 0x270, 0x600, 0x480, 0x280,
    ];
    for flags in probes.chain(extra) {
        for page in PAGES {
            let (result, used) = narrow(page, flags, &[0x41]);
            assert_eq!(result.is_ok(), single.contains(&flags), "{flags:#x}");
            assert_eq!(used.is_some(), result.is_ok());
        }
        let (result, _) = narrow(Page::Utf8, flags, &[0x41]);
        assert_eq!(result.is_ok(), utf8.contains(&flags), "{flags:#x}");
    }
}

#[test]
fn short_buffers_keep_what_fits() {
    let mut output = [0x7777; 8];
    let input = "a\u{e9}\u{20ac}b".as_bytes();
    assert_eq!(
        to_wide(Page::Utf8, 0, input, &mut output[..3]),
        Err(Error::InsufficientBuffer)
    );
    assert_eq!(output[..4], [0x61, 0xe9, 0x20ac, 0x7777]);
    let mut output = [0x7777; 4];
    assert_eq!(
        to_wide(Page::Utf8, 0, "\u{1f600}".as_bytes(), &mut output[..1]),
        Err(Error::InsufficientBuffer)
    );
    assert_eq!(output[..2], [0xd83d, 0x7777]);
    let mut output = [0x7777; 4];
    assert_eq!(
        to_wide(
            Page::Single(&WINDOWS_1252),
            MB_COMPOSITE,
            &b"a\xc0b"[..],
            &mut output[..2]
        ),
        Err(Error::InsufficientBuffer)
    );
    assert_eq!(output[..3], [0x61, 0x41, 0x7777]);

    let mut output = [0x77; 8];
    let encoded = to_multibyte(
        Page::Utf8,
        0,
        &[0x61, 0xe9, 0x20ac][..],
        &mut output[..5],
        None,
    );
    assert_eq!(encoded.result, Err(Error::InsufficientBuffer));
    assert_eq!(encoded.used_default, None);
    assert_eq!(output[..6], [0x61, 0xc3, 0xa9, 0x77, 0x77, 0x77]);
    let input = [0x61, 0x62, 0xd800, 0x63, 0x100];
    let page = Page::Single(&WINDOWS_1252);
    let encoded = to_multibyte(page, 0, &input[..], &mut output[..1], None);
    assert_eq!(
        (encoded.result, encoded.used_default),
        (Err(Error::InsufficientBuffer), Some(false))
    );
    let encoded = to_multibyte(page, 0, &input[..], &mut output[..3], None);
    assert_eq!(
        (encoded.result, encoded.used_default),
        (Err(Error::InsufficientBuffer), Some(true))
    );
}

#[test]
fn invalid_input_completes_before_failing() {
    let mut output = [0x7777; 8];
    assert_eq!(
        to_wide(
            Page::Utf8,
            MB_ERR_INVALID_CHARS,
            &b"ab\xffcd"[..],
            &mut output[..]
        ),
        Err(Error::NoUnicodeTranslation)
    );
    assert_eq!(output[..6], [0x61, 0x62, 0xfffd, 0x63, 0x64, 0x7777]);
    assert_eq!(
        to_wide(
            Page::Utf8,
            MB_ERR_INVALID_CHARS,
            &b"ab\xffcd"[..],
            &mut output[..3]
        ),
        Err(Error::InsufficientBuffer)
    );
    assert_eq!(
        to_wide(
            Page::Utf8,
            MB_ERR_INVALID_CHARS,
            &b"ab\xffcd"[..],
            &mut Count
        ),
        Err(Error::NoUnicodeTranslation)
    );
    let mut output = [0x77; 8];
    let encoded = to_multibyte(
        Page::Utf8,
        WC_ERR_INVALID_CHARS,
        &[0x61, 0x62, 0xd800, 0x63][..],
        &mut output[..],
        Some(b'x'),
    );
    assert_eq!(encoded.result, Err(Error::NoUnicodeTranslation));
    assert_eq!(encoded.used_default, Some(true));
    assert_eq!(output[..7], [0x61, 0x62, 0xef, 0xbf, 0xbd, 0x63, 0x77]);
}

#[test]
fn counts_and_defaults() {
    let page = Page::Single(&WINDOWS_1252);
    let input = [0x61, 0x62, 0xd800, 0x63, 0x100];
    let encoded = to_multibyte(page, 0, &input[..], &mut Count, None);
    assert_eq!((encoded.result, encoded.used_default), (Ok(5), Some(true)));
    let encoded = to_multibyte(page, 0, &input[..2], &mut Count, None);
    assert_eq!((encoded.result, encoded.used_default), (Ok(2), Some(false)));
    let encoded = to_multibyte(Page::Utf8, 0, &input[..4], &mut Count, None);
    assert_eq!((encoded.result, encoded.used_default), (Ok(6), Some(true)));
    assert_eq!(to_wide(Page::Utf8, 0, &b"a\xc3\xa9"[..], &mut Count), Ok(2));

    let mut output = [0; 4];
    for (default, byte) in [
        (Some(b'x'), b'x'),
        (Some(0xe9), 0xe9),
        (Some(0), 0),
        (None, b'?'),
    ] {
        for page in PAGES {
            let encoded = to_multibyte(page, 0, &[0x4e00][..], &mut output[..], default);
            assert_eq!((encoded.result, encoded.used_default), (Ok(1), Some(true)));
            assert_eq!(output[0], byte);
        }
    }
    // A best-fit mapping does not count as a default character.
    assert_eq!(
        narrow(page, 0, &[0x100]),
        (Ok([b'A'].to_vec()), Some(false))
    );
    assert_eq!(
        narrow(page, WC_NO_BEST_FIT_CHARS, &[0x100]),
        (Ok([b'?'].to_vec()), Some(true))
    );
    // UTF-8 ignores lpDefaultChar and the composite options.
    let encoded = to_multibyte(
        Page::Utf8,
        0x240,
        &[0x65, 0x30b][..],
        &mut output[..],
        Some(b'x'),
    );
    assert_eq!((encoded.result, encoded.used_default), (Ok(3), Some(false)));
    assert_eq!(output[..3], [0x65, 0xcc, 0x8b]);
    // Every unit of a discarded cluster is dropped without an error.
    let discard = WC_COMPOSITECHECK | WC_DISCARDNS;
    assert_eq!(
        narrow(page, discard, &[0x300, 0x300]),
        (Ok(Vec::new()), Some(false))
    );
}

#[test]
fn utf8_surrogates_and_noncharacters() {
    let cases: [(&[u16], &[u8]); 7] = [
        (&[0xd800, 0xdc00], &[0xf0, 0x90, 0x80, 0x80]),
        (&[0xdbff, 0xdfff], &[0xf4, 0x8f, 0xbf, 0xbf]),
        (&[0xdc00, 0xd800], &[0xef, 0xbf, 0xbd, 0xef, 0xbf, 0xbd]),
        (
            &[0xd800, 0xd800, 0xdc00],
            &[0xef, 0xbf, 0xbd, 0xf0, 0x90, 0x80, 0x80],
        ),
        (&[0xfffe], &[0xef, 0xbf, 0xbe]),
        (&[0xffff], &[0xef, 0xbf, 0xbf]),
        (&[0xfeff], &[0xef, 0xbb, 0xbf]),
    ];
    for (input, expected) in cases {
        let (result, _) = narrow(Page::Utf8, 0, input);
        assert_eq!(result.unwrap(), expected);
    }
}

#[test]
fn page_identifiers() {
    for id in [1252, 437, 65001] {
        assert_eq!(Page::from_id(id).map(Page::id), Some(id));
    }
    for id in [0, 1, 2, 3, 42, 850, 65000, 65002, 1200] {
        assert!(Page::from_id(id).is_none());
    }
    assert_eq!(WINDOWS_1252.encode_exact(0x20ac), Some(0x80));
    assert_eq!(WINDOWS_1252.encode_exact(0x100), None);
    assert_eq!(OEM_437.decode(0x80), 0xc7);
}

/// Byte storage shared by a source and a target, as overlapping caller
/// buffers are.
struct Memory(core::cell::RefCell<[u8; 48]>);

struct Bytes<'a>(&'a Memory, usize);
struct Units<'a>(&'a Memory, usize);

impl Source<u8> for Bytes<'_> {
    fn len(&self) -> usize {
        8
    }
    fn at(&self, index: usize) -> u8 {
        self.0.0.borrow()[self.1 + index]
    }
}

impl Target<u8> for Bytes<'_> {
    fn capacity(&self) -> usize {
        8
    }
    fn put(&mut self, index: usize, value: u8) {
        self.0.0.borrow_mut()[self.1 + index] = value;
    }
}

impl Source<u16> for Units<'_> {
    fn len(&self) -> usize {
        8
    }
    fn at(&self, index: usize) -> u16 {
        let at = self.1 + 2 * index;
        let memory = self.0.0.borrow();
        u16::from_le_bytes([memory[at], memory[at + 1]])
    }
}

impl Target<u16> for Units<'_> {
    fn capacity(&self) -> usize {
        8
    }
    fn put(&mut self, index: usize, value: u16) {
        let at = self.1 + 2 * index;
        self.0.0.borrow_mut()[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

#[test]
fn overlapping_buffers_convert_as_a_forward_stream() {
    // Windows results for "abcdefgh" at offset 8 with the output displaced
    // by the given number of bytes; the dump starts at the lower buffer.
    let wide = [
        (1252, 1, "6161006100000061000000000000006100000000"),
        (65001, 4, "6162636461006200630064006100000062000000"),
        (1252, -2, "6100620063000000000000000000000000000000"),
    ];
    for (page, offset, dump) in wide {
        let memory = Memory(core::cell::RefCell::new([0; 48]));
        memory.0.borrow_mut()[8..16].copy_from_slice(b"abcdefgh");
        let target = (8 + offset) as usize;
        let page = Page::from_id(page).unwrap();
        assert_eq!(
            to_wide(page, 0, &Bytes(&memory, 8), &mut Units(&memory, target)),
            Ok(8)
        );
        let start = 8.min(target);
        assert_eq!(memory.0.borrow()[start..start + 20], hex(dump)[..]);
    }
    let narrow = [
        (1252, 4, Ok(8), "6100620061623f3f656667686700680000000000"),
        (
            65001,
            4,
            Err(Error::InsufficientBuffer),
            "610062006162e689a1e8a7a66700680000000000",
        ),
        (1252, -2, Ok(8), "6162636465666768640065006600670068000000"),
    ];
    for (page, offset, result, dump) in narrow {
        let memory = Memory(core::cell::RefCell::new([0; 48]));
        for (index, unit) in (0x61..0x69u16).enumerate() {
            memory.0.borrow_mut()[8 + 2 * index..10 + 2 * index]
                .copy_from_slice(&unit.to_le_bytes());
        }
        let target = (8 + offset) as usize;
        let page = Page::from_id(page).unwrap();
        let encoded = to_multibyte(
            page,
            0,
            &Units(&memory, 8),
            &mut Bytes(&memory, target),
            None,
        );
        assert_eq!(encoded.result, result);
        let start = 8.min(target);
        assert_eq!(memory.0.borrow()[start..start + 20], hex(dump)[..]);
    }
}
