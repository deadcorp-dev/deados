//! Selected public KUSER_SHARED_DATA facts for the owned PC profile.
//! The memory/paging owners expose the one backing frame read-only to clients.
pub const ADDRESS: u64 = deados_paging::SYSTEM_DATA;
pub const BYTES: usize = 4096;
pub fn initial(
    version: [u32; 3],
    root: &[u16],
    physical_pages: u64,
    frequency: u64,
    features: &[bool; 64],
    processors: u32,
) -> [u8; BYTES] {
    let mut image = [0u8; BYTES];
    fn word(image: &mut [u8], at: usize, value: u32) {
        image[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    word(&mut image, 4, 1 << 24); // one millisecond per selected tick unit
    let machine = super::NATIVE_MACHINE as u16;
    image[0x2c..0x2e].copy_from_slice(&machine.to_le_bytes());
    image[0x2e..0x30].copy_from_slice(&machine.to_le_bytes());
    for (i, u) in root.iter().take(259).enumerate() {
        image[0x30 + i * 2..0x32 + i * 2].copy_from_slice(&u.to_le_bytes());
    }
    word(&mut image, 0x244, 2 * 1024 * 1024);
    word(&mut image, 0x260, version[2]);
    word(&mut image, 0x264, 1);
    image[0x268] = 1;
    image[0x26a..0x26c].copy_from_slice(&9u16.to_le_bytes());
    word(&mut image, 0x26c, version[0]);
    word(&mut image, 0x270, version[1]);
    for (i, value) in features.iter().enumerate() {
        image[0x274 + i] = u8::from(*value);
    }
    // Expiration is zero: this OS has no evaluation timeout. UTC bias and the
    // single console's session ID are also zero. These are owned OS policies.
    image[0x2d5] = 1; // NX always on in this profile
    word(
        &mut image,
        0x2e8,
        physical_pages.min(u32::MAX as u64) as u32,
    );
    image[0x300..0x308].copy_from_slice(&frequency.to_le_bytes());
    image[0x310..0x318].copy_from_slice(&physical_pages.to_le_bytes());
    word(&mut image, 0x3c0, processors);
    image[0x3c4] = 1;
    // QPC bypass remains disabled; clients use the genuine NT clock API.
    image
}
pub fn system_time(value: u64) -> [u8; 12] {
    let mut out = [0u8; 12];
    out[..8].copy_from_slice(&value.to_le_bytes());
    out[8..].copy_from_slice(&((value >> 32) as u32).to_le_bytes());
    out
}
