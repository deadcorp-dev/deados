//! Owner-side exception delivery for the current thread, NtContinue and
//! NtRaiseException. Layouts and classification live in
//! `deados_kernel::process::exceptions`.
use super::World;
use crate::arch::{faults::UserFault, user::Context};
use deados_kernel::process::exceptions::{
    self as layout, Fault, Record, Registers, STATUS_ACCESS_VIOLATION, amd64, i386,
};

pub(super) fn registers(context: &Context) -> Registers {
    let c = context;
    Registers {
        gpr: [
            c.rax, c.rcx, c.rdx, c.rbx, c.rsp, c.rbp, c.rsi, c.rdi, c.r8, c.r9, c.r10, c.r11, c.r12,
            c.r13, c.r14, c.r15,
        ],
        rip: c.rip,
        flags: c.flags,
        cs: c.cs,
        ss: c.ss,
        fx: c.fx,
    }
}
fn restore(registers: &Registers, context: &mut Context) {
    let [rax, rcx, rdx, rbx, rsp, rbp, rsi, rdi, r8, r9, r10, r11, r12, r13, r14, r15] =
        registers.gpr;
    *context = Context {
        r15,
        r14,
        r13,
        r12,
        rbp,
        rbx,
        rdi,
        rsi,
        r9,
        r8,
        r10,
        rdx,
        rax,
        rip: registers.rip,
        flags: registers.flags,
        rsp,
        rcx,
        r11,
        fx: registers.fx,
        cs: registers.cs,
        ss: registers.ss,
    };
}
fn user_end(compat: bool) -> u64 {
    if compat {
        deados_paging::COMPAT32_END
    } else {
        deados_paging::NATIVE64_END
    }
}

impl World {
    /// Place the record and context on the thread's stack and redirect the
    /// context to the process's dispatcher after validating the whole frame.
    fn deliver_exception(
        &mut self,
        slot: usize,
        record: &Record,
        context: &mut Context,
    ) -> Result<(), ()> {
        let dispatcher = self.task(slot).dispatcher;
        if dispatcher == 0 {
            return Err(());
        }
        let mut state = registers(context);
        let compat = state.compat();
        if compat {
            // Upper register halves are undefined after 32-bit execution.
            state.rip &= 0xffff_ffff;
            state.gpr.iter_mut().for_each(|value| *value &= 0xffff_ffff);
        }
        let frame = layout::frame(state.gpr[layout::RSP], compat).ok_or(())?;
        let end = if compat {
            frame.record + i386::RECORD_SIZE as u64
        } else {
            frame.machine + 5 * size_of::<u64>() as u64
        };
        self.prepare_user_write(slot, frame.stack, end - frame.stack)?;
        if compat {
            self.write(slot, frame.record, &layout::compat_record(record))?;
            self.write(slot, frame.context, &layout::compat_context(&state))?;
            self.write(slot, frame.stack, &[frame.record as u32, frame.context as u32])?;
        } else {
            self.write(slot, frame.context, &layout::native_context(&state))?;
            self.write(slot, frame.record, &layout::native_record(record))?;
            let machine = [state.rip, state.cs, state.flags, state.gpr[layout::RSP], state.ss];
            self.write(slot, frame.machine, &machine)?;
        }
        context.rip = dispatcher;
        context.rsp = frame.stack;
        context.flags = layout::dispatcher_flags(context.flags);
        Ok(())
    }

    /// Deliver a CPU fault taken by the current thread of `slot`, or retire
    /// the process with the fault's status. Returns whether it may resume.
    pub(super) fn dispatch_fault(
        &mut self,
        slot: usize,
        fault: UserFault,
        context: &mut Context,
    ) -> bool {
        let in_page = super::faults::in_page(self, slot, fault);
        let state = registers(context);
        let mut code = [0u8; 15];
        let mut length = 0;
        if fault.vector == 13 {
            while length < code.len() {
                match self.read::<u8>(slot, state.rip + length as u64) {
                    Ok(byte) => code[length] = byte,
                    Err(()) => break,
                }
                length += 1;
            }
        }
        let disposition = layout::classify(
            fault.vector,
            fault.error,
            fault.address,
            &state,
            &code[..length],
            in_page,
        );
        if crate::init::trace_loader() {
            use core::fmt::Write;
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: user exception pid={} vector={} rip={:#x} address={:#x} error={:#x}",
                self.pids[slot], fault.vector, state.rip, fault.address, fault.error,
            );
            // On a diagnostic AMD64 boot, report only possible same-image
            // RVAs for symbol lookup. These are candidates, not an unwind.
            if !state.compat() && matches!(fault.vector, 3 | 13 | 14) {
                let modules = &self.modules[slot];
                if let Some(image) = (0..modules.len())
                    .filter_map(|index| modules.get(index))
                    .find(|m| state.rip.wrapping_sub(m.base) < u64::from(m.file.image_bytes))
                {
                    let mut remaining = 32;
                    let mut serial = crate::drivers::serial::Serial::emergency();
                    let _ = write!(serial, "deados: image candidates base={:#x}", image.base);
                    for i in 0..512 {
                        let Some(p) = context.rsp.checked_add(i * 8) else { break };
                        let Ok(pc) = self.read::<u64>(slot, p) else { break };
                        let rva = pc.wrapping_sub(image.base);
                        if rva < u64::from(image.file.image_bytes) {
                            let _ = write!(serial, " {i}:{rva:x}");
                            remaining -= 1;
                            if remaining == 0 { break; }
                        }
                    }
                    let _ = writeln!(serial);
                }
            }
        }
        let status = match disposition {
            Fault::Deliver { record, rip } => {
                let mut redirected = *context;
                redirected.rip = rip;
                if self.deliver_exception(slot, &record, &mut redirected).is_ok() {
                    *context = redirected;
                    return true;
                }
                record.code
            }
            Fault::Terminate(status) => status,
        };
        super::faults::report(self, slot, fault, status);
        self.exit(slot, status as i32);
        false
    }

    fn read_context(&self, slot: usize, address: u64, state: &mut Registers) -> Result<(), u32> {
        if state.compat() {
            let bytes: [u8; i386::SIZE] =
                self.read(slot, address).map_err(|_| STATUS_ACCESS_VIOLATION)?;
            layout::apply_compat(&bytes, state)?;
        } else {
            let bytes: [u8; amd64::SIZE] =
                self.read(slot, address).map_err(|_| STATUS_ACCESS_VIOLATION)?;
            layout::apply_native(&bytes, state)?;
        }
        let compat = state.compat();
        layout::sanitize(state, user_end(compat))
    }

    /// NtContinue: resume the calling thread with a caller-supplied CONTEXT.
    pub(crate) fn continue_context(&mut self, slot: usize, address: u64) -> Result<(), u32> {
        let task = self.scheduler.current_context_mut().unwrap();
        let mut state = registers(&task.registers);
        self.read_context(slot, address, &mut state)?;
        restore(&state, &mut self.scheduler.current_context_mut().unwrap().registers);
        Ok(())
    }

    /// NtRaiseException. A first-chance raise is delivered to the thread's
    /// dispatcher with the supplied context. A last-chance raise means no
    /// handler accepted the exception; with no debugger the process ends
    /// with the exception code.
    pub(crate) fn raise_exception(
        &mut self,
        slot: usize,
        record_address: u64,
        context_address: u64,
        first_chance: bool,
    ) -> Result<(), u32> {
        let current = self.scheduler.current_context_mut().unwrap().registers;
        let compat = current.is_compat();
        let record = if compat {
            let bytes: [u8; i386::RECORD_SIZE] =
                self.read(slot, record_address).map_err(|_| STATUS_ACCESS_VIOLATION)?;
            layout::parse_record(&bytes, true)?
        } else {
            let bytes: [u8; amd64::RECORD_SIZE] =
                self.read(slot, record_address).map_err(|_| STATUS_ACCESS_VIOLATION)?;
            layout::parse_record(&bytes, false)?
        };
        if crate::init::trace_loader() {
            use core::fmt::Write;
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: raised exception pid={} code={:#x} address={:#x} first={first_chance}",
                self.pids[slot], record.code, record.address
            );
        }
        if !first_chance {
            self.exit(slot, record.code as i32);
            return Ok(());
        }
        let mut state = registers(&current);
        self.read_context(slot, context_address, &mut state)?;
        let mut context = current;
        restore(&state, &mut context);
        self.deliver_exception(slot, &record, &mut context)
            .map_err(|()| STATUS_ACCESS_VIOLATION)?;
        self.scheduler.current_context_mut().unwrap().registers = context;
        Ok(())
    }
}
