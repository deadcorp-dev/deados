//! Intel render-engine backend for deados_abi::graphics::frame. Each
//! graphics generation has its own encoder from validated frame commands
//! to batch buffers. The platform allocates, pins and maps every object
//! and resolves addresses: an encoder never sees CPU or physical memory,
//! and no caller value becomes a command, shader or address.
pub mod backend;
pub mod gfx6;
pub mod gtt;

/// GPU objects a batch refers to. The platform keeps each one resident at
/// one address until the batch that names it has completed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Object {
    /// The batch itself: commands, then dynamic state, surface state and
    /// vertices allocated downward from its end.
    Batch,
    /// The fixed fragment programs, written once by the platform.
    Programs,
    /// 64 bytes the render engine writes for flush workarounds. Nothing
    /// reads them; a batch never writes its own object.
    Scratch,
    Color(u16),
    Depth(u16),
    Texture(u16),
    /// The platform's linear scanout, named by its GTT address as the
    /// delta. Only a present writes it.
    Scanout,
    /// The backend's copy of the last present.
    Shadow,
}

/// Address resolution for one batch.
pub trait Space {
    /// The value to store at byte `at` of the batch for byte `delta` of
    /// `object`. `write` marks objects the render engine writes.
    fn address(&mut self, at: usize, object: Object, delta: u32, write: bool) -> u32;
}

/// One batch object: commands grow from the start, state from the end.
pub struct Batch<'a, S> {
    words: &'a mut [u32],
    head: usize,
    tail: usize,
    space: &'a mut S,
}

/// Commands kept free for the end of the batch.
const RESERVE: usize = 32;

impl<'a, S: Space> Batch<'a, S> {
    pub fn new(words: &'a mut [u32], space: &'a mut S) -> Self {
        let tail = words.len();
        Self {
            words,
            head: 0,
            tail,
            space,
        }
    }

    /// Command bytes to execute. Valid after the encoder ends the batch.
    pub fn length(&self) -> usize {
        self.head * 4
    }

    /// Free words between commands and state, less the end reserve.
    fn room(&self) -> usize {
        (self.tail - self.head).saturating_sub(RESERVE)
    }

    fn cmd(&mut self, words: &[u32]) -> usize {
        let at = self.head;
        self.words[at..at + words.len()].copy_from_slice(words);
        self.head += words.len();
        at
    }

    /// Words at the end of the batch, aligned to `align` bytes.
    fn alloc(&mut self, words: usize, align: usize) -> usize {
        let start = (self.tail - words) & !(align / 4 - 1);
        debug_assert!(start >= self.head + RESERVE);
        self.tail = start;
        self.words[start..start + words].fill(0);
        start
    }

    fn state(&mut self, words: &[u32], align: usize) -> u32 {
        let at = self.alloc(words.len(), align);
        self.words[at..at + words.len()].copy_from_slice(words);
        (at * 4) as u32
    }

    fn reloc(&mut self, word: usize, object: Object, delta: u32, write: bool) {
        self.words[word] = self.space.address(word * 4, object, delta, write);
    }
}
