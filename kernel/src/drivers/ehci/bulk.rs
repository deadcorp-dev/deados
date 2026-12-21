//! Continuous asynchronous bulk transfers. Each pipe keeps its hardware
//! toggle and one inactive tail across EP0, disk I/O and topology changes.
use super::*;

const COUNT: usize = 8;
const BUFFER: usize = 2048;
pub(super) const SIZE: usize = 4096 + 2 * COUNT * BUFFER;

fn rx(base: usize, i: usize) -> usize {
    base + 384 + i * 64
}
fn tx(base: usize, i: usize) -> usize {
    rx(base, COUNT) + i * 128
}
fn next(i: usize) -> usize {
    (i + 1) % COUNT
}
fn arm_rx(base: usize, d: &Dma, i: usize, size: usize) {
    d.td(
        rx(base, i),
        d.bus(rx(base, next(i))),
        base + 4096 + i * BUFFER,
        wire::token(size, wire::IN | wire::IOC),
    );
}

pub(super) struct Pipes<const BASE: usize> {
    size: usize,
    delimiter: Option<usize>,
    read: usize,
    sent: usize,
    tail: usize,
    sizes: [usize; COUNT],
}

impl<const BASE: usize> Pipes<BASE> {
    pub(super) const RX: usize = BASE + 256;
    pub(super) const TX: usize = BASE + 320;

    pub(super) fn new(
        d: &Dma,
        mut input: [u32; 2],
        mut output: [u32; 2],
        delimiter: Option<usize>,
        size: usize,
    ) -> Self {
        const {
            assert!(BASE % 4096 == 0 && 384 + COUNT * 192 <= 4096 && 4096 % BUFFER == 0);
        }
        assert!((1..=BUFFER).contains(&size));
        for i in 0..COUNT {
            d.write(tx(BASE, i) + 8, 0);
            d.write(rx(BASE, i) + 8, 0);
            if i + 1 < COUNT {
                arm_rx(BASE, d, i, size);
            }
        }
        input[0] |= 1 << 15;
        output[0] &= !(1 << 15);
        d.head(Self::TX, d.bus(Self::RX) | 2, output, tx(BASE, 0));
        d.head(Self::RX, d.bus(Self::TX) | 2, input, rx(BASE, 0));
        Self {
            size,
            delimiter,
            read: 0,
            sent: 0,
            tail: 0,
            sizes: [0; COUNT],
        }
    }

    pub(super) fn writable(&self) -> bool {
        next(self.tail) != self.sent
    }

    pub(super) fn reap(&mut self, d: &Dma) -> Result<()> {
        while self.sent != self.tail {
            let at = tx(BASE, self.sent);
            let len = self.sizes[self.sent];
            let token = d.read(at + 8);
            if token & wire::ACTIVE != 0 {
                break;
            }
            if wire::transferred(len, token) != Some(len) {
                return Err("bulk transmit");
            }
            if self.delimiter.is_some_and(|n| len % n == 0) {
                let end = d.read(at + 64 + 8);
                if end & wire::ACTIVE != 0 {
                    break;
                }
                if wire::transferred(0, end) != Some(0) {
                    return Err("bulk transmit delimiter");
                }
            }
            fence(Ordering::Acquire);
            self.sent = next(self.sent);
        }
        Ok(())
    }

    pub(super) fn send(&mut self, d: &Dma, frame: &[u8]) -> bool {
        let i = self.tail;
        if next(i) == self.sent || !(1..=BUFFER).contains(&frame.len()) {
            return false;
        }
        let buf = BASE + 4096 + (COUNT + i) * BUFFER;
        for (j, chunk) in frame.chunks(4).enumerate() {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            d.write(buf + 4 * j, u32::from_le_bytes(word));
        }
        self.sizes[i] = frame.len();
        self.tail = next(i);
        let mut link = d.bus(tx(BASE, self.tail));
        // ECM 3.3. A short packet delimits each segment, even when the
        // last data packet is full. Publish the optional ZLP first.
        if self.delimiter.is_some_and(|n| frame.len() % n == 0) {
            d.td(tx(BASE, i) + 64, link, buf, wire::token(0, wire::IOC));
            link = d.bus(tx(BASE, i) + 64);
        }
        d.td(tx(BASE, i), link, buf, wire::token(frame.len(), wire::IOC));
        true
    }

    pub(super) fn recv(&mut self, d: &Dma, out: &mut [u8]) -> Result<Option<usize>> {
        let i = self.read;
        let token = d.read(rx(BASE, i) + 8);
        if token & wire::ACTIVE != 0 {
            return Ok(None);
        }
        fence(Ordering::Acquire);
        let len = wire::transferred(self.size, token).ok_or("bulk receive")?;
        // A full buffer has no frame delimiter. Do not accept its suffix
        // as a new frame on the next descriptor.
        if len == BUFFER && self.delimiter.is_some() {
            return Err("bulk missing delimiter");
        }
        if len <= out.len() {
            d.copy(BASE + 4096 + i * BUFFER, &mut out[..len]);
        }
        self.read = next(i);
        arm_rx(BASE, d, (i + COUNT - 1) % COUNT, self.size);
        Ok(Some(len))
    }
}
