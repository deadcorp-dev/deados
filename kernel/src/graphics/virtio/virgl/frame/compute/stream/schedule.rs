//! Chain zero owns the first packet. Chain one can accept a disjoint
//! packet, resource setup or desktop damage. CREATE, ATTACH and
//! LINK must each complete before the next step. A batch can overlap
//! independent damage but must wait for resource setup and arena reads.
use super::Control;

const LIMIT: usize = 16;

/// Sealed bodies between the current DMA loan and the writable tail.
/// Keep retired storage for the next burst. The queue owns every page
/// even if allocating a new tail or posting a command fails.
pub struct Backlog<T> {
    // Two sealed bodies plus one spare shared with chain one.
    packets: [Option<T>; 3],
    peer: Option<T>,
    lengths: [usize; 2],
    len: usize,
    pub peak: usize,
}

impl<T> Default for Backlog<T> {
    fn default() -> Self {
        Self {
            packets: [None, None, None],
            peer: None,
            lengths: [0; 2],
            len: 0,
            peak: 0,
        }
    }
}

impl<T> Backlog<T> {
    pub fn sealed(&self) -> usize {
        self.len
    }

    pub fn seal(
        &mut self,
        tail: &mut Option<T>,
        words: &mut usize,
        allocate: impl FnOnce() -> Option<T>,
    ) -> bool {
        if *words == 0 || tail.is_none() || self.len == self.lengths.len() {
            return false;
        }
        let spare = &mut self.packets[self.len];
        if spare.is_none() {
            *spare = allocate();
            if spare.is_none() {
                return false;
            }
        }
        core::mem::swap(tail, spare);
        self.lengths[self.len] = core::mem::take(words);
        self.len += 1;
        self.peak = self.peak.max(self.len);
        true
    }

    /// The caller has observed device completion of the previous loan.
    pub fn activate(&mut self, active: &mut T) -> Option<usize> {
        if self.len == 0 {
            return None;
        }
        core::mem::swap(active, self.packets[0].as_mut().unwrap());
        let n = self.lengths[0];
        self.packets[..self.len].rotate_left(1);
        self.lengths[..self.len].rotate_left(1);
        self.len -= 1;
        Some(n)
    }

    /// Only lend a complete tail when no sealed packet precedes it.
    /// Draw from idle FIFO storage before asking for new pages. The
    /// scheduler excludes another loan until chain one retires.
    pub fn lend(
        &mut self,
        tail: &mut Option<T>,
        allocate: impl FnOnce() -> Option<T>,
    ) -> Option<&mut T> {
        if self.peer.is_some() || self.len != 0 || tail.is_none() {
            return None;
        }
        self.peer = self
            .packets
            .iter_mut()
            .rev()
            .find_map(Option::take)
            .or_else(allocate);
        self.peer.as_ref()?;
        core::mem::swap(tail, &mut self.peer);
        self.peer.as_mut()
    }

    /// The secondary descriptor is idle again. A burst may have
    /// filled both FIFO slots during the loan.
    pub fn retire_peer(&mut self) {
        if let Some(empty) = self.packets.iter_mut().find(|p| p.is_none()) {
            *empty = self.peer.take();
        }
    }

    pub fn allocated(&self) -> usize {
        self.packets.iter().flatten().count() + usize::from(self.peer.is_some())
    }

    pub fn storage(self) -> impl Iterator<Item = T> {
        self.packets.into_iter().flatten().chain(self.peer)
    }
}

/// Idle-only wake hint for a polled transport. Back off when successive
/// halts produce no new completion. The caller restores the system
/// period on wake and never lengthens an existing timer request.
#[derive(Default)]
pub struct IdlePoll {
    observed: Option<u16>,
    interval: u32,
}

impl IdlePoll {
    pub fn shorten(
        &mut self,
        completed: u16,
        requested: u32,
        presenting: bool,
        reading: bool,
    ) -> Option<u32> {
        // A delayed blit also delays submission of its dependent flush.
        // Allow one extra timed wake before returning to the 10 ms cap
        // for scanout. Background work keeps exponential backoff.
        self.interval = if self.observed.replace(completed) != Some(completed) {
            2
        } else if presenting {
            (self.interval + 2).min(10)
        } else {
            (self.interval * 2).min(10)
        };
        // An explicit read owns the arena until its transfer retires. Try
        // one earlier wake after progress, retaining the stalled backoff.
        let delay = if reading && self.interval == 2 {
            1
        } else {
            self.interval
        };
        (delay < requested).then_some(delay)
    }
}

/// Frame packets read arena regions for vertex fetch. Compute packets
/// own the upload scratch area and write regions of the result arena.
/// Image stores and mixed packets touch both sub-contexts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    Frame(u64),
    Arena(u64),
    Both,
}

impl Access {
    pub fn merge(self, next: Self) -> Self {
        match (self, next) {
            (Self::Frame(a), Self::Frame(b)) => Self::Frame(a | b),
            (Self::Arena(a), Self::Arena(b)) => Self::Arena(a | b),
            _ => Self::Both,
        }
    }

    fn disjoint(self, other: Self) -> bool {
        match (self, other) {
            (Self::Frame(read), Self::Arena(write)) | (Self::Arena(write), Self::Frame(read)) => {
                read & write == 0
            }
            _ => false,
        }
    }
}

/// The entire packet controls hazard checks. Only the last body
/// determines whether adjacent dispatches can share compute setup.
#[derive(Clone, Copy)]
pub struct Tail {
    pub access: Access,
    pub dispatch: bool,
}

impl Tail {
    pub fn push(previous: Option<Self>, access: Access) -> Self {
        Self {
            access: previous.map_or(access, |tail| tail.access.merge(access)),
            dispatch: matches!(access, Access::Arena(_)),
        }
    }
}

#[derive(Default)]
pub struct Schedule {
    active: Option<(u64, Access)>,
    peer: bool,
    pub paired: u64,
    pub vertex_pairs: u64,
    pub paired_retired: u64,
    pub reversed: u64,
    scene: bool,
    scanout: bool,
    pub flush_batches: u64,
    pub flush_reads: u64,
    read_active: bool,
    pub scene_reads: u64,
    pub scene_batches: u64,
    waiting_read: Option<(u64, Control)>,
    controls: [Option<Control>; LIMIT],
    count: usize,
    pub peak: u32,
    pub batches: u64,
    pub allocations: u64,
    pub reads: u64,
}

impl Schedule {
    /// Capture the last batch containing work already accepted. A
    /// deferred packet has no device ticket until its dependencies retire.
    pub fn fence(&self, deferred: bool) -> u64 {
        self.batches + u64::from(deferred)
    }

    pub fn completed(&self, fence: u64) -> bool {
        // The second response may arrive first. Never advance the
        // visible prefix across a missing completion.
        match self.active {
            Some((first, _)) => fence < first,
            None => fence <= self.batches - u64::from(self.peer),
        }
    }

    /// Only a plain 3D loan leaves the other descriptor available
    /// for an independent scanout transfer. The caller must additionally
    /// exclude batches that publish to the screen.
    pub fn independent_transfer(&self) -> bool {
        self.active.is_some() && self.can_publish()
    }

    pub fn can_publish(&self) -> bool {
        !self.scene && !self.scanout && !self.peer && self.count == 0
    }

    pub fn publish(&mut self) -> Result<(), &'static str> {
        if !self.can_publish() {
            return Err("desktop chain occupied");
        }
        self.scene = true;
        self.peak = self
            .peak
            .max(1 + u32::from(self.active.is_some() || self.read_active));
        Ok(())
    }

    /// The blit has retired. Only the screen is loaned to FLUSH on
    /// chain one. Chain zero can now serve separate arena traffic.
    pub fn flush(&mut self, batch: u64) -> Result<(), &'static str> {
        if !self.can_publish() || !self.completed(batch) || self.active.is_some() {
            return Err("unresolved scanout dependency");
        }
        self.scanout = true;
        self.peak = self.peak.max(1 + u32::from(self.read_active));
        self.flush_reads += u64::from(self.read_active);
        Ok(())
    }

    pub fn flushing(&self) -> bool {
        self.scanout
    }

    pub fn publishing(&self) -> bool {
        self.scene
    }

    pub fn pending(&self) -> bool {
        self.active.is_some() || self.read_active || !self.can_publish()
    }

    pub fn fits(&self, n: usize) -> bool {
        n <= LIMIT - self.count
    }

    /// Only a disjoint scene may still hold the other chain. A new
    /// packet may depend on every queued resource and on the arena.
    pub fn runnable(&self, disjoint: bool) -> bool {
        self.active.is_none()
            && !self.peer
            && !self.read_active
            && self.count == 0
            && (!self.scene || disjoint)
    }

    pub fn submit(&mut self, disjoint: bool, access: Access) -> Result<(), &'static str> {
        if !self.runnable(disjoint) {
            return Err("unresolved stream dependency");
        }
        self.batches += 1;
        self.active = Some((self.batches, access));
        self.scene_batches += u64::from(self.scene);
        self.flush_batches += u64::from(self.scanout);
        self.peak = self.peak.max(1 + u32::from(self.scene || self.scanout));
        Ok(())
    }

    pub fn paired_active(&self) -> bool {
        self.peer
    }

    /// Each pair retires before another batch can reuse either
    /// domain. Resource setup, presentation and waiting readers take
    /// priority. The caller must pass the immediately following packet.
    pub fn can_pair(&self, access: Access) -> bool {
        self.can_publish()
            && !self.reading()
            && self
                .active
                .is_some_and(|(first, used)| first == self.batches && used.disjoint(access))
    }

    pub fn pair(&mut self, access: Access) -> Result<(), &'static str> {
        if !self.can_pair(access) {
            return Err("unresolved second packet dependency");
        }
        self.peer = true;
        self.batches += 1;
        self.paired += 1;
        if let Some((_, first)) = self.active
            && matches!((first,access),(Access::Frame(regions),_) | (_,Access::Frame(regions)) if regions!=0)
        {
            self.vertex_pairs += 1;
        }
        self.peak = 2;
        Ok(())
    }

    /// Keep later shader writes behind the transfer until the arena is free.
    pub fn read(&mut self, after: u64, command: Control) -> Result<(), &'static str> {
        if self.reading() || !matches!(command, Control::ReadBuffer { .. }) {
            return Err("unresolved transfer dependency");
        }
        self.waiting_read = Some((after, command));
        Ok(())
    }

    /// Read the arena on the producer's retired chain. A desktop transfer
    /// on the other chain borrows separate backing and can finish in either
    /// order. Keep the prior resource creation dependencies intact.
    pub fn ready_read(&mut self) -> Option<Control> {
        let (after, command) = self.waiting_read?;
        if self.active.is_some() || self.peer || self.count != 0 || !self.completed(after) {
            return None;
        }
        self.waiting_read = None;
        self.read_active = true;
        self.reads += 1;
        self.scene_reads += u64::from(self.scene);
        self.flush_reads += u64::from(self.scanout);
        self.peak = self.peak.max(1 + u32::from(self.scene || self.scanout));
        Some(command)
    }

    pub fn reading(&self) -> bool {
        self.waiting_read.is_some() || self.read_active
    }

    /// Return the first request only when the control chain was idle.
    pub fn allocate(&mut self, commands: &[Control]) -> Result<Option<Control>, &'static str> {
        if commands.is_empty() || !self.fits(commands.len()) {
            return Err("stream control capacity");
        }
        // Reads use chain zero and must carry their producer fence.
        // Reject the whole list before mutating the allocation FIFO.
        if commands
            .iter()
            .any(|c| matches!(c, Control::ReadBuffer { .. }))
        {
            return Err("buffer read on allocation chain");
        }
        let start = self.can_publish().then_some(commands[0]);
        for &c in commands {
            self.controls[self.count] = Some(c);
            self.count += 1;
        }
        self.allocations += 1;
        self.peak = self
            .peak
            .max(1 + u32::from(self.active.is_some() || self.read_active));
        Ok(start)
    }

    pub fn complete(&mut self, chain: usize) -> Result<Option<Control>, &'static str> {
        match chain {
            0 if self.read_active => {
                self.read_active = false;
                Ok(None)
            }
            0 if self.active.is_some() => {
                self.active = None;
                Ok(None)
            }
            1 if self.peer => {
                self.reversed += u64::from(self.active.is_some());
                self.peer = false;
                self.paired_retired += 1;
                Ok(self.controls[0])
            }
            1 if self.scanout => {
                self.scanout = false;
                Ok(self.controls[0])
            }
            1 if self.scene => {
                self.scene = false;
                Ok(self.controls[0])
            }
            1 if self.count > 0 => {
                self.count -= 1;
                self.controls.copy_within(1..=self.count, 0);
                self.controls[self.count] = None;
                Ok(self.controls[0])
            }
            _ => Err("unexpected stream completion"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disjoint_packets_retain_the_timeline_and_block_reuse_in_either_order() {
        for first in [0, 1] {
            for (a, b) in [
                (Access::Arena(u64::MAX), Access::Frame(0)),
                (Access::Frame(0), Access::Arena(u64::MAX)),
            ] {
                let mut s = Schedule::default();
                s.submit(false, a).unwrap();
                let tail = s.fence(true);
                assert!(s.pair(a).is_err());
                assert!(s.pair(Access::Both).is_err());
                s.pair(b).unwrap();
                assert_eq!(s.fence(false), tail);
                assert!(!s.completed(1) && !s.completed(2));
                assert!(s.publish().is_err() && s.flush(1).is_err());
                assert!(s.complete(first).unwrap().is_none());
                assert!(s.pending());
                assert_eq!(s.completed(1), first == 0);
                assert!(!s.completed(2));
                assert!(s.submit(false, a).is_err() && s.pair(b).is_err());
                s.read(
                    1,
                    Control::ReadBuffer {
                        id: 2,
                        start: 0,
                        bytes: 8,
                    },
                )
                .unwrap();
                assert!(s.ready_read().is_none());
                s.complete(1 - first).unwrap();
                assert!(s.completed(2));
                assert!(s.ready_read().is_some());
                s.complete(0).unwrap();
                assert_eq!(
                    (s.paired, s.paired_retired, s.reversed),
                    (1, 1, first as u64)
                );
                s.submit(false, b).unwrap();
                assert!(s.completed(2) && !s.completed(3));
            }
        }
    }

    #[test]
    fn merged_vertex_reads_exclude_all_overlapping_compute_destinations() {
        let read = Access::Frame(1).merge(Access::Frame(4));
        let write = Access::Arena(2).merge(Access::Arena(8));
        assert!(read.disjoint(write) && write.disjoint(read));
        assert!(!write.disjoint(Access::Frame(8)));
        assert!(!read.disjoint(Access::Arena(4)));
        assert!(!read.merge(write).disjoint(Access::Frame(0)));
        assert!(!write.disjoint(Access::Arena(1)));
        for (first, second) in [(read, write), (write, read)] {
            let mut s = Schedule::default();
            s.submit(false, first).unwrap();
            s.pair(second).unwrap();
            assert_eq!(s.vertex_pairs, 1);
        }
    }

    #[test]
    fn pairing_respects_mixed_access_control_fifo_and_waiting_readers() {
        let mut s = Schedule::default();
        s.submit(false, Access::Arena(u64::MAX).merge(Access::Frame(0)))
            .unwrap();
        assert!(s.pair(Access::Frame(0)).is_err() && s.pair(Access::Arena(u64::MAX)).is_err());
        s.complete(0).unwrap();
        s.submit(
            false,
            Access::Arena(u64::MAX).merge(Access::Arena(u64::MAX)),
        )
        .unwrap();
        s.publish().unwrap();
        assert!(s.pair(Access::Frame(0)).is_err());
        s.complete(1).unwrap();
        s.pair(Access::Frame(0)).unwrap();
        assert!(s.allocate(&[Control::Link(2)]).unwrap().is_none());
        s.complete(0).unwrap();
        assert!(matches!(s.complete(1), Ok(Some(Control::Link(2)))));
        assert!(s.submit(false, Access::Arena(u64::MAX)).is_err());
        s.complete(1).unwrap();
        s.submit(false, Access::Frame(0)).unwrap();
        s.read(
            1,
            Control::ReadBuffer {
                id: 2,
                start: 0,
                bytes: 8,
            },
        )
        .unwrap();
        assert!(s.pair(Access::Arena(u64::MAX)).is_err());
        assert_eq!(s.batches, 4);
    }

    #[test]
    fn secondary_dma_borrows_idle_storage_without_stealing_sealed_or_active_packets() {
        let mut q = Backlog::default();
        let mut tail = Some(2);
        let mut active = 1;
        assert!(q.lend(&mut tail, || None).is_none());
        assert_eq!((tail, q.allocated()), (Some(2), 0));
        assert_eq!(q.lend(&mut tail, || Some(3)).copied(), Some(2));
        assert!(q.lend(&mut tail, || panic!()).is_none());
        q.retire_peer();
        let mut n = 30;
        assert!(q.seal(&mut tail, &mut n, || panic!()));
        assert!(q.lend(&mut tail, || panic!()).is_none());
        assert_eq!(q.activate(&mut active), Some(30));
        assert_eq!((active, tail, q.allocated()), (3, Some(2), 1));
        assert_eq!(q.lend(&mut tail, || panic!()).copied(), Some(2));
        assert_eq!(tail, Some(1));
        n = 10;
        assert!(q.seal(&mut tail, &mut n, || Some(4)));
        n = 40;
        assert!(q.seal(&mut tail, &mut n, || Some(5)));
        q.retire_peer();
        assert_eq!(q.allocated(), 3);
        assert_eq!(q.activate(&mut active), Some(10));
        assert_eq!(active, 1);
        assert_eq!(q.activate(&mut active), Some(40));
        assert_eq!(active, 4);
        assert_eq!(q.lend(&mut tail, || panic!()).copied(), Some(5));
        assert_eq!(tail, Some(2));
        assert!(q.storage().eq([1, 3, 5]));
    }

    #[test]
    fn adjacent_compute_after_a_draw_keeps_the_entire_packet_exclusive() {
        let first = Tail::push(None, Access::Frame(1));
        assert!(!first.dispatch);
        let mixed = Tail::push(Some(first), Access::Arena(2));
        assert!(mixed.dispatch);
        let next = Tail::push(Some(mixed), Access::Arena(4));
        assert!(next.dispatch);
        assert_eq!(next.access, Access::Both);
        assert!(!next.access.disjoint(Access::Frame(8)));
        assert!(!next.access.disjoint(Access::Arena(8)));
        for other in [Access::Both, Access::Frame(0)] {
            let draw = Tail::push(Some(next), other);
            assert!(!draw.dispatch);
            assert_eq!(draw.access, Access::Both);
        }
        let fresh = Tail::push(None, Access::Arena(2));
        let pair = Tail::push(Some(fresh), Access::Arena(4));
        assert_eq!(pair.access, Access::Arena(6));
        assert!(pair.access.disjoint(Access::Frame(1)));
    }

    #[test]
    fn idle_poll_backs_off_and_preserves_a_shorter_user_period() {
        let mut p = IdlePoll::default();
        for want in [Some(2), Some(4), Some(8), None, None] {
            assert_eq!(p.shorten(u16::MAX, 10, false, false), want);
        }
        assert_eq!(p.shorten(0, 10, false, false), Some(2));
        assert_eq!(p.shorten(1, 1, false, false), None);
        assert_eq!(p.shorten(2, 2, false, false), None);
        assert_eq!(p.shorten(3, 3, false, false), Some(2));
        assert_eq!(p.shorten(3, 3, false, false), None);
    }

    #[test]
    fn read_waiters_shorten_only_the_first_halt_after_progress() {
        let mut p = IdlePoll::default();
        for want in [Some(1), Some(4), Some(8), None, None] {
            assert_eq!(p.shorten(u16::MAX, 10, false, true), want);
        }
        // A read arriving at a stalled display cannot restart the timer.
        assert_eq!(p.shorten(0, 10, true, false), Some(2));
        assert_eq!(p.shorten(0, 10, true, true), Some(4));
        for want in [Some(1), Some(4), Some(6), Some(8), None] {
            assert_eq!(p.shorten(1, 10, true, true), want);
        }
        assert_eq!(p.shorten(2, 1, true, true), None);
        assert_eq!(p.shorten(3, 2, false, true), Some(1));
    }

    #[test]
    fn scanout_wakes_back_off_even_when_the_loan_stalls() {
        let mut p = IdlePoll::default();
        for want in [Some(2), Some(4), Some(6), Some(8), None, None] {
            assert_eq!(p.shorten(u16::MAX, 10, true, false), want);
        }
        // A new completion restarts the delay, even at index wrap.
        assert_eq!(p.shorten(0, 3, true, false), Some(2));
        assert_eq!(p.shorten(0, 3, true, false), None);
        // Changing work without progress must not restart polling.
        assert_eq!(p.shorten(0, 10, false, false), Some(8));
        assert_eq!(p.shorten(0, 10, true, false), None);
        assert_eq!(p.shorten(1, 1, true, false), None);
    }

    #[test]
    fn bursts_keep_fifo_order_through_pressure_and_storage_reuse() {
        let mut q = Backlog::default();
        let mut active = 1;
        let mut tail = Some(2);
        let mut n = 20;
        assert!(!q.seal(&mut tail, &mut n, || None));
        assert_eq!((tail, n), (Some(2), 20));
        assert!(q.seal(&mut tail, &mut n, || Some(3)));
        n = 30;
        assert!(q.seal(&mut tail, &mut n, || Some(4)));
        n = 40;
        assert!(!q.seal(&mut tail, &mut n, || panic!()));
        assert_eq!((active, tail, n, q.sealed()), (1, Some(4), 40, 2));
        assert_eq!(q.activate(&mut active), Some(20));
        assert_eq!(active, 2);
        assert!(q.seal(&mut tail, &mut n, || panic!()));
        assert_eq!(tail, Some(1));
        assert_eq!(q.activate(&mut active), Some(30));
        assert_eq!(active, 3);
        assert_eq!(q.activate(&mut active), Some(40));
        assert_eq!(active, 4);
        assert_eq!(q.activate(&mut active), None);
        assert_eq!(q.storage().sum::<usize>(), 5);
    }

    #[test]
    fn completion_excludes_later_work_and_includes_deferred_commands() {
        let mut s = Schedule::default();
        assert!(s.completed(s.fence(false)));
        assert!(!s.independent_transfer());
        s.submit(false, Access::Both).unwrap();
        assert!(s.independent_transfer());
        let first = s.fence(false);
        s.allocate(&[Control::vbo()]).unwrap();
        assert!(!s.independent_transfer());
        let second = s.fence(true);
        assert!(!s.completed(first));
        s.complete(0).unwrap();
        assert!(s.completed(first));
        assert!(!s.completed(second));
        s.complete(1).unwrap();
        s.submit(false, Access::Both).unwrap();
        assert!(!s.completed(second));
        s.complete(0).unwrap();
        s.submit(false, Access::Both).unwrap();
        assert!(s.completed(second));
        assert!(!s.completed(s.fence(false)));
    }

    #[test]
    fn allocation_rejects_misrouted_reads_before_posting_any_command() {
        let mut s = Schedule::default();
        let read = Control::ReadBuffer {
            id: 8,
            start: 0,
            bytes: 16,
        };
        for commands in [&[read][..], &[Control::Link(8), read]] {
            assert!(s.allocate(commands).is_err());
            assert!(s.fits(LIMIT));
            assert_eq!(s.allocations, 0);
            assert!(!s.pending());
        }
        s.submit(false, Access::Both).unwrap();
        assert!(s.allocate(&[read, Control::Link(8)]).is_err());
        assert!(s.complete(1).is_err());
        s.complete(0).unwrap();
        assert!(!s.pending());
    }

    #[test]
    fn issued_arena_dma_excludes_the_second_shader_chain_until_retired() {
        let mut s = Schedule::default();
        let read = Control::ReadBuffer {
            id: 2,
            start: 8,
            bytes: 16,
        };
        s.submit(false, Access::Arena(0b11)).unwrap();
        s.read(1, read).unwrap();
        s.complete(0).unwrap();
        assert!(s.ready_read().is_some());
        // TRANSFER_FROM_HOST and 3D commands accessing the same backing
        // must remain serialized even for otherwise immutable inputs.
        for access in [
            Access::Both,
            Access::Frame(1),
            Access::Frame(0),
            Access::Arena(4),
        ] {
            assert!(s.pair(access).is_err());
            assert!(s.submit(false, access).is_err());
        }
        assert!(!s.paired_active());
        assert_eq!(s.batches, 1);
        assert!(s.complete(1).is_err());
        assert!(s.reading());
        s.complete(0).unwrap();
        s.submit(false, Access::Frame(1)).unwrap();
        s.complete(0).unwrap();
        assert!(s.completed(2));
    }

    #[test]
    fn read_waits_for_writes_and_blocks_reuse_until_its_response() {
        let mut s = Schedule::default();
        let read = Control::ReadBuffer {
            id: 2,
            start: 8,
            bytes: 16,
        };
        s.submit(false, Access::Both).unwrap();
        let after = s.fence(true);
        s.read(after, read).unwrap();
        assert!(s.ready_read().is_none());
        assert!(s.read(after, read).is_err());
        s.complete(0).unwrap();
        assert!(s.ready_read().is_none());
        s.submit(false, Access::Both).unwrap();
        assert!(s.ready_read().is_none());
        s.complete(0).unwrap();
        assert!(matches!(s.ready_read(), Some(Control::ReadBuffer { .. })));
        assert!(s.reading());
        assert!(s.submit(false, Access::Both).is_err());
        assert!(matches!(
            s.allocate(&[Control::Link(3)]),
            Ok(Some(Control::Link(3)))
        ));
        assert!(s.complete(0).unwrap().is_none());
        assert!(!s.reading());
        s.read(after, read).unwrap();
        assert!(s.ready_read().is_none());
        s.complete(1).unwrap();
        assert!(s.ready_read().is_some());
        s.complete(0).unwrap();
        assert_eq!((s.reads, s.allocations), (2, 1));
        s.submit(false, Access::Both).unwrap();
    }

    #[test]
    fn scanout_requires_retired_blit_and_shares_with_independent_arena_work() {
        for display_first in [false, true] {
            for transfer in [false, true] {
                let mut s = Schedule::default();
                s.submit(false, Access::Both).unwrap();
                let blit = s.fence(false);
                assert!(s.flush(blit).is_err());
                s.publish().unwrap();
                s.complete(0).unwrap();
                assert!(s.flush(blit).is_err());
                s.complete(1).unwrap();
                assert!(s.flush(blit + 1).is_err());
                s.flush(blit).unwrap();
                assert!(s.flush(blit).is_err() && s.publish().is_err());
                assert!(s.flushing() && s.pending() && !s.independent_transfer());
                if transfer {
                    s.read(
                        blit,
                        Control::ReadBuffer {
                            id: 2,
                            start: 0,
                            bytes: 8,
                        },
                    )
                    .unwrap();
                    assert!(s.ready_read().is_some());
                } else {
                    s.submit(true, Access::Both).unwrap();
                }
                assert_eq!(s.peak, 2);
                assert_eq!(s.flush_reads, u64::from(transfer));
                assert_eq!(s.flush_batches, u64::from(!transfer));
                assert!(s.allocate(&[Control::Link(3)]).unwrap().is_none());
                let first = usize::from(display_first);
                for chain in [first, 1 - first] {
                    let next = s.complete(chain).unwrap();
                    assert_eq!(matches!(next, Some(Control::Link(3))), chain == 1);
                    if chain == first {
                        assert_eq!(s.flushing(), !display_first);
                        assert_eq!(s.reading(), display_first && transfer);
                        assert_eq!(s.completed(blit + 1), !display_first && !transfer);
                    }
                }
                assert!(!s.flushing() && !s.reading());
                assert!(s.submit(true, Access::Both).is_err());
                s.complete(1).unwrap();
                assert!(!s.pending());
                assert!(s.complete(1).is_err());
            }
        }
    }

    #[test]
    fn reserve_a_read_during_scanout_before_starting_later_work() {
        let mut s = Schedule::default();
        s.submit(false, Access::Both).unwrap();
        s.complete(0).unwrap();
        // Reserving an idle range does not start DMA until ready_read.
        let read = Control::ReadBuffer {
            id: 2,
            start: 8,
            bytes: 16,
        };
        s.read(s.fence(false), read).unwrap();
        assert!(s.reading() && !s.pending());
        assert_eq!(s.reads, 0);
        assert!(s.ready_read().is_some());
        assert!(s.submit(false, Access::Both).is_err());
        s.complete(0).unwrap();
        assert!(!s.reading());
        s.submit(false, Access::Both).unwrap();
    }

    #[test]
    fn disjoint_packet_still_waits_for_resources_and_previous_fences() {
        let mut s = Schedule::default();
        s.publish().unwrap();
        assert!(s.submit(false, Access::Both).is_err());
        s.submit(true, Access::Both).unwrap();
        assert!(s.submit(true, Access::Both).is_err());
        let ticket = s.fence(false);
        s.allocate(&[Control::Link(2)]).unwrap();
        s.complete(0).unwrap();
        assert!(s.completed(ticket));
        assert!(s.submit(true, Access::Both).is_err());
        assert!(matches!(s.complete(1), Ok(Some(Control::Link(2)))));
        assert!(s.submit(true, Access::Both).is_err());
        s.complete(1).unwrap();
        s.submit(false, Access::Both).unwrap();
        assert_eq!(s.scene_batches, 1);
    }

    #[test]
    fn ready_read_can_use_the_retired_packet_chain_during_a_scene() {
        for scene_first in [false, true] {
            let mut s = Schedule::default();
            let read = Control::ReadBuffer {
                id: 2,
                start: 8,
                bytes: 16,
            };
            s.submit(false, Access::Both).unwrap();
            let fence = s.fence(false);
            s.publish().unwrap();
            s.read(fence, read).unwrap();
            assert!(s.ready_read().is_none());
            s.complete(0).unwrap();
            assert!(s.ready_read().is_some());
            assert!(s.completed(fence) && s.reading() && s.publishing());
            assert!(s.allocate(&[Control::Link(3)]).unwrap().is_none());
            if !scene_first {
                s.complete(0).unwrap();
                assert!(!s.reading() && s.publishing());
            }
            assert!(matches!(s.complete(1), Ok(Some(Control::Link(3)))));
            s.complete(1).unwrap();
            if scene_first {
                assert!(s.reading() && s.submit(false, Access::Both).is_err());
                s.complete(0).unwrap();
            }
            assert!(!s.reading() && !s.pending());
            assert_eq!(s.fence(false), fence);
            s.submit(false, Access::Both).unwrap();
        }
    }

    #[test]
    fn desktop_response_does_not_consume_a_later_allocation() {
        for draw_first in [false, true] {
            let mut s = Schedule::default();
            s.submit(false, Access::Both).unwrap();
            let fence = s.fence(false);
            s.publish().unwrap();
            assert!(s.publish().is_err());
            assert!(!s.independent_transfer());
            assert!(s.allocate(&[Control::Link(2)]).unwrap().is_none());
            if draw_first {
                s.complete(0).unwrap();
            }
            assert!(matches!(s.complete(1), Ok(Some(Control::Link(2)))));
            assert_eq!(s.completed(fence), draw_first);
            assert!(!s.publishing());
            assert!(!s.can_publish());
            assert!(s.complete(1).unwrap().is_none());
            if !draw_first {
                s.complete(0).unwrap();
            }
            assert!(!s.pending());
            s.publish().unwrap();
            assert!(s.submit(false, Access::Both).is_err());
            s.complete(1).unwrap();
            s.submit(false, Access::Both).unwrap();
        }
    }

    #[test]
    fn allocation_and_draw_can_finish_in_either_order() {
        for draw in 0..=4 {
            let mut s = Schedule::default();
            s.submit(false, Access::Both).unwrap();
            assert!(matches!(
                s.allocate(&[Control::vbo(), Control::Link(2)]),
                Ok(Some(Control::Create(_)))
            ));
            assert!(
                s.allocate(&[Control::vbo(), Control::Link(3)])
                    .unwrap()
                    .is_none()
            );
            assert_eq!(s.peak, 2);
            let mut controls = 0;
            for step in 0..5 {
                assert!(s.submit(false, Access::Both).is_err());
                if step == draw {
                    assert!(s.complete(0).unwrap().is_none());
                } else {
                    let next = s.complete(1).unwrap();
                    assert!(matches!(
                        (controls, next),
                        (0, Some(Control::Link(2)))
                            | (1, Some(Control::Create(_)))
                            | (2, Some(Control::Link(3)))
                            | (3, None)
                    ));
                    controls += 1;
                }
            }
            assert!(!s.pending());
            assert!(s.complete(0).is_err());
            assert!(s.complete(1).is_err());
            s.submit(false, Access::Both).unwrap();
        }
    }

    #[test]
    fn bounded_control_batch_rejects_overflow_without_losing_a_request() {
        let mut s = Schedule::default();
        s.allocate(&[Control::Link(1); LIMIT]).unwrap();
        assert!(s.allocate(&[Control::Link(2)]).is_err());
        for n in 1..=LIMIT {
            assert_eq!(s.complete(1).unwrap().is_none(), n == LIMIT);
        }
        assert!(!s.pending());
    }
}
