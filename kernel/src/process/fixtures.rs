//! Authored PE metadata for host owner tests, not a Windows reference binary.
pub(crate) fn executable() -> [u8; 0x400] {
    let mut bytes = [0; 0x400];
    bytes[..2].copy_from_slice(b"MZ");
    fn u16_at(b: &mut [u8], a: usize, v: u16) {
        b[a..a + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn u32_at(b: &mut [u8], a: usize, v: u32) {
        b[a..a + 4].copy_from_slice(&v.to_le_bytes());
    }
    u32_at(&mut bytes, 0x3c, 0x80);
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    u16_at(&mut bytes, 0x84, 0x8664);
    u16_at(&mut bytes, 0x86, 1);
    u16_at(&mut bytes, 0x94, 240);
    u16_at(&mut bytes, 0x96, 0x22);
    u16_at(&mut bytes, 0x98, 0x20b);
    u32_at(&mut bytes, 0xa8, 0x1000);
    bytes[0xb0..0xb8].copy_from_slice(&0x140000000u64.to_le_bytes());
    u32_at(&mut bytes, 0xb8, 0x1000);
    u32_at(&mut bytes, 0xbc, 0x200);
    u32_at(&mut bytes, 0xd0, 0x2000);
    u32_at(&mut bytes, 0xd4, 0x200);
    u16_at(&mut bytes, 0xdc, 2);
    u32_at(&mut bytes, 0x104, 16);
    bytes[0x188..0x18d].copy_from_slice(b".text");
    u32_at(&mut bytes, 0x190, 0x200);
    u32_at(&mut bytes, 0x194, 0x1000);
    u32_at(&mut bytes, 0x198, 0x200);
    u32_at(&mut bytes, 0x19c, 0x200);
    u32_at(&mut bytes, 0x1ac, 0x60000020);
    bytes[0x200] = 0xc3;
    bytes
}
