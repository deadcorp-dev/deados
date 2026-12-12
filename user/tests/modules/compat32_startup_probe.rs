//! Same freestanding PE32 startup contract probe on NT 10 and DeadOS.
//! No Win32 imports; read the selected public/compatible startup fields.
#![no_std]
#![no_main]
use core::arch::asm;

#[cfg(large_image)]
static DATA: [u8; 1536 * 1024] = [0x7b; 1536 * 1024];

unsafe fn fs_word<const OFFSET: u32>() -> u32 {
    let value: u32;
    unsafe {
        asm!("mov {value:e}, fs:[{offset}]", value = out(reg) value,
             offset = const OFFSET, options(nostack, readonly, preserves_flags));
    }
    value
}

unsafe fn last_error(value: u32) {
    unsafe {
        asm!("mov fs:[0x34], {value:e}", value = in(reg) value, options(nostack, preserves_flags));
    }
}

unsafe fn word(base: u32, offset: u32) -> u32 {
    unsafe { ((base + offset) as *const u32).read_volatile() }
}

unsafe fn unicode(base: u32, offset: u32) -> Option<&'static [u16]> {
    let lengths = unsafe { word(base, offset) };
    let length = lengths & 0xffff;
    let capacity = lengths >> 16;
    let buffer = unsafe { word(base, offset + 4) };
    if length & 1 != 0
        || length > 65532
        || capacity < length + 2
        || buffer == 0
        || buffer & 1 != 0
        || buffer.checked_add(length + 2).is_none()
    {
        return None;
    }
    let text =
        unsafe { core::slice::from_raw_parts(buffer as *const u16, (length / 2) as usize + 1) };
    (text.last() == Some(&0)).then_some(&text[..text.len() - 1])
}

fn ascii_equal(text: &[u16], ascii: &[u8]) -> bool {
    text.len() == ascii.len()
        && text
            .iter()
            .zip(ascii)
            .all(|(&unit, &byte)| unit <= 127 && (unit as u8).eq_ignore_ascii_case(&byte))
}
fn contains(text: &[u16], ascii: &[u8]) -> bool {
    text.windows(ascii.len())
        .any(|part| ascii_equal(part, ascii))
}

unsafe fn environment(params: u32) -> Option<u32> {
    let address = unsafe { word(params, 0x48) };
    let bytes = unsafe { word(params, 0x290) };
    if address == 0
        || address & 1 != 0
        || !(4..=65536).contains(&bytes)
        || bytes & 1 != 0
        || address.checked_add(bytes).is_none()
    {
        return None;
    }
    let text = unsafe { core::slice::from_raw_parts(address as *const u16, bytes as usize / 2) };
    let end = text.windows(2).position(|pair| pair == [0, 0])?;
    let mut marker = false;
    let mut expected_build = None;
    let prefix = b"DEADOS_COMPAT32_BUILD=";
    for entry in text[..end].split(|&unit| unit == 0) {
        marker |= ascii_equal(entry, b"DEADOS_COMPAT32=probe");
        if let Some((name, digits)) = entry.split_at_checked(prefix.len()) {
            if ascii_equal(name, prefix) && !digits.is_empty() {
                let mut number = 0u32;
                for &digit in digits {
                    if !(48..=57).contains(&digit) {
                        return None;
                    }
                    number = number.checked_mul(10)?.checked_add(u32::from(digit - 48))?;
                }
                expected_build = Some(number);
            }
        }
    }
    if marker { expected_build } else { None }
}

// Failure bits identify individual checks. Success 42 preserves the existing
// boot probe contract; a failure returns 0x10000000 | failed-bit-mask.
#[unsafe(no_mangle)]
pub extern "C" fn start() -> u32 {
    let mut failed = 0u32;
    let mut check = |bit: u32, pass: bool| {
        if !pass {
            failed |= 1u32 << bit;
        }
    };
    #[cfg(large_image)]
    check(
        0,
        [0, DATA.len() / 2, DATA.len() - 1]
            .into_iter()
            .all(|index| unsafe { DATA.as_ptr().add(index).read_volatile() } == 0x7b),
    );
    unsafe {
        let teb = fs_word::<0x18>();
        let peb = fs_word::<0x30>();
        if teb == 0 || peb == 0 {
            return 0x1000_0002;
        }
        check(1, word(teb, 0x18) == teb && word(teb, 0x30) == peb);
        let esp: u32;
        asm!("mov {value:e}, esp", value = out(reg) esp, options(nomem, nostack, preserves_flags));
        let top = fs_word::<4>();
        let limit = fs_word::<8>();
        check(2, limit <= esp && esp < top && word(teb, 0xe0c) <= limit);
        check(3, fs_word::<0x20>() != 0 && fs_word::<0x24>() != 0);
        let old = fs_word::<0x34>();
        last_error(0x1357_2468);
        check(
            4,
            fs_word::<0x34>() == 0x1357_2468 && word(teb, 0x34) == 0x1357_2468,
        );
        last_error(old);
        check(5, fs_word::<0x34>() == old);
        let image = word(peb, 8);
        let address = start as *const () as usize as u32;
        check(
            6,
            image != 0 && image <= address && word(image, 0) & 0xffff == 0x5a4d,
        );
        check(
            7,
            word(peb, 0x64) > 0
                && word(peb, 0xa4) == 10
                && word(peb, 0xa8) == 0
                && word(peb, 0xb0) == 2,
        );
        let params = word(peb, 0x10);
        if params == 0 {
            return 0x1000_0100 | failed;
        }
        check(
            8,
            word(params, 8) & 1 != 0 && word(params, 0) >= word(params, 4),
        );
        check(
            9,
            unicode(params, 0x24).is_some_and(|text| text.last() == Some(&92)),
        );
        check(
            10,
            unicode(params, 0x38).is_some_and(|text| {
                text.get(
                    text.len()
                        .saturating_sub(b"compat32-startup-probe.exe".len())..,
                )
                .is_some_and(|tail| ascii_equal(tail, b"compat32-startup-probe.exe"))
            }),
        );
        check(
            11,
            unicode(params, 0x40).is_some_and(|text| {
                contains(text, b"compat32-startup-probe.exe")
                    && contains(text, b"-compat32-startup")
            }),
        );
        let expected_build = environment(params);
        check(12, expected_build.is_some());
        check(13, expected_build == Some(word(peb, 0xac) & 0xffff));
        #[cfg(fixed_image)]
        check(14, image == 0x0040_0000);
    }
    if failed == 0 {
        42
    } else {
        0x1000_0000 | failed
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop()
    }
}
