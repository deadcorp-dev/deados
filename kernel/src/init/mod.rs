//! Boot sequencing owns the handoff; initialized subsystems retain their state.
pub(crate) mod devices;
pub(crate) mod environment;
pub(crate) mod files;
pub(crate) mod fonts;
pub(crate) mod registry;
pub(crate) mod storage;
use crate::{arch, drivers::serial::Serial};
use core::fmt::Write;
use deados_bootinfo::BootInfo;
use deados_kernel::memory::{PhysicalMemory, Range};

static mut PHYSICAL_BITMAP: [u64; 16384] = [u64::MAX; 16384];

pub(crate) struct Services {
    pub(crate) files: crate::init::files::SystemVolume,
    pub(crate) registry: deados_kernel::registry::Registry<'static, 2>,
    pub(crate) devices: crate::io::Devices,
    pub(crate) disk: Option<crate::drivers::storage::Ata>,
}

pub(crate) unsafe fn start(magic: u32, address: u32) -> ! {
    let mut serial = Serial::initialize();
    unsafe {
        arch::initialize();
    }
    let _ = writeln!(serial, "deados: entry magic={magic:#x}");
    if magic != 0x36d76289 {
        arch::stop(0x11);
    }
    let bytes = unsafe { arch::boot_bytes(address) }.expect("trusted boot information");
    let boot = BootInfo::parse(bytes).expect("valid Multiboot2 information");
    let _ = writeln!(
        serial,
        "deados: boot regions={} modules={} command={}",
        boot.regions().count(),
        boot.modules().count(),
        boot.command()
    );
    unsafe extern "C" {
        static __kernel_start: u8;
        static __kernel_end: u8;
    }
    let kernel = Range {
        start: (&raw const __kernel_start) as u64,
        end: (&raw const __kernel_end) as u64,
    };
    let information = Range {
        start: u64::from(address),
        end: u64::from(address) + bytes.len() as u64,
    };
    // SAFETY: the single boot invocation transfers the permanent bitmap once;
    // the local memory owner keeps its sole mutable loan for the kernel lifetime.
    let bitmap = unsafe { &mut *(&raw mut PHYSICAL_BITMAP) };
    let mut memory = PhysicalMemory::from_boot(&boot, bitmap, &[kernel, information])
        .expect("physical RAM owner");
    let frame = memory.allocate().expect("usable physical page");
    let _ = writeln!(
        serial,
        "deados: physical page={:#x} free={}",
        frame.address(),
        memory.statistics().free_pages
    );
    memory.release(frame).expect("release to physical owner");
    let mode = boot.framebuffer().expect("BGRX boot framebuffer");
    // Device pages must not share a huge-page translation with normal RAM.
    let bochs = crate::drivers::bochs::Bochs::probe(mode);
    let _ = writeln!(serial, "deados: display runtime modes={}", bochs.is_some());
    let aperture_end =
        mode.address + bochs.map_or(mode.bytes(), crate::drivers::bochs::Bochs::bytes);
    let device_start = mode.address & !((1 << 21) - 1);
    let device_end = (aperture_end + ((1 << 21) - 1)) & !((1 << 21) - 1);
    assert!(
        !boot
            .regions()
            .any(|r| r.usable() && r.overlaps(device_start, device_end)),
        "MMIO overlaps RAM"
    );
    assert!(
        !boot
            .modules()
            .any(|m| m.start < device_end && device_start < m.end),
        "MMIO overlaps modules"
    );
    // SAFETY: the trusted framebuffer donation is exclusive; its entire huge-
    // page aperture is disjoint from usable RAM and immutable boot modules.
    let files = unsafe { files::mount(&boot) };
    let registry = registry::mount(&files);
    let _ = writeln!(serial, "deados: registry mounted authored SYSTEM/SOFTWARE");
    let (devices, mut display, mut input, disk) =
        unsafe { crate::io::Devices::start(&registry, mode, bochs, device_start, device_end) };
    display.clear(0x003a6ea5);
    let (width, height) = display.dimensions();
    let _ = writeln!(
        serial,
        "deados: input ready keyboard=set1 mouse=ps2 polling=true"
    );
    let mut cursor =
        deados_kernel::win32k::user::Cursor::new(width, height).expect("cursor geometry");
    cursor.show(&mut display).expect("cursor scanout");
    let _ = writeln!(
        serial,
        "deados: framebuffer ready {width}x{height}; boot slice ready"
    );
    // All boot-root MMIO edits precede secondary processor activation.
    arch::smp::initialize(&boot, information.start, information.end);
    if boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-fault")
    {
        arch::fault_probe();
    }
    if boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-user")
    {
        unsafe { crate::process::verify(&boot, memory) }
    }
    if boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-boot" || v == "verify-device-disabled")
    {
        arch::stop(0x10);
    }
    let verify_input = boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-input");
    if !verify_input {
        let services = Services {
            files,
            registry,
            devices,
            disk,
        };
        unsafe { crate::process::desktop_start(&boot, memory, display, input, cursor, services) }
    }
    let (mut key_down, mut key_up, mut motion, mut button_down, mut button_up) =
        (false, false, false, false, false);
    loop {
        if let Some(event) = input.next() {
            let _ = writeln!(serial, "deados: input {event:?}");
            use deados_kernel::drivers::input::Event;
            match event {
                Event::Key(key) => {
                    key_down |= key.pressed && key.character == Some(97);
                    key_up |= key_down && !key.pressed && key.virtual_key == 65;
                }
                Event::Pointer(pointer) => {
                    let (x, y) = cursor
                        .move_relative(&mut display, i32::from(pointer.dx), -i32::from(pointer.dy))
                        .expect("cursor mode");
                    let _ = writeln!(serial, "deados: cursor x={x} y={y}");
                    motion |= pointer.dx != 0 || pointer.dy != 0;
                    button_down |= pointer.buttons & 1 != 0;
                    button_up |= button_down && pointer.buttons & 1 == 0;
                }
                Event::Lost(_) => {}
            }
            if verify_input && key_down && key_up && motion && button_down && button_up {
                arch::stop(0x10);
            }
        }
        arch::idle();
    }
}
