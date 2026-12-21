//! Explicit private lab boots only. All calls run on the stopped desktop.
use super::World;
use deados_abi as abi;
use deados_protection::{clear, drbg::Generator, hmac};

impl World {
    /// Provisioned separately on a trusted lab volume. The immutable ISO
    /// never carries the RNG seed. Commit the successor before using the
    /// current generation, including on warm resets.
    pub(super) fn lab_generator(&mut self) -> Option<Generator> {
        const NAME: &str = r"\Device\BootVolume\Volumes\D\LAB.SEED";
        const PATH: [u16; NAME.len()] = abi::ascii_wide(NAME);
        // A read-only system or boot disk may already occupy D:. Refuse
        // ambiguous media rather than picking a secret by enumeration order.
        let mut path = PATH;
        let mut found = None;
        for offset in 0..deados_kernel::io::foreign::VOLUME_SLOTS {
            path[r"\Device\BootVolume\Volumes\".len()] = u16::from(b'D') + offset as u16;
            if let Ok(node) = self.files.lookup(None, &path, true) {
                if found.replace(node).is_some() {
                    return None;
                }
            }
        }
        let node = found?;
        let info = self.files.info(node).ok()?;
        if !info.writable
            || !self.files.persistent(node).ok()?
            || info.links != 1
            || info.sections != 0
            || info.descriptions != 0
            || info.images != 0
        {
            return None;
        }
        let disk = self.storage.as_mut()?;
        let mut data = [0; 88];
        disk.copy_published(self.files, node, &mut data).ok()?;
        let result = (|| {
            if &data[..8] != b"DLSEED01"
                || data[8..56] == [0; 48]
                || data[56..] != hmac(&data[8..56], &[&data[..8]])
            {
                return None;
            }
            // Independent continuation state. A later disclosure of the disk
            // seed must not reproduce this session's generator.
            let mut rng = Generator::new(data[8..56].try_into().ok()?);
            data[8..40].copy_from_slice(&rng.generate()?);
            data[40..56].copy_from_slice(&rng.generate()?[..16]);
            let check = hmac(&data[8..56], &[&data[..8]]);
            data[56..].copy_from_slice(&check);
            disk.scratch[..data.len()].copy_from_slice(&data);
            disk.commit_range(
                self.files,
                &mut self.memory,
                node,
                data.len(),
                info.basic,
                0,
                data.len(),
                &|_, _| false,
            )
            .ok()?;
            self.files
                .publish_persistent(node, data.len(), info.basic)
                .ok()?;
            disk.store.get_mut().flush_id(node.identifier()).ok()?;
            Some(rng)
        })();
        clear(&mut data);
        result
    }

    pub(crate) fn lab_handshake(&mut self, slot: usize, address: u64, action: u32) -> u32 {
        if !self.development {
            return 50;
        }
        let mut input = abi::WlanHandshake::default();
        // SAFETY: this asserted padding-free record contains only integers
        // and byte arrays. Capture directly into the short-lived input.
        let bytes = unsafe {
            core::slice::from_raw_parts_mut(
                (&raw mut input).cast::<u8>(),
                size_of::<abi::WlanHandshake>(),
            )
        };
        if self.capture_user(slot, address, bytes).is_err() {
            clear(bytes);
            return 13;
        }
        let material = deados_protection::wpa2::Material::new(&input.pmk, &input.nonce);
        clear(&mut input.pmk);
        clear(&mut input.nonce);
        let mut output = abi::WlanHandshake::default();
        let n = input.lookup.len as usize;
        if (1..=32).contains(&n) {
            output.lookup.len = input.lookup.len;
            output.lookup.name[..n].copy_from_slice(&input.lookup.name[..n]);
        }
        // Validate write access and remove input material before radio I/O.
        if self.write(slot, address, &output).is_err() {
            return 13;
        }
        if material.is_none() || output.lookup.len == 0 {
            return 87;
        }
        let code = self
            .devices
            .wlan_lab_action(action, Some(&mut output.lookup), material);
        let retained = code == 0
            && action == abi::WLAN_LAB_CONNECT_2G
            && (output.lookup.flags >> abi::WLAN_AUTH_SHIFT) & 31 == abi::WLAN_ASSOC_RETAINED;
        if retained {
            self.devices.wlan_owner = Some(self.pids[slot]);
        }
        if code == 0 && self.write(slot, address, &output).is_err() {
            if retained && self.devices.release_wlan(self.pids[slot]) != 0 {
                return 31;
            }
            13
        } else {
            code
        }
    }

    pub(crate) fn lab_dhcp(&mut self, slot: usize, address: u64) -> u32 {
        if !self.development || self.devices.wlan_lab.v3.v2.v1.slot == 0 {
            return 50;
        }
        let Some(pid) = self.devices.wlan_owner else {
            return 1167;
        };
        if self.pids[slot] != pid {
            return 5;
        }
        let fresh = self.devices.wlan_ip.is_none();
        let index = self.devices.wlan_lab.v3.v2.v1.slot as usize - 1;
        let mac = self.devices.wlan.radios[index].mac;
        let now = self.clock.milliseconds();
        let status = self
            .devices
            .wlan_ip
            .get_or_insert_with(|| deados_kernel::drivers::wlan::ipv4::Interface::new(mac, now))
            .report();
        if self.write(slot, address, &status).is_err() {
            // No pump can run during the service. Only undo our own start.
            if fresh {
                self.devices.wlan_ip = None;
            }
            return 13;
        }
        0
    }

    pub(crate) fn lab_link(&mut self, slot: usize, address: u64) -> u32 {
        if !self.development || self.devices.wlan_lab.v3.v2.v1.slot == 0 {
            return 50;
        }
        if address == 0 {
            return self.devices.release_wlan(self.pids[slot]);
        }
        let status = self.devices.wlan_link;
        if self.write(slot, address, &status).is_err() {
            13
        } else {
            0
        }
    }

    pub(crate) fn lab_read(
        &mut self,
        slot: usize,
        op: u64,
        cursor: u64,
        address: u64,
        size: u64,
    ) -> Option<u64> {
        // The existing random provider can draw from a TPM-seeded
        // generator. All other lab operations and disk seeds stay private.
        if !self.development && !(op == abi::LAB_RANDOM && self.devices.wifi_enabled && self.generator.is_some()) {
            return None;
        }
        match op {
            abi::LAB_RANDOM if (1..=32).contains(&size) && cursor == 0 => {
                // Removable storage may finish mounting after desktop startup.
                if self.development && self.generator.is_none() && core::arch::x86_64::__cpuid(1).ecx & (1 << 30) == 0 {
                    self.generator = self.lab_generator();
                }
                let mut bytes = self.generator.as_mut()?.generate()?;
                let result = self.copy_to_user(slot, address, &bytes[..size as usize]);
                clear(&mut bytes);
                result.ok().map(|_| size)
            }
            abi::LAB_LOG if (9..=4096).contains(&size) => {
                let mut buf = [0; 4096];
                let (start, n) =
                    crate::drivers::serial::read_log(cursor, &mut buf[8..size as usize])?;
                buf[..8].copy_from_slice(&start.to_le_bytes());
                self.copy_to_user(slot, address, &buf[..8 + n]).ok()?;
                Some((8 + n) as u64)
            }
            abi::LAB_RENDER_SCENE => self.render_scene(slot, cursor, address, size),
            abi::LAB_DISPLAY_COPY
                if cursor < 4 && size == size_of::<abi::LabDisplayCopy>() as u64 =>
            {
                self.prepare_user_write(slot, address, size).ok()?;
                let result = self.display.lab_copy(cursor, self.clock.frequency())?;
                self.write(slot, address, &result).ok()?;
                Some(size)
            }
            abi::LAB_SCREEN if cursor == 0 => {
                let (w, h) = self.display.dimensions();
                let dims = u64::from(w) | (u64::from(h) << 32);
                if address == 0 && size == 0 {
                    return Some(dims);
                }
                self.restore_scanout();
                let bytes = self.display.lab_frame()?.len() as u64;
                if bytes != size {
                    return None;
                }
                // All user threads are stopped, including the compositor.
                // Prepare the destination before borrowing the entire frame.
                self.prepare_user_write(slot, address, bytes).ok()?;
                crate::arch::physical::write_user(
                    self.task(slot).space.as_ref()?,
                    address,
                    self.display.lab_frame()?,
                )
                .ok()?;
                Some(dims)
            }
            _ => None,
        }
    }
}
