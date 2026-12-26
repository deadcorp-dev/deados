//! Owns the initial PE verification process and its native execution resources.
//! The desktop/session runtime extends this boundary; CPU code owns no policy.
use crate::{
    arch::{
        self,
        physical::{self, Physical},
        user::Context,
    },
    drivers::serial::Serial,
};
use core::{fmt::Write, mem::MaybeUninit};
use deados_bootinfo::BootInfo;
use deados_kernel::{
    executive::Scheduler,
    memory::{Access, AddressSpace, PhysicalMemory, Protection, SpaceBuilder},
    objects::ObjectStore,
    process::{Process, ProcessId, UnboundImage},
    security::{Sid, Token},
};
#[path = "desktop.rs"]
pub(crate) mod desktop;
pub(crate) use desktop::run as desktop_start;

#[repr(C, align(4096))]
struct Tables([[u64; 512]; 16]);
static mut TABLES: Tables = Tables([[0; 512]; 16]);
static mut IMAGE: [u8; 131072] = [0; 131072];
struct Runtime {
    memory: PhysicalMemory<'static>,
    processes: ObjectStore<Process<'static, 16>, 2>,
    scheduler: Scheduler<Context, 2>,
    space: Option<AddressSpace<128>>,
    pid: ProcessId,
    yielded: bool,
    displayed: bool,
}
static mut RUNTIME: MaybeUninit<Runtime> = MaybeUninit::uninit();
const STACK_BASE: u64 = 0x700000000;
const STACK_BYTES: u64 = 32768;

/// Initial boot grants permanent immutable boot modules and exclusive IMAGE,
/// TABLES and runtime slots, once, before native dispatch or user execution.
pub(crate) unsafe fn verify(boot: &BootInfo<'static>, mut memory: PhysicalMemory<'static>) -> ! {
    let module = boot
        .modules()
        .find(|m| m.command == "deados-user-test.exe")
        .expect("owned PE module");
    assert!(
        boot.usable_range(module.start, module.end - module.start),
        "PE source RAM"
    );
    let source = unsafe {
        core::slice::from_raw_parts(
            physical::window::<u8>(module.start),
            (module.end - module.start) as usize,
        )
    };
    let file = deados_pe::File::parse(source).expect("owned executable PE");
    let image = unsafe { &mut *(&raw mut IMAGE) };
    let image = UnboundImage::prepare(source, image, file.preferred_base)
        .expect("private executable image")
        .bind(&mut [], |_, _| Err(deados_pe::Error::Unresolved))
        .expect("complete PE imports");
    let entry = image.entry().expect("admitted executable entry");
    let tables = (&raw mut TABLES).cast::<[[u64; 512]; 16]>();
    let tables_physical = physical::image_physical(tables);
    let words = unsafe { &mut *tables };
    let mut space =
        SpaceBuilder::<128>::new(words, tables_physical, physical::kernel_links(), &mut memory)
            .expect("detached process tables");
    space.image(&image, &mut Physical).expect("actual PE pages");
    for offset in (0..STACK_BYTES).step_by(4096) {
        space
            .map(
                STACK_BASE + offset,
                Protection::ReadWrite,
                &[],
                &mut Physical,
            )
            .expect("owned user stack");
    }
    let space = space.seal();
    let root = space.root();
    let process = Process::<16>::new(image, Token::new(Sid::LOCAL_SYSTEM, 0, 1), None)
        .expect("initial process owner");
    let pid = process.id();
    let mut processes = ObjectStore::<_, 2>::new().expect("process registry");
    let reference = processes.create(process).expect("process object");
    let mut scheduler = Scheduler::<Context, 2>::new();
    let tid = scheduler
        .spawn(
            &mut processes,
            &reference,
            Context::new(entry, STACK_BASE + STACK_BYTES, [0; 2]),
            8,
        )
        .expect("native thread");
    processes
        .release(reference)
        .expect("scheduler retains process");
    let _ = writeln!(
        Serial::emergency(),
        "deados: PE ready pid={} tid={} entry={entry:#x} root={root:#x} pages={}",
        pid.raw(),
        tid.raw(),
        space.page_count()
    );
    let slot = (&raw mut RUNTIME).cast::<Runtime>();
    unsafe {
        slot.write(Runtime {
            memory,
            processes,
            scheduler,
            space: Some(space),
            pid,
            yielded: false,
            displayed: false,
        });
    }
    let context = {
        let runtime = unsafe { &mut *slot };
        runtime
            .scheduler
            .dispatch()
            .expect("initial dispatch")
            .expect("runnable PE")
            .context as *const Context
    };
    unsafe {
        crate::syscall::install(handle);
        arch::user::enter(root, context, 0)
    }
}

unsafe fn handle(mut frame: Context) -> *const Context {
    let runtime = unsafe { &mut *(&raw mut RUNTIME).cast::<Runtime>() };
    let space = runtime.space.as_ref().expect("live process space");
    assert_eq!(
        physical::current_root(),
        space.root(),
        "current CPU root owner"
    );
    assert!(
        space.permits(frame.pc(), 1, Access::Execute)
            && space.permits(frame.sp(), 40, Access::Write),
        "resumable owned user frame"
    );
    assert!(frame.is_unprivileged(), "user privilege flags");
    frame.restrict_flags();
    let service = frame.service();
    *runtime
        .scheduler
        .current_context_mut()
        .expect("executing thread") = frame;
    match service {
        0x46 => {
            assert_eq!(
                frame.arg(0),
                0x33,
                "executed CPL3 selector (KGDT64_R3_CODE | 3)"
            );
            runtime.yielded = true;
            let _ = writeln!(
                Serial::emergency(),
                "deados: native yield pid={} cs={:#x} original_pe=true",
                runtime.pid.raw(),
                frame.arg(0)
            );
            runtime
                .scheduler
                .current_context_mut()
                .unwrap()
                .set_result(0);
            runtime.scheduler.yield_current().expect("yield native CPU");
            return runtime.scheduler.dispatch().unwrap().unwrap().context as *const Context;
        }
        0x31 => {
            let mut descriptor = [0; 16];
            physical::read_user(space, frame.arg(0), &mut descriptor)
                .expect("captured UNICODE_STRING");
            let length = u16::from_le_bytes([descriptor[0], descriptor[1]]) as usize;
            let maximum = u16::from_le_bytes([descriptor[2], descriptor[3]]) as usize;
            let buffer = u64::from_le_bytes(descriptor[8..16].try_into().unwrap());
            assert!(
                length <= 512 && length & 1 == 0 && maximum >= length,
                "bounded native text"
            );
            let mut text = [0; 512];
            physical::read_user(space, buffer, &mut text[..length]).expect("captured native text");
            let _ = write!(Serial::emergency(), "deados: native text ");
            for value in char::decode_utf16(
                text[..length]
                    .chunks_exact(2)
                    .map(|p| u16::from_le_bytes([p[0], p[1]])),
            ) {
                let _ = write!(
                    Serial::emergency(),
                    "{}",
                    value.unwrap_or(char::REPLACEMENT_CHARACTER)
                );
            }
            let _ = writeln!(Serial::emergency());
            runtime.displayed = true;
            runtime
                .scheduler
                .current_context_mut()
                .unwrap()
                .set_result(0);
        }
        0x2c => {
            assert_eq!(frame.arg(0), u64::MAX, "current process termination handle");
            let status = frame.arg(1) as u32 as i32;
            let current = runtime
                .scheduler
                .current()
                .expect("terminating running thread");
            runtime
                .scheduler
                .terminate(&mut runtime.processes, current, status)
                .expect("canonical process exit");
            runtime
                .space
                .take()
                .unwrap()
                .retire(&mut runtime.memory, &mut Physical)
                .expect("retired CPU mappings");
            let retired = runtime
                .scheduler
                .reap(&mut runtime.processes, current)
                .expect("native thread reaping");
            assert!(
                retired.final_process.is_some() && runtime.processes.statistics().objects == 0,
                "final process owner released"
            );
            let _ = writeln!(
                Serial::emergency(),
                "deados: user PE exited status={status} mappings_retired=true process_released=true"
            );
            arch::stop(if status == 0 && runtime.yielded && runtime.displayed {
                0x10
            } else {
                0x11
            });
        }
        _ => runtime
            .scheduler
            .current_context_mut()
            .unwrap()
            .set_result(0xc0000002),
    }
    runtime.scheduler.current_context_mut().unwrap() as *const Context
}
