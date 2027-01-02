//! Selected desktop process host. Resources stay with memory/process/USER/GDI;
//! this owner sequences their creation, dispatch and terminal cleanup.
use crate::{
    arch::{
        self,
        physical::{self, Physical},
        user::Context,
    },
    drivers::{bootlog, clock::Clock, display::Display, input::Controller, serial::Serial},
};
use core::{cell::RefCell, fmt::Write, mem::MaybeUninit};
use deados_abi as abi;
use deados_kernel::{
    executive::{Scheduler, ThreadId},
    memory::{
        AddressSpace, MappingDemand, PageInitializer, PhysicalMemory, Protection, ReadAhead,
        SharedFrame, SpaceBuilder, SpaceError,
    },
    objects::{Handle, HandleFlags, ObjectStore, Reference, Secured},
    power::{Action, Manager, SleepState},
    process::{PriorityClass, Process},
    registry::{Registry, profile::{Opened, Profile}},
    security::{Descriptor, GenericMapping, Privilege, Sid, Token},
    win32k::{session::Session, user::Cursor},
};
// The session owner is constructed once on the BSP. Keep the profile in
// static storage to avoid copying the entire table onto the boot stack.
use deados_kernel::drivers::bluetooth::{Playback, Radio};
static mut RADIO: Radio = Radio::new();
static mut STEREO: Playback = Playback::new();
static mut PROFILE: Profile = Profile::empty();
use crate::syscall::file::streams::{Endpoint, Streams};
static mut STREAMS: Streams = Streams::new();

fn system_affinity() -> u64 {
    (1u64 << arch::smp::online_count()) - 1
}
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_ALL: u32 = 0x1000_0000;
// A browser isolates every site and service in a process of its own. The
// job, pipe, endpoint and overlapped request tables are sized for this many.
const SLOTS: usize = 24;
// The stopped BSP constructs a single session. Keep both live and rollback
// catalogues out of the boot stack, including during World construction.
type Catalogues = [deados_kernel::process::modules::Catalog<'static, { loader::MODULES }>; SLOTS];
type Transactions = [Option<loader::Transaction>; SLOTS];
static mut CATALOGUES: Catalogues = [const { deados_kernel::process::modules::Catalog::new() }; SLOTS];
static mut TRANSACTIONS: Transactions = [const { None }; SLOTS];
// Multiple processes may run worker pools concurrently. Handles to exited
// threads retain their objects independently of scheduler slots.
// A browser session with a renderer and several utility processes needs
// well over 160 live threads.
const THREAD_SLOTS: usize = 512;
const THREAD_OBJECTS: usize = 640;
// Each task includes the thread's TLS slots and pending wait. Keep this
// table out of both the boot stack and the World construction temporary.
type DesktopScheduler = Scheduler<Task, THREAD_SLOTS, { arch::smp::MAX_CPUS }>;
static mut DESKTOP_SCHEDULER: DesktopScheduler = Scheduler::new();
const USER_APC_SLOTS: usize = 16;
// Worker pools and IPC use independent events. The session-wide pool
// must also leave room for the other processes sharing the desktop.
// Some 32-bit runtimes preallocate 4096 independent event handles.
// Leave room for files, threads, and other processes' dispatcher objects.
const HANDLES: usize = 5 * 1024;
const DISPATCHER_OBJECTS: usize = HANDLES + 1024;
// The pool is shared across processes. Independent worker queues need
// separate ports even when each queue only has a single reader.
const COMPLETION_PORTS: usize = 128;
pub(crate) const FILE_OBJECTS: usize = 256;
// A browser scrolling a large page keeps about 250 sections live.
const SECTION_SLOTS: usize = 512;
// A process can map the same section at several independent addresses.
// A browser process maps about 190 views while showing one large page.
const VIEW_SLOTS: usize = 384;
type SectionViews = [[Option<sections::View>; VIEW_SLOTS]; SLOTS];
// Image, section and stack reservations compete with private allocations.
type ProcessRegions = deados_kernel::memory::Regions<2048>;
// The per-page metadata across all section backings exceeds the boot stack.
static mut SECTION_BACKINGS: ObjectStore<sections::Backing, SECTION_SLOTS> = ObjectStore::empty();
const TLS_SLOTS: usize = 1088;
const EXPANSION_SLOTS: usize = TLS_SLOTS - deados_kernel::process::startup::BASE_TLS_SLOTS;
const STACK: u64 = 0x700000000;
// All desktop mappings use sparse physical metadata groups.
const INLINE_MAPPINGS: usize = 0;
#[path = "affinity.rs"]
mod affinity;
#[path = "atoms.rs"]
mod atoms;
#[path = "exception_dispatch.rs"]
mod exception_dispatch;
#[path = "faults.rs"]
mod faults;
#[path = "compositor.rs"]
mod compositor;
#[path = "graphics.rs"]
mod graphics;
#[path = "direct.rs"]
mod direct;
pub(crate) use graphics::check_gpu_memory;
#[path = "render_tile.rs"]
mod render_tile;
#[path = "handles.rs"]
mod handles;
#[path = "image_pool.rs"]
mod image_pool;
#[path = "image_sources.rs"]
mod image_sources;
#[path = "loader.rs"]
mod loader;
#[path = "sections.rs"]
mod sections;
#[path = "process_memory.rs"]
mod process_memory;
#[path = "suspend.rs"]
mod suspend;
#[path = "wifi.rs"]
mod wifi;
#[path = "development.rs"]
mod development;
#[path = "snapshot.rs"]
mod snapshot;
#[path = "requests.rs"]
mod requests;
#[path = "native.rs"]
mod native;
mod tokens;
mod stations;
#[path = "jobs.rs"]
mod jobs;
#[path = "completion.rs"]
mod completion;
mod channels;
mod consoles;
#[path = "multiprocessor.rs"]
mod multiprocessor;
#[path = "stack_growth.rs"]
mod stack_growth;
#[path = "synchronization.rs"]
mod synchronization;
#[path = "threads.rs"]
mod threads;
#[path = "thread_information.rs"]
mod thread_information;
// Desktop and application surfaces coexist at the largest admitted mode.
static mut ARENA: [u8; abi::compositor::ARENA_BYTES] = [0; abi::compositor::ARENA_BYTES];
static mut FONT_SCRATCH: [i32; 8192] = [0; 8192];
// Exclusive unpublished-process staging on the sole, non-reentrant boot CPU.
// One buffer serves both the native and the 32-bit startup block.
const STARTUP_BYTES: usize = {
    use deados_kernel::process::startup::{CAPACITY, CAPACITY32};
    if CAPACITY32 > CAPACITY { CAPACITY32 } else { CAPACITY }
};
static mut STARTUP: [u8; STARTUP_BYTES] = [0; STARTUP_BYTES];
#[derive(Debug)]
pub(crate) enum Pending {
    Composition,
    Scene { fence: u64 },
    Target { args: [u32; 10], deadline: u64 },
    Swap { surface: u32, window: u32, deadline: u64 },
    StreamRead {
        address: u64,
        read: crate::drivers::virtgpu::StreamRead,
        deadline: u64,
    },
    GraphicsFence { ticket: u64, deadline: Option<u64> },
    Frame {
        ticket: u64,
        surface: u32,
        region: deados_kernel::graphics::virtio::Region,
    },
    Message(u64, abi::MessageFilter),
    Wait(synchronization::WaitRequest),
    /// Thread service 13: another thread owns the process loader.
    Loader,
    Address {
        address: u64,
        deadline: Option<u64>,
        sequence: u64,
    },
    Streams(synchronization::StreamWait),
}
#[derive(Debug)]
enum Deferred {
    Syscall,
    PageFault(arch::faults::PageFault),
    /// A CPU exception other than a resolvable page fault; the task's
    /// registers hold the complete interrupted context.
    Exception(arch::faults::UserFault),
}
#[derive(Debug)]
pub(crate) struct Task {
    pub(crate) registers: Context,
    pub(crate) teb: u64,
    tls_vector: u64,
    /// The process's initial thread owns the loader-created stack region.
    pub(crate) primary: bool,
    // Preserve a worker's queue after the desktop thread exits.
    pub(crate) auxiliary_queue: bool,
    pub(crate) last_message: u64,
    stack: deados_kernel::process::stack::Stack,
    pub(crate) slot: usize,
    pub(crate) pending: Option<Pending>,
    pub(crate) affinity: u64,
    deferred: Option<Deferred>,
    pub(crate) error_mode: u32,
    execution_state: deados_kernel::power::ExecutionState,
    user_apcs: [Option<abi::ApcDelivery>; USER_APC_SLOTS],
    tls_expansion: [u64; EXPANSION_SLOTS],
}
/// Only a real WM_QUIT ends GetMessage. Private packets reuse its number.
pub(crate) fn quits(message: &abi::Message) -> bool {
    message.padding == 0 && message.message == 0x12
}
impl Task {
    pub(crate) fn record_message(&mut self, message: &abi::Message) {
        if message.padding == 0 {
            let position = u32::from(message.point.x as u16) | ((message.point.y as u32) << 16);
            self.last_message = u64::from(message.time) | (u64::from(position) << 32);
        }
    }
}
#[derive(Debug)]
pub(crate) struct ProcessRuntime {
    pub(crate) space: Option<AddressSpace<INLINE_MAPPINGS>>,
    pub(crate) regions: ProcessRegions,
    read_ahead: ReadAhead,
    file_read_ahead: ReadAhead,
    stack_layout: deados_kernel::process::StackLayout,
    pub(crate) peb: u64,
    /// Base of the primary thread's stack reservation.
    primary_stack: u64,
    pub(crate) layout: deados_kernel::memory::UserLayout,
    /// ntdll's KiUserExceptionDispatcher, or zero when the process's ntdll
    /// has none and faults end the process.
    pub(crate) dispatcher: u64,
    static_tls: loader::StaticTls,
    tls_mask: [u64; TLS_SLOTS / 64],
    /// SetDllDirectoryW's caller-owned text (address, units), if set.
    pub(crate) dll_directory: Option<(u64, u32)>,
    pub(crate) dll_search: u32,
    pub(crate) shutdown_level: u32,
    pub(crate) memory_priority: u8,
    pub(crate) prohibit_dynamic_code: bool,
    /// Map only images from the system directories as executable.
    pub(crate) system_images_only: bool,
    /// Raise STATUS_INVALID_HANDLE when a call names a handle that is not open.
    pub(crate) strict_handles: bool,
    /// Ends permanently when the primary thread first becomes runnable.
    startup_suspended: bool,
    /// One desktop input queue, plus worker message queues keyed by TID.
    pub(crate) gui_thread: Option<ThreadId>,
    /// GUI operations that were refused at least once.
    refused: u128,
}
impl ProcessRuntime {
    /// Programs use some refusals as an answer, for example to find the end
    /// of a list. The log needs only the first one of each operation.
    /// Numbers that no operation has share the last bit.
    pub(crate) fn first_refusal(&mut self, operation: u64) -> bool {
        let bit = 1 << operation.min(127);
        let first = self.refused & bit == 0;
        self.refused |= bit;
        first
    }
}
struct LiveThread {
    impersonation: Option<Reference>,
    tid: ThreadId,
    slot: usize,
    reference: Reference,
}
#[derive(Debug)]
struct ThreadObject {
    id: ThreadId,
    process: Reference,
    owner: Sid,
    level:u32,
    dacl:[u8;1024],
    exit: Option<i32>,
    priority: i32,
    boost_disabled: bool,
    description: [u16; deados_abi::THREAD_DESCRIPTION_UNITS],
    memory_priority: Option<u8>,
    last_status: u32,
    created: u64,
    exited: u64,
    ticks: [u64; 2],
}
impl Secured for ThreadObject {
    fn write_level(&self) -> u32 {
        self.level
    }
    fn no_read_up(&self) -> bool {
        true
    }
    fn descriptor(&self) -> Descriptor<'_> {
        Descriptor {
            owner: self.owner,
            dacl:{
                let n=u16::from_le_bytes([self.dacl[2],self.dacl[3]]) as usize;
                (n!=0).then(||&self.dacl[..n])
            },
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
// The audio client owns the event reference, independent of the calling
// thread's handle table. Service it only while hardware space is available.
struct AudioEvent {
    owner: u32,
    event: Reference,
    capacity: u32,
    next: u64,
}

impl World {
    pub(crate) fn set_audio_event(&mut self, slot: usize, raw: u64, capacity: u64, input: bool) -> Result<(), ()> {
        let owner = self.pids[slot];
        let idle = if !input && self.stereo.as_ref().is_some_and(|s| s.route()) {
            self.stereo.as_ref().unwrap().can_register(owner)
        } else {
            let (_, device) = self.devices.audio.as_ref().ok_or(())?;
            if input { device.input_registration(owner) } else { device.can_register_event(owner) }
        };
        if !idle || !(480..=abi::AUDIO_FRAMES as u64).contains(&capacity) {
            return Err(());
        }
        let event = self.event_to_signal(slot, raw)?;
        self.clear_audio_event(owner, input);
        self.audio_events[usize::from(input)] = Some(AudioEvent { owner, event, capacity: capacity as u32, next: 0 });
        Ok(())
    }

    /// Retain an event that the process may signal.
    fn event_to_signal(&mut self, slot: usize, raw: u64) -> Result<Reference, ()> {
        let process = self.processes.inspect(self.process_refs[slot].as_ref().unwrap()).unwrap();
        let handle = Handle::from_raw(u32::try_from(raw).map_err(|_| ())?);
        let reference = process.handles().reference(handle, 2).map_err(|_| ())?;
        let state = &self.sync_objects.inspect(reference).map_err(|_| ())?.state;
        if state.kind() != deados_kernel::executive::dispatcher::Kind::Event {
            return Err(());
        }
        self.sync_objects.retain(reference).map_err(|_| ())
    }

    /// Signal this event when a stream of the process changes.
    pub(crate) fn watch_sockets(&mut self, slot: usize, raw: u64) -> Result<(), ()> {
        let event = self.event_to_signal(slot, raw)?;
        self.sync_objects.inspect_mut(&event).unwrap().state.set_event(true).unwrap();
        self.unwatch_sockets(slot);
        self.socket_events[slot] = Some(event);
        Ok(())
    }

    fn unwatch_sockets(&mut self, slot: usize) {
        if let Some(event) = self.socket_events[slot].take() {
            self.sync_objects.release(event).ok().expect("socket event reference");
        }
    }

    /// Wake the programs whose streams or DNS queries changed. The caller
    /// completes their waits afterward, in the device pass.
    pub(crate) fn wake_socket_owners(&mut self, now: u64) {
        let Self { socket_events, socket_changes, sync_objects, pids, devices, loopback, .. } = self;
        let mut wake = |owner: Option<u32>| {
            for (slot, (event, &pid)) in socket_events.iter().zip(pids.iter()).enumerate() {
                if owner.is_some_and(|owner| owner != pid) {
                    continue;
                }
                *socket_changes |= 1 << slot;
                if let Some(event) = event {
                    sync_objects.inspect_mut(event).unwrap().state.set_event(true).unwrap();
                }
            }
        };
        loopback.changes(|owner| wake(Some(owner)));
        for (_, network) in devices.networks.iter_mut().flatten() {
            network.ip.client.changes(now, &mut wake);
        }
        if core::mem::take(&mut devices.network_lost) {
            wake(None);
        }
    }

    pub(crate) fn clear_audio_event(&mut self, owner: u32, input: bool) {
        let slot = &mut self.audio_events[usize::from(input)];
        if slot.as_ref().is_some_and(|e| e.owner == owner) {
            let event = slot.take().unwrap().event;
            self.sync_objects.release(event).ok().expect("PCM event reference");
        }
    }

    fn notify_audio(&mut self) {
        let now = self.clock.milliseconds();
        for (i, slot) in self.audio_events.iter_mut().enumerate() {
            let Some(event) = slot else { continue };
            if now < event.next { continue; }
            let ready = if i == 0 && self.stereo.as_ref().is_some_and(|s| s.route()) {
                self.stereo.as_ref().unwrap().ready(event.owner, event.capacity)
            } else {
                self.devices.audio.as_ref().is_some_and(|(_, device)| {
                    if i == 0 { device.period_ready(event.owner, event.capacity) }
                    else { device.input_ready(event.owner) }
                })
            };
            if ready {
                self.sync_objects.inspect_mut(&event.event).unwrap().state.set_event(true).unwrap();
                event.next = now.saturating_add(10);
            }
        }
    }
}

/// Why a shutdown did not start. `unsaved` means that changes to mapped files
/// could not be written.
pub(crate) struct ShutdownRefusal {
    pub(crate) status: u32,
    pub(crate) unsaved: bool,
}
pub(crate) struct World {
    pub(crate) radio: &'static mut Radio,
    pub(crate) stereo: Option<&'static mut Playback>,
    audio_events: [Option<AudioEvent>; 2],
    socket_events: [Option<Reference>; SLOTS],
    // A bit for each process whose stream waits must be checked.
    socket_changes: u32,
    last_input_poll: Option<u64>,
    last_audio_service: Option<u64>,
    recording: bool,
    // None asks for a pass at the next kernel entry.
    pub(crate) last_network_service: Option<u64>,
    last_cache_service: Option<u64>,
    // Performance count at the end of the newest device pass.
    last_pump: u64,
    memory: PhysicalMemory<'static>,
    shared_data: Option<SharedFrame>,
    image_pool: image_pool::ImagePool,
    image_sources: &'static mut image_sources::ImageSources,
    image_backings: &'static mut ObjectStore<image_sources::ImageBacking, { image_sources::CAPACITY }>,
    staged_images: [Option<loader::StagedImage>; loader::MODULES],
    image_pressure: deados_kernel::memory::ImagePressure,
    image_sweep_start: usize,
    pub(crate) processes: &'static mut ObjectStore<Process<'static, HANDLES>, SLOTS>,
    thread_objects: &'static mut ObjectStore<ThreadObject, THREAD_OBJECTS>,
    sync_objects: &'static mut ObjectStore<synchronization::SyncObject, DISPATCHER_OBJECTS>,
    stations: &'static mut stations::Namespace,
    global_atoms: &'static mut atoms::GlobalAtoms,
    user_names: &'static mut atoms::GlobalAtoms,
    properties: &'static mut atoms::Properties,
    section_objects: &'static mut ObjectStore<sections::Section, SECTION_SLOTS>,
    section_backings: &'static mut ObjectStore<sections::Backing, SECTION_SLOTS>,
    section_views: &'static mut SectionViews,
    deferred_sections: [Option<Reference>; SECTION_SLOTS],
    cache_pressure: deados_kernel::memory::CachePressure,
    cache_sweep_start: usize,
    private_pressure: deados_kernel::memory::PrivatePressure,
    private_sweep_start: usize,
    disk_victim_start: usize,
    snapshots: &'static mut ObjectStore<snapshot::Snapshot, 16>,
    primary_tokens: &'static mut ObjectStore<tokens::Primary, 32>,
    primary_changes:[Option<u64>;SLOTS],
    power_requests: &'static mut ObjectStore<requests::Request, 32>,
    firmware: &'static arch::power::Tables,
    battery: Option<crate::drivers::elitebook::Monitor>,
    firmware_type: deados_bootinfo::Firmware,
    jobs: &'static mut ObjectStore<jobs::Job, 32>,
    endpoints: &'static mut ObjectStore<channels::End, { channels::ENDPOINTS }>,
    channels: &'static mut channels::Channels,
    consoles: &'static mut consoles::Links,
    ports: &'static mut ObjectStore<completion::Port, COMPLETION_PORTS>,
    completions: &'static mut completion::Manager,
    development: bool,
    generator: Option<deados_protection::drbg::Generator>,
    wifi_profiles: wifi::Saved,
    protection_key: Option<[u8; 32]>,
    memberships: [Option<Reference>; SLOTS],
    job_exit: [Option<i32>; SLOTS],
    pub(crate) scheduler: &'static mut DesktopScheduler,
    pub(crate) registry: Registry<'static, 2>,
    pub(crate) registry_objects: ObjectStore<Opened<'static>, 64>,
    pub(crate) profile: &'static mut Profile,
    pub(crate) stream_objects: ObjectStore<Endpoint, 32>,
    pub(crate) streams: &'static mut Streams,
    pub(crate) file_objects: &'static mut ObjectStore<deados_kernel::io::FileDescription<'static>, FILE_OBJECTS>,
    pub(crate) process_refs: [Option<Reference>; SLOTS],
    live_threads: [Option<LiveThread>; THREAD_SLOTS],
    runtimes: [Option<ProcessRuntime>; SLOTS],
    threads: [Option<ThreadId>; SLOTS],
    used: [bool; SLOTS],
    pub(crate) pids: [u32; SLOTS],
    timer_requests: [Option<u32>; SLOTS],
    pub(crate) roles: [usize; SLOTS],
    pub(crate) modules: &'static mut Catalogues,
    image_files: [[Option<loader::OwnedImage>; loader::MODULES]; SLOTS],
    pub(crate) data_modules: [[Option<loader::DataModule>; loader::DATA_MODULES]; SLOTS],
    pub(crate) module_transactions: &'static mut Transactions,
    pub(crate) files: &'static mut crate::init::files::SystemVolume,
    pub(crate) storage: Option<crate::io::DataVolume>,
    // Capturing input buffers is a logical read of the address space,
    // including nonresident private bytes. The stopped BSP exclusively
    // owns the disk; RefCell permits this I/O through a shared World loan.
    paging: Option<RefCell<crate::io::PagingDevice>>,
    pub(crate) loopback: &'static mut deados_kernel::net::loopback::Loopback,
    pub(crate) devices: crate::io::Devices,
    pub(crate) boot_environment: deados_parameters::environment::Block<4096>,
    boot_version: [u32; 3],
    verify_registry: bool,
    verify_providers: bool,
    graphics: graphics::Engine,
    gpu: graphics::Resources,
    compositor: compositor::Service,
    direct: direct::Scanout,
    pub(crate) gui: Session<'static>,
    pub(crate) display: Display,
    input: Option<Controller>,
    pub(crate) cursor: Cursor,
    pub(crate) clock: Clock,
    cpu_times: [u64; 3], // idle, kernel excluding idle, user, in TSC ticks
    cpu_mode: usize,
    cpu_since: u64,
    cpu_slot: Option<usize>,
    cpu_thread: Option<ThreadId>,
    ap_ticks_at_start: [u64; arch::smp::MAX_CPUS],
    ap_user_at_start: [u64; arch::smp::MAX_CPUS],
    prefer_primary: bool,
    address_wait_order: u64,
    power: Manager,
    power_controls: arch::power::Controls,
    deep: Option<(arch::power::s3::Resume, deados_kernel::power::aml::Namespace<'static>)>,
    sleep: Option<SleepState>,
}
// Reached only through `Held`, which proves the World lock.
static mut WORLD: MaybeUninit<World> = MaybeUninit::uninit();
pub(crate) use multiprocessor::{Held, serve_on_ap};

// Keep large fixed stores and their construction temporaries out of the
// long-lived desktop startup frame. Each expansion has its own boot storage.
macro_rules! boot_store {
    ($object:ty, $capacity:expr) => {{
        type Store = ObjectStore<$object, $capacity>;
        static mut STORAGE: Store = Store::empty();
        #[inline(never)]
        unsafe fn initialize() -> &'static mut Store {
            // SAFETY: the boot CPU enters run exactly once, before dispatch.
            let store = unsafe { &mut *(&raw mut STORAGE) };
            store.initialize().unwrap();
            store
        }
        unsafe { initialize() }
    }};
}

/// Sole boot handoff of the memory/device owners and permanent app modules.
pub(crate) unsafe fn run(
    boot: &deados_bootinfo::BootInfo<'static>,
    mut memory: PhysicalMemory<'static>,
    display: Display,
    input: Option<Controller>,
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
        retained,
        deep,
        files,
        registry,
        mut devices,
        disk,
    } = services;
    let [d, e, f, g, paging_disk] = core::mem::take(&mut devices.external);
    bootlog::line(format_args!("deados: boot: mounting storage volumes"));
    let mut storage = unsafe {
        crate::init::storage::mount(
            files,
            disk,
            [d, e, f, g],
            devices.usb.is_some() || devices.sd.is_some() || devices.ehci.iter().any(Option::is_some),
            &mut devices.partitions,
            &mut devices.manager,
            &mut memory,
        )
    };
    if let Some(storage) = storage.as_mut() {
        devices.sync_storage(storage, files, &mut memory, &registry, 0);
        devices.removable.notify = false; // no windows have been created yet
    }
    let paging = paging_disk.map(crate::io::PagingDevice::mount);
    if let Some(device) = &paging {
        if device.slots() != 0 {
            match memory.enable_paging(device.slots()) {
                Ok(()) => {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: paging commitment slots={} pool={} limit={}",
                        device.slots(),
                        memory.disk_pool_pages(),
                        memory.commit_limit()
                    );
                }
                Err(error) => {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: paging commitment disabled {error:?}"
                    );
                }
            }
        }
    }
    bootlog::line(format_args!(
        "deados: persistent C: mounted={}",
        storage.as_ref().is_some_and(|s| s.store.borrow().has_boot())
    ));
    if boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "verify-storage")
    {
        crate::init::storage::verify(
            files,
            storage.as_mut().expect("verification data disk"),
            &mut memory,
        );
    }
    for path in &crate::init::files::PROGRAMS[..if verify_providers {
        6
    } else if verify_registry {
        5
    } else {
        3
    }] {
        crate::init::files::lookup(files, path).expect("owned application file");
    }
    let _ = writeln!(
        Serial::emergency(),
        "deados: namespace nodes={} boot_modules=immutable",
        files.entries().count()
    );
    bootlog::line(format_args!("deados: boot: loading desktop fonts"));
    let font =
        crate::init::fonts::load(files, &registry, unsafe { &mut *(&raw mut FONT_SCRATCH) });
    let _ = writeln!(
        Serial::emergency(),
        "deados: GDI fonts loaded files=8 substitutions=registry"
    );
    let (width, height) = display.dimensions();
    bootlog::line(format_args!("deados: boot: initializing graphical session"));
    let gui = Session::new(unsafe { &mut *(&raw mut ARENA) }, font, width, height);
    bootlog::line(format_args!("deados: boot: discovering ACPI power control"));
    static mut TABLES: arch::power::Tables = arch::power::Tables::new();
    // Single boot owner. The session only borrows immutable captured data.
    let firmware = unsafe { &mut *(&raw mut TABLES) };
    static mut BLOCKS: arch::power::Blocks = arch::power::Blocks::new();
    // SAFETY: sole boot owner. The captured definition blocks stay
    // immutable for the lifetime of every borrowed AML method.
    let blocks = unsafe { &mut *(&raw mut BLOCKS) };
    let discovered = arch::power::discover(boot, firmware, blocks, deep.is_some(), &retained);
    let _ = writeln!(
        Serial::emergency(),
        "deados: firmware sleep={:?}",
        discovered.as_ref().map(|(sleep, _)| sleep)
    );
    let (sleep, hooks) = match discovered {
        Ok((sleep, hooks)) => (Some(sleep), hooks),
        Err(_) => (None, None),
    };
    let deep = deep.zip(hooks);
    if boot
        .command()
        .split_ascii_whitespace()
        .any(|v| v == "qemu-s3")
    {
        let _ = writeln!(
            Serial::emergency(),
            "deados: S3 profile admitted={}",
            deep.is_some()
        );
    }
    let mut battery =
        crate::drivers::elitebook::Monitor::start(devices.elitebook_lpc, firmware, boot);
    bootlog::line(format_args!("deados: boot: calibrating platform clock"));
    let clock = Clock::new().expect("platform time owner");
    clock.publish();
    let power_controls = arch::power::Controls::start(firmware, battery.is_some(), sleep, &clock);
    if let Some(monitor) = &mut battery {
        monitor.refresh(&clock);
    }
    let boot_version = crate::init::environment::version(&registry);
    let physical_pages = memory.ram_pages() as u64;
    let cpu = core::arch::x86_64::__cpuid(1);
    let mut features = [false; 64];
    features[2] = cpu.edx & (1 << 8) != 0;
    features[3] = cpu.edx & (1 << 23) != 0;
    features[6] = cpu.edx & (1 << 25) != 0;
    features[8] = cpu.edx & (1 << 4) != 0; // RDTSC
    features[9] = true; // Long mode requires PAE.
    features[10] = cpu.edx & (1 << 26) != 0;
    features[12] = true;
    features[13] = cpu.ecx & 1 != 0; // SSE3
    features[14] = cpu.ecx & (1 << 13) != 0;
    features[28] = cpu.ecx & (1 << 30) != 0; // RDRAND
    features[32] = core::arch::x86_64::__cpuid(0x80000001).edx & (1 << 27) != 0; // RDTSCP
    features[36] = cpu.ecx & (1 << 9) != 0; // SSSE3
    features[37] = cpu.ecx & (1 << 19) != 0; // SSE4.1
    features[38] = cpu.ecx & (1 << 20) != 0; // SSE4.2
    let root = deados_abi::ascii_wide::<10>("C:\\Windows");
    let initial = deados_kernel::process::shared_data::initial(
        boot_version,
        &root,
        physical_pages,
        clock.frequency(),
        &features,
        arch::smp::online_count(),
    );
    let frame = memory.allocate().expect("system-data frame");
    Physical
        .initialize(frame.address(), &initial)
        .expect("system-data initialization");
    let shared_data = Some(memory.share(frame).expect("system-data shared owner"));
    let world = World {
        // SAFETY: single desktop and BSP owner, as for PROFILE.
        radio: unsafe { &mut *(&raw mut RADIO) },
        stereo: Some(unsafe { &mut *(&raw mut STEREO) }),
        audio_events: [None, None],
        socket_events: [const { None }; SLOTS],
        socket_changes: 0,
        last_input_poll: None,
        last_audio_service: None,
        recording: false,
        last_network_service: None,
        last_cache_service: None,
        last_pump: 0,
        graphics: graphics::Engine::new(Default::default()),
        // The current private service admits one page per texture window.
        gpu: graphics::Resources::new(64 * 4096, 32 * 4096),
        memory,
        shared_data,
        image_pool: unsafe { image_pool::ImagePool::new() },
        image_sources: {
            static mut SOURCES: image_sources::ImageSources = image_sources::ImageSources::new();
            // The sole boot session retains this table until shutdown.
            unsafe { &mut *(&raw mut SOURCES) }
        },
        image_backings: boot_store!(image_sources::ImageBacking, { image_sources::CAPACITY }),
        staged_images: [const { None }; loader::MODULES],
        image_pressure: deados_kernel::memory::ImagePressure::default(),
        image_sweep_start: 0,
        processes: {
            static mut PROCESSES: ObjectStore<Process<'static, HANDLES>, SLOTS> = ObjectStore::empty();
            // SAFETY: the boot CPU hands this storage to the sole World.
            unsafe { &mut *(&raw mut PROCESSES) }
        },
        thread_objects: boot_store!(ThreadObject, THREAD_OBJECTS),
        sync_objects: {
            static mut DISPATCH: ObjectStore<synchronization::SyncObject, DISPATCHER_OBJECTS> =
                ObjectStore::empty();
            // SAFETY: the same sole owner. Avoid a large boot-stack temporary.
            unsafe { &mut *(&raw mut DISPATCH) }
        },
        stations: unsafe { stations::boot() },
        global_atoms: unsafe { atoms::boot_table() },
        user_names: unsafe { atoms::boot_user_names() },
        properties: unsafe { atoms::boot_properties() },
        loopback: {
            use deados_kernel::net::loopback::Loopback;
            static mut LOCAL: Loopback = Loopback::empty();
            // SAFETY: the boot CPU hands this storage to the sole World.
            unsafe { &mut *(&raw mut LOCAL) }
        },
        section_objects: {
            static mut SECTIONS: ObjectStore<sections::Section, SECTION_SLOTS> = ObjectStore::empty();
            // SAFETY: the boot CPU constructs the only World before dispatch.
            unsafe { &mut *(&raw mut SECTIONS) }
        },
        // SAFETY: the boot CPU constructs the only World before dispatch.
        section_backings: unsafe { &mut *(&raw mut SECTION_BACKINGS) },
        section_views: {
            static mut VIEWS: SectionViews = [const { [const { None }; VIEW_SLOTS] }; SLOTS];
            // SAFETY: the boot CPU hands this storage to the sole World.
            unsafe { &mut *(&raw mut VIEWS) }
        },
        deferred_sections: core::array::from_fn(|_| None),
        cache_pressure: deados_kernel::memory::CachePressure::default(),
        cache_sweep_start: 0,
        private_pressure: deados_kernel::memory::PrivatePressure::default(),
        private_sweep_start: 0,
        disk_victim_start: 0,
        snapshots: boot_store!(snapshot::Snapshot, 16),
        primary_tokens: boot_store!(tokens::Primary, 32),
        primary_changes:[None;SLOTS],
        power_requests: boot_store!(requests::Request, 32),
        jobs: boot_store!(jobs::Job, 32),
        endpoints: boot_store!(channels::End, { channels::ENDPOINTS }),
        consoles: {
            static mut LINKS: consoles::Links = consoles::Links::new();
            // The BSP is the only owner of the stopped session.
            unsafe { &mut *(&raw mut LINKS) }
        },
        channels: {
            static mut CHANNELS: channels::Channels = channels::Channels::new();
            // The BSP is the only owner of the stopped session.
            unsafe { &mut *(&raw mut CHANNELS) }
        },
        ports: boot_store!(completion::Port, COMPLETION_PORTS),
        completions: {
            static mut IO: completion::Manager = completion::Manager::new();
            // The BSP is the only owner of the stopped session.
            unsafe { &mut *(&raw mut IO) }
        },
        development: boot.command().split_ascii_whitespace().any(|arg| arg == "dev-lab"),
        generator: devices.wifi_rng.take(),
        wifi_profiles: wifi::Saved::new(boot),
        protection_key: None,
        memberships: core::array::from_fn(|_| None),
        job_exit: [None; SLOTS],
        firmware,
        battery,
        firmware_type: boot.firmware(),
        // SAFETY: the boot CPU constructs the only World before dispatch.
        scheduler: unsafe { &mut *(&raw mut DESKTOP_SCHEDULER) },
        boot_environment: crate::init::environment::load(&registry),
        boot_version,
        registry,
        registry_objects: ObjectStore::new().unwrap(),
        profile: {
            let profile = unsafe { &mut *(&raw mut PROFILE) };
            profile.open(1, &abi::ascii_wide::<8>("Software"), true).unwrap();
            profile
        },
        stream_objects: ObjectStore::new().unwrap(),
        streams: unsafe { &mut *(&raw mut STREAMS) },
        file_objects: {
            static mut FILES: ObjectStore<deados_kernel::io::FileDescription<'static>, FILE_OBJECTS> =
                ObjectStore::empty();
            // SAFETY: the boot CPU constructs the only World before dispatch.
            unsafe { &mut *(&raw mut FILES) }
        },
        process_refs: core::array::from_fn(|_| None),
        live_threads: core::array::from_fn(|_| None),
        runtimes: core::array::from_fn(|_| None),
        threads: [None; SLOTS],
        used: [false; SLOTS],
        pids: [0; SLOTS],
        timer_requests: [None; SLOTS],
        roles: [0; SLOTS],
        modules: unsafe { &mut *(&raw mut CATALOGUES) },
        image_files: [const { [const { None }; loader::MODULES] }; SLOTS],
        data_modules: [[None; loader::DATA_MODULES]; SLOTS],
        module_transactions: unsafe { &mut *(&raw mut TRANSACTIONS) },
        files,
        storage,
        paging: paging.map(RefCell::new),
        devices,
        verify_registry,
        verify_providers,
        compositor: compositor::Service::new(boot),
        direct: direct::Scanout::default(),
        gui,
        display,
        input,
        cursor,
        clock,
        cpu_times: [0; 3],
        cpu_mode: 1,
        cpu_since: 0,
        cpu_slot: None,
        cpu_thread: None,
        ap_ticks_at_start: arch::smp::worker_ticks(),
        ap_user_at_start: arch::smp::user_ticks(),
        prefer_primary: true,
        address_wait_order: 0,
        power: Manager::default(),
        power_controls,
        deep,
        sleep,
    };
    unsafe {
        (&raw mut WORLD).cast::<World>().write(world);
    }
    let (root, context, teb) = {
        let mut held = Held::owner();
        let world = held.world();
        if world.development && world.generator.is_none() && core::arch::x86_64::__cpuid(1).ecx & (1 << 30) == 0 {
            world.generator = world.lab_generator();
            let _ = writeln!(
                Serial::emergency(),
                "deados: lab seed advanced={}",
                world.generator.is_some()
            );
        }
        bootlog::line(format_args!("deados: boot: creating initial user process"));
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
        if !verify_registry {
            world.start_compositor();
        }
        bootlog::line(format_args!(
            "deados: boot: desktop process ready; handing off display"
        ));
        if boot
            .command()
            .split_ascii_whitespace()
            .any(|v| v == "verbose-boot")
        {
            crate::init::start_scanout(&mut world.display, &mut world.cursor);
        }
        World::next(&mut held)
    };
    unsafe {
        crate::syscall::install(dispatch);
        arch::user::install_timer(timer_dispatch, work_dispatch);
        arch::faults::install_recovery(stack_growth::recover_page_fault);
        arch::faults::install_disposition(faults::dispose);
        arch::user::enter(root, context, teb)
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
    pub(crate) fn task(&self, slot: usize) -> &ProcessRuntime {
        self.runtimes[slot].as_ref().expect("live process runtime")
    }
    pub(crate) fn queue_route(&self, slot: usize, tid: ThreadId) -> u32 {
        if self.task(slot).gui_thread.is_some_and(|primary| primary != tid)
            || self.scheduler.context(tid).is_ok_and(|task| task.auxiliary_queue)
        {
            tid.raw()
        } else {
            0
        }
    }
    pub(crate) fn process_of_thread(&self, tid: u32) -> Option<usize> {
        let thread = self.live_threads.iter().flatten().find(|thread| thread.tid.raw() == tid)?;
        Some(thread.slot)
    }
    pub(crate) fn thread_of_pid(&self, pid: u32) -> Option<u32> {
        let slot = self.pids.iter().position(|p| *p == pid)?;
        self.runtimes[slot]
            .as_ref()?
            .gui_thread
            .or(self.threads[slot])
            .map(|tid| tid.raw())
    }
    pub(crate) fn task_mut(&mut self, slot: usize) -> &mut ProcessRuntime {
        self.runtimes[slot].as_mut().expect("live process runtime")
    }
    fn thread_count(&self, slot: usize) -> usize {
        self.live_threads
            .iter()
            .flatten()
            .filter(|t| t.slot == slot)
            .count()
    }
    pub(crate) fn edit_space<R>(
        &mut self,
        slot: usize,
        action: impl FnOnce(
            &mut deados_kernel::memory::SpaceEditor<'_, '_, '_, '_, INLINE_MAPPINGS>,
        ) -> Result<R, deados_kernel::memory::SpaceError>,
    ) -> Result<R, deados_kernel::memory::SpaceError> {
        self.edit_space_paged(slot, |editor, _| action(editor))
    }
    fn edit_space_paged<R>(
        &mut self,
        slot: usize,
        action: impl FnOnce(
            &mut deados_kernel::memory::SpaceEditor<'_, '_, '_, '_, INLINE_MAPPINGS>,
            Option<&mut crate::io::PagingDisk>,
        ) -> Result<R, deados_kernel::memory::SpaceError>,
    ) -> Result<R, deados_kernel::memory::SpaceError> {
        let task = self.runtimes[slot].as_mut().expect("live process runtime");
        // The root owns every hardware table capability and retires
        // all CPU translations before granting the editor.
        let paging = self.paging.as_mut().and_then(|p| p.get_mut().ready());
        let result =
            task.space
                .as_mut()
                .unwrap()
                .edit_dynamic(&mut self.memory, &mut Physical, |editor| {
                    action(editor, paging)
                });
        let (resident, private) = task.space.as_mut().unwrap().accounting_pages();
        self.processes
            .inspect_mut(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .accounting
            .mapped(resident, private);
        self.update_job_memory(slot);
        result
    }
    /// Materialize a demand-zero page while AP slices of the process keep
    /// running. `Ok(false)`: another backing; use a stopped edit instead.
    pub(crate) fn materialize_demand(
        &mut self,
        slot: usize,
        address: u64,
        access: deados_kernel::memory::Access,
    ) -> Result<bool, SpaceError> {
        let task = self.runtimes[slot].as_mut().expect("live process runtime");
        let space = task.space.as_mut().unwrap();
        let result =
            space.materialize_demand_live(&mut self.memory, address, access, &mut Physical);
        let (resident, private) = space.accounting_pages();
        self.processes
            .inspect_mut(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .accounting
            .mapped(resident, private);
        self.update_job_memory(slot);
        result
    }
    /// A stopped loader edit borrows the image index separately from the
    /// physical owner and address space. Accounting still follows exactly
    /// the leaf capabilities that survive the edit.
    fn edit_image_space<R>(
        &mut self,
        slot: usize,
        action: impl FnOnce(
            &mut deados_kernel::memory::SpaceEditor<'_, '_, '_, '_, INLINE_MAPPINGS>,
            &mut image_pool::ImagePool,
            &crate::init::files::SystemVolume,
            Option<&crate::io::DataVolume>,
        ) -> Result<R, SpaceError>,
    ) -> Result<R, SpaceError> {
        let task = self.runtimes[slot].as_mut().expect("live process runtime");
        let pool = &mut self.image_pool;
        let result =
            task.space
                .as_mut()
                .unwrap()
                .edit_dynamic(&mut self.memory, &mut Physical, |editor| {
                    action(editor, pool, &self.files, self.storage.as_ref())
                });
        let (resident, private) = task.space.as_mut().unwrap().accounting_pages();
        self.processes
            .inspect_mut(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .accounting
            .mapped(resident, private);
        self.update_job_memory(slot);
        result
    }
    /// Source data, table and ownership pages use ordinary RAM, never
    /// the paging pool. Reclaim toward their exact noncontiguous demand.
    fn allocate_source_snapshot(
        &mut self,
        bytes: usize,
    ) -> Result<arch::snapshot::WritableSnapshot, u32> {
        let pages = self.image_sources.required_pages(bytes).ok_or(8u32)?;
        let mut result = self.image_sources.allocate(&mut self.memory, bytes);
        if matches!(
            result,
            Err(SpaceError::Physical(
                deados_kernel::memory::Error::Exhausted
            ))
        ) {
            let reclaimed = self.reclaim_cache_for(pages, 0, None)
                + self.reclaim_images_for(pages, 64, "source");
            if reclaimed != 0 {
                result = self.image_sources.allocate(&mut self.memory, bytes);
            }
        }
        result.map_err(|_| 8)
    }
    /// Capture a new source after its shared backing has acquired the file
    /// lease. Reuse is possible only through a live backing reference.
    fn capture_image_source(
        &mut self,
        node: deados_kernel::io::Node<'static>,
    ) -> Result<deados_pe::File<'static>, u32> {
        if let Some(bytes) = self.files.immutable_bytes(node) {
            return deados_pe::File::parse(bytes).map_err(|_| 193);
        }
        let info = self.files.info(node).map_err(|_| 126u32)?;
        let length = usize::try_from(info.length.ok_or(126u32)?).map_err(|_| 8u32)?;
        if length == 0 {
            return Err(193);
        }
        if !self.image_sources.has_slot() {
            return Err(8);
        }
        let mut bitmap = [0u8; 2048];
        // Disk executable metadata discovery retains a 64 MiB input limit.
        // The normal 1 MiB arena is reused;
        // larger inputs borrow and return a temporary physical run.
        if info.linked && self.files.data(node).is_err() {
            if self.storage.is_some() {
                let bitmap = bitmap
                    .get_mut(..length.div_ceil(4096).div_ceil(8))
                    .ok_or(8u32)?;
                if length > deados_kernel::io::fs::STAGING_BYTES {
                    return self.capture_large_disk_image(node, length, bitmap);
                }
                let bytes = self.storage.as_mut().unwrap().stage_image_metadata(node, length, bitmap)?;
                // Reclaim only cache/image frames, without staging IO;
                // no other operation can overwrite the borrowed staging.
                let mut snapshot = self.allocate_source_snapshot(bytes)?;
                let source = &self.storage.as_ref().unwrap().scratch[..length];
                if deados_pe::pack_discovered_metadata(source, bitmap, snapshot.bytes_mut())
                    .is_err()
                {
                    self.image_sources.discard(&mut self.memory, snapshot);
                    return Err(193);
                }
                let pages = bitmap.iter().map(|b| b.count_ones() as usize).sum();
                return unsafe {
                    self.image_sources
                        .insert(&mut self.memory, node, snapshot, length, Some(pages))
                };
            }
            return Err(126);
        }
        // Writable in-memory files still need a complete immutable loan.
        let mut snapshot = self.allocate_source_snapshot(length)?;
        let output = snapshot.bytes_mut();
        let copied = if let Ok(bytes) = self.files.data(node) {
            if bytes.len() == length {
                output.copy_from_slice(bytes);
                true
            } else {
                false
            }
        } else {
            self.storage
                .as_ref()
                .is_some_and(|store| store.copy_published(&self.files, node, output).is_ok())
        };
        if !copied {
            self.image_sources.discard(&mut self.memory, snapshot);
            return Err(126);
        }
        unsafe {
            self.image_sources
                .insert(&mut self.memory, node, snapshot, length, None)
        }
    }
    /// Large files need addressable discovery scratch, not a permanently
    /// reserved source buffer. Return the exclusive run on every outcome
    /// before publishing a compact snapshot. Only the marked raw pages are read.
    fn capture_large_disk_image(
        &mut self,
        node: deados_kernel::io::Node<'static>,
        length: usize,
        bitmap: &mut [u8],
    ) -> Result<deados_pe::File<'static>, u32> {
        let pages = length.div_ceil(4096);
        let mut allocation = self.memory.allocate_run(pages);
        if matches!(allocation, Err(deados_kernel::memory::Error::Exhausted)) {
            let reclaimed = self.reclaim_cache_for(pages, 0, None)
                + self.reclaim_images_for(pages, 64, "large-source-staging");
            if reclaimed != 0 {
                allocation = self.memory.allocate_run(pages);
            }
        }
        let run = allocation.map_err(|_| 8u32)?;
        let result = (|| -> Result<arch::snapshot::WritableSnapshot, u32> {
            // SAFETY: the run exclusively owns these RAM pages, reached through
            // the kernel physical window.
            // Initialize all bytes before creating a Rust slice; no DMA or
            // user address space receives the loan. Only marked pages are used.
            let staging = unsafe {
                let address = crate::arch::physical::window::<u8>(run.address());
                core::ptr::write_bytes(address, 0, length);
                core::slice::from_raw_parts_mut(address, length)
            };
            let bytes = self.storage.as_mut().ok_or(126u32)?
                .stage_large_image_metadata(node, staging, bitmap)?;
            let mut snapshot = self.allocate_source_snapshot(bytes)?;
            if deados_pe::pack_discovered_metadata(staging, bitmap, snapshot.bytes_mut()).is_err() {
                self.image_sources.discard(&mut self.memory, snapshot);
                return Err(193);
            }
            Ok(snapshot)
        })();
        self.memory.release_run(run).expect("temporary image staging");
        let _ = writeln!(
            Serial::emergency(),
            "deados: large image staging file={:#x} bytes={length} temporary_pages={pages} released=true",
            node.identifier()
        );
        let snapshot = result?;
        let selected = bitmap.iter().map(|b| b.count_ones() as usize).sum();
        unsafe {
            self.image_sources.insert(&mut self.memory, node, snapshot, length, Some(selected))
        }
    }

    /// Acquire a shared immutable image backing. A native section or a
    /// staged/committed loader module owns one reference; only the backing
    /// owns the underlying volume lease, independent of file handles.
    fn acquire_image_backing(
        &mut self,
        node: deados_kernel::io::Node<'static>,
    ) -> Result<(Reference, deados_pe::File<'static>), u32> {
        if let Some(reference) = self
            .image_backings
            .retain_where(|image| image.node.same_file(node))
            .map_err(|_| 8u32)?
        {
            let image = *self
                .image_backings
                .inspect(&reference)
                .expect("retained image");
            self.image_sources.report_reuse(node);
            return Ok((reference, image.file));
        }
        self.files.retain_image(node).map_err(|_| 5u32)?;
        let result = self
            .ensure_lazy_file(node)
            .map_err(crate::syscall::process::lookup_status)
            .and_then(|()| self.capture_image_source(node))
            .and_then(|file| {
                self.image_backings
                    .create(image_sources::ImageBacking { node, file })
                    .map(|reference| (reference, file))
                    .map_err(|_| 8u32)
            });
        if result.is_err() {
            self.files
                .release_image(node)
                .expect("failed image backing");
        }
        result
    }

    fn release_image_backing(&mut self, reference: Reference) {
        if let Some(image) = self
            .image_backings
            .release(reference)
            .expect("retained image backing")
        {
            self.files
                .release_image(image.node)
                .expect("retired image backing");
        }
    }

    fn prune_image_sources(&mut self) {
        // Retire snapshots only at transaction boundaries, after temporary
        // catalogue copies and removed mappings have finished using them.
        let backings = &self.image_backings;
        unsafe {
            self.image_sources.prune(&mut self.memory, |node| {
                backings.bodies().any(|image| image.node.same_file(node))
            });
        }
    }

    /// A candidate DLL's COFF machine from its headers alone, or None when
    /// they cannot be read. The module search passes over other machines
    /// without capturing their images.
    fn image_machine(&self, node: deados_kernel::io::Node<'static>) -> Option<u16> {
        let mut header = [0u8; 1024];
        let count = if let Ok(bytes) = self.files.data(node) {
            let count = bytes.len().min(header.len());
            header[..count].copy_from_slice(&bytes[..count]);
            count
        } else {
            let length = self.files.info(node).ok()?.length?;
            let count = usize::try_from(length).ok()?.min(header.len());
            self.storage
                .as_ref()?
                .read_direct(node, 0, &mut header[..count])
                .ok()?;
            count
        };
        let header = &header[..count];
        if header.get(..2)? != b"MZ" {
            return None;
        }
        let at = u32::from_le_bytes(header.get(0x3c..0x40)?.try_into().ok()?) as usize;
        if header.get(at..at.checked_add(4)?)? != b"PE\0\0" {
            return None;
        }
        Some(u16::from_le_bytes(header.get(at + 4..at + 6)?.try_into().ok()?))
    }

    fn stage_loader_image(
        &mut self,
        node: deados_kernel::io::Node<'static>,
    ) -> Result<deados_pe::File<'static>, u32> {
        let index = self
            .staged_images
            .iter()
            .position(Option::is_none)
            .ok_or(8u32)?;
        let (reference, file) = self.acquire_image_backing(node)?;
        // Process admission selects the layout from the executable machine;
        // a catalogue refuses dependencies for another machine.
        if !matches!(file.machine(), deados_pe::Machine::Amd64 | deados_pe::Machine::I386) {
            let _ = writeln!(
                Serial::emergency(),
                "deados: execution machine {:?} recognized but unsupported", file.machine()
            );
            self.release_image_backing(reference);
            return Err(193);
        }
        self.staged_images[index] = Some(loader::StagedImage { node, reference });
        Ok(file)
    }

    fn loader_file_plan(&self, slot: usize) -> loader::ImageFiles {
        core::array::from_fn(|index| {
            self.image_files[slot][index].as_ref().map(|entry| {
                let image = self
                    .image_backings
                    .inspect(&entry.reference)
                    .expect("mapped image");
                (entry.base, image.node)
            })
        })
    }

    /// All new references were admitted before mapping, so publication
    /// transfers ownership without a fallible allocation or file open.
    fn publish_loader_images(&mut self, slot: usize, files: loader::ImageFiles) {
        for (base, node) in files.into_iter().flatten() {
            if self.image_files[slot]
                .iter()
                .flatten()
                .any(|entry| entry.base == base)
            {
                continue;
            }
            let staged = self
                .staged_images
                .iter_mut()
                .find(|entry| {
                    entry
                        .as_ref()
                        .is_some_and(|image| image.node.same_file(node))
                })
                .and_then(Option::take)
                .expect("staged module backing");
            let entry = self.image_files[slot]
                .iter_mut()
                .find(|entry| entry.is_none())
                .expect("admitted module capacity");
            *entry = Some(loader::OwnedImage {
                base,
                reference: staged.reference,
            });
        }
        assert!(self.staged_images.iter().all(Option::is_none));
    }

    fn finish_loader_images(&mut self) {
        // Failed admission or mapping rolls back all unpublished references.
        for index in 0..self.staged_images.len() {
            if let Some(image) = self.staged_images[index].take() {
                self.release_image_backing(image.reference);
            }
        }
        self.prune_image_sources();
    }

    fn pending_image_source(
        &self,
        slot: usize,
        address: u64,
    ) -> Result<
        (
            deados_kernel::io::Node<'static>,
            u64,
            deados_pe::File<'static>,
        ),
        SpaceError,
    > {
        let page = address & !4095;
        let space = self.task(slot).space.as_ref().unwrap();
        if !space.is_image_pending(page) && space.image_data_pending(page).is_none() {
            return Err(SpaceError::Initialization);
        }
        let catalog = &self.modules[slot];
        for index in 0..catalog.len() {
            let module = catalog.get(index).unwrap();
            let Some(rva) = page
                .checked_sub(module.base)
                .and_then(|r| u32::try_from(r).ok())
            else {
                continue;
            };
            if rva >= module.file.image_bytes {
                continue;
            }
            let entry = self.image_files[slot]
                .iter()
                .flatten()
                .find(|entry| entry.base == module.base)
                .ok_or(SpaceError::Initialization)?;
            let image = self
                .image_backings
                .inspect(&entry.reference)
                .map_err(|_| SpaceError::Initialization)?;
            return Ok((image.node, u64::from(rva), image.file));
        }
        self.section_image_source(slot, page)
            .ok_or(SpaceError::Initialization)
    }
    fn read_image_bytes(
        &self,
        node: deados_kernel::io::Node<'static>,
        file: deados_pe::File<'static>,
        rva: u64,
        within: usize,
        output: &mut [u8],
    ) -> Result<(), SpaceError> {
        loader::read_source_bytes(
            &self.files,
            self.storage.as_ref(),
            node,
            file,
            rva as u32,
            within,
            output,
            true,
        )
    }
    pub(crate) fn resolve_image_page(
        &mut self,
        slot: usize,
        address: u64,
        access: deados_kernel::memory::Access,
    ) -> Result<(), SpaceError> {
        let (node, rva, file) = self.pending_image_source(slot, address)?;
        let mut page = [0; 4096];
        self.read_image_bytes(node, file, rva, 0, &mut page)?;
        let attempt = |world: &mut Self| {
            world.edit_image_space(slot, |editor, pool, _, _| {
                editor.attach_image(
                    address,
                    access,
                    &page,
                    &mut Physical,
                    |memory, protection, bytes| pool.loan(memory, node, rva, protection, bytes),
                )
            })
        };
        let mut result = attempt(self);
        if result.is_err() {
            self.prune_image_pool();
            if matches!(
                result,
                Err(SpaceError::Physical(
                    deados_kernel::memory::Error::Exhausted
                ))
            ) && self.reclaim_commit_metadata(1)
            {
                result = attempt(self);
                if result.is_err() {
                    self.prune_image_pool();
                }
            }
        }
        result
    }
    /// First reads may attach an immutable original initializer to a
    /// separately charged COW leaf. First writes and index exhaustion
    /// initialize exclusively private frames without taking a shared loan.
    pub(super) fn resolve_image_data(
        &mut self,
        slot: usize,
        address: u64,
        access: deados_kernel::memory::Access,
        protected_start: u64,
        protected_end: u64,
    ) -> Result<bool, SpaceError> {
        use deados_kernel::memory::Access;
        let space = self.task(slot).space.as_ref().unwrap();
        if !space.permits(address, 1, access) {
            return Err(SpaceError::Initialization);
        }
        let disk = space
            .image_data_pending(address)
            .ok_or(SpaceError::Initialization)?;
        let (node, rva, file) = self.pending_image_source(slot, address)?;
        let mut bytes = [0; 4096];
        self.read_image_bytes(node, file, rva, 0, &mut bytes)?;
        if access == Access::Read {
            let result = self.edit_image_space(slot, |editor, pool, _, _| {
                let before = pool.counts();
                let result = editor.attach_image_copy(
                    address,
                    access,
                    &bytes,
                    |memory, protection, bytes| pool.loan(memory, node, rva, protection, bytes),
                );
                if matches!(result, Ok(true)) {
                    pool.report("writable", before);
                }
                result
            });
            match result {
                Ok(true) => return Ok(true),
                Ok(false) => {}
                Err(error) => {
                    self.prune_image_pool();
                    if !matches!(
                        error,
                        SpaceError::Physical(deados_kernel::memory::Error::Exhausted)
                    ) {
                        return Err(error);
                    }
                }
            }
        }
        if disk {
            self.ensure_image_disk_frame(slot, protected_start, protected_end)?;
        }
        self.edit_space(slot, |editor| {
            editor.attach_image_data(address, access, &bytes, &mut Physical)
        })
    }
    fn ensure_image_disk_frame(
        &mut self,
        slot: usize,
        start: u64,
        end: u64,
    ) -> Result<(), SpaceError> {
        if self.memory.disk_frame_available() == 0 {
            self.reclaim_cache_for(1, 0, None);
            if self.memory.disk_frame_available() == 0 {
                self.replace_disk_frame(slot, start, end)?;
            }
        }
        Ok(())
    }
    /// A write must retire the read-only alias before giving any caller
    /// a physical output pointer. Disk replacement protects adjacent
    /// output pages and never reads an untouched reserved slot.
    pub(super) fn resolve_image_copy(
        &mut self,
        slot: usize,
        address: u64,
        start: u64,
        end: u64,
    ) -> Result<bool, SpaceError> {
        use deados_kernel::memory::Access;
        let space = self.task(slot).space.as_ref().unwrap();
        let disk = space
            .image_copy(address)
            .ok_or(SpaceError::Initialization)?;
        if !space.permits(address, 1, Access::Write) {
            return Err(SpaceError::Initialization);
        }
        if disk {
            self.ensure_image_disk_frame(slot, start, end)?;
        }
        let result = self.edit_space(slot, |editor| {
            editor.materialize(address, Access::Write, &mut Physical)
        });
        self.prune_image_pool();
        result
    }
    pub(super) fn prune_image_pool(&mut self) {
        self.image_pool.prune(&mut self.memory);
    }
    /// Detach clean mappings before releasing the index's final PFN loan.
    /// Other running-space aliases keep their own counted reference; the
    /// number of retired virtual leaves need not equal reclaimed frames.
    pub(super) fn trim_image_pages(
        &mut self,
        slot: usize,
        budget: usize,
        second_chance: bool,
    ) -> Result<(usize, usize), SpaceError> {
        let ordinary = self.memory.commit_available();
        let result = self.edit_space(slot, |editor| {
            editor.trim_image_limited(budget, second_chance)
        });
        if !matches!(result, Ok(0)) {
            self.prune_image_pool();
        }
        let reclaimed = self.memory.commit_available().saturating_sub(ordinary);
        result.map(|detached| (detached, reclaimed))
    }

    /// Each pressure pass protects recently accessed leaves, clears their A
    /// bit and rotates between processes. Only the final alias returns a
    /// shared frame to the allocator; the budget bounds detached leaves.
    fn reclaim_images_for(&mut self, target: usize, budget: usize, reason: &str) -> usize {
        let before = self.memory.commit_available();
        if budget == 0 || before >= target {
            return 0;
        }
        let start = self.image_sweep_start;
        let mut detached = 0;
        for i in 0..SLOTS {
            let slot = (start + i) % SLOTS;
            self.image_sweep_start = (slot + 1) % SLOTS;
            if self.runtimes[slot].is_none() {
                continue;
            }
            match self.trim_image_pages(slot, budget - detached, true) {
                Ok((count, _)) => detached += count,
                Err(error) => {
                    let _ = writeln!(Serial::emergency(), "deados: image trim refused {error:?}");
                    break;
                }
            }
            if detached >= budget || self.memory.commit_available() >= target {
                break;
            }
        }
        let reclaimed = self.memory.commit_available().saturating_sub(before);
        if detached != 0 || reclaimed != 0 {
            let _ = writeln!(
                Serial::emergency(),
                "deados: image pressure reason={reason} detached={detached} reclaimed={reclaimed} ordinary={before} budget={budget}"
            );
        }
        reclaimed
    }
    fn maintain_image_pressure(&mut self) {
        let ordinary = self.memory.commit_available();
        let budget = self.image_pressure.budget(
            self.clock.milliseconds(),
            self.memory.statistics().free_pages,
            ordinary,
        );
        self.reclaim_images_for(ordinary.saturating_add(budget), budget, "periodic");
    }
    pub(super) fn page_in_private(
        &mut self,
        slot: usize,
        address: u64,
        access: deados_kernel::memory::Access,
    ) -> Result<bool, deados_kernel::memory::SpaceError> {
        use deados_kernel::memory::{SpaceError, speculative_budget};
        let page = address & !4095;
        let task = self.task(slot);
        let space = task.space.as_ref().unwrap();
        if !space.permits(address, 1, access) {
            return Err(SpaceError::Initialization);
        }
        if !space.disk_pending(address) {
            return Ok(false);
        }
        let stored = space.paging_slot(page).is_some();
        let region = task.regions.containing(page, 4096).filter(|r| r.private());
        let direction = region.and_then(|r| task.read_ahead.direction(r.base, page));
        let budget = speculative_budget(
            self.memory.commit_available(),
            self.memory.disk_frame_available(),
        );
        let run = if stored && budget != 0 {
            region.zip(direction).and_then(|(r, direction)| {
                space
                    .stored_run(page, access, r.base..r.end(), direction, budget + 1)
                    .and_then(|run| run.neighbors(direction))
            })
        } else {
            None
        };
        if self.memory.disk_frame_available() == 0 {
            // Required faults retain their existing replacement policy.
            // Speculative neighbors never trigger a replacement.
            self.reclaim_cache_for(1, 0, None);
            if self.memory.disk_frame_available() == 0 {
                self.replace_disk_frame(
                    slot,
                    page.saturating_sub(4096),
                    page.saturating_add(8192),
                )?;
            }
        }
        let (loaded, extra) = self.edit_space_paged(slot, |editor, paging| {
            let disk = paging.ok_or(SpaceError::PagingIo)?;
            // Resolve the demanded page independently. A speculative
            // neighbor's I/O failure must not turn a good demand into an
            // in-page exception, or mask the demanded page's own failure.
            let loaded = editor.page_in_private(address, access, disk, &mut Physical)?;
            let extra = if loaded {
                match run {
                    Some(run) => match editor.page_in_stored_run(run, access, disk) {
                        Ok(count) => count,
                        Err(error) => {
                            let _ = writeln!(
                                Serial::emergency(),
                                "deados: paging read-ahead refused base={:#x} pages={} {error:?}",
                                run.base,
                                run.pages
                            );
                            0
                        }
                    },
                    None => 0,
                }
            } else {
                0
            };
            Ok((loaded, extra))
        })?;
        let prediction = &mut self.task_mut(slot).read_ahead;
        if let Some(region) = region.filter(|_| stored && loaded) {
            prediction.record(region.base, page, direction, extra);
        } else {
            prediction.reset();
        }
        Ok(loaded)
    }

    /// Required kernel output admission can group consecutive stored pages
    /// within the validated destination range, but never speculate past it.
    fn page_in_private_range(
        &mut self,
        slot: usize,
        address: u64,
        access: deados_kernel::memory::Access,
        protected_start: u64,
        protected_end: u64,
    ) -> Result<usize, deados_kernel::memory::SpaceError> {
        use deados_kernel::memory::{Direction, PAGE_IN_BATCH, SpaceError};
        let space = self.task(slot).space.as_ref().unwrap();
        if !space.permits(address, 1, access) {
            return Err(SpaceError::Initialization);
        }
        if !space.disk_pending(address) {
            return Ok(0);
        }
        if self.memory.disk_frame_available() == 0 {
            self.reclaim_cache_for(1, 0, None);
            if self.memory.disk_frame_available() == 0 {
                self.replace_disk_frame(slot, protected_start, protected_end)?;
            }
        }
        let task = self.task(slot);
        let page = address & !4095;
        let run = task
            .regions
            .containing(page, 4096)
            .filter(|r| r.private())
            .and_then(|region| {
                task.space.as_ref().unwrap().stored_run(
                    page,
                    access,
                    region.base.max(protected_start)..region.end().min(protected_end),
                    Direction::Forward,
                    self.memory.disk_frame_available().min(PAGE_IN_BATCH),
                )
            });
        self.edit_space_paged(slot, |editor, paging| {
            let disk = paging.ok_or(SpaceError::PagingIo)?;
            if let Some(run) = run.filter(|r| r.pages > 1) {
                editor.page_in_stored_run(run, access, disk)
            } else {
                editor
                    .page_in_private(address, access, disk, &mut Physical)
                    .map(usize::from)
            }
        })
    }
    /// Replace one resident disk commitment using its already owned slot.
    /// No new slot is required even when the disk commit limit is exhausted.
    /// Never evict a page of the output range being prepared by the caller.
    fn replace_disk_frame(
        &mut self,
        target: usize,
        start: u64,
        end: u64,
    ) -> Result<(), deados_kernel::memory::SpaceError> {
        use deados_kernel::memory::{PrivateVictim, SpaceError};
        for second_chance in [true, false] {
            let first = self.disk_victim_start;
            for i in 0..SLOTS {
                let slot = (first + i) % SLOTS;
                self.disk_victim_start = (slot + 1) % SLOTS;
                if self.runtimes[slot].is_none() {
                    continue;
                }
                let count = self.edit_space_paged(slot, |editor, paging| {
                    editor.trim_private_limited(
                        paging.ok_or(SpaceError::PagingIo)?,
                        1,
                        second_chance,
                        PrivateVictim::Disk,
                        |page| slot != target || !(start..end).contains(&page),
                    )
                })?;
                if count != 0 {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: paging pool replace pid={}",
                        self.pids[slot]
                    );
                    return Ok(());
                }
            }
        }
        Err(SpaceError::Capacity)
    }
    pub(super) fn trim_private_pages(
        &mut self,
        slot: usize,
    ) -> Result<usize, deados_kernel::memory::SpaceError> {
        if self.memory.disk_pool_pages() == 0 {
            return Ok(0);
        }
        self.edit_space_paged(slot, |editor, paging| match paging {
            Some(paging) => editor.trim_private(paging),
            None => Ok(0),
        })
    }
    /// A private commit also needs pinned mapping and table frames. If the
    /// first admission ran out of ordinary RAM, make a bounded attempt to
    /// reclaim it before retrying. Pool-only eviction cannot supply ordinary
    /// RAM, so prefer borrowed disk residents and then RAM commitments.
    pub(crate) fn reclaim_commit_metadata(&mut self, requested_pages: usize) -> bool {
        use deados_kernel::memory::{PrivateVictim, SpaceError};
        const BUDGET: usize = 32;
        let before = self.memory.commit_available();
        let deficit = requested_pages.saturating_sub(self.memory.private_commit_available());
        let target = before.saturating_add(deficit.max(BUDGET));
        // Published clean PFNs need neither paging I/O nor alias edits.
        let clean = self.reclaim_cache_for(target, 0, None)
            + self.reclaim_images_for(target, 64, "admission");
        if self.memory.commit_available() >= target {
            return clean != 0;
        }
        if self.memory.disk_pool_pages() == 0 {
            return clean != 0;
        }
        let before_private = self.memory.commit_available();
        let mut remaining = BUDGET;
        for kind in [PrivateVictim::Disk, PrivateVictim::Ram] {
            for second_chance in [true, false] {
                let start = self.private_sweep_start;
                for i in 0..SLOTS {
                    let slot = (start + i) % SLOTS;
                    let available = if kind == PrivateVictim::Disk {
                        self.memory.borrowed_disk_pages()
                    } else {
                        self.memory.paging_available()
                    };
                    let count = remaining.min(available);
                    if count == 0 {
                        break;
                    }
                    self.private_sweep_start = (slot + 1) % SLOTS;
                    if self.runtimes[slot].is_none() {
                        continue;
                    }
                    let result = self.edit_space_paged(slot, |editor, paging| {
                        editor.trim_private_limited(
                            paging.ok_or(SpaceError::PagingIo)?,
                            count,
                            second_chance,
                            kind,
                            |_| true,
                        )
                    });
                    match result {
                        Ok(count) => remaining -= count,
                        Err(_) => return self.memory.commit_available() > before,
                    }
                }
            }
        }
        let reclaimed = self
            .memory
            .commit_available()
            .saturating_sub(before_private);
        if reclaimed != 0 {
            let _ = writeln!(
                Serial::emergency(),
                "deados: private commit metadata reclaimed={reclaimed}"
            );
        }
        self.memory.commit_available() > before
    }
    fn maintain_private_pressure(&mut self) {
        use deados_kernel::memory::{PrivatePressure, PrivateVictim, SpaceError};
        if self.memory.disk_pool_pages() == 0 {
            return;
        }
        let now = self.clock.milliseconds();
        let free = self.memory.statistics().free_pages;
        let ordinary = self.memory.commit_available();
        let budget = self.private_pressure.budget(
            now,
            free,
            ordinary,
            self.memory.paging_available(),
            self.memory.disk_resident_pages(),
            self.memory.borrowed_disk_pages(),
        );
        if budget == 0 {
            return;
        }
        let kind =
            if PrivatePressure::physical_pressure(free) || self.memory.borrowed_disk_pages() != 0 {
                PrivateVictim::Any
            } else {
                PrivateVictim::Ram
            };
        let mut remaining = budget;
        let start = self.private_sweep_start;
        for i in 0..SLOTS {
            let slot = (start + i) % SLOTS;
            self.private_sweep_start = (slot + 1) % SLOTS;
            if self.runtimes[slot].is_none() {
                continue;
            }
            let result = self.edit_space_paged(slot, |editor, paging| {
                editor.trim_private_limited(
                    paging.ok_or(SpaceError::PagingIo)?,
                    remaining,
                    true,
                    kind,
                    |_| true,
                )
            });
            match result {
                Ok(count) => {
                    remaining -= count;
                    if remaining == 0 {
                        break;
                    }
                }
                Err(error) => {
                    // A failed write may have followed successful retirements
                    // in this batch. Stop this sweep rather than exceed budget.
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: private pressure writeback refused {error:?}"
                    );
                    break;
                }
            }
        }
        let reclaimed = self.memory.statistics().free_pages.saturating_sub(free);
        if reclaimed != 0 {
            let _ = writeln!(
                Serial::emergency(),
                "deados: private pressure paged={reclaimed} free={free} ordinary={ordinary} budget={budget} slots={}",
                self.memory.paging_used_pages(),
            );
        }
    }
    pub(crate) fn capture_user(
        &self,
        slot: usize,
        address: u64,
        bytes: &mut [u8],
    ) -> Result<(), deados_kernel::memory::SpaceError> {
        physical::read_user_with(
            self.task(slot).space.as_ref().unwrap(),
            address,
            bytes,
            |at, output| {
                if let Some(page) = self.task(slot).space.as_ref().unwrap().paging_slot(at) {
                    use deados_kernel::memory::SpaceError;
                    self.paging
                        .as_ref()
                        .ok_or(SpaceError::PagingIo)?
                        .try_borrow_mut()
                        .map_err(|_| SpaceError::PagingIo)?
                        .ready()
                        .ok_or(SpaceError::PagingIo)?
                        .capture(page, (at & 4095) as usize, output)
                } else if self.task(slot).space.as_ref().unwrap().is_image_pending(at)
                    || self
                        .task(slot)
                        .space
                        .as_ref()
                        .unwrap()
                        .image_data_pending(at)
                        .is_some()
                {
                    let (node, rva, file) = self.pending_image_source(slot, at)?;
                    self.read_image_bytes(node, file, rva, (at & 4095) as usize, output)
                } else {
                    self.read_pending_section(slot, at, output)
                }
            },
        )
    }
    pub(crate) fn user_aliases(
        &self,
        slot: usize,
        a: u64,
        an: usize,
        b: u64,
        bn: usize,
    ) -> Result<bool, deados_kernel::memory::SpaceError> {
        physical::user_aliases(
            self.task(slot).space.as_ref().unwrap(),
            a,
            an,
            b,
            bn,
            |av, ac, bv, bc| self.pending_aliases(slot, av, ac, bv, bc),
        )
    }
    pub(crate) fn read<T: Copy>(&self, slot: usize, address: u64) -> Result<T, ()> {
        let mut output = MaybeUninit::<T>::uninit();
        let bytes = unsafe {
            core::slice::from_raw_parts_mut(
                output.as_mut_ptr().cast::<u8>(),
                core::mem::size_of::<T>(),
            )
        };
        self.capture_user(slot, address, bytes).map_err(|_| ())?;
        Ok(unsafe { output.assume_init() })
    }
    /// Read consecutive system call arguments, from number `first` on. Later
    /// ones than the registers hold are on the caller's stack.
    pub(crate) fn args<const N: usize>(
        &self,
        slot: usize,
        frame: &Context,
        first: usize,
    ) -> Result<[u64; N], ()> {
        if first >= Context::REGISTER_ARGUMENTS {
            return self.read(slot, frame.arg_address(first).ok_or(())?);
        }
        let mut result = [0; N];
        for (index, value) in (first..).zip(&mut result) {
            *value = if index < Context::REGISTER_ARGUMENTS {
                frame.arg(index)
            } else {
                self.read(slot, frame.arg_address(index).ok_or(())?)?
            };
        }
        Ok(result)
    }
    pub(crate) fn arg(&self, slot: usize, frame: &Context, index: usize) -> Result<u64, ()> {
        self.args(slot, frame, index).map(|[value]| value)
    }
    /// Set what the current thread's system call returns.
    pub(crate) fn set_result(&mut self, value: u64) {
        let task = self.scheduler.current_context_mut().unwrap();
        task.registers.set_result(value);
    }
    /// Resolve a checked destination before a kernel copy or service publishes
    /// output. Materialization is serialized with other root edits.
    pub(crate) fn prepare_user_write(
        &mut self,
        slot: usize,
        address: u64,
        bytes: u64,
    ) -> Result<(), ()> {
        use deados_kernel::memory::Access;
        self.prepare_user_access(slot, address, bytes, Access::Write)
    }

    /// The residency service also faults in readable private allocations
    /// without requiring write permission or breaking copy-on-write.
    pub(crate) fn prepare_user_access(
        &mut self,
        slot: usize,
        address: u64,
        bytes: u64,
        access: deados_kernel::memory::Access,
    ) -> Result<(), ()> {
        let space = self.task(slot).space.as_ref().unwrap();
        if !space
            .access_needs_materialization(address, bytes, access)
            .ok_or(())?
        {
            return Ok(());
        }
        let end = address.checked_add(bytes).ok_or(())?;
        let start = address & !4095;
        let needed = space.disk_pages_in_range(start, end);
        let deficit = needed.saturating_sub(self.memory.disk_resident_capacity());
        if deficit != 0 {
            self.reclaim_cache_for(
                self.memory.commit_available().saturating_add(deficit),
                0,
                None,
            );
        }
        if needed > self.memory.disk_resident_capacity() {
            // The operation must keep the entire admitted output range
            // resident. Elastic loans may extend the guaranteed pool, but
            // never consume pending ordinary commitments.
            return Err(());
        }
        let mut attached = 0u32;
        let mut page = address & !4095;
        while page < end {
            if self
                .task(slot)
                .space
                .as_ref()
                .unwrap()
                .image_data_pending(page)
                .is_some()
            {
                if self
                    .resolve_image_data(slot, page, access, start, end)
                    .map_err(|_| ())?
                {
                    attached = attached.saturating_add(1);
                }
            } else if self
                .task(slot)
                .space
                .as_ref()
                .unwrap()
                .image_copy(page)
                .is_some()
            {
                if self
                    .resolve_image_copy(slot, page, start, end)
                    .map_err(|_| ())?
                {
                    attached = attached.saturating_add(1);
                }
            } else if self.task(slot).space.as_ref().unwrap().disk_pending(page) {
                let count = self
                    .page_in_private_range(slot, page, access, start, end)
                    .map_err(|_| ())?;
                attached = attached.saturating_add(count as u32);
                if count != 0 {
                    page += count as u64 * 4096;
                    continue;
                }
            } else if self
                .task(slot)
                .space
                .as_ref()
                .unwrap()
                .is_section_pending(page)
            {
                self.resolve_section_page(slot, page, access)
                    .map_err(|_| ())?;
                attached = attached.saturating_add(1);
            }
            page += 4096;
        }
        let count = self
            .edit_space(slot, |editor| {
                let mut count = 0u32;
                let mut at = address & !4095;
                while at < end {
                    if editor.materialize(at, access, &mut Physical)? {
                        count = count.saturating_add(1);
                    }
                    at += 4096;
                }
                Ok(count)
            })
            .map_err(|_| ())?;
        let accounting = &mut self
            .processes
            .inspect_mut(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .accounting;
        accounting.faults = accounting
            .faults
            .saturating_add(count)
            .saturating_add(attached);
        Ok(())
    }

    pub(crate) fn copy_to_user(
        &mut self,
        slot: usize,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), ()> {
        self.prepare_user_write(slot, address, bytes.len() as u64)?;
        physical::write_user(self.task(slot).space.as_ref().unwrap(), address, bytes)
            .map_err(|_| ())
    }

    pub(crate) fn write<T: Copy>(
        &mut self,
        slot: usize,
        address: u64,
        value: &T,
    ) -> Result<(), ()> {
        let bytes = unsafe {
            core::slice::from_raw_parts((value as *const T).cast::<u8>(), core::mem::size_of::<T>())
        };
        self.copy_to_user(slot, address, bytes)
    }
    pub(crate) fn text(&self, slot: usize, address: u64, units: usize) -> Result<[u16; 512], ()> {
        if units > 512 {
            return Err(());
        }
        let mut output = [0u16; 512];
        let bytes =
            unsafe { core::slice::from_raw_parts_mut(output.as_mut_ptr().cast::<u8>(), units * 2) };
        self.capture_user(slot, address, bytes).map_err(|_| ())?;
        Ok(output)
    }
    /// The attempt owns all its tentative mappings and must roll them back
    /// before returning an error. Only physical exhaustion can request a
    /// retry; invalid images, address conflicts and hard limits keep their
    /// original errors. The cache reclaimer never modifies the loader graph.
    pub(super) fn loader_mapping<R>(
        &mut self,
        kind: &str,
        demand: MappingDemand,
        mut attempt: impl FnMut(&mut Self, bool) -> Result<R, SpaceError>,
    ) -> Result<R, SpaceError> {
        let before = self.image_pool.counts();
        if self.memory.commit_available() < demand.ordinary_minimum(self.memory.paging_available())
        {
            let reclaimed = self.reclaim_cache_for(
                demand.ordinary_bound(self.memory.paging_available()),
                0,
                None,
            ) + self.reclaim_images_for(
                demand.ordinary_bound(self.memory.paging_available()),
                64,
                "loader",
            );
            if reclaimed != 0 {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: loader admission kind={kind} data={} bound={} reclaimed={reclaimed} phase=preflight",
                    demand.ordinary_minimum(self.memory.paging_available()),
                    demand.ordinary_bound(self.memory.paging_available())
                );
            }
        }
        if self.memory.commit_available() < demand.ordinary_minimum(self.memory.paging_available())
        {
            return Err(SpaceError::Physical(
                deados_kernel::memory::Error::Exhausted,
            ));
        }
        let prefer_disk = demand.prefer_disk(&self.memory);
        let result = attempt(self, prefer_disk);
        if result.is_err() {
            self.prune_image_pool();
        }
        if matches!(
            result,
            Err(SpaceError::Physical(
                deados_kernel::memory::Error::Exhausted
            ))
        ) {
            let reclaimed = self.reclaim_cache_for(
                demand.ordinary_bound(self.memory.paging_available()),
                0,
                None,
            ) + self.reclaim_images_for(
                demand.ordinary_bound(self.memory.paging_available()),
                64,
                "loader",
            );
            if reclaimed != 0 {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: loader admission kind={kind} data={} bound={} reclaimed={reclaimed} phase=retry",
                    demand.ordinary_minimum(self.memory.paging_available()),
                    demand.ordinary_bound(self.memory.paging_available())
                );
                if self.memory.commit_available()
                    >= demand.ordinary_minimum(self.memory.paging_available())
                {
                    let prefer_disk = demand.prefer_disk(&self.memory);
                    let retry = attempt(self, prefer_disk);
                    if retry.is_err() {
                        self.prune_image_pool();
                    } else if kind != "resource" {
                        self.image_pool.report(kind, before);
                    }
                    return retry;
                }
            }
        }
        if result.is_ok() && kind != "resource" {
            self.image_pool.report(kind, before);
        }
        result
    }
    pub(crate) fn spawn(&mut self, role: usize, parent: Option<usize>) -> Result<abi::Spawned, ()> {
        let path = crate::init::files::PROGRAMS.get(role).ok_or(())?;
        self.spawn_path(path, parent, None)
    }

    fn spawn_path(
        &mut self,
        path: &str,
        parent: Option<usize>,
        class: Option<PriorityClass>,
    ) -> Result<abi::Spawned, ()> {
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
            &units[..path.len()],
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
            class,
            &abi::SpawnOptions::default(),
            false,
        )
        .map_err(|_| ())
    }
    pub(crate) fn spawn_image(
        &mut self,
        node: deados_kernel::io::Node<'static>,
        native_path: &[u16],
        parameters: deados_parameters::Input<'_>,
        parent: Option<usize>,
        class: Option<PriorityClass>,
        options: &abi::SpawnOptions,
        block_children: bool,
    ) -> Result<abi::Spawned, u32> {
        assert!(self.staged_images.iter().all(Option::is_none));
        // Check the creating process before acquiring a job reference or
        // allocating an image, including when a separate token is supplied.
        if let Some(slot) = parent {
            let reference = self.process_refs[slot].as_ref().ok_or(6u32)?;
            let creator = self.processes.inspect(reference).map_err(|_| 6u32)?;
            if creator.token().child_processes_blocked() {
                return Err(367); // ERROR_CHILD_PROCESS_BLOCKED
            }
        }
        let job=if options.job!=0 {
            Some(self.prepare_job(parent.ok_or(87u32)?,options.job)?)
        }else{None};
        let result = self.spawn_image_inner(
            node, native_path, parameters, parent, class, options, block_children,
        );
        if let Some(job)=job {
            if let Ok(child)=&result{
                // The BSP still owns dispatch. No user instruction can
                // run before membership and its limits are in place.
                let slot=self.pids.iter().position(|p|*p==child.pid).expect("new process slot");
                self.join_job(slot,job);
            }else{
                self.jobs.release(job).expect("rollback job membership");
            }
        }
        self.finish_loader_images();
        if options.token != 0 && options.suspended == 0 && let Ok(child) = &result {
            let slot = self.pids.iter().position(|p| *p == child.pid).expect("new process slot");
            self.check_startup_imports(slot);
        }
        result
    }
    fn spawn_image_inner(
        &mut self,
        node: deados_kernel::io::Node<'static>,
        native_path: &[u16],
        parameters: deados_parameters::Input<'_>,
        parent: Option<usize>,
        class: Option<PriorityClass>,
        options: &abi::SpawnOptions,
        block_children: bool,
    ) -> Result<abi::Spawned, u32> {
        if self.power.action().is_some() {
            return Err(1115);
        }
        if let Some(parent) = parent {
            self.check_job_capacity(parent)?;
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
        let thread_index = self
            .live_threads
            .iter()
            .position(Option::is_none)
            .ok_or(8u32)?;
        let (mut token,default_dacl) = if options.token!=0{
            self.spawn_subject(parent.ok_or(87u32)?,options.token)?
        }else if let Some(parent) = parent {
            let creator=self.processes.inspect(self.process_refs[parent].as_ref().unwrap()).map_err(|_|6u32)?;
            (creator.token().clone(),*creator.token_default_dacl())
        } else {
            let mut token = Token::new(Sid::LOCAL_SYSTEM, 0, 1);
            for group in [Sid::logon(token.authentication_id), Sid::WORLD] {
                token
                    .add_group(group, deados_kernel::security::GroupAttributes::ENABLED)
                    .map_err(|_| 8u32)?;
            }
            token.set_privilege(Privilege::Shutdown, false);
            // The desktop session permits directory traversal by default.
            token.set_privilege(Privilege::ChangeNotify, true);
            let mut default_dacl = [0; 1024];
            deados_kernel::security::write_allow_list(
                &mut default_dacl,
                &[
                    (token.user(), GENERIC_ALL),
                    (Sid::ADMINISTRATORS, GENERIC_ALL),
                ],
            );
            (token, default_dacl)
        };
        if block_children {
            token.block_child_processes();
        }
        let desktop=parameters.desktop;
        if desktop.is_empty(){
            // The interactive desktop admits low integrity, as on Windows.
            if parent.is_some_and(|p|self.private_desktop(p)) || token.integrity()<0x1000{return Err(5)}
        }else if desktop.len()>255 || desktop.contains(&0) || !desktop.contains(&92){return Err(87)}
        let source = self.files.immutable_bytes(node);
        let role = crate::init::files::PROGRAMS
            .iter()
            .position(|path| {
                crate::init::files::lookup(&self.files, path)
                    .is_some_and(|bytes| source.is_some_and(|source| core::ptr::eq(bytes, source)))
            })
            .unwrap_or(4);
        // CreateProcessAsUser opens the executable in the creating
        // thread's effective context. Keep the child's own primary token
        // for its subsequent startup checks and all ordinary file opens.
        let creator = if options.token != 0 {
            Some(self.effective_token(parent.ok_or(87u32)?).clone())
        } else {
            None
        };
        let loader::Loaded {
            catalog,
            stack,
            files,
            bootstrap,
            dispatcher,
            layout,
            static_tls,
        } = loader::prepare(self, creator.as_ref().unwrap_or(&token), node, native_path)?;
        let compat = layout == deados_kernel::memory::UserLayout::Compat32;
        let mut regions = ProcessRegions::for_layout(layout);
        for index in 0..catalog.len() {
            let module = catalog.get(index).ok_or(193u32)?;
            regions
                .insert(deados_kernel::memory::Region {
                    base: module.base,
                    bytes: u64::from(module.file.image_bytes),
                    kind: deados_kernel::memory::RegionKind::Image,
                    allocation_protection: Protection::ExecuteRead,
                })
                .map_err(|_| 8u32)?;
        }
        // Native processes keep their fixed stack and startup addresses; a
        // 32-bit process places both below its 4 GiB layout limit.
        let stack_base = if compat {
            regions
                .choose(0, stack.reserve, Protection::ReadWrite)
                .map_err(|_| 8u32)?
                .base
        } else {
            STACK
        };
        regions
            .insert(deados_kernel::memory::Region {
                base: stack_base,
                bytes: stack.reserve,
                kind: deados_kernel::memory::RegionKind::Stack,
                allocation_protection: Protection::ReadWrite,
            })
            .map_err(|_| 8u32)?;
        let stack_top = stack_base + stack.reserve;
        let image_base = catalog.get(0).expect("admitted executable").base;
        let startup = unsafe { &mut *(&raw mut STARTUP) };
        let (startup_base, startup_bytes, teb) = if compat {
            use deados_kernel::process::startup;
            let base = regions
                .choose(0, static_tls.reserved_end(startup::CAPACITY32 as u64), Protection::ReadWrite)
                .map_err(|_| 8u32)?
                .base;
            let placement = startup::build32(
                parameters,
                startup::Startup32 {
                    base,
                    image: image_base,
                    stack_base,
                    stack_limit: stack_top - stack.commit,
                    stack_top,
                    version: self.boot_version,
                    processors: arch::smp::online_count(),
                    // Replaced below once the process and thread IDs exist.
                    process_id: u32::MAX,
                    thread_id: u32::MAX,
                },
                (&mut startup[..startup::CAPACITY32]).try_into().unwrap(),
            )
            .map_err(|_| 8u32)?;
            (base, placement.bytes, u64::from(placement.teb))
        } else {
            let bytes = deados_kernel::process::startup::build(
                parameters,
                image_base,
                stack_top - stack.commit,
                stack.commit,
                self.boot_version,
                arch::smp::online_count(),
                (&mut startup[..deados_kernel::process::startup::CAPACITY])
                    .try_into()
                    .unwrap(),
            )
            .map_err(|_| 8u32)?;
            (
                deados_kernel::process::startup::BASE,
                bytes,
                deados_kernel::process::startup::TEB,
            )
        };
        let (parameters, width) = if compat {
            (deados_kernel::process::startup::PARAMETER_OFFSET32, deados_parameters::PointerWidth::Bits32)
        } else {
            use deados_kernel::process::startup;
            ((startup::PARAMETERS - startup::BASE) as usize, deados_parameters::PointerWidth::Bits64)
        };
        // Standard stream values are startup data. Windows build 26100
        // preserves these numbers even when a null in the explicit handle
        // list prevents the corresponding objects from being inherited.
        for (field, index) in width.standard_offsets().into_iter().zip(options.standard) {
            let value = match index {
                0 => continue,
                abi::SpawnOptions::INVALID_STREAM => u64::MAX,
                i => u64::from(*options.handles.get(usize::from(i) - 1).ok_or(87u32)?),
            };
            let start = parameters + field;
            startup[start..start + width.bytes()]
                .copy_from_slice(&value.to_le_bytes()[..width.bytes()]);
        }
        let window = parameters + width.window_flags_offset();
        startup[window..window + 4].copy_from_slice(&options.startup_flags.to_le_bytes());
        startup[window + 4..window + 8].copy_from_slice(&options.show.to_le_bytes());
        let tls_range = static_tls.range(startup_base + startup_bytes as u64);
        if !tls_range.is_empty() {
            use deados_kernel::process::startup::{TEB32_STATIC_TLS, TEB64_STATIC_TLS};
            let (field, width) = if compat { (TEB32_STATIC_TLS, 4) } else { (TEB64_STATIC_TLS, 8) };
            let offset = 4096 + field;
            startup[offset..offset + width].copy_from_slice(&tls_range.start.to_le_bytes()[..width]);
        }
        regions
            .insert(deados_kernel::memory::Region {
                base: startup_base,
                bytes: static_tls.reserved_end(startup_base + startup_bytes as u64) - startup_base,
                kind: deados_kernel::memory::RegionKind::ProcessData,
                allocation_protection: Protection::ReadWrite,
            })
            .map_err(|_| 8u32)?;
        let mut demand = MappingDemand::new_process_for(layout);
        for index in 0..catalog.len() {
            let module = catalog.get(index).unwrap();
            deados_kernel::process::include_image_demand(&module.file, module.base, &mut demand)
                .map_err(|_| 8u32)?;
        }
        demand
            .include(startup_base, startup_bytes as u64)
            .map_err(|_| 8u32)?;
        if !tls_range.is_empty() {
            demand.include(tls_range.start, tls_range.end - tls_range.start).map_err(|_| 8u32)?;
        }
        demand
            .include(stack_top - stack.commit, stack.commit)
            .map_err(|_| 8u32)?;
        let identity = loader::validate_process(&catalog)?;
        let space = self
            .loader_mapping("process", demand, |world, prefer_disk| {
                let mut builder = SpaceBuilder::<INLINE_MAPPINGS>::new_dynamic_for(
                    layout,
                    physical::kernel_links(),
                    &mut world.memory,
                    physical::mapping_metadata,
                    physical::table_io(),
                )?;
                builder.system_data(world.shared_data.as_ref().expect("system-data owner"))?;
                let pool = &mut world.image_pool;
                loader::map_images(
                    &catalog,
                    &files,
                    &world.files,
                    world.storage.as_ref(),
                    pool,
                    &mut builder,
                    prefer_disk,
                )?;
                for offset in (0..startup_bytes).step_by(4096) {
                    builder.map(
                        startup_base + offset as u64,
                        Protection::ReadWrite,
                        &startup[offset..offset + 4096],
                        &mut Physical,
                    )?;
                }
                for address in tls_range.clone().step_by(4096) {
                    builder.map(address, Protection::ReadWrite, &[], &mut Physical)?;
                }
                for offset in (stack.reserve - stack.commit..stack.reserve).step_by(4096) {
                    builder.map(stack_base + offset, Protection::ReadWrite, &[], &mut Physical)?;
                }
                Ok(builder.seal())
            })
            .map_err(loader::mapping_error)?;
        let entry = bootstrap;
        let owner = token.user();
        let mut process = match Process::<HANDLES>::from_image(identity, token.clone(), None) {
            Ok(process) => process,
            Err(_) => {
                space
                    .retire(&mut self.memory, &mut Physical)
                    .expect("failed process mappings");
                self.prune_image_pool();
                return Err(8);
            }
        };
        process.set_token_default(default_dacl).expect("captured token default");
        let creator = parent.map(|parent| {
            self.processes
                .inspect(self.process_refs[parent].as_ref().unwrap())
                .unwrap()
        });
        let affinity = creator.map_or_else(system_affinity, Process::affinity);
        let class = class.unwrap_or_else(|| {
            creator.map_or(PriorityClass::Normal, |p| p.priority_class().inherited())
        });
        process.set_priority_class(class);
        process.replace_affinity(affinity);
        process.accounting.created = self.clock.file_time().unwrap_or(0) as u64;
        process
            .accounting
            .mapped(space.page_count(), space.private_page_count());
        let pid = process.id().raw();
        if let Some(creator) = creator {
            process.set_parent(creator.id()).expect("unpublished process parent");
            process.replace_error_mode(creator.error_mode());
        }
        let mut reference = match self.processes.create(process) {
            Ok(reference) => reference,
            Err((_, process)) => {
                space
                    .retire(&mut self.memory, &mut Physical)
                    .expect("failed object mappings");
                self.prune_image_pool();
                drop(process);
                return Err(8);
            }
        };
        self.runtimes[slot] = Some(ProcessRuntime {
            space: Some(space),
            regions,
            read_ahead: ReadAhead::default(),
            file_read_ahead: ReadAhead::default(),
            stack_layout: stack,
            peb: startup_base,
            primary_stack: stack_base,
            layout,
            dispatcher,
            static_tls,
            tls_mask: [0; TLS_SLOTS / 64],
            dll_directory: None,
            dll_search: 0,
            shutdown_level: 0x280,
            memory_priority: 5,
            prohibit_dynamic_code: false,
            system_images_only: false,
            strict_handles: false,
            startup_suspended: options.suspended != 0,
            gui_thread: None,
            refused: 0,
        });
        // The 32-bit entry sees a return-address slot.
        let registers = if compat {
            Context::new32(entry as u32, (stack_top - 4) as u32)
        } else {
            Context::new(entry, stack_top, [0; 2])
        };
        let task = Task {
            registers,
            teb,
            tls_vector: tls_range.start,
            primary: true,
            auxiliary_queue: false,
            last_message: 0,
            stack: deados_kernel::process::stack::Stack::new(stack_base, stack)
                .expect("validated stack reservation"),
            slot,
            pending: None,
            affinity,
            deferred: None,
            error_mode: 0,
            execution_state: Default::default(),
            user_apcs: [None; USER_APC_SLOTS],
            tls_expansion: [0; EXPANSION_SLOTS],
        };
        let tid = match self
            .scheduler
            .spawn(&mut self.processes, &reference, task, class.base())
        {
            Ok(tid) => tid,
            Err((_, _)) => {
                self.runtimes[slot]
                    .take()
                    .unwrap()
                    .space
                    .take()
                    .unwrap()
                    .retire(&mut self.memory, &mut Physical)
                    .expect("failed thread mappings");
                self.prune_image_pool();
                drop(self.processes.release(reference).unwrap());
                return Err(8);
            }
        };
        let retained = match self.processes.retain(&reference) {
            Ok(retained) => retained,
            Err(_) => {
                self.abort_spawn(slot, tid, reference);
                return Err(8);
            }
        };
        let thread_object = match self.thread_objects.create(ThreadObject {
            id: tid,
            process: retained,
            owner,
            level:token.integrity(),
            dacl:default_dacl,
            exit: None,
            priority: 0,
            boost_disabled: false,
            description: [0; deados_abi::THREAD_DESCRIPTION_UNITS],
            memory_priority: None,
            last_status: 0,
            created: self.clock.file_time().unwrap_or(0) as u64,
            exited: 0,
            ticks: [0; 2],
        }) {
            Ok(reference) => reference,
            Err((_, thread)) => {
                self.processes.release(thread.process).unwrap();
                self.abort_spawn(slot, tid, reference);
                return Err(8);
            }
        };
        let list = &options.handles[..options.handle_count as usize];
        if let Some(parent) = parent && !list.is_empty() && !list.contains(&0) {
            self.process_refs[slot] = Some(reference);
            let inherited = self.inherit_handles(parent, slot, list);
            reference = self.process_refs[slot].take().unwrap();
            if let Err(error) = inherited {
                let thread = self.thread_objects.release(thread_object).unwrap().unwrap();
                self.processes.release(thread.process).unwrap();
                self.abort_spawn(slot, tid, reference);
                return Err(error);
            }
        }
        if !desktop.is_empty(){self.stations.set_startup(slot,desktop);}
        if options.suspended!=0{
            self.scheduler.suspend(tid).expect("unpublished initial thread");
        }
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
            // The token's default descriptor can deny even the creator
            // a later OpenProcess. Initial creation handles retain full access.
            output.process = book
                .publish_created(&mut self.processes, &reference)
                .expect("reserved process handle")
                .raw() as u64;
            output.thread = book
                .publish_created(self.thread_objects, &thread_object)
                .expect("reserved thread handle")
                .raw() as u64;
            *self
                .processes
                .inspect_mut(parent_ref)
                .unwrap()
                .handles_mut() = book;
        }
        let space = self.task(slot).space.as_ref().unwrap();
        // TEB.ClientId: two pointer-sized IDs at 0x40 (x64) or 0x20 (x86).
        let written = if compat {
            physical::write_user(space, teb + 0x20, &pid.to_le_bytes()).and_then(|()| {
                physical::write_user(space, teb + 0x24, &tid.raw().to_le_bytes())
            })
        } else {
            physical::write_user(space, teb + 0x40, &u64::from(pid).to_le_bytes()).and_then(
                |()| physical::write_user(space, teb + 0x48, &u64::from(tid.raw()).to_le_bytes()),
            )
        };
        written.expect("unpublished TEB client ID");
        self.primary_changes[slot]=None;
        self.used[slot] = true;
        self.pids[slot] = pid;
        self.roles[slot] = role;
        self.publish_loader_images(slot, files);
        self.modules[slot] = catalog;
        self.module_transactions[slot] = Some(loader::Transaction::startup(tid));
        self.threads[slot] = Some(tid);
        self.process_refs[slot] = Some(reference);
        self.live_threads[thread_index] = Some(LiveThread {
            impersonation:None,
            tid,
            slot,
            reference: thread_object,
        });
        if let Some(parent) = parent {
            self.inherit_job(parent, slot);
            // Join the parent's existing console before the new process
            // can run. Detached and redirected streams stay independent.
            if options.detached == 0
                && options.startup_flags & 0x100 == 0
                && self.modules[slot].get(0).is_some_and(|image| image.file.subsystem == 3)
                && !self.private_desktop(slot)
            {
                let _ = self.console_service(slot, 1, u64::from(self.pids[parent]), 0);
            }
            if !self.private_desktop(slot){self.gui.allow_startup_foreground(self.pids[parent], pid);}
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: desktop PE role={role} pid={pid} tid={} root={:#x}",
            tid.raw(),
            self.task(slot).space.as_ref().unwrap().root()
        );
        Ok(output)
    }
    fn abort_spawn(&mut self, slot: usize, tid: ThreadId, reference: Reference) {
        self.scheduler
            .terminate(&mut self.processes, tid, 0xc000009au32 as i32)
            .expect("unpublished process cancellation");
        let retired = self
            .scheduler
            .reap(&mut self.processes, tid)
            .expect("unpublished thread cleanup");
        self.runtimes[slot]
            .take()
            .unwrap()
            .space
            .take()
            .unwrap()
            .retire(&mut self.memory, &mut Physical)
            .expect("unpublished mappings retired");
        self.prune_image_pool();
        drop(retired.final_process);
        drop(self.processes.release(reference).unwrap());
    }
    fn final_process(&mut self, process: Process<'static, HANDLES>) {
        let slot = self
            .pids
            .iter()
            .enumerate()
            .position(|(slot, pid)| self.used[slot] && *pid == process.id().raw())
            .expect("final process slot identity");
        drop(process);
        self.modules[slot] = deados_kernel::process::modules::Catalog::new();
        self.module_transactions[slot] = None;
        self.used[slot] = false;
    }
    /// Drop a process reference. Only the last one needs room on the stack
    /// for the process, whose handle table alone exceeds an AP's stack.
    fn release_process(&mut self, reference: Reference) {
        if let Err(last) = self.processes.release_shared(reference) {
            self.retire_process(last);
        }
    }
    #[cold]
    #[inline(never)]
    fn retire_process(&mut self, last: Reference) {
        let process = self.processes.release(last).expect("live process");
        self.final_process(process.expect("last process reference"));
    }
    fn release_thread(&mut self, thread: ThreadObject) {
        self.release_process(thread.process);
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
            } else if self.endpoints.inspect(object).is_ok() {
                if let Some(end) = book.close(self.endpoints, handle).map_err(|_| 0xc0000008u32)? {
                    self.close_channel(end);
                }
                Ok(None)
            } else if self.ports.inspect(object).is_ok() {
                let _ = book.close(self.ports, handle).map_err(|_| 0xc0000008u32)?;
                Ok(None)
            } else if self.jobs.inspect(object).is_ok() {
                let kill = self.job_last_close(object);
                if let Some(job)=book.close(self.jobs, handle).map_err(|_| 0xc0000008u32)?{
                    self.final_job(job);
                }
                for (target, member) in kill.into_iter().enumerate() {
                    if member {
                        self.job_exit[target].get_or_insert(0);
                    }
                }
                Ok(None)
            } else if self.primary_tokens.inspect(object).is_ok() {
                let _ = book.close(self.primary_tokens, handle).map_err(|_| 0xc0000008u32)?;
                Ok(None)
            } else if self.power_requests.inspect(object).is_ok() {
                if let Some(request) = book.close(&mut self.power_requests, handle)
                    .map_err(|_| 0xc0000008u32)?
                {
                    self.power.release_execution_state(request.state, self.clock.milliseconds());
                }
                Ok(None)
            } else if self.snapshots.inspect(object).is_ok() {
                let _ = book
                    .close(&mut self.snapshots, handle)
                    .map_err(|_| 0xc0000008u32)?;
                Ok(None)
            } else if self.sync_objects.inspect(object).is_ok() {
                let _ = book
                    .close(&mut self.sync_objects, handle)
                    .map_err(|_| 0xc0000008u32)?;
                Ok(None)
            } else if self.section_objects.inspect(object).is_ok() {
                self.close_section(&mut book, handle)?;
                Ok(None)
            } else if self.stream_objects.inspect(object).is_ok() {
                let _ = book.close(&mut self.stream_objects, handle).map_err(|_| 0xc0000008u32)?;
                Ok(None)
            } else if self.file_objects.inspect(object).is_ok() {
                if let Some(description) = book
                    .close(&mut self.file_objects, handle)
                    .map_err(|_| 0xc0000008u32)?
                {
                    self.io_retire(description.description_id());
                    self.streams.retire(description.description_id());
                    let node = description.node();
                    if description.options() & 0x1000 != 0
                        && self.files.info(node).is_ok_and(|i| i.linked && !i.deleted)
                    {
                        if let Err(error) = self.files.delete(node) {
                            self.files.release(node).map_err(|_| 0xc0000008u32)?;
                            return Err(crate::syscall::file::lookup_error(error));
                        }
                        self.file_changed(node, 2, 0);
                    }
                    let info = self.files.info(node).map_err(|_| 0xc0000008u32)?;
                    let removed = if info.deleted && info.linked && info.descriptions == 1 {
                        self.storage.as_mut().ok_or(0xc0000185u32).and_then(|storage| {
                            storage.store.get_mut().remove(node.identifier())
                                .map_err(crate::syscall::file::storage_error)
                        })
                    } else {
                        Ok(())
                    };
                    self.files.release(node).map_err(|_| 0xc0000008u32)?;
                    if let Err(status) = removed {
                        // The description and handle have already been retired. A
                        // terminating process has no caller to receive this error.
                        if !forced {
                            return Err(status);
                        }
                        let _ = writeln!(
                            Serial::emergency(),
                            "deados: file removal failed during exit pid={} status={status:#x}",
                            self.pids[slot]
                        );
                    }
                }
                Ok(None)
            } else {
                if let Some(thread) = book
                    .close(self.thread_objects, handle)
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
        // Any thread of the process may still run on an AP.
        self.stop_users();
        self.restore_scanout();
        self.account_cpu(1);
        if self.cpu_slot == Some(slot) {
            self.cpu_slot = None;
            self.cpu_thread = None;
        }
        let accounting = &mut self
            .processes
            .inspect_mut(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .accounting;
        accounting.exited = self.clock.file_time().unwrap_or(0) as u64;
        if let Some((_, audio)) = &mut self.devices.audio {
            audio.release_owner(self.pids[slot]);
        }
        for (_, host) in self.devices.ehci.iter().flatten() {
            let mut hc = host.controller();
            if hc.camera_owner() == Some(self.pids[slot]) {
                let _ = hc.stop_camera();
            }
        }
        if self.devices.wlan_owner == Some(self.pids[slot]) {
            self.devices.release_wlan(self.pids[slot]);
        }
        if let Some(s) = &mut self.stereo {
            s.release(self.pids[slot]);
        }
        self.clear_audio_event(self.pids[slot], false);
        self.clear_audio_event(self.pids[slot], true);
        self.unwatch_sockets(slot);
        self.stations.exit(slot);
        self.console_detach(slot);
        self.loopback.release(self.pids[slot]);
        for (_, network) in self.devices.networks.iter_mut().flatten() {
            network.ip.client.release(self.pids[slot]);
        }
        self.cancel_slot_io(slot);
        self.leave_job(slot, status);
        self.detach_compositor(slot);
        self.retire_graphics(slot);
        self.gui.remove_owner(self.pids[slot]);
        self.retire_properties();
        self.present_desktop();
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
        for index in 0..THREAD_SLOTS {
            if self.live_threads[index]
                .as_ref()
                .is_some_and(|t| t.slot == slot)
            {
                self.retire_thread(index, status);
            }
        }
        self.runtimes[slot]
            .take()
            .unwrap()
            .space
            .take()
            .unwrap()
            .retire(&mut self.memory, &mut Physical)
            .expect("retired process mappings");
        self.prune_image_pool();
        self.retire_section_views(slot);
        self.processes
            .inspect_mut(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .accounting
            .mapped(0, 0);
        self.module_transactions[slot] = None;
        self.modules[slot] = deados_kernel::process::modules::Catalog::new();
        for index in 0..loader::MODULES {
            if let Some(image) = self.image_files[slot][index].take() {
                self.release_image_backing(image.reference);
            }
        }
        self.prune_image_sources();
        for data in self.data_modules[slot].iter_mut().filter_map(Option::take) {
            self.files
                .release_image(data.node)
                .expect("retired resource file");
        }
        let reference = self.process_refs[slot].take().unwrap();
        if let Some(process) = self.processes.release(reference).unwrap() {
            self.final_process(process);
        }
        self.replace_timer_request(slot, None);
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
    /// Returns only on refusal. `discard` continues without the changes to
    /// mapped files that cannot be written.
    pub(crate) fn shutdown(&mut self, slot: usize, raw: u64, discard: bool) -> ShutdownRefusal {
        let refuse = |status| ShutdownRefusal { status, unsaved: false };
        let Ok(action) = Action::from_raw(raw) else {
            return refuse(0xc000000d);
        };
        if action == Action::PowerOff && self.sleep.is_none() {
            return refuse(0xc00000bb);
        }
        let token = self.effective_token(slot)
            .clone();
        // Admit shutdown before touching files, but do not commit to power-off
        // until every live or deferred mapped-file write has succeeded, or the
        // caller has chosen to lose those that cannot.
        if self.job_ui(slot)&0x80!=0{return refuse(0xc0000022)}
        if !token.privilege_enabled(deados_kernel::security::Privilege::Shutdown)
            || self.power.action().is_some()
        {
            return refuse(0xc0000061);
        }
        if let Err(status) = self.flush_all_sections() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: shutdown {} mapped file I/O status={status:#x}",
                if discard { "continues despite" } else { "blocked by" }
            );
            if !discard {
                return ShutdownRefusal { status, unsaved: true };
            }
        }
        if self.power.begin(&token, action).is_err() {
            return refuse(0xc0000061);
        }
        self.power_controls.stop();
        let _ = writeln!(
            Serial::emergency(),
            "deados: shutdown authorized action={raw}"
        );
        // Higher levels retire first. Preserve slot order for equal levels.
        let mut order = core::array::from_fn::<_, SLOTS, _>(|slot| slot);
        order.sort_unstable_by_key(|&slot| {
            let level = self.runtimes[slot].as_ref().map_or(0, |p| p.shutdown_level);
            (core::cmp::Reverse(level), slot)
        });
        for slot in order {
            if self.threads[slot].is_some() {
                self.exit(slot, 0);
            }
        }
        self.discard_deferred_sections();
        assert_eq!(self.endpoints.statistics().objects, 0);
        assert_eq!(self.ports.statistics().objects, 0);
        assert_eq!(self.jobs.statistics().objects, 0);
        assert_eq!(self.primary_tokens.statistics().objects, 0);
        assert_eq!(self.power_requests.statistics().objects, 0);
        assert!(
            self.image_pool.empty(),
            "all immutable image frames retired"
        );
        assert!(
            self.image_sources.empty(),
            "all persistent PE snapshots retired"
        );
        assert_eq!(
            self.image_backings.statistics().objects,
            0,
            "all image backing owners retired"
        );
        assert!(self.staged_images.iter().all(Option::is_none));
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
        assert_eq!(self.stream_objects.statistics().objects, 0, "pipe ends retired");
        assert!(self.streams.unlocked(), "range locks retired");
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
        assert_eq!(
            self.sync_objects.statistics().objects,
            0,
            "all synchronization objects retired"
        );
        assert_eq!(
            self.sync_objects.statistics().references,
            0,
            "all synchronization waits and handles retired"
        );
        assert_eq!(
            self.section_objects.statistics().objects,
            0,
            "all section owners retired"
        );
        assert_eq!(
            self.section_backings.statistics().objects,
            0,
            "all shared backing owners retired"
        );
        assert_eq!(
            self.memory.pending_shared_pages(),
            0,
            "all unmaterialized section backing retired"
        );
        assert_eq!(
            self.memory.pending_commit_pages(),
            0,
            "all deferred commit charges retired"
        );
        assert_eq!(
            self.memory.paging_used_pages(),
            0,
            "all paging slots retired"
        );
        self.maintain_volume_cache();
        let _ = writeln!(
            Serial::emergency(),
            "deados: display tsc_hz={} graphics={:?}",
            self.clock.frequency(),
            self.graphics.usage(),
        );
        if let Some(storage) = self.storage.as_mut() {
            storage.cache.shutdown(&mut self.memory);
        }
        self.direct.report();
        self.devices.quiesce(
            &mut self.display,
            &mut self.memory,
            &mut self.input,
            self.storage.as_mut(),
            self.paging.as_mut().map(RefCell::get_mut),
        );
        if let Some(storage) = self.storage.as_mut() {
            storage.store.get_mut().release_fat_loans(&mut self.memory);
        }
        arch::smp::quiesce();
        let _ = writeln!(Serial::emergency(), "deados: shutdown processes retired");
        arch::power::finish(action, self.sleep)
    }
    pub(crate) fn install(
        &mut self,
        target: abi::InstallTarget,
        begin: bool,
    ) -> Result<u32, deados_kernel::io::storage::Error> {
        if begin {
            self.devices.begin_install(
                target,
                self.storage.as_mut(),
                self.files,
                &mut self.memory,
            )
        } else {
            self.devices.partitions.advance_install(target)
        }
    }
    pub(crate) fn eject_volume(&mut self, letter: u64) -> u64 {
        let Some(storage) = self.storage.as_mut() else {
            return 50;
        };
        let kind = if self.devices.sd_letter(letter) { "SD" } else { "USB" };
        let status = self
            .devices
            .eject_storage(storage, self.files, letter)
            .err()
            .unwrap_or(0);
        // Retire the entire attachment before returning to the caller.
        // This also handles a transport lost during the flush.
        self.devices.sync_storage(
            storage,
            self.files,
            &mut self.memory,
            &self.registry,
            self.clock.milliseconds(),
        );
        let _ = writeln!(
            Serial::emergency(),
            "deados: {kind} eject letter={letter} status={status}"
        );
        u64::from(status)
    }

    pub(crate) fn pump(&mut self) {
        #[cfg(feature = "virgl-profile")]
        if let Some(gpu) = self.display.gpu.as_mut() {
            gpu.cadence().pump(true, crate::drivers::clock::stamp);
        }
        self.poll_serial();
        self.clock.service_speaker();
        self.service_scanout();
        if self.graphics.pending() != 0 {
            self.service_graphics();
        }
        // Each position read can be a VM exit or an uncached MMIO read. A
        // millisecond is a tenth of the shortest render period.
        let now = self.clock.milliseconds();
        if self.last_audio_service != Some(now)
            && let Some((_, audio)) = &mut self.devices.audio
        {
            audio.service(now);
            let recording = audio.recording();
            if recording != self.recording && self.gui.tray_changed().is_ok() {
                self.recording = recording;
            }
            self.last_audio_service = Some(now);
        }
        self.notify_audio();
        // The sweep looks up every cached file. Idle files can wait a
        // millisecond for release.
        if self.last_cache_service != Some(now) {
            self.maintain_volume_cache();
            self.last_cache_service = Some(now);
        }
        self.maintain_file_cache();
        self.maintain_image_pressure();
        self.maintain_private_pressure();
        self.update_shared_data();
        // Every kernel entry pumps, and each adapter pass reads link and
        // receive status. Those reads are VM exits or uncached device reads.
        let now = self.clock.milliseconds();
        if self.last_network_service != Some(now) {
            let associated = self.devices.wlan_owner.is_some();
            self.devices
                .pump_network(now, self.clock.file_time().unwrap_or(0) as u64);
            if associated && self.devices.wlan_owner.is_none() {
                self.wifi_profiles.reconnect.lost(now, self.devices.wlan_link.state);
            }
            self.last_network_service = Some(now);
        }
        self.wake_socket_owners(now);
        // An empty controller read can require a VM exit. Retry on the next
        // millisecond, or immediately if the previous batch was full.
        let now = self.clock.milliseconds();
        if self.last_input_poll != Some(now) {
            self.service_radio(now);
            self.last_input_poll = self.poll_input(false).then_some(now);
            for (_, host) in self.devices.ehci.iter().flatten() {
                host.controller().service_camera(now);
            }
        }
        if self.power_controls.poll(now, &mut self.power, &mut self.display) {
            let _ = self.gui.power_button();
        } else if self.power_controls.take_lid_request() {
            self.suspend();
        }
        self.pump_storage_and_waits();
        self.last_pump = self.clock.performance_count();
        #[cfg(feature = "virgl-profile")]
        if let Some(gpu) = self.display.gpu.as_mut() {
            gpu.cadence().pump(false, crate::drivers::clock::stamp);
        }
    }

    /// The registered shell hosts one Camera window. Copy only completed
    /// CPU images. Never retain its destination or expose a DMA mapping.
    pub(crate) fn camera(&mut self, slot: usize, op: u64, address: u64) -> Result<u64, ()> {
        let owner = self.pids[slot];
        self.gui.shell_count(owner).map_err(|_| ())?;
        if (op == 2) != (address != 0) { return Err(()); }
        if op == 2 {
            self.prepare_user_write(slot, address, abi::CAMERA_BYTES as u64)?;
        }
        let now = self.clock.milliseconds();
        for (_, host) in self.devices.ehci.iter().flatten() {
            let mut hc = host.controller();
            if op == 0 && hc.has_camera() { return Ok(1); }
            if op == 1 && hc.has_camera() {
                return match hc.start_camera(owner, now, &mut self.devices.dma, &mut self.memory) {
                    Ok(()) => Ok(1),
                    Err(reason) => {
                        let _ = writeln!(Serial::emergency(), "deados: UVC start failed {reason}");
                        Ok(0)
                    }
                };
            }
            if hc.camera_owner() != Some(owner) { continue; }
            match op {
                2 => {
                    let Some(frame) = hc.read_camera(now) else { return Ok(1); };
                    physical::write_user(self.task(slot).space.as_ref().unwrap(), address, frame)
                        .map_err(|_| ())?;
                    return Ok(2);
                }
                3 => return Ok(u64::from(hc.stop_camera().is_ok())),
                _ => return Err(()),
            }
        }
        Ok(0)
    }

    fn service_radio(&mut self, now: u64) {
        let Some(stereo) = &mut self.stereo else { return };
        let old = stereo.connected();
        let port = self.devices.ehci.iter().enumerate().find_map(|(i, entry)| {
            let (_, host) = entry.as_ref()?;
            host.controller().radio_id().map(|id| (i, id))
        });
        self.radio.attach(port);
        if let Some((index, _)) = port {
            let (_, host) = self.devices.ehci[index].as_ref().unwrap();
            let mut hc = host.controller();
            if let Err(reason) = hc.radio_poll(self.radio, stereo, now) {
                if self.radio.active() {
                    let _ = writeln!(Serial::emergency(), "deados: Bluetooth stopped {reason}");
                    self.radio.fail();
                    let _ = hc.reset_radio();
                }
            }
        }
        stereo.update(self.radio.streaming());
        if old != stereo.connected() { let _ = self.gui.tray_changed(); }
    }

    fn poll_input(&mut self, discard: bool) -> bool {
        // Poll USB even when firmware exposes no i8042 channels. Bound work
        // per scheduler turn so continuous motion cannot starve the desktop.
        for _ in 0..64 {
            let now = self.clock.milliseconds();
            let onboard = self.input.as_mut().and_then(Controller::next);
            let Some(event) = onboard
                .or_else(|| self.radio.input(now))
                .or_else(|| self.devices.usb.as_mut().and_then(|(_, usb)| usb.controller().next(now)))
                .or_else(|| self.devices.ehci.iter_mut().flatten().find_map(|(_, hc)| hc.controller().next(now)))
            else {
                return true;
            };
            if discard {
                continue;
            }
            self.power.user_activity(self.clock.milliseconds());
            if self.devices.elitebook_lpc
                && let Some(deados_kernel::drivers::input::Event::Key(key)) = onboard
                && let Some(brighter) = key.elitebook_brightness()
            {
                if key.pressed && let Some(level) = self.display.brightness(Some(brighter)) {
                    self.gui.brightness_changed(level);
                }
                continue;
            }
            self.prepare_scanout_input(event);
            if let deados_kernel::drivers::input::Event::Pointer(pointer) = event {
                self.move_input_cursor(i32::from(pointer.dx), -i32::from(pointer.dy));
            }
            match self.gui.input_at(event, self.clock.milliseconds()) {
                Ok(true) => self.present_desktop(),
                Ok(false) => {
                    let _ = self.sync_cursor_shape();
                    self.retained_scanout_input(event);
                }
                Err(error) => {
                    self.restore_scanout();
                    let _ = writeln!(Serial::emergency(), "deados: input refused error={error:?}");
                }
            }
        }
        false
    }

    pub(super) fn has_stream_reader(&self) -> bool {
        self.live_threads.iter().flatten().any(|thread| {
            matches!(
                self.scheduler.context(thread.tid).unwrap().pending,
                Some(Pending::StreamRead { .. })
            )
        })
    }

    fn pump_storage_and_waits(&mut self) {
        if let Some(storage) = self.storage.as_mut() {
            self.devices.sync_storage(
                storage,
                self.files,
                &mut self.memory,
                &self.registry,
                self.clock.milliseconds(),
            );
            if self.devices.removable.notify && self.gui.device_nodes_changed() {
                self.devices.removable.notify = false;
            }
        }
        if self.gui.tick(self.clock.milliseconds()) {
            self.present_desktop();
        }
        // Share late completions across scene, frame, fence and read
        // waiters regardless of where their threads sit in the table.
        if self.display.gpu.as_mut().is_some_and(|gpu| gpu.late_frame_response()) {
            self.service_scanout();
        }
        // One DMA loan covers the shared arena. Let its reader finish
        // before admitting the oldest request. Keep the queue in live
        // task contexts so cancellation cannot strand a reservation.
        let mut reader = None;
        let mut reading = false;
        let socket_changes = core::mem::take(&mut self.socket_changes);
        for index in 0..THREAD_SLOTS {
            let Some(thread) = self.live_threads[index].as_ref() else {
                continue;
            };
            let (slot, tid) = (thread.slot, thread.tid);
            // A wait owns up to MAX_WAIT_OBJECTS references. Keep them in
            // the task while blocked instead of moving them on every poll.
            let pending = self.scheduler.context(tid).unwrap().pending.as_ref();
            let status = match pending {
                Some(Pending::Composition) if self.compositor.channel.ready() => 1,
                Some(&Pending::Target { args, deadline }) => {
                    let Some(status) = self.poll_target(slot, args, deadline) else {
                        continue;
                    };
                    status
                }
                Some(&Pending::Swap { surface, window, deadline }) => {
                    let Some(status) = self.poll_swap(slot, tid, surface, window, deadline) else {
                        continue;
                    };
                    status
                }
                Some(&Pending::Scene { fence }) => {
                    let Some(status) = self.poll_scene(slot, fence) else {
                        continue;
                    };
                    status
                }
                Some(&Pending::StreamRead { address, mut read, deadline }) => {
                    if !read.submitted {
                        if reader.is_none_or(|(when, _, _, _, _)| deadline < when) {
                            reader = Some((deadline, slot, tid, address, read));
                        }
                        continue;
                    }
                    let Some(status) = self.poll_stream_read(slot, address, &mut read, deadline) else {
                        reading = true;
                        continue;
                    };
                    status
                }
                Some(&Pending::GraphicsFence { ticket, deadline }) => {
                    let Some(status) = self.poll_graphics_fence(ticket, deadline) else {
                        continue;
                    };
                    status
                }
                Some(&Pending::Frame { ticket, surface, region }) => {
                    let Some(status) = self.poll_frame(self.pids[slot], ticket, surface, region) else {
                        continue;
                    };
                    status
                }
                Some(Pending::Loader) if !self.loader_waits(slot, tid) => 0,
                Some(Pending::Message(address, filter)) => {
                    let address = *address;
                    let route = self.queue_route(slot, tid);
                    let Some(message) = self.gui.next_message(self.pids[slot], route, tid.raw(), *filter, true) else {
                        continue;
                    };
                    if self.write(slot, address, &message).is_err() {
                        u64::MAX
                    } else {
                        #[cfg(feature = "virgl-profile")]
                        self.paint_message(self.pids[slot], &message);
                        self.scheduler.context_mut(tid).unwrap().record_message(&message);
                        u64::from(!quits(&message))
                    }
                }
                Some(Pending::Wait(_)) => {
                    let Some(status) = self.poll_wait(tid) else {
                        continue;
                    };
                    status
                }
                Some(Pending::Address { deadline, .. })
                    if deadline.is_some_and(|end| self.clock.milliseconds() >= end) => 0x102,
                Some(Pending::Streams(wait)) => {
                    let changed = socket_changes & 1 << slot != 0;
                    let Some(status) = self.poll_streams(slot, wait, changed) else {
                        continue;
                    };
                    status
                }
                _ => continue,
            };
            self.end_wait(tid, status);
        }
        if !reading && let Some((deadline, slot, tid, address, mut read)) = reader {
            if let Some(status) = self.poll_stream_read(slot, address, &mut read, deadline) {
                self.end_wait(tid, status);
            } else if read.submitted {
                self.scheduler.context_mut(tid).unwrap().pending =
                    Some(Pending::StreamRead { address, read, deadline });
            }
        }
    }
    /// All process/device/memory owners are serialized on CPU 0. Before
    /// inspecting or changing state that a live AP slice owns, such as its
    /// thread context, request a stop on every AP and acquire the completed
    /// contexts. No user root is then active on an AP.
    pub(crate) fn stop_users(&mut self) {
        #[cfg(feature = "virgl-profile")]
        let entered = crate::drivers::clock::stamp();
        for cpu in 1..arch::smp::MAX_CPUS {
            if self.scheduler.current_on(cpu).unwrap().is_some() {
                arch::smp::request_stop(cpu);
            }
        }
        self.join_users(|_| true);
        assert!(!arch::smp::user_roots_live());
        #[cfg(feature = "virgl-profile")]
        if let Some(gpu) = self.display.gpu.as_mut() {
            gpu.cadence().stopped(entered, crate::drivers::clock::stamp);
        }
    }
    /// Acquire only the slices that already returned. Live slices keep their
    /// threads; a service that runs beside them parks a slice before it
    /// edits that slice's address space.
    pub(crate) fn reap_users(&mut self) {
        self.join_users(arch::smp::user_done);
    }
    /// A slice keeps its AP across BSP ticks until it has run for a quantum
    /// while other work that may use that AP is ready.
    fn preempt_users(&mut self) {
        const QUANTUM_US: u64 = 20_000;
        let mask = arch::smp::online_mask();
        let mut stopped = 0u32;
        for cpu in 1..arch::smp::MAX_CPUS {
            if self.scheduler.current_on(cpu).unwrap().is_none()
                || !arch::smp::user_slice_exceeds(cpu, QUANTUM_US)
            {
                continue;
            }
            let bit = 1u64 << (mask & ((1 << cpu) - 1)).count_ones();
            if self
                .scheduler
                .has_ready_where(|task| task.deferred.is_none() && task.affinity & bit != 0)
            {
                arch::smp::request_stop(cpu);
                stopped |= 1 << cpu;
            }
        }
        if stopped != 0 {
            self.join_users(|cpu| stopped & (1 << cpu) != 0);
        }
    }
    fn join_users(&mut self, ready: impl Fn(usize) -> bool) {
        for cpu in 1..arch::smp::MAX_CPUS {
            if self.scheduler.current_on(cpu).unwrap().is_none() || !ready(cpu) {
                continue;
            }
            let result = arch::smp::join_user(cpu);
            let tid = self.scheduler.current_on(cpu).unwrap().unwrap();
            self.charge_thread(tid, 1, result.elapsed);
            let task = self.scheduler.current_context_mut_on(cpu).unwrap();
            let slot = task.slot;
            task.registers = result.context;
            match result.cause {
                arch::smp::UserReturn::Preempted => {}
                arch::smp::UserReturn::Syscall => task.deferred = Some(Deferred::Syscall),
                arch::smp::UserReturn::PageFault(fault) => {
                    task.deferred = Some(Deferred::PageFault(fault));
                }
                arch::smp::UserReturn::Fault(fault) => {
                    task.deferred = Some(Deferred::Exception(fault));
                }
            }
            self.scheduler.yield_on(cpu).expect("joined AP context");
            let accounting = &mut self
                .processes
                .inspect_mut(self.process_refs[slot].as_ref().unwrap())
                .unwrap()
                .accounting;
            accounting.user_ticks = accounting.user_ticks.saturating_add(result.elapsed);
        }
    }

    /// Execute captured services under the BSP owner without executing user
    /// instructions on the BSP. A logical current thread is required by the
    /// dispatcher, but its user context is not installed until an eligible CPU runs it.
    fn drain_deferred(&mut self) {
        while let Some(dispatch) = self
            .scheduler
            .dispatch_where(0, |task| task.deferred.is_some())
            .unwrap()
        {
            let task = dispatch.context;
            let slot = task.slot;
            let frame = task.registers;
            let deferred = task.deferred.take().unwrap();
            self.account_cpu(1);
            self.cpu_slot = Some(slot);
            // Thread control and exception dispatch may inspect any thread.
            if match deferred {
                Deferred::Syscall => !crate::syscall::session::runs_beside_users(&frame),
                Deferred::PageFault(_) => false,
                Deferred::Exception(_) => true,
            } {
                self.stop_users();
            }
            match deferred {
                Deferred::Syscall => crate::syscall::session::service(self, frame),
                Deferred::PageFault(fault) => {
                    if !self.recover_user_fault(fault) {
                        self.stop_users();
                        let mut context = frame;
                        if self.dispatch_fault(slot, fault.unresolved(), &mut context) {
                            self.scheduler.current_context_mut().unwrap().registers = context;
                        }
                    }
                }
                Deferred::Exception(fault) => {
                    let mut context = frame;
                    if self.dispatch_fault(slot, fault, &mut context) {
                        self.scheduler.current_context_mut().unwrap().registers = context;
                    }
                }
            }
            self.account_cpu(1);
            self.cpu_slot = None;
            self.cpu_thread = None;
            if self.scheduler.current().is_some() {
                self.scheduler
                    .yield_current()
                    .expect("deferred service complete");
            }
        }
    }

    pub(crate) fn can_resume_bsp(&mut self) -> bool {
        self.scheduler
            .current_context_mut()
            .is_ok_and(|task| task.affinity & 1 != 0)
            && !self
                .scheduler
                .has_ready_where(|task| task.deferred.is_some())
    }

    /// Publish only admitted user contexts after all owner-side work completes.
    /// An AP whose slice is still live keeps it.
    pub(crate) fn launch_users(&mut self) {
        self.reap_users();
        let mask = arch::smp::online_mask();
        for cpu in 1..arch::smp::MAX_CPUS {
            if mask & (1 << cpu) == 0 || self.scheduler.current_on(cpu).unwrap().is_some() {
                continue;
            }
            if let Some((root, teb, registers)) = self.dispatch_on_ap(cpu) {
                arch::smp::launch_user(cpu, root, teb, registers);
            }
        }
    }

    pub(crate) fn pointer_caps(&self) -> u64 {
        let ps2 = self.input.as_ref();
        let usb = self.devices.usb.as_ref().map(|(_, c)| c.controller());
        let mouse = ps2.is_some_and(|c| c.channels().1)
            || usb.as_ref().is_some_and(|c| c.channels().1)
            || self.devices.ehci.iter().flatten().any(|(_, hc)| hc.controller().channels().1);
        let wheel = ps2.is_some_and(|c| c.has_wheel()) || usb.is_some_and(|c| c.has_wheel())
            || self.devices.ehci.iter().flatten().any(|(_, hc)| hc.controller().has_wheel());
        u64::from(mouse) | (u64::from(wheel) << 1)
    }

    fn timer_period(&self) -> u32 {
        self.timer_requests.iter().flatten().copied().min().unwrap_or(10)
    }

    fn replace_timer_request(&mut self, slot: usize, request: Option<u32>) {
        let old = self.timer_period();
        self.timer_requests[slot] = request;
        let new = self.timer_period();
        if old != new {
            arch::timer_period(new);
        }
    }

    pub(crate) fn timer_resolution(&mut self, slot: usize, frame: &Context) -> u64 {
        const FAULT: u64 = 0xc0000005;
        const NOT_SET: u64 = 0xc0000245;
        const MS: u32 = 10_000;
        if frame.arg(0) == abi::CLOCK_QUERY_RESOLUTION {
            let actual = self.timer_period() * MS;
            return if self.write(slot, frame.arg(1), &(10 * MS)).is_err()
                || self.write(slot, frame.arg(2), &MS).is_err()
                || self.write(slot, frame.arg(3), &actual).is_err()
            {
                FAULT
            } else {
                0
            };
        }
        let request = (frame.arg(2) as u8 != 0).then(|| (frame.arg(1) as u32 / MS).clamp(1, 10));
        // Validate and publish the resulting period before touching the PIT.
        let mut next = self.timer_requests;
        next[slot] = request;
        let actual = next.iter().flatten().copied().min().unwrap_or(10) * MS;
        if self.write(slot, frame.arg(3), &actual).is_err() {
            return FAULT;
        }
        if request.is_none() && self.timer_requests[slot].is_none() {
            return NOT_SET;
        }
        self.replace_timer_request(slot, request);
        0
    }

    /// Select the BSP's next user context, halting until there is one.
    pub(crate) fn next(held: &mut Held) -> (u64, *const Context, u64) {
        let mut poll = Default::default();
        // The shorter period that is in effect. Each change takes three port
        // writes, so it lasts until a thread runs.
        let mut shortened = None;
        loop {
            let world = held.world();
            let selected = world.select_next();
            if selected.is_some() && shortened.is_some() {
                arch::timer_period(world.timer_period());
            }
            if let Some(selected) = selected {
                return selected;
            }
            // The polled GPU has no completion IRQ. Only shorten a halt
            // while a frame loan is outstanding, never a user quantum.
            // Network adapters are polled as well.
            let requested = world.timer_period();
            let now = world.clock.milliseconds();
            let network = world.devices.networks.iter().flatten()
                .filter_map(|(_, network)| network.ip.client.patience(now))
                .min()
                .filter(|&ms| ms < requested.into())
                .map(|ms| ms as u32);
            let wake = world.display.gpu.as_mut()
                .and_then(|gpu| gpu.idle_period(&mut poll, requested))
                .into_iter()
                .chain(network)
                .min();
            if wake != shortened {
                arch::timer_period(wake.unwrap_or(requested));
                shortened = wake;
            }
            held.idle();
            let world = held.world();
            world.reap_users();
            world.preempt_users();
            world.account_cpu(1);
        }
    }
    fn select_next(&mut self) -> Option<(u64, *const Context, u64)> {
        // Recovery may retire a process. Only run it at a dispatch
        // boundary, never in the syscall fast path resuming a task.
        self.service_compositor();
        self.pump();
        self.drain_deferred();
        self.drain_job_exits();
        self.pump();
        // Alternate primary-thread preference with unrestricted eligible FIFO selection.
        // An AP-eligible thread must also get a BSP turn if frequent
        // kernel entries keep cancelling its AP slices before execution.
        let prefer = self.prefer_primary;
        self.prefer_primary = !prefer;
        let selected = self
            .scheduler
            .dispatch_preferred(
                0,
                |task| task.deferred.is_none() && task.affinity & 1 != 0,
                |task| {
                    arch::smp::online_count() > 1
                        && prefer
                        && task.primary
                },
            )
            .expect("BSP dispatch")
            .map(|d| {
                (
                    d.context.slot,
                    &raw const d.context.registers,
                    d.context.teb,
                )
            });
        if let Some((slot, context, teb)) = selected {
            let root = self.task(slot).space.as_ref().unwrap().root();
            self.account_cpu(2);
            self.launch_users();
            return Some((root, context, teb));
        }
        self.launch_users();
        self.account_cpu(0);
        None
    }
    // The BSP changes accounting modes only at stopped entry/exit and
    // the scheduler's actual idle interval. Kernel time includes idle in the
    // public API, while these private counters remain disjoint.
    pub(crate) fn account_cpu(&mut self, mode: usize) {
        let now = self.clock.performance_count();
        let elapsed = now.saturating_sub(self.cpu_since);
        self.cpu_times[self.cpu_mode] = self.cpu_times[self.cpu_mode].saturating_add(elapsed);
        if let Some(tid) = self.cpu_thread && self.cpu_mode != 0 {
            self.charge_thread(tid, self.cpu_mode - 1, elapsed);
        }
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
            self.cpu_thread = None;
        }
        if mode == 2 {
            self.cpu_thread = self.scheduler.current();
            self.cpu_slot = self
                .scheduler
                .current_context_mut()
                .ok()
                .map(|task| task.slot);
        }
        self.cpu_since = now;
        self.cpu_mode = mode;
        #[cfg(feature = "virgl-profile")]
        if mode != 1 && let Some(gpu) = self.display.gpu.as_mut() {
            gpu.cadence().resume(mode == 0, crate::drivers::clock::stamp);
        }
    }
    pub(crate) fn create_persistent_file(
        &mut self,
        path: &[u16],
        kind: deados_kernel::io::Kind,
        basic: deados_kernel::io::Basic,
    ) -> Result<u64, deados_kernel::io::storage::Error> {
        self.storage
            .as_mut()
            .ok_or(deados_kernel::io::storage::Error::Unsupported)?
            .store
            .get_mut()
            .create(path, kind, basic, &mut self.memory)
    }
    /// Publish a file just created on a writable on-demand volume.
    pub(crate) fn install_created_file(
        &mut self,
        path: &[u16],
        kind: deados_kernel::io::Kind,
        basic: deados_kernel::io::Basic,
        id: u64,
    ) -> Result<deados_kernel::io::Node<'static>, u32> {
        self.storage.as_mut().ok_or(0xc00000bbu32)?.install_created(
            &mut self.files,
            &mut self.memory,
            path,
            kind,
            basic,
            id,
        )
    }
    /// Materialize immutable on-disk metadata using the stopped BSP's
    /// namespace and cache owners.
    pub(crate) fn lookup_lazy_file(
        &mut self,
        path: &[u16],
        insensitive: bool,
        canonical: &mut [u16; 512],
    ) -> Result<Option<(deados_kernel::io::Node<'static>, usize)>, u32> {
        if let Some(storage) = self.storage.as_mut() {
            storage.lookup_lazy(
                &mut self.files,
                &mut self.memory,
                path,
                insensitive,
                canonical,
            )
        } else {
            Ok(None)
        }
    }
    pub(crate) fn ensure_lazy_file(
        &mut self,
        node: deados_kernel::io::Node<'static>,
    ) -> Result<(), u32> {
        if let Some(storage) = self.storage.as_mut() {
            storage.ensure_lazy_file(&self.files, &mut self.memory, node)?;
        }
        Ok(())
    }
    pub(crate) fn resume_wlan(&mut self, index: usize) -> u32 {
        self.devices.resume_wlan(index, &mut self.memory, false)
    }

    /// Private VirtualAlloc and deferred writable image pages may use disk capacity.
    /// Report the actual allocator and mapping-table bounds.
    pub(crate) fn memory_status(&self, slot: usize) -> [u64; 6] {
        let stats = self.memory.statistics();
        let total = self.memory.ram_pages() as u64 * 4096;
        let free = stats.free_pages as u64 * 4096;
        let task = self.task(slot);
        let space = task.space.as_ref().unwrap();
        let mapped = space.committed_page_count();
        let limit = space.mapping_limit();
        let page_limit = limit.min(self.memory.commit_limit());
        let commit_available = limit
            .saturating_sub(mapped)
            .min(self.memory.private_commit_available());
        // NT reports the span from the lowest to the highest user address
        // (x64: 0x7FFFFFFE0000, WoW64 without large-address awareness:
        // 0x7FFE0000).
        let layout = task.regions.layout();
        let virtual_total = layout.end() - layout.start();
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
        // Commit includes resident frames (including dynamic volume loans)
        // and reserved demand-zero charges. The broader NT system-cache and
        // pageable/nonpageable pool counters are not implemented.
        [
            self.memory.committed_pages() as u64,
            self.memory.commit_limit() as u64,
            self.memory.peak_committed_pages() as u64,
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
            self.live_threads.iter().flatten().count() as u64,
        ]
    }
    pub(crate) fn system_times(&mut self) -> [u64; 3] {
        let (records, count) = self.processor_times();
        let mut total = [0u64; 3];
        for record in &records[..count] {
            for (sum, value) in total.iter_mut().zip(record) {
                *sum = sum.saturating_add(*value);
            }
        }
        total
    }
    /// Public x64 SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION is 48 bytes;
    /// the three remaining qwords hold documented reserved fields/padding.
    pub(crate) fn processor_times(&mut self) -> ([[u64; 6]; arch::smp::MAX_CPUS], usize) {
        self.account_cpu(1);
        let convert = |ticks: u64| {
            (u128::from(ticks) * 10_000_000 / u128::from(self.clock.frequency())) as u64
        };
        // AP workers use the same QEMU TSC rate; only deltas are consumed.
        // Synchronous work has joined before a system-time syscall runs.
        let mut records = [[0u64; 6]; arch::smp::MAX_CPUS];
        records[0][..3].copy_from_slice(&[
            convert(self.cpu_times[0]),
            convert(self.cpu_times[0].saturating_add(self.cpu_times[1])),
            convert(self.cpu_times[2]),
        ]);
        let ticks = arch::smp::worker_ticks();
        let users = arch::smp::user_ticks();
        let mask = arch::smp::online_mask();
        let mut count = 1;
        for cpu in 1..arch::smp::MAX_CPUS {
            if mask & (1 << cpu) == 0 {
                continue;
            }
            let user = users[cpu]
                .saturating_sub(self.ap_user_at_start[cpu])
                .min(self.cpu_since);
            let busy_kernel = ticks[cpu]
                .saturating_sub(self.ap_ticks_at_start[cpu])
                .min(self.cpu_since - user);
            records[count][0] = convert(self.cpu_since - busy_kernel - user);
            records[count][1] = convert(self.cpu_since - user);
            records[count][2] = convert(user);
            count += 1;
        }
        (records, count)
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
/// IRQ0 arrives only from user mode or the architecture's idle loop. At
/// this boundary the BSP has stopped the user thread and holds no Rust loans.
unsafe fn timer_dispatch(frame: Context) -> *const Context {
    let mut held = Held::owner();
    let world = held.world();
    world.reap_users();
    world.preempt_users();
    world.account_cpu(1);
    let slot = world.scheduler.current_context_mut().unwrap().slot;
    let root = world.task(slot).space.as_ref().unwrap().root();
    physical::leave_user_root(root);
    world.scheduler.current_context_mut().unwrap().registers = frame;
    if world.scheduler.current().is_some() {
        world.scheduler.yield_current().expect("timer quantum");
    }
    let (root, context, teb) = World::next(&mut held);
    arch::user::select_user_base(teb);
    unsafe { physical::activate(root) };
    context
}

/// An AP returned a service request or fault while the BSP ran user code.
/// Service it now rather than at the next BSP tick or system call. A late
/// wake for a request that is already done resumes the BSP thread.
unsafe fn work_dispatch(frame: Context) -> *const Context {
    let mut held = Held::owner();
    let reschedule = held.take_reschedule();
    let world = held.world();
    world.account_cpu(1);
    world.reap_users();
    let slot = world.scheduler.current_context_mut().unwrap().slot;
    let root = world.task(slot).space.as_ref().unwrap().root();
    physical::leave_user_root(root);
    world.scheduler.current_context_mut().unwrap().registers = frame;
    if !reschedule && world.can_resume_bsp() {
        world.launch_users();
        world.account_cpu(2);
        unsafe { physical::activate(root) };
        return &raw const world.scheduler.current_context_mut().unwrap().registers;
    }
    world.scheduler.yield_current().expect("BSP work handoff");
    let (root, context, teb) = World::next(&mut held);
    arch::user::select_user_base(teb);
    unsafe { physical::activate(root) };
    context
}

unsafe fn dispatch(frame: Context) -> *const Context {
    // Syscalls and CPL3 page-fault recovery borrow only on their stopped CPU
    // entry lanes. Neither lane can interrupt a live mutable runtime borrower.
    let mut held = Held::owner();
    unsafe { crate::syscall::session::dispatch(&mut held, frame) }
}
