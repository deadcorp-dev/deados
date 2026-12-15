//! AMD64 BIOS frontend. All real-mode pointers refer to the conventional
//! memory reserved by start.asm. INT 13h uses a separate 60 KiB bounce area.
#![no_std]
#![no_main]
mod menu;

use core::{arch::asm, ptr, slice};
use deados_bootinfo::{Framebuffer, Region};
use deados_deadboot::video::{self, Modes};
use deados_deadboot::{BASE, Handoff, INFO, LARGE, PAGE, Package, Result, bios_range};

const BUFFER: usize = 0x5200;

const HEADER: usize = 0x7c00;
const CARRY: u32 = 1;
const ZERO: u32 = 64;

fn call(service: u32, a: u32, b: u32, c: u32, d: u32) -> [u32; 5] {
    // The gate saves SysV callee-saved registers, switches to its own
    // real-mode stack and returns FLAGS in place of the interrupt number.
    unsafe {
        let regs = 0x5000 as *mut [u32; 5];
        regs.write_volatile([a, b, c, d, service]);
        let gate: unsafe extern "C" fn() = core::mem::transmute(0x8000usize);
        gate();
        regs.read_volatile()
    }
}

fn print(s: &str) {
    for ch in s.bytes() {
        call(0x10, 0xe00 + ch as u32, 7, 0, 0);
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    fail("loader panic")
}
fn fail(message: &str) -> ! {
    call(0x10, 3, 0, 0, 0);
    print("DeadBoot: ");
    print(message);
    loop {
        unsafe { asm!("cli; hlt", options(nomem, nostack)) }
    }
}

fn memory_map(storage: &mut [Region]) -> Result<&[Region]> {
    let mut next = 0;
    let mut n = 0;
    for _ in 0..storage.len() {
        const SMAP: u32 = 0x534d4150;
        let [sig, b, size, _, flags] = call(0x15, 0xe820, next, 20, SMAP);
        if flags & CARRY != 0 && n != 0 {
            return Ok(&storage[..n]);
        }
        if flags & CARRY != 0 || sig != SMAP || size != 20 {
            return Err("E820 failed");
        }
        // The firmware returns a packed, 20-byte ACPI range descriptor.
        let (base, length, kind) = unsafe {
            (
                (BUFFER as *const u64).read(),
                ((BUFFER + 8) as *const u64).read(),
                ((BUFFER + 16) as *const u32).read(),
            )
        };
        base.checked_add(length).ok_or("E820 overflow")?;
        if length > 0 {
            storage[n] = Region { base, length, kind };
            n += 1;
        }
        next = b;
        if next == 0 {
            return Ok(&storage[..n]);
        }
    }
    Err("E820 table too large")
}

fn read_package(map: &[Region], floor: usize) -> Result<&'static [u8]> {
    // Filled by the image builder and the MBR disk entry respectively.
    let [lba, size, device] = unsafe { ((HEADER + 76) as *const [u32; 3]).read() };
    let size = size as usize;
    let factor = device & 255;
    let drive = (device >> 8) & 255;
    if !matches!(factor, 1 | 4) || size < 2 * PAGE || size % PAGE != 0 || lba == 0 {
        return Err("invalid media header");
    }
    let archive = bios_range(map, floor, size)?;
    let mut offset = 0;
    while offset < size {
        let n = (size - offset).min(30 * 2048);
        let count = (n / 2048) as u32 * factor;
        let block = (lba as u64 + (offset / 2048) as u64) * factor as u64;
        // EDD packet, DS:SI = 0000:5100. No transfer crosses 64 KiB.
        unsafe {
            (0x5100 as *mut [u32; 4]).write([
                16 | (count << 16),
                0x20000000,
                block as u32,
                (block >> 32) as u32,
            ]);
        }
        let [_, _, _, _, flags] = call(0x13, 0x4200, 0, 0, drive);
        if flags & CARRY != 0 || unsafe { (0x5102 as *const u16).read() } != count as u16 {
            return Err("BIOS package read failed");
        }
        // E820 verified the destination, disjoint from all low scratch areas.
        unsafe { ptr::copy_nonoverlapping(0x20000 as *const u8, (archive + offset) as *mut u8, n) }
        offset += n;
    }
    Ok(unsafe { slice::from_raw_parts(archive as *const u8, size) })
}

fn rsdp() -> Option<&'static [u8]> {
    let ebda = unsafe { (0x40e as *const u16).read() } as usize * 16;
    fn valid(data: &[u8]) -> bool {
        data.iter().fold(0u8, |n, b| n.wrapping_add(*b)) == 0
    }
    for (start, end) in [(ebda, ebda + 1024), (0xe0000, BASE)] {
        if start < 0x70000 || end > BASE {
            continue;
        }
        for at in (start..=end - 20).step_by(16) {
            // ACPI 1.0 signature scan in EBDA and the read-only BIOS area.
            let p = unsafe { slice::from_raw_parts(at as *const u8, 20) };
            if &p[..8] != b"RSD PTR " || !valid(p) {
                continue;
            }
            if p[15] < 2 {
                return Some(p);
            }
            if at + 36 <= end {
                let p = unsafe { slice::from_raw_parts(at as *const u8, 36) };
                if p[20..24] == 36u32.to_le_bytes() && valid(p) {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn mode_info(id: u16, linear: bool) -> Option<Framebuffer> {
    if call(0x10, 0x4f01, 0, id as u32, 0)[0] as u16 != 0x4f {
        return None;
    }
    let data = unsafe { (BUFFER as *const [u8; 256]).read() };
    let word = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]) as u32;
    let masks = if linear { 54 } else { 31 };
    let rgb = match data[masks..masks + 6] {
        [8, 16, 8, 8, 8, 0] => false,
        [8, 0, 8, 8, 8, 16] => true,
        _ => return None,
    };
    let frame = Framebuffer {
        rgb,
        width: word(18),
        height: word(20),
        address: u32::from_le_bytes(data[40..44].try_into().unwrap()) as u64,
        pitch: word(if linear { 50 } else { 16 }),
    };
    (word(0) & 0x91 == 0x91
        && data[25] == 32
        && data[27] == 6
        && (640..=8192).contains(&frame.width)
        && (480..=8192).contains(&frame.height)
        && frame.pitch >= 4 * frame.width
        && frame.pitch % 4 == 0
        && frame.address >= BASE as u64
        && frame.address % 4 == 0
        && frame.end() <= 1 << 32)
        .then_some(frame)
}

fn display<'a>(
    map: &[Region],
    package: &Package<'a>,
) -> Result<(&'a str, Framebuffer, video::Size)> {
    unsafe {
        (BUFFER as *mut u8).write_bytes(0, 512);
        (BUFFER as *mut [u8; 4]).write(*b"VBE2");
    }
    if call(0x10, 0x4f00, 0, 0, 0)[0] as u16 != 0x4f {
        return Err("VBE missing");
    }
    let linear = unsafe { ((BUFFER + 4) as *const u16).read() >= 0x300 };
    let list = unsafe { ((BUFFER + 14) as *const u32).read_unaligned() } as usize;
    let address = (list >> 16) * 16 + (list & 65535);
    // VBE can return the list inside the controller buffer itself.
    let mut modes = [0xffffu16; 256];
    for (i, id) in modes.iter_mut().enumerate() {
        let at = address + 2 * i;
        if at < 0x500 || at + 2 > BASE {
            return Err("bad VBE mode list");
        }
        *id = unsafe { (at as *const u16).read_unaligned() };
        if *id == 0xffff {
            break;
        }
    }
    // VBE/DDC 4F15h, read the base EDID of controller zero. Read
    // before reusing the BIOS buffer for mode information.
    let panel = if call(0x10, 0x4f15, 1, 0, 0)[0] as u16 == 0x4f {
        video::preferred(&unsafe { (BUFFER as *const [u8; 128]).read() })
    } else {
        None
    };
    let checked = |id| {
        mode_info(id, linear).filter(|frame| {
            !map.iter()
                .any(|r| r.usable() && r.overlaps(frame.address, frame.end()))
        })
    };
    let mut choices = Modes::new();
    for id in modes.into_iter().take_while(|&id| id != 0xffff) {
        if let Some(frame) = checked(id) {
            choices.add(id as u32, (frame.width, frame.height));
        }
    }
    // A successful set must be followed by a matching current VBE mode.
    unsafe {
        menu::choose(
            &choices,
            panel,
            None,
            |mode| {
                if call(0x10, 0x4f02, mode.id | 0x4000, 0, 0)[0] as u16 != 0x4f {
                    return None;
                }
                let [status, active, ..] = call(0x10, 0x4f03, 0, 0, 0);
                if status as u16 != 0x4f || active & 0x3fff != mode.id {
                    return None;
                }
                checked(mode.id as u16).filter(|f| (f.width, f.height) == mode.size)
            },
            "x64 BIOS",
            package,
            key,
            || {
                call(0x15, 0x8600, 0, 0, 50000);
            },
        )
    }
}
fn key() -> Option<menu::Key> {
    if call(0x16, 0x100, 0, 0, 0)[4] & ZERO != 0 {
        return None;
    }
    let code = call(0x16, 0, 0, 0, 0)[0] as u16;
    match (code >> 8, code as u8) {
        (_, 13) => Some(menu::Key::Enter),
        (_, 68 | 100) => Some(menu::Key::Details),
        (_, 76 | 108) => Some(menu::Key::Laptop),
        (_, 87 | 119) => Some(menu::Key::Write),
        (72, _) => Some(menu::Key::Up),
        (80, _) => Some(menu::Key::Down),
        (75, _) => Some(menu::Key::Left),
        (77, _) => Some(menu::Key::Right),
        _ => None,
    }
}

fn boot() -> Result<()> {
    print("DeadOS: loading system files\r\n");
    let mut regions = [Region {
        base: 0,
        length: 0,
        kind: 0,
    }; 256];
    let map = memory_map(&mut regions)?;
    let info_address = bios_range(map, BASE, INFO)?;
    let data = read_package(map, info_address + INFO)?;
    let archive = data.as_ptr() as usize;
    let package = Package::parse(data)?;
    let address = BASE + (archive + data.len() - BASE).next_multiple_of(LARGE);
    let address = bios_range(map, address, package.kernel.size)?;
    // Distinct E820-checked ranges above the low loader workspace.
    let image = unsafe { slice::from_raw_parts_mut(address as *mut u8, package.kernel.size) };
    let launch = package.kernel.load(image, address)?;
    let (command, frame, desktop) = display(map, &package)?;
    let info = unsafe { slice::from_raw_parts_mut(info_address as *mut u8, INFO) };
    let mut handoff = Handoff::new(
        info,
        command,
        frame,
        deados_bootinfo::Firmware::Bios,
        rsdp(),
    )?;
    handoff.desktop(desktop)?;
    package.modules(&mut handoff, archive)?;
    handoff.finish(map.iter().copied())?;
    // The active 4 GiB identity map covers the low entry and root.
    unsafe {
        asm!("jmp rax",in("rax")launch.entry,in("rdi")info_address,in("rsi")launch.root,in("r8")launch.slide,options(noreturn))
    }
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text.start")]
pub extern "C" fn bios_main() -> ! {
    match boot() {
        Err(message) => fail(message),
        Ok(()) => fail("kernel returned"),
    }
}
