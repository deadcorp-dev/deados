//! Native AMD64 UEFI frontend for DeadBoot.
#![no_std]
#![no_main]

mod efi;
mod menu;
use core::{
    arch::{asm, x86_64::__cpuid},
    ptr::{null, null_mut},
    slice,
};
use deados_bootinfo::{Framebuffer, Region};
use deados_deadboot::video::{self, Modes};
use deados_deadboot::{BASE, Handoff, INFO, LARGE, Launch, PAGE, Package, Result, package_size};
use efi::*;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    halt()
}
fn halt() -> ! {
    loop {
        unsafe { asm!("cli; hlt", options(nomem, nostack)) }
    }
}

struct Pages<'a> {
    services: &'a Services,
    address: usize,
    size: usize,
}
impl<'a> Pages<'a> {
    fn new(services: &'a Services, size: usize, kind: u32) -> Result<Self> {
        if size == 0 || size % PAGE != 0 {
            return Err("invalid allocation");
        }
        let mut address = 0xffff_ffff;
        // The physical window and retained module descriptors currently end at 4 GiB.
        if unsafe { (services.allocate)(MAX_ADDRESS, kind, size / PAGE, &mut address) } != 0 {
            return Err("not enough contiguous RAM below 4 GiB");
        }
        let pages = Self {
            services,
            address: address as usize,
            size,
        };
        if address < BASE as u64
            || address % PAGE as u64 != 0
            || address
                .checked_add(size as u64)
                .is_none_or(|end| end > 1 << 32)
        {
            return Err("bad firmware allocation");
        }
        Ok(pages)
    }
    fn data(&self) -> &[u8] {
        // Only used after the archive has been read in full.
        unsafe { slice::from_raw_parts(self.address as *const u8, self.size) }
    }
    fn bytes(&mut self) -> &mut [u8] {
        // Exclusive, page-aligned firmware allocation, identity mapped until exit.
        unsafe {
            let p = self.address as *mut u8;
            p.write_bytes(0, self.size);
            slice::from_raw_parts_mut(p, self.size)
        }
    }
}
impl Drop for Pages<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.services.free)(self.address as u64, self.size / PAGE);
        }
    }
}
struct Open(*mut File);
impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            ((*self.0).close)(self.0);
        }
    }
}
impl Open {
    fn read(&self, mut buf: &mut [u8]) -> Result<()> {
        while !buf.is_empty() {
            let mut size = buf.len().min(1024 * 1024);
            let status = unsafe { ((*self.0).read)(self.0, &mut size, buf.as_mut_ptr()) };
            if status != 0 || size == 0 || size > buf.len() {
                return Err("short read from DEADOS.BIN");
            }
            buf = &mut buf[size..];
        }
        Ok(())
    }
}

struct Firmware<'a> {
    image: Handle,
    st: &'a System,
    bs: &'a Services,
}
impl<'a> Firmware<'a> {
    fn print(&self, s: &str) {
        let con = self.st.output;
        if con.is_null() {
            return;
        }
        let mut text = [0u16; 160];
        for (c, dst) in s.encode_utf16().zip(&mut text[..159]) {
            *dst = c;
        }
        unsafe {
            ((*con).print)(con, text.as_ptr());
        }
    }
    fn key(&self) -> Option<menu::Key> {
        let input = self.st.input;
        if input.is_null() {
            return None;
        }
        let mut key = Key { scan: 0, ch: 0 };
        if unsafe { ((*input).read)(input, &mut key) } != 0 {
            return None;
        }
        match (key.scan, key.ch) {
            (_, 13) => Some(menu::Key::Enter),
            (_, 68 | 100) => Some(menu::Key::Details),
            (_, 76 | 108) => Some(menu::Key::Laptop),
            (_, 87 | 119) => Some(menu::Key::Write),
            (1, _) => Some(menu::Key::Up),
            (2, _) => Some(menu::Key::Down),
            (3, _) => Some(menu::Key::Right),
            (4, _) => Some(menu::Key::Left),
            _ => None,
        }
    }
    fn package(&self) -> Result<Pages<'a>> {
        // Protocol pointers and file handles are firmware-owned until close.
        unsafe {
            let mut image = null_mut();
            if (self.bs.handle)(self.image, &IMAGE, &mut image) != 0 || image.is_null() {
                return Err("missing Loaded Image protocol");
            }
            let device = (*image.cast::<LoadedImage>()).device;
            let mut fs = null_mut();
            if (self.bs.handle)(device, &FS, &mut fs) != 0 || fs.is_null() {
                return Err("no boot filesystem");
            }
            let fs = fs.cast::<FileSystem>();
            let mut root = null_mut();
            if ((*fs).root)(fs, &mut root) != 0 || root.is_null() {
                return Err("cannot open volume");
            }
            let root = Open(root);
            let name = b"\\DEADOS.BIN\0".map(u16::from);
            let mut file = null_mut();
            if ((*root.0).open)(root.0, &mut file, name.as_ptr(), 1, 0) != 0 || file.is_null() {
                return Err("cannot open DEADOS.BIN");
            }
            let file = Open(file);
            let mut header = [0u8; 24];
            file.read(&mut header)?;
            let mut allocation = Pages::new(self.bs, package_size(&header)?, LOADER_DATA)?;
            let data = allocation.bytes();
            data[..24].copy_from_slice(&header);
            file.read(&mut data[24..])?;
            Ok(allocation)
        }
    }
    fn panel(&self) -> Option<video::Size> {
        // EDID Active describes the connected display, including overrides.
        // On console splitters only use an unambiguous single output.
        unsafe {
            let mut active = null_mut();
            if (self.bs.handle)(self.st.out_handle, &EDID_ACTIVE, &mut active) != 0 {
                let mut handles: [Handle; 1] = [null_mut()];
                let mut bytes = size_of_val(&handles);
                if (self.bs.locate_handle)(
                    2,
                    &EDID_ACTIVE,
                    null_mut(),
                    &mut bytes,
                    handles.as_mut_ptr(),
                ) != 0
                    || bytes != size_of_val(&handles)
                    || (self.bs.handle)(handles[0], &EDID_ACTIVE, &mut active) != 0
                {
                    return None;
                }
            }
            let edid = active.cast::<Edid>().as_ref()?;
            if edid.size < 128 || edid.data.is_null() {
                return None;
            }
            video::preferred(slice::from_raw_parts(edid.data, 128))
        }
    }

    fn display<'b>(&self, package: &Package<'b>) -> Result<(&'b str, Framebuffer, video::Size)> {
        unsafe {
            let mut gop = null_mut();
            if (self.bs.handle)(self.st.out_handle, &GOP, &mut gop) != 0 {
                gop = null_mut();
                if (self.bs.locate)(&GOP, null_mut(), &mut gop) != 0 {
                    return Err("no graphics output protocol");
                }
            }
            let g = gop.cast::<Graphics>();
            if g.is_null() || (*g).mode.is_null() {
                return Err("missing graphics mode");
            }
            let mut modes = Modes::new();
            let mut current = None;
            let panel = self.panel();
            for index in 0..(*(*g).mode).count.min(1024) {
                let mut n = 0;
                let mut info = null_mut();
                if ((*g).query)(g, index, &mut n, &mut info) != 0 || info.is_null() {
                    continue;
                }
                let mode = (n >= size_of::<ModeInfo>()).then(|| *info);
                (self.bs.free_pool)(info.cast());
                if let Some(m) = mode.filter(compatible) {
                    let size = (m.width, m.height);
                    modes.add(index, size);
                    if (*(*g).mode).index == index {
                        current = Some(size)
                    }
                }
            }
            menu::choose(
                &modes,
                panel,
                current,
                |choice| {
                    if (*g).mode.is_null() {
                        return None;
                    }
                    if (*(*g).mode).index != choice.id && ((*g).set)(g, choice.id) != 0 {
                        return None;
                    }
                    // SetMode may replace both mode information and aperture.
                    let mode = (*g).mode.as_ref()?;
                    if mode.index != choice.id || mode.size < size_of::<ModeInfo>() {
                        return None;
                    }
                    let info = mode.info.as_ref()?;
                    if !compatible(info) || (info.width, info.height) != choice.size {
                        return None;
                    }
                    let frame = Framebuffer {
                        address: mode.base,
                        pitch: info.stride * 4,
                        width: info.width,
                        height: info.height,
                        rgb: info.format == 0 || (info.format == 2 && info.masks[0] == 0xff),
                    };
                    (frame.valid_extent() && frame.bytes() <= mode.bytes as u64).then_some(frame)
                },
                "x64 UEFI",
                package,
                || self.key(),
                || {
                    (self.bs.stall)(50_000);
                },
            )
        }
    }
    fn rsdp(&self) -> Option<&'a [u8]> {
        // UEFI configuration table pointers stay valid through ExitBootServices.
        if self.st.tables.is_null() || self.st.count > 4096 {
            return None;
        }
        let tables = unsafe { slice::from_raw_parts(self.st.tables, self.st.count) };
        for (guid, size) in [(ACPI2, 36), (ACPI1, 20)] {
            if let Some(t) = tables
                .iter()
                .find(|t| t.guid == guid && !t.address.is_null())
            {
                return Some(unsafe { slice::from_raw_parts(t.address, size) });
            }
        }
        None
    }
    fn boot(&self) -> Result<()> {
        let cr4: usize;
        unsafe { asm!("mov {}, cr4",out(reg) cr4,options(nostack,nomem)) }
        if cr4 & (1 << 12) != 0
            || __cpuid(0x80000000).eax < 0x80000001
            || __cpuid(0x80000001).edx & (1 << 20) == 0
        {
            return Err("requires four-level paging and NX");
        }
        unsafe {
            (self.bs.watchdog)(0, 0, 0, null());
        }
        self.print("DeadOS: loading system files\r\n");
        let archive = self.package()?;
        let base = archive.address;
        let package = Package::parse(archive.data())?;
        let mut image = Pages::new(self.bs, package.kernel.size + LARGE, LOADER_CODE)?;
        let address = (image.address - BASE).next_multiple_of(LARGE) + BASE;
        let offset = address - image.address;
        let launch = package.kernel.load(&mut image.bytes()[offset..], address)?;
        let mut info = Pages::new(self.bs, INFO, LOADER_DATA)?;
        let info_address = info.address;
        let (command, frame, desktop) = self.display(&package)?;
        let mut handoff = Handoff::new(
            info.bytes(),
            command,
            frame,
            deados_bootinfo::Firmware::Uefi,
            self.rsdp(),
        )?;
        handoff.desktop(desktop)?;
        package.modules(&mut handoff, base)?;
        let mut storage = Pages::new(self.bs, 256 * 1024, LOADER_DATA)?;
        let map = storage.bytes();
        let mut attempted = false;
        for _ in 0..5 {
            let (mut n, mut key, mut stride, mut version) = (map.len(), 0, 0, 0);
            let status = unsafe {
                (self.bs.map)(
                    &mut n,
                    map.as_mut_ptr(),
                    &mut key,
                    &mut stride,
                    &mut version,
                )
            };
            let ready =
                if status == 0 && version == 1 && stride >= 40 && n <= map.len() && n % stride == 0
                {
                    handoff.finish(map[..n].chunks_exact(stride).map(region))
                } else {
                    Err("invalid firmware memory map")
                };
            if let Err(message) = ready {
                if attempted {
                    halt()
                }
                return Err(message);
            }
            // No allocations, console output, or destructors after the first
            // attempt. Only refresh the memory map for a stale key.
            attempted = true;
            match unsafe { (self.bs.exit)(self.image, key) } {
                0 => unsafe { enter(launch, info_address) },
                INVALID_PARAMETER => continue,
                _ => halt(),
            }
        }
        halt()
    }
}
fn compatible(m: &ModeInfo) -> bool {
    (m.format <= 1
        || m.format == 2
            && matches!(
                m.masks,
                [0xff0000, 0xff00, 0xff, 0xff000000] | [0xff, 0xff00, 0xff0000, 0xff000000]
            ))
        && (640..=8192).contains(&m.width)
        && (480..=8192).contains(&m.height)
        && (m.width..=u32::MAX / 4).contains(&m.stride)
}
fn region(entry: &[u8]) -> Region {
    let kind = u32::from_le_bytes(entry[..4].try_into().unwrap());
    let read = |i: usize| u64::from_le_bytes(entry[i..i + 8].try_into().unwrap());
    let pages = read(24);
    let kind = match kind {
        1..=4 | 7 if read(32) >> 63 == 0 && pages <= u64::MAX / PAGE as u64 => 1,
        9 => 3,
        10 => 4,
        _ => 2,
    };
    Region {
        base: read(8),
        length: pages.saturating_mul(PAGE as u64),
        kind,
    }
}
unsafe fn enter(launch: Launch, info: usize) -> ! {
    // The executable low stub is in the image itself. Firmware identity
    // maps it, and its own root retains that identity until the high jump.
    unsafe {
        asm!("jmp rax",in("rax")launch.entry,in("rdi") info,in("rsi")launch.root,in("r8")launch.slide,options(noreturn))
    }
}

#[unsafe(no_mangle)]
unsafe extern "efiapi" fn efi_main(image: Handle, system: *mut System) -> Status {
    // UEFI supplies the system and services tables for this application's lifetime.
    unsafe {
        if system.is_null()
            || (*system).header.signature != 0x5453595320494249
            || (*system).services.is_null()
        {
            return LOAD_ERROR;
        }
        let fw = Firmware {
            image,
            st: &*system,
            bs: &*(*system).services,
        };
        if let Err(message) = fw.boot() {
            fw.print("DeadBoot: ");
            fw.print(message);
            fw.print("\r\n");
            (fw.bs.stall)(3_000_000);
        }
    }
    LOAD_ERROR
}
