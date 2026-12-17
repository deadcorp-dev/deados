# PhotoCraft Windows x64 startup

The standard DeadOS runtime loads both unmodified PhotoCraft 0.24.6
executables. The CLI converts images. With a private application-local
SwiftShader DLL, the editor opens an image and accepts mouse and keyboard
input. See [provider limits](../../user/CONTRACTS.md#provider-coverage-and-limits)
for the distinction between an exported entry point and service availability.

## Reproduce the standard loader result

Use a private copy of the installed x64 application directory as the
fixture tree. Keep the application and generated images out of source control.
Tested SHA-256 values follow.

| Executable | SHA-256 |
| --- | --- |
| photocraft.exe | `677b6d07ea683637ebbde76a8f05372c5915aeb2ea89d27c76533de640844003` |
| photocraft-cli.exe | `d8f8418cd896618dda44d313d6ab6deaf95a17c90aaedcbfacebf10b586f5849` |

After building DeadOS, add a small RGB PNG named `test.png` to the private
copy and run the following in WSL using a new output name.

```sh
python3 scripts/image.py . --fixture-tree target/phototrial/stock \
  --output target/phototrial/stock.iso
```

Use a fresh DOSFS data disk for each boot. The tested QEMU configuration
used KVM, two vCPUs, 4 GiB, standard VGA at 1024 × 768, an IDE data disk,
a read-only AHCI CD, USB keyboard and mouse, and no NIC. From Run, try
`C:\photocraft.exe` and `cmd.exe /k C:\photocraft-cli.exe --help` separately.
From the latter prompt run the following commands.

```bat
C:\photocraft-cli.exe convert C:\test.png C:\saved.jpg
C:\photocraft-cli.exe info C:\saved.jpg
```

## Import checks

Before the provider additions, both processes stopped at
`kernel32.dll!GetProcessIoCounters` with error 127. The editor lacked 68
static imports and the CLI lacked 28, with 70 distinct library and symbol
pairs across both. Seven delay-loaded print ticket functions were missing
in both executables.

The AMD64 PE audit compared each lookup against the built providers,
including the editor's additional USER32 and ADVAPI32 descriptors.

| Executable | Static imports resolved | Delay imports resolved |
| --- | ---: | ---: |
| Editor | 484 / 484 | 12 / 12 |
| CLI | 281 / 281 | 12 / 12 |

Both guest logs showed the loader capturing `winspool.drv` from the
standard providers. The CLI converted the 96 × 64 PNG, saved a 3,565-byte
JPEG, and reopened it. Both commands exited with status zero. FFmpeg
decoded the saved JPEG at 96 × 64 after the guest shut down.

The editor also queried ten optional exports at run time, covering
extended allocation, processor topology and installed memory. The
[GetNumaProcessorNodeEx contract](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getnumaprocessornodeex)
includes the invalid processor case checked below. The extended native
allocation signature follows the [published phnt declaration](https://ntdoc.m417z.com/ntallocatevirtualmemoryex).
After those imports were resolved, the editor raised 0xc0000005 at
0x14d24cd2b (image offset 0x0d24cd2b, vector 13). The native TEB's second
page overlapped process parameters. A register held part of a UTF-16
path. Separating this page also keeps worker TEBs clear of PE static TLS.
The loader now reaches optional graphics API lookups, including unsupported
GL extensions. The bundled GL 2.0 context falls short of wgpu's 3.3 check.
The automatic CPU retry requests D3D12 and displays a startup failure
dialog on a stock image. Enter dismissed the dialog and the retry exited 1.

## Editor with an application-local renderer

For the private AMD64 test only, copy an installed SwiftShader build
exporting both `vkGetInstanceProcAddr` and `vkCreateWin32SurfaceKHR` beside
the application as `vulkan-1.dll`. The tested `vk_swiftshader.dll` came
from the local Chrome 159.0.8154.58 installation and had SHA-256
`c96daa5e29f8e6c29c5362602051c067ee83f286439a0f363615c3c1375431df`.
This is a single software device loaded in the application directory.
There is no system Vulkan loader or hardware acceleration in this test.
Keep this third-party file and the resulting image private.

Use the same image command with that fixture tree and a new ISO path.
Create a separate disk with `python scripts/storage_image.py --files 30 new-data.raw`.
The 16-record volume ran out of directory entries while saving settings
and window placement. Launch `C:\photocraft.exe C:\test.png` from Run.

The final run used the regular x64 providers without tracing. The editor
showed the CPU rendering prompt. Clicking **Keep Using CPU** revealed the
96 × 64 test pattern at 100% and its Background layer. A mouse click opened
File and Escape dismissed it. Ctrl+N opened New Document and Escape returned
to the image. Alt+F4 destroyed the windows and the process exited with status
zero. The CLI converted and reopened the image on a separate fresh disk.

Startup and some redraws took several seconds. The application reported a
failed tablet hook and a failed large icon load from embedded PNG data.
The small caption icon appeared. The guest had no network device.
This run did not test pen input, printing, updates, GPU rendering or GUI
save/export. The CPU rendering prompt and successful window presentation
do not establish OpenGL 3.3 support.

## Focused startup regressions

Build each probe with the command below, substituting the source and output
names. The same AMD64 binaries ran as an ordinary non-elevated user on
Windows 10.0.26100.8457 and in the two-vCPU DeadOS guest.

| Observation | Windows | DeadOS before | DeadOS after |
| --- | --- | --- | --- |
| [Base TLS](../../user/tests/modules/teb_tls.rs) | Pass | Exit 31 | Pass |
| [Starting thread affinity](../../user/tests/modules/thread_group.rs) | Pass | Exit 5 | Pass |
| [44-byte RGB header](../../user/tests/modules/desktop_imports.rs) | Pass | Exit 60 | Pass |

The TLS test checks writes through both TlsSetValue and the native
[TEB](https://learn.microsoft.com/en-us/windows/win32/api/winternl/ns-winternl-teb)
on the initial and worker threads, followed by free and reallocation.
Offsets follow the 26100 [native](https://www.vergiliusproject.com/kernels/x64/windows-11/24h2/_TEB)
and [compatibility](https://www.vergiliusproject.com/kernels/x64/windows-11/24h2/_TEB32)
symbol layouts. Only the AMD64 layout was exercised in this test.
The affinity test requests the lowest available processor bit via
[PROC_THREAD_ATTRIBUTE_GROUP_AFFINITY](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute),
reads the group and mask from inside the worker, checks its exit code
and closes the handle. Before support for the attribute, both SwiftShader
workers failed to start and the main thread waited indefinitely.

SwiftShader issued full-window SRCCOPY calls to
[StretchDIBits](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-stretchdibits)
with a top-down 32-bit BI_RGB image and `biSize = 44`. Rejecting the
extra RGBQUAD left a gray client area. The probe checks the returned
scan count and red/blue pixel positions for both row orientations.
Acceptance of 44 is an observation on this Windows build.

## Shared provider test

Compile [desktop_imports.rs](../../user/tests/modules/desktop_imports.rs)
on Windows with the x64 MSVC Rust toolchain.

```powershell
$linker = Join-Path (rustc --print sysroot) 'lib/rustlib/x86_64-pc-windows-msvc/bin/rust-lld.exe'
rustc user/tests/modules/desktop_imports.rs --edition 2024 -C opt-level=s -C panic=abort `
  -C "linker=$linker" -C link-arg=/entry:start -C link-arg=/nodefaultlib `
  -C link-arg=/subsystem:console -o target/phototrial/stock/probe.exe
```

Run the same PE on Windows and as `C:\probe.exe` in the fixture image.
The test checks the PSAPI module name, shared stream bytes and independent
clone positions, end of stream, release, subclass replacement and removal
during dispatch, caret position, DPI adjustment, large icon replacement
and release, bitmap transfer, ellipse pixels, processor
membership and page allocation. A nonzero exit identifies a failed check.
The same AMD64 PE exited with status zero on non-elevated Windows
10.0.26100.8457 and in the two-vCPU DeadOS guest. Both provider
architectures built, but this run exercised only AMD64.

## Earlier diagnostic run

An isolated AMD64 runtime forwarded available equivalents and terminated
the process on any call to a remaining missing static import. No changes
were made to either application executable. These diagnostic providers
are absent from the standard build.

* The editor raised 0xc0000005 at image offset 0x0d24cd2b before displaying
  the editor, both with the host CPU and with QEMU's Westmere CPU model.
  The serial log recorded vector 13. See the TLS regression above.
* The CLI printed help and returned document metadata for a generated
  96 × 64 RGB test PNG. JPEG export initially reported error 50. The trace
  showed CREATE_NEW with FILE_FLAG_OPEN_REPARSE_POINT. After the ordinary
  file fix, conversion wrote a 3,565-byte JPEG and exited with status 0.
  PhotoCraft reopened the JPEG and reported RGB data and width 96. FFmpeg
  independently decoded the saved file at 96 × 64.

## Ordinary file regression

The same focused AMD64 PE ran without elevation on Windows 10.0.26100.8457
and on DeadOS without the diagnostic providers. It used a fresh path under
a writable directory with read/write access and sharing for read, write and
delete. Each open requested FILE_FLAG_OPEN_REPARSE_POINT.

| Operation | Windows | DeadOS before | DeadOS after |
| --- | --- | --- | --- |
| CREATE_NEW, close | Success | Error 50 | Success |
| CREATE_NEW again | Error 80 | Unreached | Error 80 |
| OPEN_EXISTING with FILE_FLAG_BACKUP_SEMANTICS, close | Success | Unreached | Success |
| DeleteFileW | Success | Unreached | Success |
| OPEN_EXISTING after deletion | Error 2 | Unreached | Error 2 |

The provider probe includes the same sequence. This test covers ordinary
files only. It does not exercise links or reparse point traversal.
