# Graphics API bring-up

The initial targets are OpenGL 3.0 then 3.1, Direct3D 10.1 and the Direct3D
11 API at feature level 10_1. Test Shader Model 4.1 compute separately.
These are development goals. See the [provider contracts](../user/CONTRACTS.md#graphics-kernel-and-gdi32-thunks)
for current application support and [Gen6 acceleration](HARDWARE.md#experimental-gen6-application-rendering)
for automatic hardware selection and software fallback.
The [compatibility inventory](audits/graphics-compatibility.md) lists missing
commands, unsupported methods, behavior limits and gaps in test coverage.

Direct3D 11 and 12 share [VirGL2 compute dispatch](audits/d3d11.md#virgl2-compute-dispatch)
for eligible integer and [floating-point operations](audits/d3d11.md#virgl2-floating-point-compute)
on raw and structured buffers on both architectures. This includes
[Direct3D 12 grids with multiple Z planes](audits/d3d12.md#three-dimensional-compute-on-virgl2).
[OpenGL compute](audits/ioquake3.md#opengl-compute-dispatch) uses the
same transport for selected scalar storage buffer expressions in direct
and indirect grids. OpenGL and D3D11 also share an asynchronous
[resident uint buffer path](audits/d3d11.md#resident-uint-buffers)
for linear transforms of up to 65,536 words. The path includes
[guarded GL ranges and D3D11 view offsets](audits/d3d11.md#guarded-compute-and-offset-views).
A single dispatch can [combine two input ranges](audits/d3d11.md#mixed-buffer-inputs)
when the expression writes a full 32-bit word buffer. Each range can
be resident or supplied by the caller. Supported operators include
[variable shifts](audits/d3d11.md#variable-shift-counts-in-resident-compute),
[bitwise complement](audits/d3d11.md#resident-complement-and-dispatch-constants),
[conditional word selection](audits/d3d11.md#resident-conditional-selection)
and [signed shifts and clamps](audits/d3d11.md#signed-shift-and-clamp)
for DXBC. A D3D11 buffer filled by a copy from an aligned
subrange can reuse that generation
for another dispatch, indexed fetch or a later staging map. Eligible
[partial writes and copies](audits/d3d11.md#buffer-range-ownership)
create a new GPU generation and leave earlier views intact.
[Repeated range edits](audits/d3d11.md#repeated-range-edits) can
retire overwritten recovery steps without reading the buffer. Selected GL and
D3D11 draws can consume float4 positions, packed vertex colors and
[16-bit or 32-bit indices](audits/d3d11.md#indexed-vertex-fetch)
from shader storage and present the result directly. They can also use
[compute-generated texture coordinates](audits/d3d11.md#resident-texture-coordinates)
to sample a retained 2D image. OpenGL can also [write RGBA8 textures
from resident unpack buffers](audits/d3d11.md#resident-pixel-unpack),
including pitched RGBA and BGRA rows and bounded rectangular updates.
[Rectangle textures](audits/ioquake3.md#rectangle-textures) use this
transport for GLSL 1.40 sampling in pixel coordinates.
D3D11 can [copy a render result between mip levels and array slices](audits/d3d11.md#resident-color-subresources)
without reading the intermediate surfaces. An eligible
[whole texture copy](audits/d3d11.md#whole-array-copies-with-retained-levels)
shares immutable resident levels until a write changes them.
The [shared VirGL frame queue](audits/d3d11.md#frame-queue-and-reuse)
batches copies, draws and compute, overlaps resource setup with earlier
commands and reuses process-private allocations. A free buffer can
[grow into unused space](audits/d3d11.md#growing-the-initialized-stream-range)
while preserving its initialized prefix for the same owner. Adjacent compute
dispatches can [share setup](audits/d3d11.md#stream-preparation-and-dispatch-batching)
in the same writable packet while retaining a barrier after each dispatch. Two
[independent 3D submissions](audits/d3d11.md#independent-3d-submissions)
can be outstanding together when a compute packet writes separate
storage from a rendering packet. A shared fence timeline keeps
dependent consumers behind both completions. The scheduler
[shares completion checks](audits/d3d11.md#shared-completion-checks-and-display-wakeups)
across waiting threads and shortens idle sleeps during scanout.
An [explicit stream read](audits/d3d11.md#timed-wakes-for-an-explicit-stream-read)
can shorten the first idle halt to one millisecond. GPU reads into
guest memory retain exclusive access to the shared buffer until
the transfer completes.
Independent
[desktop transfers](audits/d3d11.md#running-a-batch-alongside-disjoint-damage)
can overlap a batch or explicit buffer read. An accepted disjoint
present can [share a visibility fence](audits/d3d11.md#sharing-a-visibility-fence-with-the-compositor)
with the compositor. The driver transfers each captured rectangle
independently and flushes the combined area only after both writes
retire. Reads of immutable
compute results wait for their [producer packet](audits/d3d11.md#producer-fences-for-stream-reads).
A later queued packet can stay deferred until the transfer retires.
A direct present can
yield the calling thread until its scanout flush completes. Explicit
completion checks cover ordinary frame submissions and compute on
the same timeline. VirGL event queries and GL sync objects can
report pending work. See the [concurrent rendering and recovery tests](audits/d3d11.md#concurrent-rendering-and-recovery).
Eligible draws can [sample a prior
render pass](audits/d3d11.md#sampling-a-rendered-surface) through
a live VirGL surface view. D3D11 retains the source directly. OpenGL
captures the requested window rectangle with a single row-reversing
draw. Neither path needs an intermediate texture snapshot or CPU
readback. More general addressing and unsupported shader work remain
on the CPU.

The standard runtime now shares [VirGL triangle submission](audits/d3d11.md#shared-virgl-triangle-submission)
between WGL and Direct3D 10 through 11. [Adjacent Direct3D draws](audits/d3d11.md#adjacent-virgl-draws)
can share one submission and readback. [Retained VirGL targets](audits/d3d11.md#retained-virgl-targets)
preserve color and depth across explicit flushes and full packets.
The retained frame path shares [texture addressing](audits/d3d11.md#retained-texture-addressing)
between OpenGL and Direct3D 8, 9 and 9Ex.
VirGL supports [custom sampler borders](audits/d3d11.md#sampler-border-colors)
for GL_CLAMP_TO_BORDER and Direct3D 8 through 12.
[Mirror-once addressing](audits/d3d11.md#mirror-once-addressing)
uses the same device path across these APIs. VirGL also supports
legacy GL_CLAMP when both spatial filters are linear.
The [fragment color product](audits/d3d11.md#fragment-color-products)
lets OpenGL and Direct3D 10 through 12 multiply two interpolated
colors on the device. [Two-texture draws](audits/d3d11.md#two-texture-draws)
can add or multiply independent 2D lookups. VirGL allows
[separate samplers](audits/d3d11.md#independent-samplers) for the two
base-level reads across OpenGL, Direct3D 3 and Direct3D 7 through 12.
The two units can use [different border colors](audits/d3d11.md#independent-addressing-on-two-textures).
OpenGL and Direct3D 8 through 12 can also mirror once per axis on
either unit, preserving the original footprint for mip selection.
[OpenGL](audits/ioquake3.md#nearest-mip-selection-on-two-units),
[Direct3D 9Ex](audits/d3d11.md#direct3d-9ex-shared-mip-chain)
and [Direct3D 10 through 12](audits/d3d12.md#nearest-mip-selection-with-two-textures)
also support independent nearest-mip selection, [linear mip filtering
and LOD limits](audits/d3d12.md#independent-mip-filtering-and-limits) on VirGL.
The experimental [Gen6 encoder](audits/d3d11.md#independent-samplers-on-gen6)
also accepts two samplers with separate filters, bias, LOD limits and
mirror-once axes. It requires transparent black borders. Physical
validation of these paired reads is pending.
[Direct3D 3 and 7](audits/d3d11.md#direct3d-3-and-7-light-maps) and
[Direct3D 8 and 9](audits/d3d11.md#direct3d-8-and-9-light-maps)
use these operations for two-stage light maps. D3D9 pixel shaders can
also use this path.
[OpenGL 1.3 multitexturing](audits/ioquake3.md#fixed-function-multitexturing)
uses the same device path for compatible two-stage products and RGBA sums.
[Color modulation of two samples](audits/d3d11.md#color-modulation-of-two-samples)
keeps the third factor in the fragment program for fixed-function OpenGL,
Direct3D 3, 7, 8 and 9, GLSL and Direct3D 10 through 12.
Both fixed-function APIs can also
[add RGB and multiply alpha](audits/d3d11.md#rgb-addition-with-multiplied-alpha).
The OpenGL software path supports eight conventional texture units.
[Immediate vertices, rectangles and interleaved arrays](audits/ioquake3.md#immediate-vertices-and-interleaved-arrays)
can use the same device as other fixed-function geometry.
[VirGL directional lighting](audits/d3d11.md#virgl-directional-vertex-lighting)
transforms normals and computes vertex colors on the device for eligible
Direct3D 2, 3, 7, 8, 9 and 9Ex draws. [OpenGL immediate and array draws](audits/ioquake3.md#directional-lighting-for-immediate-and-array-draws)
use the same program with floating-point vertex colors.
OpenGL and Direct3D 9 through 12 can use
[sRGB sampling](audits/d3d11.md#virgl-srgb-sampling)
on VirGL devices with the required sampler format.
[Retained frame presentation](audits/d3d11.md#retained-frame-presentation-on-virgl)
lets WGL and Direct3D 1, 2, 3, 7, 8, 9 and 9Ex publish eligible clients up to 512 by
512 on VirGL, preserving a separate copy for desktop restoration.
[Direct DXGI presentation](audits/d3d11.md#direct-dxgi-presentation) can
publish an eligible window from the retained color plane. The final
draw and blit can [share one fence](audits/d3d11.md#combined-dxgi-draw-and-blit).
The shared target can [wait for desktop publication](audits/d3d11.md#waiting-for-the-compositor-before-legacy-dxgi-target-capture)
before capturing vertices. [Status-only presents](audits/d3d11.md#discard-chain-status-and-presentation-counts)
leave pending draws and discard-chain storage unchanged.
[OpenGL window snapshots](audits/ioquake3.md#virgl-color-snapshots),
[framebuffer texture copies](audits/ioquake3.md#framebuffer-texture-copies),
[Direct3D 9 and 9Ex render targets](audits/d3d11.md#direct3d-9-render-target-copies),
[Direct3D 10, 10.1 and 11 copy chains](audits/d3d11.md#retained-color-copies)
and [Direct3D 12 color copies](audits/d3d12.md#retained-color-copies)
share a VirGL region copy for eligible surfaces.
DxDiag counts direct presents separately from readbacks. Keep the replay
and window restoration checks when adding an Intel batch path alongside
Gen6 tiles.

## Version coverage plan

Track device creation, drawing, presentation and acceleration separately.
An application that opens a context can still depend on missing formats,
shader instructions or synchronization. Keep a Windows comparison and a
guest run for each newly supported path.

| API family | Work toward coverage |
| --- | --- |
| Legacy Direct3D through 7 | [x86 Direct3D](audits/d3d11.md#original-direct3d-execute-buffers) processes normals, prelit vertices and transformed triangle lists with [matrix handles](audits/d3d11.md#execute-buffer-matrices). [x86 Direct3D 2](audits/d3d11.md#windowed-direct3d-2) draws typed vertices with texture and material handles. [x86 Direct3D 3](audits/d3d11.md#windowed-direct3d-3) supports viewport objects, immediate draws and textures on DirectDraw 4 surfaces. [x86 Direct3D 7](audits/d3d11.md#windowed-direct3d-7) draws from [vertex buffers and strided arrays](audits/d3d11.md#direct3d-7-vertex-buffers) into DirectDraw 7 surfaces with [depth and stencil](audits/d3d11.md#directdraw-depth-surfaces). Versions 1 through 3 share [viewport lights](audits/d3d11.md#legacy-light-objects). Add lost-surface recovery and execute-buffer texture loads. |
| Direct3D 8, 9 and 9Ex | [x86 Direct3D 8](audits/d3d11.md#windowed-direct3d-8) shares fixed-function drawing and device submission with [9 and 9Ex](audits/d3d11.md#windowed-direct3d-9ex). [Spotlight tests](audits/d3d11.md#direct3d-spotlights) cover cone falloff, distance attenuation and [switching active lights](audits/d3d11.md#direct3d-light-indices) across Direct3D 7 through 9Ex. Expand shader models, swap effects, resources and presentation. |
| Direct3D 10, 10.1 and 11.x | [Single-source blending](audits/d3d11.md#ordered-blending), [1D](audits/d3d11.md#one-dimensional-sampling-on-virgl) and [2D sampling](audits/d3d11.md#ordered-texture-sampling) and [texture modulation](audits/d3d11.md#target-alpha-and-texture-modulation) share ordered color and depth processing with Direct3D 12 on VirGL. The 10 and 11 providers also sample [decoded BC1 through BC3](audits/d3d11.md#packed-color-targets-and-compressed-sampling) and [BC4 and BC5](audits/d3d11.md#virgl-bc4-and-bc5-sampling) on VirGL. [R16 and R32](audits/d3d11.md#virgl-r16-and-r32-sampling) and [packed and RGBA16](audits/d3d11.md#virgl-packed-and-rgba16-sampling) inputs preserve precision before filtering. Complete the shared feature level 10 path, then test higher feature levels, shader models, tessellation, compute, deferred contexts and newer interfaces independently. |
| Direct3D 12 | Both architectures support [queues](audits/d3d12.md#software-command-queues), [transfers and clears](audits/d3d12.md#texture-transfers-and-clears), [R8, R8G8 and A8 targets](audits/d3d12.md#packed-color-targets), [windowed flip chains](audits/d3d12.md#windowed-flip-chains) and [triangle draws](audits/d3d12.md#graphics-pipelines-and-draws) with DXBC shaders, [root constants and constant buffer views](audits/d3d12.md#constant-buffer-views), [typed buffer reads](audits/d3d12.md#typed-buffer-views), [raw and structured reads](audits/d3d12.md#raw-and-structured-buffer-views), [1D textures](audits/d3d12.md#one-dimensional-textures), [2D texture sampling](audits/d3d12.md#texture-sampling-and-descriptor-tables), [mip chains and BC1 through BC3](audits/d3d12.md#mip-chains-and-block-compression), [BC4 and BC5](audits/d3d12.md#bc4-and-bc5-textures), [R16 and R32 inputs](audits/d3d12.md#r16-and-r32-textures), [packed and RGBA16 textures](audits/d3d12.md#packed-and-rgba16-textures), [alpha and texture modulation](audits/d3d12.md#alpha-and-texture-modulation), [multiple render targets](audits/d3d12.md#multiple-render-targets), [depth testing and blending](audits/d3d12.md#depth-and-blending) and [stencil](audits/d3d12.md#packed-depth-and-stencil). [Compute dispatch](audits/d3d12.md#compute-pipelines-and-buffer-dispatch) supports raw and structured buffers on direct and compute queues. [Indirect draws and dispatch](audits/d3d12.md#indirect-draws-and-dispatch) decode counted buffers on the CPU and share the device paths for eligible actions. Extend shader coverage, texture access, UAV formats and device execution. |
| OpenGL 1.x and 2.x | [1D textures](audits/ioquake3.md#one-dimensional-textures) support fixed-function and GLSL sampling, mipmaps, framebuffer copies and VirGL draws. [Lighting and materials](audits/ioquake3.md#fixed-function-lighting-and-materials) support eight lights and separate front and back materials. [VirGL display lists](audits/ioquake3.md#directional-lights-on-resident-geometry) evaluate up to eight directional lights on the device. [Matrix operations](audits/ioquake3.md#fixed-function-matrix-operations) cover conventional and transposed inputs on the modelview, projection and texture stacks. Extend [context sharing](audits/ioquake3.md#context-creation-and-sharing), [pixel transfers](audits/ioquake3.md#pixel-buffer-transfers) and [GLSL matrix support](audits/ioquake3.md#rectangular-matrices). Close gaps in fixed-function state, display lists, texture targets and GLSL. |
| OpenGL 3.0 through 3.3 | [R8 and RG8](audits/ioquake3.md#red-and-rg-textures) support rendering and sampling. [RGTC1 and RGTC2](audits/ioquake3.md#rgtc-textures) support signed and unsigned sampling on the CPU and VirGL. [Offscreen draws](audits/ioquake3.md#offscreen-color-draws) can use VirGL for single-sample color attachments. [Current attribute setters](audits/ioquake3.md#current-attributes-and-attached-shaders) accept direct and normalized integer values and double inputs. [Integer vertex inputs](audits/ioquake3.md#integer-vertex-inputs) keep all 32 bits through vertex arithmetic and transform feedback. [Integer uniforms](audits/ioquake3.md#integer-uniforms) work in both graphics stages. [Flat shader inputs](audits/ioquake3.md#flat-shader-inputs) retain the provoking vertex's value through clipping. VirGL can draw using the per-triangle results. [Conditional rendering](audits/d3d11.md#conditional-rendering-and-queued-frames) can skip entire draws or dispatches. Finish framebuffer, vertex input, shader and query coverage. Extend [synchronization](audits/ioquake3.md#fences-and-device-submission), [multisample textures](audits/ioquake3.md#multisample-textures-and-shader-reads) and [sampler objects](audits/ioquake3.md#sampler-objects). Add profile selection and geometry shaders. |
| OpenGL 4.0 through 4.6 | [Indexed blending](audits/ioquake3.md#indexed-blending) supports separate state per draw buffer. Check 4.1 named updates, 4.2 [resource bindings](audits/ioquake3.md#shader-resource-bindings) and 4.3 [uniform locations](audits/ioquake3.md#explicit-uniform-locations) with the bindings probe. Track each core revision separately, including tessellation, image access, compute and SPIR-V. Extend [named buffer access](audits/ioquake3.md#immutable-buffer-storage), [named textures](audits/ioquake3.md#immutable-textures-and-display-lists) and [separate vertex bindings](audits/ioquake3.md#separate-vertex-bindings) to more object types and shader inputs. Extend [indirect drawing](audits/ioquake3.md#base-offsets-and-indirect-drawing) to GPU-generated commands. |

For each family, replay the same draws with software and each supported
device. Check pixels, depth, command completion, presentation and teardown.
Exercise transitions between accelerated and software draws on one target,
including failed submissions. Record which operations completed on the
device and identify the host renderer when testing virtual hardware.

On Windows, the OpenGL, D3D1/2/3/7/8/9, D3D11, D3D12 and GPU suite verifiers accept
`--qemu <path-to-qemu-system-x86_64.exe>` to run a local emulator while
WSL builds the ISO. Omit the option for Linux QEMU under WSL. For example,
`python -B scripts/verify_gpu_suite.py --reuse-build --virgl --qemu $qemu`
uses the local SDL OpenGL display and verifies both views of each profile.
Use `python -B scripts/verify_gl.py sync sampler textures pixels indirect storage vertex bindings --reuse-build --virgl --qemu $qemu`
to check WGL fence and flush boundaries, offscreen blending, R8, RG8,
RGTC and sRGB sampling, floating-point readback, texture reuse,
mip bias and limits, indirect drawing, persistent mappings,
vertex and shader bindings and presentation.
Use `python -B scripts/verify_gl.py multitexture --reuse-build --virgl --qemu $qemu`
to check two sets of texture coordinates, mip filtering, mirror clamp,
legacy clamp and border colors.
Use `python -B scripts/verify_gl.py lighting lists bitmap rectangle copy --reuse-build --virgl --qemu $qemu`
to compare lighting, material state, two-sided draws,
[display list offsets](audits/ioquake3.md#display-list-offsets-and-replay),
reuse of geometry after light changes,
[bitmap unpack and presentation](audits/ioquake3.md#raster-positions-and-bitmaps),
[pixel draws and copies](audits/ioquake3.md#pixel-draws-zoom-and-framebuffer-copies)
and [framebuffer texture copies](audits/ioquake3.md#framebuffer-texture-copies).
Use `python -B scripts/verify_gl.py texbuffer --reuse-build --virgl --qemu $qemu`
to check [buffer textures](audits/ioquake3.md#buffer-textures), including
storage replacement, [32-bit integer fetches](audits/ioquake3.md#integer-buffer-texels)
in both graphics stages and retained draws after buffer deletion.
The default probe architecture is x64.
Use `--arch x86` for the 32-bit WGL provider.
Use `python -B scripts/verify_d3d9.py --one --reuse-build --qemu $qemu`
for DirectDraw on both architectures and the original Direct3D execute
buffers on x86. Use `--two` for DirectDraw 2 and Direct3D 2, `--three`
for DirectDraw 4 and Direct3D 3, or `--seven` for version 7. Add `--virgl`
to check x86 device submission and primary presentation.
Omit the interface option for Direct3D 9 or use `--ex` for 9Ex.
Both check offscreen draws, filtered copies, depth across target
switches and changes to a sampled render target. The Ex variant also
checks resize and switching between linear and sRGB sampling on one
bound texture.
Use `python -B scripts/verify_d3d9.py --twelve --reuse-build --qemu $qemu`
to compare both D3D12 providers with Windows WARP and inspect the VGA
desktop. The probe checks packed and compressed footprints, per-level
copies and barriers, restricted views and resampling after a write.
Add `--virgl` to require device clears, colored and textured draws,
[mip filtering](audits/d3d12.md#virgl-mip-filtering),
[sampler LOD limits](audits/d3d11.md#sampler-lod-limits),
[independent minification and magnification](audits/d3d11.md#device-minification-and-magnification),
texture modulation, depth testing, blending, readback and presentation.
It checks sRGB sampling and [fragment color products](audits/d3d11.md#fragment-color-products)
on the device. It also checks sums with two live views, a null
descriptor in either slot and [two mip ranges of one texture](audits/d3d12.md#two-mip-ranges-of-one-resource)
before and after a partial update.
Use `python -B scripts/verify_d3d11.py --arch x86 --modern-only --reuse-build --qemu $qemu`
to test [32-bit D3D10, 10.1 and 11](audits/d3d11.md#x86-and-x64-devices).
The D3D11 verifier defaults to x64 and includes D3D9 in the full suite.
Use `--blend` in place of `--modern-only` to check blending, depth,
target alpha, packed targets, BC1 through BC5, sRGB, R16, R32, RGBA16,
RGB10A2 and R11G11B10 sampling, texture modulation, updates, mip
selection and perspective sampling. Adding
`--virgl --readback-only` to a local QEMU run checks application results,
device submissions, texture uploads and the guest fence. The SDL texture
has no QEMU screenshot surface. Use the WSL VirGL run with Xvfb for
an independent screen comparison, or omit `--virgl` to check the standard
VGA display.

## What to build next

1. **Direct3D resources and presentation.** The [SDK resource probe](audits/d3d11.md#x86-and-x64-devices)
   covers immediate-context ownership, buffers and textures, readback,
   render-target views and clears, presentation and resize. The
   [combined creation probe](audits/d3d11.md#device-and-swap-chain-creation)
   tests D3D11 profile selection, 10_0 rendering and compute. The
   [adapter checks](audits/d3d11.md#d3d11-software-adapter-selection) cover
   the default feature list and explicit software adapter selection.
   Extend the probes to additional views, subresources and formats.
   Both standard runtimes include the CPU test device. Keep its
   documented subset explicit until it supports a complete feature level.
   The [D3D9 checks](audits/d3d11.md#direct3d-9-depth-and-indexed-draws)
   exercise indexed fixed-function draws, depth and two-sided stencil.
   The [declaration and pixel shader checks](audits/d3d11.md#direct3d-9-declarations-and-pixel-shaders)
   cover multiple vertex streams and paired SDK-compiled vs_2_0 and
   ps_2_0 programs. The [shader arithmetic checks](audits/d3d11.md#direct3d-9-shader-arithmetic)
   exercise comparisons, normalization and per-draw texture factors.
   [Shader Model 3](audits/d3d11.md#direct3d-9-shader-model-3) pairs
   named vertex outputs with pixel inputs and exercises two textures
   on VirGL. [Branches and loops](audits/d3d11.md#direct3d-9-shader-control-flow)
   cover register-based conditions, counted loops and vertex constants
   indexed by the loop counter. Extend predicates, address register
   handling and vertex sampling.
   [Indexed instancing](audits/d3d11.md#direct3d-9-indexed-instancing)
   advances position and color at different rates. Extend the shader
   instruction set, vertex formats, texture samplers and nonindexed
   stream frequencies. [D3D9 queries](audits/d3d11.md#direct3d-9-queries-and-command-timestamps)
   cover events and visibility. D3D9 through D3D11 share command
   completion timestamps. [D3D9 mip chains](audits/d3d11.md#direct3d-9-mip-chains)
   support per-level surfaces, partial uploads and filtered sampling.
2. **Programmable draws.** The [first D3D11 draw](audits/d3d11.md#programmable-triangle)
   executes vertex and pixel bytecode with a vertex layout, constants and
   indexed geometry. The [textured quad](audits/d3d11.md#textured-quad)
   adds point and linear filtering, D32 depth and alpha blending.
   The [rotating cube](audits/d3d11.md#rotating-cube) exercises stencil,
   mip chains and two simultaneous render targets.
   The [geometry probe](audits/d3d11.md#geometry-and-compute) emits two
   strips from one triangle. [Stream output](audits/d3d11.md#stream-output-and-drawauto)
   captures vertex or geometry shader results and feeds DrawAuto.
   [Queries and predication](audits/d3d11.md#queries-and-predication)
   cover completion, visibility, depth-only passes, stream statistics
   and conditional rendering. Extend topology coverage, formats,
   sample counts and resource limits for the target level.
   The [native Direct3D 10 and 10.1 checks](audits/d3d11.md#native-direct3d-10-and-101)
   exercise indexed drawing, texture sampling, depth tests and additive
   blending. [Independent outputs](audits/d3d11.md#native-states-and-independent-blending)
   also exercise distinct write masks on the D3D11 device.
   The [rasterizer checks](audits/d3d11.md#d3d10-and-d3d11-rasterizer-state)
   cover solid fill, culling, scissoring, viewport arrays and depth bias.
   [Primitive checks](audits/d3d11.md#points-lines-strips-and-wireframes)
   cover points, aliased lines, triangle strips, strip cuts and wireframes.
   [Multisample checks](audits/d3d11.md#multisampling-and-line-antialiasing)
   cover antialiased lines, 2× through 16× targets and color resolves.
   The [shader and coverage checks](audits/d3d11.md#multisampled-shader-reads-and-alpha-to-coverage)
   cover individual color samples and alpha-to-coverage.
   [Shadow map checks](audits/d3d11.md#depth-textures-and-comparison-sampling)
   cover depth loads, comparison samplers and percentage-closer filtering.
   [Depth array checks](audits/d3d11.md#depth-texture-arrays) cover separate
   shadow cascades, depth mips and multisampled color and depth slices.
   [Geometry shader checks](audits/d3d11.md#render-target-array-index)
   cover per-triangle layer selection and strip order in stream output.
   [Viewport index checks](audits/d3d11.md#viewport-array-index) cover
   viewport and scissor selection alongside render target layers.
   [Sample-frequency checks](audits/d3d11.md#sample-frequency-shading)
   cover SV_SampleIndex, sample interpolation and per-sample writes.
   [Coverage output checks](audits/d3d11.md#pixel-shader-coverage-output)
   cover depth-only draws and masks shared by multiple color targets.
   [Centroid checks](audits/d3d11.md#centroid-interpolation)
   cover triangle and line edges, masks and helper pixels.
   [Pixel position checks](audits/d3d11.md#pixel-shader-position)
   cover screen coordinates, depth, W and position derivatives.
   [Facing checks](audits/d3d11.md#pixel-shader-facing) cover two-sided
   shading, wireframes and per-face sample masks.
   [Primitive ID checks](audits/d3d11.md#primitive-ids) cover strip cuts,
   instance resets, geometry shader outputs and per-sample reads.
   [Pixel shader depth checks](audits/d3d11.md#pixel-shader-depth-output)
   cover depth-only draws, stencil updates and multisample visibility.
   [Discard checks](audits/d3d11.md#pixel-shader-discard) cover alpha
   cutouts, helper pixels, depth-only passes and sample masks.
   [Shader branching checks](audits/d3d11.md#structured-shader-branches)
   cover nested pixel branches, vertex colors and conditional geometry emission.
   [Early return checks](audits/d3d11.md#early-shader-returns) cover
   RET and RETC, including derivatives and outputs on paths that exit early.
   [Loop checks](audits/d3d11.md#bounded-graphics-shader-loops) cover
   nested loops, per-pixel exits and indexed geometry shader input reads.
   [Switch checks](audits/d3d11.md#graphics-shader-switches) cover shared
   case labels, signed selectors and switches nested inside loops.
   [Dot product checks](audits/d3d11.md#graphics-shader-dot-products) cover
   DP2, DP3 and DP4 in vertex, geometry and pixel shaders.
   [Square root checks](audits/d3d11.md#shader-square-roots-and-normalization)
   cover vector lengths, normalization, clamping and compute readback.
   [Rounding checks](audits/d3d11.md#shader-rounding-and-fractional-parts)
   cover halfway values, negative texture coordinates and fractional depth.
   [Floating-point comparison checks](audits/d3d11.md#floating-point-shader-comparisons)
   cover branch conditions, geometry colors and sample coverage.
   [Integer comparison checks](audits/d3d11.md#integer-shader-comparisons)
   cover signed and unsigned ordering, equality and loop exits.
   [Bitwise shader checks](audits/d3d11.md#bitwise-shader-instructions)
   cover sign extension, shift counts, logic operations and sample masks.
   [Integer arithmetic checks](audits/d3d11.md#integer-shader-arithmetic)
   cover products, multiply-add, signed and unsigned bounds, and division.
   [EXP, LOG and SINCOS checks](audits/d3d11.md#shader-exponentials-logarithms-and-trigonometry)
   cover power curves, angles, depth and compute precision.
   [Geometry shader arithmetic checks](audits/d3d11.md#geometry-shader-arithmetic)
   cover division, signed and unsigned conversions and clamping before interpolation.
   [Geometry shader resource checks](audits/d3d11.md#geometry-shader-resource-reads)
   cover texture and buffer reads, separate samplers and conflicting outputs.
   [Geometry shader primitive checks](audits/d3d11.md#geometry-shader-primitives)
   cover point expansion, line endpoints, strip cuts and stream-output overflow.
   [Adjacency checks](audits/d3d11.md#geometry-shader-adjacency) cover
   neighbor order, strip boundaries and draws without a geometry shader.
   [Vertex format checks](audits/d3d11.md#compact-vertex-inputs) cover float
   and normalized attributes, mixed widths and missing buffer data.
   [Integer vertex checks](audits/d3d11.md#integer-vertex-inputs) cover
   signed and unsigned attributes, bit reinterpretation and instanced draws.
   [Typed shader buffer checks](audits/d3d11.md#typed-graphics-buffer-loads)
   cover vertex, geometry and pixel loads, view bounds and conflicting writes.
   [Packed varying checks](audits/d3d11.md#packed-floating-point-varyings)
   cover component sharing across shader stages and stream output.
   [Flat shading checks](audits/d3d11.md#flat-shader-inputs) cover signed,
   unsigned and floating-point fields through clipping, geometry shader
   emission, stream output and multisample shading.
   [Longer shader checks](audits/d3d11.md#larger-graphics-programs) cover
   eight live temporary registers and a switch after 278 instructions.
   [Graphics constant buffers](audits/d3d11.md#graphics-constant-buffers)
   cover all 14 slots and indices through vector 4,095.
   [Dynamic indexing](audits/d3d11.md#dynamic-constant-buffer-indexing)
   covers matrix arrays, geometry lookups and per-pixel branches.
   The [embedded array tests](audits/d3d11.md#immediate-constant-buffers)
   cover lookups in tables stored with graphics and compute shaders.
   The [graphics register tests](audits/d3d11.md#graphics-input-and-output-registers)
   cover 16 and 32 vertex inputs and up to 32 registers between stages.
   The [eight-target tests](audits/d3d11.md#eight-simultaneous-render-targets)
   cover independent blends, sparse bindings and multisample resolve.
   The [R32_FLOAT checks](audits/d3d11.md#r32-float-color-targets)
   cover floating-point color writes, blending, mip generation and resolve.
   The [RGB10A2 checks](audits/d3d11.md#packed-rgb10a2-color-targets)
   compare packed color values after drawing, sampling, blending and resolve.
   The [D16_UNORM checks](audits/d3d11.md#d16-depth-buffers)
   cover depth writes, bias, comparison sampling and array views.
   The [R16_UNORM checks](audits/d3d11.md#r16-unorm-color-targets)
   cover color writes, blending, mip generation and multisample resolve.
   The [R16_FLOAT checks](audits/d3d11.md#r16-float-color-targets)
   cover half-precision conversion, filtering, blending and resolve.
   The [R16G16_FLOAT checks](audits/d3d11.md#r16g16-float-color-targets)
   cover independent channel writes, filtered reads and multisample loads.
   The [R16G16B16A16_FLOAT checks](audits/d3d11.md#r16g16b16a16-float-color-targets)
   cover eight-byte pixels, array transfers and four-channel rendering.
   The [R16G16B16A16_UNORM checks](audits/d3d11.md#r16g16b16a16-unorm-color-targets)
   cover normalized colors, masked blending and shared FLOAT and UNORM views.
   The [R16G16_UNORM checks](audits/d3d11.md#r16g16-unorm-color-targets)
   cover independent channel masks, missing components and filtered reads.
   The [R11G11B10_FLOAT checks](audits/d3d11.md#packed-r11g11b10-float-color-targets)
   cover packed HDR writes, filtering, blending and multisample resolve.
   The [R8_UNORM checks](audits/d3d11.md#r8-unorm-color-targets)
   cover five-byte rows, partial transfers and two-sample resolve.
   The [R8G8_UNORM checks](audits/d3d11.md#r8g8-unorm-color-targets)
   cover odd byte pitches, channel masks and independent color averages.
   The [A8_UNORM checks](audits/d3d11.md#a8-unorm-color-targets)
   cover alpha-only stores, shader reads, blending and multisample resolve.
   The [BC4_UNORM](audits/d3d11.md#bc4-unorm-textures) and
   [BC5_UNORM](audits/d3d11.md#bc5-unorm-textures) checks cover one
   and two compressed channels with 16-bit filtering precision.
   The [signed BC4 and BC5 checks](audits/d3d11.md#signed-bc4-and-bc5-textures)
   cover negative values and switching between typed views.
   The [cube map checks](audits/d3d11.md#cube-map-textures) cover six faces,
   direction-based sampling, mip selection and filtering across seams.
   The [cube map array checks](audits/d3d11.md#cube-map-arrays) cover
   feature level 10.1 views, cube selection and filtering within one cube.
   The [1D texture checks](audits/d3d11.md#one-dimensional-textures) cover
   single rows, array slices, shader loads, mip selection and filtered reads.
   [Direct3D 10 through 11](audits/d3d11.md#one-dimensional-sampling-on-virgl)
   and [Direct3D 12](audits/d3d12.md#one-dimensional-textures) can sample
   single rows on VirGL. Direct3D 12 still needs array support.
   The [volume texture checks](audits/d3d11.md#volume-textures) cover
   pitched uploads, boxed copies, 3D shader loads, filtering along W,
   rendering to selected depth planes and generating a chain of mips.
   Extend format coverage and filtering to non-power-of-two mip chains.
   The [OpenGL instancing checks](audits/ioquake3.md#instancing-checks)
   cover selected GLSL 1.30 and 1.40 inputs and outputs. The [array checks](audits/ioquake3.md#primitive-restart-and-multiple-draws)
   cover restart, range draws and multi-draw. The [uniform buffer checks](audits/ioquake3.md#uniform-buffer-checks)
   cover GLSL 1.40 shared and std140 blocks, indexed bindings and
   shader input updates. The [transform feedback checks](audits/ioquake3.md#transform-feedback-checks)
   cover vertex capture, primitive queries and drawing from captured
   buffers. [Feedback objects](audits/ioquake3.md#transform-feedback-objects-and-replay)
   retain counts across pauses. [Indexed query checks](audits/ioquake3.md#indexed-queries-and-compatibility-capture)
   cover per-stream counts, overflow and replay on VirGL.
   Track the remaining shader language, block member types
   and other core commands and limits against the specifications. The [render target
   checks](audits/ioquake3.md#framebuffer-checks) cover simultaneous
   outputs, named GLSL output bindings, indexed masks and blending,
   clears and blits. [Depth texture checks](audits/ioquake3.md#depth-textures-and-shadow-samplers)
   cover a depth-only pass, projected shadow lookups and filtering
   across a depth boundary. The [Gen6 depth probe](audits/ioquake3.md#gen6-depth-texture-reads)
   checks nearest reads with adjacent floating-point values and CPU
   comparison against a varying reference. [Fragment depth writes](audits/ioquake3.md#fragment-depth-writes)
   cover both early rejection hazards and discarded fragments.
   [Depth and stencil renderbuffers](audits/ioquake3.md#depth-and-stencil-renderbuffers)
   cover both face states, masked clears, blits and packed readback.
   [Packed depth-stencil textures](audits/ioquake3.md#packed-depth-stencil-textures)
   support 24-bit normalized or 32-bit floating depth with 8-bit stencil.
   [Multisampled renderbuffers](audits/ioquake3.md#multisampled-renderbuffers)
   cover per-sample depth, coverage and color resolves.
   [Multisample textures](audits/ioquake3.md#multisample-textures-and-shader-reads)
   expose individual color and depth samples through shader fetches.
   Extend this path to array layers, integer formats and sample shading.
3. **Compute.** The [OpenGL dispatch probe](audits/ioquake3.md#opengl-compute-dispatch)
   checks 3D work groups, shader-generated dispatch arguments and
   storage output reused as vertex colors. Run it with
   `python scripts/verify_gl.py compute --virgl` and repeat with
   `--arch x86`. The [cs_4_1 probe](audits/d3d11.md#geometry-and-compute)
   transforms structured buffer ranges across multiple groups and checks
   every word after staging. The [group exchange](audits/d3d11.md#raw-buffer-exchange)
   uses raw views, two-dimensional dispatch and shared memory barriers.
   The [vector probe](audits/d3d11.md#vector-control-flow) combines two
   inputs, branch-dependent loops and shared four-word records.
   The [tiled transform](audits/d3d11.md#floating-point-compute) uses
   group and local coordinates, floating-point vectors and conversions.
   The [projection probe](audits/d3d11.md#projection-and-rounding)
   checks dot products, operand modifiers, saturation, rounding and
   multiple constant buffers. The [generated mesh](audits/d3d11.md#compute-generated-geometry)
   uses one raw buffer for compute output and both inputs to DrawIndexed.
   [Instanced draws](audits/d3d11.md#instanced-draws) reuse the generated
   positions and colors with a separate geometry stream. The [generated
   grid](audits/d3d11.md#system-generated-vertex-inputs) uses SV_InstanceID
   and SV_VertexID alone or alongside ordinary attributes. The [vertex
   buffer loads](audits/d3d11.md#vertex-shader-buffer-loads) use both IDs
   to read typed views of static geometry and compute output. [Vertex
   texture loads](audits/d3d11.md#vertex-shader-texture-loads) read
   individual texels from mip ranges. [Filtered vertex sampling](audits/d3d11.md#filtered-vertex-sampling)
   uses independent sampler slots and explicit mip levels. The
   [multitexture draw](audits/d3d11.md#multiple-pixel-shader-textures)
   combines two pixel shader samples with separate UVs and mip selection.
   [Pixel shader gradients](audits/d3d11.md#pixel-shader-gradients)
   cover automatic mip selection for computed UVs, derivatives and
   explicit gradients. [Mip bias and texel offsets](audits/d3d11.md#mip-bias-and-texel-offsets)
   cover per-pixel bias and shifted loads and samples. The
   [texture addressing checks](audits/d3d11.md#texture-addressing)
   exercise all five modes, including mixed axes and filtered borders.
   [Mixed filters](audits/d3d11.md#mixed-filters) select point or linear
   sampling independently for minification, magnification and mip levels.
   [Texture dimensions](audits/d3d11.md#texture-dimensions) let vertex
   and pixel shaders query sizes and level counts relative to a view.
   [Texture arrays](audits/d3d11.md#texture-arrays) support shader reads
   across slices and independent mip ranges. [Array render targets](audits/d3d11.md#array-render-targets)
   support simultaneous outputs and disjoint reads from the same texture.
   [DirectCompute image inputs](audits/d3d11.md#directcompute-image-inputs)
   add 2D and array loads, dimensions, explicit levels and gradients
   to cs_4_0 and cs_4_1. The Intel lab can fetch unfiltered texels.
   The [integer probe](audits/d3d11.md#integer-compute) uses both results
   of vector division, signed shifts and signed and unsigned comparisons.
   [Integer compute tiles](audits/d3d11.md#integer-compute-tiles) lower
   structured word transforms to the Gen6 render engine.
   [Paired vector compute](audits/d3d11.md#paired-vector-compute)
   supports two source columns per result, swizzles and field updates.
   [Raw buffer compute](audits/d3d11.md#raw-buffer-compute) accepts
   aligned loads and disjoint stores with a constant stride.
   [Binary32 compute tiles](audits/d3d11.md#binary32-compute-tiles)
   lower independent floating-point adds, multiplies and unfused
   multiply-adds from cs_4_0 and cs_4_1. The provider can fold direct
   input and constant modifiers into the CPU gather step.
   [Independent compute inputs](audits/d3d11.md#independent-compute-inputs)
   support separate operations on both source columns before an
   integer or floating-point combination.
   [Paired registers](audits/d3d11.md#paired-registers-and-resident-compute-results)
   keep both branches in one Gen6 or VirGL2 program. VirGL2 can also
   reuse the previous result without uploading matching input columns.
   [Subtraction](audits/d3d11.md#resident-integer-subtraction),
   [integer comparisons](audits/d3d11.md#resident-integer-comparisons) and
   [partial writes from two retained views](audits/d3d11.md#partial-writes-from-two-resident-views)
   share the word program across the GL and D3D11 providers.
   GL can [patch the same texture](audits/d3d11.md#texture-updates-across-buffer-generations)
   from multiple generations of a resident unpack buffer.
   [Two-dimensional dispatches](audits/d3d11.md#two-dimensional-compute-dispatches)
   cover padded rows, transposed buffers and shaders that skip threads
   outside a rectangle. [Thread groups and shared memory](audits/d3d11.md#thread-groups-and-shared-memory)
   add tiled layouts, local and group IDs, and reads from other
   threads after one barrier. Extend the compiler to multiple
   synchronization phases and additional resource layouts.
   Keep the optional 10.x flag disabled while extending
   instruction coverage, shared memory layouts and resource limits.
4. **Intel execution.** The [standard graphics transport](audits/d3d11.md#standard-graphics-transport)
   connects x64 WGL, Direct3D 9 through 11 and DirectCompute to the
   Gen6 renderer when both engines pass startup checks. Verify the
   automatic path on the physical adapter after each driver change.
   The [shared triangle coverage checks](audits/d3d11.md#shared-triangle-coverage)
   exercise reference masks and software fallback for WGL window and
   framebuffer draws, D3D9 and the shared D3D10/10.1/11 implementation.
   The [packet replay](audits/d3d11.md#larger-triangle-coverage) covers
   32 by 32 and 64 by 64 requests. [Signed raster tiles](audits/d3d11.md#signed-raster-tiles)
   let a single face cross tile boundaries and pass through pixel centers.
   [Affine RGB shading](audits/d3d11.md#affine-rgb-shading) adds an
   Intel SIMD16 program for eligible varying colors in GL and Direct3D.
   [Nearest texture sampling](audits/d3d11.md#nearest-texture-sampling)
   and [bilinear filtering](audits/d3d11.md#bilinear-texture-filtering)
   use an Intel sampler for eligible 2D reads. [Texture alpha](audits/d3d11.md#texture-alpha-and-coverage)
   preserves per-sample opacity separately from coverage.
   [Perspective-correct sampling](audits/d3d11.md#perspective-correct-sampling)
   handles nearest reads with varying clip W. The same planes support
   [bilinear filtering](audits/d3d11.md#perspective-correct-bilinear-filtering).
   [Mipmapped sampling](audits/d3d11.md#mipmapped-sampling) selects
   levels on the CPU for affine GL and D3D9 through D3D11 reads and
   sends addressed texel windows to the same sampler.
   [Automatic mip generation](audits/d3d11.md#automatic-mip-generation)
   shares the bilinear sampler across OpenGL and D3D9 through D3D11.
   The combined diagnostic reports sampling and generation separately.
   [DXT textures](audits/d3d11.md#compressed-texture-inputs) in GL and
   D3D9 feed the same sampler after CPU block decoding. The
   [DXGI compressed texture checks](audits/d3d11.md#dxgi-block-compression)
   cover BC1 through BC3 on Direct3D 10, 10.1, 11 and DirectCompute.
   [sRGB texture views](audits/d3d11.md#srgb-texture-views) preserve
   encoded bytes through point sampling in OpenGL and Direct3D 10/11.
   [Direct3D 9 sRGB](audits/d3d11.md#direct3d-9-srgb) uses the same
   sampler with independent read and write switches.
   [OpenGL sRGB framebuffers](audits/d3d11.md#opengl-srgb-framebuffers)
   support mixed linear and sRGB outputs and texture reuse across passes.
   [Programmable texture reads](audits/d3d11.md#programmable-texture-reads)
   let GLSL and Direct3D 10/11 shaders combine two device samples.
   [D3D9 pixel shaders](audits/d3d11.md#direct3d-9-two-sampler-shaders)
   can use the same path with fixed or programmable vertex processing.
   [Direct3D 9 and 9Ex](audits/d3d11.md#direct3d-9-shader-modulation)
   can multiply one or two samples by a shader constant or an
   interpolated color on the device.
   [Fragment arithmetic](audits/d3d11.md#fragment-arithmetic) uses
   the binary32 engine for eligible single-output color expressions.
   [Channel selection](audits/d3d11.md#elitebook-texture-filters-and-channel-selection)
   supports component permutations, repeated components, masked
   assignments and subtraction from sampled values.
   [Independent texture weights](audits/d3d11.md#independent-texture-weights-on-gen6)
   let each sample use its own arithmetic before a sum or product.
   The interpreters handle unsupported operations and failed submissions.
   [DevLink shader comparison](audits/d3d11.md#elitebook-two-sampler-shader-readback)
   verified two point samples and paired floating-point operations on
   the EliteBook. [DirectCompute on the same boot](audits/d3d11.md#elitebook-directcompute-dispatch)
   verified eight buffer dispatches through D3D11, including partial
   writes and short final tiles. The [unattended profiles](audits/d3d11.md#elitebook-graphics-profiles)
   verified Gen6 raster coverage in nine D3D and GL paths with
   DxDiag's chevron. Extend these paths to additional
   shader expressions and formats.
   Use the [combined diagnostic](audits/d3d11.md#combined-graphics-diagnostic)
   to verify the Intel lab readback path on the laptop. Reuse the same input data and expected outputs with
   the software and Intel paths. Record which backend executed each stage.
   Require GPU completion and readback for hardware checks. A software
   fallback can keep an application running but cannot pass a GPU test.
   Defer throughput tuning until the relevant results agree.

## Release criteria

Keep unsupported operations explicit. The examples above are smoke tests.
Before raising a version or feature level, audit the complete required API,
formats, shader behavior and limits against the applicable specification.
Track D3D12 device creation separately from title compatibility.

* [OpenGL 3.0 specification](https://registry.khronos.org/OpenGL/specs/gl/glspec30.pdf)
  and [OpenGL 3.1 specification](https://registry.khronos.org/OpenGL/specs/gl/glspec31.pdf)
* [Direct3D feature levels](https://learn.microsoft.com/en-us/windows/win32/direct3d11/overviews-direct3d-11-devices-downlevel-intro)
* [D3D10.x compute capability](https://learn.microsoft.com/en-us/windows/win32/api/d3d11/ns-d3d11-d3d11_feature_data_d3d10_x_hardware_options)
  and [compute shader restrictions](https://learn.microsoft.com/en-us/windows/win32/direct3d11/direct3d-11-advanced-stages-compute-shader)
