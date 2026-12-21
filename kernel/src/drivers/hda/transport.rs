//! Synchronous CORB/RIRB transport for initialization and jack sensing.
//! Unsolicited responses and interrupt delivery stay disabled.
use super::*;

impl wire::codec::Bus for Controller {
    fn verb(&mut self, cad: u8, node: u8, payload: u32) -> Result<u32> {
        let r = &self.regs;
        let next = self.pointer.wrapping_add(1);
        let command = (u32::from(cad) << 28) | (u32::from(node) << 20) | payload;
        let buf = self.dma.as_ptr();
        // One outstanding command at a time. Both hardware pointers start
        // at zero, and advance before access. DMA memory is coherent on x86.
        unsafe {
            addr_of_mut!((*buf).commands)
                .cast::<u32>()
                .add(next as usize)
                .write_volatile(command);
        }
        fence(Ordering::SeqCst);
        r.set_word(CORB + 8, u16::from(next));
        if !self.wait(50, || r.word(RIRB + 8) as u8 == next) {
            let _ = writeln!(
                Serial::emergency(),
                "deados: HDA timeout command={command:#x} rp={} wp={}",
                r.word(CORB + 10),
                r.word(RIRB + 8)
            );
            return Err("codec timeout");
        }
        fence(Ordering::Acquire);
        let entry = unsafe {
            addr_of_mut!((*buf).responses)
                .cast::<u64>()
                .add(next as usize)
                .read_volatile()
        };
        if r.byte(CORB + 13) & 1 != 0
            || r.byte(RIRB + 13) & 4 != 0
            || (entry >> 32) & 31 != u64::from(cad)
        {
            return Err("invalid codec response");
        }
        self.pointer = next;
        r.set_byte(RIRB + 13, 1);
        Ok(entry as u32)
    }

    fn wait_ms(&mut self, ms: u64) {
        self.delay(ms);
    }
}
