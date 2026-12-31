//! One private VirGL input loan and one direct client. WGL paints queue
//! at EndPaint. DXGI presents publish synchronously outside a paint.
//! Restoration drains both frame slots before reading the latest color.
//! On Intel, retained frames present into the panel plane instead: the
//! engine never draws the cursor, so its ink must stay off the client.
use super::{Pending, Serial, World, abi};
use core::fmt::Write;
#[cfg(feature = "virgl-profile")]
use deados_kernel::graphics::virtio::cadence::Mark;
use deados_kernel::{
    drivers::input::Event,
    graphics::{
        device::{Error, Result},
        virtio::{Region, TraceFields, virgl::Readback},
    },
    win32k::session::{DirectClient, SwapBlock},
};

#[derive(Default)]
pub(super) struct Scanout {
    front: Option<DirectClient>,
    staged: Option<(DirectClient, usize)>,
    swaps: u64,
    retries: u64,
    protected_swaps: u64,
    pending_swaps: u64,
    blocked: u64,
    restores: u64,
    #[cfg(feature = "virgl-profile")]
    swap: SwapProfile,
    keys: u64,
    motions: u64,
    barriers: u64,
    resources: u64,
}

#[cfg(feature = "virgl-profile")]
#[derive(Default)]
struct SwapProfile {
    window: u64,
    reasons: [Option<(SwapBlock, u64)>; SwapBlock::Covered as usize + 1],
    disjoint: u64,
    compositor: u64,
    target_waits: u64,
    target_resumed: u64,
    target_expired: u64,
    busy: u64,
    restores: u64,
    // Keep a bounded histogram of desktop calls that forced a color read.
    calls: [(u64, u64); 12],
}

impl Scanout {
    pub(super) fn report(&self) {
        #[cfg(feature = "virgl-profile")]
        {
            let p = &self.swap;
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL swaps direct={} window={} compositor={} busy={} restores={}",
                self.swaps,
                p.window,
                p.compositor,
                p.busy,
                p.restores
            );
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL swap disjoint={}",
                p.disjoint
            );
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL target waits={} resumed={} expired={}",
                p.target_waits,
                p.target_resumed,
                p.target_expired
            );
            for (reason, count) in p.reasons.iter().flatten() {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: VirGL swap blocked={reason:?} count={count}"
                );
            }
            for (op, n) in p.calls {
                if n != 0 {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: VirGL swap barrier op={op} count={n}"
                    );
                }
            }
        }
        if self.keys != 0 || self.motions != 0 || self.barriers != 0 {
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL input retained_keys={} retained_motion={} barriers={} retained_resources={}",
                self.keys,
                self.motions,
                self.barriers,
                self.resources
            );
        }
    }
}

impl World {
    #[cfg(feature = "virgl-profile")]
    pub(crate) fn paint_mark(&mut self, owner: u32, window: u32, mark: Mark) {
        if let Some(gpu) = self.display.gpu.as_mut() {
            gpu.cadence()
                .mark((owner, window), mark, crate::drivers::clock::stamp);
        }
    }

    #[cfg(feature = "virgl-profile")]
    pub(crate) fn paint_message(&mut self, owner: u32, msg: &abi::Message) {
        if msg.padding != 0 {
            return;
        }
        let window = msg.window as u32;
        match msg.message {
            0x113 => self.paint_mark(owner, window, Mark::Timer),
            0x0f => self.paint_mark(owner, window, Mark::Paint),
            // Interactive redraws can follow a long pause.
            0x100 | 0x104 => {
                if let Some(gpu) = self.display.gpu.as_mut() {
                    gpu.cadence().interrupt((owner, window));
                }
            }
            _ => {}
        }
    }

    /// Unlike a private frame surface the legacy target aliases the
    /// shared renderer. Park before capture, with no DMA or input loan.
    /// Keep only the scalar request. User memory, the previous ticket
    /// and client visibility are all checked at the actual submission.
    pub(super) fn present_target(&mut self, slot: usize, words: &[u32]) -> Result<Option<u32>> {
        let args: [u32; 10] = words.try_into().map_err(|_| Error::InvalidParameter)?;
        let owner = self.pids[slot];
        let now = self.clock.milliseconds();
        let deadline = now.saturating_add(64);
        if self
            .compositor
            .channel
            .wait_for_target(owner, now, deadline)
            && self.display.direct_ready()
            && self.graphics.usage().pins == 0
            && self.direct.staged.is_none()
            && self
                .gui
                .swap_client(owner, args[0], &self.cursor)
                .is_ok_and(|client| {
                    (args[4], args[5]) == (client.region.width, client.region.height)
                        && self.direct.front.is_none_or(|old| old == client)
                })
        {
            #[cfg(feature = "virgl-profile")]
            {
                self.direct.swap.target_waits += 1;
            }
            let tid = self.scheduler.current().unwrap();
            self.scheduler.current_context_mut().unwrap().pending =
                Some(Pending::Target { args, deadline });
            self.scheduler.wait_current(u64::from(tid.raw())).unwrap();
            return Ok(None);
        }
        self.submit_target(slot, &args).map(Some)
    }

    pub(super) fn poll_target(
        &mut self,
        slot: usize,
        args: [u32; 10],
        deadline: u64,
    ) -> Option<u64> {
        if self.compositor.channel.wait_for_target(
            self.pids[slot],
            self.clock.milliseconds(),
            deadline,
        ) {
            return None;
        }
        let result = self.submit_target(slot, &args);
        #[cfg(feature = "virgl-profile")]
        {
            self.direct.swap.target_resumed += u64::from(result.is_ok());
            self.direct.swap.target_expired += u64::from(!self.compositor.channel.idle());
        }
        Some(match result {
            Ok(ticket) => u64::from(ticket),
            Err(error) => u64::from(super::graphics::status(error)) << 32,
        })
    }

    /// Validate the complete window before touching the shared color.
    /// A failed eligibility check leaves both the previous front and any
    /// queued triangles available for ordinary composition.
    fn submit_target(&mut self, slot: usize, words: &[u32]) -> Result<u32> {
        let &[window, lo, hi, count, width, height, previous, _, _, _] = words else {
            return Err(Error::InvalidParameter);
        };
        let owner = self.pids[slot];
        let client = match self.gui.swap_client(owner, window, &self.cursor) {
            Ok(client) => client,
            Err(_reason) => {
                #[cfg(feature = "virgl-profile")]
                {
                    let p = &mut self.direct.swap;
                    p.window += 1;
                    let (_, count) = p.reasons[_reason as usize].get_or_insert((_reason, 0));
                    *count += 1;
                }
                return Err(Error::Unsupported);
            }
        };
        let r = client.region;
        if (width, height) != (r.width, r.height)
            || !self.compositor.channel.idle()
            || !self.display.direct_ready()
            || self.graphics.usage().pins != 0
            || self.direct.staged.is_some()
            || self.direct.front.is_some_and(|old| old != client)
        {
            #[cfg(feature = "virgl-profile")]
            {
                if !self.compositor.channel.idle() {
                    self.direct.swap.compositor += 1;
                } else {
                    self.direct.swap.busy += 1;
                }
            }
            return Err(Error::Busy);
        }
        let result = (|| {
            if count != 0 {
                // Capture and publish under the same exclusive display loan.
                // A failed draw or flush cannot publish a new target ticket.
                return self.stage_triangles(slot, &words[1..], Some(r));
            }
            // An explicit Flush may already have sent the entire frame.
            if previous == 0 || lo != 0 || hi != 0 {
                return Err(Error::InvalidParameter);
            }
            let mask = self.cursor.mask(r.x, r.y, r.width, r.height);
            self.display
                .gpu
                .as_mut()
                .ok_or(Error::Lost)?
                .publish_target(owner, previous, r, mask)?;
            Ok(previous)
        })();
        if result.is_ok() {
            self.direct.front = Some(client);
            self.direct.swaps += 1;
            #[cfg(feature = "virgl-profile")]
            if !self.gui.clean_frame() {
                self.direct.swap.disjoint += 1;
            }
            if self.direct.swaps == 1 {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: VirGL DXGI client={width}x{height} at {},{} fenced",
                    r.x,
                    r.y
                );
            }
        } else if matches!(result, Err(Error::Lost)) {
            self.direct.front = None;
            self.gui.invalidate_frame();
        }
        result
    }

    pub(super) fn stage_scanout(
        &mut self,
        slot: usize,
        words: &[u32],
        retained: bool,
    ) -> Result<u32> {
        let &[lo, hi, count, dc, width, height, ref suffix @ ..] = words else {
            return Err(Error::InvalidParameter);
        };
        let count = count as usize;
        if count == 0
            || count % 3 != 0
            || count > abi::graphics::TRIANGLE_VERTICES
            || Readback::new(width, height).is_none()
        {
            return Err(Error::InvalidParameter);
        }
        let owner = self.pids[slot];
        // Visibility can change before EndPaint. Capture once and choose
        // between a direct blit and a color-only paint at publication.
        let client = self.gui.paint_client(owner, dc).ok_or(Error::Unsupported)?;
        if (width, height) != (client.region.width, client.region.height)
            || !self.display.direct_ready()
            || self.graphics.usage().pins != 0
            || self.direct.staged.is_some()
            || self
                .direct
                .front
                .is_some_and(|old| !old.same_target(client))
        {
            return Err(Error::Busy);
        }
        #[cfg(feature = "virgl-profile")]
        self.paint_mark(owner, client.window, Mark::Capture);
        let address = u64::from(lo) | (u64::from(hi) << 32);
        let mut gpu = self.display.gpu.take().ok_or(Error::Unsupported)?;
        let result = (|| {
            self.capture_triangles(slot, &mut gpu, address, count, suffix, retained)?;
            self.direct.staged = Some((client, count));
            Ok(1)
        })();
        self.display.gpu = Some(gpu);
        #[cfg(feature = "virgl-profile")]
        if result.is_ok() {
            self.paint_mark(owner, client.window, Mark::Staged);
        }
        result
    }

    pub(crate) fn end_scanout(&mut self, owner: u32, dc: u32) -> Result<bool> {
        let Some((client, count)) = self
            .direct
            .staged
            .filter(|(client, _)| client.owner == owner && client.paint == dc)
        else {
            // An unrelated window does not consume the direct color.
            // Recheck the actual transfer extent when collecting damage.
            if !self.other_window_dc(owner, dc) {
                self.restore_scanout();
            }
            return Ok(false);
        };
        #[cfg(feature = "virgl-profile")]
        self.paint_mark(owner, client.window, Mark::End);
        // The previous fence may have failed while this paint was staging.
        if !self
            .display
            .gpu
            .as_ref()
            .is_some_and(|gpu| gpu.supports_triangles())
        {
            self.direct.staged = None;
            return Err(Error::Lost);
        }
        if self.compositor.channel.idle()
            && self.display.direct_ready()
            && self.gui.direct_client(owner, dc, &self.cursor) == Some(client)
        {
            self.direct.staged = None;
            let r = client.region;
            let mask = self.cursor.mask(r.x, r.y, r.width, r.height);
            #[cfg(feature = "virgl-profile")]
            if let Some(gpu) = self.display.gpu.as_mut() {
                gpu.cadence().arm((owner, client.window));
            }
            if !self
                .display
                .gpu
                .as_mut()
                .is_some_and(|gpu| gpu.present_client(count, r, mask))
            {
                self.direct.front = None;
                return Err(Error::Lost);
            }
            self.direct.front = Some(client);
            return Ok(true);
        }
        // Finish the draw into the writable client, leaving the snapshot
        // and any cursor underlay intact until normal desktop composition.
        self.resolve_scanout()?;
        Ok(false)
    }

    pub(super) fn service_scanout(&mut self) {
        if let Some(gpu) = self.display.gpu.as_mut()
            && !gpu.service_present(false)
        {
            let recovered = gpu.recover(&mut self.memory);
            if self.direct.front.take().is_some() || recovered {
                self.direct.staged = None;
                self.compositor.channel.retire(false);
                self.gui.invalidate_frame();
            }
        }
    }

    /// Copy a retained frame into an unobstructed client outside any
    /// paint. Busy lets the caller fall back for this present only.
    pub(super) fn present_frame(&mut self, slot: usize, words: &[u32]) -> Result<Option<u32>> {
        let &[surface, window] = words else {
            return Err(Error::InvalidParameter);
        };
        let pending = match self.try_present_frame(slot, surface, window) {
            Ok(Some((ticket, region))) => Pending::Frame {
                ticket,
                surface,
                region,
            },
            Err(Error::Retry) if self.display.gpu.is_some() && !self.compositor.channel.idle() => {
                // Yield the application until the current publication retires.
                // Recheck the window, cursor, ownership and device on wake.
                Pending::Swap {
                    surface,
                    window,
                    deadline: self.clock.milliseconds().saturating_add(64),
                }
            }
            Ok(None) => return Ok(Some(0)),
            Err(error) => return Err(error),
        };
        let tid = self.scheduler.current().unwrap();
        self.scheduler.current_context_mut().unwrap().pending = Some(pending);
        self.scheduler.wait_current(u64::from(tid.raw())).unwrap();
        Ok(None)
    }

    // Never use pending damage in place of an acquired publication.
    // Before acquisition the session can prove disjointness against
    // both stacks. Acquisition checks again before exporting any pixels.
    // A first present or changed client still waits for retirement.
    fn protected_swap(&self, owner: u32, window: u32) -> bool {
        self.display.gpu.is_some()
            && self.retained_frame().is_some_and(|client| {
                client.owner == owner
                    && client.window == window
                    && (self.compositor.channel.protects(client.region)
                        || self.compositor.channel.ready()
                            && self.gui.pending_swap(&self.display, &self.cursor, client))
            })
    }

    pub(super) fn poll_swap(
        &mut self,
        slot: usize,
        tid: super::ThreadId,
        surface: u32,
        window: u32,
        deadline: u64,
    ) -> Option<u64> {
        if !self.compositor.channel.idle()
            && self.clock.milliseconds() < deadline
            && !self.protected_swap(self.pids[slot], window)
        {
            return None;
        }
        match self.try_present_frame(slot, surface, window) {
            Ok(Some((ticket, region))) => {
                self.scheduler.context_mut(tid).unwrap().pending = Some(Pending::Frame {
                    ticket,
                    surface,
                    region,
                });
                None
            }
            Ok(None) => Some(0),
            Err(error) => Some(u64::from(super::graphics::status(error)) << 32),
        }
    }

    fn try_present_frame(
        &mut self,
        slot: usize,
        surface: u32,
        window: u32,
    ) -> Result<Option<(u64, Region)>> {
        if self.display.gpu.is_none() && self.display.intel_frames.is_none() {
            return Err(Error::Unsupported);
        }
        let owner = self.pids[slot];
        let client = match self.gui.swap_client(owner, window, &self.cursor) {
            Ok(client) => client,
            Err(reason) => {
                let transient = matches!(
                    reason,
                    SwapBlock::Invalidated | SwapBlock::ClientDamage | SwapBlock::PreviousScene
                ) && self.direct.front.is_none()
                    && self.direct.staged.is_none();
                if transient && self.compositor.channel.idle() {
                    // Submit outstanding damage once. The caller must yield
                    // before retrying and revalidate the whole window stack.
                    self.present_desktop();
                }
                return self.frame_blocked(owner, surface, Some(reason), transient);
            }
        };
        let r = client.region;
        let concurrent = !self.compositor.channel.idle();
        if concurrent && !(self.protected_swap(owner, window) && self.direct.front == Some(client))
        {
            return self.frame_blocked(owner, surface, None, true);
        }
        if self.graphics.usage().pins != 0
            || self.direct.staged.is_some()
            || self.direct.front.is_some_and(|old| old != client)
        {
            return self.frame_blocked(owner, surface, None, false);
        }
        let virgl = self.display.gpu.is_some();
        let result = if virgl {
            if !self.display.direct_ready() {
                return self.frame_blocked(owner, surface, None, false);
            }
            let mask = self.cursor.mask(r.x, r.y, r.width, r.height);
            self.display.gpu.as_mut().ok_or(Error::Lost)?.publish_frame(
                &mut self.memory,
                owner,
                surface,
                r,
                mask,
            )
        } else {
            if self.display.frame_size(owner, surface)? != (r.width, r.height)
                || !self.display.frames_ready()
                || self
                    .cursor
                    .inks((r.x, r.y, r.width, r.height), self.cursor.position())
            {
                return Err(Error::Busy);
            }
            self.display
                .present_frame(&mut self.memory, owner, surface, r)
                .map(|()| None)
        };
        match result {
            Ok(ticket) => {
                if concurrent {
                    if self.compositor.channel.ready() {
                        self.direct.pending_swaps += 1;
                    } else {
                        self.direct.protected_swaps += 1;
                    }
                }
                self.direct.front = Some(client);
                if let Some(ticket) = ticket {
                    return Ok(Some((ticket, r)));
                }
                self.frame_shown(owner, surface, r);
                Ok(None)
            }
            Err(Error::Lost) => {
                // A failed flush can have touched even the first frame.
                self.direct.front = None;
                self.gui.invalidate_frame();
                Err(Error::Lost)
            }
            Err(error) => Err(error),
        }
    }

    pub(super) fn poll_frame(
        &mut self,
        owner: u32,
        ticket: u64,
        surface: u32,
        region: Region,
    ) -> Option<u64> {
        match self
            .display
            .gpu
            .as_ref()
            .ok_or(Error::Lost)
            .and_then(|gpu| gpu.frame_status(ticket))
        {
            Ok(false) => None,
            Ok(true) => {
                self.frame_shown(owner, surface, region);
                Some(0)
            }
            Err(error) => Some(u64::from(super::graphics::status(error)) << 32),
        }
    }

    fn frame_shown(&mut self, owner: u32, surface: u32, r: Region) {
        let virgl = self.display.gpu.is_some();
        self.direct.swaps += 1;
        // Include successive back buffers so traces can correlate
        // early draws with presentation. Bound serial work on long runs.
        let limit = if cfg!(feature = "virgl-profile") {
            3600
        } else {
            8
        };
        if self.direct.swaps <= limit && virgl {
            let trace = crate::drivers::virtgpu::profile::Start::now();
            let _ = writeln!(
                Serial::emergency(),
                "@vg3f{}",
                TraceFields(&[
                    r.width.into(),
                    r.height.into(),
                    r.x.into(),
                    r.y.into(),
                    owner.into(),
                    surface.into(),
                    self.display.gpu.as_ref().unwrap().frame_reads()
                ])
            );
            self.display.gpu.as_ref().unwrap().report_frame(
                owner,
                self.clock.milliseconds(),
                self.direct.restores,
                self.direct.retries,
                self.direct.blocked,
                self.direct.protected_swaps,
                self.direct.pending_swaps,
                self.memory.statistics().free_pages,
            );
            self.display
                .gpu
                .as_mut()
                .unwrap()
                .record(crate::drivers::virtgpu::profile::Stage::DisplayTrace, trace);
        } else if self.direct.swaps == 1 {
            let _ = writeln!(
                Serial::emergency(),
                "deados: Intel frame client={}x{} at {},{} presented by the engine",
                r.width,
                r.height,
                r.x,
                r.y
            );
        }
    }

    fn frame_blocked(
        &mut self,
        owner: u32,
        surface: u32,
        reason: Option<SwapBlock>,
        retry: bool,
    ) -> Result<Option<(u64, Region)>> {
        let count = if retry {
            &mut self.direct.retries
        } else {
            &mut self.direct.blocked
        };
        *count += 1;
        if *count <= 8 {
            let _ = writeln!(
                Serial::emergency(),
                "deados: frame blocked pid={owner} surface={surface} window={reason:?} retry={retry} compositor_idle={} pins={} staged={} front={} ready={}",
                self.compositor.channel.idle(),
                self.graphics.usage().pins,
                self.direct.staged.is_some(),
                self.direct.front.is_some(),
                self.display.direct_ready()
            );
        }
        Err(if retry { Error::Retry } else { Error::Busy })
    }

    /// SetCursorPos is synthesized device motion: keep a direct client
    /// and present the desktop exactly as poll_input would.
    pub(crate) fn warp_pointer(&mut self, x: i32, y: i32) -> core::result::Result<(), ()> {
        let event = self.gui.warp_event(x, y);
        self.prepare_scanout_input(event);
        let changed = self.gui.input_at(event, self.clock.milliseconds());
        let point = self.gui.cursor_position();
        let old = self.cursor.position();
        self.move_input_cursor(point.x - old.0 as i32, point.y - old.1 as i32);
        match changed {
            Ok(true) => self.present_desktop(),
            Ok(false) => {
                let _ = self.sync_cursor_shape();
            }
            Err(_) => {
                self.restore_scanout();
                return Err(());
            }
        }
        Ok(())
    }

    /// Keep a published image across queue-only input. A staged paint
    /// shares its region, but must remain separate from the published
    /// snapshot if a cursor or desktop update needs CPU access.
    pub(super) fn prepare_scanout_input(&mut self, event: Event) {
        if self.direct.front.is_none() && self.direct.staged.is_none() {
            return;
        }
        if self.display.gpu.is_none() {
            // Intel: input changes no pixels by itself. Cursor motion
            // restores in move_input_cursor and shape changes in
            // sync_cursor_shape; desktop changes restore in present_desktop.
            if !self.display.frames_ready() || !self.compositor.channel.idle() {
                self.direct.barriers += 1;
                self.restore_scanout();
            }
            return;
        }
        if !self.display.direct_ready()
            || !self.compositor.channel.idle()
            || !self.gui.retain_direct_input(
                self.direct.front,
                self.direct.staged.map(|(client, _)| client),
                &self.cursor,
                event,
            )
        {
            self.direct.barriers += 1;
            self.restore_scanout();
        }
    }

    pub(super) fn move_input_cursor(&mut self, dx: i32, dy: i32) {
        // A staged paint only owns the captured draw inputs. Cursor
        // packets use the published color until EndPaint submits the
        // next frame with the latest cursor mask.
        let Some(client) = self.direct.front else {
            let _ = self.cursor.move_relative(&mut self.display, dx, dy);
            return;
        };
        let r = client.region;
        if self.display.gpu.is_none() {
            // Intel: put the client back on the desktop before the CPU
            // draws ink over it. A hidden cursor never touches it.
            let rect = (r.x, r.y, r.width, r.height);
            if self
                .cursor
                .inks(rect, self.cursor.relative_position(dx, dy))
            {
                self.restore_scanout();
            }
            let _ = self.cursor.move_relative(&mut self.display, dx, dy);
            return;
        }
        let Ok((old, new)) = self.cursor.move_direct(&mut self.display, r, dx, dy) else {
            self.restore_scanout();
            return;
        };
        if !self
            .display
            .gpu
            .as_mut()
            .is_some_and(|gpu| gpu.move_cursor(r, old.as_ref(), new.as_ref()))
        {
            self.restore_scanout();
            self.gui.invalidate_frame();
        }
    }

    pub(super) fn retained_scanout_input(&mut self, event: Event) {
        if self.direct.front.is_some() && self.display.direct_ready() {
            match event {
                Event::Key(_) => self.direct.keys += 1,
                Event::Pointer(p) if p.dx != 0 || p.dy != 0 => self.direct.motions += 1,
                _ => {}
            }
        }
    }

    pub(crate) fn sync_cursor_shape(&mut self) -> Result<()> {
        let shape = self.gui.cursor_shape();
        if !self.cursor.retained_shape(shape) {
            // A shape change hides the old glyph and samples the new
            // underlay, which can include a directly presented frame.
            self.restore_scanout();
            self.cursor
                .set_shape(&mut self.display, shape)
                .map_err(|_| Error::Lost)?;
        }
        Ok(())
    }

    fn retained_frame(&self) -> Option<DirectClient> {
        self.direct
            .front
            .filter(|c| c.paint == 0 && self.direct.staged.is_none() && self.display.direct_ready())
    }

    fn other_window_dc(&self, owner: u32, dc: u32) -> bool {
        self.retained_frame().is_some_and(|c| {
            matches!(self.gui.window_from_dc(owner, dc), Ok(Some(w)) if w != 0 && (owner, w) != (c.owner, c.window))
        })
    }

    pub(super) fn retained_region(&self) -> Option<deados_kernel::graphics::virtio::Region> {
        let c = self.retained_frame()?;
        (self.gui.swap_client(c.owner, c.window, &self.cursor) == Ok(c)).then_some(c.region)
    }

    pub(crate) fn scanout_barrier(&mut self, owner: u32, op: u64, arg: u64, second: u64) {
        if self.direct.front.is_none() && self.direct.staged.is_none() {
            return;
        }
        // Permit queries, queued messages and disjoint cursor updates.
        // Restore before changing geometry, accessing client pixels,
        // switching graphics clients or returning a borrowed paint DC.
        if matches!(
            op,
            abi::CLOCK
                | abi::RECEIVE
                | abi::PEEK_MESSAGE
                | abi::POST
                | abi::QUEUE_STATUS
                | abi::LAST_MESSAGE
                | abi::WINDOW_INFO
                | abi::WINDOW_RECT
                | abi::WINDOW_GEOMETRY
                | abi::CLIENT_RECT
                | abi::IS_VISIBLE
                | abi::SCREEN_DC
                | abi::GUI_THREAD
                | abi::INVALIDATE
                | abi::PAINT_STATE
                | abi::END_PAINT
                | abi::GET_FOCUS
                | abi::FOREGROUND_WINDOW
                | abi::KEY_STATE
                | abi::CURSOR_POSITION
                // Synthesized pointer motion, handled as input by warp_pointer.
                | abi::CURSOR_MOVE
                // Shape changes pass through sync_cursor_shape.
                | abi::CURSOR_SHAPE
                | abi::CURSOR_COUNT
                | abi::CURRENT_OBJECT
                | abi::WINDOW_PROPERTY
                | abi::LAST_INPUT_TIME
                | abi::KEYBOARD_STATE
                | abi::GET_CAPTURE
                | abi::ASYNC_KEY_STATE
                | abi::SCREEN
                | abi::GET_DC
                | abi::WINDOW_AT_POINT
                | abi::CHILD_AT_POINT
                | abi::ENUM_WINDOWS
                | abi::POINTER_CAPS
                | abi::TIMER
                | abi::KILL_TIMER
                | abi::DISPLAY_MODE
                | abi::SOLID_BRUSH_COLOR
                | abi::STOCK_OBJECT
                | abi::IMAGE_BASE
                | abi::GUI_RESOURCES
                | abi::WIN_EVENT
        ) || (op == abi::BEGIN_PAINT && self.direct.staged.is_none())
        {
            return;
        }
        // Window DC operations below touch only their own backing.
        // Screen DC access, reads, changes to the stack and writes to
        // the direct window still require a coherent desktop first.
        if self.retained_frame().is_some() {
            match op {
                // Shell enumeration and icon retrieval are metadata
                // queries. Keep actions that change the desktop behind
                // the normal barrier, including projection and sleep.
                abi::SHELL_HOST
                    if matches!(
                        arg,
                        1 | 2
                            | abi::SHELL_POS
                            | abi::SHELL_TASK_ICON
                            | abi::SHELL_USB_DRIVES
                            | abi::SHELL_AUDIO
                    ) || (second == 0
                        && matches!(
                            arg,
                            abi::SHELL_DESKTOP
                                | abi::SHELL_SLEEP
                                | abi::SHELL_BRIGHTNESS
                                | abi::SHELL_PROJECT
                        )) =>
                {
                    return;
                }
                abi::COMPOSITOR
                | abi::FONT_EXTENT
                | abi::STRETCH_MODE
                | abi::DC_BACKGROUND
                | abi::SELECT_FONT
                | abi::BACKGROUND_MODE
                | abi::BACKGROUND_COLOR
                | abi::TEXT_COLOR
                | abi::TEXT_EXTENT
                | abi::TEXT_DECORATION
                | abi::DC_ATTRIBUTES
                | abi::CREATE_BRUSH
                | abi::DELETE_OBJECT
                | abi::FONT_DETAILS
                | abi::FONT_MASK
                | abi::FONT_SOURCE
                | abi::CREATE_FONT => return,
                abi::FILL
                | abi::BLIT
                | abi::TEXT
                | abi::TEXT_CLIPPED
                | abi::WRITE_PIXEL
                | abi::DRAW_ICON
                | abi::FOCUS_RECT
                    if self.other_window_dc(owner, arg as u32) =>
                {
                    return;
                }
                abi::RELEASE_DC if self.other_window_dc(owner, second as u32) => return,
                _ => {}
            }
        }
        if op == abi::GRAPHICS {
            use abi::graphics::*;
            match arg {
                // Capability probes read adapter metadata even when another
                // process owns the current scanout. They cannot touch the
                // staged input or the front buffer.
                TRIANGLE_LIMIT | TILE_VERSION | COUNT | INFO => return,
                PRESENT_TRIANGLES | PRESENT_GEOMETRY | PRESENT_TARGET | DISCARD_TRIANGLES => return,
                // Resident resource changes drain the frame queue but do
                // not overwrite the published color. A staged draw still
                // owns the shared input and may reference a released handle.
                CREATE_GEOMETRY | RELEASE_GEOMETRY | CREATE_IMAGE | RELEASE_IMAGE
                    if self.direct.staged.is_none() =>
                {
                    self.direct.resources += 1;
                    return;
                }
                // Frame surfaces and textures never alias the shared color.
                // A frame present checks its own client.
                frame::LIMITS..=frame::COPY_COLOR | COMPUTE_WORDS | WORD_STREAM
                    if self.direct.staged.is_none() =>
                {
                    self.direct.resources += 1;
                    return;
                }
                _ => {}
            }
        }
        #[cfg(feature = "virgl-profile")]
        if self.direct.front.is_some_and(|c| c.paint == 0)
            && let Some(entry) = self
                .direct
                .swap
                .calls
                .iter_mut()
                .find(|(code, n)| *n == 0 || *code == op)
        {
            *entry = (op, entry.1 + 1);
        }
        if self.direct.front.is_some() && self.direct.restores < 8 {
            if op == abi::GRAPHICS {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: direct barrier op={op} pid={owner} request={arg}"
                );
            } else {
                let _ = writeln!(Serial::emergency(), "deados: direct barrier op={op}");
            }
        }
        self.restore_scanout();
    }

    #[track_caller]
    pub(crate) fn restore_scanout(&mut self) {
        let _ = self.resolve_scanout();
    }

    #[track_caller]
    fn resolve_scanout(&mut self) -> Result<()> {
        if self.direct.front.is_some() && self.direct.restores < 8 {
            let _ = writeln!(
                Serial::emergency(),
                "deados: direct restore from {}",
                core::panic::Location::caller()
            );
        }
        #[cfg(feature = "virgl-profile")]
        if self.direct.front.is_some_and(|c| c.paint == 0) {
            self.direct.swap.restores += 1;
        }
        self.direct.restores += u64::from(self.direct.front.is_some());
        let front = self.direct.front.take().map(|client| (client, None));
        let paint = self
            .direct
            .staged
            .take()
            .map(|(client, n)| (client, Some(n)));
        for (client, staged) in [front, paint].into_iter().flatten() {
            #[cfg(feature = "virgl-profile")]
            if let Some(gpu) = self.display.gpu.as_mut() {
                gpu.cadence().interrupt((client.owner, client.window));
            }
            let copied = self
                .display
                .restore_client(client.region, staged, &mut self.cursor)
                .and_then(|(bytes, start)| {
                    self.gui.restore_client(client, bytes, staged.is_none())?;
                    Some(start)
                });
            if let Some(start) = copied {
                if let Some(gpu) = self.display.gpu.as_mut() {
                    gpu.record(crate::drivers::virtgpu::profile::Stage::RestoreCopy, start);
                }
            } else {
                self.gui.invalidate_frame();
                let _ = writeln!(Serial::emergency(), "deados: VirGL client restore failed");
                return Err(Error::Lost);
            }
        }
        Ok(())
    }
}
