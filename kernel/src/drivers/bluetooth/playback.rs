//! A2DP source. The one render client keeps its route until close.
//! A lost link invalidates that client and never redirects samples to speakers.
use super::{Result, sbc};
use crate::drivers::hda_protocol::{TEST_MS, test_sample};
use deados_abi as abi;
const CAPACITY: usize = abi::AUDIO_FRAMES as usize;
const FRAMES: usize = 4;
pub(super) const SIZE: usize = 13 + FRAMES * sbc::BYTES;

pub struct Playback {
    samples: [u8; CAPACITY * 4],
    head: usize,
    len: usize,
    connected: bool,
    owner: Option<u32>,
    running: bool,
    failed: bool,
    level: u8,
    muted: bool,
    test: u32,
    encoder: sbc::Encoder,
    seq: u16,
    stamp: u32,
    due: u64,
}
impl Playback {
    pub const fn new() -> Self {
        Self {
            samples: [0; CAPACITY * 4],
            head: 0,
            len: 0,
            connected: false,
            owner: None,
            running: false,
            failed: false,
            level: 35,
            muted: false,
            test: 0,
            encoder: sbc::Encoder::new(),
            seq: 0,
            stamp: 0,
            due: 0,
        }
    }
    pub fn connected(&self) -> bool {
        self.connected
    }
    pub fn route(&self) -> bool {
        self.connected || self.owner.is_some()
    }
    pub fn update(&mut self, active: bool) {
        if self.connected == active {
            return;
        }
        self.connected = active;
        self.running = false;
        self.len = 0;
        self.test = 0;
        self.failed = self.owner.is_some();
        self.encoder = sbc::Encoder::new();
        self.due = 0;
        self.seq = 0;
        self.stamp = 0;
    }
    pub fn can_register(&self, pid: u32) -> bool {
        self.owner == Some(pid) && !self.running && !self.failed
    }
    pub fn ready(&self, pid: u32, capacity: u32) -> bool {
        self.owner == Some(pid)
            && self.running
            && !self.failed
            && self.len + 480 <= capacity as usize
    }
    pub fn release(&mut self, pid: u32) {
        if self.owner == Some(pid) {
            self.owner = None;
            self.len = 0;
            self.running = false;
            self.failed = false;
        }
    }
    pub fn volume(&mut self, action: u64, value: u64) -> Option<u64> {
        if !self.connected {
            return None;
        }
        match (action, value) {
            (0, 0) => {}
            (1, 0) => self.muted = !self.muted,
            (2, 0..=100) => {
                self.level = value as u8;
                self.muted = false
            }
            (3, 0) if self.owner.is_none() && !self.muted && self.level > 0 => {
                self.test = TEST_MS * 48
            }
            _ => return None,
        }
        Some(
            u64::from(self.level) + 1
                | u64::from(self.muted) << 8
                | 1 << 9
                | u64::from(self.owner.is_some()) << 10,
        )
    }
    pub fn render(
        &mut self,
        pid: u32,
        op: u64,
        count: u64,
        capture: impl FnOnce(&mut [u8]) -> Result<()>,
    ) -> Result<u32> {
        if op == abi::AUDIO_PRESENT && self.connected {
            return Ok(0);
        }
        if op == abi::AUDIO_OPEN && self.connected && self.owner.is_none() {
            self.owner = Some(pid);
            self.test = 0;
            return Ok(0);
        }
        if self.owner != Some(pid) {
            return Err("Bluetooth PCM owner");
        }
        if op == abi::AUDIO_CLOSE {
            self.release(pid);
            return Ok(0);
        }
        if self.failed || !self.connected {
            return Err("Bluetooth PCM disconnected");
        }
        match op {
            abi::AUDIO_START if !self.running => self.running = true,
            abi::AUDIO_STOP => self.running = false,
            abi::AUDIO_RESET if !self.running => self.len = 0,
            abi::AUDIO_PADDING => {}
            abi::AUDIO_WRITE if (1..=(CAPACITY - self.len) as u64).contains(&count) => {
                let count = count as usize;
                if self.head + self.len + count > CAPACITY {
                    self.samples
                        .copy_within(self.head * 4..(self.head + self.len) * 4, 0);
                    self.head = 0;
                }
                let at = (self.head + self.len) * 4;
                capture(&mut self.samples[at..at + count * 4])?;
                self.len += count;
            }
            _ => return Err("Bluetooth PCM command"),
        }
        Ok(self.len as u32)
    }
    fn sample(&mut self) -> [i16; 2] {
        let pair = if self.test != 0 {
            let i = TEST_MS * 48 - self.test;
            self.test -= 1;
            test_sample(i)
        } else if self.running && self.len != 0 {
            let s = &self.samples[self.head * 4..][..4];
            self.head += 1;
            self.len -= 1;
            [
                i16::from_le_bytes([s[0], s[1]]),
                i16::from_le_bytes([s[2], s[3]]),
            ]
        } else {
            [0; 2]
        };
        if self.muted {
            [0; 2]
        } else {
            pair.map(|v| (i32::from(v) * i32::from(self.level) / 100) as i16)
        }
    }
    pub(super) fn media(&mut self, now: u64, p: &mut [u8]) -> bool {
        // Pace in sample units to avoid drift from rounding 10 2/3 ms.
        let clock = now * 48;
        if !self.connected || clock < self.due {
            return false;
        }
        if clock - self.due > 2048 {
            self.due = clock
        }
        self.due += 128 * FRAMES as u64;
        p[..2].copy_from_slice(&[0x80, 96]);
        p[2..4].copy_from_slice(&self.seq.to_be_bytes());
        p[4..8].copy_from_slice(&self.stamp.to_be_bytes());
        p[8..13].copy_from_slice(&[0x44, 0x65, 0x61, 0x64, FRAMES as u8]);
        self.seq = self.seq.wrapping_add(1);
        self.stamp = self.stamp.wrapping_add(128 * FRAMES as u32);
        for dst in p[13..SIZE].chunks_exact_mut(sbc::BYTES) {
            let pcm = core::array::from_fn(|_| self.sample());
            self.encoder.encode(&pcm, dst.try_into().unwrap());
        }
        true
    }
}
