//! TCG TIS 1.3 locality zero. Only TPM 1.2 GetRandom (Part 3, 13.6).
//! Never request a higher locality, change persistent state or start the TPM.
use deados_protection::{clear, drbg::Generator};

pub trait Fifo {
    fn read(&mut self, offset: u64) -> u8;
    fn write(&mut self, offset: u64, byte: u8);
    fn expired(&self) -> bool;
}

const ACCESS: u64 = 0;
const STS: u64 = 0x18;
const FIFO: u64 = 0x24;
const VALID: u8 = 0x80;
const READY: u8 = 0x40;
const AVAILABLE: u8 = 0x10;
const EXPECT: u8 = 8;
const ACTIVE: u8 = 0x20;

fn wait(io: &mut impl Fifo, at: u64, mask: u8, value: u8) -> Option<()> {
    while !io.expired() {
        let v = io.read(at);
        if v == 0xff {
            return None;
        }
        if v & mask == value {
            return Some(());
        }
        core::hint::spin_loop();
    }
    None
}

fn burst(io: &mut impl Fifo) -> Option<()> {
    while !io.expired() {
        if io.read(STS + 1) != 0 || io.read(STS + 2) != 0 {
            return Some(());
        }
        core::hint::spin_loop();
    }
    None
}

fn request(io: &mut impl Fifo, out: &mut [u8]) -> Option<usize> {
    io.write(STS, READY);
    wait(io, STS, READY, READY)?;
    let cmd = [
        0,
        0xc1,
        0,
        0,
        0,
        14,
        0,
        0,
        0,
        0x46,
        0,
        0,
        0,
        out.len() as u8,
    ];
    for (i, b) in cmd.into_iter().enumerate() {
        burst(io)?;
        io.write(FIFO, b);
        let expected = if i + 1 < cmd.len() { EXPECT } else { 0 };
        wait(io, STS, VALID | EXPECT, VALID | expected)?;
    }
    io.write(STS, 0x20);
    let mut read = || {
        wait(io, STS, VALID | AVAILABLE, VALID | AVAILABLE)?;
        burst(io)?;
        Some(io.read(FIFO))
    };
    let mut header = [0; 14];
    for b in &mut header[..10] {
        *b = read()?;
    }
    if header[..2] != [0, 0xc4] || header[6..10] != [0; 4] {
        return None;
    }
    let size = u32::from_be_bytes(header[2..6].try_into().ok()?) as usize;
    if !(15..=14 + out.len()).contains(&size) {
        return None;
    }
    for b in &mut header[10..] {
        *b = read()?;
    }
    let n = u32::from_be_bytes(header[10..].try_into().ok()?) as usize;
    if n != size - 14 {
        return None;
    }
    for b in &mut out[..n] {
        *b = read()?;
    }
    wait(io, STS, VALID | AVAILABLE, VALID)?;
    Some(n)
}

pub fn seed(io: &mut impl Fifo) -> Option<Generator> {
    wait(io, ACCESS, VALID | 2, VALID)?;
    // At boot the BSP is the sole locality-zero user. Firmware may
    // hand it over still active. Only inherit a command-ready FIFO.
    if io.read(ACCESS) & ACTIVE != 0 {
        if io.read(STS) & (READY | AVAILABLE | EXPECT) != READY {
            return None;
        }
    } else {
        io.write(ACCESS, 2);
    }
    let mut seed = [0; 48];
    let mut acquired = false;
    let result = (|| {
        wait(io, ACCESS, VALID | ACTIVE, VALID | ACTIVE)?;
        acquired = true;
        let mut done = 0;
        while done < seed.len() {
            done += request(io, &mut seed[done..])?;
        }
        if seed.iter().all(|&b| b == seed[0]) {
            return None;
        }
        Some(Generator::new(&seed))
    })();
    clear(&mut seed);
    if acquired && io.read(ACCESS) & (VALID | ACTIVE) == VALID | ACTIVE {
        io.write(STS, READY);
    }
    // Relinquish or cancel our pending request even after a timeout.
    io.write(ACCESS, ACTIVE);
    wait(io, ACCESS, VALID | ACTIVE | 2, VALID)?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Chip {
        acquired: bool,
        command: [u8; 14],
        written: usize,
        available: usize,
        count: usize,
        reads: usize,
        fail: bool,
    }
    impl Fifo for Chip {
        fn expired(&self) -> bool {
            self.reads >= 2000
        }
        fn write(&mut self, at: u64, value: u8) {
            match (at, value) {
                (ACCESS, 2) => self.acquired = true,
                (ACCESS, ACTIVE) => self.acquired = false,
                (STS, READY) => {
                    self.written = 0;
                    self.available = 0;
                }
                (FIFO, _) => {
                    self.command[self.written] = value;
                    self.written += 1;
                }
                (STS, 32) => {
                    assert!(self.acquired);
                    assert_eq!(
                        self.command,
                        [
                            0,
                            193,
                            0,
                            0,
                            0,
                            14,
                            0,
                            0,
                            0,
                            70,
                            0,
                            0,
                            0,
                            48 - self.count as u8 * 16
                        ]
                    );
                    self.count += 1;
                    self.available = 30;
                }
                _ => panic!(),
            }
        }
        fn read(&mut self, at: u64) -> u8 {
            self.reads += 1;
            match at {
                ACCESS => VALID | if self.acquired { ACTIVE } else { 0 },
                STS if self.available > 0 => VALID | AVAILABLE,
                STS if self.written == 0 => READY,
                STS if self.written < 14 => VALID | EXPECT,
                STS => VALID,
                0x19 => 1,
                FIFO => {
                    self.available -= 1;
                    match 29 - self.available {
                        1 => 196,
                        5 => 30,
                        13 => {
                            if self.fail {
                                17
                            } else {
                                16
                            }
                        }
                        14.. => self.available as u8,
                        _ => 0,
                    }
                }
                _ => panic!(),
            }
        }
    }

    #[test]
    fn short_reads_and_bad_counts_release_locality() {
        let mut io = Chip::default();
        assert!(seed(&mut io).is_some());
        assert_eq!(io.count, 3);
        assert!(!io.acquired);
        let mut bad = Chip {
            fail: true,
            ..Default::default()
        };
        assert!(seed(&mut bad).is_none());
        assert!(!bad.acquired);
        let mut inherited = Chip {
            acquired: true,
            ..Default::default()
        };
        assert!(seed(&mut inherited).is_some());
        assert!(!inherited.acquired);
        let mut busy = Chip {
            acquired: true,
            written: 3,
            ..Default::default()
        };
        assert!(seed(&mut busy).is_none());
        assert!(busy.acquired);
    }
}
