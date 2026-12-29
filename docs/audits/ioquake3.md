# ioquake3 Windows x64 startup

The unmodified AMD64 client renders the `q3dm1` arena and in-game menu
with the [OpenGL 2 renderer](#opengl-2-renderer) and the
[OpenGL 1 renderer](#opengl-1-renderer). These checks cover local rendering and
keyboard input. Audio, networking and dedicated server readiness are unverified.

## Reproduce the launch without game data

Use the [ioquake3 Windows archive](https://files.ioquake3.org/Windows.zip).
The tested ZIP had SHA-256
`f1ac1a83724c68ae6766419b84e0e91689ba3b1014986af80fcf619410182960`.
Extract it under `target/ioqtrial` so the executable and SDL264.dll sit
directly in `target/ioqtrial/ioquake3`. After building DeadOS, run from
the repository root in WSL with a fresh output filename.

```sh
python3 scripts/image.py . --fixture-tree target/ioqtrial/ioquake3 \
  --output target/ioqtrial/repro.iso
qemu-system-x86_64 -machine q35,i8042=off -m 1G -smp 2 -vga std \
  -device qemu-xhci,id=hc -device usb-kbd,bus=hc.0,port=1 \
  -device usb-mouse,bus=hc.0,port=2 -nic none -serial stdio \
  -boot order=d -cdrom target/ioqtrial/repro.iso
```

The test used BIOS and KVM with the host CPU. Open Run with Win+R
and try each path below. The fixture enables serial loader tracing.
No data disk is needed for startup. Run `C:\ioquake3.x86_64.exe` and
`C:\ioq3ded.x86_64.exe` separately. Each requested `pak0.pk3` through
`pak8.pk3` in `C:\baseq3\`. Selecting **No** at the clipboard prompt
exited with status 3. The guest retired the process mappings in both cases.
The client also exited with status 0 when invoked with `--version`.
The version check verified exit status and teardown only.

## Launch with local game data

For a private test image, add the user's own `pak0.pk3` through `pak8.pk3`
under `baseq3` in the fixture tree. Use a fresh output name and keep the
image and archives out of version control. All nine ZIP integrity checks
passed. The file hashes in the final image matched those of the originals.

The comparison used release builds on QEMU/KVM with the host CPU, two
vCPUs, 2 GiB RAM, a PC machine, an AHCI CD, a fresh IDE DOSFS disk per
run and no NIC. The same Run commands, archives and observation window
(30 two-second intervals plus screenshot overhead) were used before and
after adding read-ahead. Counts are successful serial file-read records for
the launched process. The two builds reached different points in startup.

| Invocation | Reads before | One-byte reads before | Reads after | One-byte reads after |
| --- | ---: | ---: | ---: | ---: |
| Client | 28,159 | 27,856 | 141 | 0 |
| Dedicated server | 28,488 | 28,182 | 139 | 0 |

The original client was still inspecting the first archive at cutoff.
Before the OpenGL changes, the build with read-ahead loaded
`renderer_opengl2_x86_64.dll` and reported that
OpenGL 2.0 was required. Launching with `+set cl_renderer opengl1` loaded
`renderer_opengl1_x86_64.dll` and required OpenGL 1.1. Both dialogs showed
`0.0 DeadOS experimental fixed-function subset`.
The separate `ioq3ded.x86_64.exe +map q3dm1` run made 387 successful reads.
There was no confirmation of a completed map load or a listening server.

## OpenGL 2 renderer

Before introducing programmable rendering, the OpenGL 2 DLL rejected
the 1.1 provider. On the same offline AMD64 QEMU profile, run the following
with the private game data installed.

```text
C:\ioquake3.x86_64.exe +set cl_renderer opengl2 +set com_introplayed 1 +map q3dm1
```

Serial loader events identified `renderer_opengl2_x86_64.dll`. The client
rendered the loading screen, the textured 3D arena, sky and HUD. Escape opened
the in-game menu and Escape again resumed the scene. Right arrow rotated the
view. With no map argument the client reached the CD-key prompt. No key was
entered. Alt+F4 unloaded the renderer and both runs exited with status zero
and retired mappings. The 1024 by 768 software path responded slowly, the
desktop taskbar covered the bottom edge and the client reported that it
could not write `q3config.cfg`. This check does not establish persistence.

The initial OpenGL 2 image used the updated graphics sources in an isolated
system snapshot so concurrent driver work stayed separate. Both x86 and
x64 release builds passed PE verification. The current runtime tree passed
release cargo check on both architectures. Guest coverage was AMD64 only.
The SHA-256 of the private ISO was
`d090258643bb056f613f1977cee3c803434d7ee241e178055914eda78840eed0`.
The packaged AMD64 client, both renderer DLLs, SDL and all nine PK3 archives
matched the originals.

On that image the following command selected OpenGL 2 by default and
kept the entire HUD visible in a 640 by 480 window.

```text
C:\ioquake3.x86_64.exe +set com_introplayed 1 +set r_mode 3 +set r_fullscreen 0 +set cg_drawfps 1 +map q3dm1
```

The FPS display read zero in several captures despite observable scene
updates. Left arrow rotated the view, Escape opened and closed the menu
and right arrow rotated the view back. The OpenGL 1 command below also
rendered the arena and reacted to a left turn. Both processes exited
cleanly via Alt+F4. All 11 softgl tests passed, including a two-sampler
indexed draw, matrix upload, loop, clipping, discard, invalid buffer
access and compile and link failures.

For a more responsive software run, use the lower-detail settings below.
The loader still selected the OpenGL 2 DLL. The 320 by 240 window used
vertex lighting and a plain sky. The in-game counter showed 8 FPS across
the arena, 15 FPS looking directly at a wall and 8 FPS on turning back.
These are individual readings. Performance varies with the view.

```text
C:\ioquake3.x86_64.exe +set com_introplayed 1 +set r_mode 0 +set r_fullscreen 0 +set cg_drawfps 1 +set r_vertexlight 1 +set r_normalmapping 0 +set r_specularmapping 0 +set r_fastsky 1 +map q3dm1
```

The renderer calls the shared provider through
[`wglGetProcAddress`](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-wglgetprocaddress).
The provider reports `2.0 DeadOS experimental software subset (incomplete)`
and marks GLSL 1.20 as a subset. See the [provider limits](../../user/CONTRACTS.md),
the [OpenGL 2.0 specification](https://registry.khronos.org/OpenGL/specs/gl/glspec20.pdf)
and the [GLSL specification](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.1.10.pdf).
The implementation compiles source into bounded vector instructions. A local
compiler check used 28 shader inputs with three sets of preprocessor settings
each. All 84 compiled. The variants exercise syntax and conditional compilation
only. They do not represent every shader combination or establish conformance.

### Fragment processing and draw throughput

The performance comparison used the 640 by 480 window command above.
All runs used the same release profile, unmodified game files, guest
hardware and starting view in `q3dm1`. Temporary profiling builds recorded
swap timestamps and per-stage cycle counts in the shared provider. The
dominant lighting program processed 316,526 fragments in the stationary
view. Its fragment stage accounted for about 70% of measured shader time
before optimization. Vertex invocations initially accounted for about 3%.

The table gives medians for the first 18 matching stationary frames of
each run, excluding loading and transition frames. Frame time includes
presentation and simulation between successive swaps. Counts are for
all programs in the frame. The last column also shows the median over
the whole available stationary interval.

| Release build with profiling | Frame time, ms | Vertex invocations | All frames | Full interval median, ms |
|---|---:|---:|---:|---:|
| Original interpreter | 1683.5 | 28,677 | 18 | 1683.5 |
| Eight samples per batch | 618 | 28,677 | 40 | 617 |
| Packed math, texture filtering and vertex reuse | 410.5 | 10,182 | 53 | 401 |
| Sixteen samples per batch | 364 | 10,182 | 76 | 360.5 |

This is about 4.6 times the original throughput over equal sample counts.
The measurements include diagnostic overhead, including more timer reads
for the per-fragment interpreter. They cover one scene on a shared host.
The game continues to animate and the number of submitted triangles varies.
The compiler uses additional scratch space per linked program. It keeps the
interpreter for operations it cannot lower and on scratch allocation failure.
Only the normal release build is packaged in the private image.

The optimized private image had SHA-256
`f15365eb47a100e8b8e50f11005996660014c7b6d1015c42dbd4bf877b282ff3`.
The original client, SDL, both renderers and all nine game archives
matched the packaged bytes. Both release PE architectures passed the
image checks. The current runtime tree passed release cargo check for
both targets. The guest used the same isolated AMD64 system snapshot.

On separate boots with the two window commands above, the loader selected
the OpenGL 2 DLL. The 640 by 480 arena showed 2 FPS on the game counter.
Escape opened and closed the menu and left arrow turned the view.
At 320 by 240 the arena showed 12 and 14 FPS, the wall showed 43 and
45 FPS and the return view showed 14 FPS. These are individual counter
readings. Alt+F4 exited both processes with status zero and retired mappings.

The local comparison compiled the 84 shader variants described above.
Of 42 fragment variants, 18 used the batch path. For each of these, 250
randomized packets matched the interpreter on discard decisions and output
components, including partial packets. The other 24 retained the interpreter.
All 15 release softgl tests passed. These include scalar and batched drawing
with clipping and mipmaps, bilinear filtering across wrap modes, vertex
cache invalidation between draws and sample counting with writes masked.

### Programmable WGL checks

Build the [programmable WGL probe](../../user/tests/modules/gl_shader.rs)
with the [probe commands below](#rendering-checks) using `gl_shader.rs`
and a fresh output directory. The identical AMD64 PE matched all 31 individual
results from non-elevated Windows 10.0.26100.8457 x64. These included a
failed compile, successful compilation of both stages, linking, uniform
lookup, indexed drawing from buffer objects, sampled output color, discarded
fragments, an out-of-range update and deferred deletion. Added checks cover
buffer parameter queries and guarded readback, query names, active-query
errors, 2,048 surviving samples on a half-discarded 64 by 64 quad, zero
samples with a rejecting depth function, blend color, independent equations,
reverse subtraction, maximum and invalid-mode handling. The guest process
exited with status zero and retired mappings. The fixed-function probe also
matched all 18 existing Windows results on the updated provider.

### Instancing checks

Run `python -B scripts/verify_gl.py depth instances shader framebuffer fixed`
on the Windows build host. The script builds a fresh x64 executable per
probe and compares Windows stdout with debug lines from a temporary
QEMU TCG desktop. Reuse an up-to-date build with `--reuse-build`.
Windows results are keyed by executable digest and OS version. Use
`--refresh` after changing the Windows GL driver.

The [instancing probe](../../user/tests/modules/gl_instances.rs) had
SHA-256 `63c6c81b77c9cbf9f15563ba9335064e1006faaede5eb96770189c62e75e5b46`.
It matched all 27 non-elevated Windows 10.0.26100.8457 x64 results.
The previous guest failed lookup of `glDrawArraysInstanced`.

* Four colored squares used the same six indices, a per-instance tint
  and a row shared by pairs of instances. The shader consumed vertex
  and instance IDs. Array and element calls used nonzero start offsets.
* Core and ARB entry points, VAO switching, pointer changes, an ordinary
  draw following instanced draws, invalid arguments, a mapped input and
  zero instances all matched. The final triangle checked all 4,096 pixels.
* The same run passed 8 depth, 89 shader, 42 framebuffer and 18 fixed
  checks. All five guest processes retired their mappings. All 36 host
  renderer tests passed, including failure recovery and equivalence
  between the shader interpreter and batched path.

See the [shared coverage checks](d3d11.md#shared-triangle-coverage),
[ARB_draw_instanced](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_draw_instanced.txt),
[ARB_instanced_arrays](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_instanced_arrays.txt),
[GLSL 1.30](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.1.30.pdf)
and [GLSL 1.40](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.1.40.pdf).

### Primitive restart and multiple draws

The expanded instancing probe had SHA-256
`9fe84cf1f1c6e70885fa3e5d0dff1c03a33f0bd909fc8ffaab931042cda51740`.
The reference tile guest matched all 45 results from non-elevated
Windows 10.0.26100.8457 x64 with a GeForce GTX 1650 SUPER and driver
32.0.16.1088. The earlier 37-check restart subset also passed on the
ordinary guest. All 37 host tests passed, including a fixed-function
comparison against two separately closed line loops.

* Restart markers included leading, consecutive and trailing breaks
  in byte, short and unsigned integer element buffers. The probe checked
  both triangles of a square, incomplete primitives and state across VAOs.
* The original expectation that restart left array draws unaffected
  failed on Windows. With first set to one and marker two, neither
  triangle covered the two sampled positions. Moving the marker to one
  left only the lower triangle. Comparing the marker to the fetched
  array index reproduced these results on the tested compatibility
  context. This is a driver observation, not a rule for every GL version.
* Multi-draw calls tested separate array starts, element buffer offsets,
  zero-count entries, empty batches, a negative draw count and an invalid
  index type. The range draw checked both halves independently and
  rejected a reversed range.

See [OpenGL 3.1 section 2.8](https://registry.khronos.org/OpenGL/specs/gl/glspec31.pdf)
for vertex arrays and drawing commands.

### Mapped vertex streaming

Build the updated programmable probe as above. Include `gl.exe` at the
root of the guest volume and capture its Windows stdout in ASCII. With
verbose boot logging enabled, run the following in WSL, substituting
the paths of the test ISO and the Windows result.

~~~sh
python3 -B scripts/verify_compositor.py target/gl31-check/stream.iso --gl-reference target/gl31-check/windows.txt
~~~

On non-elevated Windows 10.0.26100.8457 x64 the extended AMD64 probe
produced 58 successful results. The same PE on standard VGA in QEMU
stopped at `glMapBuffer` with status 253 on the previous provider.
The new software provider matched all 58 lines in order, exited with
status zero and retired its mappings. The probe checked mapping through
different bindings, explicit flush bounds, mapped draw rejection, copy
overlap and readback. It streamed a smaller quad through a staging
buffer, deleted the source before drawing and sampled interior and
exterior pixels. Replacing a mapped destination restored the original
quad on the next draw.

These checks cover selected commands from
[OpenGL 3.1 section 2.9](https://registry.khronos.org/OpenGL/specs/gl/glspec31.pdf#page=47).
They do not establish profile conformance or physical GPU execution.

### Vertex input checks

Use the [programmable probe](../../user/tests/modules/gl_shader.rs) with
the same build and comparison procedure as for mapped vertex streaming.
The non-elevated Windows 10.0.26100.8457 x64 run and DeadOS on QEMU
standard VGA used the identical AMD64 PE. The previous provider stopped
at `glGenVertexArrays` with status 253. With the new provider the two
runs matched all 89 results, including the 58 existing checks. The
fixed-function PE also matched all 18 saved Windows results. Both guest
processes exited with status zero and retired their mappings.

The programmable test switches between a full quad, a smaller quad and
one triangle. It reuses both buffer names while the previous vertex array
is inactive. Interior and exterior pixel checks distinguish old and new
stores. The test also checks default array restoration, rejected client
pointers, descriptor queries, constant shader inputs across array switches
and immediate-mode vertices. Unit tests cover the last disabled reference,
slot release, independent mapping and copies, and separate contexts.

#### Compatibility difference

A separate AMD64 comparison queried `GL_CURRENT_VERTEX_ATTRIB` before
setting any generic values. Windows returned the following values for
slots 0 through 3, respectively.

| Index | Windows reference | DeadOS |
|---|---|---|
| 0 | (0, 0, 0, 1) | `GL_INVALID_OPERATION` |
| 1 | (1, 0, 0, 1) | (0, 0, 0, 1) |
| 2 | (0, 0, 1, 1) | (0, 0, 0, 1) |
| 3 | (1, 1, 1, 1) | (0, 0, 0, 1) |

The comparison reported four differences. Slots 7 and 15 matched.
The Windows values are observations for this compatibility context.
DeadOS follows the generic defaults and position query rule in the
[OpenGL 3.0 specification](https://registry.khronos.org/OpenGL/specs/gl/glspec30.pdf#page=351).
The shared shader test uses slot 15 for its scale input. The array state
and lifetime rules follow [ARB_vertex_array_object](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_vertex_array_object.txt)
and the [clarification on deletion and inactive containers](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf#page=79).

### Separate vertex bindings

The [vertex array probe](../../user/tests/modules/gl_vertex.rs) covers
[ARB_vertex_attrib_binding](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_vertex_attrib_binding.txt),
[ARB_multi_bind](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_multi_bind.txt)
and the vertex array commands of
[ARB_direct_state_access](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_direct_state_access.txt).
The [OpenGL 4.6 compatibility specification](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf#page=421)
defines the format and binding state in section 10.3 and queries in
section 10.5. The probe resolves system-ABI functions through WGL with
native-width offsets and 32-bit strides.

Windows 10.0.26300.10251 AMD64 ran the x64 and WOW64 x86 executables
at medium integrity without elevation using Intel Iris Xe Graphics
32.0.101.7088. Before the change the x64 guest stopped at
`glCreateVertexArrays`. The updated runtimes ran the same PEs under
QEMU TCG with two virtual CPUs, 2 GiB RAM and fresh boot images.
Use `python -B scripts/verify_gl.py vertex --reuse-build --qemu $qemu`.
Add `--arch x86` for the 32-bit provider and `--virgl` for VirtIO VGA GL.

| PE | SHA-256 | VGA | VirGL |
| --- | --- | ---: | ---: |
| x64 | `984d531c0271d1ea0f883ac70b4205cff4a0270d6acf413000db3c0c6c117d9d` | 47/47 | 47/47 |
| x86 | `6cf526f4f73233fd198a8aebe9b5092af8925a1c7266329dec4db2b683ff5233` | 47/47 | 47/47 |

* Compare initialized and reserved names, named edits, attribute and
  binding queries, wide offsets, validation errors and state preservation.
  A multi-bind call with one negative offset updates the valid entries
  on either side. A null buffer list resets the strides to 16.
* Draw two indexed instances in each half of a 64 by 64 window. The
  lower half uses two fields in one binding at relative offsets 4 and
  12. Signed short pairs in another binding supply the instance colors.
  The upper half uses half-float positions and a packed 2:10:10:10
  mask with zero binding stride. Delete the buffers while the array is
  inactive, then draw from the retained stores.
* Compare all 4,096 RGB values on readback. The VGA verifier separately
  locates all pixels on the desktop. VirGL requires eight triangles in
  one submission, one device readback, a fenced direct presentation,
  no demotions and no failed transfers. Both modes check the window
  after the swap and require process cleanup. Vertex fetch and GLSL
  vertex execution still run on the CPU.

The [provider tests](../../user/softgl/src/arrays/vertex/tests.rs)
cover signed and unsigned packed fields, normalized BGRA, fixed 16.16,
half subnormals, unsigned 10F:11F:11F, offset overflow, binding
replacement, and inactive stores retained across context switches and
buffer name reuse. Mapped-source checks follow the selected binding.
All 177 renderer tests passed on x64 and i686.

The x64 [programmable probe](../../user/tests/modules/gl_shader.rs)
matched its 89 Windows results on VGA. The [indirect draw probe](#base-offsets-and-indirect-drawing)
matched all 48 on both architectures with 34 VirGL triangles per run.
Replaying the x64 instancing test on VGA reproduced the nine existing
[differences](#driver-specific-results) in transform feedback reflection
and compressed texture data and alignment. The other 123 results agreed.

#### Named array differences on Intel

A separate x64 executable with SHA-256
`bd1ec1714f2c992ee86937daa312c0dc3412441faedfc37382a7cb464e70d277`
ran on the same Windows system and the VGA guest. Ten of its 20
observations differed across three operations. These results are
outside the 47 common checks. DeadOS uses sections 10.3 and 10.5 of the
[compatibility specification](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf#page=453)
for these cases.

* Enabling an attribute on a generated, never-bound array name caused
  the Intel driver to initialize the array. DeadOS returned
  `GL_INVALID_OPERATION` and left the name reserved.
* With array A current, `glVertexArrayAttribIFormat` on array B set
  the integer flag in A on Intel. The named array retained its initial
  format, also observed after binding it. DeadOS updated B alone.
  The common draw test sets the integer format while B is current.
* After associating attribute 7 with binding 5, the Intel named
  `GL_VERTEX_BINDING_BUFFER` query reported an error. Querying
  `GL_VERTEX_ATTRIB_ARRAY_BUFFER_BINDING` on attribute 7 did not
  return the selected buffer. DeadOS returned the buffer name through
  both paths. The current binding query agreed on both systems.

### Framebuffer checks

Build [gl_framebuffer.rs](../../user/tests/modules/gl_framebuffer.rs)
using the [rendering check commands](#rendering-checks) in place of
`gl_fixed.rs`. Put the resulting AMD64 `gl.exe` at the root of a fresh
guest image with verbose boot logging. Use the same executable for the
Windows reference. With the paths from this run the WSL command is

~~~sh
python3 -B scripts/verify_compositor.py target/gl31-check/fbo/depth.iso --gl-reference target/gl31-check/fbo/windows.txt
~~~

The original provider stopped at `glGenFramebuffers` with status 253.
On non-elevated Windows 10.0.26100.8457 x64 and DeadOS under QEMU
standard VGA, the final executable produced 42 matching results. The
updated provider also matched the existing 89 programmable and 18
fixed-function reference lines. Each guest process exited with status
zero and retired its mappings.

The first shader draws a near red half-quad and a farther green quad
from distinct vertex arrays into a 32 by 16 RGBA texture with a 24-bit
depth attachment. Readback checks both colors, destination alpha and
depths near 0.25 and 0.75. Split bindings verify that the 64 by 64 window
remains blue. A second shader samples the texture into the window and
checks the upper and lower halves independently.

The probe covers missing and undefined attachments, rejected operations,
color masks, disabled color reads and writes, resizing, depth removal,
texture name reuse, inactive framebuffer lifetime and default binding
restoration. Separate renderer tests cover different attachment strides,
scissoring, destination alpha blending, depth-only targets and copies.
The reference is [OpenGL 3.0 chapter 4](https://registry.khronos.org/OpenGL/specs/gl/glspec30.pdf#page=296)
with the [Khronos extension header](https://raw.githubusercontent.com/KhronosGroup/OpenGL-Registry/main/api/GL/glext.h).
These checks exercise software rendering only.

### Packed depth-stencil textures

The [x64 WGL probe](../../user/tests/modules/gl_packed.rs) exercises
DEPTH24_STENCIL8 and DEPTH32F_STENCIL8 using the transfer layouts in
[EXT_packed_depth_stencil](https://registry.khronos.org/OpenGL/extensions/EXT/EXT_packed_depth_stencil.txt)
and [ARB_depth_buffer_float](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_depth_buffer_float.txt).
The two planes belong to a single image level. Framebuffer access
borrows each plane separately, so a clear of one component leaves the
other untouched. Renderer tests cover depth sampling, partial transfers,
copying both components, generated mips and retaining a deleted texture
on an unbound framebuffer while its name is reused.

On Windows 10.0.26300.10251 x64 at medium integrity, Intel Iris Xe
driver 32.0.101.7088 passed 16 checks. The second padded row with
depth 0x654321 returned 0x654322. The row test allows one unit of
24-bit depth error and requires the exact stencil byte. The probe
checks both attachment points, masked stencil and depth clears,
an invalid update and a rejected replacement, redefinition with
floating depth, combined clear, deletion and WGL teardown.
The standard VGA guest matched all 16 results, exited with status zero
and retired the process mappings.

Run `python -B scripts/verify_gl.py packed --reuse-build` after building.
The separate framebuffer probe has existing driver-sensitive expectations
including sRGB and stencil component types. Its Windows run on this
Intel driver failed those checks, so it supplied no reference here.

### Multisampled renderbuffers

The [x64 WGL probe](../../user/tests/modules/gl_multisample.rs)
attaches four-sample RGBA8 and DEPTH24_STENCIL8 renderbuffers. A near
red rectangle ends halfway through a pixel. A far blue rectangle then
fills the uncovered samples. Resolving to ordinary RGBA8 must leave
red and blue interiors and a half-red, half-blue edge. Complementary
coverage masks repeat the split with green and blue. Disabling
multisampling must let a zero coverage setting draw a solid rectangle.

The probe checks the default enable, object and framebuffer sample
counts, mismatched attachments, clearing an incomplete framebuffer,
invalid allocation without loss of storage, direct read rejection,
scaled resolve rejection, deletion and context teardown. Renderer tests
also check per-sample stencil, occlusion counts, matching sample copies,
replication and alpha coverage. See [OpenGL 3.0 chapter 4](https://registry.khronos.org/OpenGL/specs/gl/glspec30.pdf)
and [EXT_framebuffer_multisample](https://registry.khronos.org/OpenGL/extensions/EXT/EXT_framebuffer_multisample.txt).

Windows 10.0.26300.10251 x64 at medium integrity on Intel Iris Xe
32.0.101.7088 and the diskless standard VGA guest passed the same 22
checks. The overflow check has version-specific expectations. The Intel
OpenGL 4.6 context returned INVALID_OPERATION above the supported count
for RGBA8, consistent with [section 9.2.4](https://registry.khronos.org/OpenGL/specs/gl/glspec46.core.pdf).
The guest follows OpenGL 3.0 section 4.4.2 and returns INVALID_VALUE
above MAX_SAMPLES. Both retained the original allocation. Guest shading
and resolves ran on the CPU.

Run `python -B scripts/verify_gl.py multisample --reuse-build` after building.

### Context creation and sharing

The [context probe](../../user/tests/modules/gl_context.rs) uses the
Windows SDK 10.0.22000.0 wingdi.h and gl.h declarations and the Khronos
[context](https://registry.khronos.org/OpenGL/extensions/ARB/WGL_ARB_create_context.txt),
[pixel format](https://registry.khronos.org/OpenGL/extensions/ARB/WGL_ARB_pixel_format.txt),
[ARB extension string](https://registry.khronos.org/OpenGL/extensions/ARB/WGL_ARB_extensions_string.txt)
and [EXT extension string](https://registry.khronos.org/OpenGL/extensions/EXT/WGL_EXT_extensions_string.txt)
specifications. Chapter 5 of the
[OpenGL 4.6 compatibility specification](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf#page=78)
describes which objects can be shared and when their stores can be
reclaimed. Legacy sharing uses
[wglShareLists](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-wglsharelists).
[glGenLists](https://learn.microsoft.com/en-us/windows/win32/opengl/glgenlists)
creates empty display lists. Both Windows probes reported a valid list
immediately after generation.

Windows 10.0.26300.10251 AMD64, medium integrity, Intel Iris Xe
32.0.101.7088, reported OpenGL 4.6 in native x64 and WoW64 x86 processes.
A five-check x86 probe initially failed both WGL procedure lookups in
the guest. After the change all five matched. The full test compares
individual results from identical binaries, cached by PE and Windows
build. The version check expects 3.0 and 4.0 requests to succeed on
the Windows driver and fail on the experimental 2.1 provider. Other
checks cover undefined versions, an invalid profile, forward-compatible
legacy requests, a bad attribute, invalid handles, main layer creation
and a failed creation preserving the current binding. Attribute errors
on this Intel driver included the 0xc007 prefix. The test compares the
low 16 bits for those errors. Invalid context and DC handles during
creation returned 6.

Both Windows processes accepted wglShareLists when the two handles were
identical. For distinct members of an existing group, the Intel driver
accepted a repeated join while the namespace was empty and returned
0xc00710dd with a generated texture or display list present. The test
checks this driver observation separately from the documented requirement
for an empty destination. Rejection must preserve the group's objects.

The [format checks](../../user/tests/modules/gl_context/formats.rs)
compare integer and float attributes against each device's own GDI
descriptor. They check count-only queries, untouched output slots,
choice limits, exact and minimum requirements, repeated attributes,
failure codes and setting a chosen format on a new window. Intel
reported 111 formats. DeadOS exposed one in this run. The driver took the last
occurrence of a repeated criterion across integer and float lists.
For a floating depth requirement of 222 bits it selected a 16-bit
format on both architectures. Requirements of 33, 48, 64 and 82
returned zero matches. The focused check uses 33. DeadOS enforces
the specified minimum and does not reproduce the 222-bit anomaly.

A worker makes the sibling current, deletes a shared list and exits.
The original thread retains its own context and observes the deletion.
Other checks distinguish vertex arrays and framebuffers from shared
names, verify bound storage after buffer deletion and check that a
new texture using a deleted name cannot replace an existing binding.
The first context draws red. After deletion of both original contexts
a surviving member executes a shared list and draws green. The probe
checks all 4,096 RGB values and samples both halves through GDI after
presentation. [Renderer tests](../../user/softgl/src/tests/sharing.rs)
also exercise mapped storage, inactive arrays, deleted framebuffer
attachments, retained sampler bindings and current program deletion.

With two initialized contexts the first transfer originally released
only one of two private texture-zero registrations. A regression test
observed the second handle still consuming a device slot after the
switch. The destination now drops its old registration when it takes
the group's cache. Both handles are released before a new upload.
All 148 renderer tests passed on each architecture.

The x86 guest initially matched 68 of the final 69 checks. It accepted
a repeated join because the destination was already in the group. After
checking the current owner's object tables, all 69 matched on each of
x86 and x64 with standard VGA and VirtIO-VGA GL. The context probe PE
SHA-256 values were
`ca56107fd6bcd7a0c637101d2d5fd616d089827ee048470aa9c8b7724d40e271`
for x86 and
`756552d8671760f37a033d6608dbad0dcbf7050a1aa0d8d3f0201f30331c3326`
for x64.

Both VirGL runs recorded two uploads, four triangles in two submissions,
one promotion, one readback and one fenced direct presentation to the
64 by 64 window. The x86 device handled the first clear. On x64 the
first triangle promoted the surface after the clear. Neither run
demoted the surface or reported device failure. The separate fence
and sampler probes matched 40 and 70 cached Windows results on VirGL
on each architecture, including the independent-context fence checks.
The x86 reruns preceded the final repeated-join change. Neither probe
calls wglShareLists. The evidence covers
this virtual device and the tested draws only. The provider reported
an experimental 2.1 subset and one generic window format at the time.

To reproduce the comparisons, use an up-to-date build and run these
commands for x64 and x86. The VirGL run requires a local QEMU with
the accelerated display backend.

```powershell
python scripts/verify_gl.py context --reuse-build --arch x64
python scripts/verify_gl.py context sync sampler --reuse-build --arch x64 --virgl --qemu $qemu
```

### Window depth and stencil

The [window probe](../../user/tests/modules/gl_window.rs) asks
[ChoosePixelFormat](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-choosepixelformat)
for double buffering, RGB, 24 depth bits and eight stencil bits.
It checks the actual [descriptor](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-describepixelformat),
sets the [window format](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-setpixelformat)
and compares GL bit counts with the
[WGL_ARB_pixel_format](https://registry.khronos.org/OpenGL/extensions/ARB/WGL_ARB_pixel_format.txt)
attributes. The chooser requests two distinct matches with at least
24 depth bits, then one with an additional eight stencil bits.
The application checks the output guard after each request.

The second window has a depth buffer without stencil.
[wglMakeCurrent](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-wglmakecurrent)
requires a matching pixel format. On both Windows architectures
switching the original context to this window failed with error
2000, leaving the thread without a current context or DC. Switching
in the other direction also failed. Rebinding the original pair
succeeded. Format indices and the set of available formats are
device-specific.

The provider uses the [retained frame path](d3d11.md#retained-frame-presentation-on-virgl)
for packed windows. The separate display-list transport can only
represent float depth. Software stores window color and depth from
the top row down and stencil from the bottom row up. Transfers pack
depth into the high 24 bits and stencil into the low byte, matching
[UNSIGNED_INT_24_8](https://registry.khronos.org/OpenGL/extensions/EXT/EXT_packed_depth_stencil.txt).
A single read updates both planes. The tests cover these steps.

1. Clear depth to 0.75 and stencil to 0x35. The expected packed word
   is 0xbfffff35. Draw red and green strips with opposite winding
   and different references. A third strip fails LESS and inverts
   just the high stencil nibble. The two halves must read back
   0x40000055 and 0x800000c5.
2. [Clear](https://registry.khronos.org/OpenGL-Refpages/gl2.1/xhtml/glClear.xml)
   the low nibble to 14 in a 45 by 19 scissor at (7, 11).
   Check all 4,096 words including untouched pixels.
3. Clear stencil to 0x3e. Disable color writes and depth testing,
   then increment stencil within the scissor. Read stencil bytes
   and packed words. Clear depth alone, then stencil alone. Each
   read checks preservation of the other component.
4. Check both RGB strips, present and sample the two halves through
   GDI before testing the second window and releasing the contexts.

In an earlier Windows experiment the increment immediately followed
the masked clear. Intel returned inconsistent values across byte
and packed reads. Adding glFinish did not establish the expected
result. The comparison separates the two operations with a full
stencil clear. A [renderer test](../../user/softgl/src/framebuffer/tests.rs)
checks the combined sequence and vertical flips to and from a packed
renderbuffer. This test is independent of the Windows comparison.

Windows 10.0.26300.10251 AMD64 at medium integrity with Intel Iris Xe
32.0.101.7088 passed all 29 checks on both architectures. With the
original provider an earlier 20-check x64 VGA probe failed 12 checks
including the format descriptor and the first packed read. The
displayed RGB strips still passed.

| Probe | PE SHA-256 |
| --- | --- |
| x64 | `779e6de94c4363f72af2478d60c7b058432586674d3d931604bcd692ce75eaa9` |
| x86 under WOW64 | `e1dadcd02525e569f1fdbebe0bf0c6eb4f6a7399fdcb3a0eaec10039125b5121` |

The x64 and x86 guests matched all 29 results on VGA and VirGL.
Both VGA desktops matched all 4,096 displayed pixels. All four
guests completed process cleanup. Each VirGL run reported a single
promotion, six submits, 14 triangles, two full stencil clears, seven
reads and a fenced direct present. The four strips, two odd D24
clears and one masked clear each used two triangles. There were no
demotions or transport failures. QEMU on Windows loaded libvirglrenderer
and Intel igxelpicd64.dll 32.0.101.7088. This checks device readback
and presentation fences. Independent SDL scanout and native hardware
remain untested.

The [host checks](../../user/softgl/src/tests/device.rs) verify the
packed upload, surface lifetime and failures during allocation, upload
and readback. The initial failed read still invoked the read callback
with stale CPU contents. Reads and framebuffer blits now report
INVALID_OPERATION on a failed transfer before copying to the requested
destination. This is a DeadOS error policy. All 191 renderer tests
passed on x64 and i686.

With the same runtimes, the VirGL context and texture probes matched
69 and 76 Windows results per architecture. The VGA packed texture
probe matched all 19. After moving the D24 clear rule into the shared
[frame recorder](../../user/softgl/src/frame.rs), both VirGL guests
again matched all 321 [D3D12 checks](d3d12.md#packed-depth-and-stencil)
with the same device counts.

Reproduce the two paths with an up-to-date build and a local QEMU
that supports VirGL. Repeat with `--arch x86` for the 32-bit process.

```powershell
python scripts/verify_gl.py window --reuse-build --arch x64
python scripts/verify_gl.py window --reuse-build --arch x64 --virgl --qemu $qemu
```

### Shader resource bindings

The [fragment product checks](d3d11.md#fragment-color-products)
extend this probe with a window and an offscreen renderbuffer.
[Two-texture draws](d3d11.md#two-texture-draws) add a pair of sampler
bindings and independently varying UVs. The [independent sampler
checks](d3d11.md#independent-samplers) change filtering and wrapping
on one unit at a time.

[GLSL 4.20](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.4.20.pdf)
sections 4.3.7, 4.4.3 and 4.4.4 and
[ARB_shading_language_420pack](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_shading_language_420pack.txt)
describe instance names and initial buffer and sampler assignments.
[OpenGL 4.6](https://registry.khronos.org/OpenGL/specs/gl/glspec46.core.pdf)
sections 7.3, 7.6 and 7.14 cover linking, program updates and queries.
An array with an explicit binding starts at the given slot and increments
once per element. A successful relink restores the initial assignments.

The original [probe](../../user/tests/modules/gl_bindings.rs) used GLSL 4.20 and
3.30 with the extension. It checks block and member names, shared member
indices, sampler arrays, current and named updates, relinking, bounded
reads, integer conversions, matrix transposition, error handling and
object release. On the Windows driver, one explicit sampler binding
supplied the initial unit for both stages. A block with a binding omitted
in one stage linked with an explicit zero in the other stage and failed
with an explicit three. The linker follows those observations.

The first strip uses the shader bindings. The second changes the
transform buffer, one element of a block array and the sampler array.
The program is deleted before the probe checks all 4,096 RGB values
against the red and green halves. It also checks both halves through
GDI after the swap.

Windows 10.0.26300.10251 AMD64 ran the probes at medium integrity on
Intel Iris Xe 32.0.101.7088, with x86 under WOW64. The x64 VirGL guest
initially failed both shader compilations and the link. After the change
each guest matched all 52 individual results from the same executable
on Windows. The guest harness also verified process cleanup.

| Probe | SHA-256 | Standard VGA | VirtIO-VGA GL |
| --- | --- | --- | --- |
| x64 | `d01e6c96fce24de1f454ef058110158f2e610eacf6634238810816dbd6206f0e` | 52/52 | 52/52 |
| x86 | `b1e1f60cfd2894dadf0864af7eae026e3d661ddc935addec69e292c4c4623f75` | 52/52 | 52/52 |

Both VGA screen captures matched every pixel. Each VirGL run reported
four triangles and two textures in one submission, one promotion, one
read, one direct presentation and no demotion or failure. QEMU loaded
libvirglrenderer-1.dll and igxelpicd64.dll 32.0.101.7088. These checks
establish guest device submission. Physical GPU utilization and host
window pixels were not measured. The images contained the expected
probe, runtime and kernel.

Separate diagnostic executables ran unchanged on Windows and the VirGL
guest for each architecture. Eleven of 60 diagnostic flags differed on
both architectures. The flags include complementary observations of
three behaviors outside the 52-check comparison.

| Input | Intel Windows ICD | DeadOS |
| --- | --- | --- |
| Block name `Paint[2]` for two elements | Returned an index other than `GL_INVALID_INDEX` | Returned `GL_INVALID_INDEX` |
| Named sampler update to -1 | The unit changed without the expected `GL_INVALID_VALUE` | `GL_INVALID_VALUE`, old unit retained |
| `glGetnUniformiv` for one scalar with a byte limit of 0 or 3 | Wrote the scalar without error | `GL_INVALID_OPERATION`, storage untouched |

The read used an allocation of two integers for both limits. DeadOS
keeps the range and capacity checks. The diagnostic did not determine
the exact out-of-range index or the value stored after the negative
update. The [renderer tests](../../user/softgl/src/tests/shader/bindings.rs)
also cover shared shaders in different programs, the last legal slots,
atomic rejection of a bad sampler array update, dynamic block selection
and buffer deletion. All 205 SoftGL tests passed on x64 and x86.
The existing location and rectangular matrix probes matched 39 and 49
Windows results respectively on each VirGL guest.

The [expanded probe](#explicit-uniform-locations) retains these 52 checks
and adds a separate draw using numbered uniforms.

### Explicit uniform locations

[GLSL 4.30](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.4.30.pdf)
section 4.4.3 defines location assignment for default-block uniforms.
The [ARB extension](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_explicit_uniform_location.txt)
also describes inactive uniforms in issues 4 and 8. Both stages share
the same space. Each matrix takes one location and an array reserves
its entire range, including unused elements. Assigning the same location
to different names fails even if one of them is inactive.

The [additional checks](../../user/tests/modules/gl_uniform_locations.rs)
run within the [bindings probe](../../user/tests/modules/gl_bindings.rs).
They set two matrices at locations 23 and 24 and two colors at 68 and
69. The matrix at 24 ends immediately before a shared vector at 25.
The automatic scalar must avoid all reserved locations. Updating the
second program leaves the first program current. The probe draws a
blue strip using the second program, checks all 4,096 pixels, restores
the first program and checks the original textured strips. It also
checks link errors, a missing location, relink initialization and a
GLSL 3.30 vertex shader using the extension with a 4.30 fragment shader.

Windows 10.0.26300.10251 AMD64, medium integrity, Intel Iris Xe
32.0.101.7088 passed the expanded 73 checks on x64 and x86 under WOW64.
The x64 guest before this change failed the limit query and both the
core and extension shader tests.

| Probe | SHA-256 |
| --- | --- |
| x64 | `b931d590a6ec909997e3487bb26ef5a53806355fd6a0adb9ba3cc5c0d5aae6d9` |
| x86 | `1a390feffe77e6c14f500c5ca8c5e63f1bec990621e9919b53ad1d600346a631` |

After the change, each executable matched all 73 Windows results on
standard VGA and VirGL, including the original binding checks. The guest
harness verified process cleanup and all 4,096 displayed pixels on VGA.
Each VirGL run reported two submissions, six triangles, two reads, two
textures, one promotion, one direct presentation and no demotion or
failure. QEMU loaded libvirglrenderer-1.dll and igxelpicd64.dll
32.0.101.7088. These results cover the guest device path. They do
not measure physical GPU utilization or host window pixels.

A separate diagnostic used the same executable on Windows and VirGL
for each architecture. Of the 79 signals emitted on Windows, eight
differed on x64 and seven on x86. Two additional sampler checks ran
only on DeadOS because the Intel compiler rejected the shader. The
differences arose in three cases.

- The Intel driver rejected a sampler array combining `location=10`
  with `binding=3`. The x64 compiler log explicitly identified this
  combination. DeadOS accepts the combination, using sections 4.4.3
  and 4.4.6 of GLSL 4.30 for the two assignments. The locations are
  10 and 11 and the initial units are 3 and 4.
- The Intel driver linked a block qualified with `location`. DeadOS
  rejects the declaration. Uniform locations apply to default-block
  variables in this implementation.
- Assigning the second element of an explicitly located inactive array
  produced `GL_INVALID_OPERATION` on both Windows architectures.
  Assigning the first gave that error on x64 only. The x86 diagnostic
  did not identify an alternate error. DeadOS ignores both writes as
  described in the ARB extension.

The [renderer tests](../../user/softgl/src/tests/shader/locations.rs)
check the last legal matrix array, automatic placement around reserved
ranges, shared values, exhausted locations, failed links and reads and
writes to unused slots. All 208 tests passed on x64 and x86. Both
VirGL guests again matched all 39 shader location and 49 rectangular
matrix results. The images contained the expected probes, runtime and
kernel.

Use `python scripts/verify_gl.py bindings --arch x64` or select x86.
Add `--virgl` to check device submissions.

### Explicit shader locations

The [GLSL 3.30 specification](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.3.30.pdf)
defines input and output layout qualifiers in sections 4.3.8.1 and
4.3.8.2. The
[ARB extension](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_explicit_attrib_location.txt)
also permits explicit locations in earlier shaders. The
[OpenGL 3.3 specification](https://registry.khronos.org/OpenGL/specs/gl/glspec33.core.pdf)
describes linking and attribute queries in section 2.11.3 and
fragment color assignment in section 3.9.2. A source location takes
precedence over a binding for the same name. The API binding stays
with the program for later links. A vertex matrix occupies one generic
location per column. Array elements occupy adjacent ranges.

The [probe](../../user/tests/modules/gl_locations.rs) requests the
ordinary WGL context. It compiles a GLSL 3.30 core shader pair and
another pair using GLSL 1.50 with the extension required. It checks
location overrides, automatic assignment, active array names and sizes,
matrix and vector element locations, relinking and deletion of the
current program. A pair of overlapping fragment outputs must fail
compilation or linking. The compiler accepts a single blend source
and rejects a secondary output index.

The framebuffer routes the second and third output slots to the second
and first attachments, respectively. It reads a different color from
each. This draw uses software. The window uses two matrices and two
colors per vertex to paint the left half red and the right half green.
The probe reads all 4,096 pixels and checks the front through GDI.

On Windows 10.0.26300.10251 AMD64, medium integrity, Intel Iris Xe
32.0.101.7088, both x64 and x86 under WOW64 passed all 35 checks.
The initial test expected -1 for a numeric subscript on a non-array
variable. The Windows ICD instead returned the unindexed
location, even for `pos[30]`. The revised test distinguishes this
observation from out-of-range indices on actual arrays, which returned
-1. The behavior of other drivers for non-array subscripts is unverified.

| Probe | SHA-256 |
| --- | --- |
| x64 | `3f7e245c46b961d6b6a8d181c6d16895d584eee10b3f590d3c1494785ec49015` |
| x86 | `78b959b4f77c24132962ad77c60ad77441c89043ba5c98f38023d6bfaebbd41c` |

Before the change both stages and the link failed on the x64 VirGL
guest. Both updated guests matched all 35 Windows results on VirGL.
Each reported four window triangles in one submission, one promotion,
one read and one direct presentation. The [multiple-output checks](#multiple-output-device-draws)
below also accelerate the framebuffer strip. Both standard VGA guests matched
all 35 results and every displayed pixel of the 64 by 64 window.
The VirGL QEMU processes loaded
libvirglrenderer-1.dll and igxelpicd64.dll 32.0.101.7088. These checks
cover guest readback and device commands. Physical GPU utilization
and SDL output were not measured.

The [renderer tests](../../user/softgl/src/tests/shader/locations.rs)
check the last legal matrix array, automatic bindings, overflow, shader
syntax, disabled extensions, register isolation and retention of an active
executable after a failed link. The existing hexadecimal conditional
test caught a mismatch between the tokenizer and expression parser.
After sharing the integer parser with layout qualifiers both x64 and
x86 passed all 197 SoftGL tests. The unchanged x86 [matrix probe](#rectangular-matrices)
also matched 49 Windows results on VirGL. The x64 GLSL 1.10 probe
matched 89 on standard VGA. Separate checks confirmed the guest
images contained the expected executable, runtime and kernel.

Use `python scripts/verify_gl.py locations --arch x64` or select
`--arch x86`. Add `--virgl` for the device comparison. The compiler
supports selected GLSL 3.30 constructs. The WGL context and version
strings still report the experimental OpenGL 2.1 and GLSL 1.20 subsets.

### Rectangular matrices

The [matrix probe](../../user/tests/modules/gl_matrices.rs) covers all
six additional matrix setters in [OpenGL 2.1](https://registry.khronos.org/OpenGL/specs/gl/glspec21.pdf).
The [Khronos declarations](https://raw.githubusercontent.com/KhronosGroup/OpenGL-Registry/main/api/GL/glext.h)
supply the signatures and reflected type values. The
[GLSL 1.20 specification](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.1.20.pdf)
defines column-first dimensions, constructors, indexing, products and
matrix built-ins. Sections 7.6.2.2 and 7.14 of the
[OpenGL 4.6 compatibility specification](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf)
cover std140 storage and bounded uniform retrieval.

Windows 10.0.26300.10251 AMD64 ran the x86 probe under WOW64 and the
x64 probe natively at medium integrity on Intel Iris Xe Graphics
32.0.101.7088. The comparison uses the same executable for each
architecture on Windows and DeadOS. Each executable creates two
windows in succession.

1. The first draws four triangles with a three-column, two-row matrix. Two uploads use
   opposite storage orders and opposite translations. A framebuffer
   read checks all 4,096 RGB values against the red and green halves.
   The probe checks both colors through GDI after presentation.
2. The second uses a matrix vertex attribute and exercises all six
   rectangular uniform types in the fragment shader. Checks include
   reflection, array locations, initial values, transposed upload,
   updates to one element, wrong shapes and counts, guarded readback
   with the program unbound, a short byte limit, pending deletion and
   final release. Pixel checks cover matrix products, transpose,
   component multiplication, outer products, conversion and derivatives.

The first renderer run failed the three positive tests for rectangular
arithmetic, uniform arrays and std140 layout. An additional derivative
test returned four zeros for a pair of matrix products and a varying
matrix. An x86 guest reproduced this as the only mismatch in the
36-check version of the probe. After the interpreter began carrying
gradients through both operands of each product, the same executable
matched all 36 results. Its SHA-256 was
`9a5538e288381c68f4901acb0158147dcb05dde1ef2dd4068a09845167243654`.

The [renderer checks](../../user/softgl/src/tests/shader/matrices.rs)
also exercise overlapping and out-of-range attribute bindings, invalid
shader dimensions, non-square std140 array strides and the stored
values at those offsets. A separate draw compares the batched fragment
path with the interpreter. All 160 renderer tests passed on each
architecture.

| Architecture | Final probe SHA-256 | Standard VGA | VirtIO-VGA GL |
| --- | --- | --- | --- |
| x86 | `1998078712f82817ce091aa2572bbe4faafc1e8c044358554e25a3231552061f` | 49/49 | 49/49 |
| x64 | `46c65fe9efb20871adff663a9c54e4a7152742d7f173947bf45443108b858d20` | 49/49 | 49/49 |

For the first window the VirGL verifier requires a single submission
of four triangles, one promotion, one readback and a fenced direct
present. Neither run uploaded a texture, demoted the first window or
reported a device failure. The matrix transform itself runs on the CPU.
The virtual device rasterizes the transformed triangles and presents
the result. The second window uses software fragment execution.
The older shader probe matched all 89 Windows results on standard VGA
on each architecture.

To reproduce, use an up-to-date build and run these commands with
`--arch x86` and `--arch x64`.

```powershell
python scripts/verify_gl.py matrices shader --reuse-build --arch x64
python scripts/verify_gl.py matrices --reuse-build --arch x64 --virgl --qemu $qemu
```

### Immutable textures and display lists

The [2D texture probe](../../user/tests/modules/gl_textures.rs) exercises
[ARB_texture_storage](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_texture_storage.txt),
[ARB_texture_storage_multisample](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_texture_storage_multisample.txt),
[ARB_direct_state_access](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_direct_state_access.txt),
[ARB_multi_bind](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_multi_bind.txt)
and [ARB_get_texture_sub_image](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_get_texture_sub_image.txt).
Sections 8.11, 8.14.3 and 8.19 of the
[OpenGL 4.6 specification](https://registry.khronos.org/OpenGL/specs/gl/glspec46.core.pdf)
define the block bounds, effective mip range and storage rules.

The reference ran at medium integrity without elevation on Windows
10.0.26300.10251 AMD64, natively and under WOW64. The display driver
was Intel Iris Xe Graphics 32.0.101.7088. Each guest used the same PE
as its Windows reference. The first x64 VGA run of the 51-check probe
stopped at the missing `glCreateTextures`. Both architectures then
matched all 51 checks on VGA and VirGL. The extended probe adds
integer border colors, compressed subregion reads, a short destination
and an unaligned source.

The final probes used these PE SHA-256 values.

| Probe | Architecture | SHA-256 |
| --- | --- | --- |
| textures | x86 | `4ac6a60a148ef9a196ec7005932b7a1073c2e6e1d0f543e4d0b4335b6afda992` |
| textures | x64 | `6785463cd87c95a5a14cc7fcf733117bd625032ad4acf5cffd8cd9372056b66b` |
| lists | x86 | `84536c80c0de89e7649fdbc3f9dd2088cb0d0adf3100af91cdb0af1328c45240` |
| lists | x64 | `64175df43fb17b0a6c6c6d84de8875f2cfec532da751a530c15d097a954871dd` |

The texture checks cover reserved and live names, replacing mutable
storage, rollback, rejected redefinition, parameter queries, a two-level
8 by 4 chain, mip generation, strided subregion reads, packed depth and
stencil through a pixel buffer, BC1 blocks and decoding, multisample
storage, clearing an attached mip, copying it by name, and individual
errors in a multi-bind. A red quad precedes a named subimage update.
A second quad samples the green replacement. The probe checks all 4,096
readback pixels, both front colors, unbinding and destruction.

The extended texture probe matched 55 checks on each architecture on
VGA and VirGL. Both VGA screenshots matched every RGB pixel. Both
VirGL runs required one promotion, two texture uploads, four triangles
in one submission, one read and one direct presentation. Neither
reported a demotion or failure. Texture transfers still use CPU memory.

The [display-list probe](../../user/tests/modules/gl_lists.rs) draws a
lit textured quad twice during window paints. A named edit changes the
right half from red to green between paints. A third draw reads every
pixel back. Before enabling the list transport on x86, the earlier
plain-DC version got matching colors on VirGL through the retained
frame path, with no geometry reuse. On x64 the plain-DC version reused
the geometry but could only submit a buffered draw. The final test
uses `WM_PAINT` and `EndPaint` to exercise direct publication.

Both architectures matched the 14 display-list checks on VGA and
VirGL. The VGA screen capture matched every pixel. Each VirGL run
reported fenced six-vertex scanout and a separate fenced color and
depth draw. It assembled the geometry once and reused it twice,
skipping twelve vertices. The probe checks the two front colors with
GDI. There was no independent capture of the SDL scanout. The Windows
QEMU process loaded libvirglrenderer-1.dll and igxelpicd64.dll. Its
Windows 3D engine counter advanced during both texture runs. These
observations cover the virtual graphics device and host process.
Native Intel execution in DeadOS remains unverified.

The unchanged x86 VirGL probes matched another 341 Windows checks.
These covered sync (40), samplers (70), shared contexts (69), pixel
buffers (62), persistent storage (52) and indirect draws (48). On
both architectures the list transport now leaves the initial clear
on the CPU until the first eligible draw promotes the surface. The
sync run had three device clears. The other five had none. All six
processes retired their mappings without device failure or demotion.

Several exploratory x64 Intel results differed from the specification.

- A named `GL_TEXTURE_TARGET` query on both supported targets returned
  `GL_INVALID_ENUM`. DeadOS reports the effective target.
- An expanded two-texel BC1 crop across a block boundary returned
  unexpected data without an error. The common checks read the full
  decoded level and a single aligned compressed block. The renderer
  tests check the two decoded boundary texels separately.
- A compressed read starting one texel into a block with an eight-byte
  destination returned `GL_INVALID_OPERATION`. The common check
  requires rejection and intact destination bytes. The renderer tests
  require the specified `GL_INVALID_VALUE` for unaligned offsets.

The [renderer tests](../../user/softgl/src/tests/texture.rs) also check
invalid level counts and formats, effective mip clamping, immutable
multisample updates, block pitch and partial final levels. The
[share-group test](../../user/softgl/src/tests/sharing.rs) reuses a
deleted name while another context still binds its previous generation.
All 170 renderer tests passed on each architecture.

Run both commands with an up-to-date build and repeat with `--arch x86`.

```powershell
python -B scripts/verify_gl.py textures lists --reuse-build --arch x64 --qemu $qemu
python -B scripts/verify_gl.py textures lists --reuse-build --arch x64 --virgl --qemu $qemu
```

### Pixel buffer transfers

The [pixel transfer probe](../../user/tests/modules/gl_pixels.rs) uses
the [Windows pixel store API](https://learn.microsoft.com/en-us/windows/win32/opengl/glpixelstorei),
[glGetTexImage](https://learn.microsoft.com/en-us/windows/win32/opengl/glgetteximage),
[ARB_pixel_buffer_object](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_pixel_buffer_object.txt)
and [ARB_vertex_buffer_object](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_vertex_buffer_object.txt).
Sections 8.4, 8.11.4 and 18.2 of the
[OpenGL 4.6 compatibility specification](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf)
cover layout and bounded reads. Table 8.26 specifies how legacy texture
components appear on retrieval.

The reference ran at medium integrity on Windows 10.0.26300.10251
AMD64, with x86 under WOW64 and native x64. The Intel Iris Xe Graphics
driver was 32.0.101.7088. An initial nine-check x86 probe failed in
DeadOS on default bindings, changed bindings and unpack row length.
The same executable matched all nine checks after the change.

The full probe covers separate pack and unpack bindings, ARB buffer
entry points, offset zero, skipped rows and pixels, exact final-byte
limits, saved padding, mapped stores, failed updates, deletion and
unbinding. It checks channel order, legacy color levels, packed depth
and stencil, scalar byte swapping, BC1 block updates and expanded
texels. It draws two halves of a 64 by 64 window from successive
versions of a texture, reads the frame into a padded buffer, maps and
checks every RGB value and padding byte, then verifies both presented
colors through GDI. The unchanged Windows references used these PE
SHA-256 values.

| Architecture | SHA-256 | Standard VGA | VirtIO-VGA GL |
| --- | --- | --- | --- |
| x86 | `12cbda10d8f8cd83e536e4252a1f12c4b085297bc31a0b7272ca9ba78f1453cd` | 62/62 | 62/62 |
| x64 | `eae71a677e9c2d5eb30f1e89751c6c31a169ca0fab030158385bfd432e330102` | 62/62 | 62/62 |

The VirGL recorder retains the first texture until the draw completes.
Both runs uploaded two textures and submitted four triangles together
at readback. The verifier initially expected two submissions. It now
requires one submission with both uploads, one promotion, one readback,
one direct present, no demotions and no device failure. The first
clear reached the device on x86. On x64 the first draw promoted the
already cleared surface. This exercises accelerated drawing and
presentation on the virtual device. Transfers through the pixel
buffers still use synchronous CPU access.

There were driver-specific differences outside the common comparison.

- On both Windows architectures the driver exposed `glGetnTexImageARB`
  and returned a null address for `glGetnTexImage`. For one RGBA texel
  the ARB spelling returned no error with byte limits of 3 and -1.
  The core bounded framebuffer and compressed reads did report the
  expected errors. DeadOS checks both spellings against the same
  explicit limit, even for an undefined level.
- In exploratory x64 tests the driver rejected a strided 2D upload
  with nonzero unpack image height and skipped images. It also ignored
  byte swapping on packed 24:8 buffer transfers and placed a compressed
  block at byte zero when given pack offset four. The shared probe
  resets the image parameters before the upload, checks byte swapping
  on client depth data and uses an eight-byte BC1 offset. These
  observations are specific to the tested driver.

A separate host harness called the pixel entry points with a local
context and surface. The undefined-level case initially returned no
error for a negative limit. With the fix, three checks passed on x86
and x64 for empty levels, bounded strided output with guard bytes and
packed byte swaps with nonzero 3D unpack settings. The existing packed
depth-stencil probe matched 16 Windows results on standard VGA on each
architecture. All 153 renderer tests passed on each, including checked
row arithmetic and shared buffer lifetime.

To reproduce the comparisons, run these commands with an up-to-date
build for each of x86 and x64. The accelerated run uses a local QEMU
with VirGL support.

```powershell
python scripts/verify_gl.py pixels packed --reuse-build --arch x64
python scripts/verify_gl.py pixels --reuse-build --arch x64 --virgl --qemu $qemu
```

### Indexed extension discovery

[OpenGL 3.1 section 6.1.5](https://registry.khronos.org/OpenGL/specs/gl/glspec31.pdf#page=240)
defines indexed extension discovery. The [state queries](../../user/softgl/src/state.rs)
return the number of GL extension names and expose each one through
`glGetStringi` on a current WGL context. This leaves the reported version
and extension set unchanged. The [context probe](../../user/tests/modules/gl_context.rs)
checks each indexed name against the compatibility string, the first index
past the end and an invalid name. The provider tests also cover the largest
unsigned index and a query between Begin and End.

On 2026-12-26 each of the x64 and x86 context guests matched 72 checks
from the corresponding executable on Windows 10.0.26300.10251 AMD64 at
medium integrity with Intel Iris Xe Graphics 32.0.101.7088. Each VirGL
report included one direct presentation and two texture uploads. The
verifier checked process cleanup. The probe SHA-256 digests were
`4a807336683b116054d67746feccd990e141a13effbfdc8eec869b3fc69f4966`
for x64 and `0ee0adb177514de0236e645a31c6c9e5894c9917651e80ae4524c56151ed1921`
for x86.

### OpenGL compute dispatch

The [WGL provider](../../user/win32/src/graphics_api/programmable.rs)
resolves the direct and indirect dispatch calls with the
[Khronos signatures](https://registry.khronos.org/OpenGL/api/GL/glcorearb.h).
The reference contracts are [OpenGL 4.6 sections 7 and 19](https://registry.khronos.org/OpenGL/specs/gl/glspec46.core.pdf),
[GLSL 4.30](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.4.30.pdf)
and [ARB_shader_storage_buffer_object](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_shader_storage_buffer_object.txt).
The subset leaves the reported context version and extension list unchanged.

* The [compiler](../../user/softgl/src/shader/compute/parse.rs) accepts
  one compute stage with a fixed local size, up to 16 storage bindings,
  scalar uint and float uniforms and one runtime array per std430
  block. It accepts a single assignment, scalar temporaries and one
  early return with an unsigned comparison. It limits the expression
  graph to 128 nodes and nesting to 24 levels. Mixed stages and
  missing local sizes fail to link.
* The [dispatcher](../../user/softgl/src/arrays/compute.rs) resolves
  three native GLuint counts in the currently bound indirect store.
  It stages up to 1,048,576 writes against the current allocation and
  indexed ranges. An empty grid performs no shader accesses. Access
  failures leave the destination unchanged. These are implementation
  safeguards, including for shaders with undefined out-of-range reads.
* [Dense uint dispatches](d3d11.md#larger-grids-and-adjacent-draws)
  can keep full buffers on VirGL2 across dispatches and a draw with
  [resident positions and colors](d3d11.md#resident-vertex-positions),
  [texture coordinates](d3d11.md#resident-texture-coordinates) and
  [16-bit or 32-bit indices](d3d11.md#indexed-vertex-fetch).
  The compiler checks the address coefficients once for the grid. The
  GPU computes the flattened index for each invocation.
* For tiled work, [expression evaluation](../../user/softgl/src/shader/compute/execute.rs)
  handles addresses, guards and grid inputs on the CPU. Up to eight
  final operations with constants, scalar uniforms and a second input
  can use the [VirGL2 word transport](d3d11.md#virgl2-compute-dispatch).
  [Paired registers](d3d11.md#paired-registers-and-resident-compute-results)
  let the compiler remove arithmetic on the second input from the CPU
  evaluation graph unless another address, guard or input also needs it.
  This includes unsigned sums, products, masks, shifts and binary32
  sums and products. Rejected tiles or stale completions discard all
  staged results before software replay. The stores remain CPU-owned.
  There is no work group shared memory, shader synchronization, image
  access, general loop support or atomic execution.

The [probe](../../user/tests/modules/gl_compute.rs) failed on the
previous x64 guest at `glDispatchCompute=0`. On Windows 10.0.26300.10251
AMD64 at medium integrity, Intel Iris Xe Graphics 32.0.101.7088 ran
the same binaries natively and under WOW64. The [verifier](../../scripts/verify_gl.py)
reused each Windows result for all three guest configurations.

| Binary | SHA-256 |
| --- | --- |
| x64 compute probe | `372375c248eef4c9fd378d26ffc5bfe34d654dc1b513e3e51845133d4b145712` |
| x86 compute probe | `b417ef26920b193271d4dc4b0901e585e980d9d964b27e71f62ffacc08b364fa` |
| Kernel | `8c6bcb2f24d66ae1abe7b191ab29461e12998612bd80928c36a87035a1546617` |
| x64 runtime | `994e43a59228c18b9eac27aeb55e918138d2945cf877169cbc93c5c077d51a33` |
| x86 runtime | `b9b3ba8f834c6eecb742479671012bfec580a45d6bd9a003e5c4e263bd20953e` |

Each x64 and x86 run on VGA, Debian VirGL and Windows VirGL matched
31 of 32 Windows results and retired its mappings. For a uint uniform
set to 0xff000000, both Windows probes read zero from `glGetUniformuiv`
with no error. The shader consumed all 32 bits correctly. DeadOS checks
the full value in both places. The smaller unsigned uniform matched on
both systems. The [comparison](../../scripts/verify_compositor.py)
reports this driver observation separately.

The probe checked grid and offset errors, a zero dimension, 256 direct
results, 491 guarded indirect results, unchanged prefix and tail words,
and 96 in-place float results. An intermediate shader wrote the 2 by
3 by 2 indirect grid. Its final subtraction ran on the CPU. The three
accelerated dispatches reported completed direct uint, indirect uint
and indirect float results in order. Each Debian QEMU trace contained
four transfers from compute resource 0x101, including the two tiles of
the guarded dispatch. With Mesa compute disabled, the same x64 image
passed every comparison and displayed the full window without any
compute markers or transfers. Four triangles still ran on the device.

The draw reused eight packed output colors as vertex attributes.
Each VirGL run reported four triangles, one submission, one read and
one direct present. All six probes checked all 4,096 pixels and two
front-buffer samples. VGA and Debian VirGL also matched the full
displayed window. Debian used Mesa llvmpipe with local GTK capture.
Both Windows QEMU processes loaded the VirGL renderer and Intel driver
and accumulated 3D engine time including desktop work. Windows runs
checked readback without desktop capture. These checks do not isolate
physical GPU time per dispatch or establish native Gen6 execution.

Both release runtimes passed the PE contract check. All 296 SoftGL
tests passed on x64 and x86, including [compute replay and bounds](../../user/softgl/src/tests/compute.rs)
and [parked dispatch bindings](../../user/softgl/src/tests/sharing.rs)
across deletion and name reuse.

### Indexed buffer bindings

The [provider](../../user/win32/src/graphics_api/programmable/uniform.rs)
exposes `glBindBuffersBase` and `glBindBuffersRange` alongside the
single-slot calls. All four targets share the [indexed binding implementation](../../user/softgl/src/arrays/indexed.rs).
The interfaces follow the [Khronos declarations](https://registry.khronos.org/OpenGL/api/GL/glcorearb.h)
and [OpenGL 4.6 section 6.1](https://registry.khronos.org/OpenGL/specs/gl/glspec46.core.pdf).

* [Shader storage](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_shader_storage_buffer_object.txt)
  has 16 slots and a four-byte offset alignment. [Atomic counter buffers](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_shader_atomic_counters.txt)
  have eight slots and four-byte offsets. Neither target requires a
  multiple of four for the size. Their stores support transfers, mapping,
  copies and reuse by another target. [Compute shaders](#opengl-compute-dispatch)
  can use scalar std430 arrays. Atomic operations remain unsupported.
  No new extension string is advertised.
* A single bind updates both the indexed and general slots. A base
  binding reports zero for both start and size and follows the current
  store. Range queries preserve both native-width arguments. The
  allocation can change independently. Transform feedback limits
  writes to complete primitives fitting both the bound range and
  the current allocation.
* [Multi-bind](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_multi_bind.txt)
  leaves the general target unchanged. Invalid spans fail before the
  provider reads any arrays. Each entry must name an existing object
  or zero. Invalid names and invalid ranges leave only their own
  binding unchanged. A null name array clears the span without reading
  either range array. Deleted objects held by another context survive
  name reuse until their final binding is released.

The [probe](../../user/tests/modules/gl_storage_indexed.rs) checks
initial state, error codes, reserved names, independent range updates,
generic binding preservation and deletion. The [drawing test](../../user/tests/modules/gl_storage.rs)
allocates immutable vertex data through the shader storage target,
updates the persistent mapping and draws from the same object through
the array target. The mapped pixel pack buffer checks all 4,096 pixels.

The old x64 guest failed the new target and range queries and stopped
at `glBindBuffersBase=0`. A second regression exposed narrowing by
cast in `glGetIntegeri_v`. For an offset of `isize::MAX & !255` the
host test observed ?256 instead of 2,147,483,647. The interim x64
guest failed `storage_wide`. Section 2.2 requires clamping when
converting to a narrower result. The [state queries](../../user/softgl/src/state.rs)
now keep native-width values until the final conversion. Both x64
and x86 passed all 290 host SoftGL tests. These cover span validation
before reads, failed entries between valid updates, parked bindings
across name reuse and a transform feedback range with space for only
one element in its actual allocation.

Windows 10.0.26300.10251 AMD64 at medium integrity used Intel Iris Xe
Graphics 32.0.101.7088 for native x64 and WOW64 x86. Both runs reported
16 shader storage slots, eight atomic counter slots and a four-byte
shader storage alignment. The [verifier](../../scripts/verify_compositor.py)
tracks these driver-specific differences separately and requires the
specified guest behavior.

| Case | Intel Windows result | Required DeadOS result |
| --- | --- | --- |
| Negative offset | Accepted ?256 and returned 4,294,967,040 | INVALID_VALUE with both bindings unchanged |
| Wide range on x64 | Start 0 and size 1 | Start 2^34 and size 2^33 + 1 in 64-bit queries, both clamped to INT_MAX in 32-bit queries |
| Base array with a reserved name and a final zero | General binding cleared | General binding preserved, valid entries changed |
| Null buffer list for a range bind | General binding cleared | General binding preserved, selected slots cleared |

The same x64 executable that exposed the narrowing error passed the
corrected range check on standard VGA, Debian VirGL and Windows VirGL.
The x86 probe omits the out-of-width arguments. The binaries identify
the cached Windows references used for every guest run.

| Binary | SHA-256 |
| --- | --- |
| x64 storage probe | `dd50daa3d1217e2a60c6923ce5b62bd813248cf1ea642c4ce3d87884ec620c2f` |
| x86 storage probe | `1785aa3f0cf9e010742d2e28d5cda408c7643835dad681d3d3df95a9fd68c0b3` |
| Kernel | `8c6bcb2f24d66ae1abe7b191ab29461e12998612bd80928c36a87035a1546617` |
| x64 runtime | `5602f43ffb662694155dbb6984ab8f7c9f1aac9349b66777bfeef1bd20edc0dc` |
| x86 runtime | `f4bf39eddce7467ab736a4a2a9a82f3afe4c18785c2d099dbf6e4a3c4b9aa22e` |

All six storage comparisons passed on the two architectures and
three display configurations. The Windows match counts were 74 of
78 on x64 and 74 of 77 on x86. Every other result met the separate
requirements above. Both release runtimes passed the PE contract
check. All guests exited with their mappings retired.

VGA and Debian VirGL also matched the full 64 by 64 window. The
Debian run used Mesa llvmpipe with a local GTK capture and serial
log. Each VirGL run reported one device submission, four triangles,
one readback and one direct present. The two Windows QEMU processes
loaded the VirGL renderer and Intel driver and accumulated 3D engine
time including desktop work. These runs verified readback without a
desktop capture. This exercises the device draw with CPU buffer data.
It does not demonstrate GPU-resident buffers or GL compute execution.

Two broader tests checked the shared binding code on VGA. The stock
verifier requires an all-passing Windows reference. A diagnostic copy
accepted zeroes in the reference and preserved the per-line differences.
Both architectures produced the same results. Each guest passed all
its assertions and retired its mappings.

| Probe | Exact matches | Windows exit | DeadOS exit |
| --- | ---: | ---: | ---: |
| [Instancing and transform feedback](#transform-feedback-checks) | 123 of 132 | 9 | 0 |
| [Framebuffer and uniform buffers](#uniform-buffer-checks) | 205 of 216 | 11 | 0 |

All 20 uniform checks matched, including draws from range and base
bindings. Transform feedback matched on 24 of 25 checks including
binding validation, active capture, overflow, replay and cleanup.
The remaining expectation concerns the truncated varying name in
`tf_second`. The instancing probe also differed on `s3tc_tail` and
`s3tc_alignment` four times each. The framebuffer differences were
`srgb_clear_mask`, `srgb_draw`, `depth_mismatch_guard`, `mrt_default`,
`split`, `ds_test`, `ds_wrap`, `ds_blit`, `ds_blit_both`, `ds_split`
and `ds_invalid_op`. See the [stencil comparison](#stencil-component-queries).
Those differences remain outside the indexed binding checks.

### Immutable buffer storage

The [storage probe](../../user/tests/modules/gl_storage.rs) uses
[ARB_buffer_storage](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_buffer_storage.txt)
and [ARB_direct_state_access](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_direct_state_access.txt).
The rules for storage replacement, mapping permissions, copies and
named queries follow sections 6.2, 6.3, 6.6 and 6.7 of the
[OpenGL 4.6 specification](https://registry.khronos.org/OpenGL/specs/gl/glspec46.core.pdf).
Section 7.13 describes barriers. This adds selected 4.4 and 4.5 buffer
operations. The provider still reports an incomplete 2.1 subset.

The Windows reference was 10.0.26300.10251 AMD64 at medium integrity
with Intel Iris Xe Graphics 32.0.101.7088, native x64 and x86 under
WoW64. The x64 guest initially stopped at `glBufferStorage=0`.
The shared comparison covers reserved and created names, unchanged
bindings, rejected sizes and flags, immutable reallocation, dynamic
updates, server copies into protected storage and overlapping ranges.
It checks both 32-bit and 64-bit queries, explicit flush bounds and
pointer identity through drawing, readback, unmapping and deletion.

The test maps a coherent vertex buffer at byte 12 and a separate index
buffer at byte four. It flushes the indices relative to the mapping
and fills the second set of vertices after submitting the first.
It reads the complete 64 by 64 frame into a noncoherent persistent
pixel pack buffer at byte eight. After a client-mapped buffer barrier
and Finish, the probe checks all 4,096 RGB values and samples both
halves of the presented window with GDI. SHA-256 identifies the
same executable on Windows and both guest devices.

| Architecture | SHA-256 | Standard VGA | VirtIO-VGA GL |
| --- | --- | --- | --- |
| x86 | `d682228d049f9060abef7a12c41959650421df455e2d68fa3e7bd53b7438a719` | 52/52 | 52/52 |
| x64 | `c5e9c3d49586ed28226cf441c61eae58d2aa9772a822bae0eb14049b231c67df` | 52/52 | 52/52 |

Both VGA screen captures matched all 4,096 pixels. The two VirGL runs
each submitted four triangles together, promoted once, read once and
completed one fenced direct presentation. Neither reported demotion
or failure. The first clear reached the device on x86. The x64 path
promoted on the first draw. Windows QEMU loaded libvirglrenderer-1.dll
and Intel's igxelpicd64.dll 32.0.101.7088. GL buffer storage, capture
and synchronization use CPU memory. VirGL consumes copied vertices.
Native Intel submission and an independent SDL screen capture remain
unverified.

Several exploratory x64 cases differed from the specification.

- The driver allowed a persistent read map of mutable storage and a
  whole-buffer write map of read-only immutable storage. The range
  form rejected that write. DeadOS checks permissions for both forms.
- Replacing a mapped mutable store with immutable storage returned
  `GL_INVALID_OPERATION` on this driver. The old size, pointer and
  usage remained visible along with new flags and the immutable bit.
  The common probe unmaps first. DeadOS retires the previous map after
  successful allocation and preserves it on allocation failure.
- A named size query for a deleted nonzero name returned zero without
  error and made `glIsBuffer` true. DeadOS rejects that query. The
  common probe tests a zero-name query and allocation on a deleted name.

The [mapping tests](../../user/softgl/src/tests/mapping.rs) exercise
these specification cases separately. The [capture test](../../user/softgl/src/tests/feedback/indirect.rs)
reads commands and counts through persistent mappings, then checks
captured vertex IDs and an untouched guard word through a third map.
The [sharing test](../../user/softgl/src/tests/sharing.rs) checks the
mapping address, data and permissions after the creating context
retires. All 164 renderer tests passed on each architecture.

The unchanged [pixel buffer probes](#pixel-buffer-transfers) matched
62 Windows results apiece. The x64 VGA capture matched all 4,096 pixels.
The x86 VirGL run uploaded both texture generations, submitted four
triangles together and presented once directly without demotion or
submission failure. The [x64 indirect draw probe](#base-offsets-and-indirect-drawing)
matched 48 results on VirGL, including a single submission of 34
triangles and one direct presentation. The x86 shader and vertex
streaming probe matched 89 results on VGA with SHA-256
`a75b4028380086212c7c8ea9c1f56ce69e3bc58d98b186e999fd8bc773feeff1`.
All comparison processes exited successfully and retired their mappings.

Run both commands for each of x86 and x64 with an up-to-date build.

```powershell
python -B scripts/verify_gl.py storage --reuse-build --arch x64 --qemu $qemu
python -B scripts/verify_gl.py storage --reuse-build --arch x64 --virgl --qemu $qemu
```

### Fences and device submission

The [WGL sync probe](../../user/tests/modules/gl_sync.rs) uses
[ARB_sync](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_sync.txt)
and the [OpenGL 3.2 sync object rules](https://registry.khronos.org/OpenGL/specs/gl/glspec32.core.pdf).
It checks invalid conditions, flags and timeouts, a 64-bit timeout above
UINT_MAX, polling after completion, server waits, all four properties,
zero-length and optional outputs, context isolation and deleted names.
A second context is destroyed with a live fence. The first context's
fence remains usable after switching back.

The original glFlush and glFinish resolved display lists but could
leave frame commands in the [recorder](../../user/softgl/src/frame.rs).
Both calls and glFenceSync now submit that stream. The original
implementation waited before publishing each fence. The
[shared queue](d3d11.md#frame-queue-and-reuse) now allows a VirGL
fence to refer to an outstanding batch. A zero-timeout client wait
polls it. A positive timeout can suspend the caller. The
[recording transport tests](../../user/softgl/src/tests/device.rs)
check that submission precedes the first poll and leaves the planes
on the device. They also cover expiration, wakeup, repeated queries,
deletion while pending and failed capture or completion.

The probe clears the window, draws a green background triangle
and flushes. It draws a red rectangle from a display list, inserts
a fence and waits for it. It then clears depth, finishes, clears
depth again and reads a red pixel and a green corner. On VirGL
the retained stream must submit four times. Omitting any of the
three explicit boundaries would merge commands and could still
return the expected pixels.

On Windows 10.0.26300.10251 x64 at medium integrity the Intel Iris Xe
driver 32.0.101.7088 passed 37 checks. The original guest stopped at
the missing glFenceSync. A first display-list-only test passed the
pixel comparison but used the separate six-vertex VirGL list path.
Adding the immediate triangle exercised the retained frame instead.
Both diskless VGA and VirGL guests matched all 37 Windows results
and retired the mappings. The VirGL report recorded four submissions,
three triangles, two clears, one read and one present. It reported one
promotion, no demotions, no direct present and no transport failure.

After [retained frame presentation](d3d11.md#retained-frame-presentation-on-virgl)
reached VirGL, the probe added a visible 64 by 64 window, a GDI check
and a second swap while hidden. The new executable had SHA-256
`50133d3b8869fc751fcc60d96a3e56e3795f3bf0f10c456e230093fd841e74aa`.
On the same Windows build, standard VGA and Windows-hosted VirGL it
passed 40 checks. GDI sampled the red interior, green bottom-left
corner and black top-right corner after the first swap. The accelerated
run required the fenced client at (200, 200), five submissions, three
triangles, three clears, two reads and two presents. One present was
direct. Hiding the client forced the second swap through readback.
There was one promotion, no demotion and no transport failure.

Run `python -B scripts/verify_gl.py sync --reuse-build` on a current
build. Add `--virgl` to require the retained frame counters. Both runs
accept `--qemu` with the local Windows emulator path.

### Base offsets and indirect drawing

The [WGL probe](../../user/tests/modules/gl_indirect.rs) ran on Windows
10.0.26300.10251 x64 at medium integrity on Intel Iris Xe driver
32.0.101.7088. Before the change the x64 guest stopped at
glDrawElementsBaseVertex. Both the native and 32-bit executables
matched all 48 corresponding Windows results on standard VGA and VirGL.
Every guest run retired the process mappings.

| PE | SHA-256 |
| --- | --- |
| x64 | `4e7dfe94a41cb15df2cf87b17647602cd570a8c7aa0dc3ca4955e8c9a5c15ef9` |
| x86 | `dd030540401489cd99bd7ff72029d246002a0d3328d99dfa00de4f29535fc7b2` |

* [Base vertices](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_draw_elements_base_vertex.txt)
  include a negative offset with positive final indices. The range form
  uses the original index range. [Fixed restart](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_ES3_compatibility.txt)
  takes precedence over a different programmable index.
* A divisor of two distinguishes applying the [base instance](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_base_instance.txt)
  before or after division. The GLSL 1.50 test uses
  [shader draw parameters](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_shader_draw_parameters.txt)
  and checks that all five active integer inputs have names and types
  but no generic attribute locations. A skipped middle command leaves
  the third draw at slot two.
* The [indirect commands](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_draw_indirect.txt)
  read client and buffer records. [Multi-draw](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_multi_draw_indirect.txt)
  checks both padded and tightly packed records.
  [Counted draws](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_indirect_parameters.txt)
  cover zero, a nonzero offset, a count below the limit and a count above it.
  Missing buffers, a short record, invalid stride, type and mode, a mapped
  command store, count alignment and out-of-bounds count reads have
  separate checks. Deletion clears both context bindings.

Each of eight rows has eight sampled cells. The last row stays black
across the empty and rejected draws. After SwapBuffers the probe checks
four GDI pixels. Windows QEMU with VirGL reported one fenced 64 by 64
client at (200, 200), 34 triangles, one submission, one promotion, one
read and one direct present. There were no demotions or transport
failures. The CPU decodes the commands and runs the vertex shader.
The counters cover device rasterization and presentation. The native
SDL run has no independent screenshot of scanout.

Run `python -B scripts/verify_gl.py indirect --reuse-build` on a current
build. Add `--arch x86` to run the i386 executable or `--virgl` to
enforce the device results. The first x86 run matched the application
output but failed the x64 expectation of no device clears. The x64
renderer waits for a triangle before promotion when it has a separate
display-list transport. At that time the x86 renderer sent the initial
clear to the device. That version of the verifier required one device clear on
x86 and zero on x64. With [display lists on both architectures](#immutable-textures-and-display-lists),
the first clear precedes promotion in both cases.

The same x86 path on VirGL matched all 40 [synchronization
checks](#fences-and-device-submission) and all 70 [sampler
checks](#sampler-objects). The first workload had five submissions,
three triangles, four clears and two reads. The second had two
submissions, 20 triangles, one clear, two uploads and two reads.
Each reported one direct present and no demotions or failed transport.

The [renderer tests](../../user/softgl/src/tests/feedback/indirect.rs) also cover
input and output aliasing during capture, wraparound after promotion,
offset overflow and rejection of an incomplete command list before
any vertex is captured.

#### Driver-specific results

The Intel 4.6 context exposed only the ARB spelling of
glMultiDrawArraysIndirectCount. It exposed both spellings for elements.
The probe looks up the core array command first and uses the ARB name
when necessary. On this driver a zero-draw array call at offset four
with stride 20 raised INVALID_OPERATION. The packed zero-draw call at
offset zero succeeded. The common probe checks the packed case.
DeadOS reads no argument records for zero draws and rejects misaligned
command offsets according to the indirect drawing rules.

An independent VGA regression run of the existing [instancing
probe](../../user/tests/modules/gl_instances.rs) used SHA-256
`7ca513b679b496362242bb2618a396923fed757e8a5e7709897b1d4356f2ebb8`.
DeadOS passed its 132 checks. Windows on this Intel driver failed nine,
so the ordinary verifier declined the reference. Comparing the raw
results separately showed agreement on the other 123, including
instancing, restart and multi-draw. No expectations were relaxed.

* For [transform feedback reflection](https://raw.githubusercontent.com/KhronosGroup/OpenGL-Refpages/main/gl4/glGetTransformFeedbackVarying.xml)
  the six-byte destination for gl_Position received a leading zero
  even though the reported length was five. The guest returned the
  first five characters followed by a terminator.
* For each of the four [S3TC formats](https://registry.khronos.org/OpenGL/extensions/EXT/EXT_texture_compression_s3tc.txt)
  the 3 by 2 mip returned the expected byte count but different compressed
  bytes after replacement on Intel. The unaligned X offset of two
  returned INVALID_VALUE on Intel and INVALID_OPERATION in the guest.
  These differences remain specific to the tested configurations.

After [VirGL sRGB sampling](d3d11.md#virgl-srgb-sampling) was added,
the standard VGA regression ran on both architectures. The x64
executable above and the x86 executable with SHA-256
`95c0574e68d76107f098e439f47aed829eba8060af659e9e4f34d34f89731aa7`
each passed 132 guest checks. Windows 10.0.26300.10251 AMD64 at
medium integrity, including x86 under WOW64, returned the same nine
failures on each architecture. Comparing the raw results showed 123
matches on each. All sRGB cases matched. The ordinary verifier still
rejects this Windows result.

### Sampler objects

The [WGL sampler probe](../../user/tests/modules/gl_sampler.rs) uses
[ARB_sampler_objects](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_sampler_objects.txt),
[ARB_multi_bind](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_multi_bind.txt)
and the sampler creation command in
[ARB_direct_state_access](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_direct_state_access.txt).
The first guest stopped at glGenSamplers. Windows 10.0.26300.10251 x64
at medium integrity on Intel Iris Xe driver 32.0.101.7088 supplied the
reference results. The legacy WGL context remains an experimental
subset. Individual commands do not establish GL 3.3, 4.4 or 4.5 coverage.

The [mixed filter checks](d3d11.md#device-minification-and-magnification)
use zero as the changeover between magnification and minification.
[OpenGL 3.3 compatibility](https://registry.khronos.org/OpenGL/specs/gl/glspec33.compatibility.pdf)
section 3.9.12 also permits 0.5 for linear magnification with
NEAREST_MIPMAP_NEAREST or NEAREST_MIPMAP_LINEAR. The Intel Windows
reference selected minification at +0.25 in both cases. This agrees
with the zero changeover in [OpenGL 4.6](https://registry.khronos.org/OpenGL/specs/gl/glspec46.core.pdf).
The software renderer applies this test after bias and limits.

The first four strips use a two-texel red and green image without mipmaps.
Sampler objects override the texture's default mip filter. The probe checks
repeat, edge clamp, bilinear filtering and the texture's own settings
after unbinding. A blue second level then distinguishes minification and
signed LOD bias. A transparent border replaces part of the earlier image.
ReadPixels checks both sets of strips and GetPixel samples the visible
window after the swap. Name, parameter and binding checks include output
guards, invalid enums, deleted names, binding one sampler to several
units, per-unit failures within a multi-bind and rejection of an invalid
range before any unit changes.

The first 52 checks matched on VGA and VirGL. With the second level and
bias checks, the 58 application results still matched but the VirGL run
lacked a device present. Encoding signed sixteenths and transparent
borders in the existing frame sampler word kept both sets of strips on
the device. The initial clear runs on the CPU before the first triangle
promotes the drawable. No later draw requires a return to software.

Adding glBindSamplers and glCreateSamplers raised the comparison to
68 checks on both guests. The earlier build stopped at
the missing glBindSamplers. Invalid names within a valid range left
the corresponding unit unchanged while other entries took effect.
The new VirGL run reported 16 triangles across two submissions, two
uploads and two reads with direct presentation.

The 70-check PE has SHA-256
`d8b1e93df22325233ef7a6aa86ff66b57d53f5f9af94f792d282d23d7a2c80a7`.
Two further strips use U values of -0.75 and 1.75. Before adding
[mirrored addressing](d3d11.md#retained-texture-addressing) the application
pixels matched but direct presentation dropped out. On kernel
`970cee59a6a69c9d` the VGA and VirGL guests on Windows each matched
all 70 reference results, including restored window pixels and process
cleanup. VirGL reported a fenced 64 by 64 client at (200, 200), 20 device triangles,
two submissions, two uploads, two color reads, one promotion, one
direct present, no demotions and no transport failure. The two
submissions span all ten strips. Only the definition of the new level
required another upload.

The [mip filter](d3d12.md#virgl-mip-filtering) checks use two more
16 by 8 strips. With [GL_NEAREST_MIPMAP_LINEAR](https://raw.githubusercontent.com/KhronosGroup/OpenGL-Refpages/main/gl4/glSamplerParameter.xml)
the green edge of level zero and the blue texel of level one contribute
to each sample. A gradient of one texel per pixel with bias +0.5 gives
RGB (0, 128, 128). Two texels per pixel with bias -0.75 give
(0, 191, 64). The probe reads all 256 RGB values and checks a pixel
from each strip in the window after SwapBuffers.

Windows 10.0.26300.10251 AMD64 at medium integrity passed 72 checks
with Intel Iris Xe driver 32.0.101.7088 on x64 and x86 under WOW64.

| Probe | PE SHA-256 |
| --- | --- |
| x64 | `59d841cf3033a0ddb3f0516d919ea374de7069afd78c8b6525a8497cb499b08e` |
| x86 | `d0628666a2749550a1b53a9ecd8099995fa272a82f8d267ceefa83e2bd23917a` |

On Linux QEMU 5.2 with virglrenderer 0.8.2 and Mesa 20.3.5 llvmpipe,
the previous kernel failed both new strips and the front-window
comparison. The same runtime and probes passed all 72 checks with the
new kernel. The Windows QEMU runs passed on VGA and Intel VirGL.
Each VirGL run submitted 24 triangles in two batches, uploaded the
image twice, read color twice and presented directly. No sampler change
triggered another upload or a return to software.

The [76-check sampler probe](d3d11.md#sampler-lod-limits) adds four
strips along the bottom of the client. The first two test bias before
clamping. Green and blue contribute (64, 191) at the lower limit and
(191, 64) at the upper limit. The last two select only green and only
blue with nearest mip filtering. ReadPixels, the front window and
the VGA and Linux VirGL captures agree on the new strips on x64 and x86.

For the older spatial blend of red and green at equal weights,
VGA displayed (128, 128, 0). An initial comparison of the full
Linux window against the VGA values failed. In the 64 by 64 XWD
capture the only difference was (127, 127, 0) in that 16 by 24
region, within the original application's one-code tolerance.
A local Linux capture check used that exact triple for this region.
All 4,096 pixels matched on both architectures. The VGA verifier
still checks the full image with (128, 128, 0).

Run `python -B scripts/verify_gl.py sampler --reuse-build` on a current
build. Add `--virgl` for the fence and counter checks, or `--qemu` with
a Windows emulator path to run outside WSL. The local SDL display lacks
a QEMU screenshot surface. The checks read the application back buffer
and restored GDI pixels.

The [renderer tests](../../user/softgl/src/tests/texture.rs) also exercise
mirrored repeat, custom borders, LOD limits, comparison filtering,
context isolation, display lists and replay after deleting a sampler.
The shader test reads one image through two different sampler objects
in a single fragment. A recording transport checks retained state,
texture reuse and fallback for unrepresentable sampler parameters.

#### Indexed query difference

On the tested Windows driver, binding at MAX_COMBINED_TEXTURE_IMAGE_UNITS
raised INVALID_VALUE. A separate glGetIntegeri_v query for SAMPLER_BINDING
at that same invalid index returned zero without an error. The common
probe checks the last valid index and the out-of-range bind. DeadOS
rejects an invalid query index with INVALID_VALUE and preserves the
output, following the indexed state query rules in
[OpenGL 3.3 compatibility](https://registry.khronos.org/OpenGL/specs/gl/glspec33.compatibility.pdf)
section 6.1.1.

### Multisample textures and shader reads

The expanded [WGL probe](../../user/tests/modules/gl_multisample.rs)
uses the interfaces and sample numbering in
[ARB_texture_multisample](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_texture_multisample.txt)
and [OpenGL 3.2](https://registry.khronos.org/OpenGL/specs/gl/glspec32.core.pdf).
It checks sample positions and invalid indices, independent texture
bindings, fixed and variable sample locations, redefinition, invalid
allocation with retained storage and deletion across texture units.
The Intel OpenGL 4.6 context reported INVALID_ENUM when setting a
minification filter and INVALID_VALUE on a zero sample allocation.

The probe binds a four-sample RGBA8 texture and a four-sample
DEPTH24_STENCIL8 texture to different units. A clear with a zero sample
mask initializes every sample. A mask selects samples zero and two for
red at depth 0.25, then a second mask selects one and three for blue
at 0.75. An equal-size resolve checks the combined color. A GLSL 1.50
fragment program uses `textureSize` and `texelFetch` to read the four
samples separately. Green records depth, and alpha checks image size.
The texture fetches and multisample draws run on the CPU.

Windows 10.0.26300.10251 x64 at medium integrity on Intel Iris Xe
32.0.101.7088 passed 47 checks. The previous guest exited at the
missing `glSampleMaski` entry point. The rebuilt diskless VGA guest
matched all 47 results and retired the process mappings. Renderer tests
also check sampler type conflicts, coordinates outside the image,
base-relative fetches from ordinary mip chains, inactive framebuffer
references across name reuse and mask intersection with sample coverage.
These checks do not establish full GLSL 1.50 or OpenGL 3.2 support.

### Depth and stencil renderbuffers

The [x64 WGL probe](../../user/tests/modules/gl_stencil.rs) exercises
the framebuffer and stencil rules from [OpenGL 3.1 chapters 4 and 6](https://registry.khronos.org/OpenGL/specs/gl/glspec31.pdf).
On 2026-12-17 the non-elevated Windows 10.0.26100.8457 reference ran on
the GeForce GTX 1650 SUPER with driver 32.0.16.1088. On this driver the
stencil attachment reports UNSIGNED_NORMALIZED for S8 and D24S8 and
FLOAT for D32F/S8. The initial expectations of UNSIGNED_INT for D24S8
and UNSIGNED_NORMALIZED for D32F/S8 failed on Windows. The combined
depth-stencil point rejects a component type query. These observations
describe the tested driver.

The renderer previously failed the storage lifetime test before it
could allocate the stencil plane. All 93 SoftGL tests now pass, including
name reuse with an inactive framebuffer, replacement of one aspect,
different row lengths and two color targets sharing an occlusion query.
The WGL comparison adds 25 results covering front and back faces,
write masks and scissoring, failure and pass operations, packed depth
reads, preserving depth during a stencil blit, missing storage, invalid
faces and operations, changing formats and deleting attachments.

~~~powershell
python -B scripts/build.py
python -B scripts/verify_gl.py framebuffer --reuse-build
python -B scripts/verify_gl.py framebuffer --reuse-build --coverage reference
python -B scripts/verify_gpu_suite.py --reuse-build
python -B scripts/verify_deadctl_host.py
.\deadctl.cmd diag gpu-compare textures
~~~

The [linked draw](../../user/triangle/src/texture_gl.rs) renders a 16 by
16 quad into RGBA8 and D32F/S8 renderbuffers. The shader uses a depth
texture for `gl_FragDepth`. Two columns discard, four fail stencil and
the remaining columns split evenly between depth failure and passage.
The benchmark compares every color, stencil index and stored depth
before blitting to the window. It also checks the blit. A first replay
caught the test clearing alpha to zero but expecting one. The final
test specifies all four clear channels. All 150 packet tests passed,
including recovery when the second sampler result has an invalid mask.

On the EliteBook with kernel `6e6db83b58049d37` the installed WGL
provider matched 8,192 filter pixels using four readbacks. The linked
compiler ran 13 programs with 406 further readbacks through sequence
73,482. The Intel sampler handled two depth fetches for the new draw.
The CPU evaluated discard, stencil, depth comparison and output
storage. Receipt `target/lab/20261217-105820-4916ff23/0107.json`
records mesh sequence 72,433 through 73,072 and exit code zero for
executable `cc8ac0881bfbe37991a614908c0d175c8d0e6d1420e2ab1558dd0bb698eff009`.
Process 100 in `kernel.log` reported the filter and linked results
and retired its mappings. The new code ran in the benchmark without
updating the installed provider.

The same probe executable, SHA-256
`80a748672bd7c22831ec74cc0f9616ec6fb78bb2723bb1795007d6f2641bbed9`,
matched all 216 Windows results on QEMU VGA with both the ordinary
provider and the reference tile provider. Both retired the process
mappings. The combined software fallback run passed 2,055 comparisons
(216 framebuffer, 132 instancing and 1,707 Direct3D with the existing
optional compute adjustment), dialog dismissal and cleanup. The private
diagnostic image SHA-256 was
`d84645a3c9ea3ccba92973f6adafd3819f1ff0d478a9ccbae8d9c56c849c357c`.

### Depth textures and shadow samplers

On 2026-12-17 the AMD64 [framebuffer probe](../../user/tests/modules/gl_framebuffer.rs)
ran on non-elevated Windows 10.0.26100.8457 with a GeForce GTX 1650 SUPER
and driver 32.0.16.1088. The original guest failed all 15 new depth
checks. After implementing texture storage and sampling, the same
174 results matched. Projected shadows and comparison filtering brought
the probe to 181. The final executable, SHA-256
`e57d60f8ef3e468f4e70f71051e550b88184f1ebdcc14f9befcf3a0b3aa0b8d2`,
matched all 186 results in both ordinary and reference-tile QEMU VGA
runs. Both guests exited cleanly and retired the process mappings.

~~~powershell
python -B scripts/build.py
python -B scripts/verify_gl.py framebuffer --reuse-build
python -B scripts/verify_gl.py framebuffer --reuse-build --coverage reference
python -B scripts/verify_gpu_suite.py --reuse-build
~~~

The probe checks padded D16 input and output, size and component queries,
failed image definitions, update bounds, a flipped D24 blit and a copy
from a renderbuffer. A depth-only D32F pass draws overlapping geometry
at 0.25 and 0.75. A second pass reads both values through sampler2D.
Legacy and GLSL 1.30 shadow lookups check the comparison function,
projection, equality and filtering. At the boundary the output is about
half intensity because two of the four taps pass. Fixed-function draws
exercise three- and four-coordinate input, including a non-unit divisor.
The last attachment check deletes the bound depth texture.

All 89 SoftGL tests passed, including validation before client reads,
name reuse, attached mip generation, rejected sampler signatures, all
eight comparison functions and fixed-point reference clamping. The x86
and x64 OpenGL forwarders and runtime DLLs export all eight added names.
Only the x64 probe ran in the guest. The combined private VGA image
`a7d724e1f032207fb93b716a898c21cf534a777953bb35c72e35156c8c9f897f`
matched 2,025 results including the documented optional compute flag
adjustment and reported software fallback. The 143 Gen6 replay checks
passed. Depth filtering runs on the CPU. These runs do not establish
hardware shadow sampling.

#### Depth upload difference

A separate experiment used a one-pixel RGBA unsigned-byte subimage
on a D16 texture. The Windows driver returned no error and changed the
first depth value. The [depth texture specification](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_depth_texture.txt)
requires INVALID_OPERATION for this mismatch. The DeadOS unit test
checks rejection before reading client pixels and verifies that the depth
survives. The cross-system probe checks an out-of-bounds depth subimage
separately. See also [OpenGL 3.0 sections 3.9 and 4.4](https://registry.khronos.org/OpenGL/specs/gl/glspec30.pdf),
[GLSL 1.30 texture functions](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.1.30.pdf)
and [floating-point depth formats](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_depth_buffer_float.txt).

### Gen6 depth texture reads

On 2026-12-17 the framebuffer probe added direct and projected
shadow coordinates from the vertex stage. The first lookup compares
against 0.5. The second divides both the texture coordinates and the
reference by two. The reference then varies with X across the 0.25
and 0.75 regions. Four pixel checks distinguish both comparison
results. On the same non-elevated x64 Windows 10.0.26100.8457 system
and NVIDIA driver as above, executable
`c8a20502ffbb47682c629cd58cf90a68e0ae8705da08b8e08636b27f492bfbf4`
passed 187 checks. The ordinary and reference-tile VGA guests matched
the same output and released the process mappings. The reference run
required separate depth and shadow markers. The private suite image
`5c5a5138a35031a434aa9b5a33aa7f211232b4a918b92ed15bc31690e37a46ea`
passed the 2,026-result software fallback comparison.

The [linked tests](../../user/triangle/src/texture_gl.rs) use a 4 by 4
floating-point depth texture. The first value is 0.25. The other
15 start at 0.5 and differ by one binary32 step. An amplified raw
sample distinguishes the steps. A strict comparison distinguishes
equality from the next higher value. A projected lookup uses a
varying reference. Each case checks every pixel of a 16 by 16 fan.
Device point sampling returns an exact word and separate coverage.
The CPU decodes the word and compares shadow samples. The test
does not use a device comparison sampler or hardware depth buffer.

Run `.\deadctl.cmd diag gpu-compare textures` on a paired lab boot.
On the EliteBook with kernel `6e6db83b58049d37` the first benchmark
`182c0dca0d34e65260ada78e8e55b05156a8268cbeadd9d70c7ecc534986d198`
matched both mesh paths for 128 poses. Sequences 67199 through 67838
covered the meshes. Four installed OpenGL readbacks checked 8,192
nearest and bilinear pixels. The linked D3D9, DXBC and GLSL tests
completed 404 more requests through 68246, including two per depth
case. The comparison requires the depth and shadow markers from the
benchmark process. All 90 renderer tests and 144 packet replays passed,
including recovery when the second triangle returns an invalid mask.

### Fragment depth writes

[GLSL 1.30 section 7.2](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.1.30.pdf)
defines when a shader replaces fragment depth. [OpenGL 3.0 section 3.12](https://registry.khronos.org/OpenGL/specs/gl/glspec30.pdf)
describes clamping and depth conversion. The compiler records static
assignments. These shaders can use device sample tiles but skip
color-only shortcuts and the initial depth rejection. The interpreter
returns color and depth together unless the fragment is discarded.

The next probe used `1.0 - gl_FragCoord.z` with a D24 buffer cleared
to 0.5. It checks rejection of near geometry, acceptance of far geometry,
masked depth storage and discard after assigning depth. Before the
change, the guest failed `frag_depth_link` and exited with status 1.
The same executable
`5feb9c6b7c64292173b14be2ff40fc1584368effb92cd656af9bd10b351af773`
passed all 191 checks on that x64 Windows system and matched in both
guest runs. Both guests exited cleanly. The 91 SoftGL tests also cover
clamping, non-default depth range and sample counts for a segment and
a triangle fan. All 144 replay checks passed.

On the same boot, the revised benchmark
`cdec7802a295d2111983b1657e58ce20263c38aaacfc14bdce06d6e42339bb21`
also wrote the raw sampled value to `gl_FragDepth`. The two mesh
modes matched for 128 poses, covering sequences 68247 through 68886.
The installed provider passed four filter requests and the 12 linked
programs completed 404 requests through 69294. Both depth readback
markers appeared. All 256 stored depth values matched the independent
expectations, including adjacent floats. The linked code ran inside
the benchmark. The installed DLLs were unchanged.

The private combined image
`070a93f97692d619b2cf47d6fb7caa76be06e7244069129c3e41222c1b97ce4f`
passed in QEMU VGA with software fallback. Its comparison covers 191
framebuffer, 132 other OpenGL and 1,707 Direct3D results with the
documented optional compute flag adjustment. The report displayed
both depth paths, accepted Enter and released its process mappings.

### Multiple color outputs and blits

Run `python -B scripts/verify_gl.py framebuffer` for the ordinary
renderer. Add `--reuse-build --coverage reference` to require both
reference masks on a current build. The same probe runs in the
[combined diagnostic](d3d11.md#combined-graphics-diagnostic).

Before the blit implementation, the extended probe exited with status
253 at `glBlitFramebuffer`. The next revision passed 63 Windows checks
but failed the new multiple-output routes and shader link. The final
AMD64 probe has SHA-256
`a8f8fdd4ade616fd6690390f3dcfba48bc2e20282f1b46d6f260577dcf92a39e`.
Its 100 results matched non-elevated Windows 10.0.26100.8457 x64
on a GeForce GTX 1650 SUPER, driver 32.0.16.1088, in the QEMU
reference run. Both tile sizes were observed and process cleanup passed.
The ordinary QEMU run matched all 100 framebuffer, 89 shader,
46 instancing, 18 fixed-function and 8 depth results.

* The 32 by 16 source transfers color and depth into a 48 by 32
  destination. Readback checks reversed axes, clipping, scissor,
  linear filtering, ignored write masks, window transfers, invalid
  arguments and unchanged pixels after a depth format mismatch.
* Slots 0 and 2 select attachments 7 and 0. Checks cover duplicate
  routes, inactive slots, state across rebinds, broadcast color,
  `gl_FragData`, independent masks and blend enables, per-slot
  clears and one depth result per sample.
* Named GLSL outputs use automatic locations and explicit bindings.
  A conflicting link fails while the current executable continues
  drawing. A successful relink reverses the output colors.
* Two triangles exercise the 32 and 64 pixel coverage paths. The
  test computes expected coverage from integer edge equations and
  checks RGBA at every pixel of both images for each draw.
* The 48 host tests include attachment lifetime across name reuse,
  reversed extreme coordinates, occlusion with no selected color,
  display-list routing and stale tile rejection across target changes.

One observation is specific to the Windows reference driver. Enabling
blending only on slot 2 returned true from `glIsEnabled(GL_BLEND)`
and false from `glIsEnabledi(GL_BLEND, 0)`. DeadOS follows the
[Khronos state table](https://registry.khronos.org/OpenGL/extensions/EXT/EXT_draw_buffers2.txt)
for the unindexed query and reports slot 0. A separate host test pins
this behavior. The cross-system comparison checks the individual
slots and the global disable case.

See the Khronos definitions of [draw buffers](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_draw_buffers.txt),
[framebuffer transfers](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_framebuffer_object.txt),
[clear commands](https://github.com/KhronosGroup/OpenGL-Refpages/blob/main/gl4/glClearBuffer.xml)
and [fragment output bindings](https://github.com/KhronosGroup/OpenGL-Refpages/blob/main/gl4/glBindFragDataLocation.xml).

### Indexed blending

Run `python -B scripts/verify_gl.py blend --arch x64 --reuse-build --qemu $qemu`.
Use `--arch x86` for the WOW64 comparison and add `--virgl` to check
device submission. The [blend probe](../../user/tests/modules/gl_blend.rs)
loads all four OpenGL 4.0 setters and the four
[ARB aliases](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_draw_buffers_blend.txt)
through WGL. This covers selected commands without claiming the complete
extension or a new context version.

The [OpenGL core specification](https://registry.khronos.org/OpenGL/specs/gl/glspec46.core.pdf)
defines indexed factors and equations in section 17.3.6. A global setter
writes every draw slot. Ordinary queries report slot zero. For out-of-range
indices the core setters generate INVALID_VALUE. The older extension text
specifies INVALID_ENUM instead. The probe checks the core errors and uses
the ARB names with valid arguments. A rejected setter must leave both RGB
and alpha unchanged, and an invalid indexed query must preserve its output.

The reference ran at medium integrity on Windows 10.0.26300.10251 AMD64.
Both the native executable and the x86 executable under WOW64 passed all
22 checks. The host SoftGL suite passed 179 tests per architecture,
including a sparse draw to slots zero and seven after two rejected edits.

| Probe | PE SHA-256 |
| --- | --- |
| x64 | `1dea56b8cb3dad99ea812f714ae44bf09a18b32bdf44062807404b32d3e35115` |
| x86 | `07a9a352f89f6c50cbef24d5d4b2aa01f9d62117970d7d9fbae651155f928795` |

For the window, reverse subtraction of cyan from white gives red on the
left. A new slot-zero state writes green on the right. The probe reads
both halves together before swapping. For the offscreen check, a single
fixed-function draw broadcasts red over blue to slots zero and two.
The first adds RGB and keeps destination alpha, yielding transparent
magenta. The second subtracts RGB and copies source alpha, yielding
opaque blue. Swapping the two attachments must swap those results.

The previous x64 VGA guest failed at `glBlendFunci` lookup. The updated
x64 and x86 guests matched all 22 results on both VGA and VirGL and
retired the process mappings. VGA checked all 4,096 displayed pixels.
The [VirGL window path](../../user/softgl/src/raster/device.rs)
submitted four triangles in one stream on each architecture. Both runs
reported one readback, one direct present, one promotion and no demotions.
These runs preceded [device support for multiple outputs](#multiple-output-device-draws)
and used software for the two-attachment framebuffer draws.
The device checks cover guest readback and presentation fences, with
no native GPU or independent SDL scanout check.

### Offscreen shader depth tests

The [framebuffer probe](../../user/tests/modules/gl_framebuffer.rs)
draws a near quad over the bottom half and a far quad over both halves.
The [depth test](https://registry.khronos.org/OpenGL/specs/gl/glspec46.core.pdf)
compares the value at the fragment's own pixel. In the batch shader
path the strict LESS shortcut used the window's top-down row offset
for an offscreen attachment. The far quad could then compare against
the near quad on the opposite row. Writes used the attachment's
correct offset. The [rasterizer](../../user/softgl/src/raster.rs) now
limits that shortcut to the window and uses the attachment stride,
sample index and depth precision for offscreen comparisons.

A [host regression](../../user/softgl/src/tests/shader.rs) read transparent
black instead of green at (3, 6) before the fix. It now checks both
halves and two depths which become equal in D16. The same 216-check
framebuffer executable failed 32 checks on x64 VGA both before and
after adding indexed blending, with identical output. The x86 guest
also failed those 32 checks before the depth fix.

| Probe | PE SHA-256 |
| --- | --- |
| x64 | `11138095510f58c49f87e8af0c705832e8da699e35f8753577284b38c8fa82f5` |
| x86 | `cb9dd95754135d7d49476be773599edfab2a96c5137dbcf629112c421f5507bc` |

On Windows 10.0.26300.10251 AMD64 at medium integrity, 14 of these
216 expectations failed on both architectures. The regular verifier requires
an all-passing reference. A temporary diagnostic comparison retained
every zero and both exit codes for the same binaries. After the fix,
both VGA guests passed all 216 assertions and exited with status zero.
This means 202 lines matched Windows and 14 differed. Thirty guest
failures became matches. Two more, `depth_mismatch_guard` and `split`,
now pass the assertion but differ from Windows. The focused indexed
blend comparisons passed again on VGA and VirGL for x86 and x64.

| Windows checks returning zero | Expectation requiring separate investigation |
| --- | --- |
| `srgb_clear_mask`, `srgb_draw` | Exact encoded bytes for a masked clear and an unblended draw. |
| `depth_mismatch_guard` | Preservation of destination color after a color and depth blit reports a depth format error. |
| `mrt_default`, `split` | Default draw-buffer selection and independent read and draw bindings. |
| `ds_types`, `ds_float_types`, `ds_s8_type` | Reported component types for stencil and packed depth/stencil attachments. |
| `ds_test`, `ds_wrap`, `ds_blit`, `ds_blit_both`, `ds_split`, `ds_invalid_op` | Stencil operations, blits, separate attachment state and errors. |

### Stencil component queries

[OpenGL 4.6 compatibility](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf)
table 8.21 lists an unsigned eight-bit stencil component for STENCIL_INDEX8,
DEPTH24_STENCIL8 and DEPTH32F_STENCIL8. Section 9.2 describes the query
for a specific attachment. The [provider](../../user/softgl/src/framebuffer.rs)
now returns UNSIGNED_INT for that stencil component. The separate
depth queries return UNSIGNED_NORMALIZED and FLOAT respectively.
A combined component type query still produces INVALID_OPERATION.
The [earlier GeForce observation](#depth-and-stencil-renderbuffers)
differs from both the format table and this Windows driver.

The [renderer regression](../../user/softgl/src/framebuffer/tests.rs)
first read 0x8c17 instead of 0x1405 at the stencil point of a D24/S8
renderbuffer. After the fix it checks redefinition as D32F/S8 and S8,
the color and depth types, a failed combined query and deletion.
All 180 renderer tests passed for x86 and x64.

The following Windows results are from 10.0.26300.10251 AMD64 at medium
integrity, with Intel Iris Xe driver 32.0.101.7088. Each binary ran
unchanged on Windows and DeadOS. The x86 Windows runs used WOW64.

| Probe | PE SHA-256 |
| --- | --- |
| Packed x64 | `1261f24f27381aaa28918dfe2aa0d1b4aa1aef1e5c0857ae43b147f0e1be9ec8` |
| Packed x86 | `13a7a36c8de8a1f7c36b30ffe10f004074a108ca658aa5f0a02b291e86540b6b` |
| Framebuffer x64 | `54bc9bf488f01483a971ae1d7407aa49c1f5b66bdc7a7bfe5a7eb04962a1c7ac` |
| Framebuffer x86 | `7a38101ee3d139ceed260c678e01595b08eacd4712ba1f45e2a50d0354129e38` |

The [packed texture probe](../../user/tests/modules/gl_packed.rs)
queries both aspects, checks the combined error and redefines the
attached texture without rebinding. Run
`python -B scripts/verify_gl.py packed --arch x64 --reuse-build --qemu $qemu`
and repeat with `--arch x86`. Both VGA guests matched all 19 Windows
results, including resource deletion and process cleanup.

The [framebuffer probe](../../user/tests/modules/gl_framebuffer.rs)
changed only the expected type of the three stencil components.
The diagnostic comparison retained each Windows failure and the guest
exit code. On each architecture Windows exited with 11 failures.
DeadOS exited with zero failures and matched 205 of 216 lines.
The three type checks now match. The overall comparison still fails.

An auxiliary x64 Windows build printed the underlying values for
the remaining differences. These are observations of this driver.
The corresponding guest assertions are unchanged.

| Cases | Observed on Windows |
| --- | --- |
| `srgb_clear_mask`, `srgb_draw` | Linear 0.5 produced 187 instead of 188 in blue and red respectively at both sampled pixels. Using 0.502 in a diagnostic run gave 188. |
| `depth_mismatch_guard` | The blit reported INVALID_OPERATION but the destination sample was red instead of green. |
| `mrt_default`, `split` | The window draw buffer was BACK_LEFT instead of BACK. The split read and draw bindings and green readback were correct. Explicitly setting BACK in a separate run returned BACK. |
| `ds_test` | The stencil indices remained 0x37 and 0xd2. The color checks were green and red as expected. |
| `ds_wrap`, `ds_blit`, `ds_blit_both` | Increment wrapped to zero. After decrement the index was still zero. The blits returned 0xffffff00 and 0x00000000, with the same zero stencil byte. |
| `ds_split` | After detaching stencil, the combined object-name query returned the remaining depth name without an error. |
| `ds_invalid_op` | The front and back depth-pass operations both read as ZERO after the invalid operation. |

The expected wrapping and disabled depth behavior follow sections
17.3.3 and 17.3.4 of the specification. Neither enabling a read-only
ALWAYS depth test nor using StencilOpSeparate for both faces resolved
the stencil differences in diagnostic runs. The blits use the result
of the wrap test as input, so these checks alone cannot isolate a
blit defect.

### RGTC textures

[ARB_texture_compression_rgtc](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_texture_compression_rgtc.txt)
defines 4 by 4 blocks with eight bytes per channel. The
[shared BC4 and BC5 decoder](../../user/softgl/src/rgtc.rs) keeps
unsigned samples as UNORM16 and signed samples as fractions with
denominator 127 times 35. This preserves both interpolation divisors,
five and seven. The original blocks stay available for compressed reads.
VirGL samples the CPU expansion as R16G16_UNORM or R32G32_FLOAT.
The latter preserves signed values between taps and mip levels.
Devices missing the required sampler format use software.

The [texture probe](../../user/tests/modules/gl_rgtc.rs) checks mutable
and immutable 2D levels in all four formats, component queries, exact
block reads, replacement, floating-point subimage reads, byte swapping,
short buffers, filtering, a 1 by 1 base level and deletion. The preceding
runtime failed 56 checks with the same x64 executable on VirGL.
At U = 0.21875 on an eight-texel row the red result must be 200 for
unsigned data and 73 for signed data. Rounding the unsigned taps to
bytes first gives 201. Clamping the negative tap first gives 137.
The [GLSL 4.20 probe](../../user/tests/modules/gl_bindings.rs)
redefines the same texture on sampler array element one as unsigned
RGTC1 then signed RGTC2. The two draws must return red 219 then 182.
The [pixel probe](../../user/tests/modules/gl_pixels.rs) also checks
floating-point BGR and BGRA pack order, row stride, untouched padding,
alignment and the exact buffer end.

[OpenGL 4.6 compatibility](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf)
sections 8.5 and 8.7 and appendix C cover format queries and block
updates. This Intel driver omits all four RGTC formats from the
general-purpose compression list. In a separate x64 check it returned
INVALID_VALUE both for an x offset of one and for a 3 by 1 update at
(4, 4) in a 7 by 5 image. The comparison accepts either INVALID_VALUE
or INVALID_OPERATION for the misaligned update and checks the original
texels. It uploads the full 7 by 5 level to exercise partial blocks.
The [renderer test](../../user/softgl/src/tests/texture.rs) separately
requires the specified INVALID_OPERATION for misalignment and accepts
the smaller update that ends at the level boundary. The
[device test](../../user/softgl/src/tests/device.rs) checks missing
format support, a failed second mip upload, handle release and software
fallback. All 211 renderer tests passed on each architecture.

Windows 10.0.26300.10251 AMD64, medium integrity, Intel Iris Xe driver
32.0.101.7088 passed the following WGL checks. The x86 programs ran
under WOW64. The same executables ran on DeadOS using VGA and VirGL.

| Probe | Checks | PE SHA-256 |
| --- | ---: | --- |
| textures x64 | 141 | `9c2699ed61899f690cc92a1432b6a34b693049e51874db69a94fab7381eb0a40` |
| textures x86 | 141 | `a951dcd2b0f69217c9fc964ee2379737638f5cb64ea3b04c1862be96ac037874` |
| pixels x64 | 67 | `40f41cdc9b12206a08c29254a3ad62f92cd37796c69631a0f99e21cd4ff1f785` |
| pixels x86 | 67 | `32218cdfd0fd5aa045b3018e99a8e5f8e2a9ce120ac4a500caf0086ccca66521` |
| bindings x64 | 75 | `5f1c57c72160b7aa5f8ed5cfd7c2e2e51de60d15a018e08d18a38c8c09ce0598` |
| bindings x86 | 75 | `a10391f22c1b3d14fec20ba74709cc9d3a27a0b04ff52a13996cc15c229b7dd9` |

Both guests matched each Windows result and released the process.
VGA also matched all 64 by 64 displayed pixels. VirGL reported one
direct present, one promotion, no demotions and no device failure per
run. The two architectures produced identical device counts.

| Probe | Submissions | Triangles | Clears | Reads | Textures |
| --- | ---: | ---: | ---: | ---: | ---: |
| textures | 37 | 74 | 1 | 44 | 18 |
| pixels | 1 | 4 | 0 | 1 | 2 |
| bindings | 4 | 10 | 0 | 4 | 4 |

The sixteen new fixed-function draws add twelve uploads. Point and
linear filtering share the original image, then replacement and the
mip tail each require a new copy. The first draw now promotes the
window before the following clear. On both texture runs local QEMU
loaded libvirglrenderer and igxelpicd64. Its Windows 3D engine running
time increased across the samples containing RGTC output. These
process counters include other QEMU work and cannot time individual
draws. The VirGL checks cover guest readback and presentation counters.
SDL scanout and native Intel execution remain unverified.

The shared decoder and texture cache also passed unchanged VirGL
comparisons on both architectures for Direct3D 9Ex (94), 10 through
11 (349) and 12 (360). The 10 through 11 probe measured 106 sampled
triangles and 47 uploaded levels per API. The 12 probe counted 132
textured draws and eight software draws.

### Red and RG textures

[ARB_texture_rg](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_texture_rg.txt)
defines the red and red-green base formats. R8 and RG8 store one and
two normalized color channels respectively. Unlike luminance, red
does not replicate to green or blue. An absent alpha component reads
as one. The [sampler](../../user/softgl/src/texture.rs) expands both
image data and border taps before filtering, as specified by
[OpenGL 4.6 compatibility](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf)
section 8.14.2. The fixed-function REPLACE mode preserves fragment
alpha. A border that cannot be represented by the device uses the
software sampler.

The [attachment regression](../../user/softgl/src/framebuffer/tests.rs)
initially failed with INVALID_VALUE on the first R8 definition. It now
checks uploads, masked draws, clears and both blit filters for texture
and renderbuffer destinations. A separate sampler test checks a
half-texel border blend and REPLACE alpha. A two-sample texture test
writes only sample zero, reads each sample separately and checks the
resolved color. All 183 renderer tests passed on both architectures.

The [WGL probe](../../user/tests/modules/gl_textures.rs) uploads RGBA
to R8, replaces one red texel and checks pack padding. An invalid
unsized RG storage request leaves the texture mutable. The valid RG8
allocation has two levels. The probe generates and reads the last
level, compares texture component sizes and types with framebuffer
sizes and renders with red writes disabled. The two textures must then
sample as red and yellow. The following RGBA update must leave the
first half red and turn the second half green.

Windows 10.0.26300.10251 AMD64, medium integrity, Intel Iris Xe driver
32.0.101.7088 passed 65 checks on each architecture. The x86 executable
ran under WOW64.

| Probe | PE SHA-256 |
| --- | --- |
| x64 | `d4e6987d5b11b67716217e918d3c4f27ff592ea789356dccf2139bcf7d96a557` |
| x86 | `82c99cb7caf089abe7f61d1c142e9670c7f3af6ee85b89353b20245c789327d6` |

The same executables matched all 65 lines on VGA and VirGL in both
guest architectures, including deletion and context teardown. VGA
also matched all 4,096 displayed pixels after presentation.
The VirGL verifier required two submissions, eight triangles, four
texture uploads, two reads and one direct presentation. All four window
draws stayed on the device. The offscreen framebuffer writes used the CPU. Windows QEMU
loaded libvirglrenderer-1.dll and Intel igxelpicd64.dll 32.0.101.7088.
The VirGL checks cover guest readback and presentation fences.
Independent SDL scanout and native hardware remain unverified.

The [framebuffer comparison](#stencil-component-queries) used the
same two executables and Windows references as the stencil checks.
Both guests reproduced their previous 216 results exactly. The same
11 differences from the Intel driver still fail the comparison.
The separate [indexed blending](#indexed-blending) runs for the
Direct3D target alpha change matched all 22 Windows results in each
VirGL guest.

### Offscreen color draws

[Framebuffer objects](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_framebuffer_object.txt)
can use texture levels or renderbuffers for color. The [offscreen path](../../user/softgl/src/raster/device/offscreen.rs)
first supported one linear color output in slot zero and now handles
[multiple outputs](#multiple-output-device-draws). It can also test and write
[D16 and D32F depth](d3d11.md#virgl-depth-formats) as well as
[D24 and eight-bit stencil](d3d11.md#packed-depth-and-stencil).
Depth and stencil can be enabled independently. When both tests
are active the device path requires 24-bit depth.
It borrows a separate device surface from the window for
one immediate command or array draw. Projection, clipping, primitive
queries and transform feedback execute once. A replay budget and the
frame packet size bound the number of triangles retained at a time.

The [sRGB checks](d3d11.md#virgl-srgb-sampling) also sample an encoded
pair and a DXT5 block into a linear offscreen attachment.

The attachment stays in OpenGL row order. The provider uploads top-down
BGRA to the device and reverses the rows again on readback. The color
write mask excludes missing channels. A complete transfer commits the
result before another call can sample, replace or detach that image.
An unsupported program or failed transfer replays only rasterization
against the original attachment. Scissored draws preserve the rest of
the image. The retained window color and depth remain independent.

The [texture probe](../../user/tests/modules/gl_textures.rs) draws a
strip into each of R8 and RG8 using destination alpha, then masks red
and draws four immediate triangles. Only RG8 can store the green writes.
A second strip samples the RG8 image into the lower row of RGBA8 using
[blend factors](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf)
from table 17.2. With destination alpha 128 and alpha writes disabled
the expected color is (128, 128, 0, 128). One more draw replaces only
the upper right texel with (0, 255, 255, 0).

Windows 10.0.26300.10251 AMD64 at medium integrity passed all 67 checks
on Intel Iris Xe driver 32.0.101.7088. The x86 run used WOW64.

| Probe | PE SHA-256 |
| --- | --- |
| x64 | `55a05ffc97623e862a265c8121743bd757828de861e43cb517a84c8a80d08e22` |
| x86 | `eaa152a5d6e7f9e21b9fcdc615afa7c9561bab105cfd6e06cfc726fc6e0191c8` |

Both guests matched all 67 results on VGA and VirGL, including process
cleanup. VGA matched all 4,096 displayed pixels. VirGL reported ten
submissions, 20 triangles, ten reads, four texture uploads, one window
promotion and one direct presentation. Eight submissions covered 12
offscreen triangles. The offscreen and window draws shared the RG8
upload. The comparison checks correctness and device use. The cost of
transferring the color plane for each batch remains unmeasured.

The first two [renderer regressions](../../user/softgl/src/tests/device.rs)
failed before the change because no device surface was created. All
186 tests passed on both architectures afterward. The tests cover
surface creation, write, submission and read failures, preservation of
masked bytes, GLSL sampling, precision fallback, renderbuffer resizing,
sRGB conversion and release of both surfaces.

The broader [framebuffer comparison](#stencil-component-queries)
retained the Windows failures. Each VirGL guest returned the same
216 individual results as the earlier VGA run and exited with zero
failures. The comparison still fails on the same 11 Intel differences.
Both [indexed blending](#indexed-blending) runs matched all 22 Windows
results. Their multiple-output draws retained the software path and
their four window triangles shared a single device submission.
Local Windows QEMU used libvirglrenderer with Intel igxelpicd64.dll
32.0.101.7088. These runs verified guest readback and presentation
fences. Independent SDL scanout and native hardware remain untested.

### Multiple-output device draws

The [OpenGL compatibility specification](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf)
describes fragment output arrays in section 15.2.3 and draw buffer routing
in section 17.4. Fixed-function color and `gl_FragColor` broadcast.
`gl_FragData` and linked names each select a draw slot. Section 17.3.2
uses output zero for the compatibility alpha test even when the draw
buffers route only later locations.

The [framebuffer renderer](../../user/softgl/src/raster/device/offscreen.rs)
uses one device color plane. It submits a pass for each writable slot,
including slots after a gap. Each pass gets the linked color expression,
the slot's write mask and blend state, and the original destination.
The positions and initial depth and stencil bytes are the same in
every pass. Only the last pass returns the shared plane. Device counters
count the actual passes and triangles. Extra transfers make the cost
of this approach dependent on target size and count.

All colors stay in temporary storage until every pass succeeds. A failed
read or an unsupported shader expression in a later slot leaves all the
original planes available for software replay. The device specializer
requires any discard condition to work for each selected output.
Program draws using the fixed alpha test with a writable nonzero output
use software. Sample-count queries, multisample storage and sRGB writes
with conversion enabled also use software.

The [renderer tests](../../user/softgl/src/tests/device/outputs.rs)
first found no device submissions for either sparse routing case.
They now check slots one and seven, different row strides, ignored
and masked outputs, output-zero alpha rejection, an unsupported later
expression, failure on the last packed read and release of the scratch
surface. Both architectures passed all 200 SoftGL tests.

The [original location probe](#explicit-shader-locations) retained all 35
Windows results on both VirGL guests. The same binaries previously
reported one window submission with four triangles. Each now has three
submissions, eight triangles and three color reads. The [indexed blending](#indexed-blending)
binaries retained all 22 Windows results on both guests. Each had
nine submissions, 12 triangles and nine reads. The four offscreen
immediate triangles each used two passes.

The expanded [location probe](../../user/tests/modules/gl_locations.rs)
attaches a D24S8 texture, clears stencil to five and tests for equality
before incrementing. It checks every pixel of two 64 by 64 textures
and every packed word. A scissored 45 by 38 rectangle must have
transparent yellow in one attachment, opaque magenta in the other,
depth 0x400000 and stencil six. The untouched region must retain
transparent red, maximum depth and stencil five.

Windows 10.0.26300.10251 AMD64 at medium integrity passed all 39 checks
with Intel Iris Xe driver 32.0.101.7088. The x86 process ran under WOW64.

| Probe | PE SHA-256 |
| --- | --- |
| x64 | `af8c16f80b5bb5b0c74b9f7d86109bc3ffca0bfed9035dfd6113bd5688953b8a` |
| x86 | `e16ac1796278af96032b0823dc909b2f01cfc230071c11750d481454843b87f7` |

Both guests matched all 39 results on VirGL and standard VGA, including
process cleanup. The VirGL runs each recorded five submissions,
12 triangles, six reads, one promotion and one direct presentation.
VGA also matched all 4,096 displayed window pixels. The [texture probe](../../user/tests/modules/gl_textures.rs)
matched all 76 Windows results on VirGL with 21 submissions, 42 triangles,
28 reads and six texture uploads per architecture.

The broader [framebuffer comparison](#stencil-component-queries) still
failed on the same 11 Intel differences. Both VirGL guests reproduced
all 216 previous guest lines and exited with zero failures. The images
contained the expected probe, runtime and kernel. Windows QEMU loaded
libvirglrenderer-1.dll and igxelpicd64.dll 32.0.101.7088. These checks
cover guest commands and readback. Native Gen6 execution, independent
VirGL scanout and performance remain unverified.

Reproduce the focused comparisons with
`python scripts/verify_gl.py locations blend textures --arch x64 --virgl`
and repeat with `--arch x86`. Omit `--virgl` for standard VGA.

### Uniform buffer checks

The [framebuffer probe](../../user/tests/modules/gl_framebuffer.rs)
includes a [GLSL 1.40 uniform buffer test](../../user/tests/modules/gl_uniform.rs).
Its 80-byte block spans both stages. A row-major mat2 shears the
quad. A signed array index selects the color. An ordinary uniform
multiplies the result. The test checks the block's size, stage flags,
member types, offsets, strides and names, including truncation.
It binds a range at byte 256, rejects a zero size and an invalid
binding, then changes to a whole-store binding. A subrange update
and two storage replacements affect subsequent draws without a
second bind. Deletion clears the generic and indexed bindings.

The x64 PE with SHA-256
`aa0df97d8b3b0a73b682e7e1c4ad973bb05c73d0b2d139fdfb9912478c054b2f`
ran without elevation on Windows 10.0.26100.8457 with a GeForce
GTX 1650 SUPER, driver 32.0.16.1088. Both the ordinary runtime
(kernel `bdf0b815da39498a`) and the reference tile runtime in QEMU
standard VGA matched all 132 results, including the 20 new checks.
Both processes released their mappings. The ordinary runtime also
matched the 89 shader and 53 instancing results.
Use `python -B scripts/verify_gl.py framebuffer --reuse-build`
after building and add `--coverage reference` for the second run.

The second block holds a scale and a bias. The CPU resolves these
operands at draw time and fits RGB planes for the Gen6 pixel program.
The test halves the slope and adds a quarter to red, then moves
that adjustment to green. Each image checks all 128 by 128 pixels.
Before the change the replay test observed zero color submissions.
Afterward both draws used six tiles each and matched the independent
integer expectations. The 60 softgl tests cover layout mismatches,
mapped and undersized storage, relinking, name reuse and ordinary
uniform operands.

The combined image with kernel `bdf0b815da39498a` and SHA-256
`fe86c7a42ca0217d6345c7ab17eca2ec272e8b4aa1deb90b31f5b2731358aec4`
passed all 1,135 expected results in QEMU with software fallback.
The dialog closed with Enter and cleanup passed. The host ran 117
driver and replay checks. Physical Gen6 execution remains unverified.

The layout and binding rules follow the
[Khronos uniform buffer specification](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_uniform_buffer_object.txt).

### Indexed queries and compatibility capture

The [query implementation](../../user/softgl/src/query.rs) now allows
primitive and stream overflow queries at four indices. Ordinary begin,
end and query-state calls use index zero. Query results belong to a
context. A deleted active name can be reused before the old count
finishes. Its old result is discarded. The two Boolean occlusion
targets can share a name and use the exact sample test. The WGL
provider adds `glCreateQueries`, `glBeginQueryIndexed`,
`glEndQueryIndexed`, `glGetQueryIndexediv` and both 64-bit result getters.
Results remain synchronous and counters remain 32 bits or Boolean.

[OpenGL 4.6 compatibility](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf)
sections 4.2, 13.3 through 13.5 and 17.3.5 define the behavior.
The [Khronos header](https://raw.githubusercontent.com/KhronosGroup/OpenGL-Registry/main/api/GL/glext.h)
defines the signatures and constants. In triangle capture, each quad
contributes two triangles. Each triangle has an independent buffer
capacity check. The rasterizer still receives the original quad with
its provoking vertex and edges. A quad strip retains the most recent
pair of shader outputs. Polygons use the existing triangle fan.

Before the change the [host test](../../user/softgl/src/tests/feedback/queries.rs)
for active name reuse and the [assembly test](../../user/softgl/src/tests/feedback.rs)
for quad capture both failed with `GL_INVALID_OPERATION`. The previous
x64 VGA guest stopped at `glBeginQueryIndexed=0`. After the change
both MSVC targets passed 305 SoftGL tests. The tests include reusing
a deleted query name before ending its old counter, all four stream
indices, cross-target occlusion conflicts, exact vertex order for the
chosen triangulation, and an overflow followed by a successful capture
during the same query.

The [extended replay probe](../../user/tests/modules/gl_replay_queries.rs)
ran on Windows 10.0.26300.10251 AMD64 at medium integrity with Intel
Iris Xe Graphics 32.0.101.7088, natively and under WOW64. The same
executables and unchanged Windows results were used for each guest
configuration. The probe checks the triangle areas and guard words
without requiring a particular diagonal. It also checks a five-vertex
range receiving two triangles, which must keep only the first three
vertices.

| Binary | SHA-256 |
| --- | --- |
| x64 replay probe | `4065d7f3a3c5cd1bacf72f3feb1d62aa32ee32ee0d56efb5aff34f23d27febf0` |
| x86 replay probe | `e8e4b35c93a3c9fb9da052b99849f01bea53ca19e6a6a72fdb3f5009aa6057aa` |
| Kernel | `47f0aeed07fda25aad02e29a7571301e9a254cbc9651c9e625d24ac2c83be4b5` |
| x64 runtime | `71336e4f43ffbc5f77635c05cd6ad342622714382458972095da3650407eb843` |
| x86 runtime | `1c8ef6fb9f2cf07c3d4c84d0ab5f89fdbb8c71d0c9d0ea0f69426d01c544c9e4` |

The [verifier](../../scripts/verify_compositor.py) counts five Intel
observations separately. In addition to the [two replay differences](#transform-feedback-objects-and-replay),
the following results differed on both Windows architectures.

| Case | Intel driver on this build | Required guest result |
| --- | --- | --- |
| Reuse an `ANY_SAMPLES_PASSED` name for the conservative variant | `GL_INVALID_OPERATION` | The second query succeeds |
| Begin a second generated-primitive query with an active name at a different index | Succeeds | `GL_INVALID_OPERATION` without changing either slot |
| Draw two triangles while capture is paused after writing one | Both overflow results are one | Both are zero |

On the x64 reference, an isolated draw of one triangle into five
records set neither the overflow result nor an error. Adding an
incomplete pair left the result unchanged. Adding the two paused
triangles set overflow despite the written count remaining one.
The probe ends the unexpected second active query on drivers that
allow it before comparing subsequent counters.

On both architectures the replay probe matched 68 of 73 Windows
results and passed all five separate specification checks on VGA,
Debian VirGL and Windows VirGL. All six sessions retired the process
mappings. The [earlier shader probe](../../user/tests/modules/gl_shader.rs)
matched its 89 Windows results on both VGA guests, including the 2,048
surviving samples after fragment discard and zero after depth rejection.

VGA and Debian VirGL checked all 4,096 displayed pixels. The latter
used QEMU 10, Mesa 25.0.7 llvmpipe and the GTK capture described
[below](#transform-feedback-objects-and-replay). All 284 x64 and 282
x86 traced control fences completed. Each session included 78 command
submissions and 24 transfers from the host, including desktop activity.

Windows QEMU used `libvirglrenderer-1.dll` and `igxelpicd64.dll`. Its
process 3D engine counts rose from 2,776,988 to 6,601,738 on x64
and 141,069 to 4,451,448 on x86. These include the desktop. The Windows
runs checked application readback without an external window capture.

Each VirGL run counted four generated triangles while replaying the
captured positions. The frame recorded one submission, four triangles,
one readback, one direct present and no demotion or failure. Primitive
accounting and capture remain on the CPU. The device rasterized the
replay. Occlusion queries still use software rasterization. The replay
commands in the following section run the expanded probe.

### Transform feedback objects and replay

The [WGL entry points](../../user/win32/src/graphics_api/programmable/feedback.rs)
cover object management, pause and resume, named buffer bindings and
queries, and all four count-based draw calls. The reference interfaces
are in the [Khronos extension header](https://registry.khronos.org/OpenGL/api/GL/glext.h).
See [ARB_transform_feedback2](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_transform_feedback2.txt),
[ARB_transform_feedback_instanced](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_transform_feedback_instanced.txt)
and [OpenGL 4.6 compatibility, sections 13.3 and 23](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf).
The reported GL version and extension list are unchanged.

The [object implementation](../../user/softgl/src/arrays/feedback/objects.rs)
keeps the previous count until the next successful end. Only a primitive
that fits in every output advances the count and offsets. While paused,
each object retains the recording program, even after a context switch.
The [renderer tests](../../user/softgl/src/tests/feedback/objects.rs)
cover relinking and deletion, context teardown, separate append offsets
and replay after overflow. A shared buffer test in the implementation
checks that the old store survives name reuse until its last binding
goes away.

The [replay probe](../../user/tests/modules/gl_replay.rs) stopped at
`glGenTransformFeedbacks=0` on the previous x64 VGA guest. The reference
machine ran Windows 10.0.26300.10251 AMD64 at medium integrity with Intel
Iris Xe Graphics 32.0.101.7088. Each Windows run (native x64 and WOW64)
used the same executable as its guest runs. The [verifier](../../scripts/verify_compositor.py)
reused the unchanged Windows output for each architecture.

| Binary | SHA-256 |
| --- | --- |
| x64 replay probe | `39c665b2182320163f02b08991bab39d7abc063ac658106c7866a6ca56b00bc7` |
| x86 replay probe | `ddae7dfaadceb2ee96e2c3c2c0e8f2660ad6bb0b83bf85d45225af4931f5e28e` |
| Kernel | `47f0aeed07fda25aad02e29a7571301e9a254cbc9651c9e625d24ac2c83be4b5` |
| x64 runtime | `6a750a0f80097bbb8bd7cc96ffc1c051f5638d97609a2b5eb19d530bb6855160` |
| x86 runtime | `cdc270bd23a05f38b1a69530b761483472d2d7cc1e8e9448fe33768b4e9706f2` |

Each guest matched 44 of 46 Windows results and retired the process
mappings. The probe checked two independent captures, both guarded
96-byte position ranges, wrong-program resume, attempts to
relink or delete while paused, and replay using the current vertex
array. Replaying two triangles with two and three instances generated
ten primitives. Two driver observations were checked separately.

* On this Intel driver, `glTransformFeedbackBufferBase` changed the
  generic binding to the named buffer. DeadOS had to preserve the
  prior binding under section 13.3.2.
* The Intel driver counted two generated triangles for stream one
  after a vertex-only capture. DeadOS had to generate zero under
  section 13.3.3 because only stream zero held output.

Both VGA runs and both Debian VirGL runs verified every displayed
pixel of the 64 by 64 red and green halves. The Debian VirGL runs
used QEMU 10 with Mesa 25.0.7 llvmpipe and a private GTK window
capture. All 276 x64 and 266 x86 traced control fences completed,
including 78 submissions and 24 transfers from the host per session.
Those totals include the desktop.

Windows QEMU used `libvirglrenderer-1.dll` and `igxelpicd64.dll`.
The process 3D engine counters increased from 3,445,203 to 13,358,710
(x64) and 179,059 to 11,187,996 (x86), including desktop work. These
runs checked application readback without an external window capture.
On both hosts each VirGL replay frame reported four triangles, one
submission, one read and one direct present with no demotion or failure.
The vertex shader and capture ran on the CPU. The device consumed
the resulting positions on replay.

All 301 SoftGL tests passed on both MSVC targets, including the 16
feedback tests. Both release builds passed the PE contract check.
On each VirGL host the same runtimes reproduced the [indexed storage](#indexed-buffer-bindings)
and [compute](#opengl-compute-dispatch) results on each architecture.
The earlier VGA [instancing probe](#transform-feedback-checks) again
produced 132 passing guest assertions on each architecture. Each result
matched the earlier guest. A diagnostic comparison retained the nine
existing Windows differences (`tf_second` and four each for `s3tc_tail` and `s3tc_alignment`).

The first x86 VGA instancing and x64 Debian compute runs timed out
waiting for the first probe result during concurrent runs. Retrying
the same images with less load completed both checks. The cause of
each timeout remains unresolved.

After building, run these commands for x64 and repeat with `--arch x86`.
`$qemu` names a VirGL-capable QEMU binary.

```powershell
python scripts/verify_gl.py replay --reuse-build --arch x64
python scripts/verify_gl.py replay --reuse-build --arch x64 --virgl --qemu $qemu
```

### Transform feedback checks

The [instancing probe](../../user/tests/modules/gl_instances.rs) includes
[25 transform feedback checks](../../user/tests/modules/gl_feedback.rs).
Before implementation the guest failed to resolve
`glTransformFeedbackVaryings`. The same x64 PE with SHA-256
`c6206289dfe4a65d065fda7cb5ec5896f5b6616b0fa53def04ab71363639c2b3`
ran without elevation on Windows 10.0.26100.8457 with a GeForce
GTX 1650 SUPER, driver 32.0.16.1088. Both the ordinary runtime
(kernel `bdf0b815da39498a`) and the reference tile runtime in QEMU
standard VGA matched all 78 Windows results and released the process
mappings. Run `python -B scripts/verify_gl.py instances --reuse-build`
after building and add `--coverage reference` for the second run.
The ordinary runtime also matched 89 shader and 132 framebuffer results.

A vertex-only GLSL 1.40 program captures the vertex and instance IDs
and `gl_Position` from two four-vertex triangle strips. Readback checks
all 12 interleaved records and the guard regions around the 288-byte
range. Both primitive queries return four. Rasterizer discard leaves
the blue background intact across a clear and draw. The probe checks
missing storage, invalid alignment, nested capture, changing programs,
rebinding, a mismatched primitive mode and ending twice.

After relinking with a fragment shader and separate outputs, only
five positions fit. Both triangles render, but only the first fits
in both output buffers. Readback checks both stores and counts two
generated and one written primitive. A subsequent draw fetches
positions from the captured range and checks pixels inside and outside
the smaller triangle. Duplicate and missing outputs fail to link.

The 64 softgl tests include off-clip positions, line loops, indexed
restart, mapped storage and query lifetime. In the Gen6 replay test,
a discarded fan first fills six 32-byte records without a tile
submission. A later draw fetches those positions and submits six
tiles to the Intel pixel program. All 128 by 128 pixels match the
expected color ramp. The vertex stage and capture run on the CPU.

The combined image with kernel `bdf0b815da39498a` and SHA-256
`3a2a30697811824cba71e36328ca080b072a4fd5f889bb91e906cbc3eb9c97ba`
passed all 1,160 expected results in QEMU with software fallback.
The [Direct3D results](d3d11.md#raw-buffer-compute) include the
optional compute flag kept clear on DeadOS. Raw writes ran on the CPU
after both Intel sampler paths fell back. The dialog closed with
Enter and cleanup passed. The host ran 117
driver and replay checks. Physical Gen6 execution remains unverified.

See the [OpenGL 3.1 specification](https://registry.khronos.org/OpenGL/specs/gl/glspec31.pdf)
sections 2.11.6, 2.15, 2.16 and 3.1 and the
[Khronos declarations](https://registry.khronos.org/OpenGL/api/GL/glcorearb.h).

## OpenGL 1 renderer

On the same QEMU profile, open Run with Win+R and enter the following
command with the local archives installed.

```text
C:\ioquake3.x86_64.exe +set cl_renderer opengl1 +set com_introplayed 1 +map q3dm1
```

The loader logged `renderer_opengl1_x86_64.dll` and `opengl32.dll`.
The 640 by 480 window showed textured geometry, the sky and HUD. Arrow
keys changed the view. Escape opened the in-game menu over the scene.
Escape again resumed rendering and the opposite arrow changed the view
back. Without the map argument the client reached its CD-key entry screen.
No key was entered. Alt+F4 unloaded the renderer and both processes exited
with status zero and retired mappings. An earlier run using only
`+set cl_renderer opengl1` also displayed the opening cinematic.

The private image SHA-256 was
`6f155bb873b0ad4e4e21819b09c524fe434632b3712de2b344c02bd51d14abaa`.
The packaged client, OpenGL 1 renderer and SDL matched the original files.
The image used an isolated build with the changed graphics sources and
the earlier system snapshot to preserve concurrent work. The current
runtime tree also passed release cargo check for both PE architectures.
Guest runs covered AMD64 only.

The fixed-function build added 53 exports. Its version string read
`1.1 DeadOS experimental fixed-function subset (incomplete)`. This
identifies the API subset tested here. It does not establish conformance.
Dynamic lookups for `wglShareLists` failed on that build and the client
continued with its own context. The later [sharing probe](#context-creation-and-sharing)
exercises the new export separately. See [provider limits](../../user/CONTRACTS.md) for the
remaining restrictions. References included the Windows SDK 10.0.26100.0
gl.h declarations, the [OpenGL 1.1 specification](https://registry.khronos.org/OpenGL/specs/gl/glspec11.pdf)
and Microsoft's [texture upload](https://learn.microsoft.com/en-us/windows/win32/opengl/glteximage2d)
and [indexed drawing](https://learn.microsoft.com/en-us/windows/win32/opengl/gldrawelements) contracts.

### Pixel draws, zoom and framebuffer copies

The x64 and x86 Win32 providers implement
[glDrawPixels](https://learn.microsoft.com/en-us/windows/win32/opengl/gldrawpixels),
[glPixelZoom](https://learn.microsoft.com/en-us/windows/win32/opengl/glpixelzoom)
and [glCopyPixels](https://learn.microsoft.com/en-us/windows/win32/opengl/glcopypixels).
Before the change both forwarders and runtimes lacked all three SDK
10.0.22000.0 gl.h names. The new binaries each expose 253 of the 336
SDK GL names, up from 250. Both forwarders still expose nine WGL names.

[OpenGL 2.1](https://registry.khronos.org/OpenGL/specs/gl/glspec21.pdf)
sections 3.6.4, 4.3 and 5.4 distinguish the input to a draw from the
source of a copy. The [unpacker](../../user/win32/src/graphics_api/pixels/layout/draw.rs)
checks the unpack buffer range, datum alignment and row layout.
A [display list](../../user/softgl/src/rectangle.rs) retains the converted
pixels. A stored copy reads the selected framebuffer on each replay.
It snapshots the source before opening the destination, including for
overlapping rectangles. Neither operation moves the raster position.

[Rasterization](../../user/softgl/src/raster/pixels.rs) assigns centers
on a shared edge to the rectangle that includes it as a lower or left
boundary. Negative factors reflect the image. Depth input takes the
captured raster color. Stencil writes bypass ordinary fragment tests
and use the front write mask and scissor. Packed updates also respect
the depth write mask.

On a [device window](../../user/softgl/src/raster/device.rs) with integer
zoom and origin, eligible byte-color draws use a nearest-filtered
texture and two triangles. Replaying a list can reuse the immutable
texture. Deleting the list before submission defers release of its
texture until the stream drains. Other cases use runs of equal values
with the existing triangle and masked clear paths. This initial build
read copies through CPU memory. The later [VirGL path](#virgl-color-snapshots)
keeps eligible color copies on the device.

The [probe](../../user/tests/modules/gl_rectangle.rs) ran at medium
integrity on Windows 10.0.26300.10251 AMD64, Intel Iris Xe Graphics
32.0.101.7088. Each final binary produced one Windows reference reused
for all guests.

| PE | Probe SHA-256 | Checks |
| --- | --- | ---: |
| x64 | `c1c35a37ef885cd08fca12633ebfa07581fc84ced7faa44d049f2f187aa0ed16` | 39 |
| x86 under WOW64 | `ade90bb6a403337c0800178b1d264e5178d531085c645a512221b378a0c322ec` | 39 |

Both reference runs rejected a short buffer, a misaligned packed offset
and a mapped buffer. The last row of the valid image ended exactly at
the end of its buffer. The probe replaced and deleted that storage,
then replayed the captured image at positive, negative and fractional
zoom. It changed a source pixel between calls to a compiled copy.
Full-frame readback checked all 4,096 pixels, including byte-swapped
RGB565, BGRA and float inputs. Further checks covered depth rejection,
masked stencil, one-bit stencil input and a compiled two-color strip.

**Packed depth and stencil differed on the Windows driver.**
[EXT_packed_depth_stencil](https://registry.khronos.org/OpenGL/extensions/EXT/EXT_packed_depth_stencil.txt)
specifies the stencil transfer path with both planes. The test supplied
`40000099` and `60000055` with both masks writable. Windows reported
no error but left both source words at the clear value `ffffffa0`.
Copying them produced `00ffffff` at both destinations. A separate x64
run reproduced this with the depth and stencil tests enabled and
disabled. The [verifier](../../scripts/verify_compositor.py) reports
these two cases separately and requires both original words after
draw and after copy in the guest.

The kernel, x64 runtime and x86 runtime hashes were
`5e764bf6e1d2378cac3782ca7190159f6c670872a2a813d66baa28b383fec979`,
`5167a30119c19d9a5aebde93f5b7efc693f1c071ac020f2a43a7ed25d2aca9cc` and
`eafa021397b34c24814c842a066c21112db9986f34a6a468719ad5fe66991c4f`.
Image inspection verified the probes, kernel, runtimes and GL forwarders.
The Win32 export checks and all 268 SoftGL tests passed on both
architectures. The [host pixel tests](../../user/softgl/src/tests/pixel.rs)
include boundary centers, overlap and allocation overflow. The
[attachment tests](../../user/softgl/src/framebuffer/tests.rs) check
independent read and draw selections and write masks. The
[device tests](../../user/softgl/src/tests/device.rs) cover deferred
texture release and a failed source read.

VGA, Windows VirGL and Debian VirGL each matched 37 of 39 Windows
checks on both architectures and passed both packed-word checks.
Each process exited with zero and retired its mappings. Each VirGL
run recorded 12 submissions, 66 triangles, seven texture uploads,
three clears, 11 reads, one promotion, one fenced direct present,
no demotions and no device failure. The [bitmap regression](#raster-positions-and-bitmaps)
matched all 37 previous Windows checks on the same six configurations
with unchanged device counts. VGA and the Debian GTK GL runs under
Xvfb verified all 64 by 64 displayed pixels for both probes. Windows
VirGL checked the application readbacks and front samples. Each QEMU
process loaded libvirglrenderer-1.dll and the Intel OpenGL driver and
showed increasing 3D engine running time. Debian used Mesa llvmpipe.

The checks do not cover every transfer type, multisample edge or
shader combination. Color-index input, pixel maps and nondefault
transfer scales and biases remain unsupported. Native Gen6 hardware
was not tested.

### VirGL color snapshots

The [rectangle probe](#pixel-draws-zoom-and-framebuffer-copies) uses
the same x64 and x86 binaries and Windows references as above. On
both architectures the new path changed the following VirGL counts.

| Per run | Initial build | With device copies |
| --- | ---: | ---: |
| Color reads | 11 | 9 |
| Texture uploads | 7 | 5 |
| Device snapshots | 0 | 2 |
| Draw submissions | 12 | 12 |
| Triangles | 66 | 66 |

Each replay of the compiled copy flushes preceding source writes and
copies a 4 by 4 region into a separate BGRA texture. The second replay
observes the intervening white pixel. The [pixel draw](../../user/softgl/src/raster/device.rs)
reverses the texture's vertical coordinate and retains its handle until
submission. In the [recording transport](../../user/softgl/src/tests/device.rs)
an overlapping copy with negative zoom checks ordering, coordinates,
binding and delayed release. Unavailable snapshots allow a CPU read.
Device failure reports GL_INVALID_OPERATION without replay.

All 271 SoftGL tests and the Win32 export check passed on each
architecture. The guest used the [same kernel and runtimes](d3d12.md#retained-color-copies)
as the Direct3D 12 probe.
VGA, Intel-backed Windows VirGL and Debian VirGL with Mesa llvmpipe
each matched 37 of 39 Windows observations in both architectures. The two
packed depth and stencil differences above were unchanged. All six
runs verified process cleanup. VGA and Debian GTK GL checked every
displayed pixel. Both VirGL hosts recorded a fenced direct present,
one promotion, no demotions and no device failure. Window color
snapshots require a BGRA sampler. Offscreen reads and depth or stencil
copies still use CPU memory.

### Flat shader inputs

The [compiler](../../user/softgl/src/shader/compile.rs) accepts
`flat out` in the vertex stage and `flat in` in the fragment stage
from GLSL 1.30. It requires flat integer outputs in
[1.30](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.1.30.pdf#page=38)
and [1.40](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.1.40.pdf#page=39).
[GLSL 1.50](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.1.50.pdf#page=38)
and [3.30](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.3.30.pdf#page=36)
place that requirement on integer fragment inputs. The
[linker](../../user/softgl/src/shader.rs) also checks type, array
length and interpolation qualifiers across the two stages, following
[GLSL 4.30 section 4.5](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.4.30.pdf#page=79).

[OpenGL compatibility section 13.6, table 13.2](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf#page=561)
selects the provoking vertex. With the default convention this is
the last vertex of each strip triangle. The [rasterizer](../../user/softgl/src/raster.rs)
copies its original words to the clipped polygon before triangulation.
Clipped lines retain the original endpoint's flat values. Scalar
shading bypasses interpolation for those slots and supplies zero
gradients. The [device path](../../user/softgl/src/shader/specialize.rs)
can use them as constants, including words with NaN bit patterns.
The CPU still selects the vertex, performs clipping and evaluates
constant expressions. Changing the provoking vertex convention and
general per-fragment integer execution on the GPU remain unsupported.

The previous x64 VGA image reported `flat_integer_link=0`.
Three x64 [host tests](../../user/softgl/src/tests/flat.rs) initially
failed. They exercise clipping, mixed interpolation, array elements,
read-only inputs and mismatched stage declarations. A fourth test
uses a flat index to select a different 32-bit buffer texel on
consecutive device triangles. Both MSVC targets passed 330 SoftGL
tests. The release runtimes passed the PE contract check.

The [probe](../../user/tests/modules/gl_intattrib.rs) draws two
instanced strips with both top vertices above the clip volume.
The fragment shader checks the signed vertex index and −16,777,217
along with four unsigned words. The instance selects red or green
by comparing 16,777,217 and 16,777,218. All 4,096 pixels must match.
The references came from Windows 10.0.26300.10251 AMD64 at medium
integrity with Intel Iris Xe Graphics 32.0.101.7088.

| Program | SHA-256 | Cached reference |
| --- | --- | --- |
| x64 | `2ac7db5e5233c0b9a346bdf041b87f4904ba167d967c9f7bc9004dad1f7f9ab8` | `intattrib-f8fcf3256bfd66a41d7a.txt` |
| x86 under WOW64 | `bb211708d0454f35ff710f5045260495e018821de747ac46018d547582095e9e` | `intattrib-0c393bb91eff2d069690.txt` |

The ISO checks compared the embedded kernel, both runtime and OpenGL
DLL pairs and the test executable with the build inputs. The buffer
texture regression reused both [reference executables](#integer-buffer-texels)
without recompiling.

| Artifact | SHA-256 |
| --- | --- |
| Kernel | `47f0aeed07fda25aad02e29a7571301e9a254cbc9651c9e625d24ac2c83be4b5` |
| x64 runtime | `c29ea205f3690b3bba6f202f79ee8da673f4fffb87362be94274010d59437b6b` |
| x86 runtime | `cd2c21eabe42c0a99699e651239679a2ff33d7805df0c9d5fc8607a802e4f8bd` |
| x64 integer inputs ISO | `4d3574e30000f3256e536faee8a7ff00b07784be7e84b871ae54e674b0beaaa6` |
| x86 integer inputs ISO | `2cb2c044fcf17cc6e31fdf6beb8901e1cb53dfaf319e0f2b0851bad5cead6e6f` |
| x64 buffer textures ISO | `d94fab58ddd79b5465f3ac16992024c165bf89cd006451ad2f1ffa533e914a1b` |
| x86 buffer textures ISO | `90c172c5d5d764043573fce8aa735653264288a71e03f7ca2d3c93add7c5a99d` |

On the combined builds, the [verifier](../../scripts/verify_compositor.py)
compared the results individually and checked process cleanup. Both
architectures ran on VGA, Debian VirGL and Windows VirGL. VGA and
Debian VirGL also matched all 4,096 displayed pixels. The three
differences across the two probes were the previously recorded
[unsigned uniform conversions](#integer-uniforms) and
[range detachment](#buffer-textures). Each has a separate guest
assertion.

| Probe | Windows matches per run | VirGL submissions | Triangles | Readbacks |
| --- | ---: | ---: | ---: | ---: |
| Integer inputs | 62/64 | 6 | 26 | 6 |
| Buffer textures | 38/39 | 5 | 14 | 5 |

Each VirGL run promoted once and presented directly once, with
zero demotions, texture uploads or snapshots. The two clipped
strips account for six triangles in the integer input probe.
Debian used Mesa llvmpipe. Windows QEMU loaded libvirglrenderer
and Intel `igxelpicd64.dll` 32.0.101.7088. The 3D engine counters
below measure each entire QEMU process in 100 ns units.

| Probe | ABI | Debian fences completed | Windows 3D engine start | Windows 3D engine end |
| --- | --- | ---: | ---: | ---: |
| Integer inputs | x64 | 310 | 1,005,931 | 10,248,863 |
| Integer inputs | x86 | 308 | 603,670 | 11,508,303 |
| Buffer textures | x64 | 324 | 172,364 | 11,854,320 |
| Buffer textures | x86 | 294 | 258,593 | 10,920,279 |

Debian VirGL also matched 87/87 Windows results for x64 bindings
(`bf332e1ea621532167bf`) and 31/32 for x86 compute
(`4e3f6f08b1b11294c095`). The latter passed its separate
[high-bit readback check](#opengl-compute-dispatch) and the device
checks for direct unsigned and indirect unsigned and float dispatches.

### Integer uniforms

The [setters and getters](../../user/win32/src/graphics_api/programmable/uniform.rs)
follow [glUniform](https://registry.khronos.org/OpenGL-Refpages/gl4/html/glUniform.xhtml),
[glProgramUniform](https://registry.khronos.org/OpenGL-Refpages/gl4/html/glProgramUniform.xhtml)
and [OpenGL 4.6 section 7.14](https://registry.khronos.org/OpenGL/specs/gl/glspec46.core.pdf#page=195).
This adds 20 entry points for signed three- and four-component vectors
and unsigned vectors of two through four components. Current and named
setters accept components or arrays. The [program](../../user/softgl/src/shader/uniform.rs)
checks the type, location and count before reading client memory.
Readback checks capacity for a complete element before writing results.
A failed relink retains the current executable for current-program
updates. Named updates require a successful link.

Both graphics stages keep integer data as 32-bit words. The
[std140 loader](../../user/softgl/src/shader/blocks.rs) uses the same
layout and integer representation in both, including vector arrays.
The [shader tests](../../user/softgl/src/tests/integer_uniform.rs)
check the scalar slot following a three-component vector, partial
array writes, signed limits, words with NaN and negative zero
bit patterns, bounded reads, relink and per-fragment shifts.

For the [device path](../../user/softgl/src/shader/specialize.rs),
the CPU evaluates integer instructions whose operands are constant
across a triangle. It uses the same operations as the interpreter.
The resulting branches can select a vertex color or swizzle before
VirGL submission. Fragment-coordinate-dependent integer operations
still require the interpreter. [Integer buffer texels](#integer-buffer-texels)
use the same register representation. These changes do not raise the
advertised OpenGL or GLSL version.

The expanded [WGL probe](../../user/tests/modules/gl_intuniform.rs)
stopped at `glUniform3i=0` on the previous x64 VGA guest. The
Windows references came from Windows 10.0.26300.10251 AMD64 at
medium integrity, using Intel Iris Xe Graphics 32.0.101.7088 for
x64 and WOW64. Both used all 32 bits for shader execution. The
[verifier](../../scripts/verify_compositor.py) counts two readbacks
separately, extending the [compute observation](#opengl-compute-dispatch).

* The Intel unsigned getters returned zero for the tested uint values
  with bit 31 set. DeadOS checks the original words, including
  `0xffffffff`, `0xff000000`, `0x80000001` and `0x80000000`.
* The Intel float getter returned -1 for the unsigned value
  `0xffffffff`. DeadOS checks the nearest binary32 value, 2³².
  The second component 16,777,217 rounded to 16,777,216 on both.

All 324 softgl tests passed on each architecture. The [probe](../../user/tests/modules/gl_intattrib.rs)
now checks five draws of two instanced strips. Two of these draws
use vector arrays, a block shared by the vertex and fragment shaders
and named writes to a bound or unbound program. The second draw swaps
red and green through a single bit in the fragment uniform. Readback
compares every pixel of each 64 by 64 frame before presenting the final
red and green halves.

All six comparisons on VGA, Debian VirGL and Windows VirGL retired
the process mappings and matched 60 of 62 Windows results on each
architecture. Both separate readback checks required the guest values
above. The four VirGL runs each recorded five submissions, 20 triangles,
five reads and one direct present with no demotions. VGA and Debian
VirGL verified all 4,096 displayed pixels. The Linux verifiers allowed
extra time for key delivery under load. A private copy captured the
GTK client area for the VirGL comparison with Mesa llvmpipe.

Debian traces completed all 272 fences on x64 and 324 on x86,
including 82 fenced 3D submissions each across the guest desktop.
Windows QEMU loaded libvirglrenderer and Intel igxelpicd64.dll
32.0.101.7088 on both runs. Per-process 3D engine time increased.
These counters include desktop work. The Windows VirGL verifier
used application readbacks and counters without a desktop capture.

Three additional Debian VirGL runs matched all displayed pixels.
The x64 binding probe matched 87 of 87 Windows results. The x86
compute probe matched 31 of 32 and completed the direct uint,
indirect uint and indirect float submissions. The x64 buffer
texture probe matched 34 of 35. The remaining cases were the
existing high-bit compute query and range detachment checks.

| Binary | x64 SHA-256 | x86 SHA-256 |
| --- | --- | --- |
| WGL executable | `7d4961fcadd1c643c588a17bc57da694cc57471bfd79b478f272df609b52d323` | `c40d6fbdcc4f6a7f213c42d3e59c0d8ad4c7538b427d560b3947c3564f350662` |
| Runtime | `405700137300dfb86839a08b8df16320e284ff18e346fbafbe2001ecd1fbe19b` | `8a1acd85f3dda9c2ea2a5fdcdc4ab869f11022eeac502ae8ab797536d62f0aa1` |
| Guest ISO | `bdea7e3bd761ee8108ac9f8eda210ce3c3ac744505d77516ad5ef9a3cb452ca9` | `25baeeb50294690787ac187c9c6c5dda679d6727beff935d5c32d03a75e1e176` |

Both images contain kernel
`47f0aeed07fda25aad02e29a7571301e9a254cbc9651c9e625d24ac2c83be4b5`.

### Current attributes and attached shaders

OpenGL [3.1 section 2.7](https://registry.khronos.org/OpenGL/specs/gl/glspec31.pdf#page=36)
defines the component counts, types and default values. All 28 missing
short, double, integer vector and normalized forms now use the same
floating current attribute state. The I forms retain their separate
integer path. The current context uses the signed normalization
rule in [OpenGL 4.6 section 2.3.5](https://registry.khronos.org/OpenGL/specs/gl/glspec46.core.pdf#page=47)
and the existing vertex array decoder, matching this Windows driver.
Zero stays zero. The older GL 3.1 equation 2.2 for current attributes
would give a positive offset at zero. There is no separate legacy
conversion mode.

[GetAttachedShaders](https://registry.khronos.org/OpenGL/specs/gl/glspec31.pdf#page=246)
reads the live attachment list. The probe checks empty and truncated
results, optional count, negative capacity, shader and invalid names,
untouched outputs on errors, pending deletion and detachment from
a current program marked for deletion. A separate unit test deletes
a shader held by two programs and verifies final collection.

On Windows 10.0.26300.10251 at medium integrity, Intel Iris Xe
32.0.101.7088, the first shader probe failed the normalized uint
vector check. Reading the four components on both architectures
for 0, 858993459, 2576980377 and UINT_MAX gave 0, 0.2000001072883606,
0.6000003218650818 and 1.0000004768371582 with no error. The probe
retains that exact observation as a separate marker. DeadOS must
return the binary32 representations of 0, 0.2, 0.6 and 1.
The comparator excludes the separate marker from the match count.

The same x64 probe e24f471e6ba2b0cd failed on the previous runtime
a26581ee754c5b83 at glGetAttachedShaders, exit 253, trace u996hbow.
It then passed with runtime 1bf5533c92ea1017, trace 5c8mquuh.
The x86 probe e9b79fb4d91e5a1a passed with runtime 705a229d728c63d2,
trace 0qc9ygn7. Each checked 129 matching results, the separate
uint endpoint and process cleanup on kernel ff7636db64dcbbef.
These are API and pixel checks without VirGL attribution.

```powershell
foreach ($arch in @('x64','x86')) {
    py -3 -B scripts/verify_gl.py shader --arch $arch --reuse-build --qemu $qemu --trace-dir target/gpu-evidence
    py -3 -B scripts/verify_gl.py locations intattrib --arch $arch --reuse-build --virgl --qemu $qemu --trace-dir target/gpu-evidence
}
```

The [VirGL regression traces](d3d11.md#resident-conditional-selection)
also exercise current values in a shader drawing two adjacent quads.
One translation uses double input and two color slots use normalized
unsigned bytes and direct shorts. All 4,096 pixels and both selected
front-buffer colors matched. The locations probes matched 39 checks
each, with five submissions, 12 triangles, six explicit reads and
one direct presentation. The integer input controls matched 62 each
plus two separately checked unsigned uniform differences.

### Integer vertex inputs

The [integer entry points](../../user/win32/src/graphics_api/programmable/vertex.rs)
follow [OpenGL compatibility section 10.2](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf#page=414)
for the current values and [section 10.5](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf#page=454)
for signed and unsigned queries. The [slot zero restriction](#vertex-input-checks)
remains. Cross-type reads of current values have no defined result.
The [array path](../../user/softgl/src/arrays/vertex/format.rs) reads the
six pure integer formats without normalization. Both sources supply
32-bit components to the vertex stage.

[GLSL 1.30](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.1.30.pdf#page=36)
permits integer vertex inputs. The [compiler](../../user/softgl/src/shader/compile/integer.rs)
tracks vector width and signedness through swizzles and casts.
The [interpreter](../../user/softgl/src/shader/integer.rs) executes
integer operations directly on the bits. Signed right shifts extend
the sign. Unsigned right shifts fill with zeros, as defined in the
[operator rules](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.1.30.pdf#page=55).
The CPU runs the vertex shader. VirGL can rasterize its results
when the fragment stage and draw state meet the existing device limits.

The [probe](../../user/tests/modules/gl_intattrib.rs) reached
`glGetVertexAttribIiv=0` on the previous x64 VGA guest. The
[array](../../user/softgl/src/arrays/vertex/tests.rs) and
[shader](../../user/softgl/src/tests/integer_vertex.rs) regressions
also failed before the change. They check unaligned fields, component
extension, scalar broadcast, low bits above 2²⁴, integer operators,
invalid programs and exact transform feedback words.

The probe exercises 20 setters, both integer query types and error
paths that preserve output buffers. It reflects six active inputs,
then draws two instances per readback. The first two frames use
context values across a VAO switch and differ by one unsigned scalar.
The last frame reads interleaved integer attributes at a 32-byte
stride and retains the scalar from context state. Each readback
checks all 4,096 pixels. The three expected images are solid red,
solid green, then red on the left and green on the right.

All 320 softgl tests passed on x64 and i686 MSVC. Both runtime
release builds passed the PE contract check. Each test image contained
the reference executable, kernel, both release runtimes and OpenGL
providers. Windows references came from build 10.0.26300.10251 at
medium integrity in x64 and WOW64, Intel Iris Xe Graphics 32.0.101.7088.

| Build | Windows reference | Probe SHA-256 |
| --- | --- | --- |
| x64 | `7005c630d0b4e5cf881f` | `8d958cfe662bd3fdab2177d6ba6b3631891cbf8ffc80456d4a48d0cba3a68e1b` |
| x86 | `7bf9126c5e5f0861df3a` | `25efc85493ed933e973e5231fb5ccdbd9af518f1254c9f6b93c2fde740cc2668` |

All six completed comparisons matched 38 of 38 results, exited with
zero and retired their mappings. VGA and Debian VirGL captures matched
every displayed pixel of the 64 by 64 window. The first x86 Debian
VirGL attempt reached the desktop but timed out waiting for the
first probe result. Retrying the identical ISO with longer delays
between automated keystrokes passed. The timeout cause is unresolved.

The [device checks](../../scripts/verify_compositor.py) required
three submissions, twelve triangles, three reads, one promotion,
no demotions or uploads and one direct present per VirGL run.
Windows QEMU 11.1.0 loaded `libvirglrenderer-1.dll` and `igxelpicd64.dll`.
Host 3D engine running time increased for both QEMU processes.
Debian QEMU 10.0.13 used Mesa llvmpipe 25.0.7. Each trace showed
80 SUBMIT_3D and 26 TRANSFER_FROM_HOST_3D commands. All tracked fences
retired, 262 for x64 and 322 for x86.

The regression runs used the same release runtimes. The only
differences were the previously recorded [buffer texture range](#buffer-textures)
and [feedback and query cases](#transform-feedback-objects-and-replay).
All three VirGL regressions matched the displayed frame, presented
directly and reported zero demotions.

| Probe | Guest | Windows reference | Exact matches |
| --- | --- | --- | ---: |
| Shader | x64 VGA | `09f02ef3b82f14b90996` | 89/89 |
| Vertex bindings | x86 Debian VirGL | `ebeec8564b5a9eb7f8a4` | 47/47 |
| Buffer textures | x64 Debian VirGL | `2662c346a2fc37496f6f` | 34/35 |
| Feedback replay | x86 Debian VirGL | `467330b0ef26748b8419` | 68/73 |

### Integer buffer texels

[OpenGL 4.6 section 8.9, table 8.16](https://registry.khronos.org/OpenGL/specs/gl/glspec46.core.pdf#page=259)
defines the component types and default channels. The [GLSL buffer overloads](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.4.60.pdf#page=188)
take a signed texel index. The [compiler](../../user/softgl/src/shader/compile.rs)
keeps the coordinate and size as integer words. The [view](../../user/softgl/src/texture/buffer.rs)
checks the sampler type and reads a complete texel using the
[vertex decoder](../../user/softgl/src/arrays/vertex/format.rs).
Signed integers extend with their sign bit, unsigned integers with zero.
The [device path](../../user/softgl/src/shader/specialize.rs) retains
all 32 bits when specializing a constant address, even for words that
would be nonfinite as floats. A varying address stays in the interpreter.

Before the fix, three x64 [host checks](../../user/softgl/src/tests/buffer_texture.rs)
failed. They cover component formats and missing channels, both
shader stages across an update and deletion, and neighboring
fragment addresses. Both MSVC targets then passed all 326 SoftGL
tests. The expanded [probe](../../user/tests/modules/gl_texbuffer.rs)
linked on the previous x64 VGA guest but failed `texbuffer_words`
and `texbuffer_words_retained`. The two Windows references came from
Windows 10.0.26300.10251 AMD64 at medium integrity using Intel Iris Xe
Graphics 32.0.101.7088.

| Program | SHA-256 | Cached reference |
| --- | --- | --- |
| x64 | `59ebf239d5ceadf188b7b023a1e80d3784d34b4e416e7dbc3ac798a7205573df` | `texbuffer-ad3ef7886cb71e06febb.txt` |
| x86 under WOW64 | `6bdf308d824379b4dfa0b1ef518bae419a2738332df898866737b48d67326419` | `texbuffer-0ca0735a91f1b62a20c2.txt` |

The vertex shader checks RGB32I at offset zero, including −16,777,217,
both signed limits and the implicit alpha of one. The fragment shader
checks RGBA32UI at offset 256, including `0x7f800001`, `0xff800000`
and `0xffffffff`. Changing 16,777,217 to 16,777,216 between two
draws must leave the left half red and turn the right half green.
Deleting the buffer name leaves the new value visible across the next
full draw. Each readback checks all 4,096 pixels.

The [verifier](../../scripts/verify_compositor.py) matched 38 of 39
Windows results in each of six runs, with one separate [detach
check](#buffer-textures). Both architectures retired all process
mappings on VGA, Debian VirGL and Windows VirGL. VGA and Debian
VirGL also matched all 4,096 displayed pixels. The ISO check compared
the embedded kernel, both runtime and OpenGL DLL pairs and the
architecture-specific executable with the build inputs.

| Artifact | SHA-256 |
| --- | --- |
| Kernel | `47f0aeed07fda25aad02e29a7571301e9a254cbc9651c9e625d24ac2c83be4b5` |
| x64 runtime | `d9f6e21c50272b07d86c2cbd6a572f4aebdc603ae4ba9dc1f9e54ccd628be363` |
| x86 runtime | `f33864fcccf86db5f08356b216af60e3423c27f6bdb26602348b8ad07278ebef` |
| x64 ISO | `9d062b2bd96973fa600fd47b1a69923d24fa5721002c09bbd1cfb185f0a6cb35` |
| x86 ISO | `631de251f39ace9a035f894f590753bbef2a61167b6e8b67de0b4438234412ec` |

All four VirGL runs submitted 14 triangles in five batches, read back
five times and presented directly once, with one promotion and no
demotions, texture uploads or snapshots. The CPU resolved the buffer
reads and evaluated the integer expressions. VirGL rasterized the
resulting colors. Debian QEMU with llvmpipe completed all 326 x64
and 320 x86 traced fences. Windows QEMU loaded virglrenderer and
Intel `igxelpicd64.dll` 32.0.101.7088. Per-process 3D engine time
rose from 1,019,831 to 4,502,174 on x64 and 103,462 to 4,164,078
on x86, in 100 ns units. These counters cover the whole VM.

### Buffer textures

[OpenGL 4.6 section 8.9 and table 8.16](https://registry.khronos.org/OpenGL/specs/gl/glspec46.core.pdf#page=257)
define the buffer range, texel count and 33 internal formats.
[ARB_texture_buffer_object](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_texture_buffer_object.txt)
and [ARB_texture_buffer_range](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_texture_buffer_range.txt)
describe the original binding and byte ranges. See also the
[registry declarations](https://registry.khronos.org/OpenGL/api/GL/glcorearb.h)
and the [GLSL overloads](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.4.60.pdf#page=183).

The [probe](../../user/tests/modules/gl_texbuffer.rs) stopped at
`glTexBuffer=0` on the previous x64 VGA image. It produced 35 results
on Windows 10.0.26300.10251 AMD64 at medium integrity with Intel Iris Xe
Graphics 32.0.101.7088, both natively and under WOW64.

| Program | SHA-256 | Cached reference |
| --- | --- | --- |
| x64 | `bcf5d1b28b1533210918034edfdba65e137e8b3fdb8574a8e79affb84c9b5e32` | `texbuffer-2662c346a2fc37496f6f.txt` |
| x86 under WOW64 | `c0eeed20ed6f6ea33c4140e76de1e582c994facec8a5cc731b56056a2a18913b` | `texbuffer-c35c8357dfeb90163612.txt` |

The Intel driver reported R8 on a newly created buffer texture. A
whole-buffer view accepted an empty store and followed the subsequent
16-byte and 272-byte allocations. With a zero buffer name and negative
offset and size, Intel returned `GL_INVALID_VALUE` and kept the old
range. Section 8.9 requires ignoring the range on detach. The
[verifier](../../scripts/verify_compositor.py) checks that the guest
clears the store, width, offset and size without an error.

Both MSVC targets passed 313 SoftGL tests. The
[buffer texture tests](../../user/softgl/src/tests/buffer_texture.rs)
cover all formats, bounds after a store shrinks, rejected replacements,
deletion and name reuse across shared contexts, simultaneous sampler
types, coordinate and version checks, and reads that vary per pixel.
The latter stay in the interpreter. For a constant address, the CPU
resolves the live texel at triangle submission. The
[device path](../../user/softgl/src/shader/specialize.rs) retains the
resulting colors across subsequent edits.

The same executables and cached references ran against each of the
following images with the existing kernel. The fixture check compared
the embedded runtime, OpenGL provider and probe bytes with their inputs.

| Artifact | SHA-256 |
| --- | --- |
| Kernel | `47f0aeed07fda25aad02e29a7571301e9a254cbc9651c9e625d24ac2c83be4b5` |
| x64 runtime | `27c8b80e6dfb89938ac9eb38a33198947291b9dd688e3ecf737c834c20522fba` |
| x86 runtime | `989c75408cd1af6dcaae242cc3bef2dbf998e47e8d5817ce76f7475d25a62fce` |
| x64 ISO | `18b02adb87349d108e8f339f3655c165c56f9b6c5168359775647a9ddab6bf2f` |
| x86 ISO | `fd78dfbd167e5c3ee72986826d45c2ef317447d84b17ee1bb843db774809d055` |

On VGA, Debian VirGL and Windows VirGL, both architectures matched
34 Windows results, passed the separate detach check and retired their
process mappings. After deletion of the buffer name the fragment
shaders read the unsigned and normalized views. Vertex shaders read
the first four updated texels of the whole buffer and the four texels
at byte offset 256. The probe checked all 4,096 pixels after each
fragment draw and after the two vertex draws, then checked both
halves of the presented window with `GetPixel`.

All four VirGL runs recorded eight triangles, three submissions, three
readbacks, one promotion, one direct present and zero texture uploads,
demotions or failures. VGA and Debian VirGL also matched all 4,096
displayed pixels externally. Debian QEMU 10.0.13 used GTK with
llvmpipe. All 284 x64 and 286 x86 traced control fences completed,
including 80 command submissions and 26 host read transfers per run.
These counts include the desktop.

Windows QEMU 11.1.0 loaded `libvirglrenderer-1.dll` and Intel's
`igxelpicd64.dll` 32.0.101.7088. Process 3D engine counts rose from
952,924 to 5,136,103 on x64 and from 146,180 to 4,197,476 on x86.
Those counters also include desktop work. These runs used application
readback and the guest frame report without external display capture.
Buffer storage and address evaluation remain on the CPU.

The x64 VGA shader regression matched all 89 Windows results. On
Debian VirGL the x86 1D texture, x64 buffer storage and x86 feedback
replay probes matched 34 of 36, 74 of 78 and 68 of 73 Windows results
respectively. They passed their existing separate specification checks
and full window comparisons.

### Rectangle textures

The mutable image and parameter checks follow
[OpenGL 3.1 section 3.8](https://registry.khronos.org/OpenGL/specs/gl/glspec31.pdf).
The sampler signatures follow
[GLSL 1.40 section 8.7](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.1.40.pdf).
[ARB_texture_storage](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_texture_storage.txt)
limits immutable rectangle textures to one level. A rectangle has its
own generation on each of 16 programmable units. A rebind preserves
filters. The sampler uses normalized coordinates on the device and
texel units for incoming derivatives. No new extension is reported.

Run `scripts/verify_gl.py recttex rectstream --arch x64 --virgl
--qemu PATH --trace-dir target/gpu-evidence`, then repeat on x86.
The [two probes](../../user/tests/modules/gl_recttex.rs) use Windows
10.0.26300.10251 at medium integrity with the Intel Iris Xe driver
32.0.101.7088. Windows accepted level one for a rectangle definition
and two levels for immutable storage. Separate x64 checks observed
zero error and an immutable level count of two. DeadOS must return
INVALID_VALUE and INVALID_OPERATION respectively. The verifier
excludes these differences from its match count.

The original guest failed eleven rectangle checks in trace
`y3cfat0k` and thirteen compute rectangle checks in
`mw3cc1sw`. The latter used the same executable as below.
With kernel `4b37d4c97381f71c` and the updated runtime, all
four runs drew four triangles in two submissions and presented once
directly. The x64 images used a private copy of the runtime. No
snapshot or demotion was recorded. The counts below are positive
QEMU 3D samples across each VM lifetime on the Intel ICD. Other
guests and builds could be active during these correctness checks.

| Probe | EXE SHA-256 prefix | Windows matches | Trace | QEMU PID | 3D samples |
|---|---|---:|---|---:|---:|
| recttex x64 | ee6858f0c326982d | 16/17 | vn4guqty | 53300 | 8 |
| recttex x86 | 6a8d2f88ae396d3d | 16/17 | _viol_2r | 14160 | 7 |
| rectstream x64 | bfb16592ed854e4f | 17/19 | 7bdh8swr | 2080 | 6 |
| rectstream x86 | af12895dd7b4646f | 17/19 | 2fpf6oe0 | 48924 | 6 |

The host-data case read back the 4 by 2 image and checked two full
64 by 64 draws, including the row change. The stream case used a
512-word uint dispatch, the first eight texels at word 257 and a
four-texel replacement at word 13. Both writes named the same texture.
Each was deferred with zero prior surface reads. Separate scissors
kept the lower half of the first draw and the upper half of the
second. The buffer name was deleted before the second draw. Only
the final frame was read. The stream itself was never read back.
The frame counters recorded zero ordinary texture uploads and one
surface read. The programmable vertex setup still runs on the CPU.

The four standard VGA controls verified all 4,096 displayed pixels
each. The host-data traces were `qze9vrhi` and `at3638ti`.
The compute traces were `bcp40it9` and `4qtx_3pu`.
The latter had no VirGL stream or image markers. These controls
establish software behavior and visible pixels only. The VirGL runs
checked front-buffer pixels and a fenced presentation.

### One-dimensional textures

The initial x64 binding check used only pre-existing imports. On the
previous VGA image, `line_bind=0` was the only failure in six checks.
The same executable passed all six checks on Windows and on the
rebuilt VGA image. Its SHA-256 was
`536513b064d855cc9083cbd2d8dae5aebc311e90ce5ece1e9b7caa4d86c87ca7`.

The new OpenGL 1.1 imports use the APIENTRY declarations from Windows
SDK 10.0.22000.0 gl.h. Microsoft's
[glTexImage1D](https://learn.microsoft.com/en-us/windows/win32/opengl/glteximage1d),
[glTexSubImage1D](https://learn.microsoft.com/en-us/windows/win32/opengl/gltexsubimage1d),
[glCopyTexImage1D](https://learn.microsoft.com/en-us/windows/win32/opengl/glcopyteximage1d) and
[glCopyTexSubImage1D](https://learn.microsoft.com/en-us/windows/win32/opengl/glcopytexsubimage1d)
describe the image, subimage and framebuffer source arguments.
The later entry points follow
[ARB_texture_storage](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_texture_storage.txt),
[ARB_framebuffer_object](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_framebuffer_object.txt)
and [ARB_get_texture_sub_image](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_get_texture_sub_image.txt).
Each level has one row. A subregion read with height zero fails.

The [probe](../../user/tests/modules/gl_line.rs) ran at medium integrity
on Windows 10.0.26300.10251 AMD64 with Intel Iris Xe Graphics driver
32.0.101.7088. Both processes produced the same 36 results.

| Program | SHA-256 | Cached reference |
| --- | --- | --- |
| x64 | `760e910253edd66d4c50715b84b636371b39a46ca13f2f7d6e9d621ba5b310f1` | `line-34052401d071455ee29e.txt` |
| x86 under WOW64 | `36ad7c486f361f50346b30e49204035eb0a3d0285818e19c96000af8a9f1c226` | `line-fe0d22739e0668228c3b.txt` |

On this driver, glTextureSubImage2D on a 1D name and glTextureSubImage1D
on a 2D name both returned GL_INVALID_ENUM.
[ARB_direct_state_access](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_direct_state_access.txt)
requires GL_INVALID_OPERATION for those two effective target mismatches.
The [verifier](../../scripts/verify_compositor.py) checks that exact
guest error separately for each direction. The bound commands still
report GL_INVALID_ENUM for an incompatible target argument.

The checks cover independent bindings, partial updates, overrun rejection,
immutable storage, mip generation, framebuffer attachment and copies.
The first fixed-function draw changes T by 8192 across the window.
The red and green halves must survive that change. Enabling 2D replaces
both halves with blue. Disabling it recovers the 1D image. A GLSL 3.30
fragment shader then samples a blue and yellow 1D texture with 2D enabled.
A display list copies two adjacent window pixels across the center
boundary on replay. The final draw uses that copy after rebinding.
Readback checks all 4,096 pixels after deleting the textures.

Both architectures passed 282 SoftGL tests and the Win32 export check.
The [shader tests](../../user/softgl/src/tests/shader.rs) cover GLSL 1.20
texture1D, scalar textureSize and texelFetch from 1.30, base-relative
levels and conflicting sampler types. The
[texture tests](../../user/softgl/src/tests/texture.rs) retain a deleted
name's old storage in another context and check private default objects.
The forwarders and runtimes each export 258 of 336 GL functions in the
SDK header, up from 254, and nine WGL names. Version claims are unchanged.

Inspection of both fixture images confirmed the probe hashes, both
OpenGL forwarders, kernel
`d1d832c48204c67c6e3d82fdcc7c80d98c477f6fa138dcae3a44752787a47b4c`
and the x64 and x86 runtimes
`e98ad4f90dcccf6c7eb1b1cb8a8ac10fa09f17b82b003c70c238564ffa5ab8df` and
`ca846f985234ef6f025349d2594a8cfefa20e4aca4920e88beb179ebc23028bb`.
Run `python -B scripts/verify_gl.py line --reuse-build --qemu $qemu`
with `--arch x86` for WOW64 and `--virgl` for the device checks.

VGA, Windows VirGL and Debian VirGL each matched 34 Windows results
and both specified errors on each architecture. All six runs retired
the process mappings. VGA and Debian GTK GL under Xvfb also matched
all 4,096 displayed pixels. The Windows VirGL checks used readback.
Each VirGL run reported eight submissions, 13 triangles, two clears,
five reads, one promotion, three texture uploads, two snapshots, one
fenced direct present, no demotions and no failure. Six textured quads
account for twelve triangles. The window copy uses one triangle. The
sampling snapshot flushes the second clear before the final draw.

Windows QEMU loaded libvirglrenderer-1.dll and igxelpicd64.dll
32.0.101.7088. Its 3D engine counter rose from 233450 to 10366683
for x64 and from 418043 to 9110093 for x86. These counters include
desktop work. Debian used Mesa llvmpipe for the host renderer.
The evidence covers the tested VirGL paths. Native Intel execution
and general GLSL acceleration remain open. See the
[texture limits](../../user/CONTRACTS.md).

The [2D copy regression](#framebuffer-texture-copies) used the same
two 38-check executables and cached Windows results as the earlier audit.
All six configurations matched every result, including both subimage
list cases. Each VirGL run retained the previous 22 submissions, 35
triangles, 14 snapshots and zero uploads.

### Framebuffer texture copies

The initial 36-check x64 [copy probe](../../user/tests/modules/gl_copy.rs)
timed out before its first result on the previous guest. Both executables
import glCopyTexImage2D. Both opengl32.dll files in that image lacked
the export. The new forwarders and runtimes each expose 254 of 336 GL functions
in Windows SDK 10.0.22000.0 gl.h, up from 253, plus nine WGL names.
The APIENTRY declarations keep the SDK argument order and widths.

[Microsoft's glCopyTexImage2D documentation](https://learn.microsoft.com/en-us/windows/win32/opengl/glcopyteximage2d)
describes the Windows 1.1 entry point. Its power-of-two and list
restrictions differ from this Intel compatibility context. On both
architectures a 3 by 1 RG8 image succeeded and a compiled list observed
a different binding and changed framebuffer contents at playback.
The [copy implementation](../../user/softgl/src/texture/copy.rs)
uses [OpenGL 4.6 compatibility](https://registry.khronos.org/OpenGL/specs/gl/glspec46.compatibility.pdf)
sections 8.6 and 21.4 for list execution, image selection, numeric
internal format rejection and color encoding checks. The named
glCopyTextureSubImage2D update executed immediately inside GL_COMPILE
on this driver. The bound glCopyTexSubImage2D saw the subsequent
blue window pixels on replay.
DeadOS supports borderless TEXTURE_2D copies.

The probe covers pack and unpack buffers with no storage, four distinct
quadrants at an offset, mip isolation and generation, list replay,
immutable storage, named and bound subimage copies, an alpha-bearing
framebuffer attachment, packed D24S8, invalid arguments and incomplete
read targets. Deleting the final texture precedes readback and swap.
Both Windows programs ran at medium integrity on Windows 10.0.26300.10251
AMD64 with Intel Iris Xe Graphics driver 32.0.101.7088.

| Program | SHA-256 | Checks |
| --- | --- | ---: |
| x64 | `bb49990f1630af27fe0b79cb8c82b95afe3e0c05ca5c5a6509d035e20f716129` | 38 |
| x86 under WOW64 | `ae8a7b509c2dad2de535729beed200411ffcaa56a20c936687906226b18c37ad` | 38 |

The [device path](../../user/softgl/src/texture/capture.rs) snapshots an
in-bounds window rectangle and reverses the rows on a private surface.
One triangle covers the destination. A scissor bounds partial edits.
A single-level sampler gets an immutable view, so a later copy or
deletion cannot change pixels used by earlier draws. First CPU access
reads that surface once and releases it. Unsupported snapshots and
unavailable surfaces use the CPU path. A failed transfer reports an
error. The [recording transport](../../user/softgl/src/tests/device/capture.rs)
checks ordering across edits and deletion, discarded work, allocation
fallback, attachment reuse and failed reads. Both architectures passed
280 SoftGL tests and the Win32 export check.

Image inspection confirmed both probe hashes, both GL forwarders and
kernel `d1d832c48204c67c6e3d82fdcc7c80d98c477f6fa138dcae3a44752787a47b4c`.
The x64 and x86 runtime hashes were
`e4846b05815853f8955b570ac566fd3472032e34fd3183993d588f5b44918de6` and
`5afdc3d18e458c71327237d82b28c9d767148c484fc0ef4942532f012f83f330`.
Run `python -B scripts/verify_gl.py copy --reuse-build --qemu $qemu`
with `--arch x86` for WOW64 and `--virgl` for the device checks.

VGA, Windows VirGL and Debian VirGL matched all 38 Windows results
per architecture, including the front pixels. All six guests retired
the process mappings. VGA and Debian GTK GL under Xvfb also matched
all 4,096 displayed pixels. The GTK run used host window capture.
Each VirGL run reported 22 submissions, 35 triangles, four clears,
13 reads, one promotion, 14 snapshots, no texture uploads, no demotions,
one fenced direct present and no device failure. Ten full copies and
one partial copy account for eleven snapshots. Three further snapshots
supply the sampling views.

With the earlier 36-check binaries, making the partial copy on the
device reduced reads from 12 to 11 and increased submissions from 19
to 20 on both VirGL hosts and both architectures. The final probes add
the named and bound list checks. Each Windows QEMU process loaded
libvirglrenderer-1.dll and igxelpicd64.dll and recorded increasing 3D
engine running time. Debian used Mesa llvmpipe. These results cover
VirGL on those hosts. Native Intel Gen6 acceleration remains untested.

The earlier full-copy build also matched all 141 Windows texture probe
results per architecture on Intel VirGL. The final runtimes repeated
the [rectangle check](#virgl-color-snapshots) on that host. Both matched
37 of 39 Windows observations with the same two packed D24S8 differences
and the same two device snapshots, five uploads and nine reads.

Exploratory x64 Windows runs used different binaries. A format of
0xffff returned GL_INVALID_OPERATION on this driver. DeadOS tests
require GL_INVALID_ENUM for an invalid internal format per section
8.6. Mixing RGBA8, R8 and RG8 definitions across levels of one object
gave unexpected zero texels on Windows. The process also exited with
0xc0000005 during a later conversion of a used color texture to D24S8.
The cause remains unresolved. The 38-check comparison uses distinct
objects for these cases and checks mip isolation with RGBA8 on both
levels. It excludes the 0xffff discrepancy.

### Raster positions and bitmaps

Both Windows providers gained the 24 scalar and vector
[glRasterPos](https://learn.microsoft.com/en-us/windows/win32/opengl/glrasterpos2f)
exports and [glBitmap](https://learn.microsoft.com/en-us/windows/win32/opengl/glbitmap).
The previous x86 and x64 forwarders and runtimes each exposed 225 of
336 GL names from the Windows 10.0.22000.0 SDK gl.h. Each now exposes
250, with nine WGL names. WGL lookup also resolves the 16 glWindowPos
functions and their [ARB aliases](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_window_pos.txt).
The extension string and context version are unchanged.

[OpenGL 2.1](https://registry.khronos.org/OpenGL/specs/gl/glspec21.pdf)
sections 2.13, 3.6.4, 3.7 and 5.4 describe raster position, unpacking,
bitmap drawing and display lists. The [renderer](../../user/softgl/src/bitmap.rs)
captures color and texture coordinates with the raster position. It
copies the addressed bytes of each row at list compilation, including
the partial first and last bytes. It preserves the first bit offset
and normalizes bit order. Replay resolves the destination, depth,
scissor and raster state at execution. Each visible run of set bits
uses two [screen-space triangles](../../user/softgl/src/raster.rs).
Polygon culling, polygon mode and polygon offset do not apply.

The [probe](../../user/tests/modules/gl_bitmap.rs) covers all 24 position
exports, core and ARB window positioning, projection, clipping, movement,
a negative size and an operation inside Begin. Its ten-bit rows skip one
row and eleven bits. The final row ends at the buffer boundary. It checks
a short range and a mapped buffer before recording a bitmap from offset
one. The source buffer is overwritten and deleted before replay. A blue
fill behind the nearer red mask reaches only the holes inside the scissor.
The probe compares all 4,096 pixels, including the green copy, then tests
two swaps, front colors, list deletion and context teardown.

The reference ran at medium integrity on Windows 10.0.26300.10251 AMD64
with Intel Iris Xe Graphics 32.0.101.7088. Each final binary ran once
on Windows, and all guest checks reused that result.

| PE | Probe SHA-256 | Checks |
| --- | --- | ---: |
| x64 | `6dad1ce3be5740c7af0697ad42b97b855443b071b3dfa0badac6f2b07bc3b762` | 37 |
| x86 under WOW64 | `b3d12ce01a9a01b837cc2d59e636b04ec0f1e284240c4d9eac6d3236108049b9` | 37 |

Both guests used kernel `5e764bf6e1d2378cac3782ca7190159f6c670872a2a813d66baa28b383fec979`.
The x64 and x86 runtime hashes were
`9460a088f65fe9a49e2e12950fa0a21714ba945f83dc8a08fea2494cd3023ac3` and
`2dfbc4843dae0f7e51bc10e9e1a39d5bd1e43659e07ab3e242a61ebc0def709e`.
Image inspection verified the probes, kernel, runtimes and GL forwarders.
The Win32 export checks passed for both architectures. Both passed
262 SoftGL tests, including [offscreen depth, lighting, texture capture
and clipped rows](../../user/softgl/src/tests/pixel.rs) and
[device presentation and release](../../user/softgl/src/tests/device.rs).

The initial 35-check probe matched the Windows pixels but failed the
direct presentation check on both VirGL hosts. Its only swap ran
inside WM_PAINT. The [retained frame path](../../kernel/src/process/direct.rs)
returns busy while a paint owns the client, so WGL read the color back.
The final probe checks that fallback with a red and blue frame, then
replays the same bitmap over green and swaps outside the paint.
The [verifier](../../scripts/verify_compositor.py) requires a fenced
direct present for the second swap.

Each architecture matched all 37 Windows results and retired the
process mappings on VGA, Windows VirGL and Debian VirGL. VGA and
Debian GTK GL under Xvfb also matched all 64 by 64 displayed pixels
after the last swap. Both VirGL hosts recorded three submissions,
280 triangles, two clears, two reads, two presents, one direct present,
one promotion, no demotions and no device failure per run. Windows
QEMU loaded libvirglrenderer-1.dll and the Intel OpenGL driver. Each
process showed increasing 3D engine running time. Debian used Mesa
llvmpipe. These runs do not establish native Gen6 acceleration.

A separate x64 Windows observation with all four position components
zero returned a valid position with NaN window coordinates. DeadOS
rejects nonpositive clip W. Raster distance uses absolute eye Z for
fixed-function positions, matching the tested driver. Color-index
rendering, secondary raster color, selection mode, glDrawPixels and
glCopyPixels remain outside this check. Shader combinations and
multisample bitmap coverage have no Windows comparison here.

### Display list offsets and replay

The SDK 10.0.22000.0 gl.h declarations for glCallLists and glListBase
use APIENTRY on both architectures. With the previous runtime the
x64 [list probe](../../user/tests/modules/gl_lists.rs) failed to load.
The serial log identified an unresolved glCallLists import from
opengl32.dll. Neither entry point was in either architecture's
forwarder or runtime export directory.

[OpenGL 2.1 section 5.4](https://registry.khronos.org/OpenGL/specs/gl/glspec21.pdf#page=256)
defines the ten [glCallLists offset types](https://learn.microsoft.com/en-us/windows/win32/opengl/glcalllists).
The [implementation](../../user/softgl/src/display_list.rs) reads the
scalar types in native byte order, sign extends signed offsets,
truncates floats and decodes the two, three and four byte sequences
most significant byte first. The list base belongs to the calling
context. A stored CallLists command owns the offsets, captures the
base when executed and looks up the current list definitions.
Redefining or deleting a child does not require recompiling its caller.
The compiled command and its offset range are discarded together on
failure or deletion. A failed replacement leaves the old list available.

The probe checks each format, initial state, a high unsigned base,
changes to the input array, base changes by the first child, replacement,
deletion and rebasing. It distinguishes a direct call of list zero
from an offset that sums to zero. It checks a negative count, an invalid
type in a compiled list, and a base change between Begin and End.
The observed invalid type is reported on replay. A zero count ignores
the type on this Windows configuration. The [host tests](../../user/softgl/src/tests/display_list.rs)
also exercise individual vertex lists within a primitive, 64 levels
of nesting, a failed redefinition and replay after device rejection.
A [sharing test](../../user/softgl/src/tests/sharing.rs) transfers
the definitions between contexts with independent bases.

The reference ran at medium integrity on Windows 10.0.26300.10251
AMD64 with Intel Iris Xe Graphics 32.0.101.7088. The x64 and WOW64
executables each ran once to produce a reference for that binary
and Windows version.

| PE | Probe SHA-256 | Checks |
| --- | --- | ---: |
| x64 | `d36fb24b701fc270f40ce1f7b6408677c70114057252fffec21f6bc09618cd41` | 53 |
| x86 | `bae1cb25bac8ef5d8c8f90a36a9f9adf1d446ad08c51398be999ee990e51c484` | 53 |

Both Windows runs selected the list at base minus two for a float
offset of -1.875. The specification calls for truncation to -1. The
[comparison](../../scripts/verify_compositor.py) checks the selected
name on both systems and reports the difference separately. A positive
2.875 selects base plus two on both systems.

The kernel, x64 runtime and x86 runtime hashes were
`5e764bf6e1d2378cac3782ca7190159f6c670872a2a813d66baa28b383fec979`,
`25c5fea8193a31fff3288eb69ec4a1f412550289770cb66ca44dd031ce9a032e` and
`6484001cd26ef4ce84da3dccf31fb1b74f2e9639f2f1ba98c8459ccbd0a175eb`.
Each image contained the recorded probe, kernel, runtimes and
opengl32 forwarders for its execution path. The PE export counts
increased from 223 to 225 of the 336 SDK GL names for both architectures,
with nine WGL names. Both architectures passed 257 SoftGL tests and
the Win32 export checks.

On VGA and both VirGL hosts each probe matched 52 of 53 Windows
results, exited with zero and retired its mappings. VGA and the
Debian GTK GL runs checked every displayed pixel of the updated
texture and eight-light frames, 64 by 64 pixels each. The paint
handler issued a relative call for each swap. The Windows VirGL
runs checked application readbacks and counters. Each QEMU process
loaded the Intel OpenGL driver and libvirglrenderer-1.dll and showed
increasing 3D engine running time. Debian used QEMU 10.0.13,
virglrenderer 1.1.0 and Mesa 25.0.7 llvmpipe under Xvfb.

The final three full-frame checks use two separate textured quads.
The first executes during GL_COMPILE_AND_EXECUTE, the second replays
the parent with a reversed normal, and the third uses two GL_2_BYTES
offsets directly. The red half stayed at 204. The green half changed
from 153 to 255 and back. On both VirGL hosts, the first pair added
two assembled ranges and each subsequent pair reused both of them.
Each pair added one resident read. Including the earlier lighting
tests, each run reported three assemblies, 13 reuses, 78 skipped
vertices, 12 resident reads, three resident swaps and zero object
replays. This verifies eligible geometry on VirGL. Physical Gen6
execution remains untested.

Run `python -B scripts/verify_gl.py lists --arch x64 --reuse-build`
after building the x86 and x64 runtimes. Repeat with `--arch x86`
and add `--virgl --qemu $qemu` on a Windows VirGL host.

### Directional lights on resident geometry

The [OpenGL 2.1 lighting equations](https://registry.khronos.org/OpenGL/specs/gl/glspec21.pdf)
in section 2.14 give each enabled light a separate diffuse term.
For directional sources without spot or specular terms, the position
of the vertex drops out. WGL folds the ambient products and emission
into one constant. The [VirGL vertex programs](../../kernel/src/graphics/virtio/virgl/lighting.rs)
transform and normalize the normal once, take a nonnegative dot
product for each direction and accumulate the products using
[Mesa TGSI instructions](https://docs.mesa3d.org/gallium/tgsi.html).
Only the final multiply-add saturates. Averaging directions would
incorrectly cancel two equal lights facing opposite sides of a surface.

The [replay regression](../../user/softgl/src/tests/display_list.rs)
failed at `s.reused_list()` before this change. It now reuses the
mesh, changes the live light mask, rejects submission and checks the
saved lighting result. WGL keeps the 41-word layout for a single
light. In the 97-word layout seven more direction and diffuse pairs
follow the original record. The [kernel tests](../../kernel/src/graphics/virtio/tests.rs)
check the count flag, bounds, nonfinite components, padding, the last
light of every group, geometry reuse and the maximum textured packet
with a full cursor. A second replay test changes from eight lights to
ambient alone while retaining two lists with distinct materials.
Both architectures passed 249 SoftGL tests and the Win32 export
checks. The host kernel suite passed 822 tests with 18 ignored.

The [list probe](../../user/tests/modules/gl_lists.rs) changes light
seven to a (3, 0, 4) direction and compensates its diffuse products for
the 0.8 cosine. With eight lights, the first red contribution pushes
the sum above one. Later negative terms lower it to 0.8. The red and
green halves of the textured quad therefore read 204 and 153. The
probe checks every pixel and samples the displayed window. Reversing
the normal changes the green half to 255. One positional light then
forces general vertex lighting before the directional draw resumes.

The new 23-check binaries ran on Windows 10.0.26300.10251 AMD64 at
medium integrity with Intel Iris Xe Graphics 32.0.101.7088. Their
SHA-256 values are
`9e3e51e112c05481a222f0e3619d176a805d51b27446d3209dc9da2efdc94e73` (x64)
and `fcc283ae0e55d7b8b752aa2d68ed547d83c1bdce7b45ac2def1e597c13244482`
(WOW64). Each guest comparison reused the reference for that binary
and Windows version. The 17-check and 14-check list binaries and
the 73-check lighting binaries retain the hashes in the
[earlier comparison](#fixed-function-lighting-and-materials).
Kernel, x64 runtime and x86 runtime hashes were
`5e764bf6e1d2378cac3782ca7190159f6c670872a2a813d66baa28b383fec979`,
`700ef535ea1296069c3bfef1abb3cc5b57f283d45c47acbb420a0747d54a7591` and
`d1fcdad134bc4d144114ae02ccfe1b47c5961d5670cb993a420639f7af49e958`.

The [verifier](../../scripts/verify_compositor.py) checks accepted
handle submissions separately from skipped assembly. All three list
probes assembled the geometry once. The older two-light probe
previously reused it four times. The additional reuse now covers
the draw with both lights enabled.

| Probe | Reuses | Vertices skipped | Resident readbacks | Direct swaps | Object replays on CPU |
| --- | ---: | ---: | ---: | ---: | ---: |
| Original | 2 | 12 | 2 | 2 | 0 |
| Two lights | 5 | 30 | 5 | 2 | 0 |
| Eight lights | 9 | 54 | 9 | 3 | 0 |

Changing the sampled texture preserves the first swap through a
readback. A full clear replaces the second swap. Changing the normal
transform preserves the third swap through another readback. The
positional draw projects vertices on the CPU before submission and
does not count as a replay of a failed object draw.

The eight x86 and x64 probes matched 254 Windows results on each
configuration and exited cleanly. Windows QEMU ran VGA and VirGL.
The VirGL process loaded libvirglrenderer-1.dll and igxelpicd64.dll
32.0.101.7088. Its 3D counter rose in every run, including desktop
work. The same ISOs ran under Linux QEMU 10.0.13 with GTK GL,
virglrenderer 1.1.0 and Mesa 25.0.7 llvmpipe on Xvfb. Both VirGL
hosts reported the counts above. VGA screen dumps and Linux XWD
captures matched every pixel of the initial red and green frame
and the subsequent eight-light frame. The Windows VirGL comparison
used application readback and window samples. These runs do not
measure per-draw GPU time or verify physical Gen6 execution.

The x64 [large-window test](../../user/tests/modules/gl_present.rs)
matched its 15 Windows checks on both VirGL hosts. Three direct
swaps and one readback completed. Two mouse input commands moved
the pointer within the client and off its left edge. Windows QEMU
reported five cursor moves and 972 erased pixels. Linux QEMU
reported two moves and 432 erased pixels, and the entire 801 by 601
client matched after the moves. Both guests released their backing
storage at shutdown.

The [shared triangle transport](../../user/win32/src/graphics_api/triangles.rs)
also serves Direct3D with an empty group table. The unchanged
[x64 and x86 blend probes](d3d11.md#windows-reference-for-color-modulation)
for Direct3D 10, 10.1 and 11 used the WARP references from the
same Windows build. Each matched 478 checks on VGA and both VirGL
hosts. VGA checked the six 64 by 48 blend frames and the three
resized 600 by 400 frames. The VirGL runs checked readback only.
Both hosts recorded the same two replays as before. They ended
the sparse and reversed target check at 158 submissions and 330 triangles.

To repeat the current probes with freshly built runtimes, run the
following for each architecture on the Windows build host. Remove
`--virgl` and `--readback-only` for the VGA comparison.

```powershell
foreach ($arch in @("x64", "x86")) {
    python -B scripts/verify_gl.py lists lighting --arch $arch --reuse-build --virgl --qemu $qemu
    python -B scripts/verify_d3d11.py --blend --arch $arch --reuse-build --virgl --readback-only --qemu $qemu
}
```

### Directional lighting for immediate and array draws

The [OpenGL 2.1 lighting equation and material rules](https://registry.khronos.org/OpenGL/specs/gl/glspec21.pdf#page=75)
apply to the original vertices. The [provider](../../user/softgl/src/lighting.rs)
shares the directional terms used by [resident geometry](#directional-lights-on-resident-geometry).
At Begin it checks for filled polygons, a constant front material,
one-sided lighting and at most texture unit zero. The CPU projects
positions and the [VirGL vertex program](d3d11.md#virgl-directional-vertex-lighting)
transforms the object normals and applies the enabled sources. For flat
shading every corner uses the provoking vertex's normal. The new
FLOAT_LIGHTING query permits a one in the second row's W component,
preserving the clamped float result through interpolation. Direct3D
continues to request UNORM8 with zero in that component.

The [recorder](../../user/softgl/src/frame.rs) shares the constants
across adjacent triangles only when both state and lighting match.
A material change within Begin and End resolves any pending vertices
against the previous material. This includes the two vertices carried
forward by a strip. Clipping resolves the original colors before
interpolating new vertices. Both cases keep CPU lighting through End.
A missing capability, positional sources, spot or specular terms, fog,
color material, two-sided lighting and unsupported targets use the
existing vertex path. [Transport tests](../../user/softgl/src/tests/device/lighting.rs)
check the encoded normals and compare the fallback packets byte for
byte with a device lacking the floating-point capability.

The [lighting probe](../../user/tests/modules/gl_lighting.rs) adds
three checks to the previous 73. Opposing normal arrays produce
vertex reds of 128.125 and 0.625 in byte units. Each of the 64 rows
must read 127 minus twice the column number, plus one from column
48. Rounding the endpoints first moves that step to column 32.
A modelview scale of two on Z gives red 64 on the left rectangle.
Normalization restores 128 on the right. A material change between
the second and third vertices of an immediate strip produces a smooth
red to green transition. Both gradients compare all 4,096 RGB pixels.

On Windows 10.0.26300.10251 AMD64 at medium integrity the native x64
and WOW64 probes ran on Intel Iris Xe Graphics 32.0.101.7088. The
verifier reused one reference per PE and Windows version. The
previous x64 guest passed the image check but failed the added
requirement for 16 device-lit triangles. Both architectures now pass
all 76 individual checks on Linux QEMU 10 with standard VGA, Linux
VirGL on Mesa 25.0.7 llvmpipe and Windows QEMU with VirGL on Intel.
Both Linux runs also checked all 4,096 displayed pixels. The Windows
host used guest readback and loaded libvirglrenderer-1.dll and
igxelpicd64.dll. All runs checked process cleanup.

The two VirGL hosts agreed on the final frame counters. Each OpenGL
run presented directly and avoided demotion. The Direct3D reruns
used the same probe binaries as the [earlier tests](d3d11.md#directional-lighting-binaries).
The only exception was the known [9Ex spotlight value](d3d11.md#spotlight-reference-and-comparison).
The Linux fence totals include the desktop. Every command with a
fence received its response. The Windows process's 3D engine counter
includes display activity and does not measure isolated lighting time.

| Probe | Matched | Device-lit triangles | All triangles | Submits | Reads | Linux fences | Windows QEMU 3D counter |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| OpenGL x64 | 76/76 | 16 | 32 | 12 | 12 | 344 | 5871953 to 17525746 |
| OpenGL x86 | 76/76 | 16 | 32 | 12 | 12 | 320 | 259758 to 14580794 |
| Direct3D 3 x86 | 168/168 | 12 | 69 | 36 | 36 | 434 | 157276 to 9908526 |
| Direct3D 9Ex x64 | 228/229 | 12 | 213 | 105 | 107 | 831 | 107970 to 7241248 |

[Mesa shader capture](https://docs.mesa3d.org/shading.html) recorded
the same translated vertex program across both APIs, including
normalization, the byte rounding instructions and the final color
selection. Its SHA-256 was
`58011e2191df79368417f2a09df901088f849d0a5c4ee5498039c0f69878ac37`.

With the previous kernel and new x64 runtime, the same OpenGL probe
passed all 76 checks on Linux VirGL. The device rasterized all 32
triangles and lit none. The 233 kernel graphics tests, 333 renderer
tests on each architecture, both Win32 library checks and PE contract
checks passed.

The image checks verified each embedded binary and matched the probe
and Windows version to the saved reference. These are SHA-256 values.

| Component | SHA-256 |
| --- | --- |
| Kernel | `b5d770ae42b20eca336f8e71dcbb1d3e8dac1896e886b6097b346d7017983130` |
| x64 runtime | `976200e6af6925a9a89092a9d4643d83e94d52e5ab3ffbe523abf51c4ae25967` |
| x64 opengl32 | `480facc568c1eaab72701de275f6988dd21878f2439ce77dbbdb28c4fb3a606d` |
| x86 runtime | `14cb9b87d2ab9e8d8dd623bb15f587bb50ca9d7b7d8a9e34d0ed289acb6a4935` |
| x86 opengl32 | `0b9edccefb4ce12e3acc67ffc53b88608dec685b34a4a666d962b0349b76b90e` |

| Probe | PE SHA-256 | ISO SHA-256 |
| --- | --- | --- |
| OpenGL x64 | `cc4334329c2c78683dcc2b51e38706ba9e92e4c4fc185959e729433b9c820d54` | `af3b9bfe288501ae9784ec1b7f7f9f05fd95053dc5954d9088d723e05b9d069b` |
| OpenGL x86 | `391a3f981d749c7860a57963f7004c0ebdab71fbba9af10d8e6711dd23d22fdf` | `b2456f2f7db453825964274efcefd9def4487a71cd0aac1efdd9718b4e40b838` |
| Direct3D 3 x86 | `40b76466cb1610e7892c211a3b55d5d6fe6e1c7753d68cbd6ef76207ce457306` | `fd2645764de081e5372824f1c4f6dfc76d337ebe3e70267dec217d8940dbdf90` |
| Direct3D 9Ex x64 | `a733483dd92512e09729eb1a172f6eb18906e0b5f2725a43a52a0732f660c3fc` | `1bb8d107554315c7a83fa605616e3f4ab97f33ebe5a1c8f686e7b1137230a2d1` |

### Fixed-function lighting and materials

The [lighting probe](../../user/tests/modules/gl_lighting.rs)
uses the Windows SDK 10.0.22000.0 gl.h signatures on x86 and x64.
Thirteen more names are available in both opengl32 providers. They
include the missing integer and scalar light, light model and material
setters, the four light and material getters and glFogiv. Each PE
export directory contained 223 of the SDK's 336 GL names and nine
WGL names. All 232 names forwarded to matching runtime exports. This
leaves 113 missing GL names. No version string changed.

The [light and material state](../../user/softgl/src/lighting.rs)
follows sections 2.14.1 through 2.14.4 of the [OpenGL 2.1
specification](https://registry.khronos.org/OpenGL/specs/gl/glspec21.pdf).
All eight lights start disabled. Light zero alone starts with
white diffuse and specular colors. The provider transforms positions
with the modelview matrix and directions with its linear part at
execution. Display-list compilation copies the vector first. A
nonuniform scale and translation distinguish the two operations.
The [color material](https://learn.microsoft.com/en-us/windows/win32/opengl/glcolormaterial)
checks change the tracked face and override one part of a combined
ambient and diffuse write. Getters preserve adjacent words and leave
the output untouched for invalid parameters and calls inside a primitive.

Before the change, the [alpha test](../../user/softgl/src/tests/lighting.rs)
returned green instead of red. It first draws a red material with
diffuse alpha one and current alpha zero, then a green material with
the alphas reversed. Lighting now supplies diffuse alpha. Further
draws check light addition, emission, positional attenuation, a
spotlight and local viewer specular reflection. At each corner the
point light is 1.5 units away, with both the Lambert term and spot
cosine equal to one third. The expected red channels are 51 with
linear attenuation, 17 with spot exponent one and zero outside the
cone. The final image uses both faces with opposite normals.

Two details of the Intel Windows reference need qualification.

- [glGetLightiv](https://learn.microsoft.com/en-us/windows/win32/opengl/glgetlightiv)
  describes the negative endpoint as the minimum signed integer.
  For color -1 this driver returned -2147483647 on both architectures.
  The signed color conversion in these queries follows that observation.
  Position components use ordinary rounding.
- The initial check expected all four [glMaterialiv](https://learn.microsoft.com/en-us/windows/win32/opengl/glmaterialiv)
  emission components to round-trip. Both Windows probes failed it.
  A separate x64 check traced the mismatch to the fourth component.
  The final probe compares RGB and the trailing guard for emission,
  and all four channels and the guard for diffuse.
  DeadOS retains four components. Emission alpha compatibility on
  other drivers remains unresolved.

The x64 and WOW64 references ran on Windows 10.0.26300.10251 AMD64
at medium integrity with Intel Iris Xe Graphics 32.0.101.7088.
The [verifier](../../scripts/verify_gl.py) reused the same reference
for each PE and Windows version. The table gives SHA-256 values.

| Probe | Checks per PE | x64 | x86 |
| --- | ---: | --- | --- |
| Lighting | 73 | `fbe6cf7a52f74551ca08d2a9cd4b5a7701e616089520f283e5e91b3334a5f73c` | `ec331233316fd8f755b7b03f9265f60f82257c00446ccfbbd6f7a47a24e3275f` |
| Relit lists | 17 | `89c817c648ff72100268e3cc68eb3cad2d79debc4f0c7f41f30488d65ec772e7` | `90efc213aa4aaf5cb2f72197308aaf247cdc3e2829403c1d371ff6bebbc0338a` |
| Immediate | 86 | `912111b28a0db25a2711b3674795ab107ca61d8f36ab8062ffe9d5598f0b7833` | `ccd793d4e0dce4a431cf5f4a4ae86377318279193d6715ff47e342063747f4f3` |
| Matrices | 37 | `ca5286df3ed31055e0444f171692bb861fb15c819792b786a29a903bc46c92e3` | `cd7e32cc453754f3f1c8f6cba4cd234b5808e2ec48954250180e007eecd6a88a` |
| Original lists | 14 | `64175df43fb17b0a6c6c6d84de8875f2cfec532da751a530c15d097a954871dd` | `84536c80c0de89e7649fdbc3f9dd2088cb0d0adf3100af91cdb0af1328c45240` |

Kernel, x64 runtime and x86 runtime hashes were
`9f4a0fec8afe82d62019c68ff2f167b760704f42a7f2924304370fde562a3870`,
`cccd9bfcc57c4cbff54c2e3a0bc9f15dbfe7e1c18c6720e6925f608b575adc31` and
`e9afc3119da511794f4fcc4cfeb6aaae9ab57115ca202372775429f903acf82b`.
The x64 and x86 OpenGL provider hashes were
`91302906303f3ed8ddbcfcd5e01091279ea60170ad9ef4b7f9220a6cb0ecb09a` and
`eb519e4a18132b713cadc9c2f5ac70e9a7f44503dfd889120344ff375e341b20`.

```powershell
python -B scripts/verify_gl.py lighting lists immediate transform --arch x64 --reuse-build --qemu $qemu
python -B scripts/verify_gl.py lighting lists immediate transform --arch x86 --reuse-build --virgl --qemu $qemu
```

Run each architecture with and without `--virgl`. The current
`lists` probe includes the original checks. The original executable
was also tested independently.

The [lighting and list tests](../../user/softgl/src/tests/lighting.rs)
passed on both architectures as part of 247 SoftGL tests. The
alpha regression now returns red. A clipped back-facing triangle
interpolates its own colors, and with flat shading it retains the
color of the clipped-out provoking vertex. Another check submits
all eight lights and then disables only the fourth. The
[replay test](../../user/softgl/src/tests/display_list.rs) rejects
a cached submission and checks the software result with changed
ambient, diffuse and emission terms and both material faces.

In this earlier build, the [list vertex program](../../user/softgl/src/raster/lists/lighting.rs)
used the direction and color of a single directional light in any
slot. Emission, global ambient and light ambient shared the constant
row. Material and light diffuse colors shared the Lambert row. Multiple
lights, positional lights, spots, active specular products and
nonopaque diffuse materials used CPU vertex lighting. Eligible
triangles still use device rasterization. The ordinary lighting
probe used this latter path and reported nine submissions, 24
triangles, nine reads, one direct present and zero demotions on
each VirGL host and architecture.

The [updated list probe](../../user/tests/modules/gl_lists.rs)
retains its textured quad and changes from light zero to light
seven. It enables both lights for one draw and returns to light
seven alone. The extra three readbacks check every pixel. The red
half changes from 153 to 204 and back to 153 while green stays at
204. Both VirGL hosts recorded one assembly and four reuses, skipping
24 vertices. The original probe recorded one assembly and two reuses.

The [compositor verifier](../../scripts/verify_compositor.py) matched
426 results for the current executables on each configuration,
plus 28 results for the original list executables. All processes
exited cleanly. Windows QEMU ran the VGA software path and VirGL
with libvirglrenderer-1.dll and igxelpicd64.dll 32.0.101.7088.
The process-wide 3D counter rose in every VirGL run, including
desktop work. Linux QEMU 10.0.13 used GTK GL, virglrenderer 1.1.0
and Mesa 25.0.7 llvmpipe under Xvfb. Both VirGL hosts ran
byte-identical ISOs and reported matching device counts. VGA and
the private Linux verifier using XWD checked every displayed pixel
of each 64 by 64 window. This does not isolate GPU time per draw
or verify physical Intel Gen6 execution.

The x64 [large-window probe](../../user/tests/modules/gl_present.rs)
reused the 15-result Windows reference for PE SHA-256
`16af0542688c337dbbaa5ff2f400d77371270247b9f7ca781987161d2302d168`.
Both VirGL hosts matched the reference. Each recorded three direct
presents, one readback, five cursor moves and 972 erased pixels,
then released the backing storage at desktop shutdown. Linux also
matched the entire 801 by 601 client.

### Fixed-function matrix operations

The [transform probe](../../user/tests/modules/gl_transform.rs) exercises
the seven previously missing SDK exports for loading double matrices,
multiplying matrices, scaling, rotating and translating. It also calls all
four OpenGL 1.3 transpose commands and their four ARB aliases. The checks
cover noncommuting products with a projective last row, signed scaling,
rotation about a non-unit axis, independent texture stacks, stack restoration,
invalid calls inside primitives and list replay after overwriting the input
array. Each run draws two rectangles, reflects them in projection and then
cancels the reflection in modelview.

```powershell
python -B scripts/verify_gl.py --reuse-build --arch x64 transform
python -B scripts/verify_gl.py --reuse-build --arch x86 transform
python -B scripts/verify_gl.py --reuse-build --arch x64 --virgl transform
python -B scripts/verify_gl.py --reuse-build --arch x86 --virgl transform
```

Windows SDK 10.0.22000.0 um/gl/GL.h supplies the Windows declarations.
Microsoft documents [load](https://learn.microsoft.com/en-us/windows/win32/opengl/glloadmatrixd),
[multiply](https://learn.microsoft.com/en-us/windows/win32/opengl/glmultmatrixd),
[scale](https://learn.microsoft.com/en-us/windows/win32/opengl/glscaled),
[rotate](https://learn.microsoft.com/en-us/windows/win32/opengl/glrotated)
and [translate](https://learn.microsoft.com/en-us/windows/win32/opengl/gltranslated).
[ARB_transpose_matrix](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_transpose_matrix.txt)
specifies the input and query order. The provider keeps single-precision
matrices. The optional imaging color matrix is unavailable.

An initial regression test for GL_TRANSPOSE_TEXTURE_MATRIX returned no
integer values. The previous integer query buffer held eight entries.
The probe now checks 16 values and surrounding sentinels for boolean,
integer, 64-bit integer, float and double queries.
[OpenGL 2.1 section 6.1.2](https://registry.khronos.org/OpenGL/specs/gl/glspec21.pdf)
specifies nearest-integer conversion for matrices. An additional Windows
x64 check observed 1, -2 and 3 for translations of 0.5, -1.5 and 2.5.
DeadOS uses that tie rule.

The Windows references used 10.0.26300.10251 AMD64 at medium integrity,
native x64 and WOW64, with Intel Iris Xe Graphics 32.0.101.7088.

| Architecture | Probe SHA-256 | Runtime SHA-256 |
| --- | --- | --- |
| x64 | `ca5286df3ed31055e0444f171692bb861fb15c819792b786a29a903bc46c92e3` | `0407a866a907450f34af697875318c732256d261d6a60dbfc34d776fd854aec6` |
| x86 | `cd7e32cc453754f3f1c8f6cba4cd234b5808e2ec48954250180e007eecd6a88a` | `8157c03385595a88b9e59e2aa062a056ab387d2b7616d8ebc7b3d1bbabc0c808` |

Both architectures matched all 37 Windows results and process cleanup on
standard VGA, Windows VirGL and Linux VirGL. VGA and the Linux GTK GL
capture each matched all 4,096 pixels after presentation. The Linux tests
used the same images and XWD capture setup as the immediate vertex tests.

Each VirGL run submitted three batches with 12 triangles, three reads, one
promotion, no demotions and one direct present. On Windows, QEMU loaded
`libvirglrenderer-1.dll` and the Intel OpenGL driver `igxelpicd64.dll`.
The process 3D counter rose from 378880 to 4474497 on x64 and from
447767 to 4240669 on x86. This includes presentation. CPU matrix operations
and vertex transformation precede the device draws. Linux used llvmpipe.
These runs provide no evidence of physical Gen6 execution.

Both architectures passed 240 SoftGL tests. The PE export directories
each contained 210 of the 336 SDK GL names and nine WGL names. All 219
forwarders resolved to runtime exports. This leaves 126 missing SDK names.
The version and GLSL strings remain experimental. On Intel-backed VirGL
each rebuilt runtime matched the earlier 86 immediate checks, 40 sync
checks, 49 GLSL rectangular matrix checks and 47 shared vertex binding
checks, with the expected device submissions and process cleanup.

### Immediate vertices and interleaved arrays

The [WGL probe](../../user/tests/modules/gl_immediate.rs) imports all
76 tested functions directly. The original x64 and x86 providers lacked
68 of them. The updated export directories each contain 203 of the 336
GL names in Windows SDK 10.0.22000.0 um/gl/GL.h and nine WGL names.
Every declared forwarder has a corresponding runtime export.

```powershell
python -B scripts/verify_gl.py --reuse-build --arch x64 immediate
python -B scripts/verify_gl.py --reuse-build --arch x86 immediate
python -B scripts/verify_gl.py --reuse-build --arch x64 --virgl immediate
python -B scripts/verify_gl.py --reuse-build --arch x86 --virgl immediate
```

See Microsoft's [vertex](https://learn.microsoft.com/en-us/windows/win32/opengl/glvertex2d),
[rectangle](https://learn.microsoft.com/en-us/windows/win32/opengl/glrectd),
[color](https://learn.microsoft.com/en-us/windows/win32/opengl/glcolor3b),
[normal](https://learn.microsoft.com/en-us/windows/win32/opengl/glnormal3b)
and [interleaved array](https://learn.microsoft.com/en-us/windows/win32/opengl/glinterleavedarrays)
references. The probe checks the scalar and vector forms, non-unit W,
display list capture and invalid nesting. It queries offsets, types,
strides and enables for all 14 layouts. It checks bad formats and
negative strides without changing the prior array, switches client units,
draws padded client data, then captures a buffer at a nonzero offset,
unbinds it, draws with glArrayElement and checks deletion.

The native runs used Windows 10.0.26300.10251 AMD64 at medium integrity,
with Intel Iris Xe Graphics 32.0.101.7088, native x64 and WOW64.
The driver mapped signed byte minimum, zero and maximum to -1, 0 and 1
for both colors and normals. This follows the newer
[normalized integer mapping](https://wikis.khronos.org/opengl/Normalized_Integer).
The first Windows runs failed four unsigned integer color comparisons.
An x64 diagnostic measured 0x3f800004 for UINT_MAX. The comparison allows
four binary32 steps at 1. DeadOS maps the maximum to 1. Floating-point
current color retains components outside the unit interval.

| Architecture | Probe SHA-256 | Runtime SHA-256 |
| --- | --- | --- |
| x64 | `912111b28a0db25a2711b3674795ab107ca61d8f36ab8062ffe9d5598f0b7833` | `8039536b38f31ea570e99ddd2adf6111ccb83a09e854cd914dc4a167b5aef971` |
| x86 | `ccd793d4e0dce4a431cf5f4a4ae86377318279193d6715ff47e342063747f4f3` | `278d7908e806a0951097ad7ae402da579e5024c374d948a3360c559ab4f31902` |

Both architectures matched all 86 Windows results and process cleanup on
standard VGA, Windows VirGL and Linux VirGL. VGA and the Linux GTK GL
capture matched all 4,096 displayed pixels. The Linux runs used the same
images, QEMU 10.0.13, virglrenderer 1.1.0, Mesa 25.0.7 llvmpipe under
Xvfb and a private copy of the verifier with XWD capture and serial logging.

Each VirGL run submitted 12 batches with 46 triangles, 12 reads, one
promotion, no demotions and one direct present. Windows QEMU loaded
`libvirglrenderer-1.dll` and `igxelpicd64.dll`. The process 3D counter rose
from 374506 to 5827427 on x64 and from 610414 to 4514180 on x86.
The counters include presentation. Physical Gen6 execution remains untested.

Both architectures passed 237 SoftGL tests. The added cases cover atomic
validation on named VAOs, retained deleted storage, overflow and independent
texture arrays, integer precision in double queries and rectangle list
replay during an unfinished triangle. All 31 Intel frame lab tests passed.

Both builds matched the 18 fixed-function results on VGA and the
49 multitexture, 14 display list and 85 binding results on Intel-backed
VirGL. Both large-window runs matched the 15 Windows checks with three
direct presents and confirmed backing release. The first x86 run recorded
no cursor movement. Repeating the same image produced five moves and
972 erased pixels, as on x64. The missed input remains unexplained.

### Nearest mip selection on two units

The [multitexture probe](../../user/tests/modules/gl_multitexture.rs)
adds four draws to the 51-check fixed-function test. Each 2 by 1
image gets an explicit 1 by 1 mip. One coordinate changes by two
texels per pixel while the other stays constant, or both change at
that rate. The [minification filter](https://learn.microsoft.com/en-us/windows/win32/opengl/gltexparameteri)
selects the nearest mip. The probe checks every pixel of a 64-pixel
row for cyan, red, yellow and red in order. The final draw restores
base sampling on the second unit while leaving the first chain active.

The [shared device path](d3d12.md#nearest-mip-selection-with-two-textures)
can select levels independently. If two units bind the same texture
with different sampler objects, the [upload](../../user/softgl/src/texture/device.rs)
must cover both reads. A recording transport test checks each order,
the two level uploads, identical live handles at submission and
exactly one release.

See the [shared comparison](d3d12.md#nearest-mip-selection-with-two-textures)
for the host setup, executable digests and kernel and runtime identities.
The [multitexture commands](#fixed-function-multitexturing) below
exercise the expanded test.

VGA, Debian VirGL and Windows VirGL matched all 55 results on both
architectures. VGA and Debian verified all 64 by 64 displayed pixels.
The four VirGL runs each reported 15 submissions, 34 triangles, 15
reads, five texture uploads and one direct presentation. The four
new draws added eight triangles and two uploads, one for each
extended chain. Changing back to base filtering reused the resident
image. The [later comparison](d3d12.md#independent-mip-filtering-and-limits)
checks fractional LOD limits and linear mip filtering on both units.
The [addressing tests](d3d11.md#independent-addressing-on-two-textures)
also combine independent borders, GL_CLAMP and GL_MIRROR_CLAMP_TO_EDGE.

### Fixed-function multitexturing

The [color modulation comparison](d3d11.md#color-modulation-of-two-samples)
adds two draws to the 49-check probe. Both read a single image at two
coordinates. Primary alpha changes which fragments pass the alpha test.
The companion GLSL probe varies the red and green factors across the
window and checks both multiplication orders at every pixel.

The [later mixed alpha checks](d3d11.md#rgb-addition-with-multiplied-alpha)
extend the 47-result comparison below to 49. They exercise RGB addition
with multiplied alpha on the device for both GL_ADD and GL_COMBINE.

The [WGL probe](../../user/tests/modules/gl_multitexture.rs) runs independently
of game data. After a current build, run the following for each architecture.
Use `--qemu` to select a local Windows QEMU executable.

```powershell
python -B scripts/verify_gl.py --reuse-build --arch x64 multitexture
python -B scripts/verify_gl.py --reuse-build --arch x86 multitexture
python -B scripts/verify_gl.py --reuse-build --arch x64 --virgl multitexture bindings
python -B scripts/verify_gl.py --reuse-build --arch x86 --virgl multitexture bindings
```

The [ARB_multitexture registry entry](https://registry.khronos.org/OpenGL/extensions/ARB/ARB_multitexture.txt)
points to the OpenGL 1.2.1 specification. The [OpenGL 2.1 specification](https://registry.khronos.org/OpenGL/specs/gl/glspec21.pdf)
defines the selectors, coordinate sets and client arrays in sections 2.7,
2.8 and 2.11. Section 3.8.13 and tables 3.20 through 3.25 distinguish
the primary color, previous stage and filtered texture sources. The Windows
SDK 10.0.22000.0 gl.h and [Khronos extension declarations](https://registry.khronos.org/OpenGL/api/GL/glext.h)
supply the interfaces. A focused regression initially failed because
enabling 2D texturing on unit zero also enabled it on unit one.

The probe checks lookup of all 34 core commands and 34 ARB aliases. It
calls representative short, integer, float, double and vector forms.
It switches texture matrices, coordinates and client arrays independently,
compiles and replays a list, draws with both client and buffer-backed
coordinates, and checks detachment on deletion. One draw uses units
0, 1 and 7. Another makes unit zero read unit one's texel, then subtracts
unit zero's original sample at unit one. Other draws cover interpolation,
signed addition, scaling, DOT3_RGBA, intensity alpha, matrix translation,
a disabled lower unit and independent color and alpha operations.

The native reference ran without elevation at medium integrity on Windows
10.0.26300.10251 AMD64, natively and under WOW64, with Intel Iris Xe
Graphics 32.0.101.7088. Windows and each guest ran identical probe bytes.
Reused references were keyed by the PE hash and Windows version.

| Architecture | Probe SHA-256 | Runtime SHA-256 |
| --- | --- | --- |
| x64 | `843472df51f3491cdfb66895b57bc412265f614b7686bef0dd44325ef593c51f` | `0c118d27da1fc800a587b25007af796cf90661d9abaa6e414d3b08eb6c0a046f` |
| x86 | `fc629b643896d8d58dcf690f10cc1873ceb36eaf34cdd23efa37f31bea9cd238` | `cc521be556d3cea4b89aa83e11531e875c0f8273588c9d077178ef1b2e93d982` |

Both architectures matched all 47 results and process cleanup on QEMU
standard VGA, Windows VirGL and Linux VirGL. VGA and the Linux GTK
capture compared all 4,096 displayed pixels after the swap. The Linux
capture used a private verifier copy with the guest serial output saved
and XWD capture in place of QMP screendump. The guest images matched
the Windows-run images by SHA-256. Linux used Mesa llvmpipe under Xvfb.

The earlier complex operations ran in software. Each VirGL run then
submitted seven batches with 18 triangles, seven reads, two texture
uploads, one promotion, zero demotions and one fenced direct present.
The accelerated draws include RGBA addition, multiplication, an isolated
higher unit and both two-strip array draws. Windows QEMU loaded
`libvirglrenderer-1.dll` and the Intel OpenGL driver `igxelpicd64.dll`.
Its 3D engine counter rose from 631934 to 5156832 for the x64 probe
and from 259283 to 4431987 for x86. These process-wide counters include
presentation. Physical Gen6 execution remains unverified.

Two exploratory expectations failed on both Windows architectures.
The driver accepted an RGB scale of 1.5, reported integer scale 1, and
returned the supplied environment color (1.5, -1, 0, 0.25) unchanged.
The paired probe checks a scale of 3, which produced INVALID_VALUE,
and a color within range. Separate provider tests retain the
[glTexEnv scale rules](https://registry.khronos.org/OpenGL-Refpages/gl2.1/xhtml/glTexEnv.xml)
and OpenGL 2.1 color clamping. The two exploratory results remain
differences from this driver.

Both architectures passed 233 SoftGL tests. The tests include an
independent projected mip footprint, a missing intermediate texture,
per-stage clamping, buffer name reuse across shared contexts, and device
rejection of a third color factor or unsupported sampler pair. An offscreen
test checks that identical RGB addition uses the device for summed alpha
and keeps the correct result in software for multiplied alpha. The two
PE providers each resolved all 144 declared OpenGL and WGL exports.

The 85-check [binding probe](../../user/tests/modules/gl_bindings.rs)
matched both VirGL hosts with ten batches and 22 triangles per run.
Both architectures matched the 18 fixed-function checks on VGA and
the 14 list and 141 texture checks on Intel-backed VirGL. The 801 by 601
presentation probe matched its 15 Windows checks on both architectures.
The initial Windows VirGL runs recorded no cursor movement. The unchanged
images passed on retry with five moves, 972 erased pixels and confirmed
graphics backing release per run. The reason for the missed input on
the first attempts is unresolved.

On Linux, QEMU 5.2 with GTK GL, virglrenderer 0.8.2 and llvmpipe
also matched the 15 checks and all 801 by 601 pixels on both architectures.
Shutdown timed out after 30 seconds. A diagnostic run allowed four
seconds for the power dialog and 45 seconds for shutdown. Both logs
confirmed shutdown authorization, cursor movement, erasure and VirGL
context retirement, then ended before the VirtIO-GPU reset and backing
release message. The earlier x64 lab image with SHA-256
`269b4651ffa9623cafa1ce466ca55c58f2af0f94dd6a54488d1b01a9b545981b`
reproduced the timeout with the identical presentation executable.
The current x64 image also timed out at the same point with single-threaded
TCG.

A traced x64 run on that stack completed the scanout disable and the
backing detach and unref of resource 1, including fence 0x173. The last
two device events were status writes of zero. QEMU exited on SIGSEGV
before the guest confirmed reset. This narrows the failure to the reset
interval on the old stack. The exact cause is unresolved.

Replaying the same ISOs with QEMU 10.0.13, GTK GL, virglrenderer 1.1.0
and Mesa 25.0.7 llvmpipe under Xvfb passed on both architectures.
Each run matched the 15 Windows checks and all 801 by 601 pixels, with
three direct presents, one read and no demotion. Both traces continued
past the zero status writes to a system shutdown request. Both guests
confirmed backing release after five cursor moves and 972 erased pixels.
These runs used the same private XWD verifier, with four seconds for
the dialog and an 18-second shutdown timeout. The kernel reset and
backing lifetime rules were unchanged.

| Guest | Presentation ISO SHA-256 |
| --- | --- |
| x64 | `2719e4e040608c60fe81a3277ed388df2ec6b11296285d582522df3f42da5ee5` |
| x86 | `a15ed28372e29dd61ade11ae98252ed83f3cecc91c640077a59bbf59ee03abf0` |

### Rendering checks

Build the [standalone WGL probe](../../user/tests/modules/gl_fixed.rs)
outside the provider directory. Use an empty directory for the host build.

```powershell
$dir = New-Item -ItemType Directory -Path "target/ioqtrial/gl-$([guid]::NewGuid())"
$linker = (rustc --print sysroot) + '\lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe'
rustc --edition 2024 --crate-name win32 --crate-type rlib -Cpanic=abort `
  -Copt-level=2 -Cembed-bitcode=yes user/bindings/src/lib.rs -o "$dir\libwin32.rlib"
rustc --edition 2024 --extern "win32=$dir\libwin32.rlib" --target x86_64-pc-windows-msvc `
  -Cpanic=abort -Copt-level=2 -Clto=fat -Ccodegen-units=1 "-Clinker=$linker" `
  -Clink-arg=/entry:start -Clink-arg=/nodefaultlib -Clink-arg=/subsystem:console `
  -Clink-arg=/stack:524288,65536 user/tests/modules/gl_fixed.rs -o "$dir\gl.exe"
& "$dir\gl.exe" | Set-Content -Encoding ascii "$dir\windows.txt"
```

Stage the same `gl.exe` in the fixture tree and compare each debug line with
the Windows output. All 18 results matched non-elevated Windows 10.0.26100.8457
x64. They cover context setup and retirement, texture names and deletion,
indexed rendering from interleaved arrays, sampled pixels after uploads,
subimage and framebuffer copies, scissor, alpha, blending, depth comparisons,
invalid draw count, presentation and window cleanup.

Nine softgl tests passed. The [Gears comparison](gears.md) initially
captured the desktop before the first frame. Allowing eight seconds after
launch passed motion, pause, rotation, reset, resume and exit checks.
Of 90,000 pixels, 89,863 matched the existing Windows reference exactly
and two exceeded a one-level difference in any RGB channel. The check
permits up to 90 such pixels.

## Import coverage

Initially both executables failed with loader error 127 on GetUserNameA.
After the four system API changes below, the next blockers were
MSVCRT!__getmainargs and KERNEL32!FlushConsoleInputBuffer respectively.
The next batch covered 136 distinct imports across the five images, including
99 CRT functions or data exports, EnumProcesses and timeGetDevCaps for the client.

| Image | Direct imports | Missing before batch | Missing after batch |
| --- | ---: | ---: | ---: |
| ioquake3.x86_64.exe | 288 | 101 | 0 |
| ioq3ded.x86_64.exe | 167 | 69 | 0 |
| SDL264.dll | 356 | 73 | 0 |
| renderer_opengl1_x86_64.dll | 103 | 36 | 0 |
| renderer_opengl2_x86_64.dll | 104 | 36 | 0 |

The original client and server counts were 105 and 71. The comparison used
`scripts/pe_contract.py` to match static PE imports by DLL and name or
ordinal against the packaged providers and bundled SDL264.dll. The six native
game DLLs under baseq3 and missionpack also had no missing direct imports.
This check excludes dynamic lookups and cannot establish runtime behavior.

## Provider checks

Both AMD64 and I386 providers built. The AMD64 PE contract check passed.
The [focused provider checks](../../user/tests/modules/provider_legacy_system.rs)
ran as the same standalone AMD64 PE on non-elevated Windows 10.0.26100.8457
with ACP 1252 and in the DeadOS guest. All ten results matched. The probe
exited with status zero and the guest retired its mappings.

- For the tested ASCII accounts, a short GetUserNameA buffer produced
  error 122 and twice the count returned on success. The exact successful
  count included the NUL.
- ExpandEnvironmentStringsA preserved an unknown variable and expanded a
  mixed-case reference. The query and short-buffer result exceeded the
  terminated byte count by one. The short buffer began with NUL.
- GlobalMemoryStatus wrote 56 bytes, preserved the guard word and agreed
  with GlobalMemoryStatusEx on physical and virtual totals.
- VerifyVersionInfoA accepted the reported product type and returned
  error 1150 on mismatch.

The size observations are specific to this Windows build and code page.
The guest checks covered AMD64 only.

## Legacy CRT and companion API probe

Build the [standalone probe](../../user/tests/modules/legacy_crt.rs) on the
Windows host. Use a fresh directory for the executable and its temporary
files `probe.tmp` and `probe.out`.

```powershell
$dir = New-Item -ItemType Directory -Path "target/ioqtrial/probe-$([guid]::NewGuid())"
$linker = (rustc --print sysroot) + '\lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe'
rustc --edition 2024 --target x86_64-pc-windows-msvc -Cpanic=abort -Copt-level=2 `
  -Clto=fat -Ccodegen-units=1 "-Clinker=$linker" -Clink-arg=/entry:start `
  -Clink-arg=/nodefaultlib -Clink-arg=/subsystem:console -Clink-arg=/stack:524288,65536 `
  user/tests/modules/legacy_crt.rs -o "$dir\ct.exe"
& "$dir\ct.exe" | Set-Content -Encoding ascii "$dir\windows.txt"
Copy-Item "$dir\ct.exe" target/ioqtrial/ioquake3/ct.exe
python scripts/storage_image.py "$dir\test.raw"
```

Rebuild the fixture ISO under a fresh filename. Boot with `-machine pc,i8042=off`
and attach the fresh DOSFS disk with `-drive file=PATH,if=ide,index=0,format=raw`.
Run `C:\ct.exe` and compare the individual serial debug lines with the Windows
output. Without writable storage the guest failed the file creation check.

The first read-ahead regression run matched 54 of 55 Windows results.
On the reference system, getc advanced the pointer into a caller-supplied
16-byte binary buffer by one and left 15 unread bytes. DeadOS initially
left the buffer untouched. After the change all 55 checks matched.
The extended probe also checks default buffering, an invalid seek origin
and explicit stream open and close results.

All 61 results matched on the same non-elevated Windows AMD64 build above and
the writable DeadOS guest using the identical PE. The guest exited with status
0 and retired its mappings. The checks include arguments and environment,
allocation, strings, sorting, numeric conversion, direct longjmp, synchronous
raise, formatting and truncation, scanning, UTC time, file search, seek, EOF,
pushback, relative seeks, short items, CRLF across a refill, Ctrl-Z, unbuffered
input, buffered write and readback, rename, removal, timer capability sizes,
process enumeration and the CP1252 lead-byte query. They do not cover every
export, nonzero-frame longjmp, all format modifiers or concurrent CRT calls.
See the [runtime limits](../../user/CONTRACTS.md#stack-growth-and-selected-c-runtime-contracts).
