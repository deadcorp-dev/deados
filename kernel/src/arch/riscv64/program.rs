//! Run a native program from the disk, for the boot option `run=`. There are no
//! process and system call layers yet, so this runs one program at a time, with
//! one thread, and has only the services below.
use super::{
    MEMORY, float, free_pages, hart,
    lock::Lock,
    log,
    paging::{self, Kernel},
    storage::Volume,
    trap::{self, BREAKPOINT, Frame, ILLEGAL, SOFTWARE, SYSTEM_CALL, TIMER},
};
use crate::arch::physical::{Physical, mapping_metadata, read_user, table_io, window};
use core::{cell::OnceCell, fmt, ops::Range, slice};
use deados_kernel::{
    io::{foreign::MOUNT_PREFIX, storage::Error as DiskError},
    memory::{
        AddressSpace, FrameRun, PAGE_BYTES, PageInitializer, PhysicalMemory, Protection,
        SharedFrame, SpaceBuilder, SpaceError, UserLayout,
    },
    process::{
        self, NATIVE_MACHINE, StackLayout, UnboundImage,
        modules::{self, Catalog, ModuleName},
        shared_data, startup,
    },
};
use deados_pe::{Binding, File, Machine, Symbol};

/// A program and its libraries
const MODULES: usize = 8;
const BINDINGS: usize = 1024;
// The addresses are those that AMD64 uses.
const LIBRARIES: u64 = 0x1_8000_0000;
const STACK: u64 = 0x7_0000_0000;
const LARGEST_STACK: u64 = 64 << 20;
const VERSION: [u32; 3] = [10, 0, 26100];

// System calls: the number is in t0, and the arguments are where a function
// would have them.
const NUMBER: usize = 5;
const FIRST_ARGUMENT: usize = 10;
const TERMINATE_PROCESS: usize = 0x2c;
const YIELD_EXECUTION: usize = 0x46;
const DEBUG_STRING: usize = deados_abi::DEBUG_STRING_SERVICE as usize;

// Values of NTSTATUS
const DATATYPE_MISALIGNMENT: u32 = 0x8000_0002;
const BREAKPOINT_REACHED: u32 = 0x8000_0003;
const NOT_IMPLEMENTED: u32 = 0xc000_0002;
const ACCESS_VIOLATION: u32 = 0xc000_0005;
const INVALID_HANDLE: u32 = 0xc000_0008;
const INVALID_PARAMETER: u32 = 0xc000_000d;
const ILLEGAL_INSTRUCTION: u32 = 0xc000_001d;

/// Why a program does not start
enum Refusal {
    Name(modules::Error),
    Missing(ModuleName),
    Disk(ModuleName, DiskError),
    Machine(ModuleName, Machine),
    Image(ModuleName, process::Error),
    Modules(modules::Error),
    Startup,
    Memory(SpaceError),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(error) => write!(f, "file name: {error:?}"),
            Self::Missing(name) => write!(f, "{} is missing", name.as_str()),
            Self::Disk(name, error) => write!(f, "reading {}: {error:?}", name.as_str()),
            Self::Machine(name, machine) => write!(f, "{} is for {machine:?}", name.as_str()),
            Self::Image(name, error) => write!(f, "{}: {error:?}", name.as_str()),
            Self::Modules(error) => write!(f, "modules: {error:?}"),
            Self::Startup => write!(f, "startup data"),
            Self::Memory(error) => write!(f, "memory: {error:?}"),
        }
    }
}

impl From<SpaceError> for Refusal {
    fn from(error: SpaceError) -> Self {
        Self::Memory(error)
    }
}

/// Memory of the kernel's own that is needed until the program runs
struct Buffer {
    run: Option<FrameRun>,
    length: usize,
}

impl Buffer {
    /// The memory may contain anything.
    fn new(length: usize) -> Result<Self, SpaceError> {
        let pages = length.div_ceil(PAGE_BYTES as usize).max(1);
        let mut memory = MEMORY.lock();
        let memory = memory.as_mut().expect("admitted memory");
        let run = memory.allocate_run(pages).map_err(SpaceError::Physical)?;
        Ok(Self {
            run: Some(run),
            length,
        })
    }

    fn start(&self) -> *mut u8 {
        window(self.run.as_ref().expect("live buffer").address())
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: the run belongs to this buffer and covers the length.
        unsafe { slice::from_raw_parts(self.start(), self.length) }
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and this is the only reference.
        unsafe { slice::from_raw_parts_mut(self.start(), self.length) }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        let mut memory = MEMORY.lock();
        let memory = memory.as_mut().expect("admitted memory");
        let run = self.run.take().expect("live buffer");
        memory.release_run(run).expect("buffer memory");
    }
}

/// The program that runs, from its first instruction until it has ended
struct Running {
    space: AddressSpace<0>,
    registers: float::State,
    status: u32,
}
static RUNNING: Lock<Option<Running>> = Lock::new(None);

/// Run a program and report how it ended. The line has the name of a file in
/// the root directory, and arguments.
pub(super) fn run(kernel: &Kernel, volume: &mut Volume, line: &str, frequency: u64) {
    let before = free_pages();
    match execute(kernel, volume, line, frequency) {
        Ok(status) => log!("program=\"{line}\" exited status={status:#x}"),
        Err(reason) => log!("program=\"{line}\" not started: {reason}"),
    }
    assert_eq!(free_pages(), before, "memory was lost");
}

fn execute(
    kernel: &Kernel,
    volume: &mut Volume,
    line: &str,
    frequency: u64,
) -> Result<u32, Refusal> {
    let (space, entry, stack) = load(kernel, volume, line, frequency)?;
    let running = Running {
        space,
        registers: {
            let mut memory = MEMORY.lock();
            let memory = memory.as_mut().expect("admitted memory");
            float::State::new(memory).expect("page for registers")
        },
        status: 0,
    };
    let root = running.space.root();
    let mut frame = Frame::user(entry as usize);
    *frame.register(2) = stack as usize;
    *frame.register(4) = startup::TEB as usize;
    *RUNNING.lock() = Some(running);
    paging::code_changed();
    // SAFETY: the builder linked the kernel's half. Only `resolve` changes the
    // space until the program has ended.
    unsafe {
        paging::enter(root);
        trap::run(&frame, trap);
    }
    paging::leave();

    let running = RUNNING.lock().take().expect("the program that ended");
    let mut memory = MEMORY.lock();
    let memory = memory.as_mut().expect("admitted memory");
    running.registers.release(memory);
    running
        .space
        .retire(memory, &mut Physical)
        .map_err(|(error, _)| error)
        .expect("retire an address space");
    Ok(running.status)
}

/// Read a program and all that it needs, and map it. Returns its memory, where
/// it starts and the top of its stack.
#[inline(never)]
fn load(
    kernel: &Kernel,
    volume: &mut Volume,
    line: &str,
    frequency: u64,
) -> Result<(AddressSpace<0>, u64, u64), Refusal> {
    let files = [const { OnceCell::new() }; MODULES];
    let mut catalog = Catalog::<MODULES>::new();
    let program = line.split(' ').next().unwrap_or_default();
    let mut next = Some(ModuleName::new(program).map_err(Refusal::Name)?);
    while let Some(name) = next {
        // The file of a module has the module's place in the catalogue.
        let Some(place) = files.get(catalog.len()) else {
            return Err(Refusal::Modules(modules::Error::Capacity));
        };
        let (path, buffer) = read(volume, name)?;
        let file = File::parse(place.get_or_init(|| buffer).bytes())
            .map_err(|error| Refusal::Image(name, process::Error::Image(error)))?;
        if file.machine() != NATIVE_MACHINE {
            return Err(Refusal::Machine(name, file.machine()));
        }
        add(&mut catalog, name, file, &path).map_err(Refusal::Modules)?;
        next = match catalog.find("ntdll.dll") {
            Some(_) => missing(&catalog).map_err(Refusal::Modules)?,
            None => Some(ModuleName::new("ntdll.dll").expect("fixed name")),
        };
    }
    let entry = catalog
        .resolve("ntdll.dll", Symbol::Name("DeadosProcessStart"))
        .map_err(Refusal::Modules)?;

    let modules = || (0..catalog.len()).filter_map(|index| catalog.get(index));
    let largest = modules().map(|module| module.file.image_bytes).max();
    let mut storage = Buffer::new(largest.unwrap_or(0) as usize)?;
    let mut memory = MEMORY.lock();
    let memory = memory.as_mut().expect("admitted memory");
    let shared = system_data(memory, frequency)?;
    let space = map(
        kernel,
        memory,
        &catalog,
        &files,
        &mut storage,
        &shared,
        line,
    );
    memory
        .release_shared(shared)
        .map_err(|(error, _)| error)
        .expect("page of system data");
    let (space, stack) = space?;
    Ok((space, entry, stack))
}

/// Read a file from the root directory. Returns its path too, as programs
/// write it.
fn read(volume: &mut Volume, name: ModuleName) -> Result<(Path, Buffer), Refusal> {
    const SEPARATOR: u16 = b'\\' as u16;
    // The volume's paths start with this, a separator and a drive letter.
    const START: usize = MOUNT_PREFIX.len() + 1;
    let mut units = [0; 512];
    let file = (0..volume.count()).find_map(|index| {
        let (entry, end) = volume.record(index, &mut units)?;
        let separators = units[START..end].iter().filter(|&&unit| unit == SEPARATOR);
        (separators.count() == 1 && entry.name.as_str().eq_ignore_ascii_case(name.as_str()))
            .then_some((entry, end))
    });
    let (file, end) = file.ok_or(Refusal::Missing(name))?;
    units[START - 1] = units[START];
    units[START] = u16::from(b':');
    let path = Path {
        units,
        range: START - 1..end,
    };
    let mut buffer = Buffer::new(file.length)?;
    volume
        .load(file.id, buffer.bytes_mut())
        .map_err(|error| Refusal::Disk(name, error))?;
    Ok((path, buffer))
}

struct Path {
    units: [u16; 512],
    range: Range<usize>,
}

/// Choose an address for a module. It moves if its own is taken.
fn add<'f>(
    catalog: &mut Catalog<'f, MODULES>,
    name: ModuleName,
    file: File<'f>,
    path: &Path,
) -> Result<(), modules::Error> {
    const NO_RELOCATIONS: u16 = 1;
    let mut result = catalog.add(name.as_str(), file, file.preferred_base);
    if file.characteristics & NO_RELOCATIONS == 0 {
        let mut others = (LIBRARIES..).step_by(1 << 16);
        while result == Err(modules::Error::Overlap) {
            let base = others.next().expect("the range has no end");
            result = catalog.add(name.as_str(), file, base);
        }
    }
    let index = result?;
    catalog.set_path(index, &path.units[path.range.clone()])?;
    let base = catalog.get(index).map_or(0, |module| module.base);
    log!(
        "module=\"{}\" base={base:#x} preferred={:#x} bytes={:#x}",
        name.as_str(),
        file.preferred_base,
        file.image_bytes
    );
    Ok(())
}

/// The next library that a module needs and that is not in the catalogue
fn missing(catalog: &Catalog<'_, MODULES>) -> Result<Option<ModuleName>, modules::Error> {
    catalog.check_dependencies(|image, library, symbol| {
        log!("unresolved import image=\"{image}\" library=\"{library}\" {symbol:?}");
    })
}

fn system_data(memory: &mut PhysicalMemory<'_>, frequency: u64) -> Result<SharedFrame, SpaceError> {
    // Of the processor features that Windows defines, only this one is not
    // about other processors: data cannot run.
    let mut features = [false; 64];
    features[12] = true;
    let data = shared_data::initial(
        VERSION,
        &deados_abi::ascii_wide::<10>("C:\\Windows"),
        memory.ram_pages() as u64,
        frequency,
        &features,
        hart::online().count_ones(),
    );
    let frame = memory.allocate().map_err(SpaceError::Physical)?;
    Physical
        .initialize(frame.address(), &data)
        .expect("page of system data");
    memory
        .share(frame)
        .map_err(|(error, _)| SpaceError::Physical(error))
}

/// Build the address space. The second result is the top of the stack.
fn map(
    kernel: &Kernel,
    memory: &mut PhysicalMemory<'_>,
    catalog: &Catalog<'_, MODULES>,
    files: &[OnceCell<Buffer>; MODULES],
    storage: &mut Buffer,
    shared: &SharedFrame,
    line: &str,
) -> Result<(AddressSpace<0>, u64), Refusal> {
    let program = catalog.get(0).expect("the program");
    // Stacks cannot grow yet, so all of it is committed but the lowest page.
    let layout = StackLayout::from_pe(&program.file)
        .ok()
        .filter(|layout| layout.reserve <= LARGEST_STACK)
        .ok_or(Refusal::Startup)?;
    let (limit, top) = (STACK + PAGE_BYTES, STACK + layout.reserve);

    let mut builder =
        SpaceBuilder::<0>::new_dynamic(kernel.links, memory, mapping_metadata, table_io())?;
    let mut bindings = [Binding::EMPTY; BINDINGS];
    for (index, file) in files.iter().enumerate() {
        let (Some(module), Some(file)) = (catalog.get(index), file.get()) else {
            break;
        };
        let refused = |error| Refusal::Image(module.name, error);
        let image = UnboundImage::prepare_for_layout(
            file.bytes(),
            storage.bytes_mut(),
            module.base,
            UserLayout::Native64,
            index != 0,
        )
        .map_err(refused)?
        .bind(&mut bindings, |library, symbol| {
            catalog.resolve(library, symbol).map_err(modules::Error::pe)
        })
        .map_err(|(error, _)| refused(error))?;
        builder.image(&image, &mut Physical)?;
    }

    let mut data = [0; startup::CAPACITY];
    let mut command = [0; 512];
    let command = command.get_mut(..line.len()).ok_or(Refusal::Startup)?;
    for (unit, byte) in command.iter_mut().zip(line.bytes()) {
        *unit = u16::from(byte);
    }
    let input = deados_parameters::Input {
        directory: &deados_abi::ascii_wide::<3>("C:\\"),
        dll_path: &deados_abi::ascii_wide::<3>("C:\\"),
        image_path: catalog.path(0).expect("path of the program"),
        command_line: command,
        window_title: &[],
        desktop: &[],
        shell: &[],
        environment: &[0, 0],
    };
    let processors = hart::online().count_ones();
    let extent = startup::build(
        input,
        program.base,
        limit,
        top - limit,
        VERSION,
        processors,
        &mut data,
    )
    .map_err(|()| Refusal::Startup)?;
    for (address, page) in (startup::BASE..)
        .step_by(PAGE_BYTES as usize)
        .zip(data[..extent].chunks(PAGE_BYTES as usize))
    {
        builder.map(address, Protection::ReadWrite, page, &mut Physical)?;
    }
    builder.system_data(shared)?;
    let mut space = builder.seal();
    let committed = space.edit_dynamic(memory, &mut Physical, |edit| {
        edit.commit_zeroed(limit, top - limit, Protection::ReadWrite)
    });
    if let Err(error) = committed {
        space
            .retire(memory, &mut Physical)
            .map_err(|(error, _)| error)
            .expect("retire an address space");
        return Err(error.into());
    }
    Ok((space, top))
}

/// Handle a trap from the program.
fn trap(frame: &mut Frame, cause: usize, value: usize) {
    if matches!(cause, TIMER | SOFTWARE) {
        return;
    }
    let mut guard = RUNNING.lock();
    let running = guard.as_mut().expect("running program");
    let end = match cause {
        SYSTEM_CALL => running.service(frame),
        ILLEGAL if running.registers.enable(frame) => None,
        _ => running.fault(frame.pc, cause, value),
    };
    if let Some(status) = end {
        running.status = status;
        drop(guard);
        // Back to `execute`
        trap::leave();
    }
}

impl Running {
    /// Handle a system call. A result ends the program with that status.
    fn service(&mut self, frame: &mut Frame) -> Option<u32> {
        float::system_call(frame);
        let [first, second, third] = [0, 1, 2].map(|n| *frame.register(FIRST_ARGUMENT + n));
        let status = match *frame.register(NUMBER) {
            TERMINATE_PROCESS if first == usize::MAX => return Some(second as u32),
            TERMINATE_PROCESS => INVALID_HANDLE,
            // There is nothing else to run.
            YIELD_EXECUTION => 0,
            DEBUG_STRING => self.print(first as u64, second, third),
            _ => NOT_IMPLEMENTED,
        };
        // Registers hold 32-bit values with the sign extended.
        *frame.register(FIRST_ARGUMENT) = status as i32 as usize;
        // Past the ECALL instruction
        frame.pc += 4;
        None
    }

    /// Log a text of single bytes.
    fn print(&self, address: u64, length: usize, width: usize) -> u32 {
        let mut text = [0; deados_abi::DEBUG_STRING_UNITS];
        let Some(text) = text.get_mut(..length).filter(|text| !text.is_empty()) else {
            return INVALID_PARAMETER;
        };
        match width {
            1 => {}
            2 => return NOT_IMPLEMENTED,
            _ => return INVALID_PARAMETER,
        }
        if read_user(&self.space, address, text).is_err() {
            return ACCESS_VIOLATION;
        }
        log!("program says \"{}\"", text.escape_ascii());
        0
    }

    /// Handle an exception. Programs cannot handle them yet, so one ends the
    /// program unless the kernel can continue it.
    fn fault(&mut self, pc: usize, cause: usize, value: usize) -> Option<u32> {
        let address = value as u64;
        if let Some(access) = paging::access(cause)
            && paging::resolve(&mut self.space, address, access).is_ok()
        {
            return None;
        }
        let name = trap::name(cause);
        let status = match cause {
            0 | 4 | 6 => DATATYPE_MISALIGNMENT,
            1 | 5 | 7 => ACCESS_VIOLATION,
            _ if paging::access(cause).is_some() => ACCESS_VIOLATION,
            ILLEGAL => ILLEGAL_INSTRUCTION,
            BREAKPOINT => BREAKPOINT_REACHED,
            _ => panic!("{name} in a program, cause={cause:#x} value={value:#x} pc={pc:#x}"),
        };
        log!("program stopped by \"{name}\" value={value:#x} pc={pc:#x}");
        Some(status)
    }
}
