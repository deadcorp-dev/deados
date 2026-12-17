//! Opt-in lab on one physical 6300. Only the serialized desktop service
//! runs hardware tests. Reading the report never touches the device.
use super::*;

pub(super) struct Lab {
    image: Image<'static>,
    board: hw::Board,
    init: DmaBuffer<rx::RxMemory>,
    runtime: DmaBuffer<rx::RxMemory>,
    commands: DmaBuffer<calibration::Memory>,
    management: Option<DmaBuffer<calibration::ManagementRing>>,
    link: Option<calibration::Link>,
}

impl Lab {
    pub(super) fn reserve(
        pool: &mut DmaPool,
        memory: &mut PhysicalMemory<'_>,
        image: Image<'static>,
        board: hw::Board,
    ) -> Option<Self> {
        // The pool owns all pages until firmware handoff. Partial
        // allocations stay pinned, are never published and are not retried.
        Some(Self {
            image,
            board,
            commands: pool.allocate(memory, 32).ok()?,
            init: pool.allocate(memory, 32).ok()?,
            runtime: pool.allocate(memory, 32).ok()?,
            // Preserve all receiver tests if the optional ring cannot fit.
            management: pool.allocate(memory, 32).ok(),
            link: None,
        })
    }

    fn execute(
        &mut self,
        nic: &mut Controller,
        test: u32,
        profile: u8,
        records: &mut u8,
        target: Option<&mut hw::scan::Target>,
    ) -> Result<u8, hw::Error> {
        if self.link.is_some() {
            return Err(hw::Error::Busy);
        }
        let config = hw::lab::Profile::from_test(profile, self.board.radio)?;
        let crystal = self.board.crystal.ok_or(hw::Error::Layout)?;
        // SAFETY: all allocations are exclusively owned and pinned.
        // Entry requires prior clean teardown, disabled bus mastering and
        // confirmed processor reset. Never reuse any bytes after a stop fault.
        unsafe {
            core::ptr::write_bytes(self.init.as_ptr(), 0, 1);
            core::ptr::write_bytes(self.runtime.as_ptr(), 0, 1);
            core::ptr::write_bytes(self.commands.as_ptr(), 0, 1);
            if let Some(ring) = &self.management {
                core::ptr::write_bytes(ring.as_ptr(), 0, 1);
            }
        }
        nic.startup.stage = 1;
        let results = match calibration::probe(
            &mut Receiver {
                nic,
                ram: &self.init,
                commands: Some(&self.commands),
                profile: config,
                setup_only: false,
                listen: None,
                target: None,
                management: None,
            },
            &self.image,
            crystal,
        ) {
            Ok(results) => results,
            Err(error) => return Controller::init_status(Err(error)),
        };
        *records = results.slots.count_ones() as u8;
        if nic.pci.command() & 0x406 != 0x402 {
            return Err(hw::Error::Quiesce);
        }
        // SAFETY: INIT has stopped and the runtime RX ring is disjoint.
        let saved = unsafe { &(*self.init.as_ptr()).buffers };
        nic.startup = abi::WlanStartup {
            stage: 2,
            operations: results.operations,
            ..Default::default()
        };
        nic.diagnostics = rx::Diagnostics::default();
        let setup_only = test <= 4;
        let result = calibration::replay_with_link(
            &mut Receiver {
                nic,
                ram: &self.runtime,
                commands: Some(&self.commands),
                profile: config,
                setup_only,
                target,
                management: self.management.as_ref(),
                listen: match test {
                    abi::WLAN_LAB_LISTEN_2G => Some(hw::scan::Band::Ghz2),
                    abi::WLAN_LAB_LISTEN_5G => Some(hw::scan::Band::Ghz5),
                    _ => None,
                },
            },
            &self.image,
            saved,
            results,
            crystal,
            (test != 5).then_some((&self.board.channels, self.board.mac)),
            &mut self.link,
        );
        if setup_only && matches!(result, Ok(None)) {
            return Ok(abi::WLAN_FW_RECEIVER_READY);
        }
        match result {
            Err(hw::Error::Blocked) => Ok(abi::WLAN_FW_RF_INTERRUPTED),
            // Preserve a failed test after a verified, clean stop. The
            // caller independently checks DMA, reset and PCI ownership.
            Err(hw::Error::ScanBusLost) if nic.diagnostics.transport.recovery == 2 => {
                Ok(abi::WLAN_PROBE_HBUS)
            }
            result => nic.runtime_status(result),
        }
    }
}

impl Controller {
    pub(crate) fn lab_enabled(&self) -> bool {
        self.lab.is_some()
    }

    pub(crate) fn associated(&self) -> bool {
        self.lab.as_ref().is_some_and(|lab| lab.link.is_some())
    }

    pub(crate) fn link_status(&self) -> Option<abi::WlanLink> {
        let (aid, channel, beacons, accepted, dropped) = self.lab.as_ref()?.link.as_ref()?.status();
        Some(abi::WlanLink {
            state: abi::WLAN_LINK_ACTIVE,
            aid,
            channel,
            reserved: 0,
            beacons,
            accepted,
            dropped,
        })
    }

    // Only the serialized desktop pump and teardown touch the retained
    // rings. A poll fault ends the session even when the stop succeeds.
    pub(crate) fn service_link(
        &mut self,
        disconnect: bool,
        endpoint: Option<&mut dyn calibration::Endpoint>,
    ) -> Result<u32, hw::Error> {
        let mut lab = self.lab.take().ok_or(hw::Error::Busy)?;
        let Some(link) = lab.link.as_mut() else {
            self.lab = Some(lab);
            return Ok(abi::WLAN_LINK_IDLE);
        };
        let mut receiver = Receiver {
            nic: self,
            ram: &lab.runtime,
            commands: Some(&lab.commands),
            management: lab.management.as_ref(),
            profile: hw::lab::Profile::Radio(lab.board.radio),
            setup_only: false,
            listen: Some(hw::scan::Band::Ghz2),
            target: None,
        };
        let state = if disconnect {
            abi::WLAN_LINK_IDLE
        } else if receiver.nic.pci.command() & 0x406 != 0x406 {
            abi::WLAN_LINK_FAULT
        } else {
            match link.service(&mut receiver, endpoint) {
                Ok(()) => abi::WLAN_LINK_ACTIVE,
                Err(hw::Error::Radio) => abi::WLAN_LINK_LOST,
                Err(hw::Error::Blocked) => abi::WLAN_LINK_BLOCKED,
                Err(_) => abi::WLAN_LINK_FAULT,
            }
        };
        if state != abi::WLAN_LINK_ACTIVE {
            let link = lab.link.take().expect("active radio");
            link.stop(&mut receiver)?;
            if self.pci.command() & 0x406 != 0x402 {
                return Err(hw::Error::Quiesce);
            }
        }
        self.lab = Some(lab);
        Ok(state)
    }

    pub(crate) fn lab_action(
        &mut self,
        action: u32,
        radio: &mut abi::WlanRadio,
        snapshot: &mut Snapshot,
        report: &mut abi::WlanLabReportV4,
        target: Option<&mut hw::scan::Target>,
    ) -> Result<u32, hw::Error> {
        if action == 0 || action > abi::WLAN_LAB_LISTEN_5G || self.lab.is_none() {
            return Ok(87);
        }
        if self.associated() {
            return Ok(170);
        }
        if action == abi::WLAN_LAB_BEGIN {
            let slot = report.v3.v2.v1.slot;
            *report = Default::default();
            report.v3.v2.v1.slot = slot;
            return Ok(0);
        }
        if self.pci.command() & 0x406 != 0x402 {
            return Err(hw::Error::Quiesce);
        }
        if action != abi::WLAN_LAB_RESET && !hw::resume_ready(self, false)? {
            radio.rf_switch = self.switch();
            return Ok(21);
        }
        hw::lab::reset(self)?;
        self.startup = Default::default();
        self.diagnostics = Default::default();
        self.scan = None;
        *snapshot = Snapshot::default();
        radio.calibration_records = 0;
        radio.rf_switch = self.switch();
        radio.firmware = abi::WLAN_FW_LAB_READY;
        if action == abi::WLAN_LAB_RESET {
            return Ok(0);
        }
        let profile = if action <= 4 {
            action as u8
        } else {
            // Both replay and discovery must work on a fresh boot.
            // Profile 2 acknowledged command 95 on the 8460p.
            2
        };
        let mut lab = self.lab.take().expect("checked lab");
        let result = lab.execute(
            self,
            action,
            profile,
            &mut radio.calibration_records,
            target,
        );
        *snapshot = self.snapshot();
        // Keep the six-row ABI. A dwell replaces the previous discovery
        // result and its transport data, even if INIT failed this time.
        let action = if matches!(action, abi::WLAN_LAB_LISTEN_2G | abi::WLAN_LAB_LISTEN_5G) {
            snapshot.progress.flags |= abi::WLAN_SCAN_LISTEN;
            6
        } else {
            action
        };
        let status = match result {
            Ok(abi::WLAN_FW_DEFERRED) => abi::WLAN_FW_RF_INTERRUPTED,
            Ok(status) => status,
            Err(error) => deados_kernel::drivers::wlan::probe_failure(error),
        };
        radio.firmware = status;
        let history = &mut report.v3;
        if action == 6 {
            let t = self.diagnostics.transport;
            report.command_bytes = t.command_bytes;
            report.completed_channels = t.completed_channels;
            report.dma_us = t.dma.elapsed;
            report.fh_interrupt = t.dma.fh_interrupt;
            report.dma_error = t.dma.error;
            report.dma_status = t.dma.status;
            report.dma_credit = t.dma.credit;
            report.dma_buffer = t.dma.buffer;
            history.v2.before = t.before;
            history.v2.after = t.after;
            history.v2.closed_before = t.closed_before;
            history.v2.closed_after = t.closed_after;
            history.v2.gp = t.gp;
            history.v2.mailbox = t.mailbox;
            history.v2.tx_error = t.tx_error;
            history.v2.tx_status = t.tx_status;
            history.v2.queue = t.queue;
            history.v2.scheduler = t.scheduler;
            history.samples = t.samples;
            history.last_good_us = t.last_good_us;
            history.last_pointer = t.last_pointer;
            history.first_bad_us = t.first_bad_us;
            history.first_gp = t.first_gp;
            history.first_interrupt = t.first_interrupt;
            history.fault = t.fault;
            history.recovery = t.recovery;
        }
        history.v2.v1.rows[action as usize - 1] = abi::WlanLabRow {
            startup: snapshot.startup,
            progress: snapshot.progress,
            fault: snapshot.fault,
            firmware: status,
            profile,
            records: radio.calibration_records,
            names: self.scan.as_ref().map_or(0, |s| s.count),
        };
        // Any unclassified failure, lost ownership or teardown failure
        // retires this lab. Do not retry a failed reset.
        if lab.link.is_some() {
            // Publish ownership before checking the final readback. The
            // error path must still be able to stop all three queues.
            self.lab = Some(lab);
            if status != abi::WLAN_FW_SCAN_COMPLETE
                || snapshot.progress.stop != 0
                || self.pci.command() & 0x406 != 0x406
            {
                return Err(hw::Error::Quiesce);
            }
            return Ok(0);
        }
        if snapshot.progress.stop != 0 || self.pci.command() & 0x406 != 0x402 {
            return Err(hw::Error::Quiesce);
        }
        if let Err(error) = result
            && error != hw::Error::Radio
        {
            return Err(error);
        }
        self.lab = Some(lab);
        radio.rf_switch = self.switch();
        Ok(if status == abi::WLAN_FW_RF_INTERRUPTED {
            21
        } else {
            0
        })
    }
}
