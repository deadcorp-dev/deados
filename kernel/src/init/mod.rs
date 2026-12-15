//! Boot sequencing owns the handoff; initialized subsystems retain their state.
pub(crate) mod devices;
pub(crate) mod environment;
pub(crate) mod files;
pub(crate) mod fonts;
pub(crate) mod registry;
pub(crate) mod storage;
use crate::{
    arch,
    drivers::{bootlog, serial::Serial},
};
use core::fmt::Write;
use deados_bootinfo::BootInfo;
use deados_kernel::memory::{PhysicalMemory, Range};

static TRACE_GUI: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

// Per-move and per-paint COM1 output can block the desktop on every input report.
pub(crate) fn trace_gui() -> bool {
    TRACE_GUI.load(core::sync::atomic::Ordering::Relaxed)
}

static TRACE_LOADER: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Diagnostic boots can record first-chance faults and dynamic lookup
/// failures without changing the loader's result or exception disposition.
pub(crate) fn trace_loader() -> bool {
    TRACE_LOADER.load(core::sync::atomic::Ordering::Relaxed)
}

static mut PHYSICAL_BITMAP: [u64; 16384] = [u64::MAX; 16384];

pub(crate) struct Services {
    pub(crate) files: &'static mut crate::init::files::SystemVolume,
    pub(crate) registry: deados_kernel::registry::Registry<'static, 2>,
    pub(crate) devices: crate::io::Devices,
    pub(crate) disk: Option<crate::drivers::storage::Ata>,
}

pub(crate) unsafe fn start(magic: u32, address: u32) -> ! {
    let mut serial = Serial::initialize();
    let _ = writeln!(
        serial,
        "deados: entry magic={magic:#x} boot_info={address:#x}"
    );
    bootlog::line(format_args!(
        "deados: boot: initializing CPU descriptors and timers"
    ));
    unsafe {
        arch::initialize();
    }
    let native = magic == deados_bootinfo::DEADBOOT;
    if !native && magic != 0x36d76289 {
        bootlog::fatal(format_args!("deados: invalid Multiboot2 magic {magic:#x}"));
        arch::stop(0x11);
    }
    bootlog::line(format_args!("deados: boot: parsing boot information"));
    let bytes = unsafe { arch::boot_bytes(address) }.expect("trusted boot information");
    let boot = if native {
        BootInfo::native(bytes).expect("valid DeadBoot information")
    } else {
        BootInfo::parse(bytes).expect("valid Multiboot2 information")
    };
    let _ = writeln!(
        serial,
        "deados: boot handoff={} slide={:#x} firmware={:?}",
        if native { "DeadBoot" } else { "Multiboot2" },
        arch::physical::image_physical(&raw const __kernel_start) - 0x100000,
        boot.firmware()
    );
    if boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-hal-irq")
    {
        let passed = unsafe { arch::interrupts::verify_rtc() };
        let _ = writeln!(
            serial,
            "deados: HAL RTC IRQ8 deferred delivery passed={passed}"
        );
        assert!(passed, "legacy PIC interrupt verification");
    }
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
    // Physical extent of the loaded image, including the low entry code.
    let kernel = Range {
        start: arch::physical::image_physical(&raw const __kernel_start),
        end: arch::physical::image_physical(&raw const __kernel_end),
    };
    let information = Range {
        start: u64::from(address),
        end: u64::from(address) + bytes.len() as u64,
    };
    let mode = boot.framebuffer().expect("32-bit boot framebuffer");
    let verbose = boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verbose-boot");
    // One read-only PCI inventory, used by every built-in and PnP.
    let mut mmio = crate::drivers::hal::BootMmio::new([kernel, information]);
    let pci = crate::drivers::pci::Inventory::scan(&boot, &mut mmio);
    let mode = crate::drivers::bochs::Bochs::scanout(mode, &pci);
    let verify_mmio = if boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-hal-mmio")
    {
        Some(
            crate::drivers::hal::verify_high_mmio(&boot, &mut mmio, &pci)
                .expect("high MMIO verification"),
        )
    } else {
        None
    };
    // A rejected larger linear aperture leaves the boot plane available.
    // The same fixed firmware path also allows testing BasicDisplay on QEMU.
    let firmware_only = boot.command().split_ascii_whitespace().any(|v| v == "basic-display");
    let runtime_modes = (!firmware_only)
        .then(|| crate::drivers::bochs::Bochs::probe(mode, &pci, boot.desktop()))
        .flatten()
        .and_then(|video| {
            let bar = video.pci().bars[0]?;
            let mapping = unsafe { mmio.map_bar(&boot, bar, video.bytes()) }.ok()?;
            Some((Some(video), mapping))
        });
    let (bochs, framebuffer) = runtime_modes.unwrap_or_else(|| {
        let mapping = unsafe { mmio.map(&boot, mode.address, mode.bytes()) }
            .expect("validated firmware framebuffer MMIO");
        (None, mapping)
    });
    let _ = writeln!(serial, "deados: display runtime modes={}", bochs.is_some());
    // Bochs admission requires BAR0 to start at the firmware framebuffer, so
    // either mapping places the first pixel at its virtual start.
    let screen = framebuffer.virtual_start();
    let aperture = framebuffer.pages();
    if verbose {
        unsafe { bootlog::begin(mode, screen) };
    }
    bootlog::line(format_args!(
        "deados: boot: AMD64 entry and loader handoff OK"
    ));
    bootlog::line(format_args!(
        "deados: boot: framebuffer {}x{} pitch={} address={:#x}",
        mode.width, mode.height, mode.pitch, mode.address
    ));
    bootlog::line(format_args!(
        "deados: boot: regions={} modules={} runtime modes={}",
        boot.regions().count(),
        boot.modules().count(),
        bochs.is_some()
    ));
    bootlog::line(format_args!("deados: boot: initializing physical RAM"));
    // SAFETY: the single boot invocation transfers the permanent bitmap once;
    // the local memory owner keeps its sole mutable loan for the kernel lifetime.
    let bitmap = unsafe { &mut *(&raw mut PHYSICAL_BITMAP) };
    TRACE_GUI.store(
        boot.command().split_ascii_whitespace().any(|v| v == "trace-gui"),
        core::sync::atomic::Ordering::Relaxed,
    );
    TRACE_LOADER.store(boot.command().split_ascii_whitespace().any(|v| v == "trace-loader"),
        core::sync::atomic::Ordering::Relaxed);
    let mut memory = PhysicalMemory::from_boot(&boot, bitmap, &[kernel, information])
        .expect("physical RAM owner");
    let frame = memory.allocate().expect("usable physical page");
    bootlog::line(format_args!(
        "deados: physical page={:#x} free={}",
        frame.address(),
        memory.statistics().free_pages
    ));
    memory.release(frame).expect("release to physical owner");
    bootlog::line(format_args!("deados: boot: mounting immutable boot files"));
    let files = unsafe { files::mount(&boot, &mut memory) };
    bootlog::line(format_args!("deados: boot: mounting registry"));
    let registry = registry::mount(files);
    bootlog::line(format_args!(
        "deados: registry mounted authored SYSTEM/SOFTWARE"
    ));
    if boot.command().split_ascii_whitespace().any(|v| v == "verify-compat32") {
        // Before device initialization, AP startup, or normal user execution.
        unsafe { arch::compatibility::verify(&boot, &mut memory, environment::version(&registry)) };
        arch::stop(0x10);
    }
    bootlog::line(format_args!("deados: boot: enumerating built-in devices"));
    let (mut devices, mut display, mut input, mut disk) = unsafe {
        crate::io::Devices::start(
            &registry,
            mode,
            screen,
            bochs,
            aperture.start,
            aperture.end,
            &pci,
            &mut memory,
            &boot,
            &mut mmio,
        )
    };
    devices.verify_mmio = verify_mmio;
    devices.removable.fat32_writes = boot
        .command()
        .split_ascii_whitespace()
        .any(|option| option == "usb-fat32-write");
    if boot.command().split_ascii_whitespace().any(|v| v == "verify-xhci") {
        let Some((id, usb)) = devices.usb.take() else {
            bootlog::line(format_args!("deados: xHCI verification unavailable"));
            arch::stop(0x11);
        };
        let count = usb.controller().count();
        let verification = usb.controller().verify_storage();
        devices.manager
            .stop(id, || usb.stop().map_err(|_| 0xc0000185))
            .expect("xHCI verification shutdown");
        verification.expect("USB read-only storage verification");
        bootlog::line(format_args!("deados: xHCI devices={count} DMA stopped"));
        arch::stop(0x10);
    }
    if boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-hda")
    {
        let Some((id, mut audio)) = devices.audio.take() else {
            bootlog::line(format_args!("deados: HDA verification unavailable"));
            arch::stop(0x11);
        };
        let playback = audio.verify();
        devices
            .manager
            .stop(id, || audio.stop().map_err(|_| 0xc0000185))
            .expect("HDA verification shutdown");
        playback.expect("HDA verification playback");
        bootlog::line(format_args!("deados: HDA verification passed, DMA stopped"));
        arch::stop(0x10);
    }
    if boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-ahci-error")
    {
        // Explicit disposable fixture: QEMU blkdebug injects EIO at the
        // final sector of the fifth SATA disk. Never touch a production disk.
        let slot = crate::drivers::storage::DATA_DISKS;
        let Some(crate::drivers::storage::Disk::Ahci(mut disk)) = devices.external[slot].take()
        else {
            panic!("missing AHCI error fixture")
        };
        disk.verify_failure().expect("AHCI injected read error");
        let id = devices.external_ids[slot].take().unwrap();
        assert!(devices.manager.stop(id, || Err(0xc0000185)).is_err());
    }
    if boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-ahci")
    {
        let mut count = 0;
        for disk in devices.external.iter_mut().flatten() {
            if let crate::drivers::storage::Disk::Ahci(disk) = disk {
                disk.verify().expect("AHCI hardware verification");
                count += 1;
            }
        }
        assert!(count != 0, "no AHCI verification disk");
    }
    if let Some(size) = boot.desktop() {
        if size != display.dimensions() && !display.boot_desktop(size) {
            bootlog::line(format_args!(
                "deados: boot: desktop {}x{} unavailable, keeping scanout", size.0, size.1
            ));
        }
    }
    let (width, height) = display.dimensions();
    let (keyboard, mouse) = input
        .as_ref()
        .map_or((false, false), |owner| owner.channels());
    let (usb_keyboard, usb_mouse) = devices
        .usb
        .as_ref()
        .map_or((false, false), |(_, usb)| usb.controller().channels());
    bootlog::line(format_args!(
        "deados: input ready keyboard={} mouse={} polling={}",
        match (keyboard, usb_keyboard) {
            (true, true) => "set1+usb",
            (true, false) => "set1",
            (false, true) => "usb",
            _ => "unavailable",
        },
        match (mouse, usb_mouse) {
            (true, true) => "ps2+usb",
            (true, false) => "ps2",
            (false, true) => "usb",
            _ => "unavailable",
        },
        input.is_some() || usb_keyboard || usb_mouse
    ));
    let mut cursor =
        deados_kernel::win32k::user::Cursor::new(width, height).expect("cursor geometry");
    if !verbose {
        start_scanout(&mut display, &mut cursor);
    }
    bootlog::line(format_args!(
        "deados: framebuffer ready {width}x{height}; boot slice ready"
    ));
    // All boot-root MMIO edits precede secondary processor activation.
    bootlog::line(format_args!(
        "deados: boot: starting ACPI and secondary processors"
    ));
    let verify_interrupts = boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-hal-interrupts");
    arch::smp::initialize(
        &boot,
        information.start,
        information.end,
        &mut mmio,
        |topology, mapper| {
            let mut fabric = arch::apic_irq::Fabric::discover(topology, &boot, mapper);
            if verify_interrupts {
                unsafe { arch::interrupts::verify_ioapic_rtc(&mut fabric) }
                    .expect("IOAPIC verification");
                crate::drivers::message_irq::verify_edu(
                    &mut fabric,
                    &boot,
                    mapper,
                    &pci,
                    boot.command()
                        .split_ascii_whitespace()
                        .any(|v| v == "verify-hal-level"),
                )
                .expect("MSI verification");
                devices
                    .external
                    .iter_mut()
                    .flatten()
                    .find_map(|disk| match disk {
                        crate::drivers::storage::Disk::Virtio(disk) => Some(disk),
                        _ => None,
                    })
                    .expect("MSI-X verification disk")
                    .verify_msix(&mut fabric, &boot, mapper)
                    .expect("MSI-X verification");
                assert!(fabric.quiescent(), "verified interrupt routes retired");
            }
            devices.interrupts = Some(fabric);
        },
    );
    assert!(
        !verify_interrupts || devices.interrupts.is_some(),
        "APIC verification unavailable"
    );
    bootlog::line(format_args!("deados: boot: scanning disk partitions"));
    devices.partitions.scan(
        &mut disk,
        &mut devices.external,
        &mut devices.external_ids,
        devices.storage,
        &mut devices.manager,
        &registry,
    );
    bootlog::line(format_args!(
        "deados: boot: processors online={}",
        arch::smp::online_count()
    ));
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
        bootlog::line(format_args!("deados: boot: entering user verification"));
        bootlog::finish();
        unsafe { crate::process::verify(&boot, memory) }
    }
    if boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-boot" || v == "verify-device-disabled")
    {
        bootlog::checkpoint();
        bootlog::line(format_args!(
            "DeadOS {}   /   {:?}   /   {} processors online",
            env!("CARGO_PKG_VERSION"), boot.firmware(), arch::smp::online_count()
        ));
        let firmware = boot.framebuffer().unwrap();
        bootlog::line(format_args!(
            "Firmware mode   {}x{}   pitch {} bytes", firmware.width, firmware.height, firmware.pitch
        ));
        bootlog::line(format_args!(
            "Display output  {}x{}   pitch {} bytes   {}",
            mode.width, mode.height, mode.pitch, if mode.rgb { "RGBX" } else { "BGRX" }
        ));
        bootlog::line(format_args!(
            "Desktop         {width}x{height}   {}",
            if (width, height) == (mode.width, mode.height) { "1:1" } else { "scaled" }
        ));
        bootlog::line(format_args!(
            "Boot modules    {}   Free RAM {} MiB   ACPI RSDP {}",
            boot.modules().count(), memory.statistics().free_pages / 256, boot.acpi_rsdp().is_some()
        ));
        bootlog::line(format_args!(
            "PCI functions   {}   omitted {}   xHCI {}   AHCI controllers {}",
            pci.records().count(), pci.dropped, devices.usb.is_some(),
            devices.ahci.iter().flatten().count()
        ));
        bootlog::line(format_args!(
            "Input           PS/2 keyboard={keyboard} mouse={mouse}"
        ));
        bootlog::line(format_args!(
            "                USB  keyboard={usb_keyboard} mouse={usb_mouse}"
        ));
        bootlog::line(format_args!("\ndeados: boot: checkpoint complete; stopped before desktop"));
        bootlog::line(format_args!("Restart the computer to boot normally."));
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
    if !keyboard || !mouse {
        bootlog::fatal(format_args!(
            "deados: input verification requires both PS/2 channels"
        ));
        arch::stop(0x11);
    }
    if verbose {
        start_scanout(&mut display, &mut cursor);
    }
    let (mut key_down, mut key_up, mut motion, mut button_down, mut button_up) =
        (false, false, false, false, false);
    loop {
        if let Some(event) = input
            .as_mut()
            .and_then(crate::drivers::input::Controller::next)
        {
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

/// Retire bootstrap diagnostics before the ordinary display owner touches
/// the aperture or saves cursor backing pixels.
pub(crate) fn start_scanout(
    display: &mut crate::drivers::display::Display,
    cursor: &mut deados_kernel::win32k::user::Cursor,
) {
    bootlog::finish();
    display.clear(0x003a6ea5);
    cursor.show(display).expect("cursor scanout");
}
