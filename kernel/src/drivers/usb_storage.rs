//! USB Mass Storage Bulk-Only Transport 1.0, sections 5-6. SCSI
//! transparent command set, logical unit zero. Wrappers are little-endian and
//! the fields inside the SCSI command and response are big-endian.
use crate::io::storage::SECTOR;

type Result<T> = core::result::Result<T, &'static str>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Endpoint {
    pub dci: u8,
    pub packet: u16,
    pub burst: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct Plan {
    pub interface: u8,
    pub input: Endpoint,
    pub output: Endpoint,
}

impl Plan {
    // The common configuration parser checks the complete descriptor
    // chain first. Admit only one standalone default interface, with two
    // bulk endpoints and the mandatory companions at SuperSpeed.
    pub fn parse(config: &[u8], speed: u8) -> Option<Self> {
        if config.get(4) != Some(&1) {
            return None;
        }
        let [9, 4, interface, 0, 2, 8, 6, 0x50, _, rest @ ..] = config.get(9..)? else {
            return None;
        };
        let mut tail = rest;
        let mut endpoints = [None; 2];
        for _ in 0..2 {
            let [7, 5, address, 2, lo, hi, _, rest @ ..] = tail else {
                return None;
            };
            if address & 0x70 != 0 || address & 15 == 0 {
                return None;
            }
            let direction = address >> 7;
            let packet = u16::from_le_bytes([*lo, *hi]);
            tail = rest;
            let burst = match (speed, packet) {
                (1, 8 | 16 | 32 | 64) | (3, 512) => 0,
                (4, 1024) => {
                    let [6, 0x30, burst @ 0..=15, 0, 0, 0, rest @ ..] = tail else {
                        return None;
                    };
                    tail = rest;
                    *burst
                }
                _ => return None,
            };
            endpoints[usize::from(direction)] = Some(Endpoint {
                dci: (address & 15) * 2 + direction,
                packet,
                burst,
            });
        }
        if !tail.is_empty() {
            return None;
        }
        Some(Self {
            interface: *interface,
            input: endpoints[1]?,
            output: endpoints[0]?,
        })
    }
}

pub const CBW: usize = 31;
pub const CSW: usize = 13;
pub const MAX_TRANSFER: usize = 64 * SECTOR;
const _: () = assert!(MAX_TRANSFER.is_power_of_two() && MAX_TRANSFER <= 65536);

/// xHCI 1.2b section 6.4.1. A single transfer TRB must not span a
/// 64 KiB boundary. Align the controller's payload to its own size.
pub fn payload_padding(bus: u64) -> usize {
    bus.wrapping_neg() as usize & (MAX_TRANSFER - 1)
}

#[derive(Clone, Copy)]
pub enum Command {
    Ready,
    Sense,
    Capacity,
    Read(u32),
    ModeSense,
    Write(u32),
    Synchronize,
}

impl Command {
    pub fn replayable(self) -> bool {
        matches!(
            self,
            Self::Ready | Self::Sense | Self::Capacity | Self::Read(_) | Self::ModeSense
        )
    }

    pub fn wrapper(self, tag: u32, bytes: usize) -> Result<[u8; CBW]> {
        let mut cbw = [0; CBW];
        cbw[..4].copy_from_slice(b"USBC");
        cbw[4..8].copy_from_slice(&tag.to_le_bytes());
        cbw[8..12].copy_from_slice(&(bytes as u32).to_le_bytes());
        cbw[12] = if bytes == 0 { 0 } else { 0x80 };
        cbw[14] = match self {
            Self::Ready if bytes == 0 => 6,
            Self::Sense if bytes == 18 => {
                cbw[15] = 3;
                cbw[19] = 18;
                6
            }
            Self::Capacity if bytes == 8 => {
                cbw[15] = 0x25;
                10
            }
            Self::ModeSense if bytes == 4 => {
                // MODE SENSE(6), DBD, current pages, header only.
                cbw[15..21].copy_from_slice(&[0x1a, 8, 0x3f, 0, 4, 0]);
                6
            }
            Self::Synchronize if bytes == 0 => {
                // IMMED clear, LBA and block count zero cover the entire LUN.
                cbw[15] = 0x35;
                10
            }
            Self::Read(lba) | Self::Write(lba)
                if (1..=MAX_TRANSFER).contains(&bytes) && bytes % SECTOR == 0 =>
            {
                let blocks = (bytes / SECTOR) as u16;
                lba.checked_add(u32::from(blocks) - 1)
                    .ok_or("block command overflow")?;
                if matches!(self, Self::Write(_)) {
                    cbw[12] = 0;
                    cbw[15] = 0x2a;
                } else {
                    cbw[15] = 0x28;
                }
                cbw[17..21].copy_from_slice(&lba.to_be_bytes());
                cbw[22..24].copy_from_slice(&blocks.to_be_bytes());
                10
            }
            _ => return Err("invalid SCSI length"),
        };
        Ok(cbw)
    }
}

/// SCSI direct-access MODE SENSE(6) header. DBD was requested.
/// Do not infer write permission from a truncated or unexpected response.
pub fn unprotected(header: [u8; 4]) -> bool {
    header[0] >= 3 && header[1] == 0 && header[2] & 0x80 == 0 && header[3] == 0
}

/// Probe once per opted-in disk. A valid command refusal leaves read-only
/// access available. A transport error must retire the connection instead.
pub fn probe_writes(mut execute: impl FnMut(Command, &mut [u8]) -> Result<bool>) -> Result<bool> {
    let mut header = [0; 4];
    if !execute(Command::ModeSense, &mut header)? || !unprotected(header) {
        return Ok(false);
    }
    execute(Command::Synchronize, &mut [])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed,
    Reset,
}

/// BOT 6.3, 6.5 and 6.7. A failed SCSI command may have a residue.
/// Every successful command in this driver requires its full response.
pub fn outcome(tag: u32, status: &[u8; CSW], requested: usize, complete: bool) -> Outcome {
    if &status[..4] != b"USBS" || status[4..8] != tag.to_le_bytes() {
        return Outcome::Reset;
    }
    let residue = u32::from_le_bytes(status[8..12].try_into().unwrap()) as usize;
    match status[12] {
        0 if complete && residue == 0 => Outcome::Passed,
        1 if residue <= requested => Outcome::Failed,
        _ => Outcome::Reset,
    }
}

impl Endpoint {
    pub fn clear_halt(self) -> [u8; 8] {
        let address = self.dci >> 1 | (self.dci & 1) << 7;
        [2, 1, 0, 0, address, 0, 0, 0]
    }
}

impl Plan {
    pub fn reset(self) -> [u8; 8] {
        [0x21, 0xff, 0, 0, self.interface, 0, 0, 0]
    }
}

pub fn sectors(capacity: [u8; 8]) -> Result<u64> {
    let last = u32::from_be_bytes(capacity[..4].try_into().unwrap());
    if last == u32::MAX || capacity[4..] != (SECTOR as u32).to_be_bytes() {
        return Err("unsupported READ CAPACITY(10) geometry");
    }
    Ok(u64::from(last) + 1)
}

/// Probe LUN zero through the transport's validated command/status path.
pub fn probe_capacity(mut execute: impl FnMut(Command, &mut [u8]) -> Result<bool>) -> Result<u64> {
    if !execute(Command::Ready, &mut [])? {
        // Clear initial unit attention once. Do not retry absent media.
        let mut sense = [0; 18];
        if !execute(Command::Sense, &mut sense)?
            || sense[0] & 0x7f != 0x70
            || sense[2] & 15 != 6
            || !execute(Command::Ready, &mut [])?
        {
            return Err("medium not ready");
        }
    }
    let mut capacity = [0; 8];
    if !execute(Command::Capacity, &mut capacity)? {
        return Err("capacity failed");
    }
    sectors(capacity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::xhci_protocol;

    const CONFIG: [u8; 44] = [
        9, 2, 44, 0, 1, 1, 0, 128, 50, 9, 4, 0, 0, 2, 8, 6, 0x50, 0, 7, 5, 0x81, 2, 0, 4, 0, 6,
        0x30, 15, 0, 0, 0, 7, 5, 2, 2, 0, 4, 0, 6, 0x30, 0, 0, 0, 0,
    ];

    #[test]
    fn probe_retries_unit_attention_only() {
        let mut step = 0;
        let sectors = probe_capacity(|cmd, bytes| {
            step += 1;
            match (step, cmd) {
                (1, Command::Ready) => return Ok(false),
                (2, Command::Sense) => {
                    bytes[0] = 0x70;
                    bytes[2] = 6;
                }
                (3, Command::Ready) => (),
                (4, Command::Capacity) => bytes.copy_from_slice(&[0, 0, 0, 7, 0, 0, 2, 0]),
                _ => panic!("unexpected command"),
            }
            Ok(true)
        });
        assert_eq!(sectors, Ok(8));
        assert_eq!(
            probe_capacity(|cmd, bytes| match cmd {
                Command::Ready => Ok(false),
                Command::Sense => {
                    bytes[0] = 0x70;
                    bytes[2] = 2;
                    Ok(true)
                }
                _ => panic!("absent media retried"),
            }),
            Err("medium not ready")
        );
    }

    #[test]
    fn bulk_requires_both_directions_and_valid_companions() {
        xhci_protocol::configuration(&CONFIG).unwrap();
        let p = Plan::parse(&CONFIG, 4).unwrap();
        assert_eq!((p.input.dci, p.output.dci, p.input.burst), (3, 4, 15));
        for n in 0..CONFIG.len() {
            assert!(Plan::parse(&CONFIG[..n], 4).is_none());
        }
        for (i, v) in [
            (4, 2),
            (12, 1),
            (14, 3),
            (15, 5),
            (16, 0x62),
            (20, 1),
            (21, 3),
            (23, 2),
            (26, 0),
            (27, 16),
            (28, 1),
            (33, 0),
            (43, 1),
        ] {
            let mut other = CONFIG;
            other[i] = v;
            assert!(Plan::parse(&other, 4).is_none(), "index {i}");
        }
        let mut hs = CONFIG[..25].to_vec();
        hs.extend_from_slice(&CONFIG[31..38]);
        hs[2] = 32;
        hs[23] = 2;
        hs[30] = 2;
        assert!(Plan::parse(&hs, 3).is_some());
        assert!(Plan::parse(&hs, 1).is_none());
        hs[22..24].copy_from_slice(&[64, 0]);
        hs[29..31].copy_from_slice(&[64, 0]);
        assert!(Plan::parse(&hs, 1).is_some());
        assert!(Plan::parse(&hs, 2).is_none());
    }

    #[test]
    fn reset_targets_interface_and_endpoint_addresses() {
        let mut config = CONFIG;
        config[11] = 4;
        config[20] = 0x8f;
        config[33] = 7;
        let p = Plan::parse(&config, 4).unwrap();
        assert_eq!(p.reset(), [0x21, 0xff, 0, 0, 4, 0, 0, 0]);
        assert_eq!(p.input.clear_halt(), [2, 1, 0, 0, 0x8f, 0, 0, 0]);
        assert_eq!(p.output.clear_halt(), [2, 1, 0, 0, 7, 0, 0, 0]);
    }

    #[test]
    fn short_data_never_passes_and_command_failure_is_not_a_phase_error() {
        let mut csw = [0; CSW];
        csw[..4].copy_from_slice(b"USBS");
        assert_eq!(outcome(0, &csw, 512, false), Outcome::Reset);
        csw[8..12].copy_from_slice(&512u32.to_le_bytes());
        assert_eq!(outcome(0, &csw, 512, true), Outcome::Reset);
        csw[12] = 1;
        assert_eq!(outcome(0, &csw, 512, false), Outcome::Failed);
        assert_eq!(outcome(0, &csw, 511, false), Outcome::Reset);
        csw[12] = 2;
        assert_eq!(outcome(0, &csw, 512, false), Outcome::Reset);
    }

    #[test]
    fn full_bulk_payload_stays_in_one_boundary_and_encodes_both_directions() {
        for page in 0..16 {
            let base = 0xfffe_0000 + page * 4096;
            let padding = payload_padding(base);
            assert!(padding <= MAX_TRANSFER - 4096);
            let start = base + padding as u64;
            assert_eq!(start >> 16, (start + MAX_TRANSFER as u64 - 1) >> 16);
        }
        let last = u32::MAX - 63;
        for (command, direction, op) in [
            (Command::Read(last), 0x80, 0x28),
            (Command::Write(last), 0, 0x2a),
        ] {
            let wrapper = command.wrapper(7, 32768).unwrap();
            assert_eq!(&wrapper[8..13], &[0, 128, 0, 0, direction]);
            assert_eq!(&wrapper[15..25], &[op, 0, 255, 255, 255, 192, 0, 0, 64, 0]);
        }
        assert!(Command::Read(last + 1).wrapper(7, MAX_TRANSFER).is_err());
        assert!(Command::Write(last + 1).wrapper(7, MAX_TRANSFER).is_err());
    }

    #[test]
    fn writes_are_bounded_data_out_and_never_replayable() {
        let write = Command::Write(0x12345678);
        let cbw = write.wrapper(11, 2048).unwrap();
        assert_eq!(&cbw[8..15], &[0, 8, 0, 0, 0, 0, 10]);
        assert_eq!(&cbw[15..25], &[0x2a, 0, 0x12, 0x34, 0x56, 0x78, 0, 0, 4, 0]);
        assert!(!write.replayable());
        assert!(!Command::Synchronize.replayable());
        assert!(Command::Read(5).replayable());
        for len in [0, 1, 511, 513, MAX_TRANSFER + 512] {
            assert!(write.wrapper(0, len).is_err());
        }
        assert!(Command::Write(u32::MAX).wrapper(1, 1024).is_err());
        assert_eq!(
            &Command::Synchronize.wrapper(1, 0).unwrap()[12..25],
            &[0, 0, 10, 0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert!(Command::Synchronize.wrapper(1, 512).is_err());
    }

    #[test]
    fn write_probe_requires_protection_check_and_a_completed_barrier() {
        for (header, sense) in [
            ([3, 0, 0x80, 0], Ok(true)),
            ([2, 0, 0, 0], Ok(true)),
            ([3, 0, 0, 0], Ok(false)),
            ([3, 0, 0, 0], Err("disconnected")),
        ] {
            let mut calls = 0;
            let result = probe_writes(|cmd, bytes| {
                calls += 1;
                assert!(matches!(cmd, Command::ModeSense));
                bytes.copy_from_slice(&header);
                sense
            });
            assert_eq!(calls, 1);
            assert_eq!(result, sense.map(|_| false));
        }
        for barrier in [Ok(true), Ok(false), Err("lost status")] {
            let mut calls = 0;
            let result = probe_writes(|cmd, bytes| {
                calls += 1;
                match (calls, cmd) {
                    (1, Command::ModeSense) => {
                        bytes.copy_from_slice(&[3, 0, 0, 0]);
                        Ok(true)
                    }
                    (2, Command::Synchronize) if bytes.is_empty() => barrier,
                    _ => panic!("unexpected write probe or retry"),
                }
            });
            assert_eq!(calls, 2);
            assert_eq!(result, barrier);
        }
    }

    #[test]
    fn require_explicit_unprotected_mode_header() {
        assert_eq!(
            &Command::ModeSense.wrapper(1, 4).unwrap()[12..21],
            &[128, 0, 6, 0x1a, 8, 0x3f, 0, 4, 0]
        );
        assert!(unprotected([3, 0, 0, 0]));
        assert!(unprotected([35, 0, 16, 0]));
        for h in [
            [0; 4],
            [2, 0, 0, 0],
            [3, 0, 128, 0],
            [31, 0, 0x90, 0],
            [12, 0, 0, 8],
            [3, 1, 0, 0],
        ] {
            assert!(!unprotected(h));
        }
    }

    #[test]
    fn read_wrappers_are_exact() {
        let read = Command::Read(0x12345678).wrapper(0x04030201, 1024).unwrap();
        assert_eq!(
            &read[..15],
            b"USBC\x01\x02\x03\x04\x00\x04\x00\x00\x80\x00\x0a"
        );
        assert_eq!(
            &read[15..25],
            &[0x28, 0, 0x12, 0x34, 0x56, 0x78, 0, 0, 2, 0]
        );
        assert_eq!(&read[25..], &[0; 6]);
        for bytes in [0, 1, 513, MAX_TRANSFER + SECTOR] {
            assert!(Command::Read(0).wrapper(1, bytes).is_err());
        }
        assert!(Command::Read(u32::MAX).wrapper(1, 1024).is_err());
        assert!(Command::Ready.wrapper(1, 1).is_err());
        assert_eq!(Command::Capacity.wrapper(2, 8).unwrap()[15], 0x25);
        assert_eq!(Command::Sense.wrapper(3, 18).unwrap()[19], 18);
    }

    #[test]
    fn status_and_geometry_reject_incomplete_or_ambiguous_results() {
        let mut csw = *b"USBS\x01\0\0\0\0\0\0\0\0";
        assert_eq!(outcome(1, &csw, 512, true), Outcome::Passed);
        assert_eq!(outcome(2, &csw, 512, true), Outcome::Reset);
        for i in [0, 8, 11, 12] {
            let mut bad = csw;
            bad[i] = 2;
            assert_eq!(outcome(1, &bad, 512, true), Outcome::Reset);
        }
        csw[12] = 1;
        assert_eq!(outcome(1, &csw, 512, true), Outcome::Failed);
        assert_eq!(sectors([0, 0, 0x3f, 255, 0, 0, 2, 0]), Ok(16384));
        assert!(sectors([255, 255, 255, 255, 0, 0, 2, 0]).is_err());
        assert!(sectors([0, 0, 0, 1, 0, 0, 16, 0]).is_err());
    }
}
