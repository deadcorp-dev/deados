//! L2CAP Basic Mode and the two channels of HIDP or AVDTP.
use super::*;

#[derive(Clone, Copy, Default)]
struct Pipe {
    requested: bool,
    remote: u16,
    sent: bool,
    received: bool,
    open: bool,
}

pub(super) struct Link {
    pub peer: Peer,
    pub handle: u16,
    pub approved: bool,
    pub authenticated: bool,
    pub encrypted: bool,
    pub ready: bool,
    pub outstanding: u16,
    pipes: [Pipe; 2],
    signal: u8,
    seid: u8,
    fragment: [u8; 676],
    used: usize,
}
impl Link {
    pub fn new(peer: Peer, handle: u16) -> Self {
        Self {
            peer,
            handle,
            approved: false,
            authenticated: false,
            encrypted: false,
            ready: false,
            outstanding: 0,
            pipes: [Pipe::default(); 2],
            signal: 0,
            seid: 0,
            fragment: [0; 676],
            used: 0,
        }
    }
    pub fn media(&self) -> u16 {
        self.pipes[1].remote
    }
    pub fn connect(&mut self, i: usize, q: &mut Queue) -> Result<()> {
        let psm = if self.peer.kind == AUDIO {
            0x19
        } else {
            0x11 + i as u8 * 2
        };
        self.pipes[i].requested = true;
        q.send(
            self.handle,
            1,
            &[2, i as u8 + 1, 4, 0, psm, 0, 64 + i as u8, 0],
        )
    }
    pub fn receive(
        &mut self,
        start: bool,
        bytes: &[u8],
        q: &mut Queue,
    ) -> Result<Option<[u8; 10]>> {
        if !self.encrypted {
            return Ok(None);
        }
        if start {
            self.used = 0
        } else if self.used == 0 {
            return Ok(None);
        }
        let end = self.used + bytes.len();
        if end > self.fragment.len() {
            return Err("L2CAP MTU");
        }
        self.fragment[self.used..end].copy_from_slice(bytes);
        self.used = end;
        if end < 4 {
            return Ok(None);
        }
        let n = 4 + usize::from(word(&self.fragment));
        if n > self.fragment.len() || end > n {
            return Err("L2CAP length");
        }
        if end < n {
            return Ok(None);
        }
        self.used = 0;
        let msg = self.fragment;
        let p = &msg[4..end];
        match word(&msg[2..]) {
            1 => self.signaling(p, q)?,
            64 if self.pipes[0].open && self.peer.kind == AUDIO => self.avdtp(p, q)?,
            64 if self.pipes[1].open && self.peer.kind != AUDIO => {
                if p == [0] {
                    self.ready = true
                } else if p == [0x15] || !self.ready {
                    return Err("HID boot protocol refused");
                }
            }
            65 if self.ready && self.peer.kind != AUDIO => {
                if matches!(
                    (self.peer.kind, p),
                    (KEYS, [0xa1, 1, _, _, _, _, _, _, _, _]) | (MOUSE, [0xa1, 2, _, _, _])
                ) {
                    let mut report = [0; 10];
                    report[..p.len()].copy_from_slice(p);
                    return Ok(Some(report));
                }
            }
            _ => {}
        }
        Ok(None)
    }
    fn signaling(&mut self, mut rest: &[u8], q: &mut Queue) -> Result<()> {
        while !rest.is_empty() {
            if rest.len() < 4 {
                return Err("L2CAP header");
            }
            let (code, id, n) = (rest[0], rest[1], usize::from(word(&rest[2..])));
            let p = rest.get(4..4 + n).ok_or("L2CAP signal size")?;
            rest = &rest[4 + n..];
            if id == 0 {
                continue;
            }
            let i = match (code, p) {
                (3, [_, _, scid @ 64..=65, 0, _, _, _, _]) if id == *scid - 63 => {
                    let i = usize::from(*scid - 64);
                    if !self.pipes[i].requested || self.pipes[i].remote != 0 {
                        continue;
                    }
                    if word(&p[4..]) == 1 {
                        continue;
                    }
                    let cid = word(p);
                    if word(&p[4..]) != 0 || cid < 64 || self.pipes[1 - i].remote == cid {
                        return Err("L2CAP connect");
                    }
                    self.pipes[i].remote = cid;
                    q.send(self.handle, 1, &[4, id + 2, 4, 0, p[0], p[1], 0, 0])?;
                    continue;
                }
                (4, [dcid @ 64..=65, 0, 0, 0, options @ ..]) => {
                    let i = usize::from(*dcid - 64);
                    let remote = self.pipes[i].remote;
                    if remote == 0 {
                        return Err("L2CAP unconnected");
                    }
                    let mut options = options;
                    while !options.is_empty() {
                        let (tag, v, tail) = option(options)?;
                        options = tail;
                        match (tag, v) {
                            (1, [_, _])
                                if word(v)
                                    >= if self.peer.kind == AUDIO && i == 1 {
                                        317
                                    } else {
                                        48
                                    } => {}
                            (2, [_, _]) | (128..=255, _) => {}
                            _ => return Err("L2CAP unsupported configuration"),
                        }
                    }
                    let [a, b] = remote.to_le_bytes();
                    q.send(self.handle, 1, &[5, id, 6, 0, a, b, 0, 0, 0, 0])?;
                    self.pipes[i].received = true;
                    i
                }
                (5, [scid @ 64..=65, 0, 0, 0, _, _, ..]) if id == *scid - 61 => {
                    let i = usize::from(*scid - 64);
                    if self.pipes[i].remote == 0 {
                        continue;
                    }
                    if word(&p[4..]) == 4 {
                        continue;
                    }
                    if word(&p[4..]) != 0 {
                        return Err("L2CAP configuration refused");
                    }
                    self.pipes[i].sent = true;
                    i
                }
                (6, [dcid @ 64..=65, 0, _, _])
                    if self.pipes[usize::from(*dcid - 64)].remote == word(&p[2..]) =>
                {
                    q.send(self.handle, 1, &[7, id, 4, 0, p[0], 0, p[2], p[3]])?;
                    return Err("L2CAP channel closed");
                }
                (10, [2, 0]) => {
                    q.send(self.handle, 1, &[11, id, 8, 0, 2, 0, 0, 0, 0, 0, 0, 0])?;
                    continue;
                }
                (10, [a, b]) => {
                    q.send(self.handle, 1, &[11, id, 4, 0, *a, *b, 1, 0])?;
                    continue;
                }
                (8, _) if n <= 36 => {
                    let mut echo = [0; 40];
                    echo[..4].copy_from_slice(&[9, id, n as u8, 0]);
                    echo[4..4 + n].copy_from_slice(p);
                    q.send(self.handle, 1, &echo[..4 + n])?;
                    continue;
                }
                (2, [_, _, a, b]) => {
                    q.send(self.handle, 1, &[3, id, 8, 0, 0, 0, *a, *b, 2, 0, 0, 0])?;
                    continue;
                }
                (1, _) => return Err("L2CAP command rejected"),
                _ => {
                    q.send(self.handle, 1, &[1, id, 2, 0, 0, 0])?;
                    continue;
                }
            };
            let pipe = &mut self.pipes[i];
            if pipe.received && pipe.sent && !pipe.open {
                pipe.open = true;
                match (self.peer.kind, i) {
                    (AUDIO, 0) => self.request(1, &[], q)?,
                    (AUDIO, _) => self.request(7, &[self.seid], q)?,
                    (_, 0) => self.connect(1, q)?,
                    _ => q.send(self.handle, self.pipes[0].remote, &[0x70])?, // SET_PROTOCOL boot
                }
            }
        }
        Ok(())
    }
    fn request(&mut self, id: u8, args: &[u8], q: &mut Queue) -> Result<()> {
        self.signal = id;
        let mut p = [0; 24];
        p[0] = id << 4;
        p[1] = id;
        p[2..2 + args.len()].copy_from_slice(args);
        q.send(self.handle, self.pipes[0].remote, &p[..2 + args.len()])
    }
    fn avdtp(&mut self, p: &[u8], q: &mut Queue) -> Result<()> {
        if p.len() < 2 || p[0] & 12 != 0 {
            return Err("AVDTP packet");
        }
        let id = p[1];
        let args = &p[2..];
        if p[0] & 3 == 0 {
            // The local endpoint is already in use. Do not silently accept
            // reconfiguration, suspend or transport teardown from the sink.
            if matches!(id, 8..=10) {
                return Err("AVDTP stopped");
            }
            return q.send(self.handle, self.pipes[0].remote, &[p[0] | 3, id, 0x31]);
        }
        if p[0] >> 4 != self.signal || id != self.signal || p[0] & 3 != 2 {
            return Err("AVDTP response");
        }
        self.signal = 0;
        match id {
            1 => {
                let sep = args
                    .chunks_exact(2)
                    .find(|s| s[0] & 2 == 0 && (1..=62).contains(&(s[0] >> 2)) && s[1] & 0xf8 == 8)
                    .ok_or("no audio sink")?;
                self.seid = sep[0] & 0xfc;
                self.request(2, &[self.seid], q)
            }
            2 => {
                let (mut transport, mut codec) = (false, false);
                let mut options = args;
                while !options.is_empty() {
                    let (tag, v, tail) = option(options)?;
                    options = tail;
                    match (tag, v) {
                        (1, []) => transport = true,
                        (7, [0, 0, a, b, min, max])
                            if a & 0x12 == 0x12
                                && b & 0x15 == 0x15
                                && *min <= sbc::POOL
                                && *max >= sbc::POOL =>
                        {
                            codec = true
                        }
                        _ => {}
                    }
                }
                if !transport || !codec {
                    return Err("no 48 kHz stereo SBC");
                }
                self.request(
                    3,
                    &[
                        self.seid,
                        4,
                        1,
                        0,
                        7,
                        6,
                        0,
                        0,
                        0x12,
                        0x15,
                        sbc::POOL,
                        sbc::POOL,
                    ],
                    q,
                )
            }
            3 if args.is_empty() => self.request(6, &[self.seid], q),
            6 if args.is_empty() => self.connect(1, q),
            7 if args.is_empty() && self.pipes[1].open => {
                self.ready = true;
                Ok(())
            }
            _ => Err("AVDTP state"),
        }
    }
}

fn option(b: &[u8]) -> Result<(u8, &[u8], &[u8])> {
    if b.len() < 2 || usize::from(b[1]) + 2 > b.len() {
        return Err("truncated option");
    }
    let (a, tail) = b.split_at(2 + usize::from(b[1]));
    Ok((a[0], &a[2..], tail))
}
