//! Selected desktop process host. Resources stay with memory/process/USER/GDI;
//! this owner sequences their creation, dispatch and terminal cleanup.
use crate::{
    arch::{
        self,
        physical::{self, Physical},
        user::Context,
    },
    drivers::{clock::Clock, display::Display, input::Controller, serial::Serial},
};
use core::{fmt::Write, mem::MaybeUninit};
use deados_abi as abi;
use deados_kernel::{
    executive::{Scheduler, ThreadId},
    memory::{
        AddressSpace, PageInitializer, PhysicalMemory, Protection, SharedFrame, SpaceBuilder,
    },
    objects::{Handle, HandleFlags, ObjectStore, Reference, Secured},
    power::{Action, Manager, SleepState},
    process::Process,
    registry::{Key as RegistryKey, Registry},
    security::{Descriptor, GenericMapping, Privilege, Sid, Token},
    win32k::{session::Session, user::Cursor},
};
const SLOTS: usize = 6;
const IMAGE_BYTES: usize = 1048576;
const STACK: u64 = 0x700000000;
const PAGE_CAPACITY: usize = 2048;
const TABLE_PAGES: usize = 64;
#[path = "faults.rs"]
mod faults;
#[path = "loader.rs"]
mod loader;
#[path = "snapshot.rs"]
mod snapshot;
#[path = "stack_growth.rs"]
mod stack_growth;
#[repr(C, align(4096))]
#[derive(Clone, Copy)]
struct Tables([[u64; 512]; TABLE_PAGES]);
static mut TABLES: [Tables; SLOTS] = [Tables([[0; 512]; TABLE_PAGES]); SLOTS];
static mut IMAGES: [[u8; IMAGE_BYTES]; SLOTS] = [[0; IMAGE_BYTES]; SLOTS];
// Desktop and application surfaces coexist at the largest admitted mode.
static mut ARENA: [u8; 24 * 1024 * 1024] = [0; 24 * 1024 * 1024];
static mut FONT_SCRATCH: [i32; 8192] = [0; 8192];
// Exclusive unpublished-process staging on the sole, non-reentrant boot CPU.
static mut STARTUP: [u8; deados_kernel::process::startup::CAPACITY] =
    [0; deados_kernel::process::startup::CAPACITY];
#[derive(Debug)]
pub(crate) enum Pending {
    Message(u64),
    Wait { handle: u64, deadline: Option<u64> },
}
#[derive(Debug)]
pub(crate) struct Task {
    pub(crate) registers: Context,
    pub(crate) space: Option<AddressSpace<PAGE_CAPACITY>>,
    pub(crate) regions: deados_kernel::memory::Regions<256>,
    stack: deados_kernel::process::stack::Stack,
    pub(crate) slot: usize,
    pub(crate) pending: Option<Pending>,
}
#[derive(Debug)]
struct ThreadObject {
    id: ThreadId,
    process: Reference,
    owner: Sid,
    exit: Option<i32>,
}
impl Secured for ThreadObject {
    fn descriptor(&self) -> Descriptor<'_> {
        Descriptor {
            owner: self.owner,
            dacl: None,
        }
    }
    fn mapping(&self) -> GenericMapping {
        GenericMapping {
            read: 0x20048,
            write: 0x20437,
            execute: 0x121800,
            all: 0x1fffff,
        }
    }
    fn valid_access(&self) -> u32 {
        0x1fffff
    }
}
pub(crate) struct World {
    memory: PhysicalMemory<'static>,
    shared_data: Option<SharedFrame>,
    pub(crate) processes: ObjectStore<Process<'static, 'static, 16>, SLOTS>,
    thread_objects: ObjectStore<ThreadObject, SLOTS>,
    snapshots: ObjectStore<snapshot::Snapshot, 16>,
    pub(crate) scheduler: Scheduler<Task, SLOTS>,
    pub(crate) registry: Registry<'static, 2>,
    pub(crate) registry_objects: ObjectStore<RegistryKey<'static>, 64>,
    pub(crate) file_objects: ObjectStore<deados_kernel::io::FileDescription<'static>, 64>,
    pub(crate) process_refs: [Option<Reference>; SLOTS],
    thread_refs: [Option<Reference>; SLOTS],
    threads: [Option<ThreadId>; SLOTS],
    used: [bool; SLOTS],
    pub(crate) pids: [u32; SLOTS],
    pub(crate) roles: [usize; SLOTS],
    pub(crate) modules:
        [deados_kernel::process::modules::Catalog<'static, { loader::MODULES }>; SLOTS],
    pub(crate) image_files: [loader::ImageFiles; SLOTS],
    pub(crate) data_modules: [[Option<loader::DataModule>; loader::DATA_MODULES]; SLOTS],
    pub(crate) module_transactions: [Option<loader::Transaction>; SLOTS],
    pub(crate) files: crate::init::files::SystemVolume,
    pub(crate) storage: Option<crate::io::DataVolume>,
    pub(crate) devices: crate::io::Devices,
    pub(crate) boot_environment: deados_parameters::environment::Block<4096>,
    boot_version: [u32; 3],
    verify_registry: bool,
    verify_providers: bool,
    pub(crate) gui: Session<'static>,
    pub(crate) display: Display,
    input: Controller,
    pub(crate) cursor: Cursor,
    pub(crate) clock: Clock,
    cpu_times: [u64; 3], // idle, kernel excluding idle, user, in TSC ticks
    cpu_mode: usize,
    cpu_since: u64,
    cpu_slot: Option<usize>,
    power: Manager,
    sleep: Option<SleepState>,
}
static mut WORLD: MaybeUninit<World> = MaybeUninit::uninit();
/// Sole boot handoff of the memory/device owners and permanent app modules.
pub(crate) unsafe fn run(
    boot: &deados_bootinfo::BootInfo<'static>,
    mut memory: PhysicalMemory<'static>,
    display: Display,
    input: Controller,
    cursor: Cursor,
    services: crate::init::Services,
) -> ! {
    let verify_providers = boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-providers");
    let verify_registry = boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-registry" || v == "verify-storage" || v == "verify-providers");
    let crate::init::Services {
        mut files,
        registry,
        mut devices,
        disk,
    } = services;
    let mut storage =
        unsafe { crate::init::storage::mount(&mut files, disk, core::mem::take(&mut devices.external)) }.expect("owned data volume mount");
    let _ = writeln!(
        Serial::emergency(),
        "deados: persistent storage mounted={}",
        storage.is_some()
    );
    if boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-storage")
    {
        crate::init::storage::verify(
            &mut files,
            storage.as_mut().expect("verification data disk"),
        );
    }
    for path in &crate::init::files::PROGRAMS[..if verify_providers {
        6
    } else if verify_registry {
        5
    } else {
        3
    }] {
        crate::init::files::lookup(&files, path).expect("owned application file");
    }
    let _ = writeln!(
        Serial::emergency(),
        "deados: namespace nodes={} boot_modules=immutable",
        files.entries().count()
    );
    let font =
        crate::init::fonts::load(&files, &registry, unsafe { &mut *(&raw mut FONT_SCRATCH) });
    let _ = writeln!(
        Serial::emergency(),
        "deados: GDI fonts loaded files=8 substitutions=registry"
    );
    let (width, height) = display.dimensions();
    let gui = Session::new(unsafe { &mut *(&raw mut ARENA) }, font, width, height);
    let discovered = arch::power::discover(boot);
    let _ = writeln!(Serial::emergency(), "deados: firmware sleep={discovered:?}");
    let sleep = discovered.ok();
    let clock = Clock::new().expect("platform time owner");
    let boot_version = crate::init::environment::version(&registry);
    let physical_pages = memory.ram_pages() as u64;
    let cpu = core::arch::x86_64::__cpuid(1);
    let mut features = [false; 64];
    features[2] = cpu.edx & (1 << 8) != 0;
    features[3] = cpu.edx & (1 << 23) != 0;
    features[6] = cpu.edx & (1 << 25) != 0;
    features[10] = cpu.edx & (1 << 26) != 0;
    features[12] = true;
    features[14] = cpu.ecx & (1 << 13) != 0;
    let root = deados_abi::ascii_wide::<10>("C:\\Windows");
    let initial = deados_kernel::process::shared_data::initial(
        boot_version,
        &root,
        physical_pages,
        clock.frequency(),
        &features,
    );
    let frame = memory.allocate().expect("system-data frame");
    Physical
        .initialize(frame.address(), &initial)
        .expect("system-data initialization");
    let shared_data = Some(memory.share(frame).expect("system-data shared owner"));
    let world = World {
        memory,
        shared_data,
        processes: ObjectStore::new().unwrap(),
        thread_objects: ObjectStore::new().unwrap(),
        snapshots: ObjectStore::new().unwrap(),
        scheduler: Scheduler::new(),
        boot_environment: crate::init::environment::load(&registry),
        boot_version,
        registry,
        registry_objects: ObjectStore::new().unwrap(),
        file_objects: ObjectStore::new().unwrap(),
        process_refs: core::array::from_fn(|_| None),
        thread_refs: core::array::from_fn(|_| None),
        threads: [None; SLOTS],
        used: [false; SLOTS],
        pids: [0; SLOTS],
        roles: [0; SLOTS],
        modules: [const { deados_kernel::process::modules::Catalog::new() }; SLOTS],
        image_files: [[None; loader::MODULES]; SLOTS],
        data_modules: [[None; loader::DATA_MODULES]; SLOTS],
        module_transactions: [const { None }; SLOTS],
        files,
        storage,
        devices,
        verify_registry,
        verify_providers,
        gui,
        display,
        input,
        cursor,
        clock,
        cpu_times: [0; 3],
        cpu_mode: 1,
        cpu_since: 0,
        cpu_slot: None,
        power: Manager::default(),
        sleep,
    };
    let pointer = (&raw mut WORLD).cast::<World>();
    unsafe {
        pointer.write(world);
    }
    let (root, context) = {
        let world = unsafe { &mut *pointer };
        world
            .spawn(
                if verify_providers {
                    5
                } else if verify_registry {
                    3
                } else {
                    0
                },
                None,
            )
            .expect("initial process");
        world.next()
    };
    unsafe {
        crate::syscall::install(dispatch);
        arch::faults::install_recovery(stack_growth::recover_page_fault);
        arch::faults::install_disposition(faults::terminate);
        arch::user::enter(root, context, deados_kernel::process::startup::TEB)
    }
}
impl World {
    pub(crate) fn terminate_process(
        &mut self,
        caller: usize,
        handle: u64,
        status: i32,
    ) -> Result<(), u32> {
        let target = if handle == u64::MAX {
            caller
        } else {
            if handle > u32::MAX as u64 {
                return Err(0xc0000008);
            }
            let current = self
                .processes
                .inspect(self.process_refs[caller].as_ref().unwrap())
                .unwrap();
            let reference = current
                .handles()
                .reference(Handle::from_raw(handle as u32), 1)
                .map_err(|error| {
                    if error == deados_kernel::objects::Error::AccessDenied {
                        0xc0000022u32
                    } else {
                        0xc0000008u32
                    }
                })?;
            let process = self
                .processes
                .inspect(reference)
                .map_err(|_| 0xc0000024u32)?;
            if matches!(
                process.state(),
                deados_kernel::process::State::Exiting(_)
                    | deados_kernel::process::State::Exited(_)
            ) {
                return Err(0xc0000022);
            }
            self.pids
                .iter()
                .position(|pid| *pid == process.id().raw())
                .filter(|slot| self.threads[*slot].is_some())
                .ok_or(0xc0000022u32)?
        };
        self.exit(target, status);
        Ok(())
    }
    pub(crate) fn process_status(&self, slot: usize, handle: u64) -> Result<(u32, u32, u32), u32> {
        let current = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap();
        let process = if handle == u64::MAX {
            current
        } else {
            if handle > u32::MAX as u64 {
                return Err(0xc0000008);
            }
            let reference = current
                .handles()
                .reference(Handle::from_raw(handle as u32), 0x1000)
                .map_err(|e| {
                    if e == deados_kernel::objects::Error::AccessDenied {
                        0xc0000022u32
                    } else {
                        0xc0000008u32
                    }
                })?;
            self.processes
                .inspect(reference)
                .map_err(|_| 0xc0000024u32)?
        };
        let status = match process.state() {
            deados_kernel::process::State::Exited(status) => status as u32,
            _ => 0x103,
        };
        Ok((
            status,
            process.id().raw(),
            process.parent().map_or(0, |id| id.raw()),
        ))
    }
    pub(crate) fn wait_signaled(&self, slot: usize, handle: u64) -> Result<bool, u32> {
        if handle == u64::MAX {
            return Ok(false);
        }
        if handle > u32::MAX as u64 {
            return Err(0xc0000008);
        }
        let current = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap();
        let reference = current
            .handles()
            .reference(Handle::from_raw(handle as u32), 0x100000)
            .map_err(|e| {
                if e == deados_kernel::objects::Error::AccessDenied {
                    0xc0000022u32
                } else {
                    0xc0000008u32
                }
            })?;
        if let Ok(process) = self.processes.inspect(reference) {
            return Ok(matches!(
                process.state(),
                deados_kernel::process::State::Exited(_)
            ));
        }
        self.thread_objects
            .inspect(reference)
            .map(|thread| thread.exit.is_some())
            .map_err(|_| 0xc0000024)
    }
    pub(crate) fn task(&self, slot: usize) -> &Task {
        self.scheduler
            .context(self.threads[slot].expect("live thread"))
            .expect("thread context")
    }
    pub(crate) fn thread_of_pid(&self, pid: u32) -> Option<u32> {
        let slot = self.pids.iter().position(|p| *p == pid)?;
        self.threads[slot].map(|tid| tid.raw())
    }
    pub(crate) fn task_mut(&mut self, slot: usize) -> &mut Task {
        self.scheduler
            .context_mut(self.threads[slot].expect("live thread"))
            .expect("thread context")
    }
    pub(crate) fn edit_space<R>(
        &mut self,
        slot: usize,
        action: impl FnOnce(
            &mut deados_kernel::memory::SpaceEditor<'_, '_, '_, '_, PAGE_CAPACITY>,
        ) -> Result<R, deados_kernel::memory::SpaceError>,
    ) -> Result<R, deados_kernel::memory::SpaceError> {
        let task = self
            .scheduler
            .context_mut(self.threads[slot].expect("live thread"))
            .expect("thread context");
        // Retire hardware translation before forming any mutable Rust loan
        // of the retained table pool. AddressSpace::edit rechecks retirement.
        deados_kernel::memory::RootRetirement::retire(
            &mut Physical,
            task.space.as_ref().unwrap().root(),
        )?;
        // The published task retains this exact pool until final teardown.
        let tables = unsafe { &mut *(&raw mut TABLES).cast::<Tables>().add(slot) };
        let physical = (&raw mut tables.0) as u64;
        let result = task.space.as_mut().unwrap().edit(
            &mut tables.0,
            physical,
            &mut self.memory,
            &mut Physical,
            action,
        );
        let space = task.space.as_ref().unwrap();
        self.processes
            .inspect_mut(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .accounting
            .mapped(space.page_count(), space.private_page_count());
        result
    }
    pub(crate) fn read<T: Copy>(&self, slot: usize, address: u64) -> Result<T, ()> {
        let mut output = MaybeUninit::<T>::uninit();
        let bytes = unsafe {
            core::slice::from_raw_parts_mut(
                output.as_mut_ptr().cast::<u8>(),
                core::mem::size_of::<T>(),
            )
        };
        physical::read_user(self.task(slot).space.as_ref().unwrap(), address, bytes)
            .map_err(|_| ())?;
        Ok(unsafe { output.assume_init() })
    }
    pub(crate) fn write<T: Copy>(&self, slot: usize, address: u64, value: &T) -> Result<(), ()> {
        let bytes = unsafe {
            core::slice::from_raw_parts((value as *const T).cast::<u8>(), core::mem::size_of::<T>())
        };
        physical::write_user(self.task(slot).space.as_ref().unwrap(), address, bytes)
            .map_err(|_| ())
    }
    pub(crate) fn text(&self, slot: usize, address: u64, units: usize) -> Result<[u16; 512], ()> {
        if units > 512 {
            return Err(());
        }
        let mut output = [0u16; 512];
        let bytes =
            unsafe { core::slice::from_raw_parts_mut(output.as_mut_ptr().cast::<u8>(), units * 2) };
        physical::read_user(self.task(slot).space.as_ref().unwrap(), address, bytes)
            .map_err(|_| ())?;
        Ok(output)
    }
    pub(crate) fn spawn(&mut self, role: usize, parent: Option<usize>) -> Result<abi::Spawned, ()> {
        let path = crate::init::files::PROGRAMS.get(role).ok_or(())?;
        let mut units = [0; 512];
        for (unit, byte) in units.iter_mut().zip(path.bytes()) {
            *unit = byte as u16;
        }
        let node = self
            .files
            .lookup(None, &units[..path.len()], false)
            .map_err(|_| ())?;
        let mut image = [0; 512];
        let relative = self.files.relative_name(node).map_err(|_| ())?;
        image[0] = 67;
        image[1] = 58;
        image[2..2 + relative.len()].copy_from_slice(relative);
        let image = &image[..2 + relative.len()];
        let mut command = [0; 514];
        command[0] = 34;
        command[1..image.len() + 1].copy_from_slice(image);
        command[image.len() + 1] = 34;
        let directory = &image[..image.iter().rposition(|u| *u == 92).ok_or(())? + 1];
        let environment = self.boot_environment.clone();
        self.spawn_image(
            node,
            deados_parameters::Input {
                directory,
                dll_path: &[],
                image_path: image,
                command_line: &command[..image.len() + 2],
                window_title: &[],
                desktop: &[],
                shell: &[],
                environment: environment.view().units(),
            },
            parent,
        )
        .map_err(|_| ())
    }
    pub(crate) fn spawn_image(
        &mut self,
        node: deados_kernel::io::Node<'static>,
        parameters: deados_parameters::Input<'_>,
        parent: Option<usize>,
    ) -> Result<abi::Spawned, u32> {
        if self.power.action().is_some() {
            return Err(1115);
        }
        if let Some(parent) = parent {
            if self
                .processes
                .inspect(self.process_refs[parent].as_ref().ok_or(6u32)?)
                .map_err(|_| 6u32)?
                .handles()
                .available()
                < 2
            {
                return Err(8);
            }
        }
        let slot = self.used.iter().position(|u| !*u).ok_or(8u32)?;
        let token = if let Some(parent) = parent {
            self.processes
                .inspect(self.process_refs[parent].as_ref().unwrap())
                .map_err(|_| 6u32)?
                .token()
                .clone()
        } else {
            let mut token = Token::new(Sid::LOCAL_SYSTEM, 0, 1);
            token.set_privilege(Privilege::Shutdown, false);
            token
        };
        let source = self.files.immutable_bytes(node);
        let role = crate::init::files::PROGRAMS
            .iter()
            .position(|path| {
                crate::init::files::lookup(&self.files, path)
                    .is_some_and(|bytes| source.is_some_and(|source| core::ptr::eq(bytes, source)))
            })
            .unwrap_or(4);
        let buffer = unsafe { &mut *(&raw mut IMAGES).cast::<[u8; IMAGE_BYTES]>().add(slot) };
        let loader::Loaded {
            image,
            catalog,
            stack,
            files,
            bootstrap,
        } = unsafe {
            loader::prepare(&self.files, &self.file_objects, &token, node, slot, buffer)
        }?;
        let mut regions = deados_kernel::memory::Regions::<256>::new();
        for index in 0..catalog.len() {
            let module = catalog.get(index).ok_or(193u32)?;
            regions
                .insert(deados_kernel::memory::Region {
                    base: module.base,
                    bytes: u64::from(module.file.image_bytes),
                    private: false,
                })
                .map_err(|_| 8u32)?;
        }
        regions
            .insert(deados_kernel::memory::Region {
                base: STACK,
                bytes: stack.reserve,
                private: false,
            })
            .map_err(|_| 8u32)?;
        let tables = unsafe { &mut *(&raw mut TABLES).cast::<Tables>().add(slot) };
        let physical = (&raw mut tables.0) as u64;
        let mut builder = SpaceBuilder::<PAGE_CAPACITY>::new(
            &mut tables.0,
            physical,
            physical::kernel_directories(),
            &mut self.memory,
        )
        .map_err(|_| 8u32)?;
        builder
            .system_data(
                self.shared_data.as_ref().expect("system-data owner"),
                physical::system_supervisor_directory(),
            )
            .map_err(|_| 8u32)?;
        builder.image(&image, &mut Physical).map_err(|_| 8u32)?;
        unsafe { loader::map_libraries(&catalog, &mut builder) }.map_err(|_| 8u32)?;
        let startup = unsafe { &mut *(&raw mut STARTUP) };
        let startup_bytes = deados_kernel::process::startup::build(
            parameters,
            image.base(),
            STACK + stack.reserve - stack.commit,
            stack.commit,
            self.boot_version,
            startup,
        )
        .map_err(|_| 8u32)?;
        regions
            .insert(deados_kernel::memory::Region {
                base: deados_kernel::process::startup::BASE,
                bytes: startup_bytes as u64,
                private: false,
            })
            .map_err(|_| 8u32)?;
        for offset in (0..startup_bytes).step_by(4096) {
            builder
                .map(
                    deados_kernel::process::startup::BASE + offset as u64,
                    Protection::ReadWrite,
                    &startup[offset..offset + 4096],
                    &mut Physical,
                )
                .map_err(|_| 8u32)?;
        }
        for offset in (stack.reserve - stack.commit..stack.reserve).step_by(4096) {
            builder
                .map(STACK + offset, Protection::ReadWrite, &[], &mut Physical)
                .map_err(|_| 8u32)?;
        }
        let space = builder.seal();
        let entry = bootstrap;
        let owner = token.user();
        let mut process = match Process::<16>::new(image, token.clone(), None) {
            Ok(process) => process,
            Err(_) => {
                space
                    .retire(&mut self.memory, &mut Physical)
                    .expect("failed process mappings");
                return Err(8);
            }
        };
        process.accounting.created = self.clock.file_time().unwrap_or(0) as u64;
        process
            .accounting
            .mapped(space.page_count(), space.private_page_count());
        let pid = process.id().raw();
        if let Some(parent) = parent {
            process
                .set_parent(
                    self.processes
                        .inspect(self.process_refs[parent].as_ref().unwrap())
                        .unwrap()
                        .id(),
                )
                .expect("unpublished process parent");
            process.replace_error_mode(
                self.processes
                    .inspect(self.process_refs[parent].as_ref().unwrap())
                    .unwrap()
                    .error_mode(),
            );
        }
        let reference = match self.processes.create(process) {
            Ok(reference) => reference,
            Err((_, process)) => {
                space
                    .retire(&mut self.memory, &mut Physical)
                    .expect("failed object mappings");
                drop(process);
                return Err(8);
            }
        };
        let task = Task {
            registers: Context::new(entry, STACK + stack.reserve - 40),
            space: Some(space),
            regions,
            stack: deados_kernel::process::stack::Stack::new(STACK, stack)
                .expect("validated stack reservation"),
            slot,
            pending: None,
        };
        let tid = match self
            .scheduler
            .spawn(&mut self.processes, &reference, task, 8)
        {
            Ok(tid) => tid,
            Err((_, mut task)) => {
                task.space
                    .take()
                    .unwrap()
                    .retire(&mut self.memory, &mut Physical)
                    .expect("failed thread mappings");
                drop(self.processes.release(reference).unwrap());
                return Err(8);
            }
        };
        let retained = match self.processes.retain(&reference) {
            Ok(retained) => retained,
            Err(_) => {
                self.abort_spawn(tid, reference);
                return Err(8);
            }
        };
        let thread_object = match self.thread_objects.create(ThreadObject {
            id: tid,
            process: retained,
            owner,
            exit: None,
        }) {
            Ok(reference) => reference,
            Err((_, thread)) => {
                self.processes.release(thread.process).unwrap();
                self.abort_spawn(tid, reference);
                return Err(8);
            }
        };
        let mut output = abi::Spawned {
            process: 0,
            thread: 0,
            pid,
            tid: tid.raw(),
        };
        if let Some(parent) = parent {
            let parent_ref = self.process_refs[parent].as_ref().unwrap();
            let mut book = core::mem::take(
                self.processes
                    .inspect_mut(parent_ref)
                    .unwrap()
                    .handles_mut(),
            );
            output.process = book
                .open(
                    &mut self.processes,
                    &reference,
                    &token,
                    0x1fffff,
                    HandleFlags::default(),
                )
                .expect("preflighted process handle")
                .raw() as u64;
            output.thread = book
                .open(
                    &mut self.thread_objects,
                    &thread_object,
                    &token,
                    0x1fffff,
                    HandleFlags::default(),
                )
                .expect("preflighted thread handle")
                .raw() as u64;
            *self
                .processes
                .inspect_mut(parent_ref)
                .unwrap()
                .handles_mut() = book;
        }
        let space = self.scheduler.context(tid).unwrap().space.as_ref().unwrap();
        physical::write_user(
            space,
            deados_kernel::process::startup::TEB + 0x40,
            &u64::from(pid).to_le_bytes(),
        )
        .expect("unpublished TEB process ID");
        physical::write_user(
            space,
            deados_kernel::process::startup::TEB + 0x48,
            &u64::from(tid.raw()).to_le_bytes(),
        )
        .expect("unpublished TEB thread ID");
        self.used[slot] = true;
        self.pids[slot] = pid;
        self.roles[slot] = role;
        for (_, node) in files.iter().flatten() {
            self.files
                .retain_image(*node)
                .expect("admitted process image");
        }
        self.image_files[slot] = files;
        self.modules[slot] = catalog;
        self.module_transactions[slot] = Some(loader::Transaction::startup());
        self.threads[slot] = Some(tid);
        self.process_refs[slot] = Some(reference);
        self.thread_refs[slot] = Some(thread_object);
        if let Some(parent) = parent {
            self.gui.allow_startup_foreground(self.pids[parent], pid);
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: desktop PE role={role} pid={pid} tid={} root={:#x}",
            tid.raw(),
            self.task(slot).space.as_ref().unwrap().root()
        );
        Ok(output)
    }
    fn abort_spawn(&mut self, tid: ThreadId, reference: Reference) {
        self.scheduler
            .terminate(&mut self.processes, tid, 0xc000009au32 as i32)
            .expect("unpublished process cancellation");
        let mut retired = self
            .scheduler
            .reap(&mut self.processes, tid)
            .expect("unpublished thread cleanup");
        retired
            .context
            .space
            .take()
            .unwrap()
            .retire(&mut self.memory, &mut Physical)
            .expect("unpublished mappings retired");
        drop(retired.final_process);
        drop(self.processes.release(reference).unwrap());
    }
    fn final_process(&mut self, process: Process<'static, 'static, 16>) {
        let address = process.image().bytes().as_ptr() as usize;
        let base = (&raw const IMAGES) as usize;
        let slot = (address - base) / IMAGE_BYTES;
        assert!(slot < SLOTS);
        drop(process);
        self.modules[slot] = deados_kernel::process::modules::Catalog::new();
        self.module_transactions[slot] = None;
        self.used[slot] = false;
    }
    fn release_thread(&mut self, thread: ThreadObject) {
        if let Some(process) = self
            .processes
            .release(thread.process)
            .expect("thread retains process")
        {
            self.final_process(process);
        }
    }
    pub(crate) fn close(&mut self, slot: usize, handle: Handle, forced: bool) -> Result<(), u32> {
        let reference = self.process_refs[slot].as_ref().unwrap();
        let mut book =
            core::mem::take(self.processes.inspect_mut(reference).unwrap().handles_mut());
        // Restore the book on errors as well as success. An invalid user handle
        // must never drop every other reference owned by this process.
        let result = (|| {
            if forced {
                book.set_flags(handle, HandleFlags::default())
                    .map_err(|_| 0xc0000008u32)?;
            }
            let object = book.reference(handle, 0).map_err(|_| 0xc0000008u32)?;
            if self.processes.inspect(object).is_ok() {
                book.close(&mut self.processes, handle)
                    .map_err(|_| 0xc0000008u32)
            } else if self.registry_objects.inspect(object).is_ok() {
                let _ = book
                    .close(&mut self.registry_objects, handle)
                    .map_err(|_| 0xc0000008u32)?;
                Ok(None)
            } else if self.snapshots.inspect(object).is_ok() {
                let _ = book
                    .close(&mut self.snapshots, handle)
                    .map_err(|_| 0xc0000008u32)?;
                Ok(None)
            } else if self.file_objects.inspect(object).is_ok() {
                if let Some(description) = book
                    .close(&mut self.file_objects, handle)
                    .map_err(|_| 0xc0000008u32)?
                {
                    let node = description.node();
                    let info = self.files.info(node).map_err(|_| 0xc0000008u32)?;
                    let removed = if info.deleted && info.linked && info.descriptions == 1 {
                        self.storage
                            .as_mut()
                            .ok_or(0xc0000185u32)?
                            .store
                            .remove(node.identifier())
                            .map_err(crate::syscall::file::storage_error)
                    } else {
                        Ok(())
                    };
                    self.files.release(node).map_err(|_| 0xc0000008u32)?;
                    removed?;
                }
                Ok(None)
            } else {
                if let Some(thread) = book
                    .close(&mut self.thread_objects, handle)
                    .map_err(|_| 0xc0000008u32)?
                {
                    self.release_thread(thread);
                }
                Ok(None)
            }
        })();
        *self
            .processes
            .inspect_mut(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .handles_mut() = book;
        if let Some(process) = result? {
            self.final_process(process);
        }
        Ok(())
    }
    pub(crate) fn exit(&mut self, slot: usize, status: i32) {
        self.account_cpu(1);
        if self.cpu_slot == Some(slot) {
            self.cpu_slot = None;
        }
        let accounting = &mut self
            .processes
            .inspect_mut(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .accounting;
        accounting.exited = self.clock.file_time().unwrap_or(0) as u64;
        accounting.mapped(0, 0);
        self.gui.remove_owner(self.pids[slot]);
        self.gui.present(&mut self.display, &mut self.cursor);
        while let Some(handle) = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .handles()
            .first()
        {
            self.close(slot, handle, true)
                .expect("process handle cleanup");
        }
        let tid = self.threads[slot].unwrap();
        self.scheduler
            .terminate(&mut self.processes, tid, status)
            .expect("native process termination");
        let task = self.scheduler.context_mut(tid).unwrap();
        task.space
            .take()
            .unwrap()
            .retire(&mut self.memory, &mut Physical)
            .expect("retired process mappings");
        for (_, node) in self.image_files[slot].iter_mut().filter_map(Option::take) {
            self.files
                .release_image(node)
                .expect("retired process image");
        }
        for data in self.data_modules[slot].iter_mut().filter_map(Option::take) {
            self.files
                .release_image(data.node)
                .expect("retired resource file");
        }
        let retired = self.scheduler.reap(&mut self.processes, tid).unwrap();
        if let Some(process) = retired.final_process {
            self.final_process(process);
        }
        let thread_ref = self.thread_refs[slot].take().unwrap();
        let thread = self.thread_objects.inspect_mut(&thread_ref).unwrap();
        assert_eq!(thread.id, tid);
        thread.exit = Some(status);
        if let Some(thread) = self.thread_objects.release(thread_ref).unwrap() {
            self.release_thread(thread);
        }
        let reference = self.process_refs[slot].take().unwrap();
        if let Some(process) = self.processes.release(reference).unwrap() {
            self.final_process(process);
        }
        self.threads[slot] = None;
        let _ = writeln!(
            Serial::emergency(),
            "deados: desktop process exited pid={} status={status} mappings_retired=true",
            self.pids[slot]
        );
        if self.verify_registry && self.roles[slot] == if self.verify_providers { 5 } else { 3 } {
            assert_eq!(
                self.file_objects.statistics().objects,
                0,
                "probe leaves no File descriptions"
            );
            assert_eq!(
                self.file_objects.statistics().references,
                0,
                "probe leaves no File handles"
            );
            assert_eq!(
                self.registry_objects.statistics().objects,
                0,
                "probe leaves no key owners"
            );
            assert_eq!(
                self.registry_objects.statistics().references,
                0,
                "probe leaves no key handles"
            );
            let _ = writeln!(
                Serial::emergency(),
                "deados: {} CPL3 probe status={status} mappings_retired=true keys_released=true",
                if self.verify_providers {
                    "provider DLL"
                } else {
                    "registry"
                }
            );
            arch::stop(if status == 0 { 0x10 } else { 0x11 });
        }
    }
    pub(crate) fn shutdown(&mut self, slot: usize, raw: u64) -> u64 {
        let Ok(action) = Action::from_raw(raw) else {
            return 0xc000000d;
        };
        if action == Action::PowerOff && self.sleep.is_none() {
            return 0xc00000bb;
        }
        let token = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .token();
        if self.power.begin(token, action).is_err() {
            return 0xc0000061;
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: shutdown authorized action={raw}"
        );
        // Retire handles and mappings before the final device flush and handoff.
        for slot in 0..SLOTS {
            if self.threads[slot].is_some() {
                self.exit(slot, 0);
            }
        }
        assert_eq!(
            self.registry_objects.statistics().objects,
            0,
            "all registry key owners retired"
        );
        assert_eq!(
            self.registry_objects.statistics().references,
            0,
            "all registry handles retired"
        );
        assert_eq!(
            self.file_objects.statistics().objects,
            0,
            "all file descriptions retired"
        );
        assert_eq!(
            self.file_objects.statistics().references,
            0,
            "all file handles retired"
        );
        self.devices
            .quiesce(&mut self.display, &mut self.input, self.storage.as_mut());
        let _ = writeln!(Serial::emergency(), "deados: shutdown processes retired");
        arch::power::finish(action, self.sleep)
    }
    pub(crate) fn pump(&mut self) {
        self.update_shared_data();
        self.devices.pump_network(
            self.clock.milliseconds(),
            self.clock.file_time().unwrap_or(0) as u64,
        );
        while let Some(event) = self.input.next() {
            if let deados_kernel::drivers::input::Event::Pointer(pointer) = event {
                let _ = self.cursor.move_relative(
                    &mut self.display,
                    i32::from(pointer.dx),
                    -i32::from(pointer.dy),
                );
            }
            match self.gui.input_at(event, self.clock.milliseconds()) {
                Ok(true) => self.gui.present(&mut self.display, &mut self.cursor),
                Ok(false) => {
                    let _ = self
                        .cursor
                        .set_shape(&mut self.display, self.gui.cursor_shape());
                }
                Err(error) => {
                    let _ = writeln!(Serial::emergency(), "deados: input refused error={error:?}");
                }
            }
        }
        self.gui.tick(self.clock.milliseconds());
        for slot in 0..SLOTS {
            let Some(tid) = self.threads[slot] else {
                continue;
            };
            let pending = self.scheduler.context(tid).unwrap().pending.as_ref();
            if let Some(Pending::Message(address)) = pending {
                let address = *address;
                if let Some(message) = self.gui.receive(self.pids[slot]) {
                    self.write(slot, address, &message)
                        .expect("pending message buffer ownership");
                    let task = self.scheduler.context_mut(tid).unwrap();
                    task.pending = None;
                    task.registers.rax = if message.message == 0x12 { 0 } else { 1 };
                    self.scheduler.wake(self.pids[slot] as u64).unwrap();
                }
            } else if let Some(Pending::Wait { handle, deadline }) = pending {
                let result = match self.wait_signaled(slot, *handle) {
                    Ok(true) => Some(0),
                    Err(error) => Some(error),
                    Ok(false) => deadline
                        .filter(|deadline| self.clock.milliseconds() >= *deadline)
                        .map(|_| 0x102),
                };
                if let Some(status) = result {
                    let task = self.scheduler.context_mut(tid).unwrap();
                    task.pending = None;
                    task.registers.rax = u64::from(status);
                    self.scheduler.wake(self.pids[slot] as u64).unwrap();
                }
            }
        }
    }
    pub(crate) fn next(&mut self) -> (u64, *const Context) {
        loop {
            self.pump();
            if let Some(dispatch) = self.scheduler.dispatch().expect("CPU dispatch") {
                let task = dispatch.context;
                let root = task.space.as_ref().unwrap().root();
                let context = &raw const task.registers;
                self.account_cpu(2);
                return (root, context);
            }
            self.account_cpu(0);
            arch::idle();
            self.account_cpu(1);
        }
    }
    // The sole CPU changes accounting modes only at stopped entry/exit and
    // the scheduler's actual idle interval. Kernel time includes idle in the
    // public API, while these private counters remain disjoint.
    pub(crate) fn account_cpu(&mut self, mode: usize) {
        let now = self.clock.performance_count();
        let elapsed = now.saturating_sub(self.cpu_since);
        self.cpu_times[self.cpu_mode] = self.cpu_times[self.cpu_mode].saturating_add(elapsed);
        if let Some(slot) = self.cpu_slot {
            if let Some(reference) = &self.process_refs[slot] {
                let a = &mut self.processes.inspect_mut(reference).unwrap().accounting;
                if self.cpu_mode == 1 {
                    a.kernel_ticks = a.kernel_ticks.saturating_add(elapsed);
                }
                if self.cpu_mode == 2 {
                    a.user_ticks = a.user_ticks.saturating_add(elapsed);
                }
            }
        }
        if mode == 0 {
            self.cpu_slot = None;
        }
        if mode == 2 {
            self.cpu_slot = self
                .scheduler
                .current_context_mut()
                .ok()
                .map(|task| task.slot);
        }
        self.cpu_since = now;
        self.cpu_mode = mode;
    }
    /// The current no-pagefile profile has a bounded physical allocator and
    /// per-address-space mapping table. Report those actual limits, not host RAM.
    pub(crate) fn memory_status(&self, slot: usize) -> [u64; 6] {
        let stats = self.memory.statistics();
        let total = self.memory.ram_pages() as u64 * 4096;
        let free = stats.free_pages as u64 * 4096;
        let task = self.task(slot);
        let mapped = task.space.as_ref().unwrap().page_count();
        let page_limit = PAGE_CAPACITY.min(stats.free_pages + stats.allocated_pages);
        let commit_available = PAGE_CAPACITY.saturating_sub(mapped).min(stats.free_pages);
        // Regions admits reservations from 4 GiB up to the lower canonical end.
        let virtual_total = (1u64 << 47) - (1u64 << 32);
        [
            total,
            free,
            page_limit as u64 * 4096,
            commit_available as u64 * 4096,
            virtual_total,
            virtual_total.saturating_sub(task.regions.reserved_bytes()),
        ]
    }
    pub(crate) fn performance_info(&self) -> [u64; 13] {
        let stats = self.memory.statistics();
        let live = self.threads.iter().flatten().count() as u64;
        // The initial no-pagefile kernel commits physical frames eagerly.
        // It has no separately managed file cache or pageable/nonpageable
        // NT pool allocator; those counters are zero, not estimates.
        [
            stats.allocated_pages as u64,
            (stats.allocated_pages + stats.free_pages) as u64,
            stats.peak_allocated_pages as u64,
            self.memory.ram_pages() as u64,
            stats.free_pages as u64,
            0,
            0,
            0,
            0,
            4096,
            self.processes
                .bodies()
                .map(|p| p.handles().len() as u64)
                .sum(),
            live,
            live,
        ]
    }
    pub(crate) fn system_times(&mut self) -> [u64; 3] {
        self.account_cpu(1);
        let convert = |ticks: u64| {
            (u128::from(ticks) * 10_000_000 / u128::from(self.clock.frequency())) as u64
        };
        [
            convert(self.cpu_times[0]),
            convert(self.cpu_times[0].saturating_add(self.cpu_times[1])),
            convert(self.cpu_times[2]),
        ]
    }
    pub(crate) fn update_shared_data(&self) {
        let frame = self.shared_data.as_ref().expect("system-data owner");
        let uptime = (u128::from(self.clock.performance_count()) * 10_000_000
            / u128::from(self.clock.frequency())) as u64;
        let wall = self.clock.file_time().expect("clock range") as u64;
        let ticks = uptime / 10_000;
        physical::update_system_data(frame, 0, &(ticks as u32).to_le_bytes());
        for (at, value) in [(8, uptime), (0x14, wall), (0x320, ticks)] {
            let data = deados_kernel::process::shared_data::system_time(value);
            physical::update_system_data(frame, at + 8, &data[8..]);
            physical::update_system_data(frame, at, &data[..4]);
            physical::update_system_data(frame, at + 4, &data[4..8]);
        }
    }
}
unsafe fn dispatch(frame: Context) -> *const Context {
    // Syscalls and CPL3 page-fault recovery borrow only on their stopped CPU
    // entry lanes. Neither lane can interrupt a live mutable runtime borrower.
    let world = unsafe { &mut *(&raw mut WORLD).cast::<World>() };
    unsafe { crate::syscall::session::dispatch(world, frame) }
}
