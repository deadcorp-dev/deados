//! Immutable RAM-file backing donated by the boot loader. This driver grants
//! copied byte reads or an immutable image loan; it implies no disk durability.
use core::fmt;
#[derive(Clone, Copy)]
pub struct Source<'a> {
    bytes: &'a [u8],
}
impl fmt::Debug for Source<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BootFile")
            .field("bytes", &self.bytes.len())
            .finish()
    }
}
impl<'a> Source<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }
    pub fn len(self) -> u64 {
        self.bytes.len() as u64
    }
    pub fn is_empty(self) -> bool {
        self.bytes.is_empty()
    }
    pub fn bytes(self) -> &'a [u8] {
        self.bytes
    }
    pub fn read_at(self, offset: u64, output: &mut [u8]) -> usize {
        let Ok(at) = usize::try_from(offset) else {
            return 0;
        };
        let Some(bytes) = self.bytes.get(at..) else {
            return 0;
        };
        let count = output.len().min(bytes.len());
        output[..count].copy_from_slice(&bytes[..count]);
        count
    }
}
