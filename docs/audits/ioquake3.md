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
Dynamic lookups for `wglShareLists` failed and the client continued with
its own context. See [provider limits](../../user/CONTRACTS.md) for the
remaining restrictions. References included the Windows SDK 10.0.26100.0
gl.h declarations, the [OpenGL 1.1 specification](https://registry.khronos.org/OpenGL/specs/gl/glspec11.pdf)
and Microsoft's [texture upload](https://learn.microsoft.com/en-us/windows/win32/opengl/glteximage2d)
and [indexed drawing](https://learn.microsoft.com/en-us/windows/win32/opengl/gldrawelements) contracts.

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
