# Graphics API bring-up

The initial targets are OpenGL 3.0 then 3.1, Direct3D 10.1 and the Direct3D
11 API at feature level 10_1. Test Shader Model 4.1 compute separately.
These are development goals. See the [provider contracts](../user/CONTRACTS.md#graphics-kernel-and-gdi32-thunks)
for current application support and [Gen6 acceleration](HARDWARE.md#experimental-gen6-application-rendering)
for automatic hardware selection and software fallback.
The [compatibility inventory](audits/graphics-compatibility.md) lists missing
commands, unsupported methods, behavior limits and gaps in test coverage.

The standard runtime now shares [VirGL triangle submission](audits/d3d11.md#shared-virgl-triangle-submission)
between WGL and Direct3D 10 through 11. [Adjacent Direct3D draws](audits/d3d11.md#adjacent-virgl-draws)
can share one submission and readback. [Retained VirGL targets](audits/d3d11.md#retained-virgl-targets)
preserve color and depth across explicit flushes and full packets.
[Direct DXGI presentation](audits/d3d11.md#direct-dxgi-presentation) can
publish an eligible window from the retained color plane. The final
draw and blit can [share one fence](audits/d3d11.md#combined-dxgi-draw-and-blit).
DxDiag counts direct presents separately from readbacks. Keep the replay
and window restoration checks when adding an Intel batch path alongside
Gen6 tiles.

## What to build next

1. **Direct3D resources and presentation.** The [x64 resource probe](audits/d3d11.md)
   covers immediate-context ownership, buffers and textures, readback,
   render-target views and clears, presentation and resize. The
   [combined creation probe](audits/d3d11.md#device-and-swap-chain-creation)
   tests D3D11 profile selection, 10_0 rendering and compute. The
   [adapter checks](audits/d3d11.md#d3d11-software-adapter-selection) cover
   the default feature list and explicit software adapter selection.
   Extend the probes to additional views, subresources and formats.
   The standard x64 runtime includes the CPU test device. Keep its
   documented subset explicit until it supports a complete feature level.
   The [D3D9 checks](audits/d3d11.md#direct3d-9-depth-and-indexed-draws)
   exercise indexed fixed-function draws, depth and two-sided stencil.
   The [declaration and pixel shader checks](audits/d3d11.md#direct3d-9-declarations-and-pixel-shaders)
   cover multiple vertex streams and paired SDK-compiled vs_2_0 and
   ps_2_0 programs. [Indexed instancing](audits/d3d11.md#direct3d-9-indexed-instancing)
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
   Add Texture3D storage, transfers and volume sampling next.
   The [OpenGL instancing checks](audits/ioquake3.md#instancing-checks)
   cover selected GLSL 1.30 and 1.40 inputs and outputs. The [array checks](audits/ioquake3.md#primitive-restart-and-multiple-draws)
   cover restart, range draws and multi-draw. The [uniform buffer checks](audits/ioquake3.md#uniform-buffer-checks)
   cover GLSL 1.40 shared and std140 blocks, indexed bindings and
   shader input updates. The [transform feedback checks](audits/ioquake3.md#transform-feedback-checks)
   cover vertex capture, primitive queries and drawing from captured
   buffers. Track the remaining shader language, block member types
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
   Extend the renderer to multisampling and packed depth-stencil textures.
3. **Compute.** The [cs_4_1 probe](audits/d3d11.md#geometry-and-compute)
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
   integer or floating-point combination. [Two-dimensional dispatches](audits/d3d11.md#two-dimensional-compute-dispatches)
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
Keep DX12 device creation and title compatibility separate from these goals.

* [OpenGL 3.0 specification](https://registry.khronos.org/OpenGL/specs/gl/glspec30.pdf)
  and [OpenGL 3.1 specification](https://registry.khronos.org/OpenGL/specs/gl/glspec31.pdf)
* [Direct3D feature levels](https://learn.microsoft.com/en-us/windows/win32/direct3d11/overviews-direct3d-11-devices-downlevel-intro)
* [D3D10.x compute capability](https://learn.microsoft.com/en-us/windows/win32/api/d3d11/ns-d3d11-d3d11_feature_data_d3d10_x_hardware_options)
  and [compute shader restrictions](https://learn.microsoft.com/en-us/windows/win32/direct3d11/direct3d-11-advanced-stages-compute-shader)
