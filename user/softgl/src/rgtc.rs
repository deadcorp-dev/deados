//! OpenGL RGTC1/RGTC2 and Direct3D BC4/BC5 share the block layout.
//! Store each decoded pair in one word for both the CPU samplers and
//! the retained frame path. Red is always the low halfword.
const MAX16: u32 = u16::MAX as u32;

// D3D11.3 section 19.5.9 requires UNORM16 precision through filtering.
// Expand each endpoint exactly before interpolating. Each decoded word
// holds the red code in its low half and zero in its green half.
pub fn bc4(bytes: [u8; 8]) -> [u32; 16] {
    let a = u32::from(bytes[0]) * 257;
    let b = u32::from(bytes[1]) * 257;
    let mut table = [a, b, 0, 0, 0, 0, 0, MAX16];
    let d = if a > b { 7 } else { 5 };
    for i in 1..d {
        table[1 + i as usize] = ((d - i) * a + i * b + d / 2) / d;
    }
    select_bc4(bytes, table)
}

fn select_bc4(bytes: [u8; 8], table: [u32; 8]) -> [u32; 16] {
    let indices = u64::from_le_bytes(bytes) >> 16;
    core::array::from_fn(|i| table[((indices >> (3 * i)) & 7) as usize])
}

// Signed BC endpoints have denominator 127. Both interpolation divisors
// (5 and 7) divide 35, so each exact numerator fits in a signed halfword.
const BC_SCALE: i32 = 35;
const BC_ONE: i32 = 127 * BC_SCALE;

pub fn bc4_snorm(bytes: [u8; 8]) -> [u32; 16] {
    let x = bytes[0] as i8;
    let y = bytes[1] as i8;
    // Compare the signed codes before mapping both -128 and -127 to -1.
    let d = if x > y { 7 } else { 5 };
    let a = i32::from(x.max(-127)) * BC_SCALE;
    let b = i32::from(y.max(-127)) * BC_SCALE;
    let mut table = [a, b, 0, 0, 0, 0, -BC_ONE, BC_ONE];
    for i in 1..d {
        table[1 + i as usize] = ((d - i) * a + i * b) / d;
    }
    select_bc4(bytes, table.map(|n| n as u16 as u32))
}

pub fn unpack_bc_snorm(pixel: u32) -> [f32; 4] {
    let component = |n: u32| f32::from(n as i16) / BC_ONE as f32;
    [component(pixel), component(pixel >> 16), 0., 1.]
}

// BC5 stores two independent BC4 blocks, red first. Keep both 16-bit
// codes in one word so decoded mip offsets stay identical to BC4.
pub fn bc5(bytes: [u8; 16], decode: impl Fn([u8; 8]) -> [u32; 16]) -> [u32; 16] {
    let (channels, _) = bytes.as_chunks::<8>();
    let red = decode(channels[0]);
    let green = decode(channels[1]);
    core::array::from_fn(|i| red[i] | (green[i] << 16))
}

pub fn unpack_rg16(pixel: u32) -> [f32; 4] {
    [
        (pixel & MAX16) as f32 / MAX16 as f32,
        (pixel >> 16) as f32 / MAX16 as f32,
        0.,
        1.,
    ]
}

/// Signed 8-bit endpoints do not round-trip through SNORM16.
/// Convert the exact palette numerators to two floating-point words
/// before handing them to the device sampler.
pub fn signed_words(pixel: u32) -> [[u8; 4]; 2] {
    let [r, g, _, _] = unpack_bc_snorm(pixel);
    [r.to_le_bytes(), g.to_le_bytes()]
}
