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
use deados_kernel::memory::Range;

static TRACE_GUI: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

// Per-move and per-paint COM1 output can block the desktop on every input report.
pub(crate) fn trace_gui() -> bool {
    TRACE_GUI.load(core::sync::atomic::Ordering::Relaxed)
}

static TRACE_VM: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

// Programs allocate, touch and release memory often. A COM1 line for each
// success can take longer than all of their other work. Failures always
// write one.
pub(crate) fn trace_vm() -> bool {
    TRACE_VM.load(core::sync::atomic::Ordering::Relaxed)
}

static TRACE_LOADER: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Diagnostic boots can record first-chance faults and dynamic lookup
/// failures without changing the loader's result or exception disposition.
pub(crate) fn trace_loader() -> bool {
    TRACE_LOADER.load(core::sync::atomic::Ordering::Relaxed)
}

const RAM_WORDS: usize = deados_kernel::memory::MANAGED_BYTES as usize / (64 * 4096);
// from_regions initializes all active words before inspecting the bitmap.
static mut PHYSICAL_BITMAP: [u64; RAM_WORDS] = [0; RAM_WORDS];

pub(crate) struct Services {
    pub(crate) retained: [Range; 2],
    pub(crate) deep: Option<arch::power::s3::Resume>,
    pub(crate) files: &'static mut crate::init::files::SystemVolume,
    pub(crate) registry: deados_kernel::registry::Registry<'static, 2>,
    pub(crate) devices: crate::io::Devices,
    pub(crate) disk: Option<crate::io::BootDisk>,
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
    if boot.command().split_ascii_whitespace().any(|arg| arg == "dev-lab") {
        crate::drivers::serial::enable_log();
    }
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
            Some((Some(video), None, mapping))
        });
    let mut skipped = None;
    let runtime_modes = runtime_modes.or_else(|| {
        if pci.find(0x8086, 0x0126, 0x0300).is_none() {
            return None;
        }
        if firmware_only {
            skipped = Some("Basic display requested");
            return None;
        }
        let candidate = match crate::drivers::intel_display::Candidate::find(&boot, mode, &pci) {
            Ok(video) => video,
            Err(reason) => {
                skipped = Some(reason);
                return None;
            }
        };
        let bytes = deados_kernel::drivers::intel_display_protocol::BYTES;
        let mapping = unsafe { mmio.map(&boot, mode.address, bytes) }
            .map_err(|reason| skipped = Some(reason)).ok()?;
        Some((None, Some(candidate), mapping))
    });
    let (bochs, intel, framebuffer) = runtime_modes.unwrap_or_else(|| {
        let mapping = unsafe { mmio.map(&boot, mode.address, mode.bytes()) }
            .expect("validated firmware framebuffer MMIO");
        (None, None, mapping)
    });
    // Both PCI paths require the aperture to start at the first boot pixel.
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
        "deados: boot: regions={} modules={} runtime candidate={}",
        boot.regions().count(),
        boot.modules().count(),
        bochs.is_some() || intel.is_some()
    ));
    bootlog::line(format_args!("deados: boot: initializing physical RAM"));
    // SAFETY: the single boot invocation transfers the permanent bitmap once;
    // the local memory owner keeps its sole mutable loan for the kernel lifetime.
    let bitmap = unsafe { &mut *(&raw mut PHYSICAL_BITMAP) };
    TRACE_GUI.store(
        boot.command().split_ascii_whitespace().any(|v| v == "trace-gui"),
        core::sync::atomic::Ordering::Relaxed,
    );
    TRACE_VM.store(
        boot.command()
            .split_ascii_whitespace()
            .any(|v| v == "trace-vm"),
        core::sync::atomic::Ordering::Relaxed,
    );
    TRACE_LOADER.store(boot.command().split_ascii_whitespace().any(|v| v == "trace-loader"),
        core::sync::atomic::Ordering::Relaxed);
    // SAFETY: boot identity has retired, the boot CPU owns the shared
    // supervisor tables and no AP or process root exists yet.
    let mut memory = unsafe { arch::physical::admit_ram(&boot, bitmap, &[kernel, information]) };
    bootlog::line(format_args!("deados: managed RAM={} MiB", memory.ram_pages() / 256));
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
            intel,
            aperture.start,
            aperture.end,
            &pci,
            &mut memory,
            &boot,
            &mut mmio,
        )
    };
    if let Some(reason) = skipped {
        display.panel_status = Some(reason);
        bootlog::line(format_args!("deados: Intel LVDS skipped: {reason}"));
    }
    let _ = writeln!(serial, "deados: display runtime modes={}", display.fixed_target().is_none());
    // Test the allocation before AP startup. Keep the result until the
    // checkpoint clears the scrolling log and draws its final summary.
    let copy_check = boot.command().split_ascii_whitespace()
        .any(|v| v == "verify-boot")
        .then(|| crate::drivers::intel_display::check_copy(&mut memory, display.inspection));
    let render_check = copy_check.map(|_| crate::drivers::intel_display::check_render(&mut memory));
    let gpu_memory = copy_check.map(|_| crate::process::desktop::check_gpu_memory(&mut memory));
    devices.verify_mmio = verify_mmio;
    devices.removable.fat32_writes = boot
        .command()
        .split_ascii_whitespace()
        .any(|option| option == "usb-fat32-write");
    if boot.command().split_ascii_whitespace().any(|v| v == "verify-ehci") {
        let result = devices.ehci.iter().flatten().try_fold(0, |total, (_, host)| {
            host.verify_storage().map(|n| total + n)
        });
        devices.stop_ehci();
        let count = result.expect("EHCI read-only storage verification");
        bootlog::line(format_args!("deados: EHCI verified disks={count} DMA stopped"));
        arch::stop(if count > 0 { 0x10 } else { 0x11 });
    }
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
        if display.intel_panel() && size == deados_kernel::drivers::intel_display_protocol::PANEL {
            // Retire the borrowed pitch before the first live stride update.
            bootlog::finish();
            let changed = display.change_mode(size.0, size.1);
            if !display.online() {
                bootlog::fatal(format_args!("deados: Intel LVDS rollback failed"));
                arch::stop(0x11);
            }
            if verbose {
                // SAFETY: the confirmed target fits the permanent mapping.
                unsafe { bootlog::begin(display.output(), screen) };
            }
            bootlog::line(format_args!("deados: Intel LVDS 1366x768 applied={changed}"));
        } else if size != display.dimensions() && !display.boot_desktop(size) {
            bootlog::line(format_args!(
                "deados: boot: desktop {}x{} unavailable, keeping scanout", size.0, size.1
            ));
        }
    }
    let (width, height) = display.dimensions();
    let (keyboard, mouse) = input
        .as_ref()
        .map_or((false, false), |owner| owner.channels());
    let (mut usb_keyboard, mut usb_mouse) = devices
        .usb
        .as_ref()
        .map_or((false, false), |(_, usb)| usb.controller().channels());
    for (_, hc) in devices.ehci.iter().flatten() {
        let (keys, pointer) = hc.controller().channels();
        usb_keyboard |= keys;
        usb_mouse |= pointer;
    }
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
    // Allow other devices to finish before checking a late RF switch.
    for index in 0..devices.radios.len() {
        if devices.wlan.radios[index].firmware == deados_abi::WLAN_FW_DEFERRED {
            devices.resume_wlan(index, &mut memory, true);
        }
    }
    // All boot-root MMIO edits precede secondary processor activation.
    bootlog::line(format_args!(
        "deados: boot: starting ACPI and secondary processors"
    ));
    let verify_interrupts = boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-hal-interrupts");
    let wake_pages = arch::smp::initialize(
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
    if let Some(module) = boot.modules().find(|m| m.command == "install-media") {
        let length = module.end - module.start;
        if boot.usable_range(module.start, length) {
            // The boot memory owner pins immutable modules for this session.
            let source = unsafe {
                core::slice::from_raw_parts(
                    arch::physical::window::<u8>(module.start),
                    length as usize,
                )
            };
            devices.partitions.set_installer(source);
        }
    }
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
        let mode = display.output();
        if display.intel_panel() && (mode.width, mode.height) == (1366, 768) {
            bootlog::line(format_args!("Intel LVDS      1366x768 active"));
        } else if let Some(status) = display.panel_status {
            bootlog::line(format_args!("Intel LVDS      {status}"));
        }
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
        if let Some(sample) = display.inspection {
            bootlog::line(format_args!(
                "Intel display   {}/{} linear pages   {}",
                sample.linear_pages, deados_kernel::drivers::intel_display_protocol::PAGES,
                sample.scratch.description()
            ));
        }
        if let Some(result) = copy_check {
            bootlog::line(format_args!("Gen6 copy check {result}"));
        }
        if let Some(result) = gpu_memory {
            match result {
                Ok(()) => bootlog::line(format_args!("Gen6 memory     passed (inactive PPGTT, CPU only)")),
                Err(reason) => bootlog::line(format_args!("Gen6 memory     failed ({reason:?})")),
            }
        }
        if let Some(result) = render_check {
            match result {
                Ok(()) => bootlog::line(format_args!("Gen6 3D check   passed (3 scenes + batch recovery + 64x64, CPU only)")),
                Err(reason) => bootlog::line(format_args!("Gen6 3D check   failed ({reason}, CPU only)")),
            }
        }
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
        devices.stop_ehci();
        bootlog::line(format_args!("\ndeados: boot: checkpoint complete; stopped before desktop"));
        bootlog::line(format_args!("Restart the computer to boot normally."));
        arch::stop(0x10);
    }
    let verify_input = boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-input");
    if !verify_input {
        let disk = devices
            .partitions
            .boot_disk(boot.command(), disk, &devices.manager);
        let deep = if boot
            .command()
            .split_ascii_whitespace()
            .any(|v| v == "qemu-s3")
        {
            wake_pages.and_then(|pages| {
                arch::power::s3::prepare(
                    pages,
                    &boot,
                    information.start,
                    information.end,
                    &pci,
                    &devices,
                    &display,
                    keyboard && mouse && disk.is_none(),
                )
            })
        } else {
            None
        };
        let services = Services {
            retained: [kernel, information],
            deep,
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
