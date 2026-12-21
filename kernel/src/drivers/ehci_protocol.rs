//! EHCI 1.0 sections 2.1.8, 3.5 and 3.6. Shared USB speed IDs match
//! the USB 2 protocol entries used by the xHCI descriptor parser.
use super::xhci_protocol::Hub;

/// Parent zero identifies a physical root. Addresses can be recycled in
/// any order, so the parent may have a larger address than its child.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Port {
    pub root: u64,
    pub parent: u8,
    pub port: u8,
}
impl Port {
    pub fn root(root: u64) -> Self {
        Self {
            root,
            parent: 0,
            port: 0,
        }
    }
}

pub fn subtree(ports: &[Option<Port>; 32], source: Port) -> u32 {
    let mut mask = 0;
    for _ in 0..3 {
        for (i, p) in ports.iter().enumerate() {
            if let Some(p) = p
                && (*p == source
                    || ((1..=32).contains(&p.parent) && mask & (1 << (p.parent - 1)) != 0))
            {
                mask |= 1 << i;
            }
        }
    }
    mask
}

pub fn enabled(command: &str) -> bool {
    !command.split_ascii_whitespace().any(|v| v == "no-ehci-usb")
}

pub fn bar_bytes(device: u16, subsystem: u32) -> Option<u64> {
    match (device, subsystem) {
        (0x24cd, 0x1100_1af4) => Some(4096),
        (0x1c26 | 0x1c2d, 0x161c_103c) => Some(1024),
        _ => None,
    }
}

pub fn legacy_offset(caps: u32) -> Result<Option<u16>, &'static str> {
    match ((caps >> 8) & 255) as u16 {
        0 => Ok(None),
        at @ 0x40..=0xf8 if at % 4 == 0 => Ok(Some(at)),
        _ => Err("invalid EHCI extended capability"),
    }
}

pub trait Legacy {
    fn support(&self) -> u32;
    fn semaphore(&self, value: u8);
    fn enables(&self) -> u16;
    fn set_enables(&self, value: u16);
}

pub struct Ownership {
    requested: bool,
    saved: u16,
}

impl Ownership {
    pub fn acquire(regs: &impl Legacy, expired: impl Fn() -> bool) -> Result<Self, &'static str> {
        let initial = regs.support();
        if initial as u8 != 1 || initial & 0x0101_0000 == 0x0101_0000 {
            return Err("unsupported EHCI legacy capability");
        }
        let requested = initial & (1 << 24) == 0;
        if requested {
            regs.semaphore((initial >> 24) as u8 | 1);
        }
        while regs.support() & 0x0101_00ff != 0x0100_0001 {
            if expired() {
                if requested {
                    regs.semaphore((initial >> 24) as u8);
                }
                return Err("EHCI BIOS handoff timeout");
            }
            core::hint::spin_loop();
        }
        let owner = Self {
            requested,
            saved: regs.enables(),
        };
        // The high half contains W1C status. Never write it.
        regs.set_enables(owner.saved & !0xe03f);
        if regs.enables() & 0xe03f != 0 {
            owner.release(regs);
            return Err("EHCI legacy SMI still enabled");
        }
        Ok(owner)
    }

    pub fn release(self, regs: &impl Legacy) {
        regs.set_enables(self.saved);
        if self.requested {
            regs.semaphore((regs.support() >> 24) as u8 & !1);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    pub speed: u8,
    translator: u32,
}

impl Route {
    pub const ROOT: Self = Self {
        speed: 3,
        translator: 0,
    };

    // Only high speed hubs are enumerated. Splits target the immediate
    // translator, even when the hub is itself below an integrated hub.
    pub fn child(hub: Hub, address: u8, port: u8, status: u32) -> Option<Self> {
        if address > 127 {
            return None;
        }
        let (speed, _) = hub.child(address, 3, port, status)?;
        let translator = if speed == 3 {
            0
        } else {
            u32::from(address) << 16 | u32::from(port) << 23
        };
        Some(Self { speed, translator })
    }

    pub fn head(self, address: u8, endpoint: u8, packet: u16, masks: u16) -> [u32; 2] {
        let eps = match self.speed {
            3 => 2,
            2 => 1,
            _ => 0,
        };
        let mut flags = u32::from(address)
            | u32::from(endpoint & 15) << 8
            | eps << 12
            | u32::from(packet) << 16;
        if endpoint == 0 {
            // Async head, toggle from qTD, NAK reload and control split flag.
            flags |= 4 << 28 | 3 << 14;
            if self.speed != 3 {
                flags |= 1 << 27;
            }
        }
        [flags, 1 << 30 | self.translator | u32::from(masks)]
    }

    pub fn period(self, exponent: u8, channel: usize) -> (usize, u16) {
        let stride = 1 << exponent.saturating_sub(3).min(10);
        let masks = if self.speed == 3 {
            match exponent {
                0 => 0xff,
                1 => 0x55,
                2 => 0x11,
                _ => 1,
            }
        } else if channel == 0 {
            0x1c01 // Start in microframe 0, complete in 2..4.
        } else if channel == 3 {
            0x3802 // Bluetooth events, start in 1, complete in 3..5.
        } else {
            0xe008 // Start in 3, complete in 5..7.
        };
        (stride, masks)
    }
}

pub const ACTIVE: u32 = 1 << 7;
pub const HALTED: u32 = 1 << 6;
pub const IN: u32 = 1 << 8;
pub const SETUP: u32 = 2 << 8;
pub const DATA1: u32 = 1 << 31;
pub const IOC: u32 = 1 << 15;

pub fn token(bytes: usize, flags: u32) -> u32 {
    (bytes as u32) << 16 | flags | 3 << 10 | ACTIVE
}

// EHCI 4.10. A transaction error, babble or buffer fault with Halted
// is not a device STALL. Do not ignore one as a single-LUN response.
pub fn stalled(token: u32) -> bool {
    token & 0xfc == HALTED
}

/// A high-speed bulk queue is its own asynchronous reclamation head.
/// Unlike EP0 its toggle and OUT ping state belong to the endpoint.
pub fn bulk_head(address: u8, dci: u8) -> [u32; 2] {
    let mut words = Route::ROOT.head(address, dci >> 1, 512, 0);
    words[0] |= 1 << 15 | 4 << 28;
    words
}

pub fn transferred(bytes: usize, result: u32) -> Option<usize> {
    if result & (ACTIVE | HALTED | 0x38) != 0 {
        return None;
    }
    bytes.checked_sub(((result >> 16) & 0x7fff) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    #[test]
    fn subtree_keeps_siblings_and_handles_recycled_addresses() {
        let root = Port::root(0x44);
        let hub = Port {
            parent: 32,
            port: 2,
            ..root
        };
        let keyboard = Port {
            parent: 3,
            port: 1,
            ..root
        };
        let mut p = [None; 32];
        p[31] = Some(root);
        p[2] = Some(hub);
        p[0] = Some(keyboard);
        p[1] = Some(Port {
            port: 2,
            ..keyboard
        });
        p[3] = Some(Port::root(0x48));
        assert_eq!(subtree(&p, keyboard), 1);
        assert_eq!(subtree(&p, hub), 7);
        assert_eq!(subtree(&p, root), 0x80000007);
    }

    #[test]
    fn supported_profiles_only() {
        assert!(enabled(""));
        assert!(enabled("verbose-boot"));
        assert!(!enabled("verbose-boot no-ehci-usb"));
        assert!(!enabled("no-ehci-usb ehci-usb"));
        assert_eq!(bar_bytes(0x24cd, 0x11001af4), Some(4096));
        for id in [0x1c26, 0x1c2d] {
            assert_eq!(bar_bytes(id, 0x161c103c), Some(1024));
            assert_eq!(bar_bytes(id, 0), None);
        }
        assert_eq!(legacy_offset(0x6800), Ok(Some(0x68)));
        assert_eq!(legacy_offset(0), Ok(None));
        for at in [0x3c, 0x41, 0xfc] {
            assert!(legacy_offset(at << 8).is_err());
        }
    }

    struct Bios(Cell<u32>, Cell<u16>);
    impl Legacy for Bios {
        fn support(&self) -> u32 {
            self.0.get()
        }
        fn semaphore(&self, v: u8) {
            self.0.set(self.support() & 0xff_ffff | u32::from(v) << 24);
        }
        fn enables(&self) -> u16 {
            self.1.get()
        }
        fn set_enables(&self, v: u16) {
            self.1.set(v);
        }
    }

    #[test]
    fn handoff_timeout_and_release() {
        let regs = Bios(Cell::new(0x10001), Cell::new(0xe03f));
        assert!(Ownership::acquire(&regs, || true).is_err());
        assert_eq!((regs.support(), regs.enables()), (0x10001, 0xe03f));
        regs.0.set(1);
        let owner = Ownership::acquire(&regs, || true).unwrap();
        assert_eq!((regs.support(), regs.enables()), (0x01000001, 0));
        owner.release(&regs);
        assert_eq!((regs.support(), regs.enables()), (1, 0xe03f));
    }

    #[test]
    fn two_high_speed_hubs_then_low_speed_keyboard() {
        let intel = Hub::parse([11, 41, 8, 9, 0, 10, 0], 3, 2).unwrap();
        let genesys = Hub::parse([9, 41, 4, 0xe0, 0, 10, 0], 3, 1).unwrap();
        assert_eq!(Route::child(intel, 1, 2, 0x503), Some(Route::ROOT));
        let key = Route::child(genesys, 3, 1, 0x303).unwrap();
        assert_eq!(key.head(4, 0, 8, 0), [0x4808_d004, 0x4083_0000]);
        assert_eq!(key.head(4, 0x81, 8, 0x1c01), [0x81104, 0x4083_1c01]);
        assert_eq!(key.period(6, 0), (8, 0x1c01));
        assert_eq!(key.period(6, 1), (8, 0xe008));
        assert_eq!(Route::ROOT.period(1, 0), (1, 0x55));
        for bad in [0x10303, 0x703, 0x301, 0x30b] {
            assert!(Route::child(genesys, 3, 1, bad).is_none());
        }
    }

    #[test]
    fn bulk_endpoint_uses_overlay_toggle_and_exact_stall() {
        // High-speed configuration observed on 0781:5591 behind the
        // second hub. Bulk endpoints do not use a split translator.
        let config = [
            9, 2, 32, 0, 1, 1, 0, 128, 112, 9, 4, 0, 0, 2, 8, 6, 80, 0, 7, 5, 0x81, 2, 0, 2, 0, 7,
            5, 2, 2, 0, 2, 0,
        ];
        crate::drivers::xhci_protocol::configuration(&config).unwrap();
        let endpoints = crate::drivers::usb_storage::Plan::parse(&config, 3).unwrap();
        assert_eq!(
            bulk_head(7, endpoints.input.dci),
            [0x4200_a107, 0x4000_0000]
        );
        assert_eq!(
            bulk_head(7, endpoints.output.dci),
            [0x4200_a207, 0x4000_0000]
        );
        assert!(stalled(DATA1 | HALTED | IN));
        assert!(!stalled(0));
        for other in [ACTIVE, 4, 8, 16, 32] {
            assert!(!stalled(HALTED | other));
        }
    }

    #[test]
    fn completion_checks_residual_and_error_bits() {
        assert_eq!(token(8, SETUP), 0x80e80);
        assert_eq!(transferred(8, DATA1 | 5 << 16), Some(3));
        for bad in [ACTIVE, HALTED, 8, 16, 32, 9 << 16] {
            assert_eq!(transferred(8, bad), None);
        }
    }
}
