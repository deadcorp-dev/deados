//! Isolated PE32 execution verification on the AMD64 boot CPU, with a
//! private return gate instead of the scheduler. Ordinary 32-bit processes
//! use the normal process, scheduler and INT 0x2E trap paths instead.
use super::physical::{self, Physical};
use core::arch::{asm, global_asm};
use core::fmt::Write;
use deados_bootinfo::BootInfo;
use deados_kernel::{
    memory::{
        Access, AddressSpace, MappingDemand, PageInitializer, PhysicalMemory, Protection, Region,
        RegionKind, Regions, SpaceBuilder, UserLayout,
    },
    process::{
        StackLayout, UnboundImage,
        startup::{self, Startup32, ThreadStartup32},
    },
};
use deados_paging::SYSTEM_DATA;
use deados_pe::{File, Machine};
global_asm!(include_str!("compatibility.S"));

const IMAGE: u64 = 0x5000_0000;
const THUNK: u64 = 0x6000_0000;
const STARTUP: u64 = 0x6100_0000;
const OTHER_TEB: u64 = 0x6200_0000;
const OTHER_STACK: u64 = 0x6f00_0000;
const STACK: u64 = 0x6fff_0000;
const MARKER: u32 = 0x1234_5678;
const LAYOUT: UserLayout = UserLayout::Compat32;
const PAGE: usize = 4096;

#[repr(C)]
#[derive(Default, Debug)]
struct Exit {
    vector: u64,
    error: u64,
    eip: u64,
    cs: u64,
    flags: u64,
    esp: u64,
    ss: u64,
    eax: u64,
    address: u64,
    root: u64,
    fs: u64,
}
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Exit>() == 88);
    assert!(offset_of!(Exit, eip) == 16);
    assert!(offset_of!(Exit, esp) == 40);
    assert!(offset_of!(Exit, eax) == 56);
    assert!(offset_of!(Exit, root) == 72);
    assert!(offset_of!(Exit, fs) == 80);
};
unsafe extern "C" {
    fn compat_enter(
        root: u64,
        entry: u32,
        stack: u32,
        result: *mut Exit,
        idt: *const super::faults::Descriptor,
    );
}

fn fs_state() -> (u16, u64) {
    let selector: u16;
    let low: u32;
    let high: u32;
    // Only called on the kernel's stopped boot lane; MSRs are privileged.
    unsafe {
        asm!("mov {selector:x}, fs", selector = out(reg) selector, options(nomem, nostack, preserves_flags));
        asm!("rdmsr", in("ecx") 0xc0000100u32, out("eax") low, out("edx") high,
            options(nomem, nostack));
    }
    (selector, (u64::from(high) << 32) | u64::from(low))
}

// One authorized early-boot probe, before AP/device startup. The temporary
// descriptor and private IDT are never available to ordinary processes.
unsafe fn execute(root: u64, entry: u64, sp: u64, teb: u32) -> Exit {
    let original = physical::current_root();
    let old_fs = fs_state();
    let descriptor = unsafe { super::faults::prepare_compat_idt(teb) };
    let mut exit = Exit::default();
    // SAFETY: caller owns a detached compatibility root with resident code
    // and stack. The kernel image and gates live in the shared upper-half
    // slots of that root; assembly restores CR3/IDT.
    unsafe {
        compat_enter(
            root,
            u32::try_from(entry).unwrap(),
            u32::try_from(sp).unwrap(),
            &mut exit,
            &descriptor,
        );
        super::faults::clear_compat_descriptor();
    }
    assert_eq!(physical::current_root(), original, "boot root restored");
    assert_eq!(fs_state(), old_fs, "boot FS selector and base restored");
    exit
}

fn absolute_word(opcode: u8, address: u64) -> [u8; 7] {
    let bytes = u32::try_from(address).unwrap().to_le_bytes();
    [opcode, bytes[0], bytes[1], bytes[2], bytes[3], 0xcd, 0x81]
}

fn build_space(
    bytes: &[u8],
    file: &File<'_>,
    memory: &mut PhysicalMemory<'_>,
    image: Region,
    stack_commit: u64,
    sp: u64,
    heap: u64,
    startup: &[u8],
    other_teb: &[u8; startup::TEB_BYTES32],
    other_sp: u64,
) -> Result<(AddressSpace<0>, u64), &'static str> {
    // The complete PE buffer is only staging, not a hardware mapping.
    // Shared image mapping takes independent physical-page capabilities.
    let staging = memory
        .allocate_run((file.image_bytes as usize).div_ceil(PAGE))
        .map_err(|_| "PE32 staging RAM")?;
    let result = (|| {
        let at = physical::window::<u8>(staging.address());
        let storage = unsafe {
            core::ptr::write_bytes(at, 0, staging.pages() * PAGE);
            core::slice::from_raw_parts_mut(at, staging.pages() * PAGE)
        };
        let image = UnboundImage::prepare_for_layout(bytes, storage, image.base, LAYOUT, false)
            .map_err(|_| "shared PE32 admission")?
            .bind(&mut [], |_, _| Err(deados_pe::Error::Unresolved))
            .map_err(|_| "PE32 fixture imports")?;
        let identity = image.process_identity().map_err(|_| "PE32 process image")?;
        if identity.machine() != Machine::I386 {
            return Err("PE32 identity");
        }
        // A fixture-only marker proves the counted system-data mapping.
        // Do not invent an initialized Windows facts page during early boot.
        let frame = memory.allocate().map_err(|_| "shared data frame")?;
        if Physical
            .initialize(frame.address(), &MARKER.to_le_bytes())
            .is_err()
        {
            memory.release(frame).expect("unpublished data");
            return Err("shared data initialization");
        }
        let shared = match memory.share(frame) {
            Ok(shared) => shared,
            Err((_, frame)) => {
                memory.release(frame).expect("unpublished data");
                return Err("shared data owner");
            }
        };
        let built = (|| {
            let mut builder = SpaceBuilder::<0>::new_dynamic_for(
                LAYOUT,
                physical::kernel_links(),
                memory,
                physical::mapping_metadata,
                physical::table_io(),
            )
            .map_err(|_| "dynamic address space")?;
            builder
                .system_data(&shared)
                .map_err(|_| "compat shared facts mapping")?;
            builder
                .image(&image, &mut Physical)
                .map_err(|_| "shared PE32 image pages")?;
            for (index, page) in startup.chunks_exact(PAGE).enumerate() {
                builder
                    .map(
                        STARTUP + (index * PAGE) as u64,
                        Protection::ReadWrite,
                        page,
                        &mut Physical,
                    )
                    .map_err(|_| "PE32 startup pages")?;
            }
            for (index, page) in other_teb.chunks_exact(PAGE).enumerate() {
                builder
                    .map(
                        OTHER_TEB + (index * PAGE) as u64,
                        Protection::ReadWrite,
                        page,
                        &mut Physical,
                    )
                    .map_err(|_| "secondary TEB")?;
            }
            let mut page = [0; PAGE];
            for stack_top in [sp + 4, other_sp + 4] {
                page.fill(0);
                for address in (stack_top - stack_commit..stack_top).step_by(PAGE) {
                    if address + PAGE as u64 == stack_top {
                        page[PAGE - 4..].copy_from_slice(&(THUNK as u32).to_le_bytes());
                    }
                    builder
                        .map(address, Protection::ReadWrite, &page, &mut Physical)
                        .map_err(|_| "initial stack pages")?;
                }
            }
            page.fill(0);
            page[..4].copy_from_slice(&[0xcd, 0x81, 0x0f, 0x0b]);
            for (offset, opcode, address) in [
                (16, 0xa1, 0x100000),
                (32, 0xa3, THUNK),
                (48, 0xa1, SYSTEM_DATA),
                (64, 0xa3, SYSTEM_DATA),
                (80, 0xa1, heap),
                (96, 0xa3, heap),
                (112, 0xa1, STACK),
            ] {
                page[offset..offset + 7].copy_from_slice(&absolute_word(opcode, address));
            }
            for (offset, field) in [(128, 0x18), (144, 0x30), (160, 0x34), (176, 0x24)] {
                page[offset..offset + 8].copy_from_slice(&[0x64, 0xa1, field, 0, 0, 0, 0xcd, 0x81]);
            }
            // Store a fixture value through the active FS descriptor.
            page[192..199].copy_from_slice(&[0x64, 0xc7, 0x05, 0x34, 0, 0, 0]);
            page[199..203].copy_from_slice(&MARKER.to_le_bytes());
            page[203..205].copy_from_slice(&[0xcd, 0x81]);
            builder
                .map(THUNK, Protection::ExecuteRead, &page, &mut Physical)
                .map_err(|_| "return thunk")?;
            Ok((builder.seal(), identity.entry()))
        })();
        memory.release_shared(shared).expect("shared owner retired");
        built
    })();
    memory.release_run(staging).expect("PE staging retired");
    result
}

/// Sole BSP with IF disabled. The authored fixture is the only executable
/// admitted by this explicit boot-verification path.
pub(crate) unsafe fn verify(
    boot: &BootInfo<'_>,
    memory: &mut PhysicalMemory<'_>,
    version: [u32; 3],
) {
    let module = boot
        .modules()
        .find(|m| m.command == "deados-compat32-test.exe")
        .expect("compat32 fixture module");
    let length = module.end - module.start;
    assert!(length > 0 && length <= 2 * 1024 * 1024);
    assert!(module.end <= 1 << 32 && boot.usable_range(module.start, length));
    let bytes = unsafe {
        core::slice::from_raw_parts(physical::window::<u8>(module.start), length as usize)
    };
    let file = File::parse(bytes).expect("compat32 PE");
    assert_eq!(file.machine(), Machine::I386);
    assert!(file.directory(1).is_none() && file.image_bytes <= 2 * 1024 * 1024);
    let stack = StackLayout::from_pe(&file).expect("PE32 stack geometry");
    assert!(stack.commit < stack.reserve && stack.reserve <= 1024 * 1024);
    let sp = STACK + stack.reserve - 4;
    let other_sp = OTHER_STACK + stack.reserve - 4;
    let mut regions = Regions::<7>::for_layout(LAYOUT);
    let image = regions
        .choose_image(IMAGE, u64::from(file.image_bytes))
        .expect("PE reservation");
    regions.insert(image).unwrap();
    for (base, bytes, kind, protection) in [
        (
            STACK,
            stack.reserve,
            RegionKind::Stack,
            Protection::ReadWrite,
        ),
        (
            OTHER_STACK,
            stack.reserve,
            RegionKind::Stack,
            Protection::ReadWrite,
        ),
        (
            OTHER_TEB,
            startup::TEB_BYTES32 as u64,
            RegionKind::ProcessData,
            Protection::ReadWrite,
        ),
        (
            THUNK,
            PAGE as u64,
            RegionKind::Image,
            Protection::ExecuteRead,
        ),
    ] {
        regions
            .insert(Region {
                base,
                bytes,
                kind,
                allocation_protection: protection,
            })
            .unwrap();
    }
    let heap = regions
        .choose(0, PAGE as u64, Protection::ReadWrite)
        .unwrap();
    regions.insert(heap).unwrap();
    // Explicit fixture input. The guest process is not yet a published
    // process object, so its two nonzero diagnostic IDs are local to this run.
    macro_rules! wide {
        ($text:literal) => {
            deados_abi::ascii_wide::<{ $text.len() }>($text)
        };
    }
    let directory = wide!("C:\\Windows\\System32\\");
    let path = wide!("C:\\Windows\\System32\\compat32-startup-probe.exe");
    let command = wide!("\"C:\\Windows\\System32\\compat32-startup-probe.exe\" -compat32-startup");
    let mut environment = deados_parameters::environment::Block::<128>::default();
    environment
        .set(&wide!("DEADOS_COMPAT32"), Some(&wide!("probe")))
        .unwrap();
    let mut digits = [0u16; 10];
    let mut first = digits.len();
    let mut value = version[2];
    loop {
        first -= 1;
        digits[first] = (value % 10) as u16 + 48;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    environment
        .set(&wide!("DEADOS_COMPAT32_BUILD"), Some(&digits[first..]))
        .unwrap();
    let mut startup_data = [0; startup::CAPACITY32];
    let placement = startup::build32(
        deados_parameters::Input {
            directory: &directory,
            dll_path: &[],
            image_path: &path,
            command_line: &command,
            window_title: &[],
            desktop: &[],
            shell: &[],
            environment: environment.view().units(),
        },
        Startup32 {
            base: STARTUP,
            image: image.base,
            stack_base: STACK,
            stack_limit: STACK + stack.reserve - stack.commit,
            stack_top: sp + 4,
            version,
            processors: 1,
            process_id: 8,
            thread_id: 12,
        },
        &mut startup_data,
    )
    .expect("PE32 startup serializer");
    regions
        .insert(Region {
            base: STARTUP,
            bytes: placement.bytes as u64,
            kind: RegionKind::ProcessData,
            allocation_protection: Protection::ReadWrite,
        })
        .unwrap();
    let mut other_teb = [0; startup::TEB_BYTES32];
    startup::build_teb32(
        ThreadStartup32 {
            teb: OTHER_TEB,
            peb: u64::from(placement.peb),
            stack_base: OTHER_STACK,
            stack_limit: OTHER_STACK + stack.reserve - stack.commit,
            stack_top: other_sp + 4,
            process_id: 8,
            thread_id: 16,
        },
        &mut other_teb,
    )
    .expect("independent thread startup");
    let mut demand = MappingDemand::new_process_for(LAYOUT);
    for segment in deados_kernel::process::image_segments(&file, image.base) {
        demand.include(segment.base, segment.bytes).unwrap();
    }
    demand
        .include(STACK + stack.reserve - stack.commit, stack.commit)
        .unwrap();
    demand.include(THUNK, PAGE as u64).unwrap();
    demand.include(heap.base, heap.bytes).unwrap();
    demand.include(STARTUP, placement.bytes as u64).unwrap();
    demand
        .include(OTHER_TEB, startup::TEB_BYTES32 as u64)
        .unwrap();
    demand
        .include(OTHER_STACK + stack.reserve - stack.commit, stack.commit)
        .unwrap();
    assert!(memory.commit_available() >= demand.upper_bound());
    let before = memory.statistics();
    let original = physical::current_root();
    let (mut space, entry) = build_space(
        bytes,
        &file,
        memory,
        image,
        stack.commit,
        sp,
        heap.base,
        &startup_data[..placement.bytes],
        &other_teb,
        other_sp,
    )
    .expect("shared compat32 address space");
    assert_eq!(space.layout(), regions.layout());
    let root = space.root();
    let result = (|| -> Result<(), &'static str> {
        let mut serial = crate::drivers::serial::Serial::emergency();
        let valid = |exit: &Exit| {
            exit.cs == 0x23 && exit.ss == 0x2b && exit.fs == 0x53 && exit.root == root
        };
        let run = |address| unsafe { execute(root, address, sp, placement.teb) };
        let returned = run(entry);
        let _ = writeln!(serial, "deados: compat32 PE32 return {returned:x?}");
        if !(valid(&returned)
            && returned.vector == 0x81
            && returned.error == 0
            && returned.eax == 42
            && returned.eip == THUNK + 2
            && returned.esp == sp + 4)
        {
            return Err("PE32 return");
        }
        let expect_fault = |entry, address, error| {
            let exit = run(entry);
            valid(&exit) && exit.vector == 14 && exit.address == address && exit.error == error
        };
        let expect_value = |entry, value| {
            let exit = run(entry);
            valid(&exit) && exit.vector == 0x81 && exit.eax == value
        };
        let stack_page = sp & !4095;
        // The kernel's former low physical home is ordinary, absent user
        // address space: no supervisor mapping exists below the upper half.
        if !expect_fault(THUNK + 16, 0x100000, 4)
            || !expect_fault(THUNK + 32, THUNK, 7)
            || !expect_fault(stack_page, stack_page, 0x15)
            || !expect_fault(THUNK + 112, STACK, 4)
            || !expect_value(THUNK + 48, u64::from(MARKER))
            || !expect_fault(THUNK + 64, SYSTEM_DATA, 7)
            || !expect_value(THUNK + 128, u64::from(placement.teb))
            || !expect_value(THUNK + 144, u64::from(placement.peb))
            || !expect_value(THUNK + 160, 0)
        {
            return Err("compat32 protections or shared data");
        }

        let run_other = |address| unsafe { execute(root, address, other_sp, OTHER_TEB as u32) };
        let other_value = |address, value| {
            let exit = run_other(address);
            valid(&exit) && exit.vector == 0x81 && exit.error == 0 && exit.eax == value
        };
        if !other_value(THUNK + 128, OTHER_TEB)
            || !other_value(THUNK + 144, u64::from(placement.peb))
            || !other_value(THUNK + 176, 16)
            || !expect_value(THUNK + 176, 12)
            || !other_value(THUNK + 192, 0)
            || !other_value(THUNK + 160, u64::from(MARKER))
            || !expect_value(THUNK + 160, 0)
        {
            return Err("independent thread FS state");
        }
        let returned_other = run_other(entry);
        if !(valid(&returned_other)
            && returned_other.vector == 0x81
            && returned_other.eax == 42
            && returned_other.eip == THUNK + 2
            && returned_other.esp == other_sp + 4)
            || !other_value(THUNK + 160, u64::from(MARKER))
            || !expect_value(THUNK + 160, 0)
        {
            return Err("secondary PE32 entry or LastError isolation");
        }
        let _ = writeln!(
            serial,
            "deados: compat32 separate TEBs shared_peb=true independent_stack=true last_error_isolated=true secondary_return=42"
        );
        // Use the same stopped-address-space editor as native processes.
        // These are explicit owner operations, not yet a 32-bit fault handler.
        space
            .edit_dynamic(memory, &mut Physical, |edit| {
                edit.commit_zeroed(heap.base, heap.bytes, Protection::ReadWrite)
            })
            .map_err(|_| "compat32 commit")?;
        if !space.is_demand(heap.base) || !expect_fault(THUNK + 80, heap.base, 4) {
            return Err("nonresident commitment");
        }
        space
            .edit_dynamic(memory, &mut Physical, |edit| {
                edit.materialize(heap.base, Access::Read, &mut Physical)
            })
            .map_err(|_| "compat32 materialize")?;
        if !expect_value(THUNK + 80, 0) {
            return Err("zero-filled page");
        }
        physical::write_user(&space, heap.base, &MARKER.to_le_bytes())
            .map_err(|_| "compat32 private data")?;
        if !expect_value(THUNK + 80, u64::from(MARKER)) {
            return Err("private value");
        }
        space
            .edit_dynamic(memory, &mut Physical, |edit| {
                edit.protect_range(heap.base, heap.bytes, Protection::Read)
            })
            .map_err(|_| "compat32 protection")?;
        if !expect_fault(THUNK + 96, heap.base, 7) {
            return Err("changed page protection");
        }
        space
            .edit_dynamic(memory, &mut Physical, |edit| {
                edit.unmap_range(heap.base, heap.bytes)
            })
            .map_err(|_| "compat32 unmap")?;
        if !expect_fault(THUNK + 80, heap.base, 4) {
            return Err("retired address still mapped");
        }
        regions
            .release(heap.base)
            .map_err(|_| "compat32 reservation release")?;
        let _ = writeln!(
            serial,
            "deados: compat32 FS-backed startup teb={:#x} peb={:#x} parameters={:#x} boot_fs_restored=true",
            placement.teb, placement.peb, placement.parameters
        );
        let _ = writeln!(
            serial,
            "deados: compat32 shared address space tables={} metadata={} pages={} stack_guard=true system_data=true commit_materialize_protect_unmap=true",
            space.table_pages(),
            space.metadata_pages(),
            space.page_count()
        );
        Ok(())
    })();
    assert_eq!(physical::current_root(), original);
    space
        .retire(memory, &mut Physical)
        .expect("retired dynamic compatibility space");
    let after = memory.statistics();
    assert_eq!(after.free_pages, before.free_pages);
    assert_eq!(after.allocated_pages, before.allocated_pages);
    result.expect("compat32 verification");
    let _ = writeln!(
        crate::drivers::serial::Serial::emergency(),
        "deados: compat32 PE32 return=42 ring3=true low_kernel=absent rx_write=denied nx_fetch=denied frames_retired=true"
    );
}
