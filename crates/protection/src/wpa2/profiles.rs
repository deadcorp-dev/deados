//! WPA2 profiles stay inside the kernel. Store the SSID-specific PMK,
//! never a passphrase or a reusable handshake nonce. The PMK is itself
//! a credential, so authenticate and encrypt the entire ordered set.
use super::{Material, Secret};
use crate::aes::gcm::Key;

pub const LIMIT: usize = 4;
const SLOT: usize = 65;
const BYTES: usize = LIMIT * SLOT;
pub const FILE: usize = 20 + BYTES + 16;
const MAGIC: &[u8; 8] = b"DWIFI001";

pub struct Profiles(Secret<BYTES>);
pub struct Candidate(Secret<SLOT>);

impl Profiles {
    pub const fn empty() -> Self {
        Self(Secret([0; BYTES]))
    }
    pub fn name(&self, index: usize) -> Option<&[u8]> {
        let row = self.0.0.chunks_exact(SLOT).nth(index)?;
        let n = usize::from(row[0]);
        (1..=32).contains(&n).then(|| &row[1..1 + n])
    }
    pub fn find(&self, name: &[u8]) -> Option<usize> {
        (0..LIMIT).find(|&i| self.name(i) == Some(name))
    }
    pub fn prepare(&self, name: &[u8], material: &Material) -> Option<Candidate> {
        if !(1..=32).contains(&name.len())
            || name.iter().all(|&b| b == 0)
            || (self.name(LIMIT - 1).is_some() && self.find(name).is_none())
        {
            return None;
        }
        let mut row = Secret([0; SLOT]);
        row.0[0] = name.len() as u8;
        row.0[1..1 + name.len()].copy_from_slice(name);
        row.0[33..].copy_from_slice(&material.pmk.0);
        Some(Candidate(row))
    }
    /// Only call after a successful WPA2 exchange. Updating a network
    /// promotes it without evicting any other remembered credential.
    pub fn commit(&mut self, candidate: Candidate) {
        let row = &candidate.0.0;
        let name = &row[1..1 + usize::from(row[0])];
        let index = self.find(name).unwrap_or(LIMIT - 1);
        self.0.0.copy_within(..index * SLOT, SLOT);
        self.0.0[..SLOT].copy_from_slice(row);
    }
    pub fn forget(&mut self, name: &[u8]) -> bool {
        let Some(i) = self.find(name) else {
            return false;
        };
        self.0.0.copy_within((i + 1) * SLOT.., i * SLOT);
        crate::clear(&mut self.0.0[BYTES - SLOT..]);
        true
    }
    pub fn material(&self, name: &[u8], nonce: &[u8; 32]) -> Option<Material> {
        let row = self.0.0.chunks_exact(SLOT).nth(self.find(name)?)?;
        Material::new(row[33..].try_into().ok()?, nonce)
    }
    pub fn seal(&self, key: &[u8; 16], mac: [u8; 6], iv: &[u8; 12]) -> [u8; FILE] {
        let mut output = [0; FILE];
        output[..8].copy_from_slice(MAGIC);
        output[8..20].copy_from_slice(iv);
        let mut body = Secret(self.0.0);
        let mut tag = [0; 16];
        assert!(Key::new(key).record(iv, &aad(mac), &mut body.0, &mut tag, false));
        output[20..20 + BYTES].copy_from_slice(&body.0);
        output[20 + BYTES..].copy_from_slice(&tag);
        output
    }
    pub fn open(key: &[u8; 16], mac: [u8; 6], file: &[u8; FILE]) -> Option<Self> {
        if &file[..8] != MAGIC {
            return None;
        }
        let mut profiles = Self::empty();
        profiles.0.0.copy_from_slice(&file[20..20 + BYTES]);
        let iv = file[8..20].try_into().ok()?;
        let mut tag = file[20 + BYTES..].try_into().ok()?;
        if !Key::new(key).record(iv, &aad(mac), &mut profiles.0.0, &mut tag, true) {
            return None;
        }
        let mut end = false;
        for (i, row) in profiles.0.0.chunks_exact(SLOT).enumerate() {
            if row == [0; SLOT] {
                end = true;
                continue;
            }
            let name = profiles.name(i)?;
            if end
                || name.iter().all(|&b| b == 0)
                || profiles.find(name) != Some(i)
                || row[1 + name.len()..33].iter().any(|&b| b != 0)
                || row[33..] == [0; 32]
            {
                return None;
            }
        }
        Some(profiles)
    }
}
fn aad(mac: [u8; 6]) -> [u8; 14] {
    let mut a = [0; 14];
    a[..8].copy_from_slice(MAGIC);
    a[8..].copy_from_slice(&mac);
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encrypted_restart_fresh_nonce_and_rejection() {
        let mut profiles = Profiles::empty();
        let name = b"Home\0Lab";
        let original = Material::from_passphrase(name, b"example-test", &[1; 32]).unwrap();
        let candidate = profiles.prepare(name, &original).unwrap();
        assert_eq!(profiles.name(0), None);
        profiles.commit(candidate);
        let file = profiles.seal(&[1; 16], [2; 6], &[3; 12]);
        assert!(!file.windows(name.len()).any(|s| s == name));
        assert!(!file.windows(32).any(|s| s == original.pmk.0));
        let loaded = Profiles::open(&[1; 16], [2; 6], &file).unwrap();
        let next = loaded.material(name, &[7; 32]).unwrap();
        assert!(next.pmk.0 == original.pmk.0 && next.nonce.0 == [7; 32]);
        assert!(loaded.material(name, &[0; 32]).is_none());
        assert!(loaded.material(b"Home", &[7; 32]).is_none());
        assert!(Profiles::open(&[2; 16], [2; 6], &file).is_none());
        assert!(Profiles::open(&[1; 16], [3; 6], &file).is_none());
        for i in [0, 8, 20, FILE - 1] {
            let mut bad = file;
            bad[i] ^= 1;
            assert!(Profiles::open(&[1; 16], [2; 6], &bad).is_none());
        }
    }
    #[test]
    fn full_update_failed_attempt_and_forget() {
        let mut profiles = Profiles::empty();
        let m = Material::new(&[1; 32], &[2; 32]).unwrap();
        for n in 1..=4 {
            let c = profiles.prepare(&[n], &m).unwrap();
            profiles.commit(c);
        }
        assert!(profiles.prepare(&[5], &m).is_none());
        let replacement = Material::new(&[7; 32], &[8; 32]).unwrap();
        drop(profiles.prepare(&[2], &replacement).unwrap());
        assert!(profiles.material(&[2], &[1; 32]).unwrap().pmk.0 == [1; 32]);
        let c = profiles.prepare(&[2], &replacement).unwrap();
        profiles.commit(c);
        assert_eq!(profiles.find(&[2]), Some(0));
        assert!(profiles.material(&[2], &[1; 32]).unwrap().pmk.0 == [7; 32]);
        assert!(profiles.forget(&[2]));
        assert!(!profiles.forget(&[2]));
        let file = profiles.seal(&[1; 16], [2; 6], &[3; 12]);
        let loaded = Profiles::open(&[1; 16], [2; 6], &file).unwrap();
        assert!(loaded.find(&[2]).is_none());
        assert_eq!(loaded.find(&[1]), Some(2));
        assert_eq!(loaded.name(3), None);
    }
}
