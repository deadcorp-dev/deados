//! RFC 8446 external-PSK client for the private development link.
//! TLS_AES_128_GCM_SHA256, psk_ke, no tickets, no early data, no X.509.
//! The caller supplies a fresh 32-byte random and a dedicated random PSK.
//! PSK-only handshakes do not provide forward secrecy.
use crate::{
    aes::gcm::{Key, equal},
    clear,
    digest::{Digest, SHA256},
    hmac,
};

type Hash = [u8; 32];
const ZERO: Hash = [0; 32];

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Error {
    Io,
    Protocol,
    Authentication,
    Hardware,
    Exhausted,
}
type Result<T> = core::result::Result<T, Error>;

pub trait Wire {
    fn send_all(&mut self, data: &[u8]) -> Result<()>;
    fn read_all(&mut self, data: &mut [u8]) -> Result<()>;
}

fn hash(data: &[u8]) -> Hash {
    let mut d = Digest::new(SHA256);
    d.update(data);
    d.finish()
}

// All labels used here produce at most one SHA-256 output block.
fn expand(secret: &Hash, label: &[u8], context: &[u8], size: u8) -> Hash {
    hmac(
        secret,
        &[
            &[0, size, 6 + label.len() as u8],
            b"tls13 ",
            label,
            &[context.len() as u8],
            context,
            &[1],
        ],
    )
}

fn derive(secret: &Hash, label: &[u8], transcript: &Hash) -> Hash {
    expand(secret, label, transcript, 32)
}

fn finished(secret: &Hash, transcript: &Hash) -> Hash {
    let mut k = expand(secret, b"finished", &[], 32);
    let result = hmac(&k, &[transcript]);
    clear(&mut k);
    result
}

fn next(secret: &Hash) -> Hash {
    let mut derived = derive(secret, b"derived", &hash(&[]));
    let result = hmac(&derived, &[&ZERO]);
    clear(&mut derived);
    result
}

struct Traffic {
    key: Key,
    iv: [u8; 12],
    sequence: u64,
}

impl Traffic {
    fn new(secret: &Hash) -> Result<Self> {
        let mut key = expand(secret, b"key", &[], 16);
        let result = Key::new(key[..16].try_into().unwrap());
        clear(&mut key);
        let iv = expand(secret, b"iv", &[], 12)[..12].try_into().unwrap();
        Ok(Self {
            key: result,
            iv,
            sequence: 0,
        })
    }

    fn crypt(
        &mut self,
        header: &[u8; 5],
        msg: &mut [u8],
        tag: &mut [u8; 16],
        open: bool,
    ) -> Result<()> {
        // Retire short-lived connections well before the RFC 8446 §5.5 bound.
        if self.sequence >= 1 << 20 {
            return Err(Error::Exhausted);
        }
        let mut nonce = self.iv;
        for (b, v) in nonce[4..].iter_mut().zip(self.sequence.to_be_bytes()) {
            *b ^= v;
        }
        self.sequence += 1;
        if !self.key.record(&nonce, header, msg, tag, open) {
            return Err(Error::Authentication);
        }
        Ok(())
    }

    fn send(&mut self, io: &mut impl Wire, kind: u8, data: &[u8]) -> Result<()> {
        if data.len() > 4096 {
            return Err(Error::Protocol);
        }
        // Coalesce the record to avoid three independent short TCP writes.
        let mut bytes = [0; 5 + 4097 + 16];
        bytes[5..5 + data.len()].copy_from_slice(data);
        bytes[5 + data.len()] = kind;
        let msg = &mut bytes[5..6 + data.len()];
        let mut header = [23, 3, 3, 0, 0];
        header[3..].copy_from_slice(&((msg.len() + 16) as u16).to_be_bytes());
        let mut tag = [0; 16];
        self.crypt(&header, msg, &mut tag, false)?;
        let end = 6 + data.len();
        bytes[..5].copy_from_slice(&header);
        bytes[end..end + 16].copy_from_slice(&tag);
        io.send_all(&bytes[..end + 16])
    }

    fn read(&mut self, io: &mut impl Wire, expected: u8, buffer: &mut [u8]) -> Result<usize> {
        let mut header = [0; 5];
        io.read_all(&mut header)?;
        // RFC 8446 section 5 permits a dummy CCS during the handshake.
        if expected == 22 && self.sequence == 0 && header == [20, 3, 3, 0, 1] {
            let mut value = [0];
            io.read_all(&mut value)?;
            if value != [1] {
                return Err(Error::Protocol);
            }
            io.read_all(&mut header)?;
        }
        let size = u16::from_be_bytes([header[3], header[4]]) as usize;
        if header[..3] != [23, 3, 3] || !(17..=16640).contains(&size) || size - 16 > buffer.len() {
            return Err(Error::Protocol);
        }
        let msg = &mut buffer[..size - 16];
        io.read_all(msg)?;
        let mut tag = [0; 16];
        io.read_all(&mut tag)?;
        self.crypt(&header, msg, &mut tag, true)?;
        let n = msg.iter().rposition(|b| *b != 0).ok_or(Error::Protocol)?;
        if msg[n] != expected || n > 16384 {
            return Err(Error::Protocol);
        }
        Ok(n)
    }
}

fn hello(psk: &Hash, random: &Hash, io: &mut impl Wire) -> Result<(Hash, Digest)> {
    let mut msg = [0; 113];
    msg[..6].copy_from_slice(&[1, 0, 0, 109, 3, 3]);
    msg[6..38].copy_from_slice(random);
    msg[38..47].copy_from_slice(&[0, 0, 2, 0x13, 1, 1, 0, 0, 66]);
    msg[47..54].copy_from_slice(&[0, 43, 0, 3, 2, 3, 4]);
    msg[54..60].copy_from_slice(&[0, 45, 0, 2, 1, 0]);
    msg[60..68].copy_from_slice(&[0, 41, 0, 49, 0, 12, 0, 6]);
    msg[68..74].copy_from_slice(b"deados");
    msg[78..81].copy_from_slice(&[0, 33, 32]);
    let mut early = hmac(&ZERO, &[psk]);
    let mut binder = derive(&early, b"ext binder", &hash(&[]));
    let verify = finished(&binder, &hash(&msg[..78]));
    clear(&mut binder);
    msg[81..].copy_from_slice(&verify);
    io.send_all(&[22, 3, 1, 0, 113])?;
    io.send_all(&msg)?;
    let mut transcript = Digest::new(SHA256);
    transcript.update(&msg);

    // Empty legacy session ID. Require TLS 1.3 and selection of identity
    // zero, with no unsolicited extensions or fallback to another suite.
    let mut header = [0; 5];
    io.read_all(&mut header)?;
    if header != [22, 3, 3, 0, 56] {
        return Err(Error::Protocol);
    }
    let mut reply = [0; 56];
    io.read_all(&mut reply)?;
    let version = [0, 43, 0, 2, 3, 4];
    let selected = [0, 41, 0, 2, 0, 0];
    if reply[..6] != [2, 0, 0, 52, 3, 3]
        || reply[38..44] != [0, 0x13, 1, 0, 0, 12]
        || !(reply[44..50] == version && reply[50..] == selected
            || reply[44..50] == selected && reply[50..] == version)
    {
        return Err(Error::Protocol);
    }
    transcript.update(&reply);
    let handshake = next(&early);
    clear(&mut early);
    Ok((handshake, transcript))
}

/// One authenticated connection. Any I/O or protocol error is terminal.
pub struct Client<W> {
    wire: W,
    tx: Traffic,
    rx: Traffic,
    failed: bool,
}

impl<W: Wire> Client<W> {
    pub fn connect(mut io: W, psk: &Hash, random: &Hash) -> Result<Self> {
        if equal(psk, &ZERO) || equal(random, &ZERO) {
            return Err(Error::Authentication);
        }
        let (mut secret, mut transcript) = hello(psk, random, &mut io)?;
        let digest = transcript.clone().finish();
        let mut server = derive(&secret, b"s hs traffic", &digest);
        let mut client = derive(&secret, b"c hs traffic", &digest);
        let mut rx = Traffic::new(&server)?;
        let mut tx = Traffic::new(&client)?;
        let mut messages = [0; 42];
        let mut count = 0;
        while count < messages.len() {
            let mut chunk = [0; 128];
            let n = rx.read(&mut io, 22, &mut chunk)?;
            if n == 0 || count + n > messages.len() {
                return Err(Error::Protocol);
            }
            messages[count..count + n].copy_from_slice(&chunk[..n]);
            count += n;
        }
        if messages[..10] != [8, 0, 0, 2, 0, 0, 20, 0, 0, 32] {
            return Err(Error::Protocol);
        }
        transcript.update(&messages[..6]);
        let proof = finished(&server, &transcript.clone().finish());
        clear(&mut server);
        if !equal(&messages[10..], &proof) {
            return Err(Error::Authentication);
        }
        transcript.update(&messages[6..]);
        let digest = transcript.finish();
        let mut response = [0; 36];
        response[..4].copy_from_slice(&[20, 0, 0, 32]);
        response[4..].copy_from_slice(&finished(&client, &digest));
        clear(&mut client);
        tx.send(&mut io, 22, &response)?;
        let mut master = next(&secret);
        clear(&mut secret);
        let mut write = derive(&master, b"c ap traffic", &digest);
        let mut read = derive(&master, b"s ap traffic", &digest);
        clear(&mut master);
        let tx = Traffic::new(&write)?;
        let rx = Traffic::new(&read)?;
        clear(&mut write);
        clear(&mut read);
        Ok(Self {
            wire: io,
            tx,
            rx,
            failed: false,
        })
    }

    pub fn send(&mut self, payload: &[u8]) -> Result<()> {
        if self.failed {
            return Err(Error::Protocol);
        }
        self.failed = true;
        for chunk in payload.chunks(4096) {
            self.tx.send(&mut self.wire, 23, chunk)?;
        }
        self.failed = false;
        Ok(())
    }

    pub fn receive(&mut self, out: &mut [u8]) -> Result<usize> {
        if self.failed {
            return Err(Error::Protocol);
        }
        self.failed = true;
        let n = self.rx.read(&mut self.wire, 23, out)?;
        self.failed = false;
        Ok(n)
    }

    pub fn close(mut self) -> Result<()> {
        if self.failed {
            return Err(Error::Protocol);
        }
        self.tx.send(&mut self.wire, 21, &[1, 0])
    }
}
