//! Optional elapsed-time counters for the BSP. Aggregate in ticks and
//! write only at shutdown, outside the measured work. A normal kernel
//! carries neither timer storage nor extra timestamp reads.
#[cfg(feature = "virgl-profile")]
use crate::drivers::clock::stamp;
#[cfg(feature = "virgl-profile")]
use deados_kernel::graphics::virtio::cadence::{Cadence, MARKS};

#[derive(Default, Clone, Copy)]
pub(crate) struct Start {
    #[cfg(feature = "virgl-profile")]
    ticks: u64,
}

impl Start {
    pub(crate) fn now() -> Self {
        Self {
            #[cfg(feature = "virgl-profile")]
            ticks: stamp(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Stage {
    Geometry,
    Image,
    Capture,
    Encode,
    Publish,
    DrawWait,
    Poll,
    DirectWait,
    DirectLatency,
    FlushPublish,
    FlushLatency,
    MaskedLatency,
    CursorMove,
    CursorLatency,
    CursorWait,
    Clear,
    Color,
    Depth,
    Map,
    Copy,
    SwapBlit,
    SwapFlush,
    RestoreRead,
    RestoreCopy,
    BlitToFlush,
    FrameFlush,
    StreamCall,
    StreamTrace,
    StreamPoll,
    DisplayTrace,
}

#[cfg(feature = "virgl-profile")]
#[derive(Default)]
struct Sample {
    count: u64,
    total: u64,
    peak: u64,
}

#[derive(Default)]
pub(super) struct Profile {
    #[cfg(feature = "virgl-profile")]
    pub(super) cadence: Cadence,
    #[cfg(feature = "virgl-profile")]
    pub(super) waiter_checks: u64,
    #[cfg(feature = "virgl-profile")]
    pub(super) late_replies: u64,
    #[cfg(feature = "virgl-profile")]
    pub(super) blocked_reads: u64,
    #[cfg(feature = "virgl-profile")]
    samples: [Sample; Stage::DisplayTrace as usize + 1],
    flushes: [Start; deados_kernel::graphics::virtio::CHAINS],
    frames: [Start; deados_kernel::graphics::virtio::CHAINS],
}

impl Profile {
    pub(super) fn record(&mut self, stage: Stage, start: Start) {
        #[cfg(feature = "virgl-profile")]
        {
            let elapsed = stamp().wrapping_sub(start.ticks);
            let sample = &mut self.samples[stage as usize];
            sample.count = sample.count.saturating_add(1);
            sample.total = sample.total.saturating_add(elapsed);
            sample.peak = sample.peak.max(elapsed);
        }
        #[cfg(not(feature = "virgl-profile"))]
        let _ = (stage, start);
    }

    pub(super) fn submitted(&mut self, slot: usize) {
        self.frames[slot] = Start::now();
        #[cfg(feature = "virgl-profile")]
        self.cadence.submitted(slot, self.frames[slot].ticks);
    }

    pub(super) fn flushed(&mut self, slot: usize, start: Start) {
        self.record(Stage::FlushPublish, start);
        self.flushes[slot] = Start::now();
    }

    pub(super) fn retired(&mut self, slot: usize, masked: bool) {
        #[cfg(feature = "virgl-profile")]
        self.cadence.retired(slot, stamp());
        self.record(Stage::FlushLatency, self.flushes[slot]);
        self.record(Stage::DirectLatency, self.frames[slot]);
        if masked {
            self.record(Stage::MaskedLatency, self.frames[slot]);
        }
    }

    /// Device totals, including other clients. Sample only at pool
    /// reclamation so reporting does not add work to the frame loop.
    #[cfg(feature = "virgl-profile")]
    pub(super) fn report_streams(&self, hz: u64, owner: u32) {
        use Stage::*;
        use core::fmt::Write;
        let _ = writeln!(
            super::Serial::emergency(),
            "deados: VirGL waiters pid={owner} checks={} visible={} pending_reads={}",
            self.waiter_checks,
            self.late_replies,
            self.blocked_reads
        );
        for stage in [
            BlitToFlush,
            FrameFlush,
            StreamCall,
            StreamTrace,
            StreamPoll,
            DisplayTrace,
        ] {
            let s = &self.samples[stage as usize];
            let _ = writeln!(
                super::Serial::emergency(),
                "deados: VirGL timing pid={owner} {stage:?} count={} ticks={} peak={} hz={hz} gpu_bytes={}",
                s.count,
                s.total,
                s.peak,
                core::mem::size_of::<super::Gpu>()
            );
        }
    }

    #[cfg(feature = "virgl-profile")]
    pub(super) fn report(&self, hz: u64) {
        use super::Serial;
        use Stage::*;
        use core::fmt::Write;
        let _ = writeln!(Serial::emergency(), "deados: VirGL profile hz={hz}");
        let c = &self.cadence;
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirGL cadence submitted={} samples={} interval={} gap={} in_flight={} blocked={}",
            c.submissions,
            c.samples,
            c.interval,
            c.gap,
            c.in_flight,
            c.blocked
        );
        for (mark, phase) in MARKS.iter().zip(&c.phases) {
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL phase {mark:?} ticks={} peak={} retired={} pump={} user={} idle={} join={}",
                phase.ticks,
                phase.peak,
                phase.retired,
                phase.pump,
                phase.user,
                phase.idle,
                phase.join
            );
        }
        for stage in [
            Geometry,
            Image,
            Capture,
            Encode,
            Publish,
            DrawWait,
            Poll,
            DirectWait,
            DirectLatency,
            FlushPublish,
            FlushLatency,
            MaskedLatency,
            CursorMove,
            CursorLatency,
            CursorWait,
            Clear,
            Color,
            Depth,
            Map,
            Copy,
            SwapBlit,
            SwapFlush,
            RestoreRead,
            RestoreCopy,
        ] {
            let s = &self.samples[stage as usize];
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL time {stage:?} count={} ticks={} peak={}",
                s.count,
                s.total,
                s.peak
            );
        }
    }
}
