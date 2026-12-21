//! S3 on the QEMU ICH6 controller. Only the BSP touches this device.
//! The caller has already paused both clients and retained their queues.
use super::*;

impl Controller {
    fn virtual_controller(&self) -> bool {
        self.pci.read(0) == 0x2668_8086
            && wire::profile(0x2668, self.pci.read(0x2c)) == Some(Profile::Virtual)
    }

    pub(crate) fn s3_ready(&self) -> bool {
        let base = self.regs.0.extent().start;
        self.virtual_controller()
            && self.outputs.is_some()
            && base != 0
            && base % BAR_BYTES == 0
            && u64::from(self.pci.read(0x10)) == base
            && self.pci.command() == (self.saved | 0x406)
    }

    fn disable(&self) -> Result<()> {
        self.pci.set_command(0x400);
        if self.pci.command() != 0x400 {
            return Err("PCI disable");
        }
        Ok(())
    }

    fn restore(&mut self) -> Result<()> {
        if !self.virtual_controller() {
            return Err("controller identity");
        }
        self.disable()?;
        let bar = self.regs.0.extent().start as u32;
        // SAFETY: admission required this exact 32-bit BAR0 and a unique
        // PCI owner. Both memory decode and bus mastering are off.
        unsafe { self.pci.write32(0x10, bar) }.ok_or("BAR write")?;
        if self.pci.read(0x10) != bar {
            return Err("BAR restore");
        }
        // Keep all allocations and client state. Recreate only hardware
        // state, including the two command ring cursors and codec routes.
        let (outputs, present) = self.initialize_link(Profile::Virtual)?;
        if self.outputs != Some(outputs) {
            return Err("output changed");
        }
        if let Some(input) = &self.input {
            let expected = input.route;
            if wire::capture::discover(self, Profile::Virtual, present)? != expected {
                return Err("input changed");
            }
        }
        self.prepare_output(outputs)
    }

    // Report actual firmware wake independently of the audio result. A
    // failed peripheral must never skip the platform's CPU/display resume.
    pub(crate) fn sleep(&mut self, enter: impl FnOnce() -> bool) -> (bool, Result<()>) {
        if !self.s3_ready() {
            if self.virtual_controller() {
                self.disable().expect("HDA DMA isolation");
            }
            return (false, Err("PCI configuration changed"));
        }
        if !self.regs.streams_idle(self.caps) {
            let _ = writeln!(Serial::emergency(), "deados: S3 HDA still running");
            return (false, Ok(()));
        }
        let stopped = self.stop_rings().and_then(|_| self.disable());
        let woke = match stopped {
            Ok(()) => enter(),
            Err(reason) => {
                let _ = writeln!(Serial::emergency(), "deados: S3 HDA stop failed {reason}");
                false
            }
        };
        // Also restore after partial quiescence or a rejected PM1 write.
        let result = self.restore();
        if result.is_err() && self.virtual_controller() {
            self.disable().expect("HDA DMA isolation");
        } else if result.is_ok() {
            let _ = writeln!(Serial::emergency(), "deados: S3 HDA restored wake={woke}");
        }
        (woke, result)
    }
}
