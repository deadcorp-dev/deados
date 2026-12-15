//! xHCI 1.2 sections 5-6 register layout and transfer formats, USB chapter 9 descriptors.
//! This profile uses one interrupter, one event segment and default speed IDs.
// Only map documented non-prefetchable 64-bit BAR0 ranges. C610/X99
// PCH datasheet sections 17.1.11-12 specify the 64 KiB window.
pub fn bar_bytes(vendor: u16, device: u16) -> Option<u64> {
    match (vendor, device) {
        (0x1b36, 0x000d) => Some(0x4000),
        (0x8086, 0x8d31) => Some(0x10000),
        _ => None,
    }
}
pub const MAX_SCRATCHPADS: usize = 16;
pub const SLOTS: usize = 8;
pub const PORTS: usize = 32;
pub const CONFIG_BYTES: usize = 1024;
type Result<T> = core::result::Result<T, &'static str>;

// USBLEGSUP and USBLEGCTLSTS, xHCI 1.2b sections 4.22 and 7.1.
// Only access the OS semaphore byte when changing ownership. Firmware
// can change the BIOS semaphore in a different byte concurrently.
const BIOS_OWNED: u32 = 1 << 16;
const OS_OWNED: u32 = 1 << 24;
const SMI_ENABLE: u32 = 0xe011;
const PRESERVE: u32 = 0x000e_1fee;

pub trait LegacyRegisters {
    fn support(&self) -> u32;
    fn write_os_byte(&self, byte: u8);
    fn control(&self) -> u32;
    fn write_control(&self, value: u32);
}

pub struct Ownership {
    requested: bool,
    enables: u32,
}

impl Ownership {
    pub fn acquire(regs: &impl LegacyRegisters, mut expired: impl FnMut() -> bool) -> Result<Self> {
        let initial = regs.support();
        if initial as u8 != 1 || initial & (BIOS_OWNED | OS_OWNED) == (BIOS_OWNED | OS_OWNED) {
            return Err("invalid legacy ownership");
        }
        let requested = initial & OS_OWNED == 0;
        if requested {
            regs.write_os_byte((initial >> 24) as u8 | 1);
        }
        loop {
            let state = regs.support();
            if state as u8 == 1 && state & (BIOS_OWNED | OS_OWNED) == OS_OWNED {
                break;
            }
            if expired() {
                if requested {
                    regs.write_os_byte((initial >> 24) as u8);
                }
                return Err("BIOS handoff timeout");
            }
            core::hint::spin_loop();
        }
        let control = regs.control();
        let owner = Self {
            requested,
            enables: control & SMI_ENABLE,
        };
        // Do not echo write-one-to-clear status or reserved-zero bits.
        regs.write_control(control & PRESERVE);
        if regs.control() & SMI_ENABLE != 0 {
            owner.release(regs);
            return Err("legacy SMI still enabled");
        }
        Ok(owner)
    }

    pub fn release(self, regs: &impl LegacyRegisters) {
        regs.write_control((regs.control() & PRESERVE) | self.enables);
        if self.requested {
            regs.write_os_byte((regs.support() >> 24) as u8 & !1);
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub op: u64,
    pub interrupter: u64,
    pub doorbells: u64,
    pub ports: u8,
    pub slots: u8,
    pub stride: usize,
    pub usb3: u32,
    pub scratchpads: usize,
    pub legacy: Option<u64>,
}

impl Layout {
    pub fn read(bytes: u64, mut read: impl FnMut(u64) -> u32) -> Result<Self> {
        if bytes < 0x20 {
            return Err("short register window");
        }
        let header = read(0);
        let op = u64::from(header & 255);
        let params = read(4);
        let ports = (params >> 24) as u8;
        let slots = (params as u8).min(SLOTS as u8);
        let caps = read(16);
        let doorbells = u64::from(read(20) & !3);
        let runtime = u64::from(read(24) & !31);
        if !(0x100..=0x120).contains(&(header >> 16))
            || op < 0x20
            || op % 4 != 0
            || ports == 0
            || usize::from(ports) > PORTS
            || slots == 0
            || (params >> 8) & 0x7ff == 0
        {
            return Err("unsupported capabilities");
        }
        let hcs2 = read(8);
        let scratchpads = (((hcs2 >> 21) & 31) << 5 | (hcs2 >> 27)) as usize;
        if scratchpads > MAX_SCRATCHPADS {
            return Err("scratchpad capacity");
        }
        let end = op + 0x400 + 16 * u64::from(ports);
        // Reserve the hardware's complete arrays, including unused slots and
        // interrupters. They cannot overlap a writable legacy capability.
        let db_end = doorbells + 4 * (u64::from(params as u8) + 1);
        let rt_end = runtime + 0x20 * (1 + u64::from((params >> 8) & 0x7ff));
        if runtime < end
            || doorbells < end
            || db_end > bytes
            || rt_end > bytes
            || (runtime < db_end && doorbells < rt_end)
        {
            return Err("register layout");
        }
        let mut legacy = None;
        let mut usb3 = 0u32;
        let mut covered = 0u32;
        let mut at = u64::from(caps >> 16) * 4;
        // Next pointers are relative forward-only DWORD offsets. An
        // extended capability must not alias an operational register,
        // doorbell or interrupter, especially when writing USBLEGSUP.
        let valid = |at, len| {
            at >= 0x20
                && at + len <= bytes
                && (at + len <= op || at >= end)
                && (at + len <= doorbells || at >= db_end)
                && (at + len <= runtime || at >= rt_end)
        };
        while at != 0 {
            if !valid(at, 4) {
                return Err("extended capability offset");
            }
            let h = read(at);
            let next = u64::from((h >> 8) & 255) * 4;
            match h as u8 {
                1 => {
                    if !valid(at, 8) || (next != 0 && next < 8) || legacy.is_some() {
                        return Err("legacy capability");
                    }
                    legacy = Some(at);
                }
                2 => {
                    if !valid(at, 16)
                        || (next != 0 && next < 16)
                        || read(at + 4) != u32::from_le_bytes(*b"USB ")
                    {
                        return Err("protocol capability");
                    }
                    let info = read(at + 8);
                    let first = info & 255;
                    let count = (info >> 8) & 255;
                    if first == 0
                        || count == 0
                        || first + count > u32::from(ports) + 1
                        || info >> 28 != 0
                        || read(at + 12) & 31 != 0
                    {
                        return Err("unsupported protocol ports");
                    }
                    let mask = (u32::MAX >> (32 - count)) << (first - 1);
                    if covered & mask != 0 {
                        return Err("duplicate port");
                    }
                    covered |= mask;
                    match h >> 24 {
                        2 => (),
                        3 => usb3 |= mask,
                        _ => return Err("protocol version"),
                    }
                }
                _ => (),
            }
            if next == 0 {
                break;
            }
            at += next;
        }
        if covered.count_ones() != u32::from(ports) {
            return Err("missing port protocol");
        }
        Ok(Self {
            op,
            interrupter: runtime + 0x20,
            doorbells,
            ports,
            slots,
            stride: if caps & 4 == 0 { 32 } else { 64 },
            usb3,
            scratchpads,
            legacy,
        })
    }
}

#[repr(C, align(16))]
#[derive(Default, Debug, Clone, Copy)]
pub struct Trb {
    pub pointer: u64,
    pub status: u32,
    pub control: u32,
}
const _: () = {
    assert!(core::mem::size_of::<Trb>() == 16);
    assert!(core::mem::offset_of!(Trb, control) == 12);
};
impl Trb {
    pub fn new(kind: u32, pointer: u64, status: u32, flags: u32) -> Self {
        Self {
            pointer,
            status,
            control: kind << 10 | flags,
        }
    }
    pub fn kind(self) -> u32 {
        (self.control >> 10) & 63
    }
    pub fn slot(self) -> u8 {
        (self.control >> 24) as u8
    }
    pub fn code(self) -> u8 {
        (self.status >> 24) as u8
    }
}

// USB 2.0 ch. 11. One external hub, using the default (single TT)
// interface of high-speed hubs. A route has just one downstream nibble.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Route {
    pub downstream: u8,
    pub translator: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hub {
    pub ports: u8,
    pub power_ms: u64,
    pub think_time: u32,
}

impl Hub {
    pub fn parse(prefix: [u8; 7], speed: u8, packet: u16) -> Option<Self> {
        let ports = prefix[2];
        let bitmap = (u16::from(ports) + 1).div_ceil(8);
        if !matches!(speed, 1 | 3)
            || !(1..=8).contains(&ports)
            || prefix[1] != 0x29
            // The legacy PortPwrCtrlMask tail is unused. Some hubs
            // report only one byte for it even with eight ports.
            || !(8 + bitmap..=7 + 2 * bitmap).contains(&u16::from(prefix[0]))
            || !(bitmap..=64).contains(&packet)
        {
            return None;
        }
        let think_time = if speed == 3 {
            u32::from((prefix[3] >> 5) & 3) << 16
        } else {
            0
        };
        Some(Self {
            ports,
            power_ms: u64::from(prefix[5]) * 2,
            think_time,
        })
    }

    pub fn changes(self, bytes: &[u8]) -> Result<u16> {
        let needed = (usize::from(self.ports) + 1).div_ceil(8);
        if !(1..=8).contains(&self.ports) || bytes.len() < needed || bytes[0] & 1 != 0 {
            return Err("hub status changed or truncated");
        }
        let bits = u16::from_le_bytes([bytes[0], bytes.get(1).copied().unwrap_or(0)]);
        Ok(bits & ((2u16 << self.ports) - 1))
    }

    pub fn child(self, slot: u8, speed: u8, port: u8, status: u32) -> Option<(u8, Route)> {
        // Powered, connected and enabled after reset, no pending change,
        // suspend, reset or over-current. Low and high are mutually exclusive.
        if slot == 0 || !(1..=self.ports).contains(&port) || status & 0x001f_011f != 0x103 {
            return None;
        }
        let child = match (status >> 9) & 3 {
            0 => 1,
            1 => 2,
            2 if speed == 3 => 3,
            _ => return None,
        };
        let translator = if speed == 3 && child != 3 {
            u32::from(slot) | u32::from(port) << 8
        } else {
            0
        };
        Some((
            child,
            Route {
                downstream: port,
                translator,
            },
        ))
    }
}

pub fn port_status_request(port: u8) -> [u8; 8] {
    [0xa3, 0, 0, 0, port, 0, 4, 0]
}

pub fn port_feature(port: u8, feature: u8, set: bool) -> [u8; 8] {
    [0x23, if set { 3 } else { 1 }, feature, 0, port, 0, 0, 0]
}

pub fn control_out(setup: [u8; 8]) -> [Trb; 2] {
    [
        Trb::new(2, u64::from_le_bytes(setup), 8, 1 << 6),
        Trb::new(4, 0, 0, (1 << 16) | (1 << 5)),
    ]
}

pub fn control_in(request: [u8; 8], bus: u64) -> [Trb; 3] {
    // IN data, no OUT payload. ISP makes truncated descriptors observable.
    let length = u16::from_le_bytes([request[6], request[7]]);
    let setup = u64::from_le_bytes(request);
    [
        Trb::new(2, setup, 8, (3 << 16) | (1 << 6)),
        Trb::new(3, bus, u32::from(length), (1 << 16) | (1 << 2)),
        Trb::new(4, 0, 0, 1 << 5),
    ]
}

pub fn packet_size(speed: u8, descriptor: &[u8]) -> Result<u16> {
    if descriptor.len() < 8 || descriptor[..2] != [18, 1] {
        return Err("device descriptor");
    }
    match (speed, descriptor[7]) {
        (1, n @ (8 | 16 | 32 | 64)) => Ok(u16::from(n)),
        (2, 8) => Ok(8),
        (3, 64) => Ok(64),
        (4, 9) => Ok(512),
        _ => Err("control packet size"),
    }
}

pub fn config_size(bytes: &[u8]) -> Result<usize> {
    if bytes.len() < 9 || bytes[..2] != [9, 2] || bytes[4] == 0 || bytes[5] == 0 {
        return Err("configuration header");
    }
    let size = usize::from(u16::from_le_bytes([bytes[2], bytes[3]]));
    if !(9..=CONFIG_BYTES).contains(&size) {
        return Err("configuration length");
    }
    Ok(size)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InterruptEndpoint {
    pub address: u8,
    pub packet: u16,
    pub interval: u8,
}
impl InterruptEndpoint {
    pub fn interval_exponent(self, speed: u8) -> Option<u8> {
        match (speed, self.interval) {
            (1 | 2, n @ 1..=255) => Some(3 + n.ilog2() as u8),
            (3, n @ 1..=16) => Some(n - 1),
            _ => None,
        }
    }
    pub fn dci(self) -> u8 {
        (self.address & 15) * 2 + (self.address >> 7)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Interface {
    pub number: u8,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
    pub interrupt_in: Option<InterruptEndpoint>,
    pub interrupt_out: Option<InterruptEndpoint>,
    pub report_bytes: Option<u16>,
    pub endpoints: u8,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Configuration {
    pub value: u8,
    pub count: usize,
    pub interfaces: [Interface; 8],
}
/// All interrupt endpoints in one active HID configuration must be
/// admitted together, even when only some interfaces use boot reports.
pub const HID_ENDPOINTS: usize = 16;

#[derive(Clone, Copy, Debug, Default)]
pub struct HidEndpoint {
    pub endpoint: InterruptEndpoint,
    pub interval: u8,
    pub interface: u8,
    pub channel: Option<usize>,
}

pub struct HidPlan {
    pub endpoints: [HidEndpoint; HID_ENDPOINTS],
    pub count: usize,
    pub add: u32,
}

impl HidPlan {
    pub fn channels(&self) -> [bool; 2] {
        let mut channels = [false; 2];
        for channel in self.endpoints[..self.count]
            .iter()
            .filter_map(|e| e.channel)
        {
            channels[channel] = true;
        }
        channels
    }
}

impl Configuration {
    pub fn hid_plan(&self, speed: u8, mut available: [bool; 2]) -> Option<HidPlan> {
        let mut plan = HidPlan {
            endpoints: [HidEndpoint::default(); HID_ENDPOINTS],
            count: 0,
            add: 1, // slot context
        };
        let mut claimed = false;
        for interface in self.interfaces.get(..self.count)? {
            if interface.class != 3
                || interface.endpoints != 1 + u8::from(interface.interrupt_out.is_some())
            {
                return None;
            }
            let input = interface.interrupt_in?;
            let channel = match (interface.subclass, interface.protocol) {
                (1, 1) if input.packet >= 8 && available[0] => Some(0),
                (1, 2) if input.packet >= 3 && available[1] => Some(1),
                _ => None,
            };
            if let Some(index) = channel {
                available[index] = false;
                claimed = true;
            }
            for endpoint in [Some(input), interface.interrupt_out].into_iter().flatten() {
                if !(1..=64).contains(&endpoint.packet) || (speed == 2 && endpoint.packet > 8) {
                    return None;
                }
                let interval = endpoint.interval_exponent(speed)?;
                plan.add |= 1 << endpoint.dci();
                plan.endpoints[plan.count] = HidEndpoint {
                    endpoint,
                    interval,
                    interface: interface.number,
                    channel: if endpoint.address & 128 != 0 {
                        channel
                    } else {
                        None
                    },
                };
                plan.count += 1;
            }
        }
        claimed.then_some(plan)
    }
}

pub fn configuration(bytes: &[u8]) -> Result<Configuration> {
    if config_size(bytes)? != bytes.len() {
        return Err("truncated configuration");
    }
    let mut result = Configuration {
        value: bytes[5],
        ..Configuration::default()
    };
    let mut tail = &bytes[9..];
    let mut endpoints = 0;
    let mut current = None;
    let mut addresses = 0u32;
    let mut active_addresses = 0u32;
    while !tail.is_empty() {
        let len = usize::from(tail[0]);
        if len < 2 || len > tail.len() {
            return Err("descriptor length");
        }
        let (d, rest) = tail.split_at(len);
        tail = rest;
        match d[1] {
            1 | 2 => return Err("unexpected descriptor"),
            4 => {
                if len < 9 || endpoints != 0 {
                    return Err("interface descriptor");
                }
                endpoints = d[4];
                addresses = 0;
                current = None;
                if d[3] != 0 {
                    // Only alternate zero is initially active. Additional
                    // settings must belong to the preceding interface.
                    if result.interfaces[..result.count].last().map(|i| i.number) != Some(d[2]) {
                        return Err("orphan alternate setting");
                    }
                    continue;
                }
                if result.count == result.interfaces.len()
                    || result.interfaces[..result.count]
                        .iter()
                        .any(|i| i.number == d[2])
                {
                    return Err("interface number");
                }
                result.interfaces[result.count] = Interface {
                    number: d[2],
                    class: d[5],
                    subclass: d[6],
                    protocol: d[7],
                    endpoints: d[4],
                    interrupt_in: None,
                    interrupt_out: None,
                    report_bytes: None,
                };
                current = Some(result.count);
                result.count += 1;
            }
            0x21 => {
                // HID 1.11 section 6.2.1. Only probe an unambiguous single
                // report descriptor on the active HID alternate setting.
                if let Some(i) = current
                    && result.interfaces[i].class == 3
                {
                    let report = &mut result.interfaces[i].report_bytes;
                    *report = Some(if report.is_none() && len == 9 && d[5..7] == [1, 0x22] {
                        u16::from_le_bytes([d[7], d[8]])
                    } else {
                        0
                    });
                }
            }
            5 => {
                if len < 7
                    || endpoints == 0
                    || d[2] & 0x70 != 0
                    || d[2] & 15 == 0
                    || u16::from_le_bytes([d[4], d[5]]) & 0x7ff == 0
                {
                    return Err("endpoint descriptor");
                }
                let mask = 1 << ((d[2] & 15) + (d[2] >> 7) * 16);
                if addresses & mask != 0 || (current.is_some() && active_addresses & mask != 0) {
                    return Err("duplicate endpoint");
                }
                if current.is_some() {
                    active_addresses |= mask;
                }
                addresses |= mask;
                endpoints -= 1;
                if let Some(i) = current
                    && d[3] & 3 == 3
                {
                    let interface = &mut result.interfaces[i];
                    let direction = if d[2] & 128 != 0 {
                        &mut interface.interrupt_in
                    } else {
                        &mut interface.interrupt_out
                    };
                    direction.get_or_insert(InterruptEndpoint {
                        address: d[2],
                        packet: u16::from_le_bytes([d[4], d[5]]),
                        interval: d[6],
                    });
                }
            }
            _ => (),
        }
    }
    if endpoints != 0 || result.count != usize::from(bytes[4]) {
        return Err("descriptor count");
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn caps() -> [u32; 16] {
        let mut r = [0; 16];
        r[0] = 0x0100_0040;
        r[1] = 0x0800_0140;
        r[4] = 8 << 16;
        r[5] = 0x2000;
        r[6] = 0x1000;
        r[8] = 0x0200_0402;
        r[9] = u32::from_le_bytes(*b"USB ");
        r[10] = 0x0405;
        r[12] = 0x0300_0002;
        r[13] = r[9];
        r[14] = 0x0401;
        r
    }
    fn layout(r: [u32; 16]) -> Result<Layout> {
        Layout::read(0x4000, |at| r[at as usize / 4])
    }
    #[test]
    fn hub_prefix_and_change_bitmap_cover_the_last_port() {
        let mut prefix = [11, 0x29, 8, 0x69, 0, 20, 0];
        let h = Hub::parse(prefix, 3, 2).unwrap();
        assert_eq!((h.ports, h.power_ms, h.think_time), (8, 40, 3 << 16));
        assert_eq!(h.changes(&[2, 1]).unwrap(), 0x102);
        assert!(h.changes(&[2]).is_err());
        assert!(h.changes(&[1, 0]).is_err());
        assert!(Hub::parse(prefix, 3, 1).is_none());
        prefix[0] = 10; // observed on the QEMU eight-port full-speed hub
        assert_eq!(Hub::parse(prefix, 1, 2).unwrap().think_time, 0);
        for (i, v) in [(0, 9), (0, 12), (1, 0x2a), (2, 0), (2, 9)] {
            let mut bad = prefix;
            bad[i] = v;
            assert!(Hub::parse(bad, 1, 2).is_none());
        }
        let four = Hub::parse([9, 0x29, 4, 0, 0, 1, 0], 1, 1).unwrap();
        assert_eq!(four.changes(&[0xfe]).unwrap(), 30);
    }

    #[test]
    fn hub_routes_require_stable_enabled_ports_and_the_right_translator() {
        let h = Hub::parse([11, 0x29, 8, 9, 0, 1, 0], 3, 2).unwrap();
        for (parent, status, speed, tt) in [
            (1, 0x103, 1, 0),
            (1, 0x303, 2, 0),
            (3, 0x103, 1, 0x805),
            (3, 0x303, 2, 0x805),
            (3, 0x503, 3, 0),
        ] {
            let (child, route) = h.child(5, parent, 8, status).unwrap();
            assert_eq!((child, route.downstream, route.translator), (speed, 8, tt));
        }
        for status in [
            0x101, 0x102, 0x003, 0x107, 0x10b, 0x113, 0x703, 0x10103, 0x100103,
        ] {
            assert!(h.child(5, 3, 8, status).is_none());
        }
        assert!(h.child(5, 1, 8, 0x503).is_none());
        assert!(h.child(5, 3, 9, 0x103).is_none());
        assert!(h.child(5, 3, 0, 0x103).is_none());
        assert_eq!(port_status_request(8), [0xa3, 0, 0, 0, 8, 0, 4, 0]);
        assert_eq!(port_feature(8, 4, true), [0x23, 3, 4, 0, 8, 0, 0, 0]);
        assert_eq!(port_feature(8, 20, false), [0x23, 1, 20, 0, 8, 0, 0, 0]);
    }

    #[test]
    fn intel_register_window_and_scratchpads() {
        // C610/X99 PCH section 17.2.1 register offsets and HCSPARAMS2.
        // Model 14 USB2 and 6 USB3 ports with a legacy capability.
        let mut r = [0; 0x10000 / 4];
        r[0] = 0x0100_0080;
        r[1] = 0x1400_0820;
        r[2] = 0x8400_0054;
        r[4] = 0x2000_71e9;
        r[5] = 0xc000;
        r[6] = 0x1000;
        let name = u32::from_le_bytes(*b"USB ");
        r[0x2000..0x200a].copy_from_slice(&[
            BIOS_OWNED | 0x0201,
            0,
            0x0200_0402,
            name,
            0x0e01,
            0,
            0x0300_0002,
            name,
            0x060f,
            0,
        ]);
        let intel = bar_bytes(0x8086, 0x8d31).unwrap();
        assert_eq!(intel, 0x10000);
        assert_eq!(bar_bytes(0x8086, 0x8d26), None);
        let qemu = bar_bytes(0x1b36, 0x000d).unwrap();
        assert!(Layout::read(qemu, |at| r[at as usize / 4]).is_err());
        let parse = |r: &[u32]| Layout::read(intel, |at| r[at as usize / 4]);
        let l = parse(&r).unwrap();
        assert_eq!((l.legacy, l.scratchpads, l.ports), (Some(0x8000), 16, 20));
        assert_eq!((l.usb3, l.doorbells), (0x000f_c000, 0xc000));
        r[0x2000] = 0x0101;
        assert!(parse(&r).is_err());
        r[0x2000] = 0x0201;
        r[0x2002] = 0x0401;
        assert!(parse(&r).is_err());
        for at in [0x80, 0x1000, 0x1100, 0xc000, 0xc080, 0xfffc] {
            r[4] = (at / 4) << 16;
            r[at as usize / 4] = 1;
            assert!(parse(&r).is_err());
        }
    }

    struct Firmware {
        state: core::cell::Cell<u32>,
        control: core::cell::Cell<u32>,
        writes: core::cell::Cell<u32>,
    }
    impl LegacyRegisters for Firmware {
        fn support(&self) -> u32 {
            self.state.get()
        }
        fn write_os_byte(&self, byte: u8) {
            self.state
                .set((self.state.get() & 0x00ff_ffff) | (u32::from(byte) << 24));
        }
        fn control(&self) -> u32 {
            self.control.get()
        }
        fn write_control(&self, value: u32) {
            assert_eq!(self.support() & (BIOS_OWNED | OS_OWNED), OS_OWNED);
            assert_eq!(value & !(PRESERVE | SMI_ENABLE), 0);
            self.writes.set(self.writes.get() + 1);
            self.control.set(value);
        }
    }

    #[test]
    fn firmware_handoff_timeout_and_release() {
        let initial = 0x8000_0201 | BIOS_OWNED;
        let regs = Firmware {
            state: initial.into(),
            control: 0xffff_ffff.into(),
            writes: 0.into(),
        };
        assert!(Ownership::acquire(&regs, || true).is_err());
        assert_eq!((regs.support(), regs.writes.get()), (initial, 0));
        let owner = Ownership::acquire(&regs, || {
            assert_eq!(regs.support(), initial | OS_OWNED);
            regs.state.set(regs.support() & !BIOS_OWNED);
            false
        })
        .unwrap();
        assert_eq!(regs.control(), PRESERVE);
        owner.release(&regs);
        assert_eq!(regs.control(), PRESERVE | SMI_ENABLE);
        assert_eq!(regs.support(), initial & !BIOS_OWNED);
        assert_eq!(regs.writes.get(), 2);

        // A pre-existing OS semaphore is not ours to clear on shutdown.
        regs.state.set(OS_OWNED | 1);
        Ownership::acquire(&regs, || true).unwrap().release(&regs);
        assert_eq!(regs.support(), OS_OWNED | 1);
    }
    #[test]
    fn periodic_endpoint_geometry() {
        let ep = configuration(&HID).unwrap().interfaces[0]
            .interrupt_in
            .unwrap();
        assert_eq!(ep.dci(), 3);
        assert_eq!(ep.interval_exponent(1), Some(6));
        assert_eq!(ep.interval_exponent(3), Some(9));
        assert_eq!(
            InterruptEndpoint { interval: 0, ..ep }.interval_exponent(2),
            None
        );
        assert_eq!(
            InterruptEndpoint { interval: 17, ..ep }.interval_exponent(3),
            None
        );
    }
    #[test]
    fn register_windows_and_protocols() {
        let mut r = caps();
        let l = layout(r).unwrap();
        assert_eq!((l.ports, l.slots, l.stride, l.usb3), (8, 8, 32, 15));
        assert_eq!((l.op, l.interrupter, l.doorbells), (64, 0x1020, 0x2000));
        r[4] |= 4;
        assert_eq!(layout(r).unwrap().stride, 64);
    }
    #[test]
    fn reject_invalid_windows_before_mmio() {
        for (i, v) in [
            (0, 0xffff_ffff),
            (1, 0),
            (2, 1 << 21),
            (2, 17 << 27),
            (4, 0xffff_0000),
            (5, 0x1000),
            (5, 0x3ffc),
            (6, 0x440),
            (6, 0xffff_ffe0),
            (8, 1),
            (8, 0x0200_0102),
            (9, 0),
            (10, 0x0400),
            (10, 0x0406),
            (14, 0x0402),
            (14, 0x0301),
        ] {
            let mut r = caps();
            r[i] = v;
            assert!(layout(r).is_err(), "index {i} value {v:#x}");
        }
    }
    #[test]
    fn get_descriptor_has_immediate_setup_in_data_and_out_status() {
        let [setup, data, status] = control_in([0x80, 6, 0, 2, 0, 0, 0x23, 1], 0x1_0000_1000);
        assert_eq!(setup.pointer.to_le_bytes(), [0x80, 6, 0, 2, 0, 0, 0x23, 1]);
        assert_eq!((setup.kind(), setup.status, setup.control), (2, 8, 0x30840));
        assert_eq!(
            (data.pointer, data.status, data.control),
            (0x1_0000_1000, 0x123, 0x10c04)
        );
        assert_eq!((status.kind(), status.control), (4, 0x1020));
    }
    #[test]
    fn default_endpoint_packet_sizes_depend_on_speed() {
        let mut device = [18, 1, 0, 2, 0, 0, 0, 8];
        for (speed, n, expected) in [(1, 8, 8), (1, 32, 32), (2, 8, 8), (3, 64, 64), (4, 9, 512)] {
            device[7] = n;
            assert_eq!(packet_size(speed, &device), Ok(expected));
        }
        for (speed, n) in [(1, 9), (2, 64), (3, 8), (4, 64), (5, 9)] {
            device[7] = n;
            assert!(packet_size(speed, &device).is_err());
        }
        assert!(packet_size(1, &device[..7]).is_err());
    }
    const HID: [u8; 34] = [
        9, 2, 34, 0, 1, 1, 0, 128, 50, 9, 4, 0, 0, 1, 3, 1, 1, 0, 9, 0x21, 0x11, 1, 0, 1, 0x22, 63,
        0, 7, 5, 0x81, 3, 8, 0, 10,
    ];
    #[test]
    fn parse_class_specific_and_alternate_descriptors() {
        let mut d = [0u8; 50];
        d[..34].copy_from_slice(&HID);
        d[2] = 50;
        d[34..].copy_from_slice(&[9, 4, 0, 1, 1, 3, 1, 2, 0, 7, 5, 0x82, 3, 8, 0, 2]);
        let config = configuration(&d).unwrap();
        assert_eq!(config.count, 1);
        assert_eq!(
            config.interfaces[0],
            Interface {
                number: 0,
                class: 3,
                subclass: 1,
                protocol: 1,
                endpoints: 1,
                report_bytes: Some(63),
                interrupt_out: None,
                interrupt_in: Some(InterruptEndpoint {
                    address: 129,
                    packet: 8,
                    interval: 10
                })
            }
        );
        d[37] = 0;
        assert!(configuration(&d).is_err());
    }
    #[test]
    fn composite_boot_channels_share_configuration_and_skip_idle_endpoints() {
        let mut d = [0; 73];
        d[..34].copy_from_slice(&HID);
        d[2] = d.len() as u8;
        d[4] = 3;
        d[13] = 2;
        d[34..].copy_from_slice(&[
            7, 5, 1, 3, 8, 0, 10, // keyboard interrupt OUT
            9, 4, 1, 0, 1, 3, 0, 0, 0, 7, 5, 0x8f, 3, 16, 0, 10, // extra HID
            9, 4, 2, 0, 1, 3, 1, 2, 0, 7, 5, 0x82, 3, 4, 0, 10, // mouse
        ]);
        let config = configuration(&d).unwrap();
        let plan = config.hid_plan(1, [true; 2]).unwrap();
        assert_eq!((plan.count, plan.add), (4, 0x8000_002d));
        for (i, (dci, interface, channel)) in [
            (3, 0, Some(0)),
            (2, 0, None),
            (31, 1, None),
            (5, 2, Some(1)),
        ]
        .into_iter()
        .enumerate()
        {
            let e = plan.endpoints[i];
            assert_eq!(
                (e.endpoint.dci(), e.interface, e.channel),
                (dci, interface, channel)
            );
        }
        let mouse = config.hid_plan(3, [false, true]).unwrap();
        assert_eq!(plan.channels(), [true, true]);
        assert_eq!(mouse.channels(), [false, true]);
        assert_eq!(mouse.add, plan.add);
        // Claim the keyboard later without moving the mouse's live ring
        // or turning its OUT sibling into a second input.
        let keyboard = config.hid_plan(3, [true, false]).unwrap();
        assert_eq!(keyboard.channels(), [true, false]);
        assert_eq!(keyboard.add, mouse.add);
        for i in 0..plan.count {
            assert_eq!(keyboard.endpoints[i].endpoint, mouse.endpoints[i].endpoint);
            assert_eq!(
                keyboard.endpoints[i].channel.or(mouse.endpoints[i].channel),
                plan.endpoints[i].channel
            );
        }
        assert_eq!(mouse.endpoints[0].channel, None);
        assert_eq!(mouse.endpoints[3].channel, Some(1));
        assert!(config.hid_plan(3, [false; 2]).is_none());
        assert!(config.hid_plan(2, [true; 2]).is_none()); // extra HID exceeds low-speed maximum
        // Never submit a partial configuration with an unsupported sibling.
        for (offset, value) in [(37, 2), (46, 8), (53, 2), (56, 0), (54, 65)] {
            let mut other = d;
            other[offset] = value;
            assert!(
                configuration(&other)
                    .unwrap()
                    .hid_plan(1, [true; 2])
                    .is_none()
            );
        }
    }

    #[test]
    fn active_interfaces_need_distinct_endpoints() {
        let mut d = [0u8; 50];
        d[..34].copy_from_slice(&HID);
        d[2] = 50;
        d[4] = 2;
        d[34..].copy_from_slice(&[9, 4, 1, 0, 1, 3, 1, 2, 0, 7, 5, 0x81, 3, 8, 0, 2]);
        assert!(configuration(&d).is_err());
        d[45] = 0x82;
        assert_eq!(configuration(&d).unwrap().count, 2);
        d[4] = 1;
        d[37] = 1;
        assert!(configuration(&d).is_err());
    }
    #[test]
    fn reject_truncation_and_invalid_endpoint_counts() {
        for n in 0..HID.len() {
            assert!(configuration(&HID[..n]).is_err());
        }
        for (i, v) in [
            (0, 8),
            (3, 5),
            (4, 2),
            (5, 0),
            (9, 1),
            (13, 0),
            (13, 2),
            (18, 0),
            (18, 255),
            (27, 6),
            (29, 0x80),
            (29, 0xf1),
            (31, 0),
        ] {
            let mut d = HID;
            d[i] = v;
            assert!(configuration(&d).is_err(), "index {i} value {v:#x}");
        }
    }
}
