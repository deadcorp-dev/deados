//! The desktop consumes one attempt at a time. Only an absent network,
//! switch interruption or lost saved link schedules another attempt.
use super::iwl6300::scan::Networks;
use deados_abi as abi;
use deados_protection::wpa2::profiles::{LIMIT, Profiles};

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Disabled,
    Idle,
    Waiting(u64),
    Connected(u64),
}

// Discovery is synchronous on the 6300. Back off when the AP is absent
// or when a sequence of short-lived connections keeps dropping.
const DELAYS_MS: [u64; 5] = [5_000, 30_000, 60_000, 120_000, 300_000];

pub struct Reconnect {
    state: State,
    delay: usize,
    last: [u8; 32],
    len: usize,
}

impl Reconnect {
    pub const fn boot() -> Self {
        Self {
            state: State::Waiting(0),
            delay: 0,
            last: [0; 32],
            len: 0,
        }
    }
    pub fn scheduled(&self) -> bool {
        matches!(self.state, State::Waiting(_))
    }
    pub fn pending(&self, now: u64) -> bool {
        matches!(self.state, State::Waiting(at) if now >= at)
    }
    pub fn wake(&mut self) {
        if self.state != State::Disabled {
            self.state = State::Waiting(0);
            self.delay = 0;
        }
    }
    pub fn consume(&mut self, now: u64) -> bool {
        if !self.pending(now) {
            return false;
        }
        self.state = State::Idle;
        true
    }
    fn retry(&mut self, now: u64) {
        self.state = State::Waiting(now.saturating_add(DELAYS_MS[self.delay]));
        self.delay = (self.delay + 1).min(DELAYS_MS.len() - 1);
    }
    pub fn failed(&mut self, now: u64, code: u32) {
        // Never repeat a rejected association, key timeout or radio fault.
        if self.state == State::Idle && matches!(code, 21 | 1168) {
            self.retry(now);
        }
    }
    pub fn lost(&mut self, now: u64, reason: u32) {
        let State::Connected(since) = self.state else {
            return;
        };
        self.state = State::Idle;
        if matches!(reason, abi::WLAN_LINK_LOST | abi::WLAN_LINK_BLOCKED) {
            if now.saturating_sub(since) >= 60_000 {
                self.delay = 0;
            }
            self.retry(now);
        }
    }
    pub fn disconnected(&mut self) {
        self.state = State::Disabled;
        self.delay = 0;
        self.len = 0;
        self.last.fill(0);
    }
    pub fn connected(&mut self, now: u64, saved: Option<&[u8]>) {
        if let Some(name) = saved
            && (1..=32).contains(&name.len())
        {
            self.state = State::Connected(now);
            self.last[..name.len()].copy_from_slice(name);
            self.len = name.len();
        } else {
            self.disconnected();
        }
    }
    pub fn select(&self, profiles: &Profiles, scan: &Networks) -> Option<usize> {
        let visible = |i: usize| {
            profiles.name(i).is_some_and(|ssid| {
                scan.entries
                    .iter()
                    .take(usize::from(scan.count))
                    .any(|entry| {
                        entry.bands & 1 != 0
                            && entry.ssid.get(..usize::from(entry.len)) == Some(ssid)
                    })
            })
        };
        profiles
            .find(&self.last[..self.len])
            .filter(|&i| visible(i))
            .or_else(|| (0..LIMIT).find(|&i| visible(i)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::iwl6300::scan::Network;
    use super::*;
    use deados_protection::wpa2::Material;

    #[test]
    fn one_pass_per_boot_or_wake_respects_manual_disconnect() {
        let mut policy = Reconnect::boot();
        assert!(policy.consume(0));
        assert!(!policy.consume(0));
        policy.wake();
        assert!(policy.consume(0));
        policy.connected(0, Some(b"work"));
        assert!(!policy.consume(0));
        policy.wake();
        assert!(policy.consume(0));
        policy.disconnected();
        policy.wake();
        assert!(!policy.consume(0));
        policy.connected(0, None);
        policy.wake();
        assert!(!policy.consume(0));
        policy.connected(0, Some(b"home"));
        policy.wake();
        assert!(policy.consume(0));
    }

    #[test]
    fn lost_saved_link_retries_once_per_deadline_and_backs_off() {
        let mut policy = Reconnect::boot();
        policy.connected(0, Some(b"work"));
        policy.lost(100, abi::WLAN_LINK_LOST);
        let mut now = 100;
        for delay in [5_000, 30_000, 60_000, 120_000, 300_000, 300_000] {
            now += delay;
            assert!(policy.scheduled());
            assert!(!policy.consume(now - 1));
            assert!(policy.consume(now));
            assert!(!policy.consume(now));
            policy.failed(now, 1168);
        }
        policy.wake();
        assert!(policy.consume(now));
        policy.failed(now, 21);
        assert!(policy.consume(now + 5_000));
        policy.connected(now + 5_000, Some(b"work"));
        policy.lost(now + 6_000, abi::WLAN_LINK_BLOCKED);
        assert!(!policy.consume(now + 35_999));
        assert!(policy.consume(now + 36_000));
        policy.connected(now + 36_000, Some(b"work"));
        policy.lost(now + 96_000, abi::WLAN_LINK_LOST);
        assert!(policy.consume(now + 101_000));
    }

    #[test]
    fn manual_choices_and_terminal_failures_cancel_retries() {
        let mut policy = Reconnect::boot();
        for code in [31, 50, 87, 170, 1117, 1231, 1460, 4319] {
            policy.wake();
            assert!(policy.consume(0));
            policy.failed(1, code);
            assert!(!policy.scheduled());
        }
        for reason in [
            abi::WLAN_LINK_FAULT,
            abi::WLAN_LINK_STOP_FAILED,
            abi::WLAN_LINK_IDLE,
        ] {
            policy.connected(0, Some(b"home"));
            policy.lost(1, reason);
            assert!(!policy.scheduled());
        }
        policy.connected(0, Some(b"home"));
        policy.lost(1, abi::WLAN_LINK_LOST);
        policy.disconnected();
        policy.failed(2, 1168);
        policy.wake();
        assert!(!policy.scheduled());
        policy.connected(0, None);
        policy.lost(1, abi::WLAN_LINK_LOST);
        assert!(!policy.scheduled());
    }

    #[test]
    fn prefer_last_visible_exact_24ghz_ssid_then_saved_order() {
        let mut policy = Reconnect::boot();
        let mut profiles = Profiles::empty();
        let material = Material::new(&[1; 32], &[2; 32]).unwrap();
        let mut scan = Networks::default();
        for (i, name) in [b"work", b"home"].iter().enumerate() {
            let c = profiles.prepare(&name[..], &material).unwrap();
            profiles.commit(c);
            let mut network = Network {
                len: 4,
                bands: 1,
                ..Default::default()
            };
            network.ssid[..4].copy_from_slice(&name[..]);
            scan.entries[i] = network;
        }
        assert_eq!(policy.select(&profiles, &scan), None);
        scan.count = 2;
        assert_eq!(policy.select(&profiles, &scan), Some(0));
        policy.connected(0, Some(b"work"));
        assert_eq!(policy.select(&profiles, &scan), Some(1));
        scan.entries[0].bands = 2;
        assert_eq!(policy.select(&profiles, &scan), Some(0));
        scan.entries[1].ssid[0] = b'H';
        assert_eq!(policy.select(&profiles, &scan), None);
    }
}
