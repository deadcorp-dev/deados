//! One IPv4 stack per adapter. A retained 6300 link uses the Endpoint
//! callbacks below for both desktop and isolated diagnostic clients.
use super::iwl6300::calibration::Endpoint;
use crate::net::{Client, FRAME_BYTES, Gateway};
use deados_abi::WlanDhcp;

pub struct Interface {
    pub client: Client,
    now: u64,
    output: [u8; FRAME_BYTES],
    ready: usize,
    sent: u32,
    failed: u32,
}

impl Interface {
    pub fn new(mac: [u8; 6], now: u64) -> Self {
        let seed =
            now as u32 ^ (now >> 32) as u32 ^ u32::from_be_bytes(mac[2..].try_into().unwrap());
        let mut client = Client::new(mac, seed);
        client.set_link(now, true);
        Self::with_client(client, now)
    }

    pub fn with_client(client: Client, now: u64) -> Self {
        Self {
            client,
            now,
            output: [0; FRAME_BYTES],
            ready: 0,
            sent: 0,
            failed: 0,
        }
    }

    pub fn at(&mut self, now: u64) -> &mut dyn Endpoint {
        self.now = now;
        self
    }

    pub fn report(&self) -> WlanDhcp {
        let (phase, offers, acks) = self.client.diagnostics();
        let config = self.client.config().map(|(c, _)| c).unwrap_or_default();
        WlanDhcp {
            phase,
            gateway: match self.client.gateway() {
                Gateway::None => 0,
                Gateway::Arp => 1,
                Gateway::Echo => 2,
                Gateway::Reachable => 3,
                Gateway::Timeout => 4,
            },
            offers: offers.try_into().unwrap_or(u32::MAX),
            acks: acks.try_into().unwrap_or(u32::MAX),
            tx_ok: self.sent,
            tx_failed: self.failed,
            address: config.address,
            mask: config.mask,
            router: config.router,
            dns: config.dns,
            lease_seconds: config.lease_seconds,
        }
    }
}

impl Endpoint for Interface {
    fn receive(&mut self, ethernet: &[u8]) {
        // Keep one immediate protocol reply across a pending TX. Prefer
        // the most recent response if a conflict invalidates the lease.
        let mut reply = [0; FRAME_BYTES];
        if let Some(len) = self.client.receive(self.now, ethernet, &mut reply) {
            self.output[..len].copy_from_slice(&reply[..len]);
            self.ready = len;
        }
    }

    fn next_frame(&mut self) -> Option<&[u8]> {
        let len = if self.ready != 0 {
            core::mem::take(&mut self.ready)
        } else {
            self.client.poll(self.now, &mut self.output)?
        };
        Some(&self.output[..len])
    }

    fn completed(&mut self, success: bool) {
        let count = if success {
            &mut self.sent
        } else {
            &mut self.failed
        };
        *count = count.saturating_add(1);
    }
}

impl Drop for Interface {
    fn drop(&mut self) {
        deados_protection::clear(&mut self.output);
    }
}
