//! Desktop automatic association policy. Only boot and wake arm a pass.
//! The hot path is read-only and manual disconnect wins over a wake.
use super::iwl6300::scan::Networks;
use deados_protection::wpa2::profiles::{LIMIT, Profiles};

pub struct Reconnect {
    pending: bool,
    enabled: bool,
    last: [u8; 32],
    len: usize,
}

impl Reconnect {
    pub const fn boot() -> Self {
        Self {
            pending: true,
            enabled: true,
            last: [0; 32],
            len: 0,
        }
    }
    pub fn pending(&self) -> bool {
        self.pending
    }
    pub fn wake(&mut self) {
        self.pending = self.enabled
    }
    pub fn consume(&mut self) -> bool {
        core::mem::take(&mut self.pending)
    }
    pub fn disconnected(&mut self) {
        self.pending = false;
        self.enabled = false;
        self.len = 0;
    }
    pub fn connected(&mut self, saved: Option<&[u8]>) {
        self.disconnected();
        if let Some(name) = saved
            && (1..=32).contains(&name.len())
        {
            self.enabled = true;
            self.last[..name.len()].copy_from_slice(name);
            self.len = name.len();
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
        assert!(policy.consume());
        assert!(!policy.consume());
        policy.wake();
        assert!(policy.consume());
        policy.connected(Some(b"work"));
        assert!(!policy.consume());
        policy.wake();
        assert!(policy.consume());
        policy.disconnected();
        policy.wake();
        assert!(!policy.consume());
        policy.connected(None);
        policy.wake();
        assert!(!policy.consume());
        policy.connected(Some(b"home"));
        policy.wake();
        assert!(policy.consume());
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
        policy.connected(Some(b"work"));
        assert_eq!(policy.select(&profiles, &scan), Some(1));
        scan.entries[0].bands = 2;
        assert_eq!(policy.select(&profiles, &scan), Some(0));
        scan.entries[1].ssid[0] = b'H';
        assert_eq!(policy.select(&profiles, &scan), None);
    }
}
