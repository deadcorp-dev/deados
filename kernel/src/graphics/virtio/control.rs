//! Two independent split-ring chains. Used elements identify the chain,
//! not its submission order. Only reset can cancel a loan.
use super::{
    Command, HEADER, REPLY_WORDS, Virgl2, completed,
    virgl::{
        SUBMIT_3D,
        frame::{Formats, compute},
    },
};

pub const CHAINS: usize = 2;

/// Encoded packets also include resource and transfer requests. Only
/// SUBMIT_3D may wait for shader compilation and GPU execution.
#[derive(Clone, Copy, Debug)]
pub enum Request {
    Standard(Command),
    Virgl(u32),
}

impl Request {
    pub fn command(self) -> Option<Command> {
        match self {
            Self::Standard(cmd) => Some(cmd),
            Self::Virgl(_) => None,
        }
    }

    fn budget(self, hz: u64) -> u64 {
        // Local watchdog policy. Virtio specifies fence semantics but
        // does not prescribe a completion interval.
        match self {
            Self::Virgl(SUBMIT_3D) => hz.saturating_mul(2),
            _ => hz,
        }
    }
}

struct Pending {
    request: Request,
    ticket: u64,
    start: u64,
}

#[derive(Default)]
pub struct Control {
    available: u16,
    used: u16,
    sequence: u64,
    formats: Option<Formats>,
    capset: Option<Virgl2>,
    compute: Option<bool>,
    pub compute_groups_x: u32,
    pub vertex_storage: bool,
    pub image_store: bool,
    pending: [Option<Pending>; CHAINS],
}

impl Control {
    pub fn capset(&self) -> Option<Virgl2> {
        self.capset
    }
    pub fn compute(&self) -> Option<bool> {
        self.compute
    }

    pub fn formats(&self) -> Option<Formats> {
        self.formats
    }

    /// A timeout or an invalid reply does not return a DMA loan. A
    /// deliberate context teardown must observe both descriptors idle.
    pub fn idle(&self) -> bool {
        self.available == self.used && self.pending.iter().all(Option::is_none)
    }

    pub fn available(&self) -> u16 {
        self.available
    }
    pub fn used(&self) -> u16 {
        self.used
    }

    /// Check before writing even the first word of the next packet.
    pub fn ticket(&self, slot: usize) -> Result<u64, &'static str> {
        if !matches!(self.pending.get(slot), Some(None)) {
            return Err("control queue busy");
        }
        self.sequence.checked_add(1).ok_or("fence exhausted")
    }

    pub fn begin(&mut self, slot: usize, request: Request, now: u64) -> Result<(), &'static str> {
        self.sequence = self.ticket(slot)?;
        self.pending[slot] = Some(Pending {
            request,
            start: now,
            ticket: self.sequence,
        });
        self.available = self.available.wrapping_add(1);
        Ok(())
    }

    pub fn outstanding(&self, slot: usize) -> Option<(u64, Option<Command>)> {
        self.pending
            .get(slot)?
            .as_ref()
            .map(|r| (r.ticket, r.request.command()))
    }

    /// A second stream packet may only accompany a SUBMIT_3D,
    /// never a transfer, read or resource operation on chain zero.
    pub fn packet_active(&self) -> bool {
        matches!(
            self.pending[0].as_ref().map(|p| p.request),
            Some(Request::Virgl(SUBMIT_3D))
        )
    }

    /// Hint for an extra pass between the regular device pump and
    /// waking waiters. Even a malformed advance must go through poll.
    /// This observation never acknowledges a descriptor or a deadline.
    pub fn response_visible(&self, read_used: impl FnOnce() -> u16) -> bool {
        self.available != self.used && read_used() != self.used
    }

    /// Reap published completions first, including out-of-order replies.
    /// Each loan keeps its original start time when the other chain retires.
    pub fn poll(
        &self,
        mut read_used: impl FnMut() -> u16,
        ticks: impl FnOnce() -> u64,
        hz: u64,
        expired: impl FnOnce(u64, Request, u64),
    ) -> Result<Option<u16>, &'static str> {
        if self.available == self.used {
            return Err("no control request");
        }
        let mut used = read_used();
        if used == self.used {
            let now = ticks();
            let Some(r) = self
                .pending
                .iter()
                .flatten()
                .find(|r| now.wrapping_sub(r.start) >= r.request.budget(hz))
            else {
                return Ok(None);
            };
            // The CPU can be descheduled between the first ring load and
            // the clock sample. Confirm the ring is still empty at expiry.
            used = read_used();
            if used == self.used {
                expired(r.ticket, r.request, now.wrapping_sub(r.start));
                return Err("command timeout");
            }
        }
        if used.wrapping_sub(self.used) > self.available.wrapping_sub(self.used) {
            return Err("invalid control index");
        }
        Ok(Some(used))
    }

    /// Only call after observing a used element with an acquire fence.
    /// Bound the device-selected slot and length before reading any reply.
    pub fn complete(
        &mut self,
        head: u32,
        bytes: u32,
        read: impl FnOnce(usize, &mut [u32]),
    ) -> Result<usize, &'static str> {
        let slot = (head / 2) as usize;
        let (ticket, command) = self.outstanding(slot).ok_or("unknown control chain")?;
        let caps = matches!(
            command,
            Some(Command::VirglCaps | Command::CapsetInfo(_) | Command::VirglCaps2(_))
        );
        let count = if caps && bytes == (HEADER * 4) as u32 {
            HEADER
        } else {
            command.map_or(HEADER, Command::response_words)
        };
        if head % 2 != 0 || bytes != (count * 4) as u32 {
            return Err("invalid control completion");
        }
        // Frame, transfer and flush acknowledgements only return a
        // header. Reserve initialization of the full scratch buffer for
        // display and capability data. Short capability errors still pass
        // through the command-specific validation below.
        let mut header;
        let mut extended;
        let reply = if count == HEADER {
            header = [0; HEADER];
            &mut header[..]
        } else {
            extended = [0; REPLY_WORDS];
            &mut extended[..count]
        };
        read(slot, reply);
        let valid = match command {
            Some(cmd) => cmd.completed(ticket, reply),
            None => completed(false, ticket, reply),
        };
        if !valid {
            return Err("command rejected or stale fence");
        }
        if matches!(command, Some(Command::CapsetInfo(_))) {
            self.capset = Virgl2::info(&reply[HEADER..]);
        } else if matches!(command, Some(Command::VirglCaps2(_))) {
            let caps = &reply[HEADER..];
            self.compute = Some(compute::supported(caps));
            // virgl_caps_v2.max_shader_buffer_other_stages. Support
            // for compute and fragment storage alone is insufficient.
            self.vertex_storage = self.compute == Some(true) && caps[109] != 0;
            // max_shader_image_frag_compute and the RGBA8 sampler bit.
            self.image_store = self.compute == Some(true) && caps[110] != 0 && caps[3] & 8 != 0;
            self.compute_groups_x = if self.compute == Some(true) {
                caps[115]
            } else {
                0
            };
        } else if caps {
            // VirGL v1 uses the sampler mask for texture formats,
            // including depth. The depthstencil mask can be entirely
            // empty even on renderers exposing both Z16 and Z32_FLOAT.
            self.formats = Some(Formats::from_caps(&reply[HEADER..]));
        }
        self.used = self.used.wrapping_add(1);
        self.pending[slot] = None;
        Ok(slot)
    }

    /// Only after reset. Do not recycle old fence numbers.
    pub fn reset(&mut self) {
        self.available = 0;
        self.used = 0;
        self.pending = [None, None];
        self.formats = None;
        self.capset = None;
        self.compute = None;
        self.compute_groups_x = 0;
        self.vertex_storage = false;
        self.image_store = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready(q: &Control, used: u16, now: u64, hz: u64) -> Result<bool, &'static str> {
        q.poll(|| used, || now, hz, |_, _, _| {})
            .map(|result| result.is_some())
    }

    fn reply(words: &mut [u32], ticket: u64) {
        words.copy_from_slice(&[0x1100, 1, ticket as u32, (ticket >> 32) as u32, 0, 0]);
    }

    fn compute_reply(w: &mut [u32], ticket: u64) {
        w[..6].copy_from_slice(&[0x1103, 1, ticket as u32, (ticket >> 32) as u32, 0, 0]);
        let p = &mut w[6..];
        p[0] = 2;
        p[3] = 8;
        p[98] = 192;
        p[108..=110].fill(1);
        p[113] = 256;
        p[115..121].fill(256);
    }

    #[test]
    fn compute_caps_require_an_enumerated_size_and_matching_fences() {
        let mut q = Control::default();
        let mut request = [0; super::super::REQUEST_WORDS];
        let info = Command::CapsetInfo(1);
        assert_eq!(info.encode(1, 1, 1, &mut request), Some(8));
        assert_eq!(&request[..8], &[0x108, 1, 1, 0, 0, 0, 1, 0]);
        for (i, (id, size)) in [(1, 484), (2, 0), (2, 485), (2, 4096), (2, 484)]
            .into_iter()
            .enumerate()
        {
            q.begin(0, Request::Standard(info), 0).unwrap();
            q.complete(0, 40, |_, w| {
                w.copy_from_slice(&[0x1102, 1, i as u32 + 1, 0, 0, 0, id, 2, size, 0])
            })
            .unwrap();
            assert_eq!(q.capset().is_some(), i == 4);
        }
        let cmd = Command::VirglCaps2(q.capset().unwrap());
        assert_eq!(cmd.encode(1, 1, 6, &mut request), Some(8));
        assert_eq!(&request[..8], &[0x109, 1, 6, 0, 0, 0, 2, 2]);
        q.begin(0, Request::Standard(cmd), 0).unwrap();
        assert!(q.complete(0, 504, |_, _| unreachable!()).is_err());
        assert!(
            q.complete(0, 508, |_, w| w[..6]
                .copy_from_slice(&[0x1103, 1, 5, 0, 0, 0]))
                .is_err()
        );
        assert_eq!(q.compute(), None);
        q.complete(0, 508, |_, w| compute_reply(w, 6)).unwrap();
        assert_eq!(q.compute(), Some(true));
        assert_eq!(q.compute_groups_x, 256);
        assert!(q.vertex_storage);
        assert!(q.image_store);
        q.reset();
        assert_eq!(q.compute(), None);
        assert_eq!(q.compute_groups_x, 0);
        assert!(!q.vertex_storage);
        assert!(!q.image_store);
        assert!(q.capset().is_none());
        q.begin(0, Request::Standard(cmd), 0).unwrap();
        q.complete(0, 24, |_, w| w.copy_from_slice(&[0x1205, 1, 7, 0, 0, 0]))
            .unwrap();
        assert_eq!(q.compute(), Some(false));
    }

    #[test]
    fn repeated_recovery_reprobes_caps_and_refuses_previous_completions() {
        // Model confirmed resets in memory. Start near the carry into the
        // high fence word and alternate the surviving descriptor.
        let mut q = Control {
            sequence: u32::MAX as u64 - 2,
            ..Default::default()
        };
        let mut interrupted = 0;
        for generation in 0..64 {
            let slot = generation % 2;
            let head = 2 * slot as u32;
            assert!(q.idle() && q.capset().is_none() && q.compute().is_none());
            assert!(!q.vertex_storage && !q.image_store && q.compute_groups_x == 0);
            let info = q.ticket(slot).unwrap();
            assert!(info > interrupted);
            q.begin(slot, Request::Standard(Command::CapsetInfo(1)), 0)
                .unwrap();
            q.complete(head, 40, |_, w| {
                w[..6].copy_from_slice(&[0x1102, 1, info as u32, (info >> 32) as u32, 0, 0]);
                w[6..].copy_from_slice(&[2, 2, 484, 0]);
            })
            .unwrap();
            let caps = Command::VirglCaps2(q.capset().unwrap());
            let fence = q.ticket(slot).unwrap();
            q.begin(slot, Request::Standard(caps), 1).unwrap();
            assert!(
                q.complete(head, 508, |_, w| compute_reply(w, interrupted))
                    .is_err()
            );
            assert_eq!(q.compute(), None);
            assert!(!q.vertex_storage && !q.image_store && q.ticket(slot).is_err());
            let supported = generation % 2 == 0;
            if supported {
                q.complete(head, 508, |_, w| compute_reply(w, fence))
                    .unwrap();
            } else {
                q.complete(head, 24, |_, w| {
                    w.copy_from_slice(&[0x1205, 1, fence as u32, (fence >> 32) as u32, 0, 0]);
                })
                .unwrap();
            }
            assert_eq!(q.compute(), Some(supported));
            assert_eq!(q.compute_groups_x, if supported { 256 } else { 0 });
            assert_eq!((q.vertex_storage, q.image_store), (supported, supported));
            assert!(q.idle());

            let draw = Request::Virgl(SUBMIT_3D);
            let first = q.ticket(slot).unwrap();
            q.begin(slot, draw, 2).unwrap();
            interrupted = q.ticket(1 - slot).unwrap();
            q.begin(1 - slot, draw, 3).unwrap();
            assert!(
                q.complete(head, 24, |_, w| reply(w, first ^ (1u64 << 32)))
                    .is_err()
            );
            q.complete(head, 24, |_, w| reply(w, first)).unwrap();
            assert!(!q.idle());
            assert!(q.ticket(1 - slot).is_err());
            q.reset();
        }
        let ticket = q.ticket(0).unwrap();
        q.begin(0, Request::Virgl(SUBMIT_3D), 0).unwrap();
        assert!(q.complete(0, 24, |_, w| reply(w, interrupted)).is_err());
        q.complete(0, 24, |_, w| reply(w, ticket)).unwrap();
        assert!(q.idle());
    }

    #[test]
    fn optional_formats_require_the_matching_fenced_virgl_mask() {
        let mut words = [0; super::super::REQUEST_WORDS];
        let cmd = Command::VirglCaps;
        assert_eq!(cmd.encode(1, 1, 9, &mut words), Some(8));
        assert_eq!(&words[..8], &[0x109, 1, 9, 0, 0, 0, 1, 1]);
        assert_eq!(cmd.response_words(), 83);
        let mut q = Control::default();
        for (version, low, high, srgb_sampler, depth16) in [
            (0, 1 << 16, 256, false, false),
            (0, 1 << 29, 128, false, false),
            (1, 1 << 29, 256, true, false),
            (1, 1 << 15, 128, false, false),
            (1, 1 << 18, 256, true, false),
            (1, 1 << 16, 128, false, true),
            (1, 1 << 19, 256, true, false),
            (1, 1 << 20, 128, false, false),
            (1, 0xf03727fe, 256, true, true),
        ] {
            let fence = q.ticket(0).unwrap();
            q.begin(0, Request::Standard(cmd), 0).unwrap();
            assert!(q.complete(0, 328, |_, _| unreachable!()).is_err());
            assert!(
                q.complete(0, 332, |_, w| {
                    w[..6].copy_from_slice(&[0x1103, 1, 0, 0, 0, 0]);
                })
                .is_err()
            );
            assert_eq!(q.formats(), None);
            q.complete(0, 332, |_, w| {
                w[..6].copy_from_slice(&[0x1103, 1, fence as u32, 0, 0, 0]);
                w[6] = version;
                w[7] = low;
                // RG16 and RG32F belong to different words of the mask.
                w[8] = if high == 128 { 1 << 17 } else { 1 << 16 };
                w[10] = high;
                w[23] = 0xf00027fe;
                w[26] = 256;
                // Other masks must not confer sampler support.
                if !depth16 {
                    w[39] = 1 << 16;
                }
            })
            .unwrap();
            use deados_abi::graphics::frame::TextureFormat::*;
            let formats = q.formats().unwrap();
            assert_eq!(formats.samples(Srgba8), srgb_sampler);
            assert_eq!(formats.samples(Rg16Unorm), version != 0 && high == 128);
            assert_eq!(
                formats.samples(Rg32Float),
                version != 0 && low & (1 << 29) != 0
            );
            assert_eq!(formats.depth16(), depth16);
            assert_eq!(formats.stencil8(), low == 1 << 20 || low == 0xf03727fe);
            q.reset();
            assert_eq!(q.formats(), None);
        }
        let fence = q.ticket(1).unwrap();
        q.begin(1, Request::Standard(cmd), 0).unwrap();
        assert!(q.complete(2, 24, |_, w| reply(w, fence)).is_err());
        q.complete(2, 24, |_, w| {
            reply(w, fence);
            w[0] = 0x1205;
        })
        .unwrap();
        assert_eq!(q.formats(), Some(Formats::default()));
    }

    #[test]
    fn late_reply_hint_never_retires_a_loan_or_suppresses_timeout_validation() {
        let mut q = Control {
            used: u16::MAX,
            available: u16::MAX,
            ..Default::default()
        };
        assert!(!q.response_visible(|| panic!()));
        let ticket = q.ticket(0).unwrap();
        q.begin(0, Request::Virgl(SUBMIT_3D), 0).unwrap();
        assert!(!q.response_visible(|| u16::MAX));
        assert!(
            q.poll(|| u16::MAX, || 100, 10, |id, _, _| assert_eq!(id, ticket))
                .is_err()
        );
        assert!(q.response_visible(|| 1));
        assert!(q.poll(|| 1, || panic!(), 10, |_, _, _| panic!()).is_err());
        assert!(q.response_visible(|| 0));
        assert_eq!(q.used(), u16::MAX);
        assert!(q.complete(0, 24, |_, w| reply(w, ticket + 1)).is_err());
        assert!(q.response_visible(|| 0));
        assert_eq!(
            q.poll(|| 0, || panic!(), 10, |_, _, _| panic!()),
            Ok(Some(0))
        );
        assert_eq!(q.complete(0, 24, |_, w| reply(w, ticket)), Ok(0));
        assert!(!q.response_visible(|| panic!()));
    }

    #[test]
    fn reverse_completion_and_slot_reuse_across_ring_wrap() {
        let mut q = Control {
            used: u16::MAX,
            available: u16::MAX,
            sequence: u32::MAX as u64,
            ..Default::default()
        };
        assert!(!q.packet_active());
        let draw = q.ticket(0).unwrap();
        q.begin(0, Request::Virgl(SUBMIT_3D), 1).unwrap();
        assert!(q.packet_active());
        assert_eq!(q.ticket(1), Ok(draw + 1));
        q.begin(1, Request::Virgl(SUBMIT_3D), 2).unwrap();
        assert_eq!(q.available(), 1);
        assert!(q.begin(1, Request::Virgl(SUBMIT_3D), 3).is_err());
        assert!(q.begin(2, Request::Virgl(SUBMIT_3D), 3).is_err());
        assert_eq!(ready(&q, u16::MAX, 3, 5), Ok(false));
        assert!(ready(&q, 2, 4, 5).is_err());
        assert_eq!(ready(&q, 1, 4, 5), Ok(true));
        assert_eq!(
            q.complete(2, 24, |slot, words| {
                assert_eq!(slot, 1);
                reply(words, draw + 1)
            }),
            Ok(1)
        );
        assert_eq!(q.used(), 0);
        assert!(q.ticket(0).is_err());
        assert!(q.complete(2, 24, |_, _| panic!()).is_err());
        q.begin(1, Request::Virgl(SUBMIT_3D), 5).unwrap();
        assert_eq!(ready(&q, 1, 8, 5), Ok(true));
        assert_eq!(q.complete(0, 24, |_, w| reply(w, draw)), Ok(0));
        assert!(!q.packet_active());
        assert_eq!(ready(&q, 1, 9, 5), Ok(false));
        assert_eq!(q.complete(2, 24, |_, w| reply(w, draw + 2)), Ok(1));
        assert_eq!(q.used(), q.available());
        assert!(ready(&q, 2, 10, 5).is_err());
    }

    #[test]
    fn delayed_submission_keeps_its_fence_across_another_completion() {
        let mut q = Control::default();
        q.begin(0, Request::Virgl(SUBMIT_3D), u64::MAX - 99)
            .unwrap();
        q.begin(1, Request::Standard(Command::Create), 5).unwrap();
        assert_eq!(ready(&q, 0, 30, 100), Ok(false));
        assert_eq!(ready(&q, 1, 45, 100), Ok(true));
        assert_eq!(q.complete(2, 24, |_, w| reply(w, 2)), Ok(1));
        assert_eq!(ready(&q, 1, 99, 100), Ok(false));
        assert_eq!(ready(&q, 1, 100, 100), Err("command timeout"));
        assert!(q.ticket(0).is_err());
        assert_eq!(q.ticket(1), Ok(3));
        q.reset();
        assert_eq!(q.ticket(0), Ok(3));
    }

    #[test]
    fn expiry_rechecks_the_ring_and_still_validates_length_head_and_fence() {
        for second in [0, 1, 2] {
            let mut q = Control::default();
            q.begin(0, Request::Virgl(SUBMIT_3D), 15).unwrap();
            let mut reads = [0, second].into_iter();
            let mut timeout = None;
            let polled = q.poll(
                || reads.next().unwrap(),
                || 215,
                100,
                |ticket, request, age| {
                    assert!(matches!(request, Request::Virgl(SUBMIT_3D)));
                    timeout = Some((ticket, age));
                },
            );
            assert_eq!(reads.next(), None);
            if second == 0 {
                assert_eq!(timeout, Some((1, 200)));
                assert_eq!(polled, Err("command timeout"));
            } else {
                assert!(timeout.is_none());
                if second == 2 {
                    assert_eq!(polled, Err("invalid control index"));
                } else {
                    assert_eq!(polled, Ok(Some(1)));
                    assert!(q.complete(0, 20, |_, _| panic!()).is_err());
                    assert!(q.complete(2, 24, |_, _| panic!()).is_err());
                    assert!(q.complete(0, 24, |_, w| reply(w, 2)).is_err());
                    assert!(q.ticket(0).is_err());
                    assert_eq!(q.complete(0, 24, |_, w| reply(w, 1)), Ok(0));
                    continue;
                }
            }
            assert!(q.ticket(0).is_err());
        }
    }

    #[test]
    fn slow_submission_never_extends_a_transfer_or_control_request() {
        for request in [
            Request::Standard(Command::DisplayInfo),
            Request::Virgl(0x204),
            Request::Virgl(0x205),
            Request::Virgl(0x206),
        ] {
            let mut q = Control::default();
            q.begin(0, Request::Virgl(SUBMIT_3D), 10).unwrap();
            q.begin(1, request, 35).unwrap();
            assert_eq!(ready(&q, 0, 134, 100), Ok(false));
            let mut id = 0;
            assert_eq!(
                q.poll(|| 0, || 135, 100, |ticket, _, _| id = ticket),
                Err("command timeout")
            );
            assert_eq!(id, 2);
            assert!(q.ticket(0).is_err() && q.ticket(1).is_err());
        }
    }

    #[test]
    fn interrupted_scene_and_draw_cannot_authorize_teardown_or_stale_replies() {
        for first in [0, 1] {
            let mut q = Control {
                available: u16::MAX,
                used: u16::MAX,
                ..Default::default()
            };
            assert!(q.idle());
            let region = super::super::Region::full(3, 5);
            q.begin(0, Request::Virgl(SUBMIT_3D), 0).unwrap();
            q.begin(1, Request::Standard(Command::Transfer(region)), 0)
                .unwrap();
            assert!(!q.idle());
            q.complete(2 * first, 24, |_, w| reply(w, 1 + u64::from(first)))
                .unwrap();
            assert!(!q.idle());
            let other = 1 - first;
            assert!(ready(&q, 0, 201, 100).is_err());
            assert!(!q.idle());
            let stale = 1 + u64::from(other);
            // Model a confirmed transport reset without touching hardware.
            q.reset();
            assert!(q.idle());
            let fresh = q.ticket(other as usize).unwrap();
            q.begin(other as usize, Request::Virgl(SUBMIT_3D), 205)
                .unwrap();
            assert!(q.complete(other * 2, 24, |_, w| reply(w, stale)).is_err());
            assert!(!q.idle());
            q.complete(other * 2, 24, |_, w| reply(w, fresh)).unwrap();
            assert!(q.idle());
        }
    }

    #[test]
    fn independent_deadlines_and_reset_after_two_unconfirmed_requests() {
        let mut q = Control::default();
        q.begin(0, Request::Standard(Command::Create), u64::MAX - 2)
            .unwrap();
        q.begin(1, Request::Virgl(SUBMIT_3D), 0).unwrap();
        assert_eq!(ready(&q, 0, 1, 5), Ok(false));
        assert_eq!(ready(&q, 0, 2, 5), Err("command timeout"));
        assert!(matches!(q.outstanding(0), Some((1, Some(Command::Create)))));
        assert!(q.ticket(0).is_err() && q.ticket(1).is_err());
        q.reset();
        assert_eq!(q.available(), 0);
        assert_eq!(q.used(), 0);
        assert_eq!(q.ticket(0), Ok(3));
        assert_eq!(q.ticket(1), Ok(3));
        q.begin(1, Request::Virgl(SUBMIT_3D), 3).unwrap();
        assert!(q.complete(2, 24, |_, r| reply(r, 2)).is_err());
        assert!(q.ticket(1).is_err());
    }

    #[test]
    fn malformed_completions_keep_both_loans_until_reset() {
        for (id, bytes, fence, status) in [
            (1, 24, 1, 0x1100),
            (u32::MAX, 24, 1, 0x1100),
            (4, 24, 1, 0x1100),
            (0, 20, 1, 0x1100),
            (0, 28, 1, 0x1100),
            (0, 24, 1 + (1u64 << 32), 0x1100),
            (0, 24, 1, 0x1200),
            (2, 24, 1, 0x1100),
        ] {
            let mut q = Control::default();
            q.begin(0, Request::Virgl(SUBMIT_3D), 0).unwrap();
            q.begin(1, Request::Virgl(SUBMIT_3D), 0).unwrap();
            assert!(
                q.complete(id, bytes, |slot, r| {
                    assert_eq!(id, slot as u32 * 2);
                    assert_eq!(bytes, 24);
                    reply(r, fence);
                    r[0] = status;
                })
                .is_err()
            );
            assert_eq!(q.used(), 0);
            assert!(q.ticket(0).is_err() && q.ticket(1).is_err());
        }
        let mut q = Control {
            sequence: u64::MAX,
            ..Default::default()
        };
        assert!(q.begin(0, Request::Virgl(SUBMIT_3D), 0).is_err());
    }
}
