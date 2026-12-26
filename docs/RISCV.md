# RISC-V port plan

Status: steps 1, 3, 4 and 5 work in QEMU. Step 6 has started. No board has been
booted. Everything else is still a plan.

The goal is a native RISC-V DeadOS that also runs existing Windows programs:

- The kernel, system DLLs and applications are native RISC-V code.
- 32-bit x86 and x64 programs run through a first-party translator that
  compiles them to RISC-V code.

Runtime speed on the BPI-F3 decides between correct alternatives. Speed is
measured on the board. QEMU timings do not predict it.

The first board is the Banana Pi BPI-F3 with 4 GB RAM and a SpacemiT K1.
QEMU `virt` is the development machine. The AMD64 build remains the
distribution format and must keep passing its existing checks.

## Target hardware

Values are from the upstream Linux [K1](https://raw.githubusercontent.com/torvalds/linux/master/arch/riscv/boot/dts/spacemit/k1.dtsi)
and [BPI-F3](https://raw.githubusercontent.com/torvalds/linux/master/arch/riscv/boot/dts/spacemit/k1-bananapi-f3.dts)
device trees and the [QEMU virt source](https://raw.githubusercontent.com/qemu/qemu/master/hw/riscv/virt.c).
Check them against the board's own device tree before relying on them.

| Item | BPI-F3 (K1) | QEMU virt |
| --- | --- | --- |
| CPU | Eight X60 cores, 256-bit vector 1.0 | Configurable |
| Paging used | Sv39 | Sv39 |
| RAM | Low 2 GiB from 0, the rest from 4 GiB (see below) | From `0x80000000` |
| Interrupt controller | PLIC at `0xe0000000` | PLIC at `0xc000000` |
| Timer | 24 MHz, Sstc | From device tree |
| Serial | UART0 at `0xd4017000`, 32-bit registers spaced 4 bytes apart | NS16550 at `0x10000000` |
| Device DMA | Not cache coherent, 64-byte cache blocks | Coherent |
| Storage | SD at `0xd4280000`, eMMC at `0xd4281000` | VirtIO |
| USB 3 | DWC3 at `0xc0a00000` | xHCI on PCIe |

The split RAM layout is inferred from the K1 network bus DMA ranges. The
storage bus reaches only the first 2 GiB, so SD and eMMC buffers must come
from low RAM. QEMU reproduces neither this limit nor non-coherent DMA.
Both need testing on the board.

## Performance priorities

Listed by expected effect. Confirm each with a profile before building it.

| Priority | Reason |
| --- | --- |
| Run system services on all cores | Waits, events, mutexes, semaphores, timers and yields already run on the calling core, one at a time. Files, memory, handles and graphics are still handed to core 0 and back. Eight slower cores make this the main kernel limit. |
| Use the PowerVR GPU | Software 3D and composition otherwise compete with programs for the CPU |
| Translate x86 code instead of interpreting it | An interpreter repeats decoding work on every instruction |
| Call native DLLs from x64 programs | Time spent in system DLLs then runs at native speed |
| Use vector instructions in hot loops | Copies, blits, text and software 3D currently rely on x86 SIMD paths |
| Tune code for the K1 | rustc provides a `spacemit-x60` CPU model |

## Design

### Kernel

- Build for `riscv64imac-unknown-none-elf`. Like the AMD64 kernel target, it
  keeps floating-point registers out of kernel code. Enable the K1's integer
  extensions. Save user floating-point and vector state only when used.
- Design system services to run on any core, with locks owned by each
  subsystem. Change the shared executive on AMD64 first, where existing tests
  can check it. Then RISC-V does not inherit the single-processor design.
- Avoid stopping other cores for a mapping change. Send TLB invalidations only
  to cores that use the affected address space.
- Keep one entry that works at any load address, then run at a fixed high
  address. The [memory layout](HARDWARE.md#experimental-risc-v-boot) follows
  the AMD64 one within Sv39's smaller address space.
- Share the ownership logic in [deados-paging](../crates/paging/src/lib.rs)
  between processors. Each has its own table format. Set the accessed and
  dirty bits when mapping, since hardware may fault instead of updating them.
- Keep execute-only pages readable, as on AMD64, although Sv39 could forbid
  it. x64 programs can read such pages, and the translator must.
- Take RAM and the console from the
  [device tree](../crates/bootinfo/src/fdt/platform.rs), which may have several
  RAM banks, reserved memory and translated buses. Startup must not require
  PCI, ACPI or a framebuffer.
- System call handlers use a [neutral register frame](#step-6-native-desktop-in-qemu)
  and do not name processor registers.
- Add DMA direction, address limit and cache maintenance to the driver HAL.
  Review device ordering in each reused driver. A Rust `SeqCst` fence orders
  memory only. Device registers need a fence that includes I/O.

### Native programs

Windows has no RISC-V release, so there is no user-mode ABI to match. The
[PE format](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format)
defines only the machine type and some relocation types. DeadOS has a private
ABI. It may change until step 6 is done:

| Item | Rule |
| --- | --- |
| Function calls | [Standard LP64D](https://github.com/riscv-non-isa/riscv-elf-psabi-doc/blob/master/riscv-cc.adoc). `long` has 32 bits in Windows declarations, as on x64. |
| Files | PE32+ with machine type `0x5064` and `DIR64` base relocations |
| Processor | RVA22 with vector 1.0, so programs need no slower paths. Boards without vector support are out of scope. |
| `tp` | Address of the TEB, whose fields have their x64 offsets |
| `gp` | Reserved. Programs do not use it. |
| System call | `ecall` with the service number in `t0`. Arguments are where a function has them: `a0` to `a7`, then the stack from `sp`. |
| Result | In `a0`. A 32-bit value such as `NTSTATUS` has its sign extended. |
| Registers after a system call | The same, except for `a0` and the vector registers, `vl`, `vtype` and `vcsr` |
| User addresses | 64 KiB to 256 GiB, less the last 64 KiB |

A stub is therefore `li t0, number`, `ecall` and `ret`. System calls and the
TEB register work as in LiberNT. The thread context layout is still open.

Stock Rust has no RISC-V Windows target. Programs are built for
`riscv64gc-unknown-none-elf`, and [riscv_pe.py](../scripts/riscv_pe.py)
converts the result to PE. Step 5 describes this.

The [architecture boundary](../user/win32/src/arch.rs) already serves x64 and
x86 and gains a third case. Outside the tests, 35 user-mode files contain x86
assembly or intrinsics and need portable or RISC-V versions. Table-based
exception unwinding reports failure until a private format is defined.

### x86 and x64 programs

The translator is a first-party crate that runs in user mode inside the
translated process. It compiles blocks of x86 code to RISC-V when they first
run. It covers both instruction sets, x87 and SSE2. CPUID reports only what is
implemented. A simple interpreter serves as the test reference and handles rare
instructions.

Speed measures, in order:

1. Keep all 16 x64 general registers in RISC-V registers and SSE registers in
   vector registers.
2. Compute x86 flags only when a later instruction reads them.
3. Link translated blocks directly and predict returns.
4. Save translations on disk, so system DLLs and repeat launches skip the work.
5. Recompile hot loops with stronger optimization.

x86 orders memory more strictly than RISC-V, which needs added fences. Omit them
only while a process has one thread and no shared writable memory. Discard
affected translations before either condition changes. Do not trade correct
ordering or x87 precision for speed by default.

System DLLs are introduced in three stages:

1. Translated programs load the existing x86 or x64 DLL sets unchanged. This
   gives a correct baseline.
2. Hot routines in those DLLs, such as memory copies, blits and software 3D,
   call native versions. This serves both x86 and x64 programs.
3. x64 programs load native DLLs directly, with generated conversions between
   calling conventions, including callbacks and COM methods. Most structure
   layouts match, but thread contexts need conversion. 32-bit programs stay at
   stage 2 because their pointers and structures differ.

Guest system calls (`SYSCALL` and `INT 0x2E`) become native calls with the same
service numbers and arguments. Exceptions and thread contexts seen by the guest
use the documented x86 or AMD64 layouts. x64 programs that require addresses
above 256 GiB cannot run.

The crate can be developed on an x64 PC from the start. Tests run the same
instructions through the interpreter and on the real CPU, then compare
registers, flags and memory. Generated RISC-V code needs QEMU or the board.

### Graphics

Start with the U-Boot framebuffer and software rendering using vector
instructions. The K1's PowerVR GPU then needs a kernel driver, Imagination's
firmware file and a first-party shader compiler. The shader compiler is
the largest part. The CPU remains the fallback.

## Order of work

| Step | Complete when |
| --- | --- |
| 1. Early boot in QEMU (done) | Serial output works, and a page is allocated, written, read and released |
| 2. Early boot on the BPI-F3 | The same image reaches the same checkpoint |
| 3. Paging, traps and timer (done in QEMU) | Deliberate faults are reported correctly, and AMD64 tests and a guest run still pass |
| 4. Kernel services and storage (done in QEMU) | A volume mounts from a VirtIO disk, and services run on several cores at once |
| 5. First native program (done in QEMU) | A converted EXE and DLL run and exit with the expected status |
| 6. Native desktop in QEMU | Explorer runs with display, input and several cores |
| 7. Native desktop on the BPI-F3 | It runs from SD with USB input on the U-Boot framebuffer. Record the speed baseline. |
| 8. Translated console programs | Existing x86 and x64 user tests match AMD64 results individually |
| 9. Translated desktop programs | Selected applications run in QEMU and on the board |
| 10. Native DLLs for x64 programs | The same tests pass, with a measured speedup on the board |
| 11. PowerVR GPU | Composition and a 3D test match software output and run faster |

Multi-core system services and the translator crate do not depend on booting the
board and can proceed in parallel. Steps 8 to 10 need step 5.

## Step 1: early boot in QEMU

Done. [Experimental RISC-V boot](HARDWARE.md#experimental-risc-v-boot)
describes the boot contract, the build and the run commands. The code is in
[kernel/src/arch/riscv64](../kernel/src/arch/riscv64/mod.rs).

Repeat these checks after a change:

- Host tests cover multiple RAM banks, reserved memory, translated buses,
  truncated trees and overflowing ranges.
- Boot passes with 256 MB, with 4 GB, and with a second bank at 4 GiB. Each
  bank's free page count equals its size minus the kernel, device tree and
  firmware ranges.
- The flat image passes at two different load addresses and is refused at one
  that is not 2 MiB aligned.
- Boot passes when the device tree reserves its own memory, as U-Boot may do.
- The ARM64 checkpoint and AMD64 library tests still pass.

## Step 2: early boot on the BPI-F3

Before booting DeadOS:

1. Check the serial adapter's voltage against the board documentation.
   Connect it to header J25 at 115200 baud, 8N1.
2. Save the full vendor boot log, including U-Boot and OpenSBI versions.
3. Save the device tree used by the vendor system.
4. Back up needed data from eMMC. Use a spare SD card for all tests.
5. Optionally boot LiberNT's BPI-F3 image to check serial and HDMI.

Keep the vendor firmware and do not write SPI flash or eMMC. Mainline U-Boot's
[K1 first stage](https://docs.u-boot.org/en/latest/board/spacemit/k1-spl.html)
initializes RAM but cannot yet load the next stage.

Load the flat image from SD with U-Boot. Confirm that `booti` is available. The
image already has the header it needs. The load address must be 2 MiB aligned.
Compare the console's `compatible`, `reg-shift` and `reg-io-width` with the
saved device tree, because the vendor's may differ from upstream. LiberNT uses
`0x10000000` for its loader and `0x11000000` for the device tree. DeadOS needs
more than the 16 MiB between them, so place its device tree higher. LiberNT also
stops the K1 and power-chip watchdogs before booting. Without that, the board may
reset during a long test.

Checks:

- The image is identical to the one tested in QEMU.
- Reported RAM totals 4 GB minus firmware reservations, in two ranges.
- Pages above 4 GiB can be allocated, written, read and released.
- The checkpoint passes on ten consecutive cold boots.

## Step 3: paging, traps and timer

Done in QEMU. The boot checks listed under
[Experimental RISC-V boot](HARDWARE.md#experimental-risc-v-boot) run on every
start.

Repeat these checks after a change:

- Host tests cover Sv39 entries, table growth and reclaim, address limits and
  the kernel's own mappings.
- The page tables read back from the emulator have no page that is both
  writable and executable, and none that user mode can reach.
- Boot passes with `-cpu rv64,sstc=false`, which uses the firmware's timer, and
  with `-cpu rv64,svadu=false,svade=true`, which faults on clear accessed and
  dirty bits. It is refused with `sv39=false`.
- An unexpected fault and a real stack overflow each print a report and stop.
- AMD64 library tests and a guest run still pass.

Left for later steps:

- Align the kernel's code to 2 MiB once the executive is linked, so that it
  uses large pages.

## Step 4: kernel services and storage

Done in QEMU. The scheduler, dispatcher objects, processes, address spaces, PCI
enumeration, VirtIO disk driver and FAT volume are the AMD64 kernel's code. The
RISC-V part is in [hart.rs](../kernel/src/arch/riscv64/hart.rs),
[storage.rs](../kernel/src/arch/riscv64/storage.rs) and the
[check itself](../kernel/src/arch/riscv64/checks/services.rs).

QEMU disks use PCI Express rather than VirtIO's memory-mapped transport. USB
and graphics need PCI Express later, and the disk driver is then the same on
both processors.

To change an address space, a hart interrupts only the harts that use it and
waits until they have left it.

Repeat these checks after a change:

- `python scripts/verify_riscv.py` passes.
- A disk that was written with `verify-storage` passes `fsck.fat -n`.
- The services check fails if the kernel skips waiting for other harts in
  `hart::evict`, a register in the trap exit, or the wait for its locks.
- AMD64 passes its library tests, a guest run, and a boot with a VirtIO disk.

QEMU cannot show some errors, so check these on the board:

- It forgets translations whenever `satp` changes and orders memory more
  strictly than RISC-V requires. A missing fence may not show.
- Its devices are cache coherent.

Left for later steps:

- NT system calls. They are part of step 6.
- Device interrupts through the PLIC. The disk driver polls.
- DMA address limits and cache maintenance, which the board needs.
- Changing page tables without stopping their users. The shared code would have
  to keep removed pages until all harts have forgotten them.
- One lock protects the scheduler, objects and address spaces, as on AMD64. Disk
  reads run beside it.

## Step 5: first native program

Done in QEMU. An EXE and two DLLs are built as PE files, load from the FAT
volume and run in user mode. The parts are:

- [riscv_pe.py](../scripts/riscv_pe.py) builds PE files with the unchanged Rust
  toolchain. It writes import and export tables as assembly, so that `rust-lld`
  places them and drops unused imports. The program is linked as a
  position-independent ELF file. Its relative relocations become PE base
  relocations. Exports are listed as in a module definition file, with
  ordinals, exports without a name and forwarders.
- [program.rs](../kernel/src/arch/riscv64/program.rs) loads and runs a program
  for the boot option `run=`. It uses the AMD64 kernel's PE parser, module
  catalogue, address spaces, PEB, TEB and shared data.
- [float.rs](../kernel/src/arch/riscv64/float.rs) keeps floating-point and
  vector registers for each thread. They are off until a thread uses them,
  saved only if they have changed, and loaded only if the hart does not have
  them any more.
- The [test program](../user/tests/modules/riscv64_program.rs) has its own small
  `ntdll.dll` and a second DLL. They are never part of a release image.

Repeat these checks after a change:

- `python scripts/verify_riscv.py` passes. It covers vector registers of 128,
  256 and 512 bits, processors without usable ones, programs that crash, and
  files that must be refused.
- The services check fails if the kernel does not save or restore a
  floating-point or vector register or control register, or keeps old ones in a
  hart after the thread has used another hart.
- A second run of the test program fails if registers from the first are left.
- The test program fails if the converter leaves out one of the DLL's base
  relocations.
- AMD64 passes its library tests and a guest run.

QEMU keeps instruction caches coherent, so a missing `fence.i` shows only on the
board.

Left for step 6:

- The NT system call layer. `run=` has only `NtTerminateProcess`,
  `NtYieldExecution` and debug output, and each program has one thread.
- Exceptions in programs. Any fault ends the program with its status.
- Stack growth. The whole stack is committed at the start. The compiler adds no
  stack probes for this target, so code with large frames can skip the guard
  page that AMD64 relies on. The kernel must accept a fault anywhere in the
  reservation.
- Resources, thread-local storage and unwind data in converted files. The
  converter reports an error if a program has thread-local data.
- Loading pages of an image when they are first used.

## Step 6: native desktop in QEMU

This step has four parts. Each keeps AMD64 working.

| Part | Complete when |
| --- | --- |
| 6a. Neutral register frame (done) | No system call handler names an x86 register, and AMD64 behaves as before |
| 6b. Shared executive on RISC-V | A converted program uses the shared system calls for files, memory, threads and waits on several harts |
| 6c. Native DLLs and programs | The converted system DLLs load, and the thread, synchronization, section and file test programs pass |
| 6d. Display and input | Explorer runs on a VirtIO display with a USB keyboard and pointer |

### 6a: neutral register frame

Handlers use methods of the processor's `Context`: `service`, `arg`,
`set_result`, `pc` and `sp`. `World::args` reads arguments that may be on the
stack. AMD64 passes four arguments in registers and RISC-V eight, so handlers
must not assume where an argument is. A page fault has a
[cause](../kernel/src/memory/fault.rs) instead of an x86 error code. Only the
exception context code still has x86 registers, because it writes the documented
AMD64 and x86 layouts.

Repeat these checks after a change:

- AMD64 passes its library tests and guest runs of the memory, section, file,
  thread, synchronization and affinity test programs.
- A 32-bit program passes, because its arguments come from memory and its 64-bit
  results are split between two registers.

### 6b: shared executive

A trial build of the shared kernel for RISC-V failed only where it uses the
processor, starts the machine or drives PC hardware. The window, process, memory
and file code compiled. RISC-V needs:

- the functions that shared code calls to run threads on other processors, enter
  user mode, report faults and access user memory
- a RISC-V thread context and exception frame
- a start sequence without ACPI, PC firmware tables or a framebuffer

Start with the AMD64 arrangement, in which core 0 performs most services. Running
them on every core is separate work that helps both processors.

## References and licensing

[LiberNT](https://github.com/LiberNT/LiberNT) has a RISC-V kernel and a BPI-F3
image. Revision `ea9c0899a4673bfb1f7396c1a063df77cb1085ab` was read for this
plan. It was not run.

| Topic | LiberNT path |
| --- | --- |
| Kernel entry, traps and context switch | `ntos/ke/riscv64` |
| Sv39 page tables | `ntos/mm/arch/riscv64` |
| PLIC, timer, SBI and DMA | `hal/halriscv64` |
| SD and eMMC | `drivers/bus/sd/k1x.c` |
| USB | `drivers/usb/k1xdwc3`, `drivers/usb/k1xehci` |
| Ethernet | `drivers/network/dd/k1xemac` |
| Display | `drivers/directx/k1xdpu` |
| PowerVR GPU | `drivers/directx/powervr` |
| SD card layout and U-Boot script | `media/boot/spacemit-k1` |

LiberNT's display driver reuses the HDMI mode set by U-Boot. DeadOS should
do the same first. Setting other modes is later work.

Most of these files state GPL-3.0-or-later. Check each file before adapting
it, keep its notices and record the reuse in `DESIGN-REFERENCES.txt`. Linux
is generally GPL-2.0-only, so use its drivers to understand hardware but do
not copy their code. The PowerVR kernel driver files checked are dual-licensed
GPL-2.0-only or MIT, so they can be adapted under MIT. The GPU firmware is a
binary with its own redistribution license, like the Intel 6300 firmware.
LiberNT's x64 emulator is a third-party project and
cannot be included under the [first-party code rule](../CONTRIBUTING.md#pull-requests).

## Proposed AGENTS.md change

AGENTS.md currently targets x86-64 only and forbids inventing an API. Add this
after the first sentence under "Sources of truth" if the plan is accepted:

> RISC-V is an experimental second target. Its user-mode binary interface is
> private to DeadOS, is documented in docs/RISCV.md and may change. NT and
> Win32 API behavior on RISC-V must still match the Windows contract. x86 and
> x64 programs translated to RISC-V keep their documented Windows ABIs.

## Open questions

- Which SBI version and extensions does the board firmware provide?
- Does the vendor U-Boot pass its framebuffer address to the kernel?
- Does the ELF-to-PE route work for thread-local storage and resources?
- Which x86 and x64 applications are the first compatibility targets?
