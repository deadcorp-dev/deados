//! A local null-modem pair. No access to the debug UART. Peer RTS drives
//! CTS, DTR drives DSR and carrier. A break latches CE_BREAK at the peer.
use super::*;
use deados_abi::SerialDcb;
#[derive(Clone, Copy)]
pub(super) struct Port {
    dcb: SerialDcb,
    timeouts: [u32; 5],
    errors: u32,
    stopped: bool,
    sending_break: bool,
    last_rx: u64,
}
impl Port {
    pub(super) const fn new() -> Self {
        Self {
            dcb: SerialDcb {
                length: 28,
                baud: 9600,
                flags: 1,
                reserved: 0,
                xon_limit: 0,
                xoff_limit: 0,
                bits: 8,
                parity: 0,
                stop: 0,
                xon: 17,
                xoff: 19,
                error: 0,
                eof: 0,
                event: 0,
                reserved1: 0,
            },
            timeouts: [0; 5],
            errors: 0,
            stopped: false,
            sending_break: false,
            last_rx: 0,
        }
    }
    fn set(&mut self, d: SerialDcb) -> Result<(), u32> {
        if d.length != 28
            || d.baud == 0
            || d.xon == d.xoff
            || d.flags & 1 == 0
            || !(5..=8).contains(&d.bits)
            || d.parity > 4
            || d.stop > 2
            || d.bits == 5 && d.stop == 2
            || d.bits != 5 && d.stop == 1
        {
            return Err(INVALID);
        }
        // No automatic XON/XOFF, handshake line control or character replacement.
        if d.flags & !0x101f != 0 {
            return Err(0xc00000bb);
        }
        self.dcb = d;
        Ok(())
    }
    fn signals(&self) -> u32 {
        u32::from(self.dcb.flags & 0x1000 != 0) * 0x10 | u32::from(self.dcb.flags & 16 != 0) * 0xa0
    }
    fn holds(&self, peer: &Self) -> u32 {
        u32::from(self.dcb.flags & 4 != 0 && peer.signals() & 0x10 == 0)
            | u32::from(self.dcb.flags & 8 != 0 && peer.signals() & 0x20 == 0) * 2
            | u32::from(self.stopped) * 8
    }
}
impl World {
    pub(in super::super) fn poll_serial(&mut self) {
        if self.channels.pipes[SERIAL].id != [0, 0]
            && self
                .completions
                .pending
                .iter()
                .flatten()
                .any(|op| op.channel.is_some() && self.channels.pipes[SERIAL].id.contains(&op.id))
        {
            self.pump_channels()
        }
    }
    pub(super) fn serial_open(&mut self, slot: usize, a: [u64; 8]) -> Result<u32, u32> {
        let side = a[0] as usize;
        if side > 1 || !(1..=3).contains(&a[1]) {
            return Err(INVALID);
        }
        let p = &self.channels.pipes[SERIAL];
        let owner = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .token()
            .user();
        if p.id[side] != 0 || p.id[1 - side] != 0 && p.owner != Some(owner) {
            return Err(DENIED);
        }
        let (h, id) = self.channel_handle(slot, a[1] as u32, a[2] != 0, a[3] != 0)?;
        let p = &mut self.channels.pipes[SERIAL];
        p.owner = Some(owner);
        p.id[side] = id;
        p.incoming[side].clear();
        self.channels.serial[side] = Port::new();
        self.pump_channels();
        Ok(h)
    }
    pub(super) fn serial_control(
        &mut self,
        slot: usize,
        side: usize,
        op: u64,
        a: [u64; 8],
        out: u64,
    ) -> Result<u32, u32> {
        let peer = self.channels.serial[1 - side];
        let port = self.channels.serial[side];
        let p = &mut self.channels.pipes[SERIAL];
        match op {
            13 => self.write(slot, out, &port.dcb).map_err(|_| FAULT)?,
            14 => {
                let d = self.read::<SerialDcb>(slot, a[0]).map_err(|_| FAULT)?;
                self.channels.serial[side].set(d)?;
            }
            15 => {
                let t = self.read::<[u32; 5]>(slot, a[0]).map_err(|_| FAULT)?;
                if t[0] == u32::MAX && t[2] == u32::MAX {
                    return Err(INVALID);
                }
                self.channels.serial[side].timeouts = t;
            }
            16 => self.write(slot, out, &port.timeouts).map_err(|_| FAULT)?,
            17 => self.write(slot, out, &peer.signals()).map_err(|_| FAULT)?,
            18 => {
                let info = [
                    port.errors,
                    port.holds(&peer),
                    p.incoming[side].used as u32,
                    0,
                ];
                self.write(slot, out, &info).map_err(|_| FAULT)?;
                self.channels.serial[side].errors = 0;
            }
            19 => {
                let v = &mut self.channels.serial[side];
                match a[0] {
                    1 => v.stopped = true,
                    2 => v.stopped = false,
                    3 => v.dcb.flags |= 0x1000,
                    4 => v.dcb.flags &= !0x1000,
                    5 => v.dcb.flags |= 16,
                    6 => v.dcb.flags &= !16,
                    8 => {
                        v.sending_break = true;
                        self.channels.serial[1 - side].errors |= 0x10
                    }
                    9 => v.sending_break = false,
                    _ => return Err(INVALID),
                }
            }
            20 => {
                if !(1..=15).contains(&a[0]) {
                    return Err(INVALID);
                }
                let id = p.id[side];
                // Transmitted bytes are already at the peer, never in a TX FIFO.
                if a[0] & 8 != 0 {
                    p.incoming[side].clear()
                }
                for i in 0..self.completions.pending.len() {
                    if self.completions.pending[i].as_ref().is_some_and(|op| {
                        op.id == id
                            && op.channel.is_some_and(|w| match w.kind {
                                SEND => a[0] & 1 != 0,
                                RECEIVE => a[0] & 2 != 0,
                                _ => false,
                            })
                    }) {
                        self.io_finish(i, 0xc0000120, 0);
                    }
                }
            }
            21 => self.write(slot, out, &port.dcb.baud).map_err(|_| FAULT)?,
            22 if (1..=u32::MAX as u64).contains(&a[0]) => {
                self.channels.serial[side].dcb.baud = a[0] as u32
            }
            _ => return Err(INVALID),
        }
        self.pump_channels();
        Ok(0)
    }

    pub(super) fn serial_step(
        &mut self,
        slot: usize,
        side: usize,
        w: &Work,
    ) -> Result<(u32, u32), u32> {
        if w.size > CAP {
            return Err(FULL);
        }
        let now = self.clock.milliseconds();
        let elapsed = now.saturating_sub(w.started);
        let p = &self.channels.pipes[SERIAL];
        let local = self.channels.serial[side];
        let peer = 1 - side;
        let [interval, mul, constant, wm, wc] = local.timeouts;
        let total = |m: u32, c: u32| m as u64 * w.size as u64 + c as u64;
        if w.kind == SEND {
            if local.sending_break
                || local.holds(&self.channels.serial[peer]) != 0
                || p.incoming[peer].used + w.size > CAP
            {
                let limit = total(wm, wc);
                return Ok((
                    if limit != 0 && elapsed >= limit {
                        0
                    } else {
                        WAIT
                    },
                    0,
                ));
            }
            self.channel_copy(slot, SERIAL, peer, w.address, w.size, true)?;
            if self.channels.pipes[SERIAL].id[peer] != 0 {
                let remote = &mut self.channels.serial[peer];
                remote.last_rx = now;
                let q = &mut self.channels.pipes[SERIAL].incoming[peer];
                if remote.dcb.baud != local.dcb.baud || remote.dcb.stop != local.dcb.stop {
                    remote.errors |= 8
                }
                if remote.dcb.flags & 2 != 0 && remote.dcb.parity != local.dcb.parity {
                    remote.errors |= 4
                }
                let mask = 0xffu8 >> (8 - local.dcb.bits.min(remote.dcb.bits));
                for b in &mut q.data[q.used..q.used + w.size] {
                    *b &= mask
                }
                q.used += w.size;
            }
            return Ok((0, w.size as u32));
        }
        let have = p.incoming[side].used;
        let limit = total(mul, constant);
        let ready = if interval == u32::MAX && (mul == 0 || mul == u32::MAX) {
            have != 0 || elapsed >= constant as u64
        } else {
            limit != 0 && elapsed >= limit
                || have != 0
                    && interval != 0
                    && now.saturating_sub(local.last_rx.max(w.started)) >= interval as u64
        };
        if have < w.size && !ready {
            return Ok((WAIT, 0));
        }
        let n = have.min(w.size);
        self.channel_copy(slot, SERIAL, side, w.address, n, false)?;
        self.channels.pipes[SERIAL].incoming[side].consume(n);
        Ok((0, n as u32))
    }
}
