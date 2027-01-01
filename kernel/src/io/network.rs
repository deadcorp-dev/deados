//! Poll one started miniport under the kernel scheduler's device owner.
//! The Ethernet and IPv4 protocol state never accesses I/O or DMA directly.
use crate::drivers::{
    ehci::Ethernet, intel_gigabit::IntelGigabit, rtl8139::Rtl8139, serial::Serial,
};
use core::{
    fmt::Write,
    sync::atomic::{AtomicBool, Ordering},
};
use deados_kernel::drivers::wlan::ipv4::Interface;
use deados_kernel::net::{Buffers, Client, Config, FRAME_BYTES, Gateway, Loan, Rings};

enum Nic {
    Realtek(Rtl8139),
    Intel(IntelGigabit),
    Usb(Ethernet),
    Wireless {
        mac: [u8; 6],
        counters: (u64, u64, u64),
    },
}
macro_rules! dispatch {
    ($self:expr, $member:ident $(, $arg:expr)*) => {
        match $self {
            Nic::Realtek(nic) => nic.$member($($arg),*),
            Nic::Intel(nic) => nic.$member($($arg),*),
            Nic::Usb(nic) => nic.$member($($arg),*),
            Nic::Wireless { .. } => unreachable!("radio owns the link pump and shutdown"),
        }
    };
}
impl Nic {
    fn mac(&self) -> [u8; 6] {
        match self {
            Self::Realtek(nic) => nic.mac,
            Self::Intel(nic) => nic.mac,
            Self::Usb(nic) => nic.mac,
            Self::Wireless { mac, .. } => *mac,
        }
    }
    fn name(&self) -> &'static str {
        match self {
            Self::Realtek(_) => "RTL8139",
            Self::Intel(nic) => nic.model().name(),
            Self::Usb(_) => "USB ECM",
            Self::Wireless { .. } => "Intel 6300",
        }
    }
    fn ids(&self) -> (u16, u16) {
        match self {
            Self::Realtek(_) => (0x10ec, 0x8139),
            Self::Intel(nic) => (0x8086, nic.model().device()),
            Self::Usb(_) => (0, 0),
            Self::Wireless { .. } => (0x8086, 0x4238),
        }
    }
    fn counters(&self) -> (u64, u64, u64) {
        match self {
            Self::Realtek(nic) => (nic.received, nic.submitted, nic.dropped),
            Self::Intel(nic) => (nic.received, nic.submitted, nic.dropped),
            Self::Usb(nic) => nic.counters,
            Self::Wireless { counters, .. } => *counters,
        }
    }
    fn link(&self) -> bool {
        dispatch!(self, link)
    }
    /// Whether `transmit` has a free slot. A lost TCP segment costs a second.
    fn ready(&mut self) -> bool {
        dispatch!(self, ready)
    }
    fn transmit(&mut self, frame: &[u8]) -> bool {
        dispatch!(self, transmit, frame)
    }
    fn receive(&mut self, frame: &mut [u8; FRAME_BYTES]) -> Result<Option<usize>, u32> {
        dispatch!(self, receive, frame)
    }
    fn stop(&mut self) -> Result<(), u32> {
        dispatch!(self, stop)
    }
}

pub(crate) struct Network {
    nic: Nic,
    pub(crate) ip: Interface,
    link: bool,
    next_link: u64,
    last_config: Option<(Config, u64)>,
    last_gateway: Gateway,
    initialized: bool,
}
// The most frames to receive, and to send, in one pump.
const FRAMES: usize = 16;

/// Stream storage for a started adapter.
fn lend() -> Option<Loan> {
    static mut STREAMS: [Buffers; deados_abi::NETWORK_LIMIT] =
        [const { [const { Rings::EMPTY }; deados_abi::TCP_ADAPTER_LIMIT] }; deados_abi::NETWORK_LIMIT];
    static TAKEN: [AtomicBool; deados_abi::NETWORK_LIMIT] =
        [const { AtomicBool::new(false) }; deados_abi::NETWORK_LIMIT];
    let index = TAKEN.iter().position(|taken| !taken.swap(true, Ordering::Acquire))?;
    // SAFETY: the flag gives this entry to one loan at a time, and the loan
    // clears it only when its reference ends.
    let buffers = unsafe { &mut *(&raw mut STREAMS[index]) };
    Some(Loan::new(buffers, &TAKEN[index]))
}
// Milliseconds between link status reads.
const LINK_PERIOD: u64 = 50;
impl Network {
    pub(crate) fn new(nic: Rtl8139) -> Self {
        Self::with_nic(Nic::Realtek(nic), None)
    }
    pub(crate) fn intel(nic: IntelGigabit) -> Self {
        Self::with_nic(Nic::Intel(nic), None)
    }
    pub(crate) fn usb(nic: Ethernet) -> Self {
        Self::with_nic(Nic::Usb(nic), None)
    }
    pub(crate) fn wireless(mac: [u8; 6], now: u64) -> Self {
        Self::with_nic(
            Nic::Wireless {
                mac,
                counters: (0, 0, 0),
            },
            Some(now),
        )
    }
    pub(crate) fn is_wireless(&self) -> bool {
        matches!(self.nic, Nic::Wireless { .. })
    }
    pub(crate) fn update_wireless(&mut self, status: deados_abi::WlanLink) {
        if let Nic::Wireless { counters, .. } = &mut self.nic {
            let ip = self.ip.report();
            *counters = (
                status.accepted.into(),
                u64::from(ip.tx_ok) + u64::from(ip.tx_failed),
                u64::from(status.dropped) + u64::from(ip.tx_failed),
            );
        }
    }
    pub(crate) fn removed(&self) -> bool {
        matches!(&self.nic, Nic::Usb(nic) if nic.removed())
    }
    pub(crate) fn priority(&self) -> (bool, bool, bool) {
        (
            self.ip.client.config().is_none(),
            !self.link,
            self.is_wireless(),
        )
    }
    pub(crate) fn name(&self) -> &'static str {
        self.nic.name()
    }
    fn with_nic(nic: Nic, linked_at: Option<u64>) -> Self {
        let mac = nic.mac();
        let _ = writeln!(
            Serial::emergency(),
            "deados: {} MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            nic.name(),
            mac[0],
            mac[1],
            mac[2],
            mac[3],
            mac[4],
            mac[5]
        );
        let mut ip = match linked_at {
            Some(now) => Interface::new(mac, now),
            None => Interface::with_client(
                Client::new(
                    mac,
                    0x44454144 ^ u32::from_be_bytes([mac[2], mac[3], mac[4], mac[5]]),
                ),
                0,
            ),
        };
        if let Some(loan) = lend() {
            ip.client.lend(loan);
        }
        Self {
            nic,
            ip,
            link: linked_at.is_some(),
            next_link: 0,
            last_config: None,
            last_gateway: Gateway::None,
            initialized: linked_at.is_some(),
        }
    }
    pub(crate) fn pump(&mut self, now: u64, seed: u64) -> Result<(), u32> {
        if self.is_wireless() {
            // service_wlan has already fed this same client via the radio.
            self.report_changes();
            return Ok(());
        }
        if !self.initialized {
            // Time and the firmware MAC distinguish successive boot requests.
            self.ip.client.reseed(
                seed as u32
                    ^ (seed >> 32) as u32
                    ^ u32::from_be_bytes(self.nic.mac()[2..6].try_into().unwrap()),
            );
            self.initialized = true;
        }
        if let Nic::Usb(nic) = &mut self.nic {
            nic.update()?;
            self.next_link = now;
        }
        // Link changes are rare, and each status read can be a VM exit.
        if now >= self.next_link {
            self.next_link = now.saturating_add(LINK_PERIOD);
            let link = self.nic.link();
            if self.link != link {
                self.link = link;
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: {} link={}",
                    self.nic.name(),
                    if link { "up" } else { "down" }
                );
            }
        }
        self.ip.client.set_link(now, self.link);
        let mut output = [0; FRAME_BYTES];
        let mut input = [0; FRAME_BYTES];
        // Bound each pump so a busy LAN cannot monopolize GUI and process
        // work. DMA completion is independent of this CPU.
        for _ in 0..FRAMES {
            let Some(length) = self.nic.receive(&mut input)? else {
                break;
            };
            if let Some(length) = self.ip.client.receive(now, &input[..length], &mut output) {
                self.nic.transmit(&output[..length]);
            }
        }
        // After receiving, so that one acknowledgment covers all frames.
        for _ in 0..FRAMES {
            if !self.nic.ready() {
                break;
            }
            let Some(length) = self.ip.client.poll(now, &mut output) else {
                break;
            };
            self.nic.transmit(&output[..length]);
        }
        self.report_changes();
        Ok(())
    }

    fn report_changes(&mut self) {
        let config = self.ip.client.config();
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
        let gateway = self.ip.client.gateway();
        if gateway != self.last_gateway {
            self.last_gateway = gateway;
            if matches!(gateway, Gateway::Reachable | Gateway::Timeout) {
                let (rx, tx, dropped) = self.nic.counters();
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: gateway echo={gateway:?} rx={rx} tx={tx} dropped={dropped}"
                );
            }
        }
    }
    pub(crate) fn stop(&mut self) -> Result<(), u32> {
        self.nic.stop()
    }
    pub(crate) fn diagnostics(&mut self) -> deados_abi::NetworkDiagnosticsV3 {
        use deados_abi::{
            NET_DIAG_LINK_UP, NetworkDiagnostics, NetworkDiagnosticsV2, NetworkDiagnosticsV3,
        };
        let (received, submitted, dropped) = self.nic.counters();
        let (dhcp_phase, dhcp_offers, dhcp_acks) = self.ip.client.diagnostics();
        let mut info = NetworkDiagnosticsV3 {
            v2: NetworkDiagnosticsV2 {
                base: NetworkDiagnostics {
                    flags: if self.link { NET_DIAG_LINK_UP } else { 0 },
                    received,
                    submitted,
                    dropped,
                    dhcp_phase,
                    dhcp_offers,
                    dhcp_acks,
                    gateway: match self.ip.client.gateway() {
                        Gateway::None => 0,
                        Gateway::Arp => 1,
                        Gateway::Echo => 2,
                        Gateway::Reachable => 3,
                        Gateway::Timeout => 4,
                    },
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        if let Nic::Intel(nic) = &mut self.nic {
            nic.diagnostics(&mut info);
        }
        info
    }

    pub(crate) fn info(&self, now: u64, file_time: u64) -> deados_abi::NetworkInfo {
        let (pci_vendor, pci_device) = self.nic.ids();
        let mut value = deados_abi::NetworkInfo {
            pci_vendor,
            pci_device,
            reserved: if matches!(self.nic, Nic::Usb(_)) {
                deados_abi::NETWORK_USB_ECM
            } else {
                0
            },
            mac: self.nic.mac(),
            link_up: u8::from(self.link),
            ..Default::default()
        };
        if let Some((config, start)) = self.ip.client.config() {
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
