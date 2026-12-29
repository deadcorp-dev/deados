//! Single consumer, one outstanding publication and a coalesced wakeup.
//! The BSP serializes transitions with process teardown and display changes.
use crate::win32k::session::Frame;

#[derive(Default)]
pub struct Channel {
    owner: Option<u32>,
    pending: Option<u64>,
    acquired: Option<(u64, Frame)>,
    issued: u64,
    presented: u64,
    discarded: u64,
}

impl Channel {
    /// Count only time when user execution is possible. A synchronous
    /// image load can hold the stopped desktop for seconds. Charging that
    /// interval would evict a healthy compositor before its next timeslice.
    pub fn service_time([idle, _kernel, user]: [u64; 3], frequency: u64) -> u64 {
        ((u128::from(idle) + u128::from(user)) * 1000 / u128::from(frequency)) as u64
    }

    pub fn bind(&mut self, pid: u32, now: u64) {
        assert!(self.owner.is_none());
        self.owner = Some(pid);
        self.pending = Some(now);
    }

    pub fn owns(&self, pid: u32) -> bool {
        self.owner == Some(pid)
    }

    pub fn request(&mut self, now: u64) -> bool {
        if self.owner.is_none() {
            return false;
        }
        self.pending.get_or_insert(now);
        true
    }

    /// Sleeping CPUs give the consumer no opportunity to make progress.
    /// Drop any pre-sleep publication and restart its watchdog at wake.
    pub fn resume(&mut self, now: u64) {
        self.retire(false);
        self.pending = self.owner.map(|_| now);
    }

    pub fn ready(&self) -> bool {
        self.pending.is_some() && self.acquired.is_none()
    }

    pub fn idle(&self) -> bool {
        self.pending.is_none() && self.acquired.is_none()
    }

    /// A client waiting to borrow the shared render target cannot
    /// block the compositor itself or extend its original deadline.
    pub fn wait_for_target(&self, owner: u32, now: u64, deadline: u64) -> bool {
        !self.idle() && !self.owns(owner) && now < deadline
    }

    /// A pending wakeup has no damage proof yet. Once acquired, the
    /// immutable transfer rectangles remain valid until retirement.
    pub fn protects(&self, region: super::virtio::Region) -> bool {
        self.acquired
            .as_ref()
            .is_some_and(|(_, frame)| frame.protects(region))
    }

    pub fn stalled(&self, now: u64) -> Option<u32> {
        let since = self
            .acquired
            .as_ref()
            .map(|(time, _)| *time)
            .or(self.pending)?;
        self.owner.filter(|_| now.saturating_sub(since) >= 5000)
    }

    pub fn begin(&mut self) -> Option<u64> {
        if !self.ready() || self.issued >= u64::MAX - 1 {
            return None;
        }
        self.pending = None;
        self.issued += 1;
        Some(self.issued)
    }

    pub fn publish(&mut self, now: u64, frame: Frame) {
        assert!(self.owner.is_some() && self.acquired.is_none());
        assert_eq!(frame.fence(), self.issued);
        self.acquired = Some((now, frame));
    }

    pub fn lookup(&self, fence: u64) -> Option<&Frame> {
        self.acquired
            .as_ref()
            .map(|(_, frame)| frame)
            .filter(|frame| frame.fence() == fence)
    }

    pub fn retire(&mut self, submitted: bool) {
        if self.acquired.take().is_some() {
            if submitted {
                self.presented += 1;
            } else {
                self.discarded += 1;
            }
        }
    }

    pub fn detach(&mut self) {
        self.retire(false);
        self.owner = None;
        self.pending = None;
    }

    pub fn counts(&self) -> (u64, u64) {
        (self.presented, self.discarded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn target_wait_does_not_follow_coalesced_requests_past_the_deadline() {
        let mut channel = Channel::default();
        assert!(!channel.wait_for_target(9, 0, 64));
        channel.bind(7, 1);
        assert!(channel.wait_for_target(9, 1, 64));
        assert!(!channel.wait_for_target(7, 1, 64));
        assert!(channel.request(63));
        assert!(!channel.wait_for_target(9, 64, 64));
        channel.begin().unwrap();
        assert!(!channel.wait_for_target(9, 2, 64));
        channel.request(3);
        channel.detach();
        assert!(!channel.wait_for_target(9, 3, 64));
    }

    #[test]
    fn stopped_image_load_does_not_consume_the_watchdog() {
        let mut channel = Channel::default();
        channel.bind(7, Channel::service_time([400, 2000, 100], 1000));
        assert_eq!(
            channel.stalled(Channel::service_time([400, 14000, 100], 1000)),
            None
        );
        assert_eq!(
            channel.stalled(Channel::service_time([4900, 14000, 600], 1000)),
            Some(7)
        );
    }

    #[test]
    fn sleep_does_not_evict_the_compositor_or_create_a_consumer() {
        let mut channel = Channel::default();
        channel.resume(10);
        assert!(channel.idle());
        channel.bind(7, 11);
        channel.resume(20_000);
        assert_eq!(channel.stalled(24_999), None);
        assert_eq!(channel.stalled(25_000), Some(7));
        assert_eq!(channel.begin(), Some(1));
    }

    #[test]
    fn wakeups_coalesce_without_extending_timeout_or_reusing_fences() {
        let mut channel = Channel::default();
        assert!(!channel.request(0));
        channel.bind(7, 1);
        assert!(channel.request(4999));
        assert_eq!(channel.stalled(5000), None);
        assert_eq!(channel.stalled(5001), Some(7));
        assert_eq!(channel.begin(), Some(1));
        assert!(!channel.ready());
        assert_eq!(channel.stalled(9999), None);
        channel.detach();
        channel.bind(8, 10000);
        assert!(!channel.owns(7));
        assert_eq!(channel.begin(), Some(2));
    }
}
