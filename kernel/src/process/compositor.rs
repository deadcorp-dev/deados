//! Session-owned software compositor. The boot manifest selects an immutable
//! module once. Ordinary process creation never conveys this capability.
use super::*;
use abi::compositor::*;
use deados_kernel::{
    graphics::compositor::Channel,
    process::modules::ModuleName,
    win32k::session::{Fragment, Scene},
};

pub(super) struct Service {
    program: Option<ModuleName>,
    pub(super) channel: Channel,
    first: bool,
    restart: bool,
    retried: bool,
}

impl Service {
    pub(super) fn new(boot: &deados_bootinfo::BootInfo<'static>) -> Self {
        let mut names = boot
            .modules()
            .filter_map(|m| m.command.strip_prefix("compositor:"));
        let program = names
            .next()
            .and_then(|name| ModuleName::new(name).ok())
            .filter(|_| names.next().is_none());
        Self {
            program,
            channel: Channel::default(),
            first: true,
            restart: false,
            retried: false,
        }
    }
}

impl World {
    fn compositor_time(&self) -> u64 {
        // The BSP is in kernel mode at each channel transition. Its last
        // user/idle interval has already been charged by account_cpu.
        Channel::service_time(self.cpu_times, self.clock.frequency())
    }

    pub(super) fn start_compositor(&mut self) {
        let Some(program) = self.compositor.program else {
            return;
        };
        if !self.display.buffered() || !self.display.online() {
            return;
        }
        let prefix = b"\\Device\\BootVolume\\Windows\\System32\\";
        let mut bytes = [0; 128];
        let length = prefix.len() + program.as_str().len();
        bytes[..prefix.len()].copy_from_slice(prefix);
        bytes[prefix.len()..length].copy_from_slice(program.as_str().as_bytes());
        let path = core::str::from_utf8(&bytes[..length]).expect("ASCII boot path");
        if crate::init::files::lookup(&self.files, path).is_none() {
            return;
        }
        // A single short-lived burst per frame must remain dispatchable
        // alongside runnable foreground workers. Sleep between publications.
        match self.spawn_path(path, None, Some(PriorityClass::AboveNormal)) {
            Ok(child) => {
                self.gui.invalidate_frame();
                self.compositor.first = true;
                self.compositor
                    .channel
                    .bind(child.pid, self.compositor_time());
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: compositor attached pid={} restart={}",
                    child.pid,
                    self.compositor.retried
                );
            }
            Err(()) => {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: compositor unavailable, kernel fallback"
                );
            }
        }
    }

    pub(super) fn detach_compositor(&mut self, slot: usize) {
        let pid = self.pids[slot];
        if !self.compositor.channel.owns(pid) {
            return;
        }
        self.compositor.channel.detach();
        self.gui.invalidate_frame();
        self.compositor.restart = !self.compositor.retried && self.power.action().is_none();
        let (presented, discarded) = self.compositor.channel.counts();
        let _ = writeln!(
            Serial::emergency(),
            "deados: compositor detached pid={pid} presented={presented} discarded={discarded} fallback=true"
        );
    }

    pub(super) fn service_compositor(&mut self) {
        if let Some(pid) = self.compositor.channel.stalled(self.compositor_time()) {
            if let Some(slot) = self.pids.iter().position(|&id| id == pid) {
                let tid = self.threads[slot].expect("live compositor");
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: compositor timeout pid={pid} state={:?} priority={:?}",
                    self.scheduler.state(tid),
                    self.scheduler.priority(tid)
                );
                self.exit(slot, 0xc00000b5u32 as i32);
            }
        }
        if core::mem::take(&mut self.compositor.restart) && self.power.action().is_none() {
            self.compositor.retried = true;
            self.start_compositor();
        }
    }

    #[track_caller]
    pub(crate) fn present_desktop(&mut self) {
        // Retain a direct front while the service collects unrelated
        // damage. The exported scene must protect the whole client.
        if self.retained_region().is_some()
            && self.compositor.channel.request(self.compositor_time())
        {
            return;
        }
        self.restore_scanout();
        if !self.compositor.channel.request(self.compositor_time()) {
            self.gui.present(&mut self.display, &mut self.cursor);
        }
    }

    pub(super) fn resume_desktop(&mut self) {
        self.compositor.channel.resume(self.compositor_time());
        self.gui.invalidate_frame();
        self.present_desktop();
    }

    pub(crate) fn invalidate_desktop(&mut self) {
        self.restore_scanout();
        self.compositor.channel.retire(false);
        self.gui.invalidate_frame();
    }

    pub(crate) fn compositor_call(
        &mut self,
        slot: usize,
        op: u64,
        address: u64,
        arg: u64,
    ) -> Result<Option<u64>, ()> {
        if !self.compositor.channel.owns(self.pids[slot])
            || self.threads[slot] != self.scheduler.current()
        {
            return Ok(Some(u64::MAX));
        }
        match op {
            WAIT if address == 0 && arg == 0 => {
                if self.compositor.channel.ready() {
                    return Ok(Some(1));
                }
                let tid = self.scheduler.current().unwrap();
                self.scheduler.current_context_mut().unwrap().pending = Some(Pending::Composition);
                self.scheduler.wait_current(u64::from(tid.raw())).unwrap();
                Ok(None)
            }
            ACQUIRE => self.acquire_scene(slot, address, arg).map(Some),
            PRESENT => self.submit_scene(slot, address, arg),
            _ => Err(()),
        }
    }

    fn compositor_buffer(&mut self, slot: usize, address: u64, words: usize) -> Result<(), ()> {
        let bytes = (words * 4) as u64;
        if address % 4 != 0
            || !self
                .task(slot)
                .regions
                .containing(address, bytes)
                .is_some_and(|region| region.private())
        {
            return Err(());
        }
        self.prepare_user_write(slot, address, bytes)
    }

    fn acquire_scene(&mut self, slot: usize, address: u64, capacity: u64) -> Result<u64, ()> {
        if !self.compositor.channel.ready() {
            return Err(());
        }
        // A failed mode switch and rollback can leave the path offline.
        // Consume this wakeup without issuing a fence. Reprogramming the
        // display invalidates the old scene and queues a complete redraw.
        if !self.display.online() {
            self.compositor.channel.begin().ok_or(())?;
            self.gui.invalidate_frame();
            return Ok(0);
        }
        // A live mode change can outgrow the compositor buffer. Consume
        // this wakeup locally without exporting a frame the service cannot
        // return. Keep the channel available for a later smaller mode.
        if !self.display.buffered() {
            self.restore_scanout();
            self.compositor.channel.begin().ok_or(())?;
            self.gui.present(&mut self.display, &mut self.cursor);
            return Ok(0);
        }
        let mut scene = Scene::default();
        self.gui
            .prepare_scene(&self.display, &self.cursor, &mut scene);
        // Restore before export on overlap, stack changes or full redraw.
        // Otherwise preserve disjointness through the display transfer.
        if !self
            .retained_region()
            .is_some_and(|region| scene.protect(region))
        {
            self.restore_scanout();
        }
        let output = scene.frame().output_words();
        let words = scene.input_words();
        if output != 0 && words <= INPUT_WORDS && words as u64 > capacity {
            // Keep the original request time and fence sequence on a retry.
            self.gui.retry_scene(&scene);
            return Ok(words as u64);
        }
        let fence = self.compositor.channel.begin().ok_or(())?;
        if output == 0 {
            return Ok(0);
        }
        if words > INPUT_WORDS
            || output > OUTPUT_WORDS
            || self.compositor_buffer(slot, address, words).is_err()
        {
            self.gui.invalidate_frame();
            self.present_desktop();
            return Err(());
        }
        let space = self.task(slot).space.as_ref().unwrap();
        let mut at = address;
        let end = address + (words * 4) as u64;
        let result = self.gui.export_scene(&mut scene, fence, |source| {
            let bytes = match source {
                Fragment::Pixels(bytes) => bytes,
                // SAFETY: u32 slices are fully initialized and padding-free.
                Fragment::Words(words) => unsafe {
                    core::slice::from_raw_parts(
                        words.as_ptr().cast(),
                        core::mem::size_of_val(words),
                    )
                },
            };
            if bytes.len() as u64 > end - at {
                return Err(());
            }
            physical::write_user(space, at, bytes).map_err(|_| ())?;
            at += bytes.len() as u64;
            Ok(())
        });
        match result {
            Ok(frame) if at == end => {
                self.compositor
                    .channel
                    .publish(self.compositor_time(), frame);
                Ok(words as u64)
            }
            _ => {
                self.gui.invalidate_frame();
                self.present_desktop();
                Err(())
            }
        }
    }

    pub(super) fn poll_scene(&mut self, slot: usize, fence: u64) -> Option<u64> {
        if !self.compositor.channel.owns(self.pids[slot]) {
            return Some(u64::MAX);
        }
        let Some(frame) = self.compositor.channel.lookup(fence) else {
            return Some(0);
        };
        match self
            .display
            .gpu
            .as_ref()
            .and_then(|gpu| gpu.scene_pending().ok())
        {
            Some(true) => return None,
            Some(false) => {}
            None => {
                self.compositor.channel.retire(false);
                self.gui.invalidate_frame();
                return Some(0);
            }
        }
        let words = frame.output_words();
        Some(self.complete_scene(slot, fence, words))
    }

    fn submit_scene(&mut self, slot: usize, address: u64, fence: u64) -> Result<Option<u64>, ()> {
        let Some(frame) = self.compositor.channel.lookup(fence) else {
            return Ok(Some(0));
        };
        if !self.gui.frame_live(frame) {
            self.invalidate_desktop();
            self.present_desktop();
            return Ok(Some(0));
        }
        let words = frame.output_words();
        self.compositor_buffer(slot, address, words)?;
        let frame = self.compositor.channel.lookup(fence).unwrap();
        let space = self.runtimes[slot]
            .as_ref()
            .unwrap()
            .space
            .as_ref()
            .unwrap();
        if let Some(gpu) = self.display.gpu.as_mut() {
            gpu.begin_scene();
        }
        let mut at = address;
        let result = self
            .gui
            .present_frame(frame, &mut self.display, &mut self.cursor, |row| {
                // SAFETY: the stopped process supplies only BGRX words. Every
                // byte pattern is valid and the destination row is exclusive.
                let bytes = unsafe {
                    core::slice::from_raw_parts_mut(
                        row.as_mut_ptr().cast(),
                        core::mem::size_of_val(row),
                    )
                };
                physical::read_user(space, at, bytes).map_err(|_| ())?;
                at += bytes.len() as u64;
                Ok(())
            });
        let pending = match self.display.gpu.as_mut() {
            Some(gpu) => gpu.end_scene(result.is_ok()),
            None => result.map(|()| false),
        };
        let Ok(pending) = pending else {
            self.display.abort_frame();
            self.invalidate_desktop();
            self.present_desktop();
            return Ok(Some(0));
        };
        if pending {
            // The rows have already been copied. Keep only the fence,
            // never a process mapping, until the final FLUSH retires.
            let tid = self.scheduler.current().unwrap();
            self.scheduler.current_context_mut().unwrap().pending = Some(Pending::Scene { fence });
            self.scheduler.wait_current(u64::from(tid.raw())).unwrap();
            return Ok(None);
        }
        Ok(Some(self.complete_scene(slot, fence, words)))
    }

    fn complete_scene(&mut self, slot: usize, fence: u64, words: usize) -> u64 {
        self.compositor.channel.retire(true);
        if core::mem::take(&mut self.compositor.first) {
            let _ = writeln!(
                Serial::emergency(),
                "deados: compositor present pid={} fence={fence} pixels={words}",
                self.pids[slot]
            );
        }
        fence
    }
}
