# Windows Rust toolchain on DeadOS

## Scope and reproducibility

Use an installed x86_64-pc-windows-msvc Rust toolchain. Build DeadOS with
the usual Python build first. From Windows in the repository root run

```powershell
python -B scripts/verify_rust_host.py
python -B scripts/verify_rust_host.py --compile
python -B scripts/verify_rust_host.py --console
python -B scripts/verify_rust_host.py --std
python -B scripts/verify_rust_host.py --cargo
python -B scripts/verify_rust_host.py --driver
python -B scripts/verify_devlink.py --full --dns
python -B scripts/verify_codex_bridge.py
python -B scripts/rust_dev_image.py target/my-rust-lab.iso --test
```

The script uses the real compiler under its sysroot, bypassing rustup.
The Windows process and the guest run the same AMD64 test executable.
It resolves its own directory, uses explicit inheritable handles for child
output and error, and waits for each child. The initial pipe test writes
to both handles, once with WriteFile and once with NtWriteFile. The build
test adds the linker, two Rust libraries with their metadata, the built
kernel32 import library and a no_std source file. Windows runs in a
separate temporary copy. Its compiled object and executable must never
enter the guest. The guest uses a fresh DOSFS volume and a temporary
DeadBoot ISO. Console mode separately launches CMD through Run and saves
a screenshot for inspection. Use --keep-iso target/NAME.iso with a
new filename to retain the private image. The verifier rejects unlisted
files, including compiled guest outputs, before assembling the image.
The toolchain staging directory includes the installed copyright notices.

Run C:\rt.exe on a fresh test volume to repeat the selected scenario.
For Cargo and driver mode add -d with a dedicated writable FAT32 D: drive.
The combined image uses C:\rt.exe -d for Cargo, C:\reload.exe -d for the
driver test and C:\dc.exe for the development link. Run the tests on
disposable volumes. The workload creates ordinary output files, including
a target directory and receiver DLLs, and may replace earlier outputs.
See [development link setup](../RUST-LAB.md) for pairing and limitations.
The C:\hello.rs sample uses a custom entry point. The no_std image can
also build it from a C:\ prompt.

    C:\rust\bin\rustc.exe --edition=2024 -Cpanic=abort -O --emit=obj hello.rs -o hello.obj
    C:\rust\bin\rust-lld.exe -flavor link /entry:start /subsystem:console /nodefaultlib /out:hello.exe hello.obj kernel32.lib
    hello.exe

Local compiler files stay under ignored target directories. These are
private tests, not redistributable releases. Record the Windows reference
again after changing the test, compiler, linker or provider import library.

## Startup

Windows NT 10.0 build 26100, AMD64, non-elevated user. Host rustc 1.100.0
(0ef1bc386 2026-11-09), LLVM 23.1.5. The initial DLL comparison against
the Intel 6300 Quiet image found 12 missing distinct ordinary imports
across the executable and compiler DLL and another four for rust-lld.
With the new providers the direct named and ordinal checks cover 72, 258
and 185 imports respectively. These counts exclude delay loads, dynamic
lookups and behavioral compatibility.

On the first QEMU TCG boot both rustc processes returned zero but neither
returned output through the anonymous pipe. After sharing the pipe
transfer owner with native synchronous I/O the child test returned both
markers. The guest returned the full Windows compiler version and the
guest-relative sysroot C:\rust. Both compiler processes and the harness
reported zero status and retired mappings. The optional lookup of
api-ms-win-appmodel-runtime-l1-1-2 still returned error 126.

## Compiler and linker

Windows completed all steps and printed Hello from Rust. In the first
guest compile the 68,796,365-byte core metadata mapping failed the
33,554,432-byte admission check. The compiler reported only a metadata
stub and exited with code 1. After switching to page-sized groups of
backing records and raising the immutable bound, the same mapping
succeeded. The compiler wrote 1,351 bytes and exited successfully.
The first guest link then reported an undefined entry symbol. The
single-threaded verbose retry showed the import library but omitted the
object. After admitting OVERLAPPED offsets on synchronous disk files, LLD
read the object and wrote a 2,560-byte mapped temporary file. The next
failure was an invalid argument during final output. FileRenameInfo now
uses the shared native rename path.

The retained private DeadOS-0.1.471-Rust-Dev.iso (468,246,528 bytes,
SHA-256 9323facc59c8535a6af6c969629eb9cf233b912074489318f5193d062a6ca832)
passed the complete no_std test under QEMU TCG, BIOS, two CPUs, 2 GiB and
a disposable DOSFS disk. The guest reproduced the Windows reference,
including the offset read, completion event and EOF error 38, and printed
Hello from Rust. All six children and the probe exited with status zero and
retired mappings. No hardware run or UEFI boot is covered. A separate CMD
test entered the version command through QMP and the screenshot showed
the compiler output before the next prompt.

The --std test dynamically links the installed Rust standard library
using its import library and the same custom entry point. The guest
compiled a 4,551-byte object, linked it, ran the result, wrote and read
an 18-byte file, removed it and printed Rust std sum = 136. All seven
processes exited cleanly. This does not test the MSVC CRT startup path.

## Cargo and provider checks

Cargo 1.100.0 (3acc79c0c 2026-11-05) had 36 unresolved ordinary imports
out of 350. All 350 now resolve. The dynamic std DLL resolves all 173.
Resolution includes explicit failures for unavailable services and does
not demonstrate secure networking. The isolated Windows Cargo fixture
built the locked offline package, ran it and repeated the build.

On Windows build 26100 x64 the zero mask in SetThreadGroupAffinity reset
a previously restricted thread to its process mask and returned the old
mask. The guest now accepts this operation separately from
SetThreadAffinityMask. The toolchain provider checks also cover DLL
rejection, image identity, group membership, reopening with an independent
file pointer, SID copying and batched completion packets.

The first guest Cargo startup failed in curl initialization before
printing the version. An ANSI SSPI table with no security packages allowed
offline startup. Next failures exposed the NUL device, anonymous NT pipe
opening by directory and server handles, and the unsigned whole-file lock
range. On AMD64 Windows build 26100 LockFileEx accepted a length of
2^64 - 1. Shared and exclusive overlaps, release on close, asynchronous
pipe callback delivery, caller-owned hEvent and cancellation were checked
individually. The guest matched 1,242 provider values. The separately
tracked token ModifiedId observation still differs between systems.

Cargo and a second receiver compile exhausted the 16-record DOSFS volume.
The guest now uses a fresh 64 MiB FAT32 volume on VirtIO for build outputs.
The offline build, execution of Hello from Rust and repeated build passed.
The second Cargo process exited without launching another compiler. All
observed compiler, linker and application exits retired their mappings.
This covers reuse of an unchanged release package. It does not exercise
incremental code generation after an edit, crates.io or an MSVC installation.

## Reload and development link

The loader probe compiles the Intel DVM beacon decoder twice with rustc
and links distinct no-entry DLLs with rust-lld. The first generation runs
while the second is built. Both validate a synthetic beacon and reject a
truncated trailer. An incompatible request version fails startup, unloads
the candidate and leaves the first receiver usable. Successful replacement
checks the new receiver before releasing the old one. A stopped receiver
rejects I/O and both images leave the module list. These results matched
on Windows and DeadOS. No live radio was reset or passed to user mode.

The development probe uses one fresh, random pairing key per test. The
Windows negative test rejects a different key. The positive test negotiated
TLS 1.3 AES-128-GCM with Python 3.13 and OpenSSL 3. In a separate QEMU TCG
guest with RTL8139 and user networking, DHCP configured the interface,
the client reached the host app-server status endpoint, fetched the
sample source, compiled it locally and sent the exact expected build log.
The host required authenticated TLS shutdown. The local Codex 0.177.4
app-server test used a temporary isolated home and a fixed loopback
Responses API fixture. It verified the prompt and answer through the
Windows client without submitting a live model turn. The guest status
check alone does not establish a production Codex session.

The first guest DNS check returned 11002. The resolver proxy sent a
valid answer using the gateway Ethernet address while keeping the
resolver IPv4 address and UDP source port. A focused regression failed
with the former strict ARP MAC comparison and passed after separating
outbound next-hop selection from reply validation. With DHCP and the
same emulator the guest resolved example.com and released the address
list. The combined --full --dns test then passed all five operations in
one guest. The isolated Windows negative cases also showed that an
unconfigured fetch and disabled ask failed, and that fetching again
preserved the existing work.rs. The parser and transport tests also cover an unrelated query,
wrong owner, bad UDP checksum, ARP, TCP sequence wrap, retransmission,
duplicate delivery, peek, EOF, FIN and link loss.

## Lab image

The unpaired DeadOS-0.1.471-Rust-Codex.iso is 496,558,080 bytes with
SHA-256 01fc83073b38a0e4f4767cee41500b81c64c8799229c78abfe860ab611304a0d.
The boot fixture archive contained 24 files including the toolchain,
notice files, sources, dc.exe, rt.exe and reload.exe. No link.bin or
compiled sample output was present. Guest DNS passed on this image.
Two additional boots from this same ISO used separate fresh DOSFS and
VirtIO FAT32 disks. The Cargo build, run and unchanged rebuild and the
receiver replacement with rollback all passed with clean process exits.
The root workspace library test run reported 598 passed and 15 ignored
on the Windows x64 target. This record covers QEMU BIOS guests only.

## Interface references

- [ReadFileEx](https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-readfileex)
- [WriteFileEx](https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-writefileex)
- [Rust subprocess pipe consumer](https://github.com/rust-lang/rust/blob/master/library/std/src/sys/process/windows/child_pipe.rs)
- [curl SSPI consumer](https://github.com/curl/curl/blob/master/lib/curl_sspi.c)
- [TCP](https://www.rfc-editor.org/rfc/rfc9293.html)
- [DNS](https://www.rfc-editor.org/rfc/rfc1035.html)
- [TLS 1.3](https://www.rfc-editor.org/rfc/rfc8446.html)
- [External PSK guidance](https://www.rfc-editor.org/rfc/rfc9257.html)
- [NIST SP 800-38D](https://csrc.nist.gov/pubs/sp/800/38/d/final)
- [OpenSSL options](https://docs.openssl.org/3.5/man3/SSL_CTX_set_options/)
- [Codex app-server protocol](https://learn.chatgpt.com/docs/app-server)

- [ReadFile](https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-readfile)
- [FILE_RENAME_INFO](https://learn.microsoft.com/windows/win32/api/winbase/ns-winbase-file_rename_info)
- [GetConsoleProcessList](https://learn.microsoft.com/windows/console/getconsoleprocesslist)
- [GetQueuedCompletionStatusEx](https://learn.microsoft.com/windows/win32/api/ioapiset/nf-ioapiset-getqueuedcompletionstatusex)
- [LLVM Windows file operations](https://github.com/llvm/llvm-project/blob/main/llvm/lib/Support/Windows/Path.inc)
- [LLD COFF input handling](https://github.com/llvm/llvm-project/blob/main/lld/COFF/Driver.cpp)

- [CreateProcessW](https://learn.microsoft.com/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessw)
- [STARTUPINFOW](https://learn.microsoft.com/windows/win32/api/processthreadsapi/ns-processthreadsapi-startupinfow)
- [EnumProcessModulesEx](https://learn.microsoft.com/windows/win32/api/psapi/nf-psapi-enumprocessmodulesex)
- [RegGetValueW](https://learn.microsoft.com/windows/win32/api/winreg/nf-winreg-reggetvaluew)
- [SearchPathW](https://learn.microsoft.com/windows/win32/api/processenv/nf-processenv-searchpathw)
- [ReOpenFile](https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-reopenfile)
- [Rust compiler output options](https://doc.rust-lang.org/rustc/command-line-arguments.html#--emit-specifies-the-types-of-output-files-to-generate)
