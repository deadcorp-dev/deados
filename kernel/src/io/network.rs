//! Poll the single started miniport under the kernel scheduler's device owner.
//! The Ethernet and IPv4 protocol state never accesses I/O or DMA directly.
use crate::drivers::{rtl8139::Rtl8139, serial::Serial};
use core::fmt::Write;
use deados_kernel::net::{Client, Config, FRAME_BYTES, Gateway};

pub(crate) struct Network {
    nic: Rtl8139,
    stack: Client,
    link: bool,
    last_config: Option<(Config, u64)>,
    last_gateway: Gateway,
    initialized: bool,
}
impl Network {
    pub(crate) fn new(nic: Rtl8139) -> Self {
        let mac = nic.mac;
        let _ = writeln!(
            Serial::emergency(),
            "deados: RTL8139 MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            mac[0],
            mac[1],
            mac[2],
            mac[3],
            mac[4],
            mac[5]
        );
        Self {
            nic,
            stack: Client::new(
                mac,
                0x44454144 ^ u32::from_be_bytes([mac[2], mac[3], mac[4], mac[5]]),
            ),
            link: false,
            last_config: None,
            last_gateway: Gateway::None,
            initialized: false,
        }
    }
    pub(crate) fn pump(&mut self, now: u64, seed: u64) -> Result<(), u32> {
        if !self.initialized {
            // Time and the firmware MAC distinguish successive boot requests.
            self.stack = Client::new(
                self.nic.mac,
                seed as u32
                    ^ (seed >> 32) as u32
                    ^ u32::from_be_bytes(self.nic.mac[2..6].try_into().unwrap()),
            );
            self.initialized = true;
        }
        let link = self.nic.link();
        if self.link != link {
            self.link = link;
            let _ = writeln!(
                Serial::emergency(),
                "deados: RTL8139 link={}",
                if link { "up" } else { "down" }
            );
        }
        self.stack.set_link(now, link);
        let mut output = [0; FRAME_BYTES];
        let mut input = [0; FRAME_BYTES];
        if let Some(length) = self.stack.poll(now, &mut output) {
            self.nic.transmit(&output[..length]);
        }
        // Bound each pump to 16 frames so a busy LAN cannot monopolize GUI
        // and process work. DMA completion is independent of this CPU.
        for _ in 0..16 {
            let Some(length) = self.nic.receive(&mut input)? else {
                break;
            };
            if let Some(length) = self.stack.receive(now, &input[..length], &mut output) {
                self.nic.transmit(&output[..length]);
            }
        }
        let config = self.stack.config();
        if config != self.last_config {
            if let Some((c, _)) = config {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: DHCP bound address={}.{}.{}.{} mask={}.{}.{}.{} gateway={}.{}.{}.{} lease={}s",
                    c.address[0],
                    c.address[1],
                    c.address[2],
                    c.address[3],
                    c.mask[0],
                    c.mask[1],
                    c.mask[2],
                    c.mask[3],
                    c.router[0],
                    c.router[1],
                    c.router[2],
                    c.router[3],
                    c.lease_seconds
                );
            } else {
                let _ = writeln!(Serial::emergency(), "deados: DHCP address withdrawn");
            }
            self.last_config = config;
        }
        let gateway = self.stack.gateway();
        if gateway != self.last_gateway {
            self.last_gateway = gateway;
            if matches!(gateway, Gateway::Reachable | Gateway::Timeout) {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: gateway echo={gateway:?} rx={} tx={} dropped={}",
                    self.nic.received,
                    self.nic.submitted,
                    self.nic.dropped
                );
            }
        }
        Ok(())
    }
    pub(crate) fn stop(&mut self) -> Result<(), u32> {
        self.nic.stop()
    }
    pub(crate) fn info(&self, now: u64, file_time: u64) -> deados_abi::NetworkInfo {
        let mut value = deados_abi::NetworkInfo {
            mac: self.nic.mac,
            link_up: u8::from(self.link),
            ..Default::default()
        };
        if let Some((config, start)) = self.stack.config() {
            value.address = config.address;
            value.mask = config.mask;
            value.router = config.router;
            value.dns = config.dns;
            value.server = config.server;
            // Convert actual kernel wall clock and monotonic lease start to
            // signed Unix seconds for the public IP Helper lease dates.
            let wall = i64::try_from(file_time / 10_000_000)
                .unwrap_or(0)
                .saturating_sub(11_644_473_600);
            value.lease_obtained = wall.saturating_sub((now.saturating_sub(start) / 1000) as i64);
            value.lease_expires = value
                .lease_obtained
                .saturating_add(i64::from(config.lease_seconds));
        }
        value
    }
}
