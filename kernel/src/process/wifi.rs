//! The desktop explicitly requests a scan or one WPA2-Personal association.
//! The calling process owns the retained link until exit or disconnect.
use super::World;
use crate::io::Network;
use deados_abi as abi;
use deados_protection::{clear, wpa2::Material};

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
        let radio = &self.devices.wlan.radios[index as usize];
        let mac = radio.mac;
        let owner = self.pids[slot];
        let record = address != 0 && address & 3 == 0;
        match op {
            abi::WIFI_STATUS if record && size == size_of::<abi::WlanLink>() as u64 => {
                let status = self.devices.wlan_link;
                if self.write(slot, address, &status).is_err() {
                    13
                } else {
                    0
                }
            }
            abi::WIFI_LEAVE if address == 0 && size == 0 => self.devices.release_wlan(owner),
            abi::WIFI_SCAN if address == 0 && size == 0 => {
                let result = self
                    .devices
                    .wlan_lab_action(abi::WLAN_LAB_LISTEN_2G, None, None);
                if result == 0
                    && self.devices.wlan.radios[index as usize].firmware
                        != abi::WLAN_FW_SCAN_COMPLETE
                {
                    return 1117;
                }
                result
            }
            abi::WIFI_JOIN if record && size == size_of::<abi::WifiJoin>() as u64 => {
                if self.devices.wlan_owner.is_some() {
                    return 170;
                }
                let Some(port) = self.devices.networks.iter().position(Option::is_none) else {
                    return 8;
                };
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
                let Some(pass) = input.0.pass.get(..input.0.pass_len as usize) else {
                    return 87;
                };
                let mut nonce = [0; 32];
                if self.wifi_nonce(&mut nonce).is_none() {
                    clear(&mut nonce);
                    return 4319;
                }
                let material = Material::from_passphrase(name, pass, &nonce);
                clear(&mut nonce);
                let Some(material) = material else { return 87 };
                let mut lookup = abi::WlanLookup {
                    name: input.0.ssid,
                    len: input.0.ssid_len,
                    ..Default::default()
                };
                drop(input);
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
                        0
                    }
                    abi::WLAN_AUTH_RESTRICTED => 50,
                    abi::WLAN_AUTH_NO_BEACON => 1168,
                    abi::WLAN_KEY_TIMEOUT | abi::WLAN_NO_FIRST_KEY => 1460,
                    _ => 1231,
                }
            }
            _ => 87,
        }
    }
}
