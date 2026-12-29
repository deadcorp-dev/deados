# Direct3D and OpenGL compatibility gaps

Snapshot of DeadOS **7574cd5** for Windows desktop applications. The
[graphics plan](../GRAPHICS.md) targets OpenGL 3.0 and 3.1, D3D10.1 and
D3D11 at feature level 10_1. Treat SM4.1 compute as a separate goal.

The [name index](graphics-name-index.md) lists missing imports by DLL,
methods on absent interfaces and unresolved commands by GL and WGL extension.

The [software adapter checks](d3d11.md#d3d11-software-adapter-selection),
[D3D11 threading checks](d3d11.md#concurrent-d3d11-device-use) and
[rasterizer checks](d3d11.md#d3d10-and-d3d11-rasterizer-state) cover
subsequent changes to device creation, `IDXGIDevice` and rendering.
The [geometry shader resource checks](d3d11.md#geometry-shader-resource-reads)
cover GSSetShaderResources, GSGetShaderResources, GSSetSamplers and
GSGetSamplers on D3D10, D3D10.1 and D3D11. The method lists and counts
below retain the original snapshot. Later [discard chain checks](d3d11.md#discard-chain-status-and-presentation-counts)
cover one to three buffers, status-only presents and counts on
D3D10 through D3D11. The [rectangle texture checks](ioquake3.md#rectangle-textures)
cover floating-point GLSL samplers in pixel coordinates. See the later [D3D12 flip-chain
checks](d3d12.md#windowed-flip-chains) for DXGI factory interfaces
through version 4, adapter lookup and windowed presentation. The
[graphics pipeline checks](d3d12.md#graphics-pipelines-and-draws)
cover D3D12 root constants, DXBC shaders and triangle drawing. The
[descriptor checks](d3d12.md#texture-sampling-and-descriptor-tables)
exercise static and heap samplers and shader-visible 2D views.
The [output tests](d3d12.md#depth-and-blending) compare D32 depth
and color after overlapping draws, masking and blending.

## Where applications first fail

1. A program importing an absent DLL or entry point can fail before it creates a window.
   At the snapshot the GL provider lacked 235 of 336 desktop 1.0 and 1.1 command names.
   GLU and the common shader compilers have no bundled runtime.
   [D3D12](d3d12.md) now supports a subset of commands, resources and graphics pipelines.
   [D3D1](d3d11.md#original-direct3d-execute-buffers), [D3D2](d3d11.md#windowed-direct3d-2), [D3D3](d3d11.md#windowed-direct3d-3), [D3D7](d3d11.md#windowed-direct3d-7) and [D3D8](d3d11.md#windowed-direct3d-8)
   are available only to 32-bit applications.
2. [D3D10, 10.1 and 11](d3d11.md#x86-and-x64-devices) support the CPU
   device on both architectures. Eligible [textured and blended draws](d3d11.md#ordered-texture-sampling)
   use VirGL internally. Hardware driver selection remains unsupported.
   D3D9Ex supports windowed devices only. WGL has one window format and [limited context creation](ioquake3.md#context-creation-and-sharing).
3. Applications that create a device can still encounter unsupported state, shaders,
   resource formats, queries or presentation. A test scene exercises one combination.
   A returned level, version or pointer cannot establish conformance.

The [Chrome homepage run](chrome-launch.md#rendering-the-homepage) selected
SwiftShader and disabled GPU compositing. Its success leaves native ANGLE over
D3D11, hardware WebGL and GPU compositing unverified.

## How to read the counts

This static inventory compares x64 and x86 named exports against
[the manifest](../../user/runtime/exports.json), inspects
[WGL lookup](../../user/win32/src/graphics_api/programmable.rs)
and maps public interface methods to DeadOS dispatch tables.
The eight DLLs were opengl32, gdi32, ddraw, d3d9, d3d10, d3d10_1, d3d11 and dxgi.
The two architectures had the same named exports for those providers.

- **Absent** means no bundled entry point or interface was identified. Third-party
  runtimes supplied by applications may change what loads.
- **Rejected** and **faults** identify explicit failure handlers. Several void
  D3D10/11 commands record an error visible through GetDeviceRemovedReason.
- **Restricted** covers narrower behavior, fixed answers and no-ops.
  Other handlers are present in source. Their full semantics remain unverified.
- Interface counts cover the SDK and supplementary header sets below.
  Count each method at its declaring interface, excluding inherited slots and IUnknown.
  Specialized helpers, debug, video and optional capabilities are included.
  These counts do not measure feature-level compliance.

## Direct3D and related interfaces

| Family | Interfaces reviewed | Absent interfaces | Methods on absent interfaces | Explicit failure handlers on present interfaces |
| --- | ---: | ---: | ---: | ---: |
| DirectDraw | 13 | 10 | 244 | 31 |
| D3D 1–7 | 20 | 20 | 219 | 0 |
| D3D retained mode | 48 | 48 | 713 | 0 |
| D3D 8 | 12 | 12 | 157 | 0 |
| D3D 9 | 25 | 12 | 65 | 35 |
| D3D 10 | 55 | 33 | 216 | 26 |
| D3D 11 | 95 | 73 | 360 | 57 |
| D3D 12 | 142 | 142 | 533 | 0 |
| DXGI | 46 | 39 | 163 | 10 |
| DXCore | 5 | 5 | 23 | 0 |
| Shader tools | 30 | 30 | 134 | 0 |

The x64 paths determine whether D3D10/11 interfaces are counted as present.
The retained-mode and D3D8 rows are historical supplements.

### DXGI

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Factory and discovery** | Only CreateDXGIFactory and CreateDXGIFactory1. One boot-time registry, no factory 2–7, adapter 2–4, hotplug events, GPU preference selection, adapter budgets or output objects. PCI IDs and memory fields are zero. | [dxgi.rs](../../user/win32/src/dxgi.rs) |
| **Object and device interop** | No working private-data store, general window association, software-adapter creation, IDXGIDevice family on the D3D device, IDXGIResource, IDXGISurface, keyed mutex or shared handles. This blocks many Direct2D, capture and cross-process paths. | [dxgi.rs](../../user/win32/src/dxgi.rs) |
| **Swap-chain creation** | One windowed discard buffer, RGBA8 or BGRA8 UNORM, sample count 1, quality 0, render-target output usage, no flags, default scan line and scaling. Base D3D10 rejects BGRA chains. No HWND factory2, CoreWindow, composition or flip-model chains. | [swap.rs](../../user/win32/src/dxgi/d3d11/swap.rs) |
| **Presentation and resize** | Present accepts only interval 0 and flags 0. No TEST, DO_NOT_WAIT, tearing flags, synchronized intervals, Present1 dirty rectangles, frame latency control, statistics, last-present count, target resize or fullscreen transition. Release buffer and view references before resizing. | [swap.rs](../../user/win32/src/dxgi/d3d11/swap.rs) |
| **Display management** | No output mode enumeration through DXGI, mode matching, output ownership, gamma control, vertical blank wait, desktop duplication, overlays, stereo, color-space negotiation or HDR metadata. No newer debug factory or debug interface. | [dxgi.rs](../../user/win32/src/dxgi.rs) |

<details>
<summary>Missing interfaces (39)</summary>

`IDXGIAdapter2`, `IDXGIAdapter3`, `IDXGIAdapter4`, `IDXGIDebug`, `IDXGIDebug1`,
`IDXGIDecodeSwapChain`, `IDXGIDevice`, `IDXGIDevice1`, `IDXGIDevice2`, `IDXGIDevice3`,
`IDXGIDevice4`, `IDXGIDisplayControl`, `IDXGIFactory2`, `IDXGIFactory3`, `IDXGIFactory4`,
`IDXGIFactory5`, `IDXGIFactory6`, `IDXGIFactory7`, `IDXGIFactoryMedia`, `IDXGIInfoQueue`,
`IDXGIKeyedMutex`, `IDXGIOutput`, `IDXGIOutput1`, `IDXGIOutput2`, `IDXGIOutput3`,
`IDXGIOutput4`, `IDXGIOutput5`, `IDXGIOutput6`, `IDXGIOutputDuplication`, `IDXGIResource`,
`IDXGIResource1`, `IDXGISurface`, `IDXGISurface1`, `IDXGISurface2`, `IDXGISwapChain1`,
`IDXGISwapChain2`, `IDXGISwapChain3`, `IDXGISwapChain4`, `IDXGISwapChainMedia`

</details>

<details>
<summary>IDXGIObject · rejected or faulting methods (2)</summary>

`SetPrivateData`, `SetPrivateDataInterface`

</details>

<details>
<summary>IDXGIObject · fixed or restricted methods identified in the table review (1)</summary>

`GetPrivateData`

</details>

<details>
<summary>IDXGIFactory · rejected or faulting methods (1)</summary>

`CreateSoftwareAdapter`

</details>

<details>
<summary>IDXGIFactory · fixed or restricted methods identified in the table review (2)</summary>

`MakeWindowAssociation`, `GetWindowAssociation`

</details>

<details>
<summary>IDXGIAdapter · rejected or faulting methods (1)</summary>

`CheckInterfaceSupport`

</details>

<details>
<summary>IDXGIAdapter · fixed or restricted methods identified in the table review (1)</summary>

`EnumOutputs`

</details>

<details>
<summary>IDXGISwapChain · rejected or faulting methods (6)</summary>

`SetFullscreenState`, `GetFullscreenState`, `ResizeTarget`, `GetContainingOutput`,
`GetFrameStatistics`, `GetLastPresentCount`

</details>

### DirectDraw

The original lists below predate [DirectDraw and Direct3D 7](d3d11.md#windowed-direct3d-7).
The current providers include DirectDraw 2, 4 and 7 and
IDirectDrawClipper, plus Direct3D 1, 2, 3 and 7 devices on x86.

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Legacy 2D front end** | The original interfaces support virtual indexed and RGB565 modes. DirectDraw 2, 4 and 7 support windowed 32-bit surfaces and an HWND clipper. General clipping, physical exclusive mode, stretching, overlays and vblank sync remain missing. | [ddraw.rs](../../user/win32/src/ddraw.rs) |

<details>
<summary>Missing interfaces (10)</summary>

`IDirectDraw2`, `IDirectDraw4`, `IDirectDraw7`, `IDirectDrawClipper`, `IDirectDrawColorControl`,
`IDirectDrawGammaControl`, `IDirectDrawSurface2`, `IDirectDrawSurface3`, `IDirectDrawSurface4`,
`IDirectDrawSurface7`

</details>

<details>
<summary>IDirectDraw · rejected or faulting methods (13)</summary>

`Compact`, `CreateClipper`, `DuplicateSurface`, `EnumSurfaces`, `FlipToGDISurface`, `GetCaps`,
`GetFourCCCodes`, `GetGDISurface`, `GetMonitorFrequency`, `GetScanLine`,
`GetVerticalBlankStatus`, `Initialize`, `WaitForVerticalBlank`

</details>

<details>
<summary>IDirectDrawSurface · rejected or faulting methods (18)</summary>

`AddAttachedSurface`, `AddOverlayDirtyRect`, `BltBatch`, `DeleteAttachedSurface`,
`EnumAttachedSurfaces`, `EnumOverlayZOrders`, `GetBltStatus`, `GetClipper`, `GetDC`,
`GetFlipStatus`, `GetOverlayPosition`, `Initialize`, `ReleaseDC`, `SetClipper`,
`SetOverlayPosition`, `UpdateOverlay`, `UpdateOverlayDisplay`, `UpdateOverlayZOrder`

</details>

### D3D 1–7

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Immediate mode** | The x86 Direct3D 7 HAL supports one windowed color target, [D16 and D24S8 attachments](d3d11.md#directdraw-depth-surfaces) and [two texture stages shared with Direct3D 3](d3d11.md#direct3d-3-and-7-light-maps). [Vertex buffers and strided draws](d3d11.md#direct3d-7-vertex-buffers) use the shared renderer. [Direct3D 3](d3d11.md#windowed-direct3d-3) adds viewport and texture objects, Begin and BeginIndexed. [Direct3D 2](d3d11.md#windowed-direct3d-2) supports material backgrounds, texture handles and typed vertices. [Original execute buffers](d3d11.md#original-direct3d-execute-buffers) support lit, prelit and transformed triangle lists with [matrix handles](d3d11.md#execute-buffer-matrices). [Viewport lights](d3d11.md#legacy-light-objects) provide diffuse lighting across versions 1 through 3. [VirGL](d3d11.md#virgl-directional-vertex-lighting) can process directional lights on Direct3D 2, 3 and 7 through 9Ex. | [Windowed Direct3D 7](d3d11.md#windowed-direct3d-7) |

<details>
<summary>Missing interfaces (20)</summary>

`IDirect3D`, `IDirect3D2`, `IDirect3D3`, `IDirect3D7`, `IDirect3DDevice`, `IDirect3DDevice2`,
`IDirect3DDevice3`, `IDirect3DDevice7`, `IDirect3DExecuteBuffer`, `IDirect3DLight`,
`IDirect3DMaterial`, `IDirect3DMaterial2`, `IDirect3DMaterial3`, `IDirect3DTexture`,
`IDirect3DTexture2`, `IDirect3DVertexBuffer`, `IDirect3DVertexBuffer7`, `IDirect3DViewport`,
`IDirect3DViewport2`, `IDirect3DViewport3`

</details>

### D3D retained mode

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Optional legacy runtime** | No bundled Direct3DRMCreate, retained objects, scene graph, frames, faces, meshes, animations, materials or retained renderer. This is a separate historical runtime. | [exports.json](../../user/runtime/exports.json) |

<details>
<summary>Missing interfaces (48)</summary>

`IDirect3DRM`, `IDirect3DRM2`, `IDirect3DRM3`, `IDirect3DRMAnimation`, `IDirect3DRMAnimation2`,
`IDirect3DRMAnimationArray`, `IDirect3DRMAnimationSet`, `IDirect3DRMAnimationSet2`,
`IDirect3DRMArray`, `IDirect3DRMClippedVisual`, `IDirect3DRMDevice`, `IDirect3DRMDevice2`,
`IDirect3DRMDevice3`, `IDirect3DRMDeviceArray`, `IDirect3DRMFace`, `IDirect3DRMFace2`,
`IDirect3DRMFaceArray`, `IDirect3DRMFrame`, `IDirect3DRMFrame2`, `IDirect3DRMFrame3`,
`IDirect3DRMFrameArray`, `IDirect3DRMInterpolator`, `IDirect3DRMLight`, `IDirect3DRMLightArray`,
`IDirect3DRMMaterial`, `IDirect3DRMMaterial2`, `IDirect3DRMMesh`, `IDirect3DRMMeshBuilder`,
`IDirect3DRMMeshBuilder2`, `IDirect3DRMMeshBuilder3`, `IDirect3DRMObject`, `IDirect3DRMObject2`,
`IDirect3DRMObjectArray`, `IDirect3DRMPicked2Array`, `IDirect3DRMPickedArray`,
`IDirect3DRMProgressiveMesh`, `IDirect3DRMShadow`, `IDirect3DRMShadow2`, `IDirect3DRMTexture`,
`IDirect3DRMTexture2`, `IDirect3DRMTexture3`, `IDirect3DRMUserVisual`, `IDirect3DRMViewport`,
`IDirect3DRMViewport2`, `IDirect3DRMViewportArray`, `IDirect3DRMVisual`,
`IDirect3DRMVisualArray`, `IDirect3DRMWrap`

</details>

### D3D 8

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Factory and device** | The x86 provider handles windowed HAL and one back buffer. No exclusive mode, multisampling or additional chains. | [Factory](../../user/win32/src/d3d9/eight.rs) |
| **Drawing and resources** | The fixed-function subset supports flexible vertex formats, [two texture stages](d3d11.md#direct3d-8-and-9-light-maps) and indexed draws. No shader handles, state blocks, volume textures, cube maps or partial render-target readback. | [Device](../../user/win32/src/d3d9/device/v8.rs) and [guest checks](d3d11.md#windowed-direct3d-8) |

<details>
<summary>Missing interfaces at the original snapshot (12)</summary>

`IDirect3D8`, `IDirect3DBaseTexture8`, `IDirect3DCubeTexture8`, `IDirect3DDevice8`,
`IDirect3DIndexBuffer8`, `IDirect3DResource8`, `IDirect3DSurface8`, `IDirect3DSwapChain8`,
`IDirect3DTexture8`, `IDirect3DVertexBuffer8`, `IDirect3DVolume8`, `IDirect3DVolumeTexture8`

</details>

### D3D 9

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Device and Ex** | One windowed HAL adapter. Since the snapshot, x86 and x64 support parts of IDirect3D9Ex, IDirect3DDevice9Ex and IDirect3DSwapChain9Ex. Missing features include GPU scheduling, residency queries, convolution, ComposeRects, present statistics, 9On12, software-device registration, video and authenticated channels. | [9Ex checks](d3d11.md#windowed-direct3d-9ex) |
| **Window and presentation** | One 32-bit windowed back buffer. No fullscreen, extra chains, scan-line status, front-buffer capture or MSAA. Only DEFAULT, ONE and IMMEDIATE intervals. Timer pacing cannot establish physical vblank sync. Cursor position is a no-op, gamma reads are identity and enabled dialog mode fails. | [device.rs](../../user/win32/src/d3d9/device.rs) |
| **Textures and allocation** | 2D textures up to 8192 per axis, 256 MiB budget for charged allocations. No cubes or volumes. A8R8G8B8 and X8R8G8B8 color targets. Four packed 16-bit formats and DXT1–5 are texture inputs only. No compressed or packed autogeneration. No general shared or private resource data. | [resource.rs](../../user/win32/src/d3d9/resource.rs) |
| **Sampling and stage combination** | Two [fixed-function stages](d3d11.md#direct3d-8-and-9-light-maps). Only 14 texture operations including disable. Limited diffuse/current, texture and factor arguments. U/V wrap, mirror, [mirror-once](d3d11.md#mirror-once-addressing), clamp and border, point or linear filtering. No anisotropy, palette operations, temporary stage register or third stage. | [raster.rs](../../user/win32/src/d3d9/raster.rs) |
| **Fixed function and lighting** | Up to [eight active lights with independent indices](d3d11.md#direct3d-light-indices), including point lights, directional lights and [spotlights shared with 7 and 8](d3d11.md#direct3d-spotlights). No specular highlights, table or range fog, shader fog, user clipping planes, matrix palette skinning, indexed vertex blending, n-patch rendering or patch draws. Linear vertex fog only. Solid fill required. | [raster.rs](../../user/win32/src/d3d9/raster.rs) |
| **Vertex input and instancing** | 16 streams. Stream-frequency instancing needs indexed programmable draws. User-pointer draws use stream zero at frequency one. Limited declarations, position, normal, color and UV forms. No ProcessVertices. Fixed-function texture transform supports the two-coordinate path only. | [declaration.rs](../../user/win32/src/d3d9/declaration.rs) |
| **Vertex and pixel shader models** | Subsets of [Shader Model 2](d3d11.md#direct3d-9-shader-arithmetic) and [Shader Model 3](d3d11.md#direct3d-9-shader-model-3). Both have 256 vertex float constants. Model 2 has 12 temporaries and 32 pixel float constants. Model 3 has 32 temporaries, 224 pixel float constants and semantic linkage. At most two direct pixel TEXLD reads and one color output. The [Model 3 control flow subset](d3d11.md#direct3d-9-shader-control-flow) supports Boolean and integer constant banks, comparisons, counted loops, breaks and loop-relative vertex constants. No 1.x shaders, predication, subroutines, dependent reads or vertex textures. | [program.rs](../../user/win32/src/d3d9/shader/program.rs) |
| **Depth and raster state** | Single D16, D24X8 or D24S8 surface. No depth locking, W buffering, depth bias or multiple simultaneous color targets. State setters store more values than drawing implements. Check pixels as well as HRESULT and state readback. | [depth.rs](../../user/win32/src/d3d9/depth.rs) |
| **Lifetime, utilities and queries** | No state blocks, clip status, GetDC or ReleaseDC on surfaces. PreLoad has no operation, eviction reports success without work. Only event, occlusion, timestamp, frequency and disjoint queries. No full asynchronous scheduling or full query set. | [device.rs](../../user/win32/src/d3d9/device.rs) |
| **Nested occlusion** | The Intel and NVIDIA HALs returned different counts for the outer query. The provider tracks separate intervals. The Intel software vertex processing path also differs on a viewport depth test. | [Query comparisons](d3d11.md#windowed-direct3d-9ex) |

<details>
<summary>Missing interfaces (12)</summary>

`IDirect3D9Ex`, `IDirect3D9ExOverlayExtension`, `IDirect3DAuthenticatedChannel9`,
`IDirect3DCryptoSession9`, `IDirect3DCubeTexture9`, `IDirect3DDevice9Ex`,
`IDirect3DDevice9On12`, `IDirect3DDevice9Video`, `IDirect3DStateBlock9`,
`IDirect3DSwapChain9Ex`, `IDirect3DVolume9`, `IDirect3DVolumeTexture9`

</details>

<details>
<summary>IDirect3D9 · rejected or faulting methods (1)</summary>

`RegisterSoftwareDevice`

</details>

<details>
<summary>IDirect3DDevice9 · rejected or faulting methods at the original snapshot (29)</summary>

`SetCursorProperties`, `CreateAdditionalSwapChain`, `GetRasterStatus`, `CreateVolumeTexture`,
`CreateCubeTexture`, `GetFrontBufferData`, `SetClipPlane`, `GetClipPlane`, `CreateStateBlock`,
`BeginStateBlock`, `EndStateBlock`, `SetClipStatus`, `GetClipStatus`, `SetPaletteEntries`,
`GetPaletteEntries`, `SetCurrentTexturePalette`, `GetCurrentTexturePalette`, `ProcessVertices`,
`SetVertexShaderConstantI`, `GetVertexShaderConstantI`, `SetVertexShaderConstantB`,
`GetVertexShaderConstantB`, `SetPixelShaderConstantI`, `GetPixelShaderConstantI`,
`SetPixelShaderConstantB`, `GetPixelShaderConstantB`, `DrawRectPatch`, `DrawTriPatch`,
`DeletePatch`

</details>

<details>
<summary>IDirect3DDevice9 · fixed or restricted methods identified in the table review (8)</summary>

`EvictManagedResources`, `SetCursorPosition`, `ShowCursor`, `SetDialogBoxMode`, `SetGammaRamp`,
`GetGammaRamp`, `SetNPatchMode`, `GetNPatchMode`

</details>

<details>
<summary>IDirect3DSwapChain9 · rejected or faulting methods (2)</summary>

`GetFrontBufferData`, `GetRasterStatus`

</details>

<details>
<summary>IDirect3DResource9 · rejected or faulting methods (1)</summary>

`SetPrivateData`

</details>

<details>
<summary>IDirect3DResource9 · fixed or restricted methods identified in the table review (3)</summary>

`GetPrivateData`, `FreePrivateData`, `PreLoad`

</details>

<details>
<summary>IDirect3DSurface9 · rejected or faulting methods (2)</summary>

`GetDC`, `ReleaseDC`

</details>

<details>
<summary>Formats outside the texture and surface query (50)</summary>

`D3DFMT_R8G8B8`, `D3DFMT_R3G3B2`, `D3DFMT_A8`, `D3DFMT_A8R3G3B2`, `D3DFMT_X4R4G4B4`,
`D3DFMT_A2B10G10R10`, `D3DFMT_A8B8G8R8`, `D3DFMT_X8B8G8R8`, `D3DFMT_G16R16`,
`D3DFMT_A2R10G10B10`, `D3DFMT_A16B16G16R16`, `D3DFMT_A8P8`, `D3DFMT_P8`, `D3DFMT_L8`,
`D3DFMT_A8L8`, `D3DFMT_A4L4`, `D3DFMT_V8U8`, `D3DFMT_L6V5U5`, `D3DFMT_X8L8V8U8`,
`D3DFMT_Q8W8V8U8`, `D3DFMT_V16U16`, `D3DFMT_A2W10V10U10`, `D3DFMT_UYVY`, `D3DFMT_R8G8_B8G8`,
`D3DFMT_YUY2`, `D3DFMT_G8R8_G8B8`, `D3DFMT_D16_LOCKABLE`, `D3DFMT_D32`, `D3DFMT_D15S1`,
`D3DFMT_D24X4S4`, `D3DFMT_D32F_LOCKABLE`, `D3DFMT_D24FS8`, `D3DFMT_D32_LOCKABLE`,
`D3DFMT_S8_LOCKABLE`, `D3DFMT_L16`, `D3DFMT_VERTEXDATA`, `D3DFMT_INDEX16`, `D3DFMT_INDEX32`,
`D3DFMT_Q16W16V16U16`, `D3DFMT_MULTI2_ARGB8`, `D3DFMT_R16F`, `D3DFMT_G16R16F`,
`D3DFMT_A16B16G16R16F`, `D3DFMT_R32F`, `D3DFMT_G32R32F`, `D3DFMT_A32B32G32R32F`,
`D3DFMT_CxV8U8`, `D3DFMT_A1`, `D3DFMT_A2B10G10R10_XR_BIAS`, `D3DFMT_BINARYBUFFER`

</details>

<details>
<summary>Unsupported query types (10)</summary>

`D3DQUERYTYPE_VCACHE`, `D3DQUERYTYPE_RESOURCEMANAGER`, `D3DQUERYTYPE_VERTEXSTATS`,
`D3DQUERYTYPE_PIPELINETIMINGS`, `D3DQUERYTYPE_INTERFACETIMINGS`, `D3DQUERYTYPE_VERTEXTIMINGS`,
`D3DQUERYTYPE_PIXELTIMINGS`, `D3DQUERYTYPE_BANDWIDTHTIMINGS`, `D3DQUERYTYPE_CACHEUTILIZATION`,
`D3DQUERYTYPE_MEMORYPRESSURE`

</details>

<details>
<summary>Unsupported values in the reviewed state groups (12)</summary>

`D3DTOP_ADDSIGNED2X`, `D3DTOP_BLENDTEXTUREALPHAPM`, `D3DTOP_PREMODULATE`,
`D3DTOP_MODULATEALPHA_ADDCOLOR`, `D3DTOP_MODULATECOLOR_ADDALPHA`,
`D3DTOP_MODULATEINVALPHA_ADDCOLOR`, `D3DTOP_MODULATEINVCOLOR_ADDALPHA`, `D3DTOP_BUMPENVMAP`,
`D3DTOP_BUMPENVMAPLUMINANCE`, `D3DTOP_DOTPRODUCT3`, `D3DTOP_MULTIPLYADD`, `D3DTOP_LERP`

</details>

<details>
<summary>Opcodes without a decoder path at the original snapshot (71)</summary>

`D3DSIO_NOP`, `D3DSIO_RCP`, `D3DSIO_RSQ`, `D3DSIO_SLT`, `D3DSIO_SGE`, `D3DSIO_EXP`,
`D3DSIO_LOG`, `D3DSIO_LIT`, `D3DSIO_DST`, `D3DSIO_LRP`, `D3DSIO_FRC`, `D3DSIO_M4x4`,
`D3DSIO_M4x3`, `D3DSIO_M3x4`, `D3DSIO_M3x3`, `D3DSIO_M3x2`, `D3DSIO_CALL`, `D3DSIO_CALLNZ`,
`D3DSIO_LOOP`, `D3DSIO_RET`, `D3DSIO_ENDLOOP`, `D3DSIO_LABEL`, `D3DSIO_POW`, `D3DSIO_CRS`,
`D3DSIO_SGN`, `D3DSIO_ABS`, `D3DSIO_NRM`, `D3DSIO_SINCOS`, `D3DSIO_REP`, `D3DSIO_ENDREP`,
`D3DSIO_IF`, `D3DSIO_IFC`, `D3DSIO_ELSE`, `D3DSIO_ENDIF`, `D3DSIO_BREAK`, `D3DSIO_BREAKC`,
`D3DSIO_MOVA`, `D3DSIO_DEFB`, `D3DSIO_DEFI`, `D3DSIO_TEXCOORD`, `D3DSIO_TEXKILL`,
`D3DSIO_TEXBEM`, `D3DSIO_TEXBEML`, `D3DSIO_TEXREG2AR`, `D3DSIO_TEXREG2GB`, `D3DSIO_TEXM3x2PAD`,
`D3DSIO_TEXM3x2TEX`, `D3DSIO_TEXM3x3PAD`, `D3DSIO_TEXM3x3TEX`, `D3DSIO_RESERVED0`,
`D3DSIO_TEXM3x3SPEC`, `D3DSIO_TEXM3x3VSPEC`, `D3DSIO_EXPP`, `D3DSIO_LOGP`, `D3DSIO_CND`,
`D3DSIO_TEXREG2RGB`, `D3DSIO_TEXDP3TEX`, `D3DSIO_TEXM3x2DEPTH`, `D3DSIO_TEXDP3`,
`D3DSIO_TEXM3x3`, `D3DSIO_TEXDEPTH`, `D3DSIO_CMP`, `D3DSIO_BEM`, `D3DSIO_DP2ADD`, `D3DSIO_DSX`,
`D3DSIO_DSY`, `D3DSIO_TEXLDD`, `D3DSIO_SETP`, `D3DSIO_TEXLDL`, `D3DSIO_BREAKP`, `D3DSIO_PHASE`

</details>

### D3D 10–11

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Device creation and architecture** | x86 and x64 support the CPU test device through WARP selection. D3D11 also accepts an explicit software adapter and concurrent resource creation. Hardware, reference, debug, deferred contexts and complete feature levels remain open. | [SDK probes](d3d11.md#x86-and-x64-devices) |
| **Resource limits** | Buffers up to 64 MiB. Constant buffers are 16-byte multiples up to 64 KiB with exclusive binding. Textures up to 8192 per axis and 512 slices, at most 512 MiB by the resource check. The snapshot lacked cubes. [Single cube maps](d3d11.md#cube-map-textures) and [feature level 10.1 cube arrays](d3d11.md#cube-map-arrays) now support direction-based sampling and filtering across faces. [Texture3D](d3d11.md#volume-textures) adds single-sample color volumes for shader reads, CPU transfers, rendering to depth planes and power-of-two mip generation. [Texture1D](d3d11.md#one-dimensional-textures) covers uncompressed inputs, array views, color and depth outputs, transfers and power-of-two mip generation. No multi-slice dynamic textures or dynamic mip chains. [MSAA](d3d11.md#multisampling-and-line-antialiasing) and [individual sample loads](d3d11.md#multisampled-shader-reads-and-alpha-to-coverage) extend to [color and depth arrays](d3d11.md#depth-texture-arrays). Single-sample depth views can select a mip. Multisampled swap chains remain open. | [resource.rs](../../user/win32/src/dxgi/d3d11/resource.rs) |
| **Format families** | CheckFormatSupport accepted 17 formats at the snapshot. Later work added [D16_UNORM](d3d11.md#d16-depth-buffers) with R16_TYPELESS storage and R16_UNORM reads, plus R32_TYPELESS, R32_FLOAT, R24G8_TYPELESS and R24_UNORM_X8_TYPELESS for [depth textures](d3d11.md#depth-textures-and-comparison-sampling). [R8_UNORM](d3d11.md#r8-unorm-color-targets), [R8G8_UNORM](d3d11.md#r8g8-unorm-color-targets), [R16_UNORM](d3d11.md#r16-unorm-color-targets), [R16_FLOAT](d3d11.md#r16-float-color-targets), [R16G16_FLOAT](d3d11.md#r16g16-float-color-targets), [R16G16_UNORM](d3d11.md#r16g16-unorm-color-targets), [R16G16B16A16_FLOAT](d3d11.md#r16g16b16a16-float-color-targets), [R16G16B16A16_UNORM](d3d11.md#r16g16b16a16-unorm-color-targets), [R32_FLOAT](d3d11.md#r32-float-color-targets) and [R10G10B10A2_UNORM](d3d11.md#packed-rgb10a2-color-targets) support blending, automatic mip generation and multisample resolve with typed views on typed or typeless storage. [A8_UNORM](d3d11.md#a8-unorm-color-targets) and [R11G11B10_FLOAT](d3d11.md#packed-r11g11b10-float-color-targets) support the same operations on typed storage. [BC4_UNORM](d3d11.md#bc4-unorm-textures), [BC5_UNORM](d3d11.md#bc5-unorm-textures) and [their signed variants](d3d11.md#signed-bc4-and-bc5-textures) support single-sample shader inputs and transfers on typed and typeless storage. No general float, integer, other packed color, BC6H, BC7, planar or video textures. The query now reports vertex and index buffer support and [typed shader loads](d3d11.md#typed-graphics-buffer-loads) independently of texture support. | [blocks.rs](../../user/win32/src/dxgi/d3d11/resource/blocks.rs) |
| **Views and transfers** | Typeless storage needs a compatible typed view. [Depth shader views](d3d11.md#depth-textures-and-comparison-sampling) support 24-bit and 32-bit depth. No general format reinterpretation, read-only depth views or stencil shader views. Compressed top levels need four-texel alignment, cannot render or autogenerate. Mip generation requires eligible power-of-two color targets. Synchronous transfers, limited staging and discard maps, one mapped subresource per resource. | [resource.rs](../../user/win32/src/dxgi/d3d11/resource.rs) |
| **Input assembler** | At the snapshot only triangle lists rendered. [Later work](d3d11.md#points-lines-strips-and-wireframes) added points, lines and strips. [SV_PrimitiveID](d3d11.md#primitive-ids) counts assembled primitives per instance and supports geometry shader replacement and stream output. [Adjacency](d3d11.md#geometry-shader-adjacency) works for line and triangle lists and strips. Patch draws remain open. Up to 16 (SM4.0) or 32 (SM4.1) [float or normalized](d3d11.md#compact-vertex-inputs) or [integer](d3d11.md#integer-vertex-inputs) attributes across 32 slots, R16_UINT or R32_UINT indices and 1,048,576 aggregate vertices or indices. | [pipeline.rs](../../user/win32/src/dxgi/d3d11/pipeline.rs) |
| **Rasterizer** | At the snapshot there was one viewport, clockwise fronts and no rasterizer objects. [Subsequent checks](d3d11.md#d3d10-and-d3d11-rasterizer-state) cover solid fill, culling, bias, viewport and scissor arrays, followed by [aliased wireframes](d3d11.md#points-lines-strips-and-wireframes). [Later tests](d3d11.md#multisampling-and-line-antialiasing) cover antialiased lines, quality queries, sample masks and color resolves. [SV_ViewportArrayIndex](d3d11.md#viewport-array-index) selects the viewport and scissor per geometry shader triangle. [Sample-frequency shading](d3d11.md#sample-frequency-shading) supports SV_SampleIndex and sample-qualified float inputs at 10_1. [SV_Coverage output](d3d11.md#pixel-shader-coverage-output) masks individual samples. [Centroid interpolation](d3d11.md#centroid-interpolation) supports perspective-correct and screen-linear float inputs. [Packed varyings](d3d11.md#packed-floating-point-varyings) let scalars and vectors share a register with one interpolation mode. [Flat shading](d3d11.md#flat-shader-inputs) preserves the leading vertex's integer and floating-point fields through clipping and rasterization. [Pixel shader SV_Position](d3d11.md#pixel-shader-position) supports center, centroid and sample locations. [SV_IsFrontFace](d3d11.md#pixel-shader-facing) supplies the triangle facing for solid and wireframe draws. Shader Model 5.0 coverage input remains open. | [raster.rs](../../user/win32/src/dxgi/d3d11/pipeline/raster.rs) |
| **Output merger** | [Eight matching color slots](d3d11.md#eight-simultaneous-render-targets) and one depth target. Null slots are allowed. [SV_RenderTargetArrayIndex](d3d11.md#render-target-array-index) selects a view-relative slice for each emitted primitive. [Alpha-to-coverage](d3d11.md#multisampled-shader-reads-and-alpha-to-coverage) was added after the snapshot. [SV_Depth](d3d11.md#pixel-shader-depth-output) replaces rasterized depth per pixel or sample. Conservative depth outputs, dual-source blending and output-merger UAVs remain open. [Single-source blending](d3d11.md#ordered-blending) supports all five operations and separate RGB and alpha factors. Independent blends require 10.1 or 11. | [state.rs](../../user/win32/src/dxgi/d3d11/pipeline/state.rs) |
| **Sampling** | Point or linear minification, magnification and mip filters. [Comparison filters](d3d11.md#depth-textures-and-comparison-sampling) cover depth views. [Geometry shaders](d3d11.md#geometry-shader-resource-reads) support loads, dimension queries, explicit LOD and level-zero comparisons. No anisotropic, minimum or maximum filtering. No general texture gathers or per-resource minimum LOD. No unrestricted sampling across dimensions and formats. | [filter.rs](../../user/win32/src/dxgi/d3d11/pipeline/filter.rs) |
| **Graphics bytecode** | SM 4.0 and 4.1 DXBC subset. The 10_0 profile rejects 4.1. SHDR graphics, ISGN and OSGN signatures, limited auxiliary chunks. [Vertex inputs and outputs and geometry inputs](d3d11.md#graphics-input-and-output-registers) use up to 16 registers in SM4.0 and 32 in SM4.1. Both models support 32 geometry outputs and pixel inputs. Eight color outputs. [Graphics constant buffers](d3d11.md#graphics-constant-buffers) support b0 through b13 with 4,096 vectors per buffer and [dynamic vector indexing](d3d11.md#dynamic-constant-buffer-indexing). [Larger graphics programs](d3d11.md#larger-graphics-programs) allow 32 temporaries, 4,096 executable instructions and 16 levels of nesting. Limited system values. [Immediate constant buffers](d3d11.md#immediate-constant-buffers) hold up to 4,096 vectors per shader. Relative indices are limited to constant buffer elements and checked geometry vertex reads. [Pixel shader discard](d3d11.md#pixel-shader-discard) supports scalar zero and nonzero tests and common HLSL clip patterns. [Structured branches](d3d11.md#structured-shader-branches) support nested IF, ELSE and ENDIF in vertex, geometry and pixel programs. All three stages accept [early RET and conditional RETC](d3d11.md#early-shader-returns). [Bounded loops](d3d11.md#bounded-graphics-shader-loops) support nested LOOP, BREAK and CONTINUE with a 4,096-step limit. [Switches](d3d11.md#graphics-shader-switches) support nested blocks, grouped cases and optional defaults. [DP2, DP3 and DP4](d3d11.md#graphics-shader-dot-products) support input modifiers, masked writes and saturation in all three stages. [SQRT, RSQ, MIN and MAX](d3d11.md#shader-square-roots-and-normalization) support vector lengths, normalization and clamping. [Rounding and fractional parts](d3d11.md#shader-rounding-and-fractional-parts) support ROUND_NE, ROUND_NI, ROUND_PI, ROUND_Z and FRC. [Floating-point comparisons](d3d11.md#floating-point-shader-comparisons) support EQ, NE, LT, GE and conditional selection with MOVC in all three stages. [Integer comparisons](d3d11.md#integer-shader-comparisons) support IEQ, INE, ILT, IGE, ULT and UGE, including bounded loop tests. [Bitwise instructions](d3d11.md#bitwise-shader-instructions) support AND, OR, XOR, NOT and scalar-count ISHL, ISHR and USHR in all three stages. [Integer arithmetic](d3d11.md#integer-shader-arithmetic) includes signed and unsigned products, multiply-add, min and max, integer negation and unsigned division with remainder. [EXP, LOG and SINCOS](d3d11.md#shader-exponentials-logarithms-and-trigonometry) support base-two powers and logarithms, sine and cosine in graphics and compute. [Geometry shader arithmetic](d3d11.md#geometry-shader-arithmetic) includes DIV, ITOF, UTOF and masked writes before emission. No unrestricted loops, subroutines, arbitrary DXBC containers, SM5 graphics, DXIL or checksum validation. | [program.rs](../../user/win32/src/dxgi/d3d11/program.rs) |
| **Geometry and stream output** | [Point, line and triangle inputs](d3d11.md#geometry-shader-primitives), including [adjacent lines and triangles](d3d11.md#geometry-shader-adjacency), can emit point lists, line strips or triangle strips with 1–12 declared output vertices. Stream zero only, up to 64 components, four slots and 2048-byte stride. No signature-only blobs, multiple output streams, arbitrary packing across output buffers or general geometry programs. | [stream.rs](../../user/win32/src/dxgi/d3d11/pipeline/stream.rs) |
| **Diagnostics and timing** | No general performance counters, pipeline statistics, per-stream query variants, debug layers, private data stores or exception mode control. Event, occlusion, supported predicates, stream statistics and clock-dependent timing are a subset. Timing includes CPU work. | [queries.rs](../../user/win32/src/dxgi/d3d11/pipeline/queries.rs) |

<details>
<summary>Formats rejected by CheckFormatSupport at the snapshot (104)</summary>

`DXGI_FORMAT_R32G32B32A32_TYPELESS`, `DXGI_FORMAT_R32G32B32A32_FLOAT`,
`DXGI_FORMAT_R32G32B32A32_UINT`, `DXGI_FORMAT_R32G32B32A32_SINT`,
`DXGI_FORMAT_R32G32B32_TYPELESS`, `DXGI_FORMAT_R32G32B32_FLOAT`, `DXGI_FORMAT_R32G32B32_UINT`,
`DXGI_FORMAT_R32G32B32_SINT`, `DXGI_FORMAT_R16G16B16A16_TYPELESS`,
`DXGI_FORMAT_R16G16B16A16_FLOAT`, `DXGI_FORMAT_R16G16B16A16_UNORM`,
`DXGI_FORMAT_R16G16B16A16_UINT`, `DXGI_FORMAT_R16G16B16A16_SNORM`,
`DXGI_FORMAT_R16G16B16A16_SINT`, `DXGI_FORMAT_R32G32_TYPELESS`, `DXGI_FORMAT_R32G32_FLOAT`,
`DXGI_FORMAT_R32G32_UINT`, `DXGI_FORMAT_R32G32_SINT`, `DXGI_FORMAT_R32G8X24_TYPELESS`,
`DXGI_FORMAT_D32_FLOAT_S8X24_UINT`, `DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS`,
`DXGI_FORMAT_X32_TYPELESS_G8X24_UINT`, `DXGI_FORMAT_R10G10B10A2_TYPELESS`,
`DXGI_FORMAT_R10G10B10A2_UNORM`, `DXGI_FORMAT_R10G10B10A2_UINT`, `DXGI_FORMAT_R11G11B10_FLOAT`,
`DXGI_FORMAT_R8G8B8A8_UINT`, `DXGI_FORMAT_R8G8B8A8_SNORM`, `DXGI_FORMAT_R8G8B8A8_SINT`,
`DXGI_FORMAT_R16G16_TYPELESS`, `DXGI_FORMAT_R16G16_FLOAT`, `DXGI_FORMAT_R16G16_UNORM`,
`DXGI_FORMAT_R16G16_UINT`, `DXGI_FORMAT_R16G16_SNORM`, `DXGI_FORMAT_R16G16_SINT`,
`DXGI_FORMAT_R32_TYPELESS`, `DXGI_FORMAT_R32_FLOAT`, `DXGI_FORMAT_R32_UINT`,
`DXGI_FORMAT_R32_SINT`, `DXGI_FORMAT_R24G8_TYPELESS`, `DXGI_FORMAT_R24_UNORM_X8_TYPELESS`,
`DXGI_FORMAT_X24_TYPELESS_G8_UINT`, `DXGI_FORMAT_R8G8_TYPELESS`, `DXGI_FORMAT_R8G8_UNORM`,
`DXGI_FORMAT_R8G8_UINT`, `DXGI_FORMAT_R8G8_SNORM`, `DXGI_FORMAT_R8G8_SINT`,
`DXGI_FORMAT_R16_TYPELESS`, `DXGI_FORMAT_R16_FLOAT`, `DXGI_FORMAT_D16_UNORM`,
`DXGI_FORMAT_R16_UNORM`, `DXGI_FORMAT_R16_UINT`, `DXGI_FORMAT_R16_SNORM`,
`DXGI_FORMAT_R16_SINT`, `DXGI_FORMAT_R8_TYPELESS`, `DXGI_FORMAT_R8_UNORM`,
`DXGI_FORMAT_R8_UINT`, `DXGI_FORMAT_R8_SNORM`, `DXGI_FORMAT_R8_SINT`, `DXGI_FORMAT_A8_UNORM`,
`DXGI_FORMAT_R1_UNORM`, `DXGI_FORMAT_R9G9B9E5_SHAREDEXP`, `DXGI_FORMAT_R8G8_B8G8_UNORM`,
`DXGI_FORMAT_G8R8_G8B8_UNORM`, `DXGI_FORMAT_BC4_TYPELESS`, `DXGI_FORMAT_BC4_UNORM`,
`DXGI_FORMAT_BC4_SNORM`, `DXGI_FORMAT_BC5_TYPELESS`, `DXGI_FORMAT_BC5_UNORM`,
`DXGI_FORMAT_BC5_SNORM`, `DXGI_FORMAT_B5G6R5_UNORM`, `DXGI_FORMAT_B5G5R5A1_UNORM`,
`DXGI_FORMAT_B8G8R8X8_UNORM`, `DXGI_FORMAT_R10G10B10_XR_BIAS_A2_UNORM`,
`DXGI_FORMAT_B8G8R8X8_TYPELESS`, `DXGI_FORMAT_B8G8R8X8_UNORM_SRGB`, `DXGI_FORMAT_BC6H_TYPELESS`,
`DXGI_FORMAT_BC6H_UF16`, `DXGI_FORMAT_BC6H_SF16`, `DXGI_FORMAT_BC7_TYPELESS`,
`DXGI_FORMAT_BC7_UNORM`, `DXGI_FORMAT_BC7_UNORM_SRGB`, `DXGI_FORMAT_AYUV`, `DXGI_FORMAT_Y410`,
`DXGI_FORMAT_Y416`, `DXGI_FORMAT_NV12`, `DXGI_FORMAT_P010`, `DXGI_FORMAT_P016`,
`DXGI_FORMAT_420_OPAQUE`, `DXGI_FORMAT_YUY2`, `DXGI_FORMAT_Y210`, `DXGI_FORMAT_Y216`,
`DXGI_FORMAT_NV11`, `DXGI_FORMAT_AI44`, `DXGI_FORMAT_IA44`, `DXGI_FORMAT_P8`,
`DXGI_FORMAT_A8P8`, `DXGI_FORMAT_B4G4R4A4_UNORM`, `DXGI_FORMAT_P208`, `DXGI_FORMAT_V208`,
`DXGI_FORMAT_V408`, `DXGI_FORMAT_SAMPLER_FEEDBACK_MIN_MIP_OPAQUE`,
`DXGI_FORMAT_SAMPLER_FEEDBACK_MIP_REGION_USED_OPAQUE`, `DXGI_FORMAT_A4B4G4R4_UNORM`

</details>

<details>
<summary>Opcodes without a decoder path (140)</summary>

`D3D10_SB_OPCODE_CALL`, `D3D10_SB_OPCODE_CALLC`, `D3D10_SB_OPCODE_CASE`,
`D3D10_SB_OPCODE_CONTINUE`, `D3D10_SB_OPCODE_CONTINUEC`, `D3D10_SB_OPCODE_DEFAULT`,
`D3D10_SB_OPCODE_DISCARD`, `D3D10_SB_OPCODE_ENDSWITCH`, `D3D10_SB_OPCODE_EXP`,
`D3D10_SB_OPCODE_FRC`, `D3D10_SB_OPCODE_LABEL`, `D3D10_SB_OPCODE_LD_MS`, `D3D10_SB_OPCODE_LOG`,
`D3D10_SB_OPCODE_CUSTOMDATA`, `D3D10_SB_OPCODE_NOP`, `D3D10_SB_OPCODE_RETC`,
`D3D10_SB_OPCODE_RSQ`, `D3D10_SB_OPCODE_SAMPLE_C`, `D3D10_SB_OPCODE_SAMPLE_C_LZ`,
`D3D10_SB_OPCODE_SQRT`, `D3D10_SB_OPCODE_SWITCH`, `D3D10_SB_OPCODE_SINCOS`,
`D3D10_SB_OPCODE_DCL_INDEX_RANGE`, `D3D10_SB_OPCODE_DCL_INPUT_PS_SGV`,
`D3D10_SB_OPCODE_DCL_INPUT_PS_SIV`, `D3D10_SB_OPCODE_DCL_OUTPUT_SGV`,
`D3D10_SB_OPCODE_DCL_INDEXABLE_TEMP`, `D3D10_1_SB_OPCODE_LOD`, `D3D10_1_SB_OPCODE_GATHER4`,
`D3D10_1_SB_OPCODE_SAMPLE_POS`, `D3D10_1_SB_OPCODE_SAMPLE_INFO`, `D3D11_SB_OPCODE_HS_DECLS`,
`D3D11_SB_OPCODE_HS_CONTROL_POINT_PHASE`, `D3D11_SB_OPCODE_HS_FORK_PHASE`,
`D3D11_SB_OPCODE_HS_JOIN_PHASE`, `D3D11_SB_OPCODE_EMIT_STREAM`, `D3D11_SB_OPCODE_CUT_STREAM`,
`D3D11_SB_OPCODE_EMITTHENCUT_STREAM`, `D3D11_SB_OPCODE_INTERFACE_CALL`,
`D3D11_SB_OPCODE_BUFINFO`, `D3D11_SB_OPCODE_DERIV_RTX_COARSE`, `D3D11_SB_OPCODE_DERIV_RTX_FINE`,
`D3D11_SB_OPCODE_DERIV_RTY_COARSE`, `D3D11_SB_OPCODE_DERIV_RTY_FINE`,
`D3D11_SB_OPCODE_GATHER4_C`, `D3D11_SB_OPCODE_GATHER4_PO`, `D3D11_SB_OPCODE_GATHER4_PO_C`,
`D3D11_SB_OPCODE_RCP`, `D3D11_SB_OPCODE_F32TOF16`, `D3D11_SB_OPCODE_F16TOF32`,
`D3D11_SB_OPCODE_UADDC`, `D3D11_SB_OPCODE_USUBB`, `D3D11_SB_OPCODE_COUNTBITS`,
`D3D11_SB_OPCODE_FIRSTBIT_HI`, `D3D11_SB_OPCODE_FIRSTBIT_LO`, `D3D11_SB_OPCODE_FIRSTBIT_SHI`,
`D3D11_SB_OPCODE_UBFE`, `D3D11_SB_OPCODE_IBFE`, `D3D11_SB_OPCODE_BFI`, `D3D11_SB_OPCODE_BFREV`,
`D3D11_SB_OPCODE_SWAPC`, `D3D11_SB_OPCODE_DCL_STREAM`, `D3D11_SB_OPCODE_DCL_FUNCTION_BODY`,
`D3D11_SB_OPCODE_DCL_FUNCTION_TABLE`, `D3D11_SB_OPCODE_DCL_INTERFACE`,
`D3D11_SB_OPCODE_DCL_INPUT_CONTROL_POINT_COUNT`,
`D3D11_SB_OPCODE_DCL_OUTPUT_CONTROL_POINT_COUNT`, `D3D11_SB_OPCODE_DCL_TESS_DOMAIN`,
`D3D11_SB_OPCODE_DCL_TESS_PARTITIONING`, `D3D11_SB_OPCODE_DCL_TESS_OUTPUT_PRIMITIVE`,
`D3D11_SB_OPCODE_DCL_HS_MAX_TESSFACTOR`, `D3D11_SB_OPCODE_DCL_HS_FORK_PHASE_INSTANCE_COUNT`,
`D3D11_SB_OPCODE_DCL_HS_JOIN_PHASE_INSTANCE_COUNT`,
`D3D11_SB_OPCODE_DCL_UNORDERED_ACCESS_VIEW_TYPED`,
`D3D11_SB_OPCODE_DCL_THREAD_GROUP_SHARED_MEMORY_RAW`, `D3D11_SB_OPCODE_LD_UAV_TYPED`,
`D3D11_SB_OPCODE_STORE_UAV_TYPED`, `D3D11_SB_OPCODE_ATOMIC_AND`, `D3D11_SB_OPCODE_ATOMIC_OR`,
`D3D11_SB_OPCODE_ATOMIC_XOR`, `D3D11_SB_OPCODE_ATOMIC_CMP_STORE`, `D3D11_SB_OPCODE_ATOMIC_IADD`,
`D3D11_SB_OPCODE_ATOMIC_IMAX`, `D3D11_SB_OPCODE_ATOMIC_IMIN`, `D3D11_SB_OPCODE_ATOMIC_UMAX`,
`D3D11_SB_OPCODE_ATOMIC_UMIN`, `D3D11_SB_OPCODE_IMM_ATOMIC_ALLOC`,
`D3D11_SB_OPCODE_IMM_ATOMIC_CONSUME`, `D3D11_SB_OPCODE_IMM_ATOMIC_IADD`,
`D3D11_SB_OPCODE_IMM_ATOMIC_AND`, `D3D11_SB_OPCODE_IMM_ATOMIC_OR`,
`D3D11_SB_OPCODE_IMM_ATOMIC_XOR`, `D3D11_SB_OPCODE_IMM_ATOMIC_EXCH`,
`D3D11_SB_OPCODE_IMM_ATOMIC_CMP_EXCH`, `D3D11_SB_OPCODE_IMM_ATOMIC_IMAX`,
`D3D11_SB_OPCODE_IMM_ATOMIC_IMIN`, `D3D11_SB_OPCODE_IMM_ATOMIC_UMAX`,
`D3D11_SB_OPCODE_IMM_ATOMIC_UMIN`, `D3D11_SB_OPCODE_DADD`, `D3D11_SB_OPCODE_DMAX`,
`D3D11_SB_OPCODE_DMIN`, `D3D11_SB_OPCODE_DMUL`, `D3D11_SB_OPCODE_DEQ`, `D3D11_SB_OPCODE_DGE`,
`D3D11_SB_OPCODE_DLT`, `D3D11_SB_OPCODE_DNE`, `D3D11_SB_OPCODE_DMOV`, `D3D11_SB_OPCODE_DMOVC`,
`D3D11_SB_OPCODE_DTOF`, `D3D11_SB_OPCODE_FTOD`, `D3D11_SB_OPCODE_EVAL_SNAPPED`,
`D3D11_SB_OPCODE_EVAL_SAMPLE_INDEX`, `D3D11_SB_OPCODE_EVAL_CENTROID`,
`D3D11_SB_OPCODE_DCL_GS_INSTANCE_COUNT`, `D3D11_SB_OPCODE_ABORT`, `D3D11_SB_OPCODE_DEBUG_BREAK`,
`D3D11_1_SB_OPCODE_DDIV`, `D3D11_1_SB_OPCODE_DFMA`, `D3D11_1_SB_OPCODE_DRCP`,
`D3D11_1_SB_OPCODE_MSAD`, `D3D11_1_SB_OPCODE_DTOI`, `D3D11_1_SB_OPCODE_DTOU`,
`D3D11_1_SB_OPCODE_ITOD`, `D3D11_1_SB_OPCODE_UTOD`, `D3DWDDM1_3_SB_OPCODE_GATHER4_FEEDBACK`,
`D3DWDDM1_3_SB_OPCODE_GATHER4_C_FEEDBACK`, `D3DWDDM1_3_SB_OPCODE_GATHER4_PO_FEEDBACK`,
`D3DWDDM1_3_SB_OPCODE_GATHER4_PO_C_FEEDBACK`, `D3DWDDM1_3_SB_OPCODE_LD_FEEDBACK`,
`D3DWDDM1_3_SB_OPCODE_LD_MS_FEEDBACK`, `D3DWDDM1_3_SB_OPCODE_LD_UAV_TYPED_FEEDBACK`,
`D3DWDDM1_3_SB_OPCODE_LD_RAW_FEEDBACK`, `D3DWDDM1_3_SB_OPCODE_LD_STRUCTURED_FEEDBACK`,
`D3DWDDM1_3_SB_OPCODE_SAMPLE_L_FEEDBACK`, `D3DWDDM1_3_SB_OPCODE_SAMPLE_C_LZ_FEEDBACK`,
`D3DWDDM1_3_SB_OPCODE_SAMPLE_CLAMP_FEEDBACK`, `D3DWDDM1_3_SB_OPCODE_SAMPLE_B_CLAMP_FEEDBACK`,
`D3DWDDM1_3_SB_OPCODE_SAMPLE_D_CLAMP_FEEDBACK`, `D3DWDDM1_3_SB_OPCODE_SAMPLE_C_CLAMP_FEEDBACK`,
`D3DWDDM1_3_SB_OPCODE_CHECK_ACCESS_FULLY_MAPPED`

</details>

### D3D 10

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **10 and 10.1 entry points** | SDK 29 selects 10_0 and ignores the BGRA flag. SDK 32 accepts 10_0 or 10_1. Neither profile establishes full feature-level coverage. Missing state blocks, Effects 10, shader tool exports, debug and switch-to-reference paths. | [d3d10.rs](../../user/win32/src/graphics_api/d3d10.rs) |

<details>
<summary>Missing interfaces (33)</summary>

`ID3D10Counter`, `ID3D10Debug`, `ID3D10Effect`, `ID3D10EffectBlendVariable`,
`ID3D10EffectConstantBuffer`, `ID3D10EffectDepthStencilVariable`,
`ID3D10EffectDepthStencilViewVariable`, `ID3D10EffectMatrixVariable`, `ID3D10EffectPass`,
`ID3D10EffectPool`, `ID3D10EffectRasterizerVariable`, `ID3D10EffectRenderTargetViewVariable`,
`ID3D10EffectSamplerVariable`, `ID3D10EffectScalarVariable`,
`ID3D10EffectShaderResourceVariable`, `ID3D10EffectShaderVariable`,
`ID3D10EffectStringVariable`, `ID3D10EffectTechnique`, `ID3D10EffectType`,
`ID3D10EffectVariable`, `ID3D10EffectVectorVariable`, `ID3D10InfoQueue`, `ID3D10Multithread`,
`ID3D10RasterizerState`, `ID3D10ShaderReflection`, `ID3D10ShaderReflection1`,
`ID3D10ShaderReflectionConstantBuffer`, `ID3D10ShaderReflectionType`,
`ID3D10ShaderReflectionVariable`, `ID3D10StateBlock`, `ID3D10SwitchToRef`, `ID3D10Texture1D`,
`ID3D10Texture3D`

</details>

<details>
<summary>ID3D10Device · rejected or faulting methods (23)</summary>

`GSSetShaderResources`, `GSSetSamplers`, `RSSetState`, `RSSetScissorRects`,
`ResolveSubresource`, `GSGetShaderResources`, `GSGetSamplers`, `RSGetState`,
`RSGetScissorRects`, `SetExceptionMode`, `GetPrivateData`, `SetPrivateData`,
`SetPrivateDataInterface`, `CreateTexture1D`, `CreateTexture3D`, `CreateRasterizerState`,
`CreateCounter`, `CheckMultisampleQualityLevels`, `CheckCounterInfo`, `CheckCounter`,
`OpenSharedResource`, `SetTextFilterSize`, `GetTextFilterSize`

</details>

<details>
<summary>ID3D10Device · fixed or restricted methods identified in the table review (1)</summary>

`GetExceptionMode`

</details>

<details>
<summary>ID3D10DeviceChild · rejected or faulting methods (3)</summary>

`GetPrivateData`, `SetPrivateData`, `SetPrivateDataInterface`

</details>

<details>
<summary>Unsupported query types (1)</summary>

`D3D10_QUERY_PIPELINE_STATISTICS`

</details>

<details>
<summary>Unsupported values in the reviewed state groups (24)</summary>

`D3D10_FILTER_ANISOTROPIC`, `D3D10_FILTER_COMPARISON_MIN_MAG_MIP_POINT`,
`D3D10_FILTER_COMPARISON_MIN_MAG_POINT_MIP_LINEAR`,
`D3D10_FILTER_COMPARISON_MIN_POINT_MAG_LINEAR_MIP_POINT`,
`D3D10_FILTER_COMPARISON_MIN_POINT_MAG_MIP_LINEAR`,
`D3D10_FILTER_COMPARISON_MIN_LINEAR_MAG_MIP_POINT`,
`D3D10_FILTER_COMPARISON_MIN_LINEAR_MAG_POINT_MIP_LINEAR`,
`D3D10_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT`,
`D3D10_FILTER_COMPARISON_MIN_MAG_MIP_LINEAR`, `D3D10_FILTER_COMPARISON_ANISOTROPIC`,
`D3D10_FILTER_TEXT_1BIT`, `D3D10_BLEND_SRC_COLOR`, `D3D10_BLEND_INV_SRC_COLOR`,
`D3D10_BLEND_DEST_COLOR`, `D3D10_BLEND_INV_DEST_COLOR`, `D3D10_BLEND_SRC_ALPHA_SAT`,
`D3D10_BLEND_SRC1_COLOR`, `D3D10_BLEND_INV_SRC1_COLOR`, `D3D10_BLEND_SRC1_ALPHA`,
`D3D10_BLEND_INV_SRC1_ALPHA`, `D3D10_BLEND_OP_SUBTRACT`, `D3D10_BLEND_OP_REV_SUBTRACT`,
`D3D10_BLEND_OP_MIN`, `D3D10_BLEND_OP_MAX`

</details>

### D3D 11

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Feature negotiation** | SDK 7 and an explicit nonempty list containing 10_0 or 10_1 required. No implicit default list, 9_x, 11_x or 12_x selection. Only D3D10_X_HARDWARE_OPTIONS is answered by CheckFeatureSupport, with compute support clear. No Device1–5 or Context1–4. | [graphics_api.rs](../../user/win32/src/graphics_api.rs) |
| **Deferred work and interop** | No deferred contexts, command lists, indirect draw or dispatch, class linkage, multithread interface, fences, shared resources, 11On12, user annotations, debug layer, video decode or processing, or tiled resource interfaces. | [tables.rs](../../user/win32/src/dxgi/d3d11/tables.rs) |
| **Tessellation and UAVs** | No hull or domain shaders, patch tessellation, pixel UAV binding, typed texture UAV output, append or consume counters, CopyStructureCount or UAV clear calls. Compute has a restricted single-buffer output path. | [tables.rs](../../user/win32/src/dxgi/d3d11/tables.rs) |
| **Compute dispatch** | SHEX compute subset with [asynchronous dense uint dispatches](d3d11.md#mixed-buffer-inputs) on VirGL2, including [NOT](d3d11.md#resident-complement-and-dispatch-constants) and [limited MOVC](d3d11.md#resident-conditional-selection). One or two dimensions, 768 threads per group, 65,535 groups per axis, 1,048,576 total threads. No general 3D grids, DispatchIndirect, SM5 or SM6, doubles, wave operations or general atomics. | [compute.rs](../../user/win32/src/dxgi/d3d11/program/compute.rs) |
| **Compute memory and execution** | Only u0 output. Raw or 4–16 byte structured records. One shared structured array with own-record writes and group reads. Restricted barriers, no barriers in branches or loops. 16 temporaries, 256 instructions, depth-eight control flow, 4,096 steps per thread and 33,554,432 per dispatch. Relative constant indexing is limited to the [embedded table](d3d11.md#immediate-constant-buffers). | [dispatch.rs](../../user/win32/src/dxgi/d3d11/pipeline/dispatch.rs) |

<details>
<summary>Missing interfaces (73)</summary>

`ID3D11AuthenticatedChannel`, `ID3D11BlendState1`, `ID3D11ClassInstance`, `ID3D11ClassLinkage`,
`ID3D11CommandList`, `ID3D11Counter`, `ID3D11CryptoSession`, `ID3D11Debug`, `ID3D11Device1`,
`ID3D11Device2`, `ID3D11Device3`, `ID3D11Device4`, `ID3D11Device5`, `ID3D11DeviceContext1`,
`ID3D11DeviceContext2`, `ID3D11DeviceContext3`, `ID3D11DeviceContext4`, `ID3D11DomainShader`,
`ID3D11Fence`, `ID3D11FunctionLinkingGraph`, `ID3D11FunctionParameterReflection`,
`ID3D11FunctionReflection`, `ID3D11HullShader`, `ID3D11InfoQueue`, `ID3D11LibraryReflection`,
`ID3D11Linker`, `ID3D11LinkingNode`, `ID3D11Module`, `ID3D11ModuleInstance`,
`ID3D11Multithread`, `ID3D11On12Device`, `ID3D11On12Device1`, `ID3D11On12Device2`,
`ID3D11Query1`, `ID3D11RasterizerState`, `ID3D11RasterizerState1`, `ID3D11RasterizerState2`,
`ID3D11RefDefaultTrackingOptions`, `ID3D11RefTrackingOptions`, `ID3D11RenderTargetView1`,
`ID3D11ShaderReflection`, `ID3D11ShaderReflectionConstantBuffer`, `ID3D11ShaderReflectionType`,
`ID3D11ShaderReflectionVariable`, `ID3D11ShaderResourceView1`, `ID3D11ShaderTrace`,
`ID3D11ShaderTraceFactory`, `ID3D11SwitchToRef`, `ID3D11Texture1D`, `ID3D11Texture2D1`,
`ID3D11Texture3D`, `ID3D11Texture3D1`, `ID3D11TracingDevice`, `ID3D11UnorderedAccessView1`,
`ID3D11VideoContext`, `ID3D11VideoContext1`, `ID3D11VideoContext2`, `ID3D11VideoContext3`,
`ID3D11VideoDecoder`, `ID3D11VideoDecoderOutputView`, `ID3D11VideoDevice`, `ID3D11VideoDevice1`,
`ID3D11VideoDevice2`, `ID3D11VideoProcessor`, `ID3D11VideoProcessorEnumerator`,
`ID3D11VideoProcessorEnumerator1`, `ID3D11VideoProcessorInputView`,
`ID3D11VideoProcessorOutputView`, `ID3DDeviceContextState`, `ID3DUserDefinedAnnotation`,
`ID3DX11FFT`, `ID3DX11Scan`, `ID3DX11SegmentedScan`

</details>

<details>
<summary>ID3D11Device · rejected or faulting methods (16)</summary>

`CreateTexture1D`, `CreateTexture3D`, `CreateHullShader`, `CreateDomainShader`,
`CreateClassLinkage`, `CreateRasterizerState`, `CreateCounter`, `CreateDeferredContext`,
`OpenSharedResource`, `CheckMultisampleQualityLevels`, `CheckCounterInfo`, `CheckCounter`,
`GetPrivateData`, `SetPrivateData`, `SetPrivateDataInterface`, `SetExceptionMode`

</details>

<details>
<summary>ID3D11Device · fixed or restricted methods identified in the table review (1)</summary>

`GetExceptionMode`

</details>

<details>
<summary>ID3D11DeviceContext · rejected or faulting methods (38)</summary>

`GSSetShaderResources`, `GSSetSamplers`, `OMSetRenderTargetsAndUnorderedAccessViews`,
`DrawIndexedInstancedIndirect`, `DrawInstancedIndirect`, `DispatchIndirect`, `RSSetState`,
`RSSetScissorRects`, `CopyStructureCount`, `ClearUnorderedAccessViewUint`,
`ClearUnorderedAccessViewFloat`, `SetResourceMinLOD`, `GetResourceMinLOD`, `ResolveSubresource`,
`ExecuteCommandList`, `HSSetShaderResources`, `HSSetShader`, `HSSetSamplers`,
`HSSetConstantBuffers`, `DSSetShaderResources`, `DSSetShader`, `DSSetSamplers`,
`DSSetConstantBuffers`, `GSGetShaderResources`, `GSGetSamplers`,
`OMGetRenderTargetsAndUnorderedAccessViews`, `RSGetState`, `RSGetViewports`,
`RSGetScissorRects`, `HSGetShaderResources`, `HSGetShader`, `HSGetSamplers`,
`HSGetConstantBuffers`, `DSGetShaderResources`, `DSGetShader`, `DSGetSamplers`,
`DSGetConstantBuffers`, `FinishCommandList`

</details>

<details>
<summary>ID3D11DeviceContext · fixed or restricted methods identified in the table review (2)</summary>

`GetType`, `GetContextFlags`

</details>

<details>
<summary>ID3D11DeviceChild · rejected or faulting methods (3)</summary>

`GetPrivateData`, `SetPrivateData`, `SetPrivateDataInterface`

</details>

<details>
<summary>Unsupported query types (9)</summary>

`D3D11_QUERY_PIPELINE_STATISTICS`, `D3D11_QUERY_SO_STATISTICS_STREAM0`,
`D3D11_QUERY_SO_OVERFLOW_PREDICATE_STREAM0`, `D3D11_QUERY_SO_STATISTICS_STREAM1`,
`D3D11_QUERY_SO_OVERFLOW_PREDICATE_STREAM1`, `D3D11_QUERY_SO_STATISTICS_STREAM2`,
`D3D11_QUERY_SO_OVERFLOW_PREDICATE_STREAM2`, `D3D11_QUERY_SO_STATISTICS_STREAM3`,
`D3D11_QUERY_SO_OVERFLOW_PREDICATE_STREAM3`

</details>

<details>
<summary>Unsupported feature queries (21)</summary>

`D3D11_FEATURE_THREADING`, `D3D11_FEATURE_DOUBLES`, `D3D11_FEATURE_FORMAT_SUPPORT`,
`D3D11_FEATURE_FORMAT_SUPPORT2`, `D3D11_FEATURE_D3D11_OPTIONS`,
`D3D11_FEATURE_ARCHITECTURE_INFO`, `D3D11_FEATURE_D3D9_OPTIONS`,
`D3D11_FEATURE_SHADER_MIN_PRECISION_SUPPORT`, `D3D11_FEATURE_D3D9_SHADOW_SUPPORT`,
`D3D11_FEATURE_D3D11_OPTIONS1`, `D3D11_FEATURE_D3D9_SIMPLE_INSTANCING_SUPPORT`,
`D3D11_FEATURE_MARKER_SUPPORT`, `D3D11_FEATURE_D3D9_OPTIONS1`, `D3D11_FEATURE_D3D11_OPTIONS2`,
`D3D11_FEATURE_D3D11_OPTIONS3`, `D3D11_FEATURE_GPU_VIRTUAL_ADDRESS_SUPPORT`,
`D3D11_FEATURE_D3D11_OPTIONS4`, `D3D11_FEATURE_SHADER_CACHE`, `D3D11_FEATURE_D3D11_OPTIONS5`,
`D3D11_FEATURE_DISPLAYABLE`, `D3D11_FEATURE_D3D11_OPTIONS6`

</details>

<details>
<summary>Unsupported values in the reviewed state groups (41)</summary>

`D3D11_FILTER_ANISOTROPIC`, `D3D11_FILTER_COMPARISON_MIN_MAG_MIP_POINT`,
`D3D11_FILTER_COMPARISON_MIN_MAG_POINT_MIP_LINEAR`,
`D3D11_FILTER_COMPARISON_MIN_POINT_MAG_LINEAR_MIP_POINT`,
`D3D11_FILTER_COMPARISON_MIN_POINT_MAG_MIP_LINEAR`,
`D3D11_FILTER_COMPARISON_MIN_LINEAR_MAG_MIP_POINT`,
`D3D11_FILTER_COMPARISON_MIN_LINEAR_MAG_POINT_MIP_LINEAR`,
`D3D11_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT`,
`D3D11_FILTER_COMPARISON_MIN_MAG_MIP_LINEAR`, `D3D11_FILTER_COMPARISON_ANISOTROPIC`,
`D3D11_FILTER_MINIMUM_MIN_MAG_MIP_POINT`, `D3D11_FILTER_MINIMUM_MIN_MAG_POINT_MIP_LINEAR`,
`D3D11_FILTER_MINIMUM_MIN_POINT_MAG_LINEAR_MIP_POINT`,
`D3D11_FILTER_MINIMUM_MIN_POINT_MAG_MIP_LINEAR`,
`D3D11_FILTER_MINIMUM_MIN_LINEAR_MAG_MIP_POINT`,
`D3D11_FILTER_MINIMUM_MIN_LINEAR_MAG_POINT_MIP_LINEAR`,
`D3D11_FILTER_MINIMUM_MIN_MAG_LINEAR_MIP_POINT`, `D3D11_FILTER_MINIMUM_MIN_MAG_MIP_LINEAR`,
`D3D11_FILTER_MINIMUM_ANISOTROPIC`, `D3D11_FILTER_MAXIMUM_MIN_MAG_MIP_POINT`,
`D3D11_FILTER_MAXIMUM_MIN_MAG_POINT_MIP_LINEAR`,
`D3D11_FILTER_MAXIMUM_MIN_POINT_MAG_LINEAR_MIP_POINT`,
`D3D11_FILTER_MAXIMUM_MIN_POINT_MAG_MIP_LINEAR`,
`D3D11_FILTER_MAXIMUM_MIN_LINEAR_MAG_MIP_POINT`,
`D3D11_FILTER_MAXIMUM_MIN_LINEAR_MAG_POINT_MIP_LINEAR`,
`D3D11_FILTER_MAXIMUM_MIN_MAG_LINEAR_MIP_POINT`, `D3D11_FILTER_MAXIMUM_MIN_MAG_MIP_LINEAR`,
`D3D11_FILTER_MAXIMUM_ANISOTROPIC`, `D3D11_BLEND_SRC_COLOR`, `D3D11_BLEND_INV_SRC_COLOR`,
`D3D11_BLEND_DEST_COLOR`, `D3D11_BLEND_INV_DEST_COLOR`, `D3D11_BLEND_SRC_ALPHA_SAT`,
`D3D11_BLEND_SRC1_COLOR`, `D3D11_BLEND_INV_SRC1_COLOR`, `D3D11_BLEND_SRC1_ALPHA`,
`D3D11_BLEND_INV_SRC1_ALPHA`, `D3D11_BLEND_OP_SUBTRACT`, `D3D11_BLEND_OP_REV_SUBTRACT`,
`D3D11_BLEND_OP_MIN`, `D3D11_BLEND_OP_MAX`

</details>

### D3D 12

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Core and newer device generations** | The x86 and x64 software devices handle queues, fences, committed buffers, selected 2D textures, RTVs, D32 DSVs, root constants, 2D SRVs, samplers, textured DXBC draws, depth, blending and windowed DXGI presentation. The providers support [constant buffer views](d3d12.md#constant-buffer-views), [buffer compute](d3d12.md#compute-pipelines-and-buffer-dispatch) and [indirect draws and dispatch](d3d12.md#indirect-draws-and-dispatch) with optional inline constants. Device revisions, full feature queries, explicit heaps, residency, typed UAVs, DXIL, bundles, timing and multi-node support remain open. | [D3D12 checks](d3d12.md) |
| **Optional workloads** | No DXR, mesh or amplification shaders, variable-rate shading, sampler feedback, work graphs, enhanced barriers, direct heap indexing, video engines, meta commands, protected sessions, debug layers, DRED or Agility SDK loader path. These capabilities have distinct version and hardware requirements. | [exports.json](../../user/runtime/exports.json) |

<details>
<summary>Missing interfaces at the original snapshot (142)</summary>

`ID3D12CommandAllocator`, `ID3D12CommandList`, `ID3D12CommandQueue`, `ID3D12CommandSignature`,
`ID3D12CompatibilityDevice`, `ID3D12DSRDeviceFactory`, `ID3D12Debug`, `ID3D12Debug1`,
`ID3D12Debug2`, `ID3D12Debug3`, `ID3D12Debug4`, `ID3D12Debug5`, `ID3D12Debug6`,
`ID3D12DebugCommandList`, `ID3D12DebugCommandList1`, `ID3D12DebugCommandList2`,
`ID3D12DebugCommandList3`, `ID3D12DebugCommandQueue`, `ID3D12DebugCommandQueue1`,
`ID3D12DebugDevice`, `ID3D12DebugDevice1`, `ID3D12DebugDevice2`, `ID3D12DescriptorHeap`,
`ID3D12Device`, `ID3D12Device1`, `ID3D12Device10`, `ID3D12Device11`, `ID3D12Device12`,
`ID3D12Device13`, `ID3D12Device14`, `ID3D12Device2`, `ID3D12Device3`, `ID3D12Device4`,
`ID3D12Device5`, `ID3D12Device6`, `ID3D12Device7`, `ID3D12Device8`, `ID3D12Device9`,
`ID3D12DeviceChild`, `ID3D12DeviceConfiguration`, `ID3D12DeviceConfiguration1`,
`ID3D12DeviceFactory`, `ID3D12DeviceRemovedExtendedData`, `ID3D12DeviceRemovedExtendedData1`,
`ID3D12DeviceRemovedExtendedData2`, `ID3D12DeviceRemovedExtendedDataSettings`,
`ID3D12DeviceRemovedExtendedDataSettings1`, `ID3D12DeviceRemovedExtendedDataSettings2`,
`ID3D12DeviceStatistics`, `ID3D12DeviceTools`, `ID3D12DeviceTools1`, `ID3D12Fence`,
`ID3D12Fence1`, `ID3D12FunctionParameterReflection`, `ID3D12FunctionReflection`,
`ID3D12GBVDiagnostics`, `ID3D12GraphicsCommandList`, `ID3D12GraphicsCommandList1`,
`ID3D12GraphicsCommandList10`, `ID3D12GraphicsCommandList2`, `ID3D12GraphicsCommandList3`,
`ID3D12GraphicsCommandList4`, `ID3D12GraphicsCommandList5`, `ID3D12GraphicsCommandList6`,
`ID3D12GraphicsCommandList7`, `ID3D12GraphicsCommandList8`, `ID3D12GraphicsCommandList9`,
`ID3D12Heap`, `ID3D12Heap1`, `ID3D12InfoQueue`, `ID3D12InfoQueue1`, `ID3D12LibraryReflection`,
`ID3D12LifetimeOwner`, `ID3D12LifetimeTracker`, `ID3D12ManualWriteTrackingResource`,
`ID3D12MetaCommand`, `ID3D12Object`, `ID3D12Pageable`, `ID3D12PageableTools`,
`ID3D12PipelineLibrary`, `ID3D12PipelineLibrary1`, `ID3D12PipelineState`,
`ID3D12ProtectedResourceSession`, `ID3D12ProtectedResourceSession1`, `ID3D12ProtectedSession`,
`ID3D12QueryHeap`, `ID3D12Resource`, `ID3D12Resource1`, `ID3D12Resource2`,
`ID3D12RootSignature`, `ID3D12RootSignatureDeserializer`, `ID3D12SDKConfiguration`,
`ID3D12SDKConfiguration1`, `ID3D12ShaderCacheSession`, `ID3D12ShaderReflection`,
`ID3D12ShaderReflectionConstantBuffer`, `ID3D12ShaderReflectionType`,
`ID3D12ShaderReflectionVariable`, `ID3D12SharingContract`, `ID3D12StateObject`,
`ID3D12StateObjectProperties`, `ID3D12StateObjectProperties1`, `ID3D12SwapChainAssistant`,
`ID3D12Tools`, `ID3D12Tools1`, `ID3D12Tools2`, `ID3D12VersionedRootSignatureDeserializer`,
`ID3D12VideoDecodeCommandList`, `ID3D12VideoDecodeCommandList1`,
`ID3D12VideoDecodeCommandList2`, `ID3D12VideoDecodeCommandList3`, `ID3D12VideoDecoder`,
`ID3D12VideoDecoder1`, `ID3D12VideoDecoderHeap`, `ID3D12VideoDecoderHeap1`, `ID3D12VideoDevice`,
`ID3D12VideoDevice1`, `ID3D12VideoDevice2`, `ID3D12VideoDevice3`,
`ID3D12VideoEncodeCommandList`, `ID3D12VideoEncodeCommandList1`,
`ID3D12VideoEncodeCommandList2`, `ID3D12VideoEncodeCommandList3`, `ID3D12VideoEncoder`,
`ID3D12VideoEncoderHeap`, `ID3D12VideoExtensionCommand`, `ID3D12VideoMotionEstimator`,
`ID3D12VideoMotionVectorHeap`, `ID3D12VideoProcessCommandList`,
`ID3D12VideoProcessCommandList1`, `ID3D12VideoProcessCommandList2`,
`ID3D12VideoProcessCommandList3`, `ID3D12VideoProcessor`, `ID3D12VideoProcessor1`,
`ID3D12VirtualizationGuestDevice`, `ID3D12WorkGraphProperties`, `ID3DShaderCacheApplication`,
`ID3DShaderCacheComponent`, `ID3DShaderCacheExplorer`, `ID3DShaderCacheInstaller`,
`ID3DShaderCacheInstallerClient`, `ID3DShaderCacheInstallerFactory`

</details>

### Shader tools

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Compilation and reflection** | No bundled D3DCompiler_47, DXCompiler, D3D10 compilation helpers, HLSL compiler, linker, reflection, disassembly, Effects or general DXIL validation and execution. Legacy D3DX helper bundles are outside the installed SDK count. Application-provided libraries need separate testing. | [exports.json](../../user/runtime/exports.json) |

<details>
<summary>Missing interfaces (30)</summary>

`ID3D10Blob`, `ID3DDestructionNotifier`, `ID3DInclude`, `IDxcAssembler`, `IDxcBlob`,
`IDxcBlobEncoding`, `IDxcBlobUtf8`, `IDxcBlobWide`, `IDxcCompiler`, `IDxcCompiler2`,
`IDxcCompiler3`, `IDxcCompilerArgs`, `IDxcContainerBuilder`, `IDxcContainerReflection`,
`IDxcExtraOutputs`, `IDxcIncludeHandler`, `IDxcLibrary`, `IDxcLinker`, `IDxcOperationResult`,
`IDxcOptimizer`, `IDxcOptimizerPass`, `IDxcPdbUtils`, `IDxcPdbUtils2`, `IDxcResult`,
`IDxcUtils`, `IDxcValidator`, `IDxcValidator2`, `IDxcVersionInfo`, `IDxcVersionInfo2`,
`IDxcVersionInfo3`

</details>

### DXCore

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Adapter selection** | No DXCore factory, adapter list or adapter notification interfaces. Existing DXGI discovery covers a different API. | [exports.json](../../user/runtime/exports.json) |

<details>
<summary>Missing interfaces (5)</summary>

`IDXCoreAdapter`, `IDXCoreAdapter1`, `IDXCoreAdapterFactory`, `IDXCoreAdapterFactory1`,
`IDXCoreAdapterList`

</details>

For D3D9 the state list covers fixed-function texture operations. For
D3D10/11 it covers sampling filters and enabled blend factors and equations.
The opcode lists cover the D3D9 token enum and DXBC opcode enum across stages.
Some tokens belong to different models. A decoder branch can still reject
stage, operands, modifiers or control flow. A rejected texture format query
does not rule out using that format for an index or vertex buffer.

The current [output merger](../../user/win32/src/dxgi/d3d11/pipeline.rs)
and [rasterizer](../../user/win32/src/dxgi/d3d11/pipeline/raster.rs)
now share the eight-slot limit with the pixel shader decoder. The
[SDK probe](d3d11.md#eight-simultaneous-render-targets) checks all eight
outputs on D3D10, D3D10.1 and D3D11.

## OpenGL, WGL and related libraries

| Desktop command set | Names | Reachable names | Missing names |
| --- | ---: | ---: | ---: |
| 1.0 and 1.1 | 336 | 101 | 235 |
| Through 2.1, cumulative | 551 | 185 | 366 |
| Through 3.0, cumulative | 635 | 224 | 411 |
| Core header blocks through 3.1 | 298 | 184 | 114 |
| 4.6 core | 657 | 185 | 472 |
| All desktop version blocks through 4.6, including legacy names | 1,048 | 236 | 812 |

The [3.1 specification](https://registry.khronos.org/OpenGL/specs/gl/glspec31.pdf)
removed legacy functionality. The 3.1 row uses the version blocks through 3.1
in the current Khronos core header as a practical checklist. The 4.6 core set
applies XML profile removals and matches the current core header. Do not sum
these overlapping rows. The cumulative list preserves old names.

At the snapshot the provider exported 101 GL commands and seven WGL functions. A current
context resolved 135 additional versioned GL names and nine extension aliases.
Since that snapshot the four OpenGL 4.0 [indexed blend setters](ioquake3.md#indexed-blending)
and their ARB aliases have gained lookup and execution support.
The desktop registry also contained 1,937 extension-only command names, of
which 1,928 had no lookup at the snapshot. Its GL extension string was empty
and none of the 119 WGL extension commands resolved. Current builds advertise
[`GL_ARB_multitexture`](ioquake3.md#fixed-function-multitexturing) and resolve
its 34 entry points along with the corresponding OpenGL 1.3 commands.
After the [immediate geometry](ioquake3.md#immediate-vertices-and-interleaved-arrays),
[matrix](ioquake3.md#fixed-function-matrix-operations),
[lighting](ioquake3.md#fixed-function-lighting-and-materials),
[display list](ioquake3.md#display-list-offsets-and-replay),
[bitmap](ioquake3.md#raster-positions-and-bitmaps) and
[pixel rectangle](ioquake3.md#pixel-draws-zoom-and-framebuffer-copies) updates,
both PE providers export 253 of the 336 SDK GL names and nine WGL names.
The 16 OpenGL 1.4 glWindowPos functions and their ARB aliases resolve
through WGL.
The fixed-function path supports eight lights, including
[directional lighting on resident VirGL geometry](ioquake3.md#directional-lights-on-resident-geometry).
The four OpenGL 1.3 transpose commands and their ARB aliases resolve
through WGL. The tables and missing-name inventories retain their snapshot counts.
See also [WGL context creation](ioquake3.md#context-creation-and-sharing).
The registry includes optional, obsolete and vendor-specific functionality.

<details>
<summary>Missing names from the core header through 3.1 (114)</summary>

`glBeginConditionalRender`, `glClampColor`, `glClearBufferuiv`, `glCompressedTexImage1D`,
`glCompressedTexImage3D`, `glCompressedTexSubImage1D`, `glCompressedTexSubImage3D`,
`glCopyTexImage1D`, `glCopyTexImage2D`, `glCopyTexSubImage1D`, `glCopyTexSubImage3D`,
`glEndConditionalRender`, `glFramebufferTexture1D`, `glFramebufferTexture3D`,
`glFramebufferTextureLayer`, `glGetAttachedShaders`, `glGetDoublev`, `glGetPointerv`,
`glGetStringi`, `glGetTexImage`, `glGetTexParameterIiv`, `glGetTexParameterIuiv`,
`glGetUniformfv`, `glGetUniformiv`, `glGetUniformuiv`, `glGetVertexAttribIiv`,
`glGetVertexAttribIuiv`, `glHint`, `glLogicOp`, `glPixelStoref`, `glPointParameterf`,
`glPointParameterfv`, `glPointParameteri`, `glPointParameteriv`, `glPointSize`,
`glRenderbufferStorageMultisample`, `glSampleCoverage`, `glTexBuffer`, `glTexImage1D`,
`glTexImage3D`, `glTexParameterIiv`, `glTexParameterIuiv`, `glTexSubImage1D`, `glTexSubImage3D`,
`glUniform1iv`, `glUniform1ui`, `glUniform1uiv`, `glUniform2i`, `glUniform2iv`, `glUniform2ui`,
`glUniform2uiv`, `glUniform3i`, `glUniform3iv`, `glUniform3ui`, `glUniform3uiv`, `glUniform4i`,
`glUniform4iv`, `glUniform4ui`, `glUniform4uiv`, `glUniformMatrix2x3fv`, `glUniformMatrix2x4fv`,
`glUniformMatrix3x2fv`, `glUniformMatrix3x4fv`, `glUniformMatrix4x2fv`, `glUniformMatrix4x3fv`,
`glVertexAttrib1d`, `glVertexAttrib1dv`, `glVertexAttrib1s`, `glVertexAttrib1sv`,
`glVertexAttrib2d`, `glVertexAttrib2dv`, `glVertexAttrib2s`, `glVertexAttrib2sv`,
`glVertexAttrib3d`, `glVertexAttrib3dv`, `glVertexAttrib3s`, `glVertexAttrib3sv`,
`glVertexAttrib4Nbv`, `glVertexAttrib4Niv`, `glVertexAttrib4Nsv`, `glVertexAttrib4Nub`,
`glVertexAttrib4Nubv`, `glVertexAttrib4Nuiv`, `glVertexAttrib4Nusv`, `glVertexAttrib4bv`,
`glVertexAttrib4d`, `glVertexAttrib4dv`, `glVertexAttrib4iv`, `glVertexAttrib4s`,
`glVertexAttrib4sv`, `glVertexAttrib4ubv`, `glVertexAttrib4uiv`, `glVertexAttrib4usv`,
`glVertexAttribI1i`, `glVertexAttribI1iv`, `glVertexAttribI1ui`, `glVertexAttribI1uiv`,
`glVertexAttribI2i`, `glVertexAttribI2iv`, `glVertexAttribI2ui`, `glVertexAttribI2uiv`,
`glVertexAttribI3i`, `glVertexAttribI3iv`, `glVertexAttribI3ui`, `glVertexAttribI3uiv`,
`glVertexAttribI4bv`, `glVertexAttribI4i`, `glVertexAttribI4iv`, `glVertexAttribI4sv`,
`glVertexAttribI4ubv`, `glVertexAttribI4ui`, `glVertexAttribI4uiv`, `glVertexAttribI4usv`,
`glVertexAttribIPointer`

</details>

### WGL

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Window formats** | One generic double-buffered window format with 24 RGB bits and 32 depth bits. No window alpha, stencil, accumulation, stereo, bitmap, GDI drawing, palette, composition planes, multisampling, sRGB default buffer or alternate hardware formats. [ARB pixel format selection](ioquake3.md#context-creation-and-sharing) exposes the same format. | [wgl.rs](../../user/win32/src/graphics_api/wgl.rs) |
| **Contexts and presentation** | [Attribute creation and sharing](ioquake3.md#context-creation-and-sharing) cover legacy versions through 2.1. No modern profiles, CopyContext, independent read/draw DC, pbuffers, render-to-texture, swap interval control, swap groups, layers beyond the main plane, font outlines or font bitmaps. | [wgl.rs](../../user/win32/src/graphics_api/wgl.rs) |
| **Extension discovery and interop** | ARB and EXT extension strings expose a limited set of WGL extensions. No ICD installation path, DX interop, GPU affinity, robustness or debug contexts. wglGetProcAddress needs a current context and matches a fixed function list. Resolving a subset cannot establish extension compliance. | [programmable.rs](../../user/win32/src/graphics_api/programmable.rs) |

<details>
<summary>Missing WGL 1.0 registry names at the snapshot including GDI operations, excluding A/W macros (12)</summary>

`GetEnhMetaFilePixelFormat`, `wglCopyContext`, `wglCreateLayerContext`, `wglDescribeLayerPlane`,
`wglGetLayerPaletteEntries`, `wglRealizeLayerPalette`, `wglSetLayerPaletteEntries`,
`wglShareLists`, `wglUseFontBitmapsA`, `wglUseFontBitmapsW`, `wglUseFontOutlinesA`,
`wglUseFontOutlinesW`

</details>

### OpenGL

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Version and discovery** | Reports experimental 2.1 and GLSL 1.20. GL_EXTENSIONS and [glGetStringi](ioquake3.md#indexed-extension-discovery) list GL_ARB_multitexture and GL_ARB_transpose_matrix. Many 1.0 and 1.1 imports, state queries and overloads are absent, even though selected later functions resolve. No complete compatibility or modern core profile. | [gl.rs](../../user/win32/src/graphics_api/gl.rs) |
| **Fixed function** | One directional light, one clip plane, vertex fog approximation, [eight conventional 2D texture units](ioquake3.md#fixed-function-multitexturing) and limited linear texgen. No full lighting and material model, full coordinate generation, attribute stacks, selection and feedback modes, evaluators or general list compilation. | [state.rs](../../user/softgl/src/state.rs) |
| **Immediate and client arrays** | [Typed vertices, colors, normals, rectangles and interleaved arrays](ioquake3.md#immediate-vertices-and-interleaved-arrays) now work. Missing edge and color-index arrays, raster positions, client stacks and general list operations. Only compile-only geometry lists. Texture uploads and mip generation during list compilation are unsupported. | [fixed.rs](../../user/win32/src/graphics_api/fixed.rs) |
| **Raster and pixel operations** | No general bitmap or DrawPixels/CopyPixels path, pixel maps, accumulation, logic operations, point size or point parameter APIs, full line and polygon stippling or full pixel transfer. [Pixel store and bounded reads](ioquake3.md#pixel-buffer-transfers) cover selected 2D layouts and formats. Coverage and line behavior need more reference testing. | [state.rs](../../user/softgl/src/state.rs) |
| **Textures and samplers** | [1D textures](ioquake3.md#one-dimensional-textures), ordinary and [multisample 2D images](ioquake3.md#multisample-textures-and-shader-reads), up to 4096 per side, 16 programmable units with [separate sampler objects](ioquake3.md#sampler-objects). [Buffer textures](ioquake3.md#buffer-textures) support whole stores and byte ranges, including [exact integer fetches](ioquake3.md#integer-buffer-texels) in both graphics stages. [Rectangle color textures](ioquake3.md#rectangle-textures) support unnormalized shader sampling. No 3D, cube or array textures. No texture views, sparse textures, stored border texels, general integer or floating color formats, anisotropy or complete readback. | [texture.rs](../../user/softgl/src/texture.rs) |
| **Compressed and depth images** | BC1–3 / S3TC linear and sRGB input variants only, block-aligned writes, no automatic compression, compressed render targets or generated compressed mips. Depth textures limited to 16, 24 or 32F variants. Named renderbuffers and [2D textures](ioquake3.md#packed-depth-stencil-textures) support packed depth-stencil with selected readbacks. | [texture.rs](../../user/softgl/src/texture.rs) |
| **Framebuffers and blending** | Eight named color attachments, restricted RGB/RGBA and depth/stencil formats. [Multisampled renderbuffers](ioquake3.md#multisampled-renderbuffers) support two or four samples and equal-size resolves. Missing layered attachments, multisample arrays, integer color clears, unrestricted read/draw selection and dual-source blending. [Indexed blending](ioquake3.md#indexed-blending) adds per-slot factors and equations to the existing masks and enables. ClearBufferiv handles stencil only. No defined texture feedback path. | [framebuffer.rs](../../user/softgl/src/framebuffer.rs) |
| **Buffer targets and mapping** | CPU stores include [pixel pack and unpack](ioquake3.md#pixel-buffer-transfers), draw indirect and parameter buffers with one mapping per store and bounded copies. [Immutable stores and persistent mappings](ioquake3.md#immutable-buffer-storage) support named access and CPU barriers. [Indexed buffer bindings](ioquake3.md#indexed-buffer-bindings) include shader storage and atomic counter targets. The dispatch indirect buffer and compute shaders can share these stores. [Dense uint transforms](d3d11.md#resident-uint-buffers), [partial two-input writes](d3d11.md#partial-writes-from-two-resident-views), [texture updates across generations](d3d11.md#texture-updates-across-buffer-generations), [float4 positions and packed vertex colors](d3d11.md#resident-vertex-positions), [float2 texture coordinates](d3d11.md#resident-texture-coordinates) and [16-bit or 32-bit indices](d3d11.md#indexed-vertex-fetch) can use GPU-resident buffers on VirGL2. Texture buffers use CPU storage. Missing graphics-stage storage block access, shader atomic operations, general buffer residency and external memory. | [arrays.rs](../../user/softgl/src/arrays.rs) |
| **Vertex and draw commands** | 16 generic attribute locations. [Base offsets, indirect draws and counts](ioquake3.md#base-offsets-and-indirect-drawing) use CPU command decoding. [Integer vertex inputs](ioquake3.md#integer-vertex-inputs) support signed and unsigned 32-bit shader values. [Separate bindings and named arrays](ioquake3.md#separate-vertex-bindings) cover selected vertex formats. No double-precision shader arithmetic. | [programmable.rs](../../user/win32/src/graphics_api/programmable.rs) |
| **Queries and sync** | Three occlusion targets, generated and written primitives and two feedback overflow targets complete synchronously. [Conditional rendering](d3d11.md#conditional-rendering-and-queued-frames) uses occlusion and overflow results. No time elapsed, timestamp or pipeline statistics suite. [Fence sync objects](ioquake3.md#fences-and-device-submission) support synchronous completion, client and server waits and property queries within a [share group](ioquake3.md#context-creation-and-sharing). No full debug output, robustness or reset status. | [query.rs](../../user/softgl/src/query.rs) |
| **Transform feedback** | Capture from supported vertex outputs only. 64 interleaved components or four separate outputs of up to four components each. [Indexed queries](ioquake3.md#indexed-queries-and-compatibility-capture), feedback objects, pause, resume and draws from recorded primitive counts are available. Only stream zero produces output. | [feedback.rs](../../user/softgl/src/shader/feedback.rs) |
| **GLSL versions and stages** | Accepts 110 through 150, 330, 400, 410, 420 and 430 version directives with partial language coverage. One compiled shader per supported stage. No geometry or tessellation stages, program pipelines, separable programs, program binaries or SPIR-V ingestion. Selected extensions cover instancing, multisample textures, draw parameters, [input and output locations](ioquake3.md#explicit-shader-locations), resource bindings and [uniform locations](ioquake3.md#explicit-uniform-locations). | [preprocess.rs](../../user/softgl/src/shader/preprocess.rs) |
| **GLSL types and operations** | Float, int, bool, ivec2, float vectors, [square and rectangular matrices](ioquake3.md#rectangular-matrices) and 1D, 2D and [buffer samplers](ioquake3.md#buffer-textures). Both graphics stages support [32-bit integer expressions](ioquake3.md#integer-uniforms) with signed and unsigned vectors through four components. [Flat fragment inputs](ioquake3.md#flat-shader-inputs) support integer and floating-point scalars and vectors using the default provoking vertex. No full Boolean vector family, doubles, general structures, advanced sampler types, images, atomics or full built-in overloads. Partial type checking and preprocessing. | [compile.rs](../../user/softgl/src/shader/compile.rs) |
| **GLSL execution and outputs** | 12 four-component varying slots. Bounded execution up to 65,536 instructions per invocation. Incomplete loops, flow, interpolation, derivatives, built-ins and mip selection. Fragment output arrays are limited to vec4 elements. A failed vertex can stop a draw and a failed fragment can be dropped. | [shader.rs](../../user/softgl/src/shader.rs) |
| **Uniform blocks** | Shared uses std140 offsets. Up to 12 blocks of 16 KiB per stage and 24 indexed slots with 16-byte alignment. [Block instances, arrays and initial bindings](ioquake3.md#shader-resource-bindings) work for supported member types. No packed layout, structures or full member type set. Default-block setters, named updates and readback cover float matrices and scalar or vector floats, signed integers and unsigned integers. | [blocks.rs](../../user/softgl/src/shader/blocks.rs) |
| **Compute** | [Direct and indirect dispatch](ioquake3.md#opengl-compute-dispatch) support 3D grids and one scalar store per invocation. Limited GLSL 4.30 uint and float expressions including [uint comparisons](d3d11.md#resident-integer-comparisons), [unary integer operations](d3d11.md#resident-complement-and-dispatch-constants), [conditional uint selection](d3d11.md#resident-conditional-selection), one early return and std430 runtime arrays. Missing shared memory, shader barriers, multiple stores, images, atomics and general control flow. | [compute.rs](../../user/softgl/src/shader/compute.rs) |
| **Later GL families** | No complete 3.2–4.6 surface. Missing tessellation, image load/store, general compute and storage block support, texture storage and views, full multi-bind, viewport arrays, full direct state access, clip control, sparse or bindless paths and full debug and robustness support. See individual registry names for core versus optional status. | [programmable.rs](../../user/win32/src/graphics_api/programmable.rs) |
| **Driver-specific reference differences** | Prior probes found differences for GL_CURRENT_VERTEX_ATTRIB indices 0–3 and a mismatched RGBA upload to D16. The audit explains the specification basis for DeadOS behavior. Keep the driver observations separate from confirmed defects. | [ioquake3.md](ioquake3.md#compatibility-difference) |

#### Missing commands by first desktop version

The lists retain the original snapshot. [Current attributes and attached shaders](ioquake3.md#current-attributes-and-attached-shaders) cover 28 more floating attribute setters and `glGetAttachedShaders` from the 2.0 list. Later additions include [fences](ioquake3.md#fences-and-device-submission), [multisample textures](ioquake3.md#multisample-textures-and-shader-reads), indexed 64-bit state queries, [sampler objects](ioquake3.md#sampler-objects), [base offsets and indirect drawing](ioquake3.md#base-offsets-and-indirect-drawing), [pixel transfers](ioquake3.md#pixel-buffer-transfers), [all six 2.1 matrix setters](ioquake3.md#rectangular-matrices), [buffer storage and direct state access](ioquake3.md#immutable-buffer-storage) and [named uniform updates and integer readback](ioquake3.md#shader-resource-bindings).

[Conditional rendering](d3d11.md#conditional-rendering-and-queued-frames)
adds the two 3.0 commands `glBeginConditionalRender` and
`glEndConditionalRender` since the original snapshot.

[Buffer textures](ioquake3.md#buffer-textures) now cover the remaining
3.1 lookup `glTexBuffer`, its ARB alias, `glTexBufferRange` from 4.3,
and `glTextureBuffer` and `glTextureBufferRange` from 4.5.
Earlier missing commands and behavioral gaps still limit 3.1 applications.

All 19 additions in 1.5 have handlers. Coverage of their arguments and behavior still needs verification.

<details>
<summary>OpenGL 1.0 (221)</summary>

`glAccum`, `glBitmap`, `glCallLists`, `glClearAccum`, `glClearIndex`, `glColor3b`, `glColor3bv`,
`glColor3d`, `glColor3dv`, `glColor3fv`, `glColor3i`, `glColor3iv`, `glColor3s`, `glColor3sv`,
`glColor3ub`, `glColor3ubv`, `glColor3ui`, `glColor3uiv`, `glColor3us`, `glColor3usv`,
`glColor4b`, `glColor4bv`, `glColor4d`, `glColor4dv`, `glColor4fv`, `glColor4i`, `glColor4iv`,
`glColor4s`, `glColor4sv`, `glColor4ub`, `glColor4ui`, `glColor4uiv`, `glColor4us`,
`glColor4usv`, `glCopyPixels`, `glDrawPixels`, `glEdgeFlag`, `glEdgeFlagv`, `glEvalCoord1d`,
`glEvalCoord1dv`, `glEvalCoord1f`, `glEvalCoord1fv`, `glEvalCoord2d`, `glEvalCoord2dv`,
`glEvalCoord2f`, `glEvalCoord2fv`, `glEvalMesh1`, `glEvalMesh2`, `glEvalPoint1`, `glEvalPoint2`,
`glFeedbackBuffer`, `glFogiv`, `glGetClipPlane`, `glGetDoublev`, `glGetLightfv`, `glGetLightiv`,
`glGetMapdv`, `glGetMapfv`, `glGetMapiv`, `glGetMaterialfv`, `glGetMaterialiv`,
`glGetPixelMapfv`, `glGetPixelMapuiv`, `glGetPixelMapusv`, `glGetPolygonStipple`,
`glGetTexEnvfv`, `glGetTexEnviv`, `glGetTexGendv`, `glGetTexGenfv`, `glGetTexGeniv`,
`glGetTexImage`, `glHint`, `glIndexMask`, `glIndexd`, `glIndexdv`, `glIndexf`, `glIndexfv`,
`glIndexi`, `glIndexiv`, `glIndexs`, `glIndexsv`, `glInitNames`, `glIsList`, `glLightModelf`,
`glLightModeli`, `glLightModeliv`, `glLighti`, `glLightiv`, `glLineStipple`, `glListBase`,
`glLoadMatrixd`, `glLoadName`, `glLogicOp`, `glMap1d`, `glMap1f`, `glMap2d`, `glMap2f`,
`glMapGrid1d`, `glMapGrid1f`, `glMapGrid2d`, `glMapGrid2f`, `glMaterialf`, `glMateriali`,
`glMaterialiv`, `glMultMatrixd`, `glMultMatrixf`, `glNormal3b`, `glNormal3bv`, `glNormal3d`,
`glNormal3dv`, `glNormal3i`, `glNormal3iv`, `glNormal3s`, `glNormal3sv`, `glPassThrough`,
`glPixelMapfv`, `glPixelMapuiv`, `glPixelMapusv`, `glPixelStoref`, `glPixelTransferf`,
`glPixelTransferi`, `glPixelZoom`, `glPointSize`, `glPolygonStipple`, `glPopAttrib`,
`glPopName`, `glPushAttrib`, `glPushName`, `glRasterPos2d`, `glRasterPos2dv`, `glRasterPos2f`,
`glRasterPos2fv`, `glRasterPos2i`, `glRasterPos2iv`, `glRasterPos2s`, `glRasterPos2sv`,
`glRasterPos3d`, `glRasterPos3dv`, `glRasterPos3f`, `glRasterPos3fv`, `glRasterPos3i`,
`glRasterPos3iv`, `glRasterPos3s`, `glRasterPos3sv`, `glRasterPos4d`, `glRasterPos4dv`,
`glRasterPos4f`, `glRasterPos4fv`, `glRasterPos4i`, `glRasterPos4iv`, `glRasterPos4s`,
`glRasterPos4sv`, `glRectd`, `glRectdv`, `glRectf`, `glRectfv`, `glRecti`, `glRectiv`,
`glRects`, `glRectsv`, `glRenderMode`, `glRotated`, `glScaled`, `glScalef`, `glSelectBuffer`,
`glTexCoord1d`, `glTexCoord1dv`, `glTexCoord1f`, `glTexCoord1fv`, `glTexCoord1i`,
`glTexCoord1iv`, `glTexCoord1s`, `glTexCoord1sv`, `glTexCoord2d`, `glTexCoord2dv`,
`glTexCoord2i`, `glTexCoord2iv`, `glTexCoord2s`, `glTexCoord2sv`, `glTexCoord3d`,
`glTexCoord3dv`, `glTexCoord3i`, `glTexCoord3iv`, `glTexCoord3s`, `glTexCoord3sv`,
`glTexCoord4d`, `glTexCoord4dv`, `glTexCoord4i`, `glTexCoord4iv`, `glTexCoord4s`,
`glTexCoord4sv`, `glTexEnvfv`, `glTexEnviv`, `glTexGend`, `glTexGendv`, `glTexGenf`,
`glTexGenfv`, `glTexGeniv`, `glTexImage1D`, `glTranslated`, `glVertex2d`, `glVertex2dv`,
`glVertex2fv`, `glVertex2i`, `glVertex2iv`, `glVertex2s`, `glVertex2sv`, `glVertex3d`,
`glVertex3dv`, `glVertex3i`, `glVertex3iv`, `glVertex3s`, `glVertex3sv`, `glVertex4d`,
`glVertex4dv`, `glVertex4f`, `glVertex4fv`, `glVertex4i`, `glVertex4iv`, `glVertex4s`,
`glVertex4sv`

</details>

<details>
<summary>OpenGL 1.1 (14)</summary>

`glAreTexturesResident`, `glCopyTexImage1D`, `glCopyTexImage2D`, `glCopyTexSubImage1D`,
`glEdgeFlagPointer`, `glGetPointerv`, `glIndexPointer`, `glIndexub`, `glIndexubv`,
`glInterleavedArrays`, `glPopClientAttrib`, `glPrioritizeTextures`, `glPushClientAttrib`,
`glTexSubImage1D`

</details>

<details>
<summary>OpenGL 1.2 (3)</summary>

`glCopyTexSubImage3D`, `glTexImage3D`, `glTexSubImage3D`

</details>

<details>
<summary>OpenGL 1.3 (42)</summary>

`glClientActiveTexture`, `glCompressedTexImage1D`, `glCompressedTexImage3D`,
`glCompressedTexSubImage1D`, `glCompressedTexSubImage3D`, `glLoadTransposeMatrixd`,
`glLoadTransposeMatrixf`, `glMultTransposeMatrixd`, `glMultTransposeMatrixf`,
`glMultiTexCoord1d`, `glMultiTexCoord1dv`, `glMultiTexCoord1f`, `glMultiTexCoord1fv`,
`glMultiTexCoord1i`, `glMultiTexCoord1iv`, `glMultiTexCoord1s`, `glMultiTexCoord1sv`,
`glMultiTexCoord2d`, `glMultiTexCoord2dv`, `glMultiTexCoord2f`, `glMultiTexCoord2fv`,
`glMultiTexCoord2i`, `glMultiTexCoord2iv`, `glMultiTexCoord2s`, `glMultiTexCoord2sv`,
`glMultiTexCoord3d`, `glMultiTexCoord3dv`, `glMultiTexCoord3f`, `glMultiTexCoord3fv`,
`glMultiTexCoord3i`, `glMultiTexCoord3iv`, `glMultiTexCoord3s`, `glMultiTexCoord3sv`,
`glMultiTexCoord4d`, `glMultiTexCoord4dv`, `glMultiTexCoord4f`, `glMultiTexCoord4fv`,
`glMultiTexCoord4i`, `glMultiTexCoord4iv`, `glMultiTexCoord4s`, `glMultiTexCoord4sv`,
`glSampleCoverage`

</details>

<details>
<summary>OpenGL 1.4 (42)</summary>

`glFogCoordPointer`, `glFogCoordd`, `glFogCoorddv`, `glFogCoordf`, `glFogCoordfv`,
`glPointParameterf`, `glPointParameterfv`, `glPointParameteri`, `glPointParameteriv`,
`glSecondaryColor3b`, `glSecondaryColor3bv`, `glSecondaryColor3d`, `glSecondaryColor3dv`,
`glSecondaryColor3f`, `glSecondaryColor3fv`, `glSecondaryColor3i`, `glSecondaryColor3iv`,
`glSecondaryColor3s`, `glSecondaryColor3sv`, `glSecondaryColor3ub`, `glSecondaryColor3ubv`,
`glSecondaryColor3ui`, `glSecondaryColor3uiv`, `glSecondaryColor3us`, `glSecondaryColor3usv`,
`glSecondaryColorPointer`, `glWindowPos2d`, `glWindowPos2dv`, `glWindowPos2f`, `glWindowPos2fv`,
`glWindowPos2i`, `glWindowPos2iv`, `glWindowPos2s`, `glWindowPos2sv`, `glWindowPos3d`,
`glWindowPos3dv`, `glWindowPos3f`, `glWindowPos3fv`, `glWindowPos3i`, `glWindowPos3iv`,
`glWindowPos3s`, `glWindowPos3sv`

</details>

<details>
<summary>OpenGL 2.0 (38)</summary>

`glGetAttachedShaders`, `glGetUniformfv`, `glGetUniformiv`, `glUniform1iv`, `glUniform2i`,
`glUniform2iv`, `glUniform3i`, `glUniform3iv`, `glUniform4i`, `glUniform4iv`,
`glVertexAttrib1d`, `glVertexAttrib1dv`, `glVertexAttrib1s`, `glVertexAttrib1sv`,
`glVertexAttrib2d`, `glVertexAttrib2dv`, `glVertexAttrib2s`, `glVertexAttrib2sv`,
`glVertexAttrib3d`, `glVertexAttrib3dv`, `glVertexAttrib3s`, `glVertexAttrib3sv`,
`glVertexAttrib4Nbv`, `glVertexAttrib4Niv`, `glVertexAttrib4Nsv`, `glVertexAttrib4Nub`,
`glVertexAttrib4Nubv`, `glVertexAttrib4Nuiv`, `glVertexAttrib4Nusv`, `glVertexAttrib4bv`,
`glVertexAttrib4d`, `glVertexAttrib4dv`, `glVertexAttrib4iv`, `glVertexAttrib4s`,
`glVertexAttrib4sv`, `glVertexAttrib4ubv`, `glVertexAttrib4uiv`, `glVertexAttrib4usv`

</details>

<details>
<summary>OpenGL 2.1 (6)</summary>

`glUniformMatrix2x3fv`, `glUniformMatrix2x4fv`, `glUniformMatrix3x2fv`, `glUniformMatrix3x4fv`,
`glUniformMatrix4x2fv`, `glUniformMatrix4x3fv`

</details>

<details>
<summary>OpenGL 3.0 (45)</summary>

`glBeginConditionalRender`, `glClampColor`, `glClearBufferuiv`, `glEndConditionalRender`,
`glFramebufferTexture1D`, `glFramebufferTexture3D`, `glFramebufferTextureLayer`, `glGetStringi`,
`glGetTexParameterIiv`, `glGetTexParameterIuiv`, `glGetUniformuiv`, `glGetVertexAttribIiv`,
`glGetVertexAttribIuiv`, `glRenderbufferStorageMultisample`, `glTexParameterIiv`,
`glTexParameterIuiv`, `glUniform1ui`, `glUniform1uiv`, `glUniform2ui`, `glUniform2uiv`,
`glUniform3ui`, `glUniform3uiv`, `glUniform4ui`, `glUniform4uiv`, `glVertexAttribI1i`,
`glVertexAttribI1iv`, `glVertexAttribI1ui`, `glVertexAttribI1uiv`, `glVertexAttribI2i`,
`glVertexAttribI2iv`, `glVertexAttribI2ui`, `glVertexAttribI2uiv`, `glVertexAttribI3i`,
`glVertexAttribI3iv`, `glVertexAttribI3ui`, `glVertexAttribI3uiv`, `glVertexAttribI4bv`,
`glVertexAttribI4i`, `glVertexAttribI4iv`, `glVertexAttribI4sv`, `glVertexAttribI4ubv`,
`glVertexAttribI4ui`, `glVertexAttribI4uiv`, `glVertexAttribI4usv`, `glVertexAttribIPointer`

</details>

<details>
<summary>OpenGL 3.1 (1)</summary>

`glTexBuffer`

</details>

<details>
<summary>OpenGL 3.2 (19)</summary>

`glClientWaitSync`, `glDeleteSync`, `glDrawElementsBaseVertex`,
`glDrawElementsInstancedBaseVertex`, `glDrawRangeElementsBaseVertex`, `glFenceSync`,
`glFramebufferTexture`, `glGetBufferParameteri64v`, `glGetInteger64i_v`, `glGetInteger64v`,
`glGetMultisamplefv`, `glGetSynciv`, `glIsSync`, `glMultiDrawElementsBaseVertex`,
`glProvokingVertex`, `glSampleMaski`, `glTexImage2DMultisample`, `glTexImage3DMultisample`,
`glWaitSync`

</details>

<details>
<summary>OpenGL 3.3 (57)</summary>

`glBindFragDataLocationIndexed`, `glBindSampler`, `glColorP3ui`, `glColorP3uiv`, `glColorP4ui`,
`glColorP4uiv`, `glDeleteSamplers`, `glGenSamplers`, `glGetFragDataIndex`,
`glGetQueryObjecti64v`, `glGetQueryObjectui64v`, `glGetSamplerParameterIiv`,
`glGetSamplerParameterIuiv`, `glGetSamplerParameterfv`, `glGetSamplerParameteriv`,
`glIsSampler`, `glMultiTexCoordP1ui`, `glMultiTexCoordP1uiv`, `glMultiTexCoordP2ui`,
`glMultiTexCoordP2uiv`, `glMultiTexCoordP3ui`, `glMultiTexCoordP3uiv`, `glMultiTexCoordP4ui`,
`glMultiTexCoordP4uiv`, `glNormalP3ui`, `glNormalP3uiv`, `glQueryCounter`,
`glSamplerParameterIiv`, `glSamplerParameterIuiv`, `glSamplerParameterf`,
`glSamplerParameterfv`, `glSamplerParameteri`, `glSamplerParameteriv`, `glSecondaryColorP3ui`,
`glSecondaryColorP3uiv`, `glTexCoordP1ui`, `glTexCoordP1uiv`, `glTexCoordP2ui`,
`glTexCoordP2uiv`, `glTexCoordP3ui`, `glTexCoordP3uiv`, `glTexCoordP4ui`, `glTexCoordP4uiv`,
`glVertexAttribP1ui`, `glVertexAttribP1uiv`, `glVertexAttribP2ui`, `glVertexAttribP2uiv`,
`glVertexAttribP3ui`, `glVertexAttribP3uiv`, `glVertexAttribP4ui`, `glVertexAttribP4uiv`,
`glVertexP2ui`, `glVertexP2uiv`, `glVertexP3ui`, `glVertexP3uiv`, `glVertexP4ui`,
`glVertexP4uiv`

</details>

<details>
<summary>OpenGL 4.0 (46)</summary>

`glBeginQueryIndexed`, `glBindTransformFeedback`, `glBlendEquationSeparatei`,
`glBlendEquationi`, `glBlendFuncSeparatei`, `glBlendFunci`, `glDeleteTransformFeedbacks`,
`glDrawArraysIndirect`, `glDrawElementsIndirect`, `glDrawTransformFeedback`,
`glDrawTransformFeedbackStream`, `glEndQueryIndexed`, `glGenTransformFeedbacks`,
`glGetActiveSubroutineName`, `glGetActiveSubroutineUniformName`,
`glGetActiveSubroutineUniformiv`, `glGetProgramStageiv`, `glGetQueryIndexediv`,
`glGetSubroutineIndex`, `glGetSubroutineUniformLocation`, `glGetUniformSubroutineuiv`,
`glGetUniformdv`, `glIsTransformFeedback`, `glMinSampleShading`, `glPatchParameterfv`,
`glPatchParameteri`, `glPauseTransformFeedback`, `glResumeTransformFeedback`, `glUniform1d`,
`glUniform1dv`, `glUniform2d`, `glUniform2dv`, `glUniform3d`, `glUniform3dv`, `glUniform4d`,
`glUniform4dv`, `glUniformMatrix2dv`, `glUniformMatrix2x3dv`, `glUniformMatrix2x4dv`,
`glUniformMatrix3dv`, `glUniformMatrix3x2dv`, `glUniformMatrix3x4dv`, `glUniformMatrix4dv`,
`glUniformMatrix4x2dv`, `glUniformMatrix4x3dv`, `glUniformSubroutinesuiv`

</details>

<details>
<summary>OpenGL 4.1 (88)</summary>

`glActiveShaderProgram`, `glBindProgramPipeline`, `glClearDepthf`, `glCreateShaderProgramv`,
`glDeleteProgramPipelines`, `glDepthRangeArrayv`, `glDepthRangeIndexed`, `glDepthRangef`,
`glGenProgramPipelines`, `glGetDoublei_v`, `glGetFloati_v`, `glGetProgramBinary`,
`glGetProgramPipelineInfoLog`, `glGetProgramPipelineiv`, `glGetShaderPrecisionFormat`,
`glGetVertexAttribLdv`, `glIsProgramPipeline`, `glProgramBinary`, `glProgramParameteri`,
`glProgramUniform1d`, `glProgramUniform1dv`, `glProgramUniform1f`, `glProgramUniform1fv`,
`glProgramUniform1i`, `glProgramUniform1iv`, `glProgramUniform1ui`, `glProgramUniform1uiv`,
`glProgramUniform2d`, `glProgramUniform2dv`, `glProgramUniform2f`, `glProgramUniform2fv`,
`glProgramUniform2i`, `glProgramUniform2iv`, `glProgramUniform2ui`, `glProgramUniform2uiv`,
`glProgramUniform3d`, `glProgramUniform3dv`, `glProgramUniform3f`, `glProgramUniform3fv`,
`glProgramUniform3i`, `glProgramUniform3iv`, `glProgramUniform3ui`, `glProgramUniform3uiv`,
`glProgramUniform4d`, `glProgramUniform4dv`, `glProgramUniform4f`, `glProgramUniform4fv`,
`glProgramUniform4i`, `glProgramUniform4iv`, `glProgramUniform4ui`, `glProgramUniform4uiv`,
`glProgramUniformMatrix2dv`, `glProgramUniformMatrix2fv`, `glProgramUniformMatrix2x3dv`,
`glProgramUniformMatrix2x3fv`, `glProgramUniformMatrix2x4dv`, `glProgramUniformMatrix2x4fv`,
`glProgramUniformMatrix3dv`, `glProgramUniformMatrix3fv`, `glProgramUniformMatrix3x2dv`,
`glProgramUniformMatrix3x2fv`, `glProgramUniformMatrix3x4dv`, `glProgramUniformMatrix3x4fv`,
`glProgramUniformMatrix4dv`, `glProgramUniformMatrix4fv`, `glProgramUniformMatrix4x2dv`,
`glProgramUniformMatrix4x2fv`, `glProgramUniformMatrix4x3dv`, `glProgramUniformMatrix4x3fv`,
`glReleaseShaderCompiler`, `glScissorArrayv`, `glScissorIndexed`, `glScissorIndexedv`,
`glShaderBinary`, `glUseProgramStages`, `glValidateProgramPipeline`, `glVertexAttribL1d`,
`glVertexAttribL1dv`, `glVertexAttribL2d`, `glVertexAttribL2dv`, `glVertexAttribL3d`,
`glVertexAttribL3dv`, `glVertexAttribL4d`, `glVertexAttribL4dv`, `glVertexAttribLPointer`,
`glViewportArrayv`, `glViewportIndexedf`, `glViewportIndexedfv`

</details>

<details>
<summary>OpenGL 4.2 (12)</summary>

`glBindImageTexture`, `glDrawArraysInstancedBaseInstance`,
`glDrawElementsInstancedBaseInstance`, `glDrawElementsInstancedBaseVertexBaseInstance`,
`glDrawTransformFeedbackInstanced`, `glDrawTransformFeedbackStreamInstanced`,
`glGetActiveAtomicCounterBufferiv`, `glGetInternalformativ`, `glMemoryBarrier`,
`glTexStorage1D`, `glTexStorage2D`, `glTexStorage3D`

</details>

<details>
<summary>OpenGL 4.3 (43)</summary>

`glBindVertexBuffer`, `glClearBufferData`, `glClearBufferSubData`, `glCopyImageSubData`,
`glDebugMessageCallback`, `glDebugMessageControl`, `glDebugMessageInsert`, `glDispatchCompute`,
`glDispatchComputeIndirect`, `glFramebufferParameteri`, `glGetDebugMessageLog`,
`glGetFramebufferParameteriv`, `glGetInternalformati64v`, `glGetObjectLabel`,
`glGetObjectPtrLabel`, `glGetProgramInterfaceiv`, `glGetProgramResourceIndex`,
`glGetProgramResourceLocation`, `glGetProgramResourceLocationIndex`, `glGetProgramResourceName`,
`glGetProgramResourceiv`, `glInvalidateBufferData`, `glInvalidateBufferSubData`,
`glInvalidateFramebuffer`, `glInvalidateSubFramebuffer`, `glInvalidateTexImage`,
`glInvalidateTexSubImage`, `glMultiDrawArraysIndirect`, `glMultiDrawElementsIndirect`,
`glObjectLabel`, `glObjectPtrLabel`, `glPopDebugGroup`, `glPushDebugGroup`,
`glShaderStorageBlockBinding`, `glTexBufferRange`, `glTexStorage2DMultisample`,
`glTexStorage3DMultisample`, `glTextureView`, `glVertexAttribBinding`, `glVertexAttribFormat`,
`glVertexAttribIFormat`, `glVertexAttribLFormat`, `glVertexBindingDivisor`

</details>

<details>
<summary>OpenGL 4.4 (9)</summary>

`glBindBuffersBase`, `glBindBuffersRange`, `glBindImageTextures`, `glBindSamplers`,
`glBindTextures`, `glBindVertexBuffers`, `glBufferStorage`, `glClearTexImage`,
`glClearTexSubImage`

</details>

<details>
<summary>OpenGL 4.5 (122)</summary>

`glBindTextureUnit`, `glBlitNamedFramebuffer`, `glCheckNamedFramebufferStatus`,
`glClearNamedBufferData`, `glClearNamedBufferSubData`, `glClearNamedFramebufferfi`,
`glClearNamedFramebufferfv`, `glClearNamedFramebufferiv`, `glClearNamedFramebufferuiv`,
`glClipControl`, `glCompressedTextureSubImage1D`, `glCompressedTextureSubImage2D`,
`glCompressedTextureSubImage3D`, `glCopyNamedBufferSubData`, `glCopyTextureSubImage1D`,
`glCopyTextureSubImage2D`, `glCopyTextureSubImage3D`, `glCreateBuffers`, `glCreateFramebuffers`,
`glCreateProgramPipelines`, `glCreateQueries`, `glCreateRenderbuffers`, `glCreateSamplers`,
`glCreateTextures`, `glCreateTransformFeedbacks`, `glCreateVertexArrays`,
`glDisableVertexArrayAttrib`, `glEnableVertexArrayAttrib`, `glFlushMappedNamedBufferRange`,
`glGenerateTextureMipmap`, `glGetCompressedTextureImage`, `glGetCompressedTextureSubImage`,
`glGetGraphicsResetStatus`, `glGetNamedBufferParameteri64v`, `glGetNamedBufferParameteriv`,
`glGetNamedBufferPointerv`, `glGetNamedBufferSubData`,
`glGetNamedFramebufferAttachmentParameteriv`, `glGetNamedFramebufferParameteriv`,
`glGetNamedRenderbufferParameteriv`, `glGetQueryBufferObjecti64v`, `glGetQueryBufferObjectiv`,
`glGetQueryBufferObjectui64v`, `glGetQueryBufferObjectuiv`, `glGetTextureImage`,
`glGetTextureLevelParameterfv`, `glGetTextureLevelParameteriv`, `glGetTextureParameterIiv`,
`glGetTextureParameterIuiv`, `glGetTextureParameterfv`, `glGetTextureParameteriv`,
`glGetTextureSubImage`, `glGetTransformFeedbacki64_v`, `glGetTransformFeedbacki_v`,
`glGetTransformFeedbackiv`, `glGetVertexArrayIndexed64iv`, `glGetVertexArrayIndexediv`,
`glGetVertexArrayiv`, `glGetnColorTable`, `glGetnCompressedTexImage`, `glGetnConvolutionFilter`,
`glGetnHistogram`, `glGetnMapdv`, `glGetnMapfv`, `glGetnMapiv`, `glGetnMinmax`,
`glGetnPixelMapfv`, `glGetnPixelMapuiv`, `glGetnPixelMapusv`, `glGetnPolygonStipple`,
`glGetnSeparableFilter`, `glGetnTexImage`, `glGetnUniformdv`, `glGetnUniformfv`,
`glGetnUniformiv`, `glGetnUniformuiv`, `glInvalidateNamedFramebufferData`,
`glInvalidateNamedFramebufferSubData`, `glMapNamedBuffer`, `glMapNamedBufferRange`,
`glMemoryBarrierByRegion`, `glNamedBufferData`, `glNamedBufferStorage`, `glNamedBufferSubData`,
`glNamedFramebufferDrawBuffer`, `glNamedFramebufferDrawBuffers`, `glNamedFramebufferParameteri`,
`glNamedFramebufferReadBuffer`, `glNamedFramebufferRenderbuffer`, `glNamedFramebufferTexture`,
`glNamedFramebufferTextureLayer`, `glNamedRenderbufferStorage`,
`glNamedRenderbufferStorageMultisample`, `glReadnPixels`, `glTextureBarrier`, `glTextureBuffer`,
`glTextureBufferRange`, `glTextureParameterIiv`, `glTextureParameterIuiv`,
`glTextureParameterf`, `glTextureParameterfv`, `glTextureParameteri`, `glTextureParameteriv`,
`glTextureStorage1D`, `glTextureStorage2D`, `glTextureStorage2DMultisample`,
`glTextureStorage3D`, `glTextureStorage3DMultisample`, `glTextureSubImage1D`,
`glTextureSubImage2D`, `glTextureSubImage3D`, `glTransformFeedbackBufferBase`,
`glTransformFeedbackBufferRange`, `glUnmapNamedBuffer`, `glVertexArrayAttribBinding`,
`glVertexArrayAttribFormat`, `glVertexArrayAttribIFormat`, `glVertexArrayAttribLFormat`,
`glVertexArrayBindingDivisor`, `glVertexArrayElementBuffer`, `glVertexArrayVertexBuffer`,
`glVertexArrayVertexBuffers`

</details>

<details>
<summary>OpenGL 4.6 (4)</summary>

`glMultiDrawArraysIndirectCount`, `glMultiDrawElementsIndirectCount`, `glPolygonOffsetClamp`,
`glSpecializeShader`

</details>

### GLU

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Utility library** | No bundled glu32.dll. Missing tessellation, camera and matrix helpers, project and unproject, quadrics, NURBS, image scaling, mip utilities and string helpers. GLU is a separate dependency. | [exports.json](../../user/runtime/exports.json) |

<details>
<summary>Missing GLU imports (52)</summary>

`gluBeginCurve`, `gluBeginPolygon`, `gluBeginSurface`, `gluBeginTrim`, `gluBuild1DMipmaps`,
`gluBuild2DMipmaps`, `gluCylinder`, `gluDeleteNurbsRenderer`, `gluDeleteQuadric`,
`gluDeleteTess`, `gluDisk`, `gluEndCurve`, `gluEndPolygon`, `gluEndSurface`, `gluEndTrim`,
`gluErrorString`, `gluErrorUnicodeStringEXT`, `gluGetNurbsProperty`, `gluGetString`,
`gluGetTessProperty`, `gluLoadSamplingMatrices`, `gluLookAt`, `gluNewNurbsRenderer`,
`gluNewQuadric`, `gluNewTess`, `gluNextContour`, `gluNurbsCallback`, `gluNurbsCurve`,
`gluNurbsProperty`, `gluNurbsSurface`, `gluOrtho2D`, `gluPartialDisk`, `gluPerspective`,
`gluPickMatrix`, `gluProject`, `gluPwlCurve`, `gluQuadricCallback`, `gluQuadricDrawStyle`,
`gluQuadricNormals`, `gluQuadricOrientation`, `gluQuadricTexture`, `gluScaleImage`, `gluSphere`,
`gluTessBeginContour`, `gluTessBeginPolygon`, `gluTessCallback`, `gluTessEndContour`,
`gluTessEndPolygon`, `gluTessNormal`, `gluTessProperty`, `gluTessVertex`, `gluUnProject`

</details>

### EGL

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **EGL and OpenGL ES** | No bundled EGL or GLES implementation. The optional ES and EGL sections cover registry names separately. Applications can ship translation libraries. Their platform, Direct3D, driver and window-system requirements need independent testing. | [exports.json](../../user/runtime/exports.json) |

### Backends

| Area | Remaining work | Evidence |
| --- | --- | --- |
| **Hardware and driver coverage** | Private Gen6 and VirGL acceleration can handle selected draws, copies and compute work. Other operations run in software or fail. No general Windows vendor UMD/ICD loading, WDDM driver stack, universal GPU execution guarantee or accelerated path for arbitrary shaders. | [GRAPHICS.md](../../docs/GRAPHICS.md) |
| **Conformance and failure coverage** | Check errors, out parameters, refcounts, object identity, context switching, destruction, map hazards, aliasing, device loss, reset, resize, presentation and precision. Separate CPU fallback, VirGL and Intel readback. Successful samples or a returned version are insufficient conformance evidence. | [GRAPHICS.md](../../docs/GRAPHICS.md#release-criteria) |

## Verification backlog

1. Probe import resolution and creation on AMD64 and I386. Compare HRESULTs,
   feature selection, output initialization and interface identity on failure.
2. Run an API-by-format matrix for creation, views, copy, readback, depth,
   blending, filtering, sRGB and compressed subresources. Compare capability
   queries against operations that actually succeed.
3. Exercise positive and negative shader cases, state getters, invalid state,
   query overlap, mappings, deletion while bound and context migration.
4. Compare offscreen results, presented frames, resize, occlusion and device loss
   under software, VirGL and Intel. Record hardware submission and readback
   separately from fallback. Check Chrome with independent graphics diagnostics.

Existing probes include [D3D9](../../scripts/verify_d3d9.py),
[D3D11](../../scripts/verify_d3d11.py), [DXGI](../../scripts/verify_dxgi.py)
and [GL](../../scripts/verify_gl.py). See [graphics test evidence](d3d11.md),
[OpenGL comparisons](ioquake3.md), [hardware profiles](../HARDWARE.md)
and [provider contracts](../../user/CONTRACTS.md#graphics-kernel-and-gdi32-thunks).
No new guest, driver conformance or Windows behavioral run was performed for this inventory.

## Scope and sources

The snapshot uses Windows SDK 10.0.26100.0 headers and x64 import libraries,
the [Direct3D feature tables](https://learn.microsoft.com/en-us/windows/win32/direct3d11/overviews-direct3d-11-devices-downlevel-intro),
the [D3D12 reference](https://learn.microsoft.com/en-us/windows/win32/direct3d12/direct3d-12-reference)
and [WGL lookup contract](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-wglgetprocaddress).
The import-library view includes auxiliary symbols. It does not represent every historical
DLL, ordinal, SDK redistributable or application-supplied library.

<details>
<summary>Interface headers reviewed (41)</summary>

`d3d.h`, `d3d10.h`, `d3d10_1.h`, `d3d10_1shader.h`, `d3d10effect.h`, `d3d10misc.h`,
`d3d10sdklayers.h`, `d3d10shader.h`, `d3d11.h`, `d3d11_1.h`, `d3d11_2.h`, `d3d11_3.h`,
`d3d11_4.h`, `d3d11on12.h`, `d3d11sdklayers.h`, `d3d11shader.h`, `d3d11shadertracing.h`,
`d3d12.h`, `d3d12compatibility.h`, `d3d12sdklayers.h`, `d3d12shader.h`, `d3d12video.h`,
`d3d8.h`, `d3d9.h`, `d3d9on12.h`, `d3dcommon.h`, `d3dcompiler.h`, `d3dcsx.h`, `d3drm.h`,
`d3drmobj.h`, `d3dshadercacheregistration.h`, `ddraw.h`, `dxcapi.h`, `dxcore_interface.h`,
`dxgi.h`, `dxgi1_2.h`, `dxgi1_3.h`, `dxgi1_4.h`, `dxgi1_5.h`, `dxgi1_6.h`, `dxgidebug.h`

</details>

Registry and declaration sources for the name comparisons include

- [OpenGL and WGL XML](https://github.com/KhronosGroup/OpenGL-Registry/tree/main/xml)
  and [EGL XML](https://github.com/KhronosGroup/EGL-Registry/blob/main/api/egl.xml),
  copyright 2013–2026 The Khronos Group Inc., Apache-2.0. The optional ES and EGL
  checks are separate from desktop GL.
- [Core header](https://github.com/KhronosGroup/OpenGL-Registry/blob/main/api/GL/glcorearb.h),
  copyright 2013–2026 The Khronos Group Inc., MIT. See also
  [OpenGL 3.0](https://registry.khronos.org/OpenGL/specs/gl/glspec30.pdf) and
  [GLSL 1.40](https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.1.40.pdf).
- [DXBC token definitions](https://github.com/microsoft/DirectX-Headers/blob/main/include/directx/D3D12TokenizedProgramFormat.hpp),
  copyright Microsoft Corporation, MIT.
- Supplementary MinGW-w64 interface declarations from
  [d3d8.h](https://github.com/mingw-w64/mingw-w64/blob/master/mingw-w64-headers/include/d3d8.h),
  [d3d8types.h](https://github.com/mingw-w64/mingw-w64/blob/master/mingw-w64-headers/include/d3d8types.h),
  [d3d8caps.h](https://github.com/mingw-w64/mingw-w64/blob/master/mingw-w64-headers/include/d3d8caps.h),
  [d3drm.h](https://github.com/mingw-w64/mingw-w64/blob/master/mingw-w64-headers/include/d3drm.h)
  and [d3drmobj.h](https://github.com/mingw-w64/mingw-w64/blob/master/mingw-w64-headers/include/d3drmobj.h),
  LGPL-2.1-or-later, Jason Edmeades, Peter Berg Larsen, Vijay Kiran Kamuju and Christian Costa.
  These provide historical names outside the installed SDK. No implementation was imported.

No finite list of names establishes correctness for every parameter, state, shader,
device or program. Third-party D3DX versions, driver-private protocols, non-Windows
window systems, newer SDK additions and all possible behavioral differences are
outside the enumerated scope.
