//! Desktop WPA2-Personal. The registered shell schedules a bounded pass
//! after boot, wake and unexpected link loss. No radio I/O in the scheduler or power transitions.
//! The calling process owns the retained link until exit or disconnect.
use super::World;
use crate::io::Network;
use deados_abi as abi;
use deados_kernel::drivers::wlan::reconnect::Reconnect;
use deados_protection::{
    clear,
    wpa2::{
        Material,
        profiles::{FILE, LIMIT, Profiles},
    },
};

const _: () = assert!(FILE == abi::WIFI_FILE_BYTES && LIMIT == abi::WIFI_LIMIT);

pub(super) struct Saved {
    key: Option<&'static [u8; 16]>,
    drive: u8,
    profiles: Profiles,
    loaded: bool,
    pub(super) reconnect: Reconnect,
}

impl Saved {
    pub(super) fn new(boot: &deados_bootinfo::BootInfo<'static>) -> Self {
        let mut saved = Self {
            key: None,
            drive: 0,
            profiles: Profiles::empty(),
            loaded: false,
            reconnect: Reconnect::boot(),
        };
        let mut modules = boot.modules().filter(|m| m.command == "wifi-profile-key");
        if let Some(m) = modules.next()
            && modules.next().is_none()
            && m.end.checked_sub(m.start) == Some(17)
            && m.end <= crate::arch::physical::WINDOW_BYTES
            && boot.usable_range(m.start, 17)
        {
            // SAFETY: immutable retained boot module in the bounded physical map.
            // This module has no file:/ or PE name and is never published in C:.
            let bytes = unsafe {
                core::slice::from_raw_parts(crate::arch::physical::window::<u8>(m.start), 17)
            };
            if matches!(bytes[0], b'C'..=b'G') && bytes[1..] != [0; 16] {
                saved.drive = bytes[0];
                saved.key = bytes[1..].try_into().ok();
            }
        }
        saved
    }
}

struct Credentials(abi::WifiJoin);

impl Drop for Credentials {
    fn drop(&mut self) {
        clear(&mut self.0.pass);
    }
}

impl World {
    fn wifi_nonce(&mut self, out: &mut [u8; 32]) -> Option<()> {
        use core::arch::x86_64::{__cpuid, _rdrand64_step};
        if __cpuid(1).ecx & (1 << 30) == 0 {
            let mut value = self.generator.as_mut()?.generate()?;
            out.copy_from_slice(&value);
            clear(&mut value);
        } else {
            for word in out.chunks_exact_mut(8) {
                let mut value = 0;
                // SAFETY: CPUID advertises RDRAND. Honor carry on every read.
                if !(0..10).any(|_| unsafe { _rdrand64_step(&mut value) == 1 }) {
                    return None;
                }
                word.copy_from_slice(&value.to_le_bytes());
            }
        }
        Some(())
    }

    pub(crate) fn wifi(&mut self, slot: usize, op: u32, address: u64, size: u64) -> u32 {
        if !self.devices.wifi_enabled {
            return 50;
        }
        let Some(index) = self.devices.wlan_lab.v3.v2.v1.slot.checked_sub(1) else {
            return 1168;
        };
        let index = index as usize;
        let mac = self.devices.wlan.radios[index].mac;
        let owner = self.pids[slot];
        let record = address != 0 && address & 3 == 0;
        let empty = address == 0 && size == 0;
        if op >= abi::WIFI_LIST && self.gui.shell_count(owner).is_err() {
            return 5;
        }
        match op {
            abi::WIFI_STATUS if record && size == size_of::<abi::WlanLink>() as u64 => {
                let status = self.devices.wlan_link;
                if self.write(slot, address, &status).is_err() {
                    13
                } else {
                    0
                }
            }
            abi::WIFI_LIST if address != 0 && size == size_of::<abi::WifiList>() as u64 => {
                let saved = &self.wifi_profiles;
                let mut list = abi::WifiList::default();
                if saved.drive != b'C'
                    || self
                        .storage
                        .as_ref()
                        .is_some_and(|s| s.store.borrow().has_boot())
                {
                    list.drive = saved.drive;
                }
                for (i, dst) in list.names.iter_mut().enumerate() {
                    let Some(name) = saved.profiles.name(i) else {
                        break;
                    };
                    dst.ssid[..name.len()].copy_from_slice(name);
                    dst.len = name.len() as u8;
                    dst.bands = 1;
                    list.count += 1;
                }
                if list.count != 0
                    && self.devices.wlan_owner.is_none()
                    && saved.reconnect.scheduled()
                {
                    list.scheduled = 1;
                    // Do not run scans while the physical switch is off.
                    // Leave the deadline armed so the next allowed poll can join.
                    if saved.reconnect.pending(self.clock.milliseconds())
                        && let Some((_, radio)) = &mut self.devices.radios[index]
                        && radio.switch() == abi::WLAN_RF_ALLOWED
                    {
                        list.pending = 1;
                    }
                }
                if self.write(slot, address, &list).is_err() {
                    13
                } else {
                    0
                }
            }
            abi::WIFI_IMPORT if address != 0 && size == FILE as u64 => {
                let Some(key) = self.wifi_profiles.key else {
                    return 50;
                };
                if self.wifi_profiles.loaded {
                    return 170;
                }
                let Ok(blob) = self.read::<[u8; FILE]>(slot, address) else {
                    return 13;
                };
                let Some(profiles) = Profiles::open(key, mac, &blob) else {
                    return 13;
                };
                self.wifi_profiles.profiles = profiles;
                self.wifi_profiles.loaded = true;
                0
            }
            abi::WIFI_EXPORT if address != 0 && size == FILE as u64 => {
                let Some(key) = self.wifi_profiles.key else {
                    return 50;
                };
                let mut random = [0; 32];
                if self.wifi_nonce(&mut random).is_none() {
                    clear(&mut random);
                    return 4319;
                }
                let blob =
                    self.wifi_profiles
                        .profiles
                        .seal(key, mac, random[..12].try_into().unwrap());
                clear(&mut random);
                if self.write(slot, address, &blob).is_err() {
                    13
                } else {
                    0
                }
            }
            abi::WIFI_LEAVE if empty => {
                let result = self.devices.release_wlan(owner);
                if result == 0 && self.gui.shell_count(owner).is_ok() {
                    self.wifi_profiles.reconnect.disconnected();
                }
                result
            }
            abi::WIFI_SCAN if empty => self.wifi_scan(index),
            abi::WIFI_REJOIN | abi::WIFI_FORGET
                if address != 0 && size == size_of::<abi::WlanName>() as u64 =>
            {
                let Ok(name) = self.read::<abi::WlanName>(slot, address) else {
                    return 13;
                };
                let Some(ssid) = name.ssid.get(..usize::from(name.len)) else {
                    return 87;
                };
                if op == abi::WIFI_FORGET {
                    return if self.wifi_profiles.profiles.forget(ssid) {
                        0
                    } else {
                        1168
                    };
                }
                // A manual selection supersedes any queued automatic attempt,
                // even if the new choice fails authentication.
                if self.devices.wlan_owner.is_none()
                    && self.wifi_profiles.profiles.find(ssid).is_some()
                {
                    self.wifi_profiles.reconnect.disconnected();
                }
                self.rejoin(owner, mac, ssid)
            }
            abi::WIFI_AUTO if empty => {
                if self.devices.wlan_owner.is_some()
                    || !self
                        .wifi_profiles
                        .reconnect
                        .consume(self.clock.milliseconds())
                {
                    return 170;
                }
                let result = self.auto_join(index, owner, mac);
                if result != 0 {
                    self.wifi_profiles
                        .reconnect
                        .failed(self.clock.milliseconds(), result);
                }
                result
            }
            abi::WIFI_JOIN | abi::WIFI_REMEMBER
                if record && size == size_of::<abi::WifiJoin>() as u64 =>
            {
                if self.devices.wlan_owner.is_some() {
                    return 170;
                }
                let mut input = Credentials(abi::WifiJoin::EMPTY);
                // SAFETY: padding-free record with only bytes and u32 fields.
                let bytes = unsafe {
                    core::slice::from_raw_parts_mut(
                        (&raw mut input.0).cast::<u8>(),
                        size_of::<abi::WifiJoin>(),
                    )
                };
                if self.capture_user(slot, address, bytes).is_err() {
                    return 13;
                }
                let Some(name) = input.0.ssid.get(..input.0.ssid_len as usize) else {
                    return 87;
                };
                let Some(pass) = input.0.pass.get_mut(..input.0.pass_len as usize) else {
                    return 87;
                };
                if self.gui.shell_count(owner).is_ok() {
                    self.wifi_profiles.reconnect.disconnected();
                }
                let result = self.associate(owner, mac, name, Some(pass), op == abi::WIFI_REMEMBER);
                drop(input);
                result
            }
            _ => 87,
        }
    }

    fn auto_join(&mut self, index: usize, owner: u32, mac: [u8; 6]) -> u32 {
        let profiles = &self.wifi_profiles.profiles;
        if profiles.name(0).is_none() {
            return 1168;
        }
        // The association path itself performs fresh passive discovery.
        // Only an ordered choice between profiles needs a prior scan.
        let selected = if profiles.name(1).is_none() {
            0
        } else {
            let code = self.wifi_scan(index);
            if code != 0 {
                return code;
            }
            let Some(scan) = self.devices.radios[index]
                .as_ref()
                .and_then(|(_, r)| r.scan.as_ref())
            else {
                return 1168;
            };
            let Some(i) = self
                .wifi_profiles
                .reconnect
                .select(&self.wifi_profiles.profiles, scan)
            else {
                return 1168;
            };
            i
        };
        let mut name = [0; 32];
        let ssid = self.wifi_profiles.profiles.name(selected).unwrap();
        let len = ssid.len();
        name[..len].copy_from_slice(ssid);
        self.rejoin(owner, mac, &name[..len])
    }

    fn wifi_scan(&mut self, index: usize) -> u32 {
        let code = self
            .devices
            .wlan_lab_action(abi::WLAN_LAB_LISTEN_2G, None, None);
        if code == 0 && self.devices.wlan.radios[index].firmware != abi::WLAN_FW_SCAN_COMPLETE {
            1117
        } else {
            code
        }
    }
    fn rejoin(&mut self, owner: u32, mac: [u8; 6], name: &[u8]) -> u32 {
        if self.wifi_profiles.profiles.find(name).is_none() {
            return 1168;
        }
        self.associate(owner, mac, name, None, false)
    }

    fn associate(
        &mut self,
        owner: u32,
        mac: [u8; 6],
        name: &[u8],
        pass: Option<&mut [u8]>,
        remember: bool,
    ) -> u32 {
        if self.devices.wlan_owner.is_some() {
            return 170;
        }
        let Some(port) = self.devices.networks.iter().position(Option::is_none) else {
            return 8;
        };
        let mut nonce = [0; 32];
        if self.wifi_nonce(&mut nonce).is_none() {
            clear(&mut nonce);
            return 4319;
        }
        let saved = remember || pass.is_none();
        let material = match pass {
            Some(pass) => {
                let material = Material::from_passphrase(name, pass, &nonce);
                clear(pass);
                material
            }
            None => self.wifi_profiles.profiles.material(name, &nonce),
        };
        clear(&mut nonce);
        let Some(material) = material else { return 87 };
        let candidate = if remember {
            let Some(c) = self.wifi_profiles.profiles.prepare(name, &material) else {
                return 112;
            };
            Some(c)
        } else {
            None
        };
        let mut lookup = abi::WlanLookup {
            len: name.len() as u32,
            ..Default::default()
        };
        lookup.name[..name.len()].copy_from_slice(name);
        let result = self.devices.wlan_lab_action(
            abi::WLAN_LAB_CONNECT_2G,
            Some(&mut lookup),
            Some(material),
        );
        if result != 0 {
            return result;
        }
        match (lookup.flags >> abi::WLAN_AUTH_SHIFT) & 31 {
            abi::WLAN_ASSOC_RETAINED => {
                let network = Network::wireless(mac, self.clock.milliseconds());
                self.devices.networks[port] = Some((None, network));
                self.devices.wlan_owner = Some(owner);
                if let Some(candidate) = candidate {
                    self.wifi_profiles.profiles.commit(candidate);
                    self.wifi_profiles.loaded = true;
                }
                self.wifi_profiles
                    .reconnect
                    .connected(self.clock.milliseconds(), saved.then_some(name));
                0
            }
            // The target starts restricted until discovery finds a peer.
            // No matching beacon is distinct from an observed but unsupported AP.
            abi::WLAN_AUTH_RESTRICTED
                if lookup.channel == 0
                    && lookup.flags & (abi::WLAN_MATCH_REJECTED | abi::WLAN_MATCH_MULTIPLE)
                        == 0 =>
            {
                1168
            }
            abi::WLAN_AUTH_RESTRICTED => 50,
            abi::WLAN_AUTH_NO_BEACON => 1168,
            abi::WLAN_KEY_TIMEOUT | abi::WLAN_NO_FIRST_KEY => 1460,
            _ => 1231,
        }
    }
}
