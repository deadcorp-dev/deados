# Graphics compatibility name index

This appendix accompanies the [compatibility audit](graphics-compatibility.md)
at **7574cd5**. See its [scope and sources](graphics-compatibility.md#scope-and-sources)
for the Windows SDK version, historical supplements, registry references and credits.
For failures on existing interfaces and missing versioned desktop GL commands see
the [Direct3D tables](graphics-compatibility.md#direct3d-and-related-interfaces)
and [desktop GL lists](graphics-compatibility.md#missing-commands-by-first-desktop-version).

- [Missing DLL imports](#missing-dll-imports)
- [Methods on absent interfaces](#methods-on-absent-interfaces)
- [OpenGL extensions](#opengl-extensions)
- [WGL extensions](#wgl-extensions)

## Missing DLL imports

The SDK import libraries can include auxiliary and internal symbols.
The D3D8 and retained-mode entries cover the historical factories only.
The same function can occur in more than one DLL. The OpenGL import list
includes the legacy GL and WGL names already covered by the main audit.

<details>
<summary>d3d10.dll (27)</summary>

`D3D10CompileEffectFromMemory`, `D3D10CompileShader`, `D3D10CreateBlob`,
`D3D10CreateEffectFromMemory`, `D3D10CreateEffectPoolFromMemory`, `D3D10CreateStateBlock`,
`D3D10DisassembleEffect`, `D3D10DisassembleShader`, `D3D10GetGeometryShaderProfile`,
`D3D10GetInputAndOutputSignatureBlob`, `D3D10GetInputSignatureBlob`,
`D3D10GetOutputSignatureBlob`, `D3D10GetPixelShaderProfile`, `D3D10GetShaderDebugInfo`,
`D3D10GetVersion`, `D3D10GetVertexShaderProfile`, `D3D10PreprocessShader`,
`D3D10ReflectShader`, `D3D10RegisterLayers`, `D3D10StateBlockMaskDifference`,
`D3D10StateBlockMaskDisableAll`, `D3D10StateBlockMaskDisableCapture`,
`D3D10StateBlockMaskEnableAll`, `D3D10StateBlockMaskEnableCapture`,
`D3D10StateBlockMaskGetSetting`, `D3D10StateBlockMaskIntersect`, `D3D10StateBlockMaskUnion`

</details>

<details>
<summary>d3d10_1.dll (27)</summary>

`D3D10CompileEffectFromMemory`, `D3D10CompileShader`, `D3D10CreateBlob`,
`D3D10CreateEffectFromMemory`, `D3D10CreateEffectPoolFromMemory`, `D3D10CreateStateBlock`,
`D3D10DisassembleEffect`, `D3D10DisassembleShader`, `D3D10GetGeometryShaderProfile`,
`D3D10GetInputAndOutputSignatureBlob`, `D3D10GetInputSignatureBlob`,
`D3D10GetOutputSignatureBlob`, `D3D10GetPixelShaderProfile`, `D3D10GetShaderDebugInfo`,
`D3D10GetVersion`, `D3D10GetVertexShaderProfile`, `D3D10PreprocessShader`,
`D3D10ReflectShader`, `D3D10RegisterLayers`, `D3D10StateBlockMaskDifference`,
`D3D10StateBlockMaskDisableAll`, `D3D10StateBlockMaskDisableCapture`,
`D3D10StateBlockMaskEnableAll`, `D3D10StateBlockMaskEnableCapture`,
`D3D10StateBlockMaskGetSetting`, `D3D10StateBlockMaskIntersect`, `D3D10StateBlockMaskUnion`

</details>

<details>
<summary>d3d11.dll (7)</summary>

`CreateDirect3D11DeviceFromDXGIDevice`, `CreateDirect3D11SurfaceFromDXGISurface`,
`D3D11CoreCreateDevice`, `D3D11CoreCreateLayeredDevice`, `D3D11CoreGetLayeredDeviceSize`,
`D3D11CoreRegisterLayers`, `D3D11On12CreateDevice`

</details>

<details>
<summary>d3d12.dll (15)</summary>

`D3D12CoreCreateLayeredDevice`, `D3D12CoreGetLayeredDeviceSize`, `D3D12CoreRegisterLayers`,
`D3D12CreateDevice`, `D3D12CreateRootSignatureDeserializer`,
`D3D12CreateVersionedRootSignatureDeserializer`, `D3D12EnableExperimentalFeatures`,
`D3D12GetDebugInterface`, `D3D12GetInterface`, `D3D12PIXEventsReplaceBlock`,
`D3D12PIXGetThreadInfo`, `D3D12PIXNotifyWakeFromFenceSignal`, `D3D12PIXReportCounter`,
`D3D12SerializeRootSignature`, `D3D12SerializeVersionedRootSignature`

</details>

<details>
<summary>d3d8.dll (1)</summary>

`Direct3DCreate8`

</details>

<details>
<summary>d3d9.dll (14)</summary>

`?Direct3DShaderValidatorCreate9@@YAPEAUIDirect3DShaderValidator9@@XZ`,
`?PSGPError@@YAXPEAVD3DFE_PROCESSVERTICES@@W4PSGPERRORID@@I@Z`,
`?PSGPSampleTexture@@YAXPEAVD3DFE_PROCESSVERTICES@@IQEAY03MI1@Z`, `D3DPERF_BeginEvent`,
`D3DPERF_EndEvent`, `D3DPERF_GetStatus`, `D3DPERF_QueryRepeatFrame`, `D3DPERF_SetMarker`,
`D3DPERF_SetOptions`, `D3DPERF_SetRegion`, `DebugSetLevel`, `DebugSetMute`,
`Direct3DCreate9On12`, `Direct3DCreate9On12Ex`

</details>

<details>
<summary>d3dcompiler_47.dll (28)</summary>

`?DebugSetMute@@YAXH@Z`, `D3DCompile`, `D3DCompile2`, `D3DCompileFromFile`,
`D3DCompressShaders`, `D3DCreateBlob`, `D3DCreateFunctionLinkingGraph`, `D3DCreateLinker`,
`D3DDecompressShaders`, `D3DDisassemble`, `D3DDisassemble10Effect`, `D3DDisassemble11Trace`,
`D3DDisassembleRegion`, `D3DGetBlobPart`, `D3DGetDebugInfo`,
`D3DGetInputAndOutputSignatureBlob`, `D3DGetInputSignatureBlob`, `D3DGetOutputSignatureBlob`,
`D3DGetTraceInstructionOffsets`, `D3DLoadModule`, `D3DPreprocess`, `D3DReadFileToBlob`,
`D3DReflect`, `D3DReflectLibrary`, `D3DReturnFailure1`, `D3DSetBlobPart`, `D3DStripShader`,
`D3DWriteBlobToFile`

</details>

<details>
<summary>d3dcsx.dll (9)</summary>

`D3DX11CreateFFT`, `D3DX11CreateFFT1DComplex`, `D3DX11CreateFFT1DReal`,
`D3DX11CreateFFT2DComplex`, `D3DX11CreateFFT2DReal`, `D3DX11CreateFFT3DComplex`,
`D3DX11CreateFFT3DReal`, `D3DX11CreateScan`, `D3DX11CreateSegmentedScan`

</details>

<details>
<summary>d3drm.dll (1)</summary>

`Direct3DRMCreate`

</details>

<details>
<summary>ddraw.dll (12)</summary>

`DDGetAttachedSurfaceLcl`, `DDInternalLock`, `DDInternalUnlock`, `DSoundHelp`,
`DirectDrawCreateClipper`, `DirectDrawCreateEx`, `DirectDrawEnumerateA`,
`DirectDrawEnumerateExA`, `DirectDrawEnumerateExW`, `DirectDrawEnumerateW`,
`GetDDSurfaceLocal`, `GetSurfaceFromDC`

</details>

<details>
<summary>dxcompiler.dll (2)</summary>

`DxcCreateInstance`, `DxcCreateInstance2`

</details>

<details>
<summary>dxcore.dll (1)</summary>

`DXCoreCreateAdapterFactory`

</details>

<details>
<summary>dxgi.dll (14)</summary>

`?DXGIDumpJournal@@YAXP6AXPEBD@Z@Z`, `?PIXBeginCapture@@YAJIPEAX@Z`, `?PIXEndCapture@@YAJH@Z`,
`?PIXGetCaptureState@@YAIXZ`, `?UpdateHMDEmulationStatus@@YAJ_N@Z`, `CreateDXGIFactory2`,
`DXGID3D10CreateDevice`, `DXGID3D10CreateLayeredDevice`, `DXGID3D10GetLayeredDeviceSize`,
`DXGID3D10RegisterLayers`, `DXGIDeclareAdapterRemovalSupport`,
`DXGIDisableVBlankVirtualization`, `DXGIGetDebugInterface1`, `DXGIReportAdapterConfiguration`

</details>

<details>
<summary>glu32.dll (52)</summary>

`gluBeginCurve`, `gluBeginPolygon`, `gluBeginSurface`, `gluBeginTrim`, `gluBuild1DMipmaps`,
`gluBuild2DMipmaps`, `gluCylinder`, `gluDeleteNurbsRenderer`, `gluDeleteQuadric`,
`gluDeleteTess`, `gluDisk`, `gluEndCurve`, `gluEndPolygon`, `gluEndSurface`, `gluEndTrim`,
`gluErrorString`, `gluErrorUnicodeStringEXT`, `gluGetNurbsProperty`, `gluGetString`,
`gluGetTessProperty`, `gluLoadSamplingMatrices`, `gluLookAt`, `gluNewNurbsRenderer`,
`gluNewQuadric`, `gluNewTess`, `gluNextContour`, `gluNurbsCallback`, `gluNurbsCurve`,
`gluNurbsProperty`, `gluNurbsSurface`, `gluOrtho2D`, `gluPartialDisk`, `gluPerspective`,
`gluPickMatrix`, `gluProject`, `gluPwlCurve`, `gluQuadricCallback`, `gluQuadricDrawStyle`,
`gluQuadricNormals`, `gluQuadricOrientation`, `gluQuadricTexture`, `gluScaleImage`,
`gluSphere`, `gluTessBeginContour`, `gluTessBeginPolygon`, `gluTessCallback`,
`gluTessEndContour`, `gluTessEndPolygon`, `gluTessNormal`, `gluTessProperty`, `gluTessVertex`,
`gluUnProject`

</details>

<details>
<summary>opengl32.dll (260)</summary>

`GlmfBeginGlsBlock`, `GlmfCloseMetaFile`, `GlmfEndGlsBlock`, `GlmfEndPlayback`,
`GlmfInitPlayback`, `GlmfPlayGlsRecord`, `glAccum`, `glAreTexturesResident`, `glBitmap`,
`glCallLists`, `glClearAccum`, `glClearIndex`, `glColor3b`, `glColor3bv`, `glColor3d`,
`glColor3dv`, `glColor3fv`, `glColor3i`, `glColor3iv`, `glColor3s`, `glColor3sv`,
`glColor3ub`, `glColor3ubv`, `glColor3ui`, `glColor3uiv`, `glColor3us`, `glColor3usv`,
`glColor4b`, `glColor4bv`, `glColor4d`, `glColor4dv`, `glColor4fv`, `glColor4i`, `glColor4iv`,
`glColor4s`, `glColor4sv`, `glColor4ub`, `glColor4ui`, `glColor4uiv`, `glColor4us`,
`glColor4usv`, `glCopyPixels`, `glCopyTexImage1D`, `glCopyTexImage2D`, `glCopyTexSubImage1D`,
`glDebugEntry`, `glDrawPixels`, `glEdgeFlag`, `glEdgeFlagPointer`, `glEdgeFlagv`,
`glEvalCoord1d`, `glEvalCoord1dv`, `glEvalCoord1f`, `glEvalCoord1fv`, `glEvalCoord2d`,
`glEvalCoord2dv`, `glEvalCoord2f`, `glEvalCoord2fv`, `glEvalMesh1`, `glEvalMesh2`,
`glEvalPoint1`, `glEvalPoint2`, `glFeedbackBuffer`, `glFogiv`, `glGetClipPlane`,
`glGetDoublev`, `glGetLightfv`, `glGetLightiv`, `glGetMapdv`, `glGetMapfv`, `glGetMapiv`,
`glGetMaterialfv`, `glGetMaterialiv`, `glGetPixelMapfv`, `glGetPixelMapuiv`,
`glGetPixelMapusv`, `glGetPointerv`, `glGetPolygonStipple`, `glGetTexEnvfv`, `glGetTexEnviv`,
`glGetTexGendv`, `glGetTexGenfv`, `glGetTexGeniv`, `glGetTexImage`, `glHint`, `glIndexMask`,
`glIndexPointer`, `glIndexd`, `glIndexdv`, `glIndexf`, `glIndexfv`, `glIndexi`, `glIndexiv`,
`glIndexs`, `glIndexsv`, `glIndexub`, `glIndexubv`, `glInitNames`, `glInterleavedArrays`,
`glIsList`, `glLightModelf`, `glLightModeli`, `glLightModeliv`, `glLighti`, `glLightiv`,
`glLineStipple`, `glListBase`, `glLoadMatrixd`, `glLoadName`, `glLogicOp`, `glMap1d`,
`glMap1f`, `glMap2d`, `glMap2f`, `glMapGrid1d`, `glMapGrid1f`, `glMapGrid2d`, `glMapGrid2f`,
`glMaterialf`, `glMateriali`, `glMaterialiv`, `glMultMatrixd`, `glMultMatrixf`, `glNormal3b`,
`glNormal3bv`, `glNormal3d`, `glNormal3dv`, `glNormal3i`, `glNormal3iv`, `glNormal3s`,
`glNormal3sv`, `glPassThrough`, `glPixelMapfv`, `glPixelMapuiv`, `glPixelMapusv`,
`glPixelStoref`, `glPixelTransferf`, `glPixelTransferi`, `glPixelZoom`, `glPointSize`,
`glPolygonStipple`, `glPopAttrib`, `glPopClientAttrib`, `glPopName`, `glPrioritizeTextures`,
`glPushAttrib`, `glPushClientAttrib`, `glPushName`, `glRasterPos2d`, `glRasterPos2dv`,
`glRasterPos2f`, `glRasterPos2fv`, `glRasterPos2i`, `glRasterPos2iv`, `glRasterPos2s`,
`glRasterPos2sv`, `glRasterPos3d`, `glRasterPos3dv`, `glRasterPos3f`, `glRasterPos3fv`,
`glRasterPos3i`, `glRasterPos3iv`, `glRasterPos3s`, `glRasterPos3sv`, `glRasterPos4d`,
`glRasterPos4dv`, `glRasterPos4f`, `glRasterPos4fv`, `glRasterPos4i`, `glRasterPos4iv`,
`glRasterPos4s`, `glRasterPos4sv`, `glRectd`, `glRectdv`, `glRectf`, `glRectfv`, `glRecti`,
`glRectiv`, `glRects`, `glRectsv`, `glRenderMode`, `glRotated`, `glScaled`, `glScalef`,
`glSelectBuffer`, `glTexCoord1d`, `glTexCoord1dv`, `glTexCoord1f`, `glTexCoord1fv`,
`glTexCoord1i`, `glTexCoord1iv`, `glTexCoord1s`, `glTexCoord1sv`, `glTexCoord2d`,
`glTexCoord2dv`, `glTexCoord2i`, `glTexCoord2iv`, `glTexCoord2s`, `glTexCoord2sv`,
`glTexCoord3d`, `glTexCoord3dv`, `glTexCoord3i`, `glTexCoord3iv`, `glTexCoord3s`,
`glTexCoord3sv`, `glTexCoord4d`, `glTexCoord4dv`, `glTexCoord4i`, `glTexCoord4iv`,
`glTexCoord4s`, `glTexCoord4sv`, `glTexEnvfv`, `glTexEnviv`, `glTexGend`, `glTexGendv`,
`glTexGenf`, `glTexGenfv`, `glTexGeniv`, `glTexImage1D`, `glTexSubImage1D`, `glTranslated`,
`glVertex2d`, `glVertex2dv`, `glVertex2fv`, `glVertex2i`, `glVertex2iv`, `glVertex2s`,
`glVertex2sv`, `glVertex3d`, `glVertex3dv`, `glVertex3i`, `glVertex3iv`, `glVertex3s`,
`glVertex3sv`, `glVertex4d`, `glVertex4dv`, `glVertex4f`, `glVertex4fv`, `glVertex4i`,
`glVertex4iv`, `glVertex4s`, `glVertex4sv`, `wglChoosePixelFormat`, `wglCopyContext`,
`wglCreateLayerContext`, `wglDescribeLayerPlane`, `wglDescribePixelFormat`,
`wglGetDefaultProcAddress`, `wglGetLayerPaletteEntries`, `wglGetPixelFormat`,
`wglRealizeLayerPalette`, `wglSetLayerPaletteEntries`, `wglSetPixelFormat`, `wglShareLists`,
`wglSwapBuffers`, `wglSwapMultipleBuffers`, `wglUseFontBitmapsA`, `wglUseFontBitmapsW`,
`wglUseFontOutlinesA`, `wglUseFontOutlinesW`

</details>

## Methods on absent interfaces

Each entry includes the methods declared on that interface. Inherited methods
appear under the base interface. Interfaces that add no methods are covered
in the main audit. Methods on the same absent interface share a dependency
on the provider for that interface.

<details>
<summary>DirectDraw (244 methods)</summary>

| Interface | Methods |
| --- | --- |
| `IDirectDraw2` | `Compact`, `CreateClipper`, `CreatePalette`, `CreateSurface`, `DuplicateSurface`, `EnumDisplayModes`, `EnumSurfaces`, `FlipToGDISurface`, `GetCaps`, `GetDisplayMode`, `GetFourCCCodes`, `GetGDISurface`, `GetMonitorFrequency`, `GetScanLine`, `GetVerticalBlankStatus`, `Initialize`, `RestoreDisplayMode`, `SetCooperativeLevel`, `SetDisplayMode`, `WaitForVerticalBlank`, `GetAvailableVidMem` |
| `IDirectDraw4` | `Compact`, `CreateClipper`, `CreatePalette`, `CreateSurface`, `DuplicateSurface`, `EnumDisplayModes`, `EnumSurfaces`, `FlipToGDISurface`, `GetCaps`, `GetDisplayMode`, `GetFourCCCodes`, `GetGDISurface`, `GetMonitorFrequency`, `GetScanLine`, `GetVerticalBlankStatus`, `Initialize`, `RestoreDisplayMode`, `SetCooperativeLevel`, `SetDisplayMode`, `WaitForVerticalBlank`, `GetAvailableVidMem`, `GetSurfaceFromDC`, `RestoreAllSurfaces`, `TestCooperativeLevel`, `GetDeviceIdentifier` |
| `IDirectDraw7` | `Compact`, `CreateClipper`, `CreatePalette`, `CreateSurface`, `DuplicateSurface`, `EnumDisplayModes`, `EnumSurfaces`, `FlipToGDISurface`, `GetCaps`, `GetDisplayMode`, `GetFourCCCodes`, `GetGDISurface`, `GetMonitorFrequency`, `GetScanLine`, `GetVerticalBlankStatus`, `Initialize`, `RestoreDisplayMode`, `SetCooperativeLevel`, `SetDisplayMode`, `WaitForVerticalBlank`, `GetAvailableVidMem`, `GetSurfaceFromDC`, `RestoreAllSurfaces`, `TestCooperativeLevel`, `GetDeviceIdentifier`, `StartModeTest`, `EvaluateMode` |
| `IDirectDrawClipper` | `GetClipList`, `GetHWnd`, `Initialize`, `IsClipListChanged`, `SetClipList`, `SetHWnd` |
| `IDirectDrawColorControl` | `GetColorControls`, `SetColorControls` |
| `IDirectDrawGammaControl` | `GetGammaRamp`, `SetGammaRamp` |
| `IDirectDrawSurface2` | `AddAttachedSurface`, `AddOverlayDirtyRect`, `Blt`, `BltBatch`, `BltFast`, `DeleteAttachedSurface`, `EnumAttachedSurfaces`, `EnumOverlayZOrders`, `Flip`, `GetAttachedSurface`, `GetBltStatus`, `GetCaps`, `GetClipper`, `GetColorKey`, `GetDC`, `GetFlipStatus`, `GetOverlayPosition`, `GetPalette`, `GetPixelFormat`, `GetSurfaceDesc`, `Initialize`, `IsLost`, `Lock`, `ReleaseDC`, `Restore`, `SetClipper`, `SetColorKey`, `SetOverlayPosition`, `SetPalette`, `Unlock`, `UpdateOverlay`, `UpdateOverlayDisplay`, `UpdateOverlayZOrder`, `GetDDInterface`, `PageLock`, `PageUnlock` |
| `IDirectDrawSurface3` | `AddAttachedSurface`, `AddOverlayDirtyRect`, `Blt`, `BltBatch`, `BltFast`, `DeleteAttachedSurface`, `EnumAttachedSurfaces`, `EnumOverlayZOrders`, `Flip`, `GetAttachedSurface`, `GetBltStatus`, `GetCaps`, `GetClipper`, `GetColorKey`, `GetDC`, `GetFlipStatus`, `GetOverlayPosition`, `GetPalette`, `GetPixelFormat`, `GetSurfaceDesc`, `Initialize`, `IsLost`, `Lock`, `ReleaseDC`, `Restore`, `SetClipper`, `SetColorKey`, `SetOverlayPosition`, `SetPalette`, `Unlock`, `UpdateOverlay`, `UpdateOverlayDisplay`, `UpdateOverlayZOrder`, `GetDDInterface`, `PageLock`, `PageUnlock`, `SetSurfaceDesc` |
| `IDirectDrawSurface4` | `AddAttachedSurface`, `AddOverlayDirtyRect`, `Blt`, `BltBatch`, `BltFast`, `DeleteAttachedSurface`, `EnumAttachedSurfaces`, `EnumOverlayZOrders`, `Flip`, `GetAttachedSurface`, `GetBltStatus`, `GetCaps`, `GetClipper`, `GetColorKey`, `GetDC`, `GetFlipStatus`, `GetOverlayPosition`, `GetPalette`, `GetPixelFormat`, `GetSurfaceDesc`, `Initialize`, `IsLost`, `Lock`, `ReleaseDC`, `Restore`, `SetClipper`, `SetColorKey`, `SetOverlayPosition`, `SetPalette`, `Unlock`, `UpdateOverlay`, `UpdateOverlayDisplay`, `UpdateOverlayZOrder`, `GetDDInterface`, `PageLock`, `PageUnlock`, `SetSurfaceDesc`, `SetPrivateData`, `GetPrivateData`, `FreePrivateData`, `GetUniquenessValue`, `ChangeUniquenessValue` |
| `IDirectDrawSurface7` | `AddAttachedSurface`, `AddOverlayDirtyRect`, `Blt`, `BltBatch`, `BltFast`, `DeleteAttachedSurface`, `EnumAttachedSurfaces`, `EnumOverlayZOrders`, `Flip`, `GetAttachedSurface`, `GetBltStatus`, `GetCaps`, `GetClipper`, `GetColorKey`, `GetDC`, `GetFlipStatus`, `GetOverlayPosition`, `GetPalette`, `GetPixelFormat`, `GetSurfaceDesc`, `Initialize`, `IsLost`, `Lock`, `ReleaseDC`, `Restore`, `SetClipper`, `SetColorKey`, `SetOverlayPosition`, `SetPalette`, `Unlock`, `UpdateOverlay`, `UpdateOverlayDisplay`, `UpdateOverlayZOrder`, `GetDDInterface`, `PageLock`, `PageUnlock`, `SetSurfaceDesc`, `SetPrivateData`, `GetPrivateData`, `FreePrivateData`, `GetUniquenessValue`, `ChangeUniquenessValue`, `SetPriority`, `GetPriority`, `SetLOD`, `GetLOD` |

</details>

<details>
<summary>D3D 1–7 (219 methods)</summary>

| Interface | Methods |
| --- | --- |
| `IDirect3D` | `Initialize`, `EnumDevices`, `CreateLight`, `CreateMaterial`, `CreateViewport`, `FindDevice` |
| `IDirect3D2` | `EnumDevices`, `CreateLight`, `CreateMaterial`, `CreateViewport`, `FindDevice`, `CreateDevice` |
| `IDirect3D3` | `EnumDevices`, `CreateLight`, `CreateMaterial`, `CreateViewport`, `FindDevice`, `CreateDevice`, `CreateVertexBuffer`, `EnumZBufferFormats`, `EvictManagedTextures` |
| `IDirect3D7` | `EnumDevices`, `CreateDevice`, `CreateVertexBuffer`, `EnumZBufferFormats`, `EvictManagedTextures` |
| `IDirect3DDevice` | `Initialize`, `GetCaps`, `SwapTextureHandles`, `CreateExecuteBuffer`, `GetStats`, `Execute`, `AddViewport`, `DeleteViewport`, `NextViewport`, `Pick`, `GetPickRecords`, `EnumTextureFormats`, `CreateMatrix`, `SetMatrix`, `GetMatrix`, `DeleteMatrix`, `BeginScene`, `EndScene`, `GetDirect3D` |
| `IDirect3DDevice2` | `GetCaps`, `SwapTextureHandles`, `GetStats`, `AddViewport`, `DeleteViewport`, `NextViewport`, `EnumTextureFormats`, `BeginScene`, `EndScene`, `GetDirect3D`, `SetCurrentViewport`, `GetCurrentViewport`, `SetRenderTarget`, `GetRenderTarget`, `Begin`, `BeginIndexed`, `Vertex`, `Index`, `End`, `GetRenderState`, `SetRenderState`, `GetLightState`, `SetLightState`, `SetTransform`, `GetTransform`, `MultiplyTransform`, `DrawPrimitive`, `DrawIndexedPrimitive`, `SetClipStatus`, `GetClipStatus` |
| `IDirect3DDevice3` | `GetCaps`, `GetStats`, `AddViewport`, `DeleteViewport`, `NextViewport`, `EnumTextureFormats`, `BeginScene`, `EndScene`, `GetDirect3D`, `SetCurrentViewport`, `GetCurrentViewport`, `SetRenderTarget`, `GetRenderTarget`, `Begin`, `BeginIndexed`, `Vertex`, `Index`, `End`, `GetRenderState`, `SetRenderState`, `GetLightState`, `SetLightState`, `SetTransform`, `GetTransform`, `MultiplyTransform`, `DrawPrimitive`, `DrawIndexedPrimitive`, `SetClipStatus`, `GetClipStatus`, `DrawPrimitiveStrided`, `DrawIndexedPrimitiveStrided`, `DrawPrimitiveVB`, `DrawIndexedPrimitiveVB`, `ComputeSphereVisibility`, `GetTexture`, `SetTexture`, `GetTextureStageState`, `SetTextureStageState`, `ValidateDevice` |
| `IDirect3DDevice7` | `GetCaps`, `EnumTextureFormats`, `BeginScene`, `EndScene`, `GetDirect3D`, `SetRenderTarget`, `GetRenderTarget`, `Clear`, `SetTransform`, `GetTransform`, `SetViewport`, `MultiplyTransform`, `GetViewport`, `SetMaterial`, `GetMaterial`, `SetLight`, `GetLight`, `SetRenderState`, `GetRenderState`, `BeginStateBlock`, `EndStateBlock`, `PreLoad`, `DrawPrimitive`, `DrawIndexedPrimitive`, `SetClipStatus`, `GetClipStatus`, `DrawPrimitiveStrided`, `DrawIndexedPrimitiveStrided`, `DrawPrimitiveVB`, `DrawIndexedPrimitiveVB`, `ComputeSphereVisibility`, `GetTexture`, `SetTexture`, `GetTextureStageState`, `SetTextureStageState`, `ValidateDevice`, `ApplyStateBlock`, `CaptureStateBlock`, `DeleteStateBlock`, `CreateStateBlock`, `Load`, `LightEnable`, `GetLightEnable`, `SetClipPlane`, `GetClipPlane`, `GetInfo` |
| `IDirect3DExecuteBuffer` | `Initialize`, `Lock`, `Unlock`, `SetExecuteData`, `GetExecuteData`, `Validate`, `Optimize` |
| `IDirect3DLight` | `Initialize`, `SetLight`, `GetLight` |
| `IDirect3DMaterial` | `Initialize`, `SetMaterial`, `GetMaterial`, `GetHandle`, `Reserve`, `Unreserve` |
| `IDirect3DMaterial2` | `SetMaterial`, `GetMaterial`, `GetHandle` |
| `IDirect3DMaterial3` | `SetMaterial`, `GetMaterial`, `GetHandle` |
| `IDirect3DTexture` | `Initialize`, `GetHandle`, `PaletteChanged`, `Load`, `Unload` |
| `IDirect3DTexture2` | `GetHandle`, `PaletteChanged`, `Load` |
| `IDirect3DVertexBuffer` | `Lock`, `Unlock`, `ProcessVertices`, `GetVertexBufferDesc`, `Optimize` |
| `IDirect3DVertexBuffer7` | `Lock`, `Unlock`, `ProcessVertices`, `GetVertexBufferDesc`, `Optimize`, `ProcessVerticesStrided` |
| `IDirect3DViewport` | `Initialize`, `GetViewport`, `SetViewport`, `TransformVertices`, `LightElements`, `SetBackground`, `GetBackground`, `SetBackgroundDepth`, `GetBackgroundDepth`, `Clear`, `AddLight`, `DeleteLight`, `NextLight` |
| `IDirect3DViewport2` | `GetViewport2`, `SetViewport2` |
| `IDirect3DViewport3` | `SetBackgroundDepth2`, `GetBackgroundDepth2`, `Clear2` |

</details>

<details>
<summary>D3D retained mode (713 methods)</summary>

| Interface | Methods |
| --- | --- |
| `IDirect3DRM` | `CreateObject`, `CreateFrame`, `CreateMesh`, `CreateMeshBuilder`, `CreateFace`, `CreateAnimation`, `CreateAnimationSet`, `CreateTexture`, `CreateLight`, `CreateLightRGB`, `CreateMaterial`, `CreateDevice`, `CreateDeviceFromSurface`, `CreateDeviceFromD3D`, `CreateDeviceFromClipper`, `CreateTextureFromSurface`, `CreateShadow`, `CreateViewport`, `CreateWrap`, `CreateUserVisual`, `LoadTexture`, `LoadTextureFromResource`, `SetSearchPath`, `AddSearchPath`, `GetSearchPath`, `SetDefaultTextureColors`, `SetDefaultTextureShades`, `GetDevices`, `GetNamedObject`, `EnumerateObjects`, `Load`, `Tick` |
| `IDirect3DRM2` | `CreateObject`, `CreateFrame`, `CreateMesh`, `CreateMeshBuilder`, `CreateFace`, `CreateAnimation`, `CreateAnimationSet`, `CreateTexture`, `CreateLight`, `CreateLightRGB`, `CreateMaterial`, `CreateDevice`, `CreateDeviceFromSurface`, `CreateDeviceFromD3D`, `CreateDeviceFromClipper`, `CreateTextureFromSurface`, `CreateShadow`, `CreateViewport`, `CreateWrap`, `CreateUserVisual`, `LoadTexture`, `LoadTextureFromResource`, `SetSearchPath`, `AddSearchPath`, `GetSearchPath`, `SetDefaultTextureColors`, `SetDefaultTextureShades`, `GetDevices`, `GetNamedObject`, `EnumerateObjects`, `Load`, `Tick`, `CreateProgressiveMesh` |
| `IDirect3DRM3` | `CreateObject`, `CreateFrame`, `CreateMesh`, `CreateMeshBuilder`, `CreateFace`, `CreateAnimation`, `CreateAnimationSet`, `CreateTexture`, `CreateLight`, `CreateLightRGB`, `CreateMaterial`, `CreateDevice`, `CreateDeviceFromSurface`, `CreateDeviceFromD3D`, `CreateDeviceFromClipper`, `CreateTextureFromSurface`, `CreateShadow`, `CreateViewport`, `CreateWrap`, `CreateUserVisual`, `LoadTexture`, `LoadTextureFromResource`, `SetSearchPath`, `AddSearchPath`, `GetSearchPath`, `SetDefaultTextureColors`, `SetDefaultTextureShades`, `GetDevices`, `GetNamedObject`, `EnumerateObjects`, `Load`, `Tick`, `CreateProgressiveMesh`, `RegisterClient`, `UnregisterClient`, `CreateClippedVisual`, `SetOptions`, `GetOptions` |
| `IDirect3DRMAnimation` | `SetOptions`, `AddRotateKey`, `AddPositionKey`, `AddScaleKey`, `DeleteKey`, `SetFrame`, `SetTime`, `GetOptions` |
| `IDirect3DRMAnimation2` | `SetOptions`, `AddRotateKey`, `AddPositionKey`, `AddScaleKey`, `DeleteKey`, `SetFrame`, `SetTime`, `GetOptions`, `GetFrame`, `DeleteKeyByID`, `AddKey`, `ModifyKey`, `GetKeys` |
| `IDirect3DRMAnimationArray` | `GetElement` |
| `IDirect3DRMAnimationSet` | `AddAnimation`, `Load`, `DeleteAnimation`, `SetTime` |
| `IDirect3DRMAnimationSet2` | `AddAnimation`, `Load`, `DeleteAnimation`, `SetTime`, `GetAnimations` |
| `IDirect3DRMArray` | `GetSize` |
| `IDirect3DRMClippedVisual` | `Init`, `AddPlane`, `DeletePlane`, `GetPlaneIDs`, `GetPlane`, `SetPlane` |
| `IDirect3DRMDevice` | `Init`, `InitFromD3D`, `InitFromClipper`, `Update`, `AddUpdateCallback`, `DeleteUpdateCallback`, `SetBufferCount`, `GetBufferCount`, `SetDither`, `SetShades`, `SetQuality`, `SetTextureQuality`, `GetViewports`, `GetDither`, `GetShades`, `GetHeight`, `GetWidth`, `GetTrianglesDrawn`, `GetWireframeOptions`, `GetQuality`, `GetColorModel`, `GetTextureQuality`, `GetDirect3DDevice` |
| `IDirect3DRMDevice2` | `InitFromD3D2`, `InitFromSurface`, `SetRenderMode`, `GetRenderMode`, `GetDirect3DDevice2` |
| `IDirect3DRMDevice3` | `Init`, `InitFromD3D`, `InitFromClipper`, `Update`, `AddUpdateCallback`, `DeleteUpdateCallback`, `SetBufferCount`, `GetBufferCount`, `SetDither`, `SetShades`, `SetQuality`, `SetTextureQuality`, `GetViewports`, `GetDither`, `GetShades`, `GetHeight`, `GetWidth`, `GetTrianglesDrawn`, `GetWireframeOptions`, `GetQuality`, `GetColorModel`, `GetTextureQuality`, `GetDirect3DDevice`, `InitFromD3D2`, `InitFromSurface`, `SetRenderMode`, `GetRenderMode`, `GetDirect3DDevice2`, `FindPreferredTextureFormat`, `RenderStateChange`, `LightStateChange`, `GetStateChangeOptions`, `SetStateChangeOptions` |
| `IDirect3DRMDeviceArray` | `GetElement` |
| `IDirect3DRMFace` | `AddVertex`, `AddVertexAndNormalIndexed`, `SetColorRGB`, `SetColor`, `SetTexture`, `SetTextureCoordinates`, `SetMaterial`, `SetTextureTopology`, `GetVertex`, `GetVertices`, `GetTextureCoordinates`, `GetTextureTopology`, `GetNormal`, `GetTexture`, `GetMaterial`, `GetVertexCount`, `GetVertexIndex`, `GetTextureCoordinateIndex`, `GetColor` |
| `IDirect3DRMFace2` | `AddVertex`, `AddVertexAndNormalIndexed`, `SetColorRGB`, `SetColor`, `SetTexture`, `SetTextureCoordinates`, `SetMaterial`, `SetTextureTopology`, `GetVertex`, `GetVertices`, `GetTextureCoordinates`, `GetTextureTopology`, `GetNormal`, `GetTexture`, `GetMaterial`, `GetVertexCount`, `GetVertexIndex`, `GetTextureCoordinateIndex`, `GetColor` |
| `IDirect3DRMFaceArray` | `GetElement` |
| `IDirect3DRMFrame` | `AddChild`, `AddLight`, `AddMoveCallback`, `AddTransform`, `AddTranslation`, `AddScale`, `AddRotation`, `AddVisual`, `GetChildren`, `GetColor`, `GetLights`, `GetMaterialMode`, `GetParent`, `GetPosition`, `GetRotation`, `GetScene`, `GetSortMode`, `GetTexture`, `GetTransform`, `GetVelocity`, `GetOrientation`, `GetVisuals`, `GetTextureTopology`, `InverseTransform`, `Load`, `LookAt`, `Move`, `DeleteChild`, `DeleteLight`, `DeleteMoveCallback`, `DeleteVisual`, `GetSceneBackground`, `GetSceneBackgroundDepth`, `GetSceneFogColor`, `GetSceneFogEnable`, `GetSceneFogMode`, `GetSceneFogParams`, `SetSceneBackground`, `SetSceneBackgroundRGB`, `SetSceneBackgroundDepth`, `SetSceneBackgroundImage`, `SetSceneFogEnable`, `SetSceneFogColor`, `SetSceneFogMode`, `SetSceneFogParams`, `SetColor`, `SetColorRGB`, `GetZbufferMode`, `SetMaterialMode`, `SetOrientation`, `SetPosition`, `SetRotation`, `SetSortMode`, `SetTexture`, `SetTextureTopology`, `SetVelocity`, `SetZbufferMode`, `Transform` |
| `IDirect3DRMFrame2` | `AddMoveCallback2`, `GetBox`, `GetBoxEnable`, `GetAxes`, `GetMaterial`, `GetInheritAxes`, `GetHierarchyBox`, `SetBox`, `SetBoxEnable`, `SetAxes`, `SetInheritAxes`, `SetMaterial`, `SetQuaternion`, `RayPick`, `Save` |
| `IDirect3DRMFrame3` | `AddChild`, `AddLight`, `AddMoveCallback`, `AddTransform`, `AddTranslation`, `AddScale`, `AddRotation`, `AddVisual`, `GetChildren`, `GetColor`, `GetLights`, `GetMaterialMode`, `GetParent`, `GetPosition`, `GetRotation`, `GetScene`, `GetSortMode`, `GetTexture`, `GetTransform`, `GetVelocity`, `GetOrientation`, `GetVisuals`, `InverseTransform`, `Load`, `LookAt`, `Move`, `DeleteChild`, `DeleteLight`, `DeleteMoveCallback`, `DeleteVisual`, `GetSceneBackground`, `GetSceneBackgroundDepth`, `GetSceneFogColor`, `GetSceneFogEnable`, `GetSceneFogMode`, `GetSceneFogParams`, `SetSceneBackground`, `SetSceneBackgroundRGB`, `SetSceneBackgroundDepth`, `SetSceneBackgroundImage`, `SetSceneFogEnable`, `SetSceneFogColor`, `SetSceneFogMode`, `SetSceneFogParams`, `SetColor`, `SetColorRGB`, `GetZbufferMode`, `SetMaterialMode`, `SetOrientation`, `SetPosition`, `SetRotation`, `SetSortMode`, `SetTexture`, `SetVelocity`, `SetZbufferMode`, `Transform`, `GetBox`, `GetBoxEnable`, `GetAxes`, `GetMaterial`, `GetInheritAxes`, `GetHierarchyBox`, `SetBox`, `SetBoxEnable`, `SetAxes`, `SetInheritAxes`, `SetMaterial`, `SetQuaternion`, `RayPick`, `Save`, `TransformVectors`, `InverseTransformVectors`, `SetTraversalOptions`, `GetTraversalOptions`, `SetSceneFogMethod`, `GetSceneFogMethod`, `SetMaterialOverride`, `GetMaterialOverride` |
| `IDirect3DRMFrameArray` | `GetElement` |
| `IDirect3DRMInterpolator` | `AttachObject`, `GetAttachedObjects`, `DetachObject`, `SetIndex`, `GetIndex`, `Interpolate` |
| `IDirect3DRMLight` | `SetType`, `SetColor`, `SetColorRGB`, `SetRange`, `SetUmbra`, `SetPenumbra`, `SetConstantAttenuation`, `SetLinearAttenuation`, `SetQuadraticAttenuation`, `GetRange`, `GetUmbra`, `GetPenumbra`, `GetConstantAttenuation`, `GetLinearAttenuation`, `GetQuadraticAttenuation`, `GetColor`, `GetType`, `SetEnableFrame`, `GetEnableFrame` |
| `IDirect3DRMLightArray` | `GetElement` |
| `IDirect3DRMMaterial` | `SetPower`, `SetSpecular`, `SetEmissive`, `GetPower`, `GetSpecular`, `GetEmissive` |
| `IDirect3DRMMaterial2` | `SetPower`, `SetSpecular`, `SetEmissive`, `GetPower`, `GetSpecular`, `GetEmissive`, `GetAmbient`, `SetAmbient` |
| `IDirect3DRMMesh` | `Scale`, `Translate`, `GetBox`, `AddGroup`, `SetVertices`, `SetGroupColor`, `SetGroupColorRGB`, `SetGroupMapping`, `SetGroupQuality`, `SetGroupMaterial`, `SetGroupTexture`, `GetGroupCount`, `GetGroup`, `GetVertices`, `GetGroupColor`, `GetGroupMapping`, `GetGroupQuality`, `GetGroupMaterial`, `GetGroupTexture` |
| `IDirect3DRMMeshBuilder` | `Load`, `Save`, `Scale`, `Translate`, `SetColorSource`, `GetBox`, `GenerateNormals`, `GetColorSource`, `AddMesh`, `AddMeshBuilder`, `AddFrame`, `AddFace`, `AddFaces`, `ReserveSpace`, `SetColorRGB`, `SetColor`, `SetTexture`, `SetMaterial`, `SetTextureTopology`, `SetQuality`, `SetPerspective`, `SetVertex`, `SetNormal`, `SetTextureCoordinates`, `SetVertexColor`, `SetVertexColorRGB`, `GetFaces`, `GetVertices`, `GetTextureCoordinates`, `AddVertex`, `AddNormal`, `CreateFace`, `GetQuality`, `GetPerspective`, `GetFaceCount`, `GetVertexCount`, `GetVertexColor`, `CreateMesh` |
| `IDirect3DRMMeshBuilder2` | `GenerateNormals2`, `GetFace` |
| `IDirect3DRMMeshBuilder3` | `Load`, `Save`, `Scale`, `Translate`, `SetColorSource`, `GetBox`, `GenerateNormals`, `GetColorSource`, `AddMesh`, `AddMeshBuilder`, `AddFrame`, `AddFace`, `AddFaces`, `ReserveSpace`, `SetColorRGB`, `SetColor`, `SetTexture`, `SetMaterial`, `SetTextureTopology`, `SetQuality`, `SetPerspective`, `SetVertex`, `SetNormal`, `SetTextureCoordinates`, `SetVertexColor`, `SetVertexColorRGB`, `GetFaces`, `GetGeometry`, `GetTextureCoordinates`, `AddVertex`, `AddNormal`, `CreateFace`, `GetQuality`, `GetPerspective`, `GetFaceCount`, `GetVertexCount`, `GetVertexColor`, `CreateMesh`, `GetFace`, `GetVertex`, `GetNormal`, `DeleteVertices`, `DeleteNormals`, `DeleteFace`, `Empty`, `Optimize`, `AddFacesIndexed`, `CreateSubMesh`, `GetParentMesh`, `GetSubMeshes`, `DeleteSubMesh`, `Enable`, `GetEnable`, `AddTriangles`, `SetVertices`, `GetVertices`, `SetNormals`, `GetNormals`, `GetNormalCount` |
| `IDirect3DRMObject` | `Clone`, `AddDestroyCallback`, `DeleteDestroyCallback`, `SetAppData`, `GetAppData`, `SetName`, `GetName`, `GetClassName` |
| `IDirect3DRMObject2` | `AddDestroyCallback`, `Clone`, `DeleteDestroyCallback`, `GetClientData`, `GetDirect3DRM`, `GetName`, `SetClientData`, `SetName`, `GetAge` |
| `IDirect3DRMObjectArray` | `GetElement` |
| `IDirect3DRMPicked2Array` | `GetPick` |
| `IDirect3DRMPickedArray` | `GetPick` |
| `IDirect3DRMProgressiveMesh` | `Load`, `GetLoadStatus`, `SetMinRenderDetail`, `Abort`, `GetFaceDetail`, `GetVertexDetail`, `SetFaceDetail`, `SetVertexDetail`, `GetFaceDetailRange`, `GetVertexDetailRange`, `GetDetail`, `SetDetail`, `RegisterEvents`, `CreateMesh`, `Duplicate`, `GetBox`, `SetQuality`, `GetQuality` |
| `IDirect3DRMShadow` | `Init` |
| `IDirect3DRMShadow2` | `Init`, `GetVisual`, `SetVisual`, `GetLight`, `SetLight`, `GetPlane`, `SetPlane`, `GetOptions`, `SetOptions` |
| `IDirect3DRMTexture` | `InitFromFile`, `InitFromSurface`, `InitFromResource`, `Changed`, `SetColors`, `SetShades`, `SetDecalSize`, `SetDecalOrigin`, `SetDecalScale`, `SetDecalTransparency`, `SetDecalTransparentColor`, `GetDecalSize`, `GetDecalOrigin`, `GetImage`, `GetShades`, `GetColors`, `GetDecalScale`, `GetDecalTransparency`, `GetDecalTransparentColor` |
| `IDirect3DRMTexture2` | `InitFromImage`, `InitFromResource2`, `GenerateMIPMap` |
| `IDirect3DRMTexture3` | `InitFromFile`, `InitFromSurface`, `InitFromResource`, `Changed`, `SetColors`, `SetShades`, `SetDecalSize`, `SetDecalOrigin`, `SetDecalScale`, `SetDecalTransparency`, `SetDecalTransparentColor`, `GetDecalSize`, `GetDecalOrigin`, `GetImage`, `GetShades`, `GetColors`, `GetDecalScale`, `GetDecalTransparency`, `GetDecalTransparentColor`, `InitFromImage`, `InitFromResource2`, `GenerateMIPMap`, `GetSurface`, `SetCacheOptions`, `GetCacheOptions`, `SetDownsampleCallback`, `SetValidationCallback` |
| `IDirect3DRMUserVisual` | `Init` |
| `IDirect3DRMViewport` | `Init`, `Clear`, `Render`, `SetFront`, `SetBack`, `SetField`, `SetUniformScaling`, `SetCamera`, `SetProjection`, `Transform`, `InverseTransform`, `Configure`, `ForceUpdate`, `SetPlane`, `GetCamera`, `GetDevice`, `GetPlane`, `Pick`, `GetUniformScaling`, `GetX`, `GetY`, `GetWidth`, `GetHeight`, `GetField`, `GetBack`, `GetFront`, `GetProjection`, `GetDirect3DViewport` |
| `IDirect3DRMViewport2` | `Init`, `Clear`, `Render`, `SetFront`, `SetBack`, `SetField`, `SetUniformScaling`, `SetCamera`, `SetProjection`, `Transform`, `InverseTransform`, `Configure`, `ForceUpdate`, `SetPlane`, `GetCamera`, `GetDevice`, `GetPlane`, `Pick`, `GetUniformScaling`, `GetX`, `GetY`, `GetWidth`, `GetHeight`, `GetField`, `GetBack`, `GetFront`, `GetProjection`, `GetDirect3DViewport`, `TransformVectors`, `InverseTransformVectors` |
| `IDirect3DRMViewportArray` | `GetElement` |
| `IDirect3DRMVisualArray` | `GetElement` |
| `IDirect3DRMWrap` | `Init`, `Apply`, `ApplyRelative` |

</details>

<details>
<summary>D3D 8 (157 methods)</summary>

| Interface | Methods |
| --- | --- |
| `IDirect3D8` | `RegisterSoftwareDevice`, `GetAdapterCount`, `GetAdapterIdentifier`, `GetAdapterModeCount`, `EnumAdapterModes`, `GetAdapterDisplayMode`, `CheckDeviceType`, `CheckDeviceFormat`, `CheckDeviceMultiSampleType`, `CheckDepthStencilMatch`, `GetDeviceCaps`, `GetAdapterMonitor`, `CreateDevice` |
| `IDirect3DBaseTexture8` | `SetLOD`, `GetLOD`, `GetLevelCount` |
| `IDirect3DCubeTexture8` | `GetLevelDesc`, `GetCubeMapSurface`, `LockRect`, `UnlockRect`, `AddDirtyRect` |
| `IDirect3DDevice8` | `TestCooperativeLevel`, `GetAvailableTextureMem`, `ResourceManagerDiscardBytes`, `GetDirect3D`, `GetDeviceCaps`, `GetDisplayMode`, `GetCreationParameters`, `SetCursorProperties`, `SetCursorPosition`, `ShowCursor`, `CreateAdditionalSwapChain`, `Reset`, `Present`, `GetBackBuffer`, `GetRasterStatus`, `SetGammaRamp`, `GetGammaRamp`, `CreateTexture`, `CreateVolumeTexture`, `CreateCubeTexture`, `CreateVertexBuffer`, `CreateIndexBuffer`, `CreateRenderTarget`, `CreateDepthStencilSurface`, `CreateImageSurface`, `CopyRects`, `UpdateTexture`, `GetFrontBuffer`, `SetRenderTarget`, `GetRenderTarget`, `GetDepthStencilSurface`, `BeginScene`, `EndScene`, `Clear`, `SetTransform`, `GetTransform`, `MultiplyTransform`, `SetViewport`, `GetViewport`, `SetMaterial`, `GetMaterial`, `SetLight`, `GetLight`, `LightEnable`, `GetLightEnable`, `SetClipPlane`, `GetClipPlane`, `SetRenderState`, `GetRenderState`, `BeginStateBlock`, `EndStateBlock`, `ApplyStateBlock`, `CaptureStateBlock`, `DeleteStateBlock`, `CreateStateBlock`, `SetClipStatus`, `GetClipStatus`, `GetTexture`, `SetTexture`, `GetTextureStageState`, `SetTextureStageState`, `ValidateDevice`, `GetInfo`, `SetPaletteEntries`, `GetPaletteEntries`, `SetCurrentTexturePalette`, `GetCurrentTexturePalette`, `DrawPrimitive`, `DrawIndexedPrimitive`, `DrawPrimitiveUP`, `DrawIndexedPrimitiveUP`, `ProcessVertices`, `CreateVertexShader`, `SetVertexShader`, `GetVertexShader`, `DeleteVertexShader`, `SetVertexShaderConstant`, `GetVertexShaderConstant`, `GetVertexShaderDeclaration`, `GetVertexShaderFunction`, `SetStreamSource`, `GetStreamSource`, `SetIndices`, `GetIndices`, `CreatePixelShader`, `SetPixelShader`, `GetPixelShader`, `DeletePixelShader`, `SetPixelShaderConstant`, `GetPixelShaderConstant`, `GetPixelShaderFunction`, `DrawRectPatch`, `DrawTriPatch`, `DeletePatch` |
| `IDirect3DIndexBuffer8` | `Lock`, `Unlock`, `GetDesc` |
| `IDirect3DResource8` | `GetDevice`, `SetPrivateData`, `GetPrivateData`, `FreePrivateData`, `SetPriority`, `GetPriority`, `PreLoad`, `GetType` |
| `IDirect3DSurface8` | `GetDevice`, `SetPrivateData`, `GetPrivateData`, `FreePrivateData`, `GetContainer`, `GetDesc`, `LockRect`, `UnlockRect` |
| `IDirect3DSwapChain8` | `Present`, `GetBackBuffer` |
| `IDirect3DTexture8` | `GetLevelDesc`, `GetSurfaceLevel`, `LockRect`, `UnlockRect`, `AddDirtyRect` |
| `IDirect3DVertexBuffer8` | `Lock`, `Unlock`, `GetDesc` |
| `IDirect3DVolume8` | `GetDevice`, `SetPrivateData`, `GetPrivateData`, `FreePrivateData`, `GetContainer`, `GetDesc`, `LockBox`, `UnlockBox` |
| `IDirect3DVolumeTexture8` | `GetLevelDesc`, `GetVolumeLevel`, `LockBox`, `UnlockBox`, `AddDirtyBox` |

</details>

<details>
<summary>D3D 9 (65 methods)</summary>

| Interface | Methods |
| --- | --- |
| `IDirect3D9Ex` | `GetAdapterModeCountEx`, `EnumAdapterModesEx`, `GetAdapterDisplayModeEx`, `CreateDeviceEx`, `GetAdapterLUID` |
| `IDirect3D9ExOverlayExtension` | `CheckDeviceOverlayType` |
| `IDirect3DAuthenticatedChannel9` | `GetCertificateSize`, `GetCertificate`, `NegotiateKeyExchange`, `Query`, `Configure` |
| `IDirect3DCryptoSession9` | `GetCertificateSize`, `GetCertificate`, `NegotiateKeyExchange`, `EncryptionBlt`, `DecryptionBlt`, `GetSurfacePitch`, `StartSessionKeyRefresh`, `FinishSessionKeyRefresh`, `GetEncryptionBltKey` |
| `IDirect3DCubeTexture9` | `GetLevelDesc`, `GetCubeMapSurface`, `LockRect`, `UnlockRect`, `AddDirtyRect` |
| `IDirect3DDevice9Ex` | `SetConvolutionMonoKernel`, `ComposeRects`, `PresentEx`, `GetGPUThreadPriority`, `SetGPUThreadPriority`, `WaitForVBlank`, `CheckResourceResidency`, `SetMaximumFrameLatency`, `GetMaximumFrameLatency`, `CheckDeviceState`, `CreateRenderTargetEx`, `CreateOffscreenPlainSurfaceEx`, `CreateDepthStencilSurfaceEx`, `ResetEx`, `GetDisplayModeEx` |
| `IDirect3DDevice9On12` | `GetD3D12Device`, `UnwrapUnderlyingResource`, `ReturnUnderlyingResource` |
| `IDirect3DDevice9Video` | `GetContentProtectionCaps`, `CreateAuthenticatedChannel`, `CreateCryptoSession` |
| `IDirect3DStateBlock9` | `GetDevice`, `Capture`, `Apply` |
| `IDirect3DSwapChain9Ex` | `GetLastPresentCount`, `GetPresentStats`, `GetDisplayModeEx` |
| `IDirect3DVolume9` | `GetDevice`, `SetPrivateData`, `GetPrivateData`, `FreePrivateData`, `GetContainer`, `GetDesc`, `LockBox`, `UnlockBox` |
| `IDirect3DVolumeTexture9` | `GetLevelDesc`, `GetVolumeLevel`, `LockBox`, `UnlockBox`, `AddDirtyBox` |

</details>

<details>
<summary>D3D 10 (216 methods)</summary>

| Interface | Methods |
| --- | --- |
| `ID3D10Counter` | `GetDesc` |
| `ID3D10Debug` | `SetFeatureMask`, `GetFeatureMask`, `SetPresentPerRenderOpDelay`, `GetPresentPerRenderOpDelay`, `SetSwapChain`, `GetSwapChain`, `Validate` |
| `ID3D10Effect` | `IsValid`, `IsPool`, `GetDevice`, `GetDesc`, `GetConstantBufferByIndex`, `GetConstantBufferByName`, `GetVariableByIndex`, `GetVariableByName`, `GetVariableBySemantic`, `GetTechniqueByIndex`, `GetTechniqueByName`, `Optimize`, `IsOptimized` |
| `ID3D10EffectBlendVariable` | `GetBlendState`, `GetBackingStore` |
| `ID3D10EffectConstantBuffer` | `SetConstantBuffer`, `GetConstantBuffer`, `SetTextureBuffer`, `GetTextureBuffer` |
| `ID3D10EffectDepthStencilVariable` | `GetDepthStencilState`, `GetBackingStore` |
| `ID3D10EffectDepthStencilViewVariable` | `SetDepthStencil`, `GetDepthStencil`, `SetDepthStencilArray`, `GetDepthStencilArray` |
| `ID3D10EffectMatrixVariable` | `SetMatrix`, `GetMatrix`, `SetMatrixArray`, `GetMatrixArray`, `SetMatrixTranspose`, `GetMatrixTranspose`, `SetMatrixTransposeArray`, `GetMatrixTransposeArray` |
| `ID3D10EffectPass` | `IsValid`, `GetDesc`, `GetVertexShaderDesc`, `GetGeometryShaderDesc`, `GetPixelShaderDesc`, `GetAnnotationByIndex`, `GetAnnotationByName`, `Apply`, `ComputeStateBlockMask` |
| `ID3D10EffectPool` | `AsEffect` |
| `ID3D10EffectRasterizerVariable` | `GetRasterizerState`, `GetBackingStore` |
| `ID3D10EffectRenderTargetViewVariable` | `SetRenderTarget`, `GetRenderTarget`, `SetRenderTargetArray`, `GetRenderTargetArray` |
| `ID3D10EffectSamplerVariable` | `GetSampler`, `GetBackingStore` |
| `ID3D10EffectScalarVariable` | `SetFloat`, `GetFloat`, `SetFloatArray`, `GetFloatArray`, `SetInt`, `GetInt`, `SetIntArray`, `GetIntArray`, `SetBool`, `GetBool`, `SetBoolArray`, `GetBoolArray` |
| `ID3D10EffectShaderResourceVariable` | `SetResource`, `GetResource`, `SetResourceArray`, `GetResourceArray` |
| `ID3D10EffectShaderVariable` | `GetShaderDesc`, `GetVertexShader`, `GetGeometryShader`, `GetPixelShader`, `GetInputSignatureElementDesc`, `GetOutputSignatureElementDesc` |
| `ID3D10EffectStringVariable` | `GetString`, `GetStringArray` |
| `ID3D10EffectTechnique` | `IsValid`, `GetDesc`, `GetAnnotationByIndex`, `GetAnnotationByName`, `GetPassByIndex`, `GetPassByName`, `ComputeStateBlockMask` |
| `ID3D10EffectType` | `IsValid`, `GetDesc`, `GetMemberTypeByIndex`, `GetMemberTypeByName`, `GetMemberTypeBySemantic`, `GetMemberName`, `GetMemberSemantic` |
| `ID3D10EffectVariable` | `IsValid`, `GetType`, `GetDesc`, `GetAnnotationByIndex`, `GetAnnotationByName`, `GetMemberByIndex`, `GetMemberByName`, `GetMemberBySemantic`, `GetElement`, `GetParentConstantBuffer`, `AsScalar`, `AsVector`, `AsMatrix`, `AsString`, `AsShaderResource`, `AsRenderTargetView`, `AsDepthStencilView`, `AsConstantBuffer`, `AsShader`, `AsBlend`, `AsDepthStencil`, `AsRasterizer`, `AsSampler`, `SetRawValue`, `GetRawValue` |
| `ID3D10EffectVectorVariable` | `SetBoolVector`, `SetIntVector`, `SetFloatVector`, `GetBoolVector`, `GetIntVector`, `GetFloatVector`, `SetBoolVectorArray`, `SetIntVectorArray`, `SetFloatVectorArray`, `GetBoolVectorArray`, `GetIntVectorArray`, `GetFloatVectorArray` |
| `ID3D10InfoQueue` | `SetMessageCountLimit`, `ClearStoredMessages`, `GetMessage`, `GetNumMessagesAllowedByStorageFilter`, `GetNumMessagesDeniedByStorageFilter`, `GetNumStoredMessages`, `GetNumStoredMessagesAllowedByRetrievalFilter`, `GetNumMessagesDiscardedByMessageCountLimit`, `GetMessageCountLimit`, `AddStorageFilterEntries`, `GetStorageFilter`, `ClearStorageFilter`, `PushEmptyStorageFilter`, `PushCopyOfStorageFilter`, `PushStorageFilter`, `PopStorageFilter`, `GetStorageFilterStackSize`, `AddRetrievalFilterEntries`, `GetRetrievalFilter`, `ClearRetrievalFilter`, `PushEmptyRetrievalFilter`, `PushCopyOfRetrievalFilter`, `PushRetrievalFilter`, `PopRetrievalFilter`, `GetRetrievalFilterStackSize`, `AddMessage`, `AddApplicationMessage`, `SetBreakOnCategory`, `SetBreakOnSeverity`, `SetBreakOnID`, `GetBreakOnCategory`, `GetBreakOnSeverity`, `GetBreakOnID`, `SetMuteDebugOutput`, `GetMuteDebugOutput` |
| `ID3D10Multithread` | `Enter`, `Leave`, `SetMultithreadProtected`, `GetMultithreadProtected` |
| `ID3D10RasterizerState` | `GetDesc` |
| `ID3D10ShaderReflection` | `GetDesc`, `GetConstantBufferByIndex`, `GetConstantBufferByName`, `GetResourceBindingDesc`, `GetInputParameterDesc`, `GetOutputParameterDesc` |
| `ID3D10ShaderReflection1` | `GetDesc`, `GetConstantBufferByIndex`, `GetConstantBufferByName`, `GetResourceBindingDesc`, `GetInputParameterDesc`, `GetOutputParameterDesc`, `GetVariableByName`, `GetResourceBindingDescByName`, `GetMovInstructionCount`, `GetMovcInstructionCount`, `GetConversionInstructionCount`, `GetBitwiseInstructionCount`, `GetGSInputPrimitive`, `IsLevel9Shader`, `IsSampleFrequencyShader` |
| `ID3D10ShaderReflectionConstantBuffer` | `GetDesc`, `GetVariableByIndex`, `GetVariableByName` |
| `ID3D10ShaderReflectionType` | `GetDesc`, `GetMemberTypeByIndex`, `GetMemberTypeByName`, `GetMemberTypeName` |
| `ID3D10ShaderReflectionVariable` | `GetDesc`, `GetType` |
| `ID3D10StateBlock` | `Capture`, `Apply`, `ReleaseAllDeviceObjects`, `GetDevice` |
| `ID3D10SwitchToRef` | `SetUseRef`, `GetUseRef` |
| `ID3D10Texture1D` | `Map`, `Unmap`, `GetDesc` |
| `ID3D10Texture3D` | `Map`, `Unmap`, `GetDesc` |

</details>

<details>
<summary>D3D 11 (360 methods)</summary>

| Interface | Methods |
| --- | --- |
| `ID3D11AuthenticatedChannel` | `GetCertificateSize`, `GetCertificate`, `GetChannelHandle` |
| `ID3D11BlendState1` | `GetDesc1` |
| `ID3D11ClassInstance` | `GetClassLinkage`, `GetDesc`, `GetInstanceName`, `GetTypeName` |
| `ID3D11ClassLinkage` | `GetClassInstance`, `CreateClassInstance` |
| `ID3D11CommandList` | `GetContextFlags` |
| `ID3D11Counter` | `GetDesc` |
| `ID3D11CryptoSession` | `GetCryptoType`, `GetDecoderProfile`, `GetCertificateSize`, `GetCertificate`, `GetCryptoSessionHandle` |
| `ID3D11Debug` | `SetFeatureMask`, `GetFeatureMask`, `SetPresentPerRenderOpDelay`, `GetPresentPerRenderOpDelay`, `SetSwapChain`, `GetSwapChain`, `ValidateContext`, `ReportLiveDeviceObjects`, `ValidateContextForDispatch` |
| `ID3D11Device1` | `GetImmediateContext1`, `CreateDeferredContext1`, `CreateBlendState1`, `CreateRasterizerState1`, `CreateDeviceContextState`, `OpenSharedResource1`, `OpenSharedResourceByName` |
| `ID3D11Device2` | `GetImmediateContext2`, `CreateDeferredContext2`, `GetResourceTiling`, `CheckMultisampleQualityLevels1` |
| `ID3D11Device3` | `CreateTexture2D1`, `CreateTexture3D1`, `CreateRasterizerState2`, `CreateShaderResourceView1`, `CreateUnorderedAccessView1`, `CreateRenderTargetView1`, `CreateQuery1`, `GetImmediateContext3`, `CreateDeferredContext3`, `WriteToSubresource`, `ReadFromSubresource` |
| `ID3D11Device4` | `RegisterDeviceRemovedEvent`, `UnregisterDeviceRemoved` |
| `ID3D11Device5` | `OpenSharedFence`, `CreateFence` |
| `ID3D11DeviceContext1` | `CopySubresourceRegion1`, `UpdateSubresource1`, `DiscardResource`, `DiscardView`, `VSSetConstantBuffers1`, `HSSetConstantBuffers1`, `DSSetConstantBuffers1`, `GSSetConstantBuffers1`, `PSSetConstantBuffers1`, `CSSetConstantBuffers1`, `VSGetConstantBuffers1`, `HSGetConstantBuffers1`, `DSGetConstantBuffers1`, `GSGetConstantBuffers1`, `PSGetConstantBuffers1`, `CSGetConstantBuffers1`, `SwapDeviceContextState`, `ClearView`, `DiscardView1` |
| `ID3D11DeviceContext2` | `UpdateTileMappings`, `CopyTileMappings`, `CopyTiles`, `UpdateTiles`, `ResizeTilePool`, `TiledResourceBarrier`, `IsAnnotationEnabled`, `SetMarkerInt`, `BeginEventInt`, `EndEvent` |
| `ID3D11DeviceContext3` | `Flush1`, `SetHardwareProtectionState`, `GetHardwareProtectionState` |
| `ID3D11DeviceContext4` | `Signal`, `Wait` |
| `ID3D11Fence` | `CreateSharedHandle`, `GetCompletedValue`, `SetEventOnCompletion` |
| `ID3D11FunctionLinkingGraph` | `CreateModuleInstance`, `SetInputSignature`, `SetOutputSignature`, `CallFunction`, `PassValue`, `PassValueWithSwizzle`, `GetLastError`, `GenerateHlsl` |
| `ID3D11FunctionParameterReflection` | `GetDesc` |
| `ID3D11FunctionReflection` | `GetDesc`, `GetConstantBufferByIndex`, `GetConstantBufferByName`, `GetResourceBindingDesc`, `GetVariableByName`, `GetResourceBindingDescByName`, `GetFunctionParameter` |
| `ID3D11InfoQueue` | `SetMessageCountLimit`, `ClearStoredMessages`, `GetMessage`, `GetNumMessagesAllowedByStorageFilter`, `GetNumMessagesDeniedByStorageFilter`, `GetNumStoredMessages`, `GetNumStoredMessagesAllowedByRetrievalFilter`, `GetNumMessagesDiscardedByMessageCountLimit`, `GetMessageCountLimit`, `AddStorageFilterEntries`, `GetStorageFilter`, `ClearStorageFilter`, `PushEmptyStorageFilter`, `PushCopyOfStorageFilter`, `PushStorageFilter`, `PopStorageFilter`, `GetStorageFilterStackSize`, `AddRetrievalFilterEntries`, `GetRetrievalFilter`, `ClearRetrievalFilter`, `PushEmptyRetrievalFilter`, `PushCopyOfRetrievalFilter`, `PushRetrievalFilter`, `PopRetrievalFilter`, `GetRetrievalFilterStackSize`, `AddMessage`, `AddApplicationMessage`, `SetBreakOnCategory`, `SetBreakOnSeverity`, `SetBreakOnID`, `GetBreakOnCategory`, `GetBreakOnSeverity`, `GetBreakOnID`, `SetMuteDebugOutput`, `GetMuteDebugOutput` |
| `ID3D11LibraryReflection` | `GetDesc`, `GetFunctionByIndex` |
| `ID3D11Linker` | `Link`, `UseLibrary`, `AddClipPlaneFromCBuffer` |
| `ID3D11Module` | `CreateInstance` |
| `ID3D11ModuleInstance` | `BindConstantBuffer`, `BindConstantBufferByName`, `BindResource`, `BindResourceByName`, `BindSampler`, `BindSamplerByName`, `BindUnorderedAccessView`, `BindUnorderedAccessViewByName`, `BindResourceAsUnorderedAccessView`, `BindResourceAsUnorderedAccessViewByName` |
| `ID3D11Multithread` | `Enter`, `Leave`, `SetMultithreadProtected`, `GetMultithreadProtected` |
| `ID3D11On12Device` | `CreateWrappedResource`, `ReleaseWrappedResources`, `AcquireWrappedResources` |
| `ID3D11On12Device1` | `GetD3D12Device` |
| `ID3D11On12Device2` | `UnwrapUnderlyingResource`, `ReturnUnderlyingResource` |
| `ID3D11Query1` | `GetDesc1` |
| `ID3D11RasterizerState` | `GetDesc` |
| `ID3D11RasterizerState1` | `GetDesc1` |
| `ID3D11RasterizerState2` | `GetDesc2` |
| `ID3D11RefDefaultTrackingOptions` | `SetTrackingOptions` |
| `ID3D11RefTrackingOptions` | `SetTrackingOptions` |
| `ID3D11RenderTargetView1` | `GetDesc1` |
| `ID3D11ShaderReflection` | `GetDesc`, `GetConstantBufferByIndex`, `GetConstantBufferByName`, `GetResourceBindingDesc`, `GetInputParameterDesc`, `GetOutputParameterDesc`, `GetPatchConstantParameterDesc`, `GetVariableByName`, `GetResourceBindingDescByName`, `GetMovInstructionCount`, `GetMovcInstructionCount`, `GetConversionInstructionCount`, `GetBitwiseInstructionCount`, `GetGSInputPrimitive`, `IsSampleFrequencyShader`, `GetNumInterfaceSlots`, `GetMinFeatureLevel`, `GetThreadGroupSize`, `GetRequiresFlags` |
| `ID3D11ShaderReflectionConstantBuffer` | `GetDesc`, `GetVariableByIndex`, `GetVariableByName` |
| `ID3D11ShaderReflectionType` | `GetDesc`, `GetMemberTypeByIndex`, `GetMemberTypeByName`, `GetMemberTypeName`, `IsEqual`, `GetSubType`, `GetBaseClass`, `GetNumInterfaces`, `GetInterfaceByIndex`, `IsOfType`, `ImplementsInterface` |
| `ID3D11ShaderReflectionVariable` | `GetDesc`, `GetType`, `GetBuffer`, `GetInterfaceSlot` |
| `ID3D11ShaderResourceView1` | `GetDesc1` |
| `ID3D11ShaderTrace` | `TraceReady`, `ResetTrace`, `GetTraceStats`, `PSSelectStamp`, `GetInitialRegisterContents`, `GetStep`, `GetWrittenRegister`, `GetReadRegister` |
| `ID3D11ShaderTraceFactory` | `CreateShaderTrace` |
| `ID3D11SwitchToRef` | `SetUseRef`, `GetUseRef` |
| `ID3D11Texture1D` | `GetDesc` |
| `ID3D11Texture2D1` | `GetDesc1` |
| `ID3D11Texture3D` | `GetDesc` |
| `ID3D11Texture3D1` | `GetDesc1` |
| `ID3D11TracingDevice` | `SetShaderTrackingOptionsByType`, `SetShaderTrackingOptions` |
| `ID3D11UnorderedAccessView1` | `GetDesc1` |
| `ID3D11VideoContext` | `GetDecoderBuffer`, `ReleaseDecoderBuffer`, `DecoderBeginFrame`, `DecoderEndFrame`, `SubmitDecoderBuffers`, `DecoderExtension`, `VideoProcessorSetOutputTargetRect`, `VideoProcessorSetOutputBackgroundColor`, `VideoProcessorSetOutputColorSpace`, `VideoProcessorSetOutputAlphaFillMode`, `VideoProcessorSetOutputConstriction`, `VideoProcessorSetOutputStereoMode`, `VideoProcessorSetOutputExtension`, `VideoProcessorGetOutputTargetRect`, `VideoProcessorGetOutputBackgroundColor`, `VideoProcessorGetOutputColorSpace`, `VideoProcessorGetOutputAlphaFillMode`, `VideoProcessorGetOutputConstriction`, `VideoProcessorGetOutputStereoMode`, `VideoProcessorGetOutputExtension`, `VideoProcessorSetStreamFrameFormat`, `VideoProcessorSetStreamColorSpace`, `VideoProcessorSetStreamOutputRate`, `VideoProcessorSetStreamSourceRect`, `VideoProcessorSetStreamDestRect`, `VideoProcessorSetStreamAlpha`, `VideoProcessorSetStreamPalette`, `VideoProcessorSetStreamPixelAspectRatio`, `VideoProcessorSetStreamLumaKey`, `VideoProcessorSetStreamStereoFormat`, `VideoProcessorSetStreamAutoProcessingMode`, `VideoProcessorSetStreamFilter`, `VideoProcessorSetStreamExtension`, `VideoProcessorGetStreamFrameFormat`, `VideoProcessorGetStreamColorSpace`, `VideoProcessorGetStreamOutputRate`, `VideoProcessorGetStreamSourceRect`, `VideoProcessorGetStreamDestRect`, `VideoProcessorGetStreamAlpha`, `VideoProcessorGetStreamPalette`, `VideoProcessorGetStreamPixelAspectRatio`, `VideoProcessorGetStreamLumaKey`, `VideoProcessorGetStreamStereoFormat`, `VideoProcessorGetStreamAutoProcessingMode`, `VideoProcessorGetStreamFilter`, `VideoProcessorGetStreamExtension`, `VideoProcessorBlt`, `NegotiateCryptoSessionKeyExchange`, `EncryptionBlt`, `DecryptionBlt`, `StartSessionKeyRefresh`, `FinishSessionKeyRefresh`, `GetEncryptionBltKey`, `NegotiateAuthenticatedChannelKeyExchange`, `QueryAuthenticatedChannel`, `ConfigureAuthenticatedChannel`, `VideoProcessorSetStreamRotation`, `VideoProcessorGetStreamRotation` |
| `ID3D11VideoContext1` | `SubmitDecoderBuffers1`, `GetDataForNewHardwareKey`, `CheckCryptoSessionStatus`, `DecoderEnableDownsampling`, `DecoderUpdateDownsampling`, `VideoProcessorSetOutputColorSpace1`, `VideoProcessorSetOutputShaderUsage`, `VideoProcessorGetOutputColorSpace1`, `VideoProcessorGetOutputShaderUsage`, `VideoProcessorSetStreamColorSpace1`, `VideoProcessorSetStreamMirror`, `VideoProcessorGetStreamColorSpace1`, `VideoProcessorGetStreamMirror`, `VideoProcessorGetBehaviorHints` |
| `ID3D11VideoContext2` | `VideoProcessorSetOutputHDRMetaData`, `VideoProcessorGetOutputHDRMetaData`, `VideoProcessorSetStreamHDRMetaData`, `VideoProcessorGetStreamHDRMetaData` |
| `ID3D11VideoContext3` | `DecoderBeginFrame1`, `SubmitDecoderBuffers2` |
| `ID3D11VideoDecoder` | `GetCreationParameters`, `GetDriverHandle` |
| `ID3D11VideoDecoderOutputView` | `GetDesc` |
| `ID3D11VideoDevice` | `CreateVideoDecoder`, `CreateVideoProcessor`, `CreateAuthenticatedChannel`, `CreateCryptoSession`, `CreateVideoDecoderOutputView`, `CreateVideoProcessorInputView`, `CreateVideoProcessorOutputView`, `CreateVideoProcessorEnumerator`, `GetVideoDecoderProfileCount`, `GetVideoDecoderProfile`, `CheckVideoDecoderFormat`, `GetVideoDecoderConfigCount`, `GetVideoDecoderConfig`, `GetContentProtectionCaps`, `CheckCryptoKeyExchange`, `SetPrivateData`, `SetPrivateDataInterface` |
| `ID3D11VideoDevice1` | `GetCryptoSessionPrivateDataSize`, `GetVideoDecoderCaps`, `CheckVideoDecoderDownsampling`, `RecommendVideoDecoderDownsampleParameters` |
| `ID3D11VideoDevice2` | `CheckFeatureSupport`, `NegotiateCryptoSessionKeyExchangeMT` |
| `ID3D11VideoProcessor` | `GetContentDesc`, `GetRateConversionCaps` |
| `ID3D11VideoProcessorEnumerator` | `GetVideoProcessorContentDesc`, `CheckVideoProcessorFormat`, `GetVideoProcessorCaps`, `GetVideoProcessorRateConversionCaps`, `GetVideoProcessorCustomRate`, `GetVideoProcessorFilterRange` |
| `ID3D11VideoProcessorEnumerator1` | `CheckVideoProcessorFormatConversion` |
| `ID3D11VideoProcessorInputView` | `GetDesc` |
| `ID3D11VideoProcessorOutputView` | `GetDesc` |
| `ID3DUserDefinedAnnotation` | `BeginEvent`, `EndEvent`, `SetMarker`, `GetStatus` |
| `ID3DX11FFT` | `SetForwardScale`, `GetForwardScale`, `SetInverseScale`, `GetInverseScale`, `AttachBuffersAndPrecompute`, `ForwardTransform`, `InverseTransform` |
| `ID3DX11Scan` | `SetScanDirection`, `Scan`, `Multiscan` |
| `ID3DX11SegmentedScan` | `SetScanDirection`, `SegScan` |

</details>

<details>
<summary>D3D 12 (533 methods)</summary>

| Interface | Methods |
| --- | --- |
| `ID3D12CommandAllocator` | `Reset` |
| `ID3D12CommandList` | `GetType` |
| `ID3D12CommandQueue` | `UpdateTileMappings`, `CopyTileMappings`, `ExecuteCommandLists`, `SetMarker`, `BeginEvent`, `EndEvent`, `Signal`, `Wait`, `GetTimestampFrequency`, `GetClockCalibration`, `GetDesc` |
| `ID3D12CompatibilityDevice` | `CreateSharedResource`, `CreateSharedHeap`, `ReflectSharedProperties` |
| `ID3D12DSRDeviceFactory` | `CreateDSRDevice` |
| `ID3D12Debug` | `EnableDebugLayer` |
| `ID3D12Debug1` | `EnableDebugLayer`, `SetEnableGPUBasedValidation`, `SetEnableSynchronizedCommandQueueValidation` |
| `ID3D12Debug2` | `SetGPUBasedValidationFlags` |
| `ID3D12Debug3` | `SetEnableGPUBasedValidation`, `SetEnableSynchronizedCommandQueueValidation`, `SetGPUBasedValidationFlags` |
| `ID3D12Debug4` | `DisableDebugLayer` |
| `ID3D12Debug5` | `SetEnableAutoName` |
| `ID3D12Debug6` | `SetForceLegacyBarrierValidation` |
| `ID3D12DebugCommandList` | `AssertResourceState`, `SetFeatureMask`, `GetFeatureMask` |
| `ID3D12DebugCommandList1` | `AssertResourceState`, `SetDebugParameter`, `GetDebugParameter` |
| `ID3D12DebugCommandList2` | `SetDebugParameter`, `GetDebugParameter` |
| `ID3D12DebugCommandList3` | `AssertResourceAccess`, `AssertTextureLayout` |
| `ID3D12DebugCommandQueue` | `AssertResourceState` |
| `ID3D12DebugCommandQueue1` | `AssertResourceAccess`, `AssertTextureLayout` |
| `ID3D12DebugDevice` | `SetFeatureMask`, `GetFeatureMask`, `ReportLiveDeviceObjects` |
| `ID3D12DebugDevice1` | `SetDebugParameter`, `GetDebugParameter`, `ReportLiveDeviceObjects` |
| `ID3D12DebugDevice2` | `SetDebugParameter`, `GetDebugParameter` |
| `ID3D12DescriptorHeap` | `GetDesc`, `GetCPUDescriptorHandleForHeapStart`, `GetGPUDescriptorHandleForHeapStart` |
| `ID3D12Device` | `GetNodeCount`, `CreateCommandQueue`, `CreateCommandAllocator`, `CreateGraphicsPipelineState`, `CreateComputePipelineState`, `CreateCommandList`, `CheckFeatureSupport`, `CreateDescriptorHeap`, `GetDescriptorHandleIncrementSize`, `CreateRootSignature`, `CreateConstantBufferView`, `CreateShaderResourceView`, `CreateUnorderedAccessView`, `CreateRenderTargetView`, `CreateDepthStencilView`, `CreateSampler`, `CopyDescriptors`, `CopyDescriptorsSimple`, `GetResourceAllocationInfo`, `GetCustomHeapProperties`, `CreateCommittedResource`, `CreateHeap`, `CreatePlacedResource`, `CreateReservedResource`, `CreateSharedHandle`, `OpenSharedHandle`, `OpenSharedHandleByName`, `MakeResident`, `Evict`, `CreateFence`, `GetDeviceRemovedReason`, `GetCopyableFootprints`, `CreateQueryHeap`, `SetStablePowerState`, `CreateCommandSignature`, `GetResourceTiling`, `GetAdapterLuid` |
| `ID3D12Device1` | `CreatePipelineLibrary`, `SetEventOnMultipleFenceCompletion`, `SetResidencyPriority` |
| `ID3D12Device10` | `CreateCommittedResource3`, `CreatePlacedResource2`, `CreateReservedResource2` |
| `ID3D12Device11` | `CreateSampler2` |
| `ID3D12Device12` | `GetResourceAllocationInfo3` |
| `ID3D12Device13` | `OpenExistingHeapFromAddress1` |
| `ID3D12Device14` | `CreateRootSignatureFromSubobjectInLibrary` |
| `ID3D12Device2` | `CreatePipelineState` |
| `ID3D12Device3` | `OpenExistingHeapFromAddress`, `OpenExistingHeapFromFileMapping`, `EnqueueMakeResident` |
| `ID3D12Device4` | `CreateCommandList1`, `CreateProtectedResourceSession`, `CreateCommittedResource1`, `CreateHeap1`, `CreateReservedResource1`, `GetResourceAllocationInfo1` |
| `ID3D12Device5` | `CreateLifetimeTracker`, `RemoveDevice`, `EnumerateMetaCommands`, `EnumerateMetaCommandParameters`, `CreateMetaCommand`, `CreateStateObject`, `GetRaytracingAccelerationStructurePrebuildInfo`, `CheckDriverMatchingIdentifier` |
| `ID3D12Device6` | `SetBackgroundProcessingMode` |
| `ID3D12Device7` | `AddToStateObject`, `CreateProtectedResourceSession1` |
| `ID3D12Device8` | `GetResourceAllocationInfo2`, `CreateCommittedResource2`, `CreatePlacedResource1`, `CreateSamplerFeedbackUnorderedAccessView`, `GetCopyableFootprints1` |
| `ID3D12Device9` | `CreateShaderCacheSession`, `ShaderCacheControl`, `CreateCommandQueue1` |
| `ID3D12DeviceChild` | `GetDevice` |
| `ID3D12DeviceConfiguration` | `GetDesc`, `GetEnabledExperimentalFeatures`, `SerializeVersionedRootSignature`, `CreateVersionedRootSignatureDeserializer` |
| `ID3D12DeviceConfiguration1` | `CreateVersionedRootSignatureDeserializerFromSubobjectInLibrary` |
| `ID3D12DeviceFactory` | `InitializeFromGlobalState`, `ApplyToGlobalState`, `SetFlags`, `GetFlags`, `GetConfigurationInterface`, `EnableExperimentalFeatures`, `CreateDevice` |
| `ID3D12DeviceRemovedExtendedData` | `GetAutoBreadcrumbsOutput`, `GetPageFaultAllocationOutput` |
| `ID3D12DeviceRemovedExtendedData1` | `GetAutoBreadcrumbsOutput1`, `GetPageFaultAllocationOutput1` |
| `ID3D12DeviceRemovedExtendedData2` | `GetPageFaultAllocationOutput2`, `GetDeviceState` |
| `ID3D12DeviceRemovedExtendedDataSettings` | `SetAutoBreadcrumbsEnablement`, `SetPageFaultEnablement`, `SetWatsonDumpEnablement` |
| `ID3D12DeviceRemovedExtendedDataSettings1` | `SetBreadcrumbContextEnablement` |
| `ID3D12DeviceRemovedExtendedDataSettings2` | `UseMarkersOnlyAutoBreadcrumbs` |
| `ID3D12DeviceStatistics` | `GetStateObjectStatistics` |
| `ID3D12DeviceTools` | `SetNextAllocationAddress` |
| `ID3D12DeviceTools1` | `GetApplicationSpecificDriverState`, `GetApplicationSpecificDriverBlobStatus` |
| `ID3D12Fence` | `GetCompletedValue`, `SetEventOnCompletion`, `Signal` |
| `ID3D12Fence1` | `GetCreationFlags` |
| `ID3D12FunctionParameterReflection` | `GetDesc` |
| `ID3D12FunctionReflection` | `GetDesc`, `GetConstantBufferByIndex`, `GetConstantBufferByName`, `GetResourceBindingDesc`, `GetVariableByName`, `GetResourceBindingDescByName`, `GetFunctionParameter` |
| `ID3D12GBVDiagnostics` | `GetGBVEntireSubresourceStatesData`, `GetGBVSubresourceState`, `GetGBVResourceUniformState`, `GetGBVResourceInfo`, `GBVReserved0`, `GBVReserved1` |
| `ID3D12GraphicsCommandList` | `Close`, `Reset`, `ClearState`, `DrawInstanced`, `DrawIndexedInstanced`, `Dispatch`, `CopyBufferRegion`, `CopyTextureRegion`, `CopyResource`, `CopyTiles`, `ResolveSubresource`, `IASetPrimitiveTopology`, `RSSetViewports`, `RSSetScissorRects`, `OMSetBlendFactor`, `OMSetStencilRef`, `SetPipelineState`, `ResourceBarrier`, `ExecuteBundle`, `SetDescriptorHeaps`, `SetComputeRootSignature`, `SetGraphicsRootSignature`, `SetComputeRootDescriptorTable`, `SetGraphicsRootDescriptorTable`, `SetComputeRoot32BitConstant`, `SetGraphicsRoot32BitConstant`, `SetComputeRoot32BitConstants`, `SetGraphicsRoot32BitConstants`, `SetComputeRootConstantBufferView`, `SetGraphicsRootConstantBufferView`, `SetComputeRootShaderResourceView`, `SetGraphicsRootShaderResourceView`, `SetComputeRootUnorderedAccessView`, `SetGraphicsRootUnorderedAccessView`, `IASetIndexBuffer`, `IASetVertexBuffers`, `SOSetTargets`, `OMSetRenderTargets`, `ClearDepthStencilView`, `ClearRenderTargetView`, `ClearUnorderedAccessViewUint`, `ClearUnorderedAccessViewFloat`, `DiscardResource`, `BeginQuery`, `EndQuery`, `ResolveQueryData`, `SetPredication`, `SetMarker`, `BeginEvent`, `EndEvent`, `ExecuteIndirect` |
| `ID3D12GraphicsCommandList1` | `AtomicCopyBufferUINT`, `AtomicCopyBufferUINT64`, `OMSetDepthBounds`, `SetSamplePositions`, `ResolveSubresourceRegion`, `SetViewInstanceMask` |
| `ID3D12GraphicsCommandList10` | `SetProgram`, `DispatchGraph` |
| `ID3D12GraphicsCommandList2` | `WriteBufferImmediate` |
| `ID3D12GraphicsCommandList3` | `SetProtectedResourceSession` |
| `ID3D12GraphicsCommandList4` | `BeginRenderPass`, `EndRenderPass`, `InitializeMetaCommand`, `ExecuteMetaCommand`, `BuildRaytracingAccelerationStructure`, `EmitRaytracingAccelerationStructurePostbuildInfo`, `CopyRaytracingAccelerationStructure`, `SetPipelineState1`, `DispatchRays` |
| `ID3D12GraphicsCommandList5` | `RSSetShadingRate`, `RSSetShadingRateImage` |
| `ID3D12GraphicsCommandList6` | `DispatchMesh` |
| `ID3D12GraphicsCommandList7` | `Barrier` |
| `ID3D12GraphicsCommandList8` | `OMSetFrontAndBackStencilRef` |
| `ID3D12GraphicsCommandList9` | `RSSetDepthBias`, `IASetIndexBufferStripCutValue` |
| `ID3D12Heap` | `GetDesc` |
| `ID3D12Heap1` | `GetProtectedResourceSession` |
| `ID3D12InfoQueue` | `SetMessageCountLimit`, `ClearStoredMessages`, `GetMessage`, `GetNumMessagesAllowedByStorageFilter`, `GetNumMessagesDeniedByStorageFilter`, `GetNumStoredMessages`, `GetNumStoredMessagesAllowedByRetrievalFilter`, `GetNumMessagesDiscardedByMessageCountLimit`, `GetMessageCountLimit`, `AddStorageFilterEntries`, `GetStorageFilter`, `ClearStorageFilter`, `PushEmptyStorageFilter`, `PushCopyOfStorageFilter`, `PushStorageFilter`, `PopStorageFilter`, `GetStorageFilterStackSize`, `AddRetrievalFilterEntries`, `GetRetrievalFilter`, `ClearRetrievalFilter`, `PushEmptyRetrievalFilter`, `PushCopyOfRetrievalFilter`, `PushRetrievalFilter`, `PopRetrievalFilter`, `GetRetrievalFilterStackSize`, `AddMessage`, `AddApplicationMessage`, `SetBreakOnCategory`, `SetBreakOnSeverity`, `SetBreakOnID`, `GetBreakOnCategory`, `GetBreakOnSeverity`, `GetBreakOnID`, `SetMuteDebugOutput`, `GetMuteDebugOutput` |
| `ID3D12InfoQueue1` | `RegisterMessageCallback`, `UnregisterMessageCallback` |
| `ID3D12LibraryReflection` | `GetDesc`, `GetFunctionByIndex` |
| `ID3D12LifetimeOwner` | `LifetimeStateUpdated` |
| `ID3D12LifetimeTracker` | `DestroyOwnedObject` |
| `ID3D12ManualWriteTrackingResource` | `TrackWrite` |
| `ID3D12MetaCommand` | `GetRequiredParameterResourceSize` |
| `ID3D12Object` | `GetPrivateData`, `SetPrivateData`, `SetPrivateDataInterface`, `SetName` |
| `ID3D12PageableTools` | `GetAllocation` |
| `ID3D12PipelineLibrary` | `StorePipeline`, `LoadGraphicsPipeline`, `LoadComputePipeline`, `GetSerializedSize`, `Serialize` |
| `ID3D12PipelineLibrary1` | `LoadPipeline` |
| `ID3D12PipelineState` | `GetCachedBlob` |
| `ID3D12ProtectedResourceSession` | `GetDesc` |
| `ID3D12ProtectedResourceSession1` | `GetDesc1` |
| `ID3D12ProtectedSession` | `GetStatusFence`, `GetSessionStatus` |
| `ID3D12Resource` | `Map`, `Unmap`, `GetDesc`, `GetGPUVirtualAddress`, `WriteToSubresource`, `ReadFromSubresource`, `GetHeapProperties` |
| `ID3D12Resource1` | `GetProtectedResourceSession` |
| `ID3D12Resource2` | `GetDesc1` |
| `ID3D12RootSignatureDeserializer` | `GetRootSignatureDesc` |
| `ID3D12SDKConfiguration` | `SetSDKVersion` |
| `ID3D12SDKConfiguration1` | `CreateDeviceFactory`, `FreeUnusedSDKs` |
| `ID3D12ShaderCacheSession` | `FindValue`, `StoreValue`, `SetDeleteOnDestroy`, `GetDesc` |
| `ID3D12ShaderReflection` | `GetDesc`, `GetConstantBufferByIndex`, `GetConstantBufferByName`, `GetResourceBindingDesc`, `GetInputParameterDesc`, `GetOutputParameterDesc`, `GetPatchConstantParameterDesc`, `GetVariableByName`, `GetResourceBindingDescByName`, `GetMovInstructionCount`, `GetMovcInstructionCount`, `GetConversionInstructionCount`, `GetBitwiseInstructionCount`, `GetGSInputPrimitive`, `IsSampleFrequencyShader`, `GetNumInterfaceSlots`, `GetMinFeatureLevel`, `GetThreadGroupSize`, `GetRequiresFlags` |
| `ID3D12ShaderReflectionConstantBuffer` | `GetDesc`, `GetVariableByIndex`, `GetVariableByName` |
| `ID3D12ShaderReflectionType` | `GetDesc`, `GetMemberTypeByIndex`, `GetMemberTypeByName`, `GetMemberTypeName`, `IsEqual`, `GetSubType`, `GetBaseClass`, `GetNumInterfaces`, `GetInterfaceByIndex`, `IsOfType`, `ImplementsInterface` |
| `ID3D12ShaderReflectionVariable` | `GetDesc`, `GetType`, `GetBuffer`, `GetInterfaceSlot` |
| `ID3D12SharingContract` | `Present`, `SharedFenceSignal`, `BeginCapturableWork`, `EndCapturableWork` |
| `ID3D12StateObjectProperties` | `GetShaderIdentifier`, `GetShaderStackSize`, `GetPipelineStackSize`, `SetPipelineStackSize` |
| `ID3D12StateObjectProperties1` | `GetProgramIdentifier` |
| `ID3D12SwapChainAssistant` | `GetLUID`, `GetSwapChainObject`, `GetCurrentResourceAndCommandQueue`, `InsertImplicitSync` |
| `ID3D12Tools` | `EnableShaderInstrumentation`, `ShaderInstrumentationEnabled` |
| `ID3D12Tools1` | `ReserveGPUVARangesAtCreate`, `ClearReservedGPUVARangesList` |
| `ID3D12Tools2` | `SetApplicationSpecificDriverState` |
| `ID3D12VersionedRootSignatureDeserializer` | `GetRootSignatureDescAtVersion`, `GetUnconvertedRootSignatureDesc` |
| `ID3D12VideoDecodeCommandList` | `Close`, `Reset`, `ClearState`, `ResourceBarrier`, `DiscardResource`, `BeginQuery`, `EndQuery`, `ResolveQueryData`, `SetPredication`, `SetMarker`, `BeginEvent`, `EndEvent`, `DecodeFrame`, `WriteBufferImmediate` |
| `ID3D12VideoDecodeCommandList1` | `DecodeFrame1` |
| `ID3D12VideoDecodeCommandList2` | `SetProtectedResourceSession`, `InitializeExtensionCommand`, `ExecuteExtensionCommand` |
| `ID3D12VideoDecodeCommandList3` | `Barrier` |
| `ID3D12VideoDecoder` | `GetDesc` |
| `ID3D12VideoDecoder1` | `GetProtectedResourceSession` |
| `ID3D12VideoDecoderHeap` | `GetDesc` |
| `ID3D12VideoDecoderHeap1` | `GetProtectedResourceSession` |
| `ID3D12VideoDevice` | `CheckFeatureSupport`, `CreateVideoDecoder`, `CreateVideoDecoderHeap`, `CreateVideoProcessor` |
| `ID3D12VideoDevice1` | `CreateVideoMotionEstimator`, `CreateVideoMotionVectorHeap` |
| `ID3D12VideoDevice2` | `CreateVideoDecoder1`, `CreateVideoDecoderHeap1`, `CreateVideoProcessor1`, `CreateVideoExtensionCommand`, `ExecuteExtensionCommand` |
| `ID3D12VideoDevice3` | `CreateVideoEncoder`, `CreateVideoEncoderHeap` |
| `ID3D12VideoEncodeCommandList` | `Close`, `Reset`, `ClearState`, `ResourceBarrier`, `DiscardResource`, `BeginQuery`, `EndQuery`, `ResolveQueryData`, `SetPredication`, `SetMarker`, `BeginEvent`, `EndEvent`, `EstimateMotion`, `ResolveMotionVectorHeap`, `WriteBufferImmediate`, `SetProtectedResourceSession` |
| `ID3D12VideoEncodeCommandList1` | `InitializeExtensionCommand`, `ExecuteExtensionCommand` |
| `ID3D12VideoEncodeCommandList2` | `EncodeFrame`, `ResolveEncoderOutputMetadata` |
| `ID3D12VideoEncodeCommandList3` | `Barrier` |
| `ID3D12VideoEncoder` | `GetNodeMask`, `GetEncoderFlags`, `GetCodec`, `GetCodecProfile`, `GetCodecConfiguration`, `GetInputFormat`, `GetMaxMotionEstimationPrecision` |
| `ID3D12VideoEncoderHeap` | `GetNodeMask`, `GetEncoderHeapFlags`, `GetCodec`, `GetCodecProfile`, `GetCodecLevel`, `GetResolutionListCount`, `GetResolutionList` |
| `ID3D12VideoExtensionCommand` | `GetDesc`, `GetProtectedResourceSession` |
| `ID3D12VideoMotionEstimator` | `GetDesc`, `GetProtectedResourceSession` |
| `ID3D12VideoMotionVectorHeap` | `GetDesc`, `GetProtectedResourceSession` |
| `ID3D12VideoProcessCommandList` | `Close`, `Reset`, `ClearState`, `ResourceBarrier`, `DiscardResource`, `BeginQuery`, `EndQuery`, `ResolveQueryData`, `SetPredication`, `SetMarker`, `BeginEvent`, `EndEvent`, `ProcessFrames`, `WriteBufferImmediate` |
| `ID3D12VideoProcessCommandList1` | `ProcessFrames1` |
| `ID3D12VideoProcessCommandList2` | `SetProtectedResourceSession`, `InitializeExtensionCommand`, `ExecuteExtensionCommand` |
| `ID3D12VideoProcessCommandList3` | `Barrier` |
| `ID3D12VideoProcessor` | `GetNodeMask`, `GetNumInputStreamDescs`, `GetInputStreamDescs`, `GetOutputStreamDesc` |
| `ID3D12VideoProcessor1` | `GetProtectedResourceSession` |
| `ID3D12VirtualizationGuestDevice` | `ShareWithHost`, `CreateFenceFd` |
| `ID3D12WorkGraphProperties` | `GetNumWorkGraphs`, `GetProgramName`, `GetWorkGraphIndex`, `GetNumNodes`, `GetNodeID`, `GetNodeIndex`, `GetNodeLocalRootArgumentsTableIndex`, `GetNumEntrypoints`, `GetEntrypointID`, `GetEntrypointIndex`, `GetEntrypointRecordSizeInBytes`, `GetWorkGraphMemoryRequirements`, `GetEntrypointRecordAlignmentInBytes` |
| `ID3DShaderCacheApplication` | `GetExePath`, `GetDesc`, `RegisterComponent`, `RemoveComponent`, `GetComponentCount`, `GetComponent`, `GetPrecompileTargetCount`, `GetPrecompileTargets`, `GetInstallerName` |
| `ID3DShaderCacheComponent` | `GetComponentName`, `GetStateObjectDatabasePath`, `GetPrecompiledCachePath`, `GetPrecompiledShaderDatabaseCount`, `GetPrecompiledShaderDatabases` |
| `ID3DShaderCacheExplorer` | `GetApplicationFromExePath` |
| `ID3DShaderCacheInstaller` | `RegisterDriverUpdateListener`, `UnregisterDriverUpdateListener`, `RegisterServiceDriverUpdateTrigger`, `UnregisterServiceDriverUpdateTrigger`, `RegisterApplication`, `RemoveApplication`, `GetApplicationCount`, `GetApplication`, `ClearAllState`, `GetMaxPrecompileTargetCount`, `GetPrecompileTargets` |
| `ID3DShaderCacheInstallerClient` | `GetInstallerName`, `GetInstallerScope`, `HandleDriverUpdate` |
| `ID3DShaderCacheInstallerFactory` | `CreateInstaller`, `CreateExplorer` |

</details>

<details>
<summary>DXGI (163 methods)</summary>

| Interface | Methods |
| --- | --- |
| `IDXGIAdapter2` | `GetDesc2` |
| `IDXGIAdapter3` | `RegisterHardwareContentProtectionTeardownStatusEvent`, `UnregisterHardwareContentProtectionTeardownStatus`, `QueryVideoMemoryInfo`, `SetVideoMemoryReservation`, `RegisterVideoMemoryBudgetChangeNotificationEvent`, `UnregisterVideoMemoryBudgetChangeNotification` |
| `IDXGIAdapter4` | `GetDesc3` |
| `IDXGIDebug` | `ReportLiveObjects` |
| `IDXGIDebug1` | `EnableLeakTrackingForThread`, `DisableLeakTrackingForThread`, `IsLeakTrackingEnabledForThread` |
| `IDXGIDecodeSwapChain` | `PresentBuffer`, `SetSourceRect`, `SetTargetRect`, `SetDestSize`, `GetSourceRect`, `GetTargetRect`, `GetDestSize`, `SetColorSpace`, `GetColorSpace` |
| `IDXGIDevice` | `GetAdapter`, `CreateSurface`, `QueryResourceResidency`, `SetGPUThreadPriority`, `GetGPUThreadPriority` |
| `IDXGIDevice1` | `SetMaximumFrameLatency`, `GetMaximumFrameLatency` |
| `IDXGIDevice2` | `OfferResources`, `ReclaimResources`, `EnqueueSetEvent` |
| `IDXGIDevice3` | `Trim` |
| `IDXGIDevice4` | `OfferResources1`, `ReclaimResources1` |
| `IDXGIDisplayControl` | `IsStereoEnabled`, `SetStereoEnabled` |
| `IDXGIFactory2` | `IsWindowedStereoEnabled`, `CreateSwapChainForHwnd`, `CreateSwapChainForCoreWindow`, `GetSharedResourceAdapterLuid`, `RegisterStereoStatusWindow`, `RegisterStereoStatusEvent`, `UnregisterStereoStatus`, `RegisterOcclusionStatusWindow`, `RegisterOcclusionStatusEvent`, `UnregisterOcclusionStatus`, `CreateSwapChainForComposition` |
| `IDXGIFactory3` | `GetCreationFlags` |
| `IDXGIFactory4` | `EnumAdapterByLuid`, `EnumWarpAdapter` |
| `IDXGIFactory5` | `CheckFeatureSupport` |
| `IDXGIFactory6` | `EnumAdapterByGpuPreference` |
| `IDXGIFactory7` | `RegisterAdaptersChangedEvent`, `UnregisterAdaptersChangedEvent` |
| `IDXGIFactoryMedia` | `CreateSwapChainForCompositionSurfaceHandle`, `CreateDecodeSwapChainForCompositionSurfaceHandle` |
| `IDXGIInfoQueue` | `SetMessageCountLimit`, `ClearStoredMessages`, `GetMessage`, `GetNumStoredMessagesAllowedByRetrievalFilters`, `GetNumStoredMessages`, `GetNumMessagesDiscardedByMessageCountLimit`, `GetMessageCountLimit`, `GetNumMessagesAllowedByStorageFilter`, `GetNumMessagesDeniedByStorageFilter`, `AddStorageFilterEntries`, `GetStorageFilter`, `ClearStorageFilter`, `PushEmptyStorageFilter`, `PushDenyAllStorageFilter`, `PushCopyOfStorageFilter`, `PushStorageFilter`, `PopStorageFilter`, `GetStorageFilterStackSize`, `AddRetrievalFilterEntries`, `GetRetrievalFilter`, `ClearRetrievalFilter`, `PushEmptyRetrievalFilter`, `PushDenyAllRetrievalFilter`, `PushCopyOfRetrievalFilter`, `PushRetrievalFilter`, `PopRetrievalFilter`, `GetRetrievalFilterStackSize`, `AddMessage`, `AddApplicationMessage`, `SetBreakOnCategory`, `SetBreakOnSeverity`, `SetBreakOnID`, `GetBreakOnCategory`, `GetBreakOnSeverity`, `GetBreakOnID`, `SetMuteDebugOutput`, `GetMuteDebugOutput` |
| `IDXGIKeyedMutex` | `AcquireSync`, `ReleaseSync` |
| `IDXGIOutput` | `GetDesc`, `GetDisplayModeList`, `FindClosestMatchingMode`, `WaitForVBlank`, `TakeOwnership`, `ReleaseOwnership`, `GetGammaControlCapabilities`, `SetGammaControl`, `GetGammaControl`, `SetDisplaySurface`, `GetDisplaySurfaceData`, `GetFrameStatistics` |
| `IDXGIOutput1` | `GetDisplayModeList1`, `FindClosestMatchingMode1`, `GetDisplaySurfaceData1`, `DuplicateOutput` |
| `IDXGIOutput2` | `SupportsOverlays` |
| `IDXGIOutput3` | `CheckOverlaySupport` |
| `IDXGIOutput4` | `CheckOverlayColorSpaceSupport` |
| `IDXGIOutput5` | `DuplicateOutput1` |
| `IDXGIOutput6` | `GetDesc1`, `CheckHardwareCompositionSupport` |
| `IDXGIOutputDuplication` | `GetDesc`, `AcquireNextFrame`, `GetFrameDirtyRects`, `GetFrameMoveRects`, `GetFramePointerShape`, `MapDesktopSurface`, `UnMapDesktopSurface`, `ReleaseFrame` |
| `IDXGIResource` | `GetSharedHandle`, `GetUsage`, `SetEvictionPriority`, `GetEvictionPriority` |
| `IDXGIResource1` | `CreateSubresourceSurface`, `CreateSharedHandle` |
| `IDXGISurface` | `GetDesc`, `Map`, `Unmap` |
| `IDXGISurface1` | `GetDC`, `ReleaseDC` |
| `IDXGISurface2` | `GetResource` |
| `IDXGISwapChain1` | `GetDesc1`, `GetFullscreenDesc`, `GetHwnd`, `GetCoreWindow`, `Present1`, `IsTemporaryMonoSupported`, `GetRestrictToOutput`, `SetBackgroundColor`, `GetBackgroundColor`, `SetRotation`, `GetRotation` |
| `IDXGISwapChain2` | `SetSourceSize`, `GetSourceSize`, `SetMaximumFrameLatency`, `GetMaximumFrameLatency`, `GetFrameLatencyWaitableObject`, `SetMatrixTransform`, `GetMatrixTransform` |
| `IDXGISwapChain3` | `GetCurrentBackBufferIndex`, `CheckColorSpaceSupport`, `SetColorSpace1`, `ResizeBuffers1` |
| `IDXGISwapChain4` | `SetHDRMetaData` |
| `IDXGISwapChainMedia` | `GetFrameStatisticsMedia`, `SetPresentDuration`, `CheckPresentDurationSupport` |

</details>

<details>
<summary>DXCore (23 methods)</summary>

| Interface | Methods |
| --- | --- |
| `IDXCoreAdapter` | `IsValid`, `IsAttributeSupported`, `IsPropertySupported`, `GetProperty`, `GetPropertySize`, `IsQueryStateSupported`, `QueryState`, `IsSetStateSupported`, `SetState`, `GetFactory` |
| `IDXCoreAdapter1` | `GetPropertyWithInput` |
| `IDXCoreAdapterFactory` | `CreateAdapterList`, `GetAdapterByLuid`, `IsNotificationTypeSupported`, `RegisterEventNotification`, `UnregisterEventNotification` |
| `IDXCoreAdapterFactory1` | `CreateAdapterListByWorkload` |
| `IDXCoreAdapterList` | `GetAdapter`, `GetAdapterCount`, `IsStale`, `GetFactory`, `Sort`, `IsAdapterPreferenceSupported` |

</details>

<details>
<summary>Shader tools (134 methods)</summary>

| Interface | Methods |
| --- | --- |
| `ID3D10Blob` | `GetBufferPointer`, `GetBufferSize` |
| `ID3DDestructionNotifier` | `RegisterDestructionCallback`, `UnregisterDestructionCallback` |
| `ID3DInclude` | `Open`, `Close` |
| `IDxcAssembler` | `AssembleToContainer` |
| `IDxcBlob` | `GetBufferPointer`, `GetBufferSize` |
| `IDxcBlobEncoding` | `GetEncoding` |
| `IDxcBlobUtf8` | `GetStringPointer`, `GetStringLength` |
| `IDxcBlobWide` | `GetStringPointer`, `GetStringLength` |
| `IDxcCompiler` | `Compile`, `Preprocess`, `Disassemble` |
| `IDxcCompiler2` | `CompileWithDebug` |
| `IDxcCompiler3` | `Compile`, `Disassemble` |
| `IDxcCompilerArgs` | `GetArguments`, `GetCount`, `AddArguments`, `AddArgumentsUTF8`, `AddDefines` |
| `IDxcContainerBuilder` | `Load`, `AddPart`, `RemovePart`, `SerializeContainer` |
| `IDxcContainerReflection` | `Load`, `GetPartCount`, `GetPartKind`, `GetPartContent`, `FindFirstPartKind`, `GetPartReflection` |
| `IDxcExtraOutputs` | `GetOutputCount`, `GetOutput` |
| `IDxcIncludeHandler` | `LoadSource` |
| `IDxcLibrary` | `SetMalloc`, `CreateBlobFromBlob`, `CreateBlobFromFile`, `CreateBlobWithEncodingFromPinned`, `CreateBlobWithEncodingOnHeapCopy`, `CreateBlobWithEncodingOnMalloc`, `CreateIncludeHandler`, `CreateStreamFromBlobReadOnly`, `GetBlobAsUtf8`, `GetBlobAsWide` |
| `IDxcLinker` | `RegisterLibrary`, `Link` |
| `IDxcOperationResult` | `GetStatus`, `GetResult`, `GetErrorBuffer` |
| `IDxcOptimizer` | `GetAvailablePassCount`, `GetAvailablePass`, `RunOptimizer` |
| `IDxcOptimizerPass` | `GetOptionName`, `GetDescription`, `GetOptionArgCount`, `GetOptionArgName`, `GetOptionArgDescription` |
| `IDxcPdbUtils` | `Load`, `GetSourceCount`, `GetSource`, `GetSourceName`, `GetFlagCount`, `GetFlag`, `GetArgCount`, `GetArg`, `GetArgPairCount`, `GetArgPair`, `GetDefineCount`, `GetDefine`, `GetTargetProfile`, `GetEntryPoint`, `GetMainFileName`, `GetHash`, `GetName`, `IsFullPDB`, `GetFullPDB`, `GetVersionInfo`, `SetCompiler`, `CompileForFullPDB`, `OverrideArgs`, `OverrideRootSignature` |
| `IDxcPdbUtils2` | `Load`, `GetSourceCount`, `GetSource`, `GetSourceName`, `GetLibraryPDBCount`, `GetLibraryPDB`, `GetFlagCount`, `GetFlag`, `GetArgCount`, `GetArg`, `GetArgPairCount`, `GetArgPair`, `GetDefineCount`, `GetDefine`, `GetTargetProfile`, `GetEntryPoint`, `GetMainFileName`, `GetHash`, `GetName`, `GetVersionInfo`, `GetCustomToolchainID`, `GetCustomToolchainData`, `GetWholeDxil`, `IsFullPDB`, `IsPDBRef` |
| `IDxcResult` | `HasOutput`, `GetOutput`, `GetNumOutputs`, `GetOutputByIndex`, `PrimaryOutput` |
| `IDxcUtils` | `CreateBlobFromBlob`, `CreateBlobFromPinned`, `MoveToBlob`, `CreateBlob`, `LoadFile`, `CreateReadOnlyStreamFromBlob`, `CreateDefaultIncludeHandler`, `GetBlobAsUtf8`, `GetBlobAsWide`, `GetDxilContainerPart`, `CreateReflection`, `BuildArguments`, `GetPDBContents` |
| `IDxcValidator` | `Validate` |
| `IDxcValidator2` | `ValidateWithDebug` |
| `IDxcVersionInfo` | `GetVersion`, `GetFlags` |
| `IDxcVersionInfo2` | `GetCommitInfo` |
| `IDxcVersionInfo3` | `GetCustomVersionString` |

</details>

## OpenGL extensions

The provider advertises none of these 623 registry extensions. There are
1,928 distinct unresolved commands exclusive to extensions in this API.
The tables include missing names shared with other extensions or versions.
Counts apply to each extension separately. A zero in the missing column
still leaves tokens, limits, behavior and discovery to verify.

<details>
<summary>AMD (14 extensions)</summary>

| Extension | Missing / listed | Unresolved command names |
| --- | ---: | --- |
| `GL_AMD_debug_output` | 4/4 | `glDebugMessageEnableAMD`, `glDebugMessageInsertAMD`, `glDebugMessageCallbackAMD`, `glGetDebugMessageLogAMD` |
| `GL_AMD_draw_buffers_blend` | 4/4 | `glBlendFuncIndexedAMD`, `glBlendFuncSeparateIndexedAMD`, `glBlendEquationIndexedAMD`, `glBlendEquationSeparateIndexedAMD` |
| `GL_AMD_framebuffer_multisample_advanced` | 2/2 | `glRenderbufferStorageMultisampleAdvancedAMD`, `glNamedRenderbufferStorageMultisampleAdvancedAMD` |
| `GL_AMD_framebuffer_sample_positions` | 4/4 | `glFramebufferSamplePositionsfvAMD`, `glNamedFramebufferSamplePositionsfvAMD`, `glGetFramebufferParameterfvAMD`, `glGetNamedFramebufferParameterfvAMD` |
| `GL_AMD_gpu_shader_int64` | 34/34 | `glUniform1i64NV`, `glUniform2i64NV`, `glUniform3i64NV`, `glUniform4i64NV`, `glUniform1i64vNV`, `glUniform2i64vNV`, `glUniform3i64vNV`, `glUniform4i64vNV`, `glUniform1ui64NV`, `glUniform2ui64NV`, `glUniform3ui64NV`, `glUniform4ui64NV`, `glUniform1ui64vNV`, `glUniform2ui64vNV`, `glUniform3ui64vNV`, `glUniform4ui64vNV`, `glGetUniformi64vNV`, `glGetUniformui64vNV`, `glProgramUniform1i64NV`, `glProgramUniform2i64NV`, `glProgramUniform3i64NV`, `glProgramUniform4i64NV`, `glProgramUniform1i64vNV`, `glProgramUniform2i64vNV`, `glProgramUniform3i64vNV`, `glProgramUniform4i64vNV`, `glProgramUniform1ui64NV`, `glProgramUniform2ui64NV`, `glProgramUniform3ui64NV`, `glProgramUniform4ui64NV`, `glProgramUniform1ui64vNV`, `glProgramUniform2ui64vNV`, `glProgramUniform3ui64vNV`, `glProgramUniform4ui64vNV` |
| `GL_AMD_interleaved_elements` | 1/1 | `glVertexAttribParameteriAMD` |
| `GL_AMD_multi_draw_indirect` | 2/2 | `glMultiDrawArraysIndirectAMD`, `glMultiDrawElementsIndirectAMD` |
| `GL_AMD_name_gen_delete` | 3/3 | `glGenNamesAMD`, `glDeleteNamesAMD`, `glIsNameAMD` |
| `GL_AMD_occlusion_query_event` | 1/1 | `glQueryObjectParameteruiAMD` |
| `GL_AMD_performance_monitor` | 11/11 | `glGetPerfMonitorGroupsAMD`, `glGetPerfMonitorCountersAMD`, `glGetPerfMonitorGroupStringAMD`, `glGetPerfMonitorCounterStringAMD`, `glGetPerfMonitorCounterInfoAMD`, `glGenPerfMonitorsAMD`, `glDeletePerfMonitorsAMD`, `glSelectPerfMonitorCountersAMD`, `glBeginPerfMonitorAMD`, `glEndPerfMonitorAMD`, `glGetPerfMonitorCounterDataAMD` |
| `GL_AMD_sample_positions` | 1/1 | `glSetMultisamplefvAMD` |
| `GL_AMD_sparse_texture` | 2/2 | `glTexStorageSparseAMD`, `glTextureStorageSparseAMD` |
| `GL_AMD_stencil_operation_extended` | 1/1 | `glStencilOpValueAMD` |
| `GL_AMD_vertex_shader_tessellator` | 2/2 | `glTessellationFactorAMD`, `glTessellationModeAMD` |

</details>

<details>
<summary>ARB (89 extensions)</summary>

| Extension | Missing / listed | Unresolved command names |
| --- | ---: | --- |
| `GL_ARB_ES2_compatibility` | 5/5 | `glReleaseShaderCompiler`, `glShaderBinary`, `glGetShaderPrecisionFormat`, `glDepthRangef`, `glClearDepthf` |
| `GL_ARB_ES3_1_compatibility` | 1/1 | `glMemoryBarrierByRegion` |
| `GL_ARB_ES3_2_compatibility` | 1/1 | `glPrimitiveBoundingBoxARB` |
| `GL_ARB_base_instance` | 3/3 | `glDrawArraysInstancedBaseInstance`, `glDrawElementsInstancedBaseInstance`, `glDrawElementsInstancedBaseVertexBaseInstance` |
| `GL_ARB_bindless_texture` | 16/16 | `glGetTextureHandleARB`, `glGetTextureSamplerHandleARB`, `glMakeTextureHandleResidentARB`, `glMakeTextureHandleNonResidentARB`, `glGetImageHandleARB`, `glMakeImageHandleResidentARB`, `glMakeImageHandleNonResidentARB`, `glUniformHandleui64ARB`, `glUniformHandleui64vARB`, `glProgramUniformHandleui64ARB`, `glProgramUniformHandleui64vARB`, `glIsTextureHandleResidentARB`, `glIsImageHandleResidentARB`, `glVertexAttribL1ui64ARB`, `glVertexAttribL1ui64vARB`, `glGetVertexAttribLui64vARB` |
| `GL_ARB_blend_func_extended` | 2/2 | `glBindFragDataLocationIndexed`, `glGetFragDataIndex` |
| `GL_ARB_buffer_storage` | 1/1 | `glBufferStorage` |
| `GL_ARB_cl_event` | 1/1 | `glCreateSyncFromCLeventARB` |
| `GL_ARB_clear_buffer_object` | 2/2 | `glClearBufferData`, `glClearBufferSubData` |
| `GL_ARB_clear_texture` | 2/2 | `glClearTexImage`, `glClearTexSubImage` |
| `GL_ARB_clip_control` | 1/1 | `glClipControl` |
| `GL_ARB_color_buffer_float` | 1/1 | `glClampColorARB` |
| `GL_ARB_compute_shader` | 2/2 | `glDispatchCompute`, `glDispatchComputeIndirect` |
| `GL_ARB_compute_variable_group_size` | 1/1 | `glDispatchComputeGroupSizeARB` |
| `GL_ARB_copy_buffer` | 0/1 | All listed names resolve |
| `GL_ARB_copy_image` | 1/1 | `glCopyImageSubData` |
| `GL_ARB_debug_output` | 4/4 | `glDebugMessageControlARB`, `glDebugMessageInsertARB`, `glDebugMessageCallbackARB`, `glGetDebugMessageLogARB` |
| `GL_ARB_direct_state_access` | 97/97 | `glCreateTransformFeedbacks`, `glTransformFeedbackBufferBase`, `glTransformFeedbackBufferRange`, `glGetTransformFeedbackiv`, `glGetTransformFeedbacki_v`, `glGetTransformFeedbacki64_v`, `glCreateBuffers`, `glNamedBufferStorage`, `glNamedBufferData`, `glNamedBufferSubData`, `glCopyNamedBufferSubData`, `glClearNamedBufferData`, `glClearNamedBufferSubData`, `glMapNamedBuffer`, `glMapNamedBufferRange`, `glUnmapNamedBuffer`, `glFlushMappedNamedBufferRange`, `glGetNamedBufferParameteriv`, `glGetNamedBufferParameteri64v`, `glGetNamedBufferPointerv`, `glGetNamedBufferSubData`, `glCreateFramebuffers`, `glNamedFramebufferRenderbuffer`, `glNamedFramebufferParameteri`, `glNamedFramebufferTexture`, `glNamedFramebufferTextureLayer`, `glNamedFramebufferDrawBuffer`, `glNamedFramebufferDrawBuffers`, `glNamedFramebufferReadBuffer`, `glInvalidateNamedFramebufferData`, `glInvalidateNamedFramebufferSubData`, `glClearNamedFramebufferiv`, `glClearNamedFramebufferuiv`, `glClearNamedFramebufferfv`, `glClearNamedFramebufferfi`, `glBlitNamedFramebuffer`, `glCheckNamedFramebufferStatus`, `glGetNamedFramebufferParameteriv`, `glGetNamedFramebufferAttachmentParameteriv`, `glCreateRenderbuffers`, `glNamedRenderbufferStorage`, `glNamedRenderbufferStorageMultisample`, `glGetNamedRenderbufferParameteriv`, `glCreateTextures`, `glTextureBuffer`, `glTextureBufferRange`, `glTextureStorage1D`, `glTextureStorage2D`, `glTextureStorage3D`, `glTextureStorage2DMultisample`, `glTextureStorage3DMultisample`, `glTextureSubImage1D`, `glTextureSubImage2D`, `glTextureSubImage3D`, `glCompressedTextureSubImage1D`, `glCompressedTextureSubImage2D`, `glCompressedTextureSubImage3D`, `glCopyTextureSubImage1D`, `glCopyTextureSubImage2D`, `glCopyTextureSubImage3D`, `glTextureParameterf`, `glTextureParameterfv`, `glTextureParameteri`, `glTextureParameterIiv`, `glTextureParameterIuiv`, `glTextureParameteriv`, `glGenerateTextureMipmap`, `glBindTextureUnit`, `glGetTextureImage`, `glGetCompressedTextureImage`, `glGetTextureLevelParameterfv`, `glGetTextureLevelParameteriv`, `glGetTextureParameterfv`, `glGetTextureParameterIiv`, `glGetTextureParameterIuiv`, `glGetTextureParameteriv`, `glCreateVertexArrays`, `glDisableVertexArrayAttrib`, `glEnableVertexArrayAttrib`, `glVertexArrayElementBuffer`, `glVertexArrayVertexBuffer`, `glVertexArrayVertexBuffers`, `glVertexArrayAttribBinding`, `glVertexArrayAttribFormat`, `glVertexArrayAttribIFormat`, `glVertexArrayAttribLFormat`, `glVertexArrayBindingDivisor`, `glGetVertexArrayiv`, `glGetVertexArrayIndexediv`, `glGetVertexArrayIndexed64iv`, `glCreateSamplers`, `glCreateProgramPipelines`, `glCreateQueries`, `glGetQueryBufferObjecti64v`, `glGetQueryBufferObjectiv`, `glGetQueryBufferObjectui64v`, `glGetQueryBufferObjectuiv` |
| `GL_ARB_draw_buffers` | 0/1 | All listed names resolve |
| `GL_ARB_draw_buffers_blend` | 4/4 | `glBlendEquationiARB`, `glBlendEquationSeparateiARB`, `glBlendFunciARB`, `glBlendFuncSeparateiARB` |
| `GL_ARB_draw_elements_base_vertex` | 4/4 | `glDrawElementsBaseVertex`, `glDrawRangeElementsBaseVertex`, `glDrawElementsInstancedBaseVertex`, `glMultiDrawElementsBaseVertex` |
| `GL_ARB_draw_indirect` | 2/2 | `glDrawArraysIndirect`, `glDrawElementsIndirect` |
| `GL_ARB_draw_instanced` | 0/2 | All listed names resolve |
| `GL_ARB_fragment_program` | 19/19 | `glProgramStringARB`, `glBindProgramARB`, `glDeleteProgramsARB`, `glGenProgramsARB`, `glProgramEnvParameter4dARB`, `glProgramEnvParameter4dvARB`, `glProgramEnvParameter4fARB`, `glProgramEnvParameter4fvARB`, `glProgramLocalParameter4dARB`, `glProgramLocalParameter4dvARB`, `glProgramLocalParameter4fARB`, `glProgramLocalParameter4fvARB`, `glGetProgramEnvParameterdvARB`, `glGetProgramEnvParameterfvARB`, `glGetProgramLocalParameterdvARB`, `glGetProgramLocalParameterfvARB`, `glGetProgramivARB`, `glGetProgramStringARB`, `glIsProgramARB` |
| `GL_ARB_framebuffer_no_attachments` | 2/2 | `glFramebufferParameteri`, `glGetFramebufferParameteriv` |
| `GL_ARB_framebuffer_object` | 4/20 | `glFramebufferTexture1D`, `glFramebufferTexture3D`, `glRenderbufferStorageMultisample`, `glFramebufferTextureLayer` |
| `GL_ARB_geometry_shader4` | 4/4 | `glProgramParameteriARB`, `glFramebufferTextureARB`, `glFramebufferTextureLayerARB`, `glFramebufferTextureFaceARB` |
| `GL_ARB_get_program_binary` | 3/3 | `glGetProgramBinary`, `glProgramBinary`, `glProgramParameteri` |
| `GL_ARB_get_texture_sub_image` | 2/2 | `glGetTextureSubImage`, `glGetCompressedTextureSubImage` |
| `GL_ARB_gl_spirv` | 1/1 | `glSpecializeShaderARB` |
| `GL_ARB_gpu_shader_fp64` | 18/18 | `glUniform1d`, `glUniform2d`, `glUniform3d`, `glUniform4d`, `glUniform1dv`, `glUniform2dv`, `glUniform3dv`, `glUniform4dv`, `glUniformMatrix2dv`, `glUniformMatrix3dv`, `glUniformMatrix4dv`, `glUniformMatrix2x3dv`, `glUniformMatrix2x4dv`, `glUniformMatrix3x2dv`, `glUniformMatrix3x4dv`, `glUniformMatrix4x2dv`, `glUniformMatrix4x3dv`, `glGetUniformdv` |
| `GL_ARB_gpu_shader_int64` | 36/36 | `glUniform1i64ARB`, `glUniform2i64ARB`, `glUniform3i64ARB`, `glUniform4i64ARB`, `glUniform1i64vARB`, `glUniform2i64vARB`, `glUniform3i64vARB`, `glUniform4i64vARB`, `glUniform1ui64ARB`, `glUniform2ui64ARB`, `glUniform3ui64ARB`, `glUniform4ui64ARB`, `glUniform1ui64vARB`, `glUniform2ui64vARB`, `glUniform3ui64vARB`, `glUniform4ui64vARB`, `glGetUniformi64vARB`, `glGetUniformui64vARB`, `glGetnUniformi64vARB`, `glGetnUniformui64vARB`, `glProgramUniform1i64ARB`, `glProgramUniform2i64ARB`, `glProgramUniform3i64ARB`, `glProgramUniform4i64ARB`, `glProgramUniform1i64vARB`, `glProgramUniform2i64vARB`, `glProgramUniform3i64vARB`, `glProgramUniform4i64vARB`, `glProgramUniform1ui64ARB`, `glProgramUniform2ui64ARB`, `glProgramUniform3ui64ARB`, `glProgramUniform4ui64ARB`, `glProgramUniform1ui64vARB`, `glProgramUniform2ui64vARB`, `glProgramUniform3ui64vARB`, `glProgramUniform4ui64vARB` |
| `GL_ARB_imaging` | 32/34 | `glColorTable`, `glColorTableParameterfv`, `glColorTableParameteriv`, `glCopyColorTable`, `glGetColorTable`, `glGetColorTableParameterfv`, `glGetColorTableParameteriv`, `glColorSubTable`, `glCopyColorSubTable`, `glConvolutionFilter1D`, `glConvolutionFilter2D`, `glConvolutionParameterf`, `glConvolutionParameterfv`, `glConvolutionParameteri`, `glConvolutionParameteriv`, `glCopyConvolutionFilter1D`, `glCopyConvolutionFilter2D`, `glGetConvolutionFilter`, `glGetConvolutionParameterfv`, `glGetConvolutionParameteriv`, `glGetSeparableFilter`, `glSeparableFilter2D`, `glGetHistogram`, `glGetHistogramParameterfv`, `glGetHistogramParameteriv`, `glGetMinmax`, `glGetMinmaxParameterfv`, `glGetMinmaxParameteriv`, `glHistogram`, `glMinmax`, `glResetHistogram`, `glResetMinmax` |
| `GL_ARB_indirect_parameters` | 2/2 | `glMultiDrawArraysIndirectCountARB`, `glMultiDrawElementsIndirectCountARB` |
| `GL_ARB_instanced_arrays` | 0/1 | All listed names resolve |
| `GL_ARB_internalformat_query` | 1/1 | `glGetInternalformativ` |
| `GL_ARB_internalformat_query2` | 1/1 | `glGetInternalformati64v` |
| `GL_ARB_invalidate_subdata` | 6/6 | `glInvalidateTexSubImage`, `glInvalidateTexImage`, `glInvalidateBufferSubData`, `glInvalidateBufferData`, `glInvalidateFramebuffer`, `glInvalidateSubFramebuffer` |
| `GL_ARB_map_buffer_range` | 0/2 | All listed names resolve |
| `GL_ARB_matrix_palette` | 5/5 | `glCurrentPaletteMatrixARB`, `glMatrixIndexubvARB`, `glMatrixIndexusvARB`, `glMatrixIndexuivARB`, `glMatrixIndexPointerARB` |
| `GL_ARB_multi_bind` | 6/6 | `glBindBuffersBase`, `glBindBuffersRange`, `glBindTextures`, `glBindSamplers`, `glBindImageTextures`, `glBindVertexBuffers` |
| `GL_ARB_multi_draw_indirect` | 2/2 | `glMultiDrawArraysIndirect`, `glMultiDrawElementsIndirect` |
| `GL_ARB_multisample` | 1/1 | `glSampleCoverageARB` |
| `GL_ARB_multitexture` | 34/34 | `glActiveTextureARB`, `glClientActiveTextureARB`, `glMultiTexCoord1dARB`, `glMultiTexCoord1dvARB`, `glMultiTexCoord1fARB`, `glMultiTexCoord1fvARB`, `glMultiTexCoord1iARB`, `glMultiTexCoord1ivARB`, `glMultiTexCoord1sARB`, `glMultiTexCoord1svARB`, `glMultiTexCoord2dARB`, `glMultiTexCoord2dvARB`, `glMultiTexCoord2fARB`, `glMultiTexCoord2fvARB`, `glMultiTexCoord2iARB`, `glMultiTexCoord2ivARB`, `glMultiTexCoord2sARB`, `glMultiTexCoord2svARB`, `glMultiTexCoord3dARB`, `glMultiTexCoord3dvARB`, `glMultiTexCoord3fARB`, `glMultiTexCoord3fvARB`, `glMultiTexCoord3iARB`, `glMultiTexCoord3ivARB`, `glMultiTexCoord3sARB`, `glMultiTexCoord3svARB`, `glMultiTexCoord4dARB`, `glMultiTexCoord4dvARB`, `glMultiTexCoord4fARB`, `glMultiTexCoord4fvARB`, `glMultiTexCoord4iARB`, `glMultiTexCoord4ivARB`, `glMultiTexCoord4sARB`, `glMultiTexCoord4svARB` |
| `GL_ARB_occlusion_query` | 8/8 | `glGenQueriesARB`, `glDeleteQueriesARB`, `glIsQueryARB`, `glBeginQueryARB`, `glEndQueryARB`, `glGetQueryivARB`, `glGetQueryObjectivARB`, `glGetQueryObjectuivARB` |
| `GL_ARB_parallel_shader_compile` | 1/1 | `glMaxShaderCompilerThreadsARB` |
| `GL_ARB_point_parameters` | 2/2 | `glPointParameterfARB`, `glPointParameterfvARB` |
| `GL_ARB_polygon_offset_clamp` | 1/1 | `glPolygonOffsetClamp` |
| `GL_ARB_program_interface_query` | 6/6 | `glGetProgramInterfaceiv`, `glGetProgramResourceIndex`, `glGetProgramResourceName`, `glGetProgramResourceiv`, `glGetProgramResourceLocation`, `glGetProgramResourceLocationIndex` |
| `GL_ARB_provoking_vertex` | 1/1 | `glProvokingVertex` |
| `GL_ARB_robustness` | 20/20 | `glGetGraphicsResetStatusARB`, `glGetnTexImageARB`, `glReadnPixelsARB`, `glGetnCompressedTexImageARB`, `glGetnUniformfvARB`, `glGetnUniformivARB`, `glGetnUniformuivARB`, `glGetnUniformdvARB`, `glGetnMapdvARB`, `glGetnMapfvARB`, `glGetnMapivARB`, `glGetnPixelMapfvARB`, `glGetnPixelMapuivARB`, `glGetnPixelMapusvARB`, `glGetnPolygonStippleARB`, `glGetnColorTableARB`, `glGetnConvolutionFilterARB`, `glGetnSeparableFilterARB`, `glGetnHistogramARB`, `glGetnMinmaxARB` |
| `GL_ARB_sample_locations` | 3/3 | `glFramebufferSampleLocationsfvARB`, `glNamedFramebufferSampleLocationsfvARB`, `glEvaluateDepthValuesARB` |
| `GL_ARB_sample_shading` | 1/1 | `glMinSampleShadingARB` |
| `GL_ARB_sampler_objects` | 14/14 | `glGenSamplers`, `glDeleteSamplers`, `glIsSampler`, `glBindSampler`, `glSamplerParameteri`, `glSamplerParameteriv`, `glSamplerParameterf`, `glSamplerParameterfv`, `glSamplerParameterIiv`, `glSamplerParameterIuiv`, `glGetSamplerParameteriv`, `glGetSamplerParameterIiv`, `glGetSamplerParameterfv`, `glGetSamplerParameterIuiv` |
| `GL_ARB_separate_shader_objects` | 61/61 | `glUseProgramStages`, `glActiveShaderProgram`, `glCreateShaderProgramv`, `glBindProgramPipeline`, `glDeleteProgramPipelines`, `glGenProgramPipelines`, `glIsProgramPipeline`, `glGetProgramPipelineiv`, `glProgramParameteri`, `glProgramUniform1i`, `glProgramUniform1iv`, `glProgramUniform1f`, `glProgramUniform1fv`, `glProgramUniform1d`, `glProgramUniform1dv`, `glProgramUniform1ui`, `glProgramUniform1uiv`, `glProgramUniform2i`, `glProgramUniform2iv`, `glProgramUniform2f`, `glProgramUniform2fv`, `glProgramUniform2d`, `glProgramUniform2dv`, `glProgramUniform2ui`, `glProgramUniform2uiv`, `glProgramUniform3i`, `glProgramUniform3iv`, `glProgramUniform3f`, `glProgramUniform3fv`, `glProgramUniform3d`, `glProgramUniform3dv`, `glProgramUniform3ui`, `glProgramUniform3uiv`, `glProgramUniform4i`, `glProgramUniform4iv`, `glProgramUniform4f`, `glProgramUniform4fv`, `glProgramUniform4d`, `glProgramUniform4dv`, `glProgramUniform4ui`, `glProgramUniform4uiv`, `glProgramUniformMatrix2fv`, `glProgramUniformMatrix3fv`, `glProgramUniformMatrix4fv`, `glProgramUniformMatrix2dv`, `glProgramUniformMatrix3dv`, `glProgramUniformMatrix4dv`, `glProgramUniformMatrix2x3fv`, `glProgramUniformMatrix3x2fv`, `glProgramUniformMatrix2x4fv`, `glProgramUniformMatrix4x2fv`, `glProgramUniformMatrix3x4fv`, `glProgramUniformMatrix4x3fv`, `glProgramUniformMatrix2x3dv`, `glProgramUniformMatrix3x2dv`, `glProgramUniformMatrix2x4dv`, `glProgramUniformMatrix4x2dv`, `glProgramUniformMatrix3x4dv`, `glProgramUniformMatrix4x3dv`, `glValidateProgramPipeline`, `glGetProgramPipelineInfoLog` |
| `GL_ARB_shader_atomic_counters` | 1/1 | `glGetActiveAtomicCounterBufferiv` |
| `GL_ARB_shader_image_load_store` | 2/2 | `glBindImageTexture`, `glMemoryBarrier` |
| `GL_ARB_shader_objects` | 39/39 | `glDeleteObjectARB`, `glGetHandleARB`, `glDetachObjectARB`, `glCreateShaderObjectARB`, `glShaderSourceARB`, `glCompileShaderARB`, `glCreateProgramObjectARB`, `glAttachObjectARB`, `glLinkProgramARB`, `glUseProgramObjectARB`, `glValidateProgramARB`, `glUniform1fARB`, `glUniform2fARB`, `glUniform3fARB`, `glUniform4fARB`, `glUniform1iARB`, `glUniform2iARB`, `glUniform3iARB`, `glUniform4iARB`, `glUniform1fvARB`, `glUniform2fvARB`, `glUniform3fvARB`, `glUniform4fvARB`, `glUniform1ivARB`, `glUniform2ivARB`, `glUniform3ivARB`, `glUniform4ivARB`, `glUniformMatrix2fvARB`, `glUniformMatrix3fvARB`, `glUniformMatrix4fvARB`, `glGetObjectParameterfvARB`, `glGetObjectParameterivARB`, `glGetInfoLogARB`, `glGetAttachedObjectsARB`, `glGetUniformLocationARB`, `glGetActiveUniformARB`, `glGetUniformfvARB`, `glGetUniformivARB`, `glGetShaderSourceARB` |
| `GL_ARB_shader_storage_buffer_object` | 1/1 | `glShaderStorageBlockBinding` |
| `GL_ARB_shader_subroutine` | 8/8 | `glGetSubroutineUniformLocation`, `glGetSubroutineIndex`, `glGetActiveSubroutineUniformiv`, `glGetActiveSubroutineUniformName`, `glGetActiveSubroutineName`, `glUniformSubroutinesuiv`, `glGetUniformSubroutineuiv`, `glGetProgramStageiv` |
| `GL_ARB_shading_language_include` | 6/6 | `glNamedStringARB`, `glDeleteNamedStringARB`, `glCompileShaderIncludeARB`, `glIsNamedStringARB`, `glGetNamedStringARB`, `glGetNamedStringivARB` |
| `GL_ARB_sparse_buffer` | 3/3 | `glBufferPageCommitmentARB`, `glNamedBufferPageCommitmentEXT`, `glNamedBufferPageCommitmentARB` |
| `GL_ARB_sparse_texture` | 1/1 | `glTexPageCommitmentARB` |
| `GL_ARB_sync` | 7/7 | `glFenceSync`, `glIsSync`, `glDeleteSync`, `glClientWaitSync`, `glWaitSync`, `glGetInteger64v`, `glGetSynciv` |
| `GL_ARB_tessellation_shader` | 2/2 | `glPatchParameteri`, `glPatchParameterfv` |
| `GL_ARB_texture_barrier` | 1/1 | `glTextureBarrier` |
| `GL_ARB_texture_buffer_object` | 1/1 | `glTexBufferARB` |
| `GL_ARB_texture_buffer_range` | 1/1 | `glTexBufferRange` |
| `GL_ARB_texture_compression` | 4/7 | `glCompressedTexImage3DARB`, `glCompressedTexImage1DARB`, `glCompressedTexSubImage3DARB`, `glCompressedTexSubImage1DARB` |
| `GL_ARB_texture_multisample` | 4/4 | `glTexImage2DMultisample`, `glTexImage3DMultisample`, `glGetMultisamplefv`, `glSampleMaski` |
| `GL_ARB_texture_storage` | 3/3 | `glTexStorage1D`, `glTexStorage2D`, `glTexStorage3D` |
| `GL_ARB_texture_storage_multisample` | 2/2 | `glTexStorage2DMultisample`, `glTexStorage3DMultisample` |
| `GL_ARB_texture_view` | 1/1 | `glTextureView` |
| `GL_ARB_timer_query` | 3/3 | `glQueryCounter`, `glGetQueryObjecti64v`, `glGetQueryObjectui64v` |
| `GL_ARB_transform_feedback2` | 7/7 | `glBindTransformFeedback`, `glDeleteTransformFeedbacks`, `glGenTransformFeedbacks`, `glIsTransformFeedback`, `glPauseTransformFeedback`, `glResumeTransformFeedback`, `glDrawTransformFeedback` |
| `GL_ARB_transform_feedback3` | 4/4 | `glDrawTransformFeedbackStream`, `glBeginQueryIndexed`, `glEndQueryIndexed`, `glGetQueryIndexediv` |
| `GL_ARB_transform_feedback_instanced` | 2/2 | `glDrawTransformFeedbackInstanced`, `glDrawTransformFeedbackStreamInstanced` |
| `GL_ARB_transpose_matrix` | 4/4 | `glLoadTransposeMatrixfARB`, `glLoadTransposeMatrixdARB`, `glMultTransposeMatrixfARB`, `glMultTransposeMatrixdARB` |
| `GL_ARB_uniform_buffer_object` | 0/10 | All listed names resolve |
| `GL_ARB_vertex_array_object` | 0/4 | All listed names resolve |
| `GL_ARB_vertex_attrib_64bit` | 10/10 | `glVertexAttribL1d`, `glVertexAttribL2d`, `glVertexAttribL3d`, `glVertexAttribL4d`, `glVertexAttribL1dv`, `glVertexAttribL2dv`, `glVertexAttribL3dv`, `glVertexAttribL4dv`, `glVertexAttribLPointer`, `glGetVertexAttribLdv` |
| `GL_ARB_vertex_attrib_binding` | 6/6 | `glBindVertexBuffer`, `glVertexAttribFormat`, `glVertexAttribIFormat`, `glVertexAttribLFormat`, `glVertexAttribBinding`, `glVertexBindingDivisor` |
| `GL_ARB_vertex_blend` | 10/10 | `glWeightbvARB`, `glWeightsvARB`, `glWeightivARB`, `glWeightfvARB`, `glWeightdvARB`, `glWeightubvARB`, `glWeightusvARB`, `glWeightuivARB`, `glWeightPointerARB`, `glVertexBlendARB` |
| `GL_ARB_vertex_buffer_object` | 11/11 | `glBindBufferARB`, `glDeleteBuffersARB`, `glGenBuffersARB`, `glIsBufferARB`, `glBufferDataARB`, `glBufferSubDataARB`, `glGetBufferSubDataARB`, `glMapBufferARB`, `glUnmapBufferARB`, `glGetBufferParameterivARB`, `glGetBufferPointervARB` |
| `GL_ARB_vertex_program` | 62/62 | `glVertexAttrib1dARB`, `glVertexAttrib1dvARB`, `glVertexAttrib1fARB`, `glVertexAttrib1fvARB`, `glVertexAttrib1sARB`, `glVertexAttrib1svARB`, `glVertexAttrib2dARB`, `glVertexAttrib2dvARB`, `glVertexAttrib2fARB`, `glVertexAttrib2fvARB`, `glVertexAttrib2sARB`, `glVertexAttrib2svARB`, `glVertexAttrib3dARB`, `glVertexAttrib3dvARB`, `glVertexAttrib3fARB`, `glVertexAttrib3fvARB`, `glVertexAttrib3sARB`, `glVertexAttrib3svARB`, `glVertexAttrib4NbvARB`, `glVertexAttrib4NivARB`, `glVertexAttrib4NsvARB`, `glVertexAttrib4NubARB`, `glVertexAttrib4NubvARB`, `glVertexAttrib4NuivARB`, `glVertexAttrib4NusvARB`, `glVertexAttrib4bvARB`, `glVertexAttrib4dARB`, `glVertexAttrib4dvARB`, `glVertexAttrib4fARB`, `glVertexAttrib4fvARB`, `glVertexAttrib4ivARB`, `glVertexAttrib4sARB`, `glVertexAttrib4svARB`, `glVertexAttrib4ubvARB`, `glVertexAttrib4uivARB`, `glVertexAttrib4usvARB`, `glVertexAttribPointerARB`, `glEnableVertexAttribArrayARB`, `glDisableVertexAttribArrayARB`, `glProgramStringARB`, `glBindProgramARB`, `glDeleteProgramsARB`, `glGenProgramsARB`, `glProgramEnvParameter4dARB`, `glProgramEnvParameter4dvARB`, `glProgramEnvParameter4fARB`, `glProgramEnvParameter4fvARB`, `glProgramLocalParameter4dARB`, `glProgramLocalParameter4dvARB`, `glProgramLocalParameter4fARB`, `glProgramLocalParameter4fvARB`, `glGetProgramEnvParameterdvARB`, `glGetProgramEnvParameterfvARB`, `glGetProgramLocalParameterdvARB`, `glGetProgramLocalParameterfvARB`, `glGetProgramivARB`, `glGetProgramStringARB`, `glGetVertexAttribdvARB`, `glGetVertexAttribfvARB`, `glGetVertexAttribivARB`, `glGetVertexAttribPointervARB`, `glIsProgramARB` |
| `GL_ARB_vertex_shader` | 46/46 | `glVertexAttrib1fARB`, `glVertexAttrib1sARB`, `glVertexAttrib1dARB`, `glVertexAttrib2fARB`, `glVertexAttrib2sARB`, `glVertexAttrib2dARB`, `glVertexAttrib3fARB`, `glVertexAttrib3sARB`, `glVertexAttrib3dARB`, `glVertexAttrib4fARB`, `glVertexAttrib4sARB`, `glVertexAttrib4dARB`, `glVertexAttrib4NubARB`, `glVertexAttrib1fvARB`, `glVertexAttrib1svARB`, `glVertexAttrib1dvARB`, `glVertexAttrib2fvARB`, `glVertexAttrib2svARB`, `glVertexAttrib2dvARB`, `glVertexAttrib3fvARB`, `glVertexAttrib3svARB`, `glVertexAttrib3dvARB`, `glVertexAttrib4fvARB`, `glVertexAttrib4svARB`, `glVertexAttrib4dvARB`, `glVertexAttrib4ivARB`, `glVertexAttrib4bvARB`, `glVertexAttrib4ubvARB`, `glVertexAttrib4usvARB`, `glVertexAttrib4uivARB`, `glVertexAttrib4NbvARB`, `glVertexAttrib4NsvARB`, `glVertexAttrib4NivARB`, `glVertexAttrib4NubvARB`, `glVertexAttrib4NusvARB`, `glVertexAttrib4NuivARB`, `glVertexAttribPointerARB`, `glEnableVertexAttribArrayARB`, `glDisableVertexAttribArrayARB`, `glBindAttribLocationARB`, `glGetActiveAttribARB`, `glGetAttribLocationARB`, `glGetVertexAttribdvARB`, `glGetVertexAttribfvARB`, `glGetVertexAttribivARB`, `glGetVertexAttribPointervARB` |
| `GL_ARB_vertex_type_2_10_10_10_rev` | 38/38 | `glVertexAttribP1ui`, `glVertexAttribP1uiv`, `glVertexAttribP2ui`, `glVertexAttribP2uiv`, `glVertexAttribP3ui`, `glVertexAttribP3uiv`, `glVertexAttribP4ui`, `glVertexAttribP4uiv`, `glVertexP2ui`, `glVertexP2uiv`, `glVertexP3ui`, `glVertexP3uiv`, `glVertexP4ui`, `glVertexP4uiv`, `glTexCoordP1ui`, `glTexCoordP1uiv`, `glTexCoordP2ui`, `glTexCoordP2uiv`, `glTexCoordP3ui`, `glTexCoordP3uiv`, `glTexCoordP4ui`, `glTexCoordP4uiv`, `glMultiTexCoordP1ui`, `glMultiTexCoordP1uiv`, `glMultiTexCoordP2ui`, `glMultiTexCoordP2uiv`, `glMultiTexCoordP3ui`, `glMultiTexCoordP3uiv`, `glMultiTexCoordP4ui`, `glMultiTexCoordP4uiv`, `glNormalP3ui`, `glNormalP3uiv`, `glColorP3ui`, `glColorP3uiv`, `glColorP4ui`, `glColorP4uiv`, `glSecondaryColorP3ui`, `glSecondaryColorP3uiv` |
| `GL_ARB_viewport_array` | 12/12 | `glViewportArrayv`, `glViewportIndexedf`, `glViewportIndexedfv`, `glScissorArrayv`, `glScissorIndexed`, `glScissorIndexedv`, `glDepthRangeArrayv`, `glDepthRangeIndexed`, `glGetFloati_v`, `glGetDoublei_v`, `glDepthRangeArraydvNV`, `glDepthRangeIndexeddNV` |
| `GL_ARB_window_pos` | 16/16 | `glWindowPos2dARB`, `glWindowPos2dvARB`, `glWindowPos2fARB`, `glWindowPos2fvARB`, `glWindowPos2iARB`, `glWindowPos2ivARB`, `glWindowPos2sARB`, `glWindowPos2svARB`, `glWindowPos3dARB`, `glWindowPos3dvARB`, `glWindowPos3fARB`, `glWindowPos3fvARB`, `glWindowPos3iARB`, `glWindowPos3ivARB`, `glWindowPos3sARB`, `glWindowPos3svARB` |

</details>

<details>
<summary>EXT (72 extensions)</summary>

| Extension | Missing / listed | Unresolved command names |
| --- | ---: | --- |
| `GL_EXT_EGL_image_storage` | 2/2 | `glEGLImageTargetTexStorageEXT`, `glEGLImageTargetTextureStorageEXT` |
| `GL_EXT_bindable_uniform` | 3/3 | `glUniformBufferEXT`, `glGetUniformBufferSizeEXT`, `glGetUniformOffsetEXT` |
| `GL_EXT_blend_color` | 1/1 | `glBlendColorEXT` |
| `GL_EXT_blend_equation_separate` | 1/1 | `glBlendEquationSeparateEXT` |
| `GL_EXT_blend_func_separate` | 1/1 | `glBlendFuncSeparateEXT` |
| `GL_EXT_blend_minmax` | 1/1 | `glBlendEquationEXT` |
| `GL_EXT_color_subtable` | 2/2 | `glColorSubTableEXT`, `glCopyColorSubTableEXT` |
| `GL_EXT_compiled_vertex_array` | 2/2 | `glLockArraysEXT`, `glUnlockArraysEXT` |
| `GL_EXT_convolution` | 13/13 | `glConvolutionFilter1DEXT`, `glConvolutionFilter2DEXT`, `glConvolutionParameterfEXT`, `glConvolutionParameterfvEXT`, `glConvolutionParameteriEXT`, `glConvolutionParameterivEXT`, `glCopyConvolutionFilter1DEXT`, `glCopyConvolutionFilter2DEXT`, `glGetConvolutionFilterEXT`, `glGetConvolutionParameterfvEXT`, `glGetConvolutionParameterivEXT`, `glGetSeparableFilterEXT`, `glSeparableFilter2DEXT` |
| `GL_EXT_coordinate_frame` | 22/22 | `glTangent3bEXT`, `glTangent3bvEXT`, `glTangent3dEXT`, `glTangent3dvEXT`, `glTangent3fEXT`, `glTangent3fvEXT`, `glTangent3iEXT`, `glTangent3ivEXT`, `glTangent3sEXT`, `glTangent3svEXT`, `glBinormal3bEXT`, `glBinormal3bvEXT`, `glBinormal3dEXT`, `glBinormal3dvEXT`, `glBinormal3fEXT`, `glBinormal3fvEXT`, `glBinormal3iEXT`, `glBinormal3ivEXT`, `glBinormal3sEXT`, `glBinormal3svEXT`, `glTangentPointerEXT`, `glBinormalPointerEXT` |
| `GL_EXT_copy_texture` | 5/5 | `glCopyTexImage1DEXT`, `glCopyTexImage2DEXT`, `glCopyTexSubImage1DEXT`, `glCopyTexSubImage2DEXT`, `glCopyTexSubImage3DEXT` |
| `GL_EXT_cull_vertex` | 2/2 | `glCullParameterdvEXT`, `glCullParameterfvEXT` |
| `GL_EXT_debug_label` | 2/2 | `glLabelObjectEXT`, `glGetObjectLabelEXT` |
| `GL_EXT_debug_marker` | 3/3 | `glInsertEventMarkerEXT`, `glPushGroupMarkerEXT`, `glPopGroupMarkerEXT` |
| `GL_EXT_depth_bounds_test` | 1/1 | `glDepthBoundsEXT` |
| `GL_EXT_direct_state_access` | 255/255 | `glMatrixLoadfEXT`, `glMatrixLoaddEXT`, `glMatrixMultfEXT`, `glMatrixMultdEXT`, `glMatrixLoadIdentityEXT`, `glMatrixRotatefEXT`, `glMatrixRotatedEXT`, `glMatrixScalefEXT`, `glMatrixScaledEXT`, `glMatrixTranslatefEXT`, `glMatrixTranslatedEXT`, `glMatrixFrustumEXT`, `glMatrixOrthoEXT`, `glMatrixPopEXT`, `glMatrixPushEXT`, `glClientAttribDefaultEXT`, `glPushClientAttribDefaultEXT`, `glTextureParameterfEXT`, `glTextureParameterfvEXT`, `glTextureParameteriEXT`, `glTextureParameterivEXT`, `glTextureImage1DEXT`, `glTextureImage2DEXT`, `glTextureSubImage1DEXT`, `glTextureSubImage2DEXT`, `glCopyTextureImage1DEXT`, `glCopyTextureImage2DEXT`, `glCopyTextureSubImage1DEXT`, `glCopyTextureSubImage2DEXT`, `glGetTextureImageEXT`, `glGetTextureParameterfvEXT`, `glGetTextureParameterivEXT`, `glGetTextureLevelParameterfvEXT`, `glGetTextureLevelParameterivEXT`, `glTextureImage3DEXT`, `glTextureSubImage3DEXT`, `glCopyTextureSubImage3DEXT`, `glBindMultiTextureEXT`, `glMultiTexCoordPointerEXT`, `glMultiTexEnvfEXT`, `glMultiTexEnvfvEXT`, `glMultiTexEnviEXT`, `glMultiTexEnvivEXT`, `glMultiTexGendEXT`, `glMultiTexGendvEXT`, `glMultiTexGenfEXT`, `glMultiTexGenfvEXT`, `glMultiTexGeniEXT`, `glMultiTexGenivEXT`, `glGetMultiTexEnvfvEXT`, `glGetMultiTexEnvivEXT`, `glGetMultiTexGendvEXT`, `glGetMultiTexGenfvEXT`, `glGetMultiTexGenivEXT`, `glMultiTexParameteriEXT`, `glMultiTexParameterivEXT`, `glMultiTexParameterfEXT`, `glMultiTexParameterfvEXT`, `glMultiTexImage1DEXT`, `glMultiTexImage2DEXT`, `glMultiTexSubImage1DEXT`, `glMultiTexSubImage2DEXT`, `glCopyMultiTexImage1DEXT`, `glCopyMultiTexImage2DEXT`, `glCopyMultiTexSubImage1DEXT`, `glCopyMultiTexSubImage2DEXT`, `glGetMultiTexImageEXT`, `glGetMultiTexParameterfvEXT`, `glGetMultiTexParameterivEXT`, `glGetMultiTexLevelParameterfvEXT`, `glGetMultiTexLevelParameterivEXT`, `glMultiTexImage3DEXT`, `glMultiTexSubImage3DEXT`, `glCopyMultiTexSubImage3DEXT`, `glEnableClientStateIndexedEXT`, `glDisableClientStateIndexedEXT`, `glGetFloatIndexedvEXT`, `glGetDoubleIndexedvEXT`, `glGetPointerIndexedvEXT`, `glEnableIndexedEXT`, `glDisableIndexedEXT`, `glIsEnabledIndexedEXT`, `glGetIntegerIndexedvEXT`, `glGetBooleanIndexedvEXT`, `glCompressedTextureImage3DEXT`, `glCompressedTextureImage2DEXT`, `glCompressedTextureImage1DEXT`, `glCompressedTextureSubImage3DEXT`, `glCompressedTextureSubImage2DEXT`, `glCompressedTextureSubImage1DEXT`, `glGetCompressedTextureImageEXT`, `glCompressedMultiTexImage3DEXT`, `glCompressedMultiTexImage2DEXT`, `glCompressedMultiTexImage1DEXT`, `glCompressedMultiTexSubImage3DEXT`, `glCompressedMultiTexSubImage2DEXT`, `glCompressedMultiTexSubImage1DEXT`, `glGetCompressedMultiTexImageEXT`, `glMatrixLoadTransposefEXT`, `glMatrixLoadTransposedEXT`, `glMatrixMultTransposefEXT`, `glMatrixMultTransposedEXT`, `glNamedBufferDataEXT`, `glNamedBufferSubDataEXT`, `glMapNamedBufferEXT`, `glUnmapNamedBufferEXT`, `glGetNamedBufferParameterivEXT`, `glGetNamedBufferPointervEXT`, `glGetNamedBufferSubDataEXT`, `glProgramUniform1fEXT`, `glProgramUniform2fEXT`, `glProgramUniform3fEXT`, `glProgramUniform4fEXT`, `glProgramUniform1iEXT`, `glProgramUniform2iEXT`, `glProgramUniform3iEXT`, `glProgramUniform4iEXT`, `glProgramUniform1fvEXT`, `glProgramUniform2fvEXT`, `glProgramUniform3fvEXT`, `glProgramUniform4fvEXT`, `glProgramUniform1ivEXT`, `glProgramUniform2ivEXT`, `glProgramUniform3ivEXT`, `glProgramUniform4ivEXT`, `glProgramUniformMatrix2fvEXT`, `glProgramUniformMatrix3fvEXT`, `glProgramUniformMatrix4fvEXT`, `glProgramUniformMatrix2x3fvEXT`, `glProgramUniformMatrix3x2fvEXT`, `glProgramUniformMatrix2x4fvEXT`, `glProgramUniformMatrix4x2fvEXT`, `glProgramUniformMatrix3x4fvEXT`, `glProgramUniformMatrix4x3fvEXT`, `glTextureBufferEXT`, `glMultiTexBufferEXT`, `glTextureParameterIivEXT`, `glTextureParameterIuivEXT`, `glGetTextureParameterIivEXT`, `glGetTextureParameterIuivEXT`, `glMultiTexParameterIivEXT`, `glMultiTexParameterIuivEXT`, `glGetMultiTexParameterIivEXT`, `glGetMultiTexParameterIuivEXT`, `glProgramUniform1uiEXT`, `glProgramUniform2uiEXT`, `glProgramUniform3uiEXT`, `glProgramUniform4uiEXT`, `glProgramUniform1uivEXT`, `glProgramUniform2uivEXT`, `glProgramUniform3uivEXT`, `glProgramUniform4uivEXT`, `glNamedProgramLocalParameters4fvEXT`, `glNamedProgramLocalParameterI4iEXT`, `glNamedProgramLocalParameterI4ivEXT`, `glNamedProgramLocalParametersI4ivEXT`, `glNamedProgramLocalParameterI4uiEXT`, `glNamedProgramLocalParameterI4uivEXT`, `glNamedProgramLocalParametersI4uivEXT`, `glGetNamedProgramLocalParameterIivEXT`, `glGetNamedProgramLocalParameterIuivEXT`, `glEnableClientStateiEXT`, `glDisableClientStateiEXT`, `glGetFloati_vEXT`, `glGetDoublei_vEXT`, `glGetPointeri_vEXT`, `glNamedProgramStringEXT`, `glNamedProgramLocalParameter4dEXT`, `glNamedProgramLocalParameter4dvEXT`, `glNamedProgramLocalParameter4fEXT`, `glNamedProgramLocalParameter4fvEXT`, `glGetNamedProgramLocalParameterdvEXT`, `glGetNamedProgramLocalParameterfvEXT`, `glGetNamedProgramivEXT`, `glGetNamedProgramStringEXT`, `glNamedRenderbufferStorageEXT`, `glGetNamedRenderbufferParameterivEXT`, `glNamedRenderbufferStorageMultisampleEXT`, `glNamedRenderbufferStorageMultisampleCoverageEXT`, `glCheckNamedFramebufferStatusEXT`, `glNamedFramebufferTexture1DEXT`, `glNamedFramebufferTexture2DEXT`, `glNamedFramebufferTexture3DEXT`, `glNamedFramebufferRenderbufferEXT`, `glGetNamedFramebufferAttachmentParameterivEXT`, `glGenerateTextureMipmapEXT`, `glGenerateMultiTexMipmapEXT`, `glFramebufferDrawBufferEXT`, `glFramebufferDrawBuffersEXT`, `glFramebufferReadBufferEXT`, `glGetFramebufferParameterivEXT`, `glNamedCopyBufferSubDataEXT`, `glNamedFramebufferTextureEXT`, `glNamedFramebufferTextureLayerEXT`, `glNamedFramebufferTextureFaceEXT`, `glTextureRenderbufferEXT`, `glMultiTexRenderbufferEXT`, `glVertexArrayVertexOffsetEXT`, `glVertexArrayColorOffsetEXT`, `glVertexArrayEdgeFlagOffsetEXT`, `glVertexArrayIndexOffsetEXT`, `glVertexArrayNormalOffsetEXT`, `glVertexArrayTexCoordOffsetEXT`, `glVertexArrayMultiTexCoordOffsetEXT`, `glVertexArrayFogCoordOffsetEXT`, `glVertexArraySecondaryColorOffsetEXT`, `glVertexArrayVertexAttribOffsetEXT`, `glVertexArrayVertexAttribIOffsetEXT`, `glEnableVertexArrayEXT`, `glDisableVertexArrayEXT`, `glEnableVertexArrayAttribEXT`, `glDisableVertexArrayAttribEXT`, `glGetVertexArrayIntegervEXT`, `glGetVertexArrayPointervEXT`, `glGetVertexArrayIntegeri_vEXT`, `glGetVertexArrayPointeri_vEXT`, `glMapNamedBufferRangeEXT`, `glFlushMappedNamedBufferRangeEXT`, `glNamedBufferStorageEXT`, `glClearNamedBufferDataEXT`, `glClearNamedBufferSubDataEXT`, `glNamedFramebufferParameteriEXT`, `glGetNamedFramebufferParameterivEXT`, `glProgramUniform1dEXT`, `glProgramUniform2dEXT`, `glProgramUniform3dEXT`, `glProgramUniform4dEXT`, `glProgramUniform1dvEXT`, `glProgramUniform2dvEXT`, `glProgramUniform3dvEXT`, `glProgramUniform4dvEXT`, `glProgramUniformMatrix2dvEXT`, `glProgramUniformMatrix3dvEXT`, `glProgramUniformMatrix4dvEXT`, `glProgramUniformMatrix2x3dvEXT`, `glProgramUniformMatrix2x4dvEXT`, `glProgramUniformMatrix3x2dvEXT`, `glProgramUniformMatrix3x4dvEXT`, `glProgramUniformMatrix4x2dvEXT`, `glProgramUniformMatrix4x3dvEXT`, `glTextureBufferRangeEXT`, `glTextureStorage1DEXT`, `glTextureStorage2DEXT`, `glTextureStorage3DEXT`, `glTextureStorage2DMultisampleEXT`, `glTextureStorage3DMultisampleEXT`, `glVertexArrayBindVertexBufferEXT`, `glVertexArrayVertexAttribFormatEXT`, `glVertexArrayVertexAttribIFormatEXT`, `glVertexArrayVertexAttribLFormatEXT`, `glVertexArrayVertexAttribBindingEXT`, `glVertexArrayVertexBindingDivisorEXT`, `glVertexArrayVertexAttribLOffsetEXT`, `glTexturePageCommitmentEXT`, `glVertexArrayVertexAttribDivisorEXT` |
| `GL_EXT_draw_buffers2` | 6/6 | `glColorMaskIndexedEXT`, `glGetBooleanIndexedvEXT`, `glGetIntegerIndexedvEXT`, `glEnableIndexedEXT`, `glDisableIndexedEXT`, `glIsEnabledIndexedEXT` |
| `GL_EXT_draw_instanced` | 2/2 | `glDrawArraysInstancedEXT`, `glDrawElementsInstancedEXT` |
| `GL_EXT_draw_range_elements` | 1/1 | `glDrawRangeElementsEXT` |
| `GL_EXT_external_buffer` | 2/2 | `glBufferStorageExternalEXT`, `glNamedBufferStorageExternalEXT` |
| `GL_EXT_fog_coord` | 5/5 | `glFogCoordfEXT`, `glFogCoordfvEXT`, `glFogCoorddEXT`, `glFogCoorddvEXT`, `glFogCoordPointerEXT` |
| `GL_EXT_fragment_shading_rate` | 4/4 | `glGetFragmentShadingRatesEXT`, `glShadingRateEXT`, `glShadingRateCombinerOpsEXT`, `glFramebufferShadingRateEXT` |
| `GL_EXT_framebuffer_blit` | 0/1 | All listed names resolve |
| `GL_EXT_framebuffer_blit_layers` | 2/2 | `glBlitFramebufferLayersEXT`, `glBlitFramebufferLayerEXT` |
| `GL_EXT_framebuffer_multisample` | 1/1 | `glRenderbufferStorageMultisampleEXT` |
| `GL_EXT_framebuffer_object` | 16/17 | `glIsRenderbufferEXT`, `glBindRenderbufferEXT`, `glDeleteRenderbuffersEXT`, `glGenRenderbuffersEXT`, `glRenderbufferStorageEXT`, `glGetRenderbufferParameterivEXT`, `glIsFramebufferEXT`, `glBindFramebufferEXT`, `glDeleteFramebuffersEXT`, `glGenFramebuffersEXT`, `glCheckFramebufferStatusEXT`, `glFramebufferTexture1DEXT`, `glFramebufferTexture2DEXT`, `glFramebufferTexture3DEXT`, `glFramebufferRenderbufferEXT`, `glGetFramebufferAttachmentParameterivEXT` |
| `GL_EXT_geometry_shader4` | 1/1 | `glProgramParameteriEXT` |
| `GL_EXT_gpu_program_parameters` | 2/2 | `glProgramEnvParameters4fvEXT`, `glProgramLocalParameters4fvEXT` |
| `GL_EXT_gpu_shader4` | 34/34 | `glGetUniformuivEXT`, `glBindFragDataLocationEXT`, `glGetFragDataLocationEXT`, `glUniform1uiEXT`, `glUniform2uiEXT`, `glUniform3uiEXT`, `glUniform4uiEXT`, `glUniform1uivEXT`, `glUniform2uivEXT`, `glUniform3uivEXT`, `glUniform4uivEXT`, `glVertexAttribI1iEXT`, `glVertexAttribI2iEXT`, `glVertexAttribI3iEXT`, `glVertexAttribI4iEXT`, `glVertexAttribI1uiEXT`, `glVertexAttribI2uiEXT`, `glVertexAttribI3uiEXT`, `glVertexAttribI4uiEXT`, `glVertexAttribI1ivEXT`, `glVertexAttribI2ivEXT`, `glVertexAttribI3ivEXT`, `glVertexAttribI4ivEXT`, `glVertexAttribI1uivEXT`, `glVertexAttribI2uivEXT`, `glVertexAttribI3uivEXT`, `glVertexAttribI4uivEXT`, `glVertexAttribI4bvEXT`, `glVertexAttribI4svEXT`, `glVertexAttribI4ubvEXT`, `glVertexAttribI4usvEXT`, `glVertexAttribIPointerEXT`, `glGetVertexAttribIivEXT`, `glGetVertexAttribIuivEXT` |
| `GL_EXT_histogram` | 10/10 | `glGetHistogramEXT`, `glGetHistogramParameterfvEXT`, `glGetHistogramParameterivEXT`, `glGetMinmaxEXT`, `glGetMinmaxParameterfvEXT`, `glGetMinmaxParameterivEXT`, `glHistogramEXT`, `glMinmaxEXT`, `glResetHistogramEXT`, `glResetMinmaxEXT` |
| `GL_EXT_index_func` | 1/1 | `glIndexFuncEXT` |
| `GL_EXT_index_material` | 1/1 | `glIndexMaterialEXT` |
| `GL_EXT_light_texture` | 3/3 | `glApplyTextureEXT`, `glTextureLightEXT`, `glTextureMaterialEXT` |
| `GL_EXT_memory_object` | 19/19 | `glGetUnsignedBytevEXT`, `glGetUnsignedBytei_vEXT`, `glDeleteMemoryObjectsEXT`, `glIsMemoryObjectEXT`, `glCreateMemoryObjectsEXT`, `glMemoryObjectParameterivEXT`, `glGetMemoryObjectParameterivEXT`, `glTexStorageMem2DEXT`, `glTexStorageMem2DMultisampleEXT`, `glTexStorageMem3DEXT`, `glTexStorageMem3DMultisampleEXT`, `glBufferStorageMemEXT`, `glTextureStorageMem2DEXT`, `glTextureStorageMem2DMultisampleEXT`, `glTextureStorageMem3DEXT`, `glTextureStorageMem3DMultisampleEXT`, `glNamedBufferStorageMemEXT`, `glTexStorageMem1DEXT`, `glTextureStorageMem1DEXT` |
| `GL_EXT_memory_object_fd` | 1/1 | `glImportMemoryFdEXT` |
| `GL_EXT_memory_object_win32` | 2/2 | `glImportMemoryWin32HandleEXT`, `glImportMemoryWin32NameEXT` |
| `GL_EXT_mesh_shader` | 4/4 | `glDrawMeshTasksEXT`, `glDrawMeshTasksIndirectEXT`, `glMultiDrawMeshTasksIndirectEXT`, `glMultiDrawMeshTasksIndirectCountEXT` |
| `GL_EXT_multi_draw_arrays` | 2/2 | `glMultiDrawArraysEXT`, `glMultiDrawElementsEXT` |
| `GL_EXT_multisample` | 2/2 | `glSampleMaskEXT`, `glSamplePatternEXT` |
| `GL_EXT_paletted_texture` | 4/4 | `glColorTableEXT`, `glGetColorTableEXT`, `glGetColorTableParameterivEXT`, `glGetColorTableParameterfvEXT` |
| `GL_EXT_pixel_transform` | 6/6 | `glPixelTransformParameteriEXT`, `glPixelTransformParameterfEXT`, `glPixelTransformParameterivEXT`, `glPixelTransformParameterfvEXT`, `glGetPixelTransformParameterivEXT`, `glGetPixelTransformParameterfvEXT` |
| `GL_EXT_point_parameters` | 2/2 | `glPointParameterfEXT`, `glPointParameterfvEXT` |
| `GL_EXT_polygon_offset` | 1/1 | `glPolygonOffsetEXT` |
| `GL_EXT_polygon_offset_clamp` | 1/1 | `glPolygonOffsetClampEXT` |
| `GL_EXT_provoking_vertex` | 1/1 | `glProvokingVertexEXT` |
| `GL_EXT_raster_multisample` | 1/1 | `glRasterSamplesEXT` |
| `GL_EXT_secondary_color` | 17/17 | `glSecondaryColor3bEXT`, `glSecondaryColor3bvEXT`, `glSecondaryColor3dEXT`, `glSecondaryColor3dvEXT`, `glSecondaryColor3fEXT`, `glSecondaryColor3fvEXT`, `glSecondaryColor3iEXT`, `glSecondaryColor3ivEXT`, `glSecondaryColor3sEXT`, `glSecondaryColor3svEXT`, `glSecondaryColor3ubEXT`, `glSecondaryColor3ubvEXT`, `glSecondaryColor3uiEXT`, `glSecondaryColor3uivEXT`, `glSecondaryColor3usEXT`, `glSecondaryColor3usvEXT`, `glSecondaryColorPointerEXT` |
| `GL_EXT_semaphore` | 9/9 | `glGetUnsignedBytevEXT`, `glGetUnsignedBytei_vEXT`, `glGenSemaphoresEXT`, `glDeleteSemaphoresEXT`, `glIsSemaphoreEXT`, `glSemaphoreParameterui64vEXT`, `glGetSemaphoreParameterui64vEXT`, `glWaitSemaphoreEXT`, `glSignalSemaphoreEXT` |
| `GL_EXT_semaphore_fd` | 1/1 | `glImportSemaphoreFdEXT` |
| `GL_EXT_semaphore_win32` | 2/2 | `glImportSemaphoreWin32HandleEXT`, `glImportSemaphoreWin32NameEXT` |
| `GL_EXT_separate_shader_objects` | 3/3 | `glUseShaderProgramEXT`, `glActiveProgramEXT`, `glCreateShaderProgramEXT` |
| `GL_EXT_shader_framebuffer_fetch_non_coherent` | 1/1 | `glFramebufferFetchBarrierEXT` |
| `GL_EXT_shader_image_load_store` | 2/2 | `glBindImageTextureEXT`, `glMemoryBarrierEXT` |
| `GL_EXT_stencil_clear_tag` | 1/1 | `glStencilClearTagEXT` |
| `GL_EXT_stencil_two_side` | 1/1 | `glActiveStencilFaceEXT` |
| `GL_EXT_subtexture` | 2/2 | `glTexSubImage1DEXT`, `glTexSubImage2DEXT` |
| `GL_EXT_texture3D` | 2/2 | `glTexImage3DEXT`, `glTexSubImage3DEXT` |
| `GL_EXT_texture_array` | 1/1 | `glFramebufferTextureLayerEXT` |
| `GL_EXT_texture_buffer_object` | 1/1 | `glTexBufferEXT` |
| `GL_EXT_texture_integer` | 6/6 | `glTexParameterIivEXT`, `glTexParameterIuivEXT`, `glGetTexParameterIivEXT`, `glGetTexParameterIuivEXT`, `glClearColorIiEXT`, `glClearColorIuiEXT` |
| `GL_EXT_texture_object` | 6/6 | `glAreTexturesResidentEXT`, `glBindTextureEXT`, `glDeleteTexturesEXT`, `glGenTexturesEXT`, `glIsTextureEXT`, `glPrioritizeTexturesEXT` |
| `GL_EXT_texture_perturb_normal` | 1/1 | `glTextureNormalEXT` |
| `GL_EXT_texture_storage` | 6/6 | `glTexStorage1DEXT`, `glTexStorage2DEXT`, `glTexStorage3DEXT`, `glTextureStorage1DEXT`, `glTextureStorage2DEXT`, `glTextureStorage3DEXT` |
| `GL_EXT_timer_query` | 2/2 | `glGetQueryObjecti64vEXT`, `glGetQueryObjectui64vEXT` |
| `GL_EXT_transform_feedback` | 7/7 | `glBeginTransformFeedbackEXT`, `glEndTransformFeedbackEXT`, `glBindBufferRangeEXT`, `glBindBufferOffsetEXT`, `glBindBufferBaseEXT`, `glTransformFeedbackVaryingsEXT`, `glGetTransformFeedbackVaryingEXT` |
| `GL_EXT_vertex_array` | 9/9 | `glArrayElementEXT`, `glColorPointerEXT`, `glDrawArraysEXT`, `glEdgeFlagPointerEXT`, `glGetPointervEXT`, `glIndexPointerEXT`, `glNormalPointerEXT`, `glTexCoordPointerEXT`, `glVertexPointerEXT` |
| `GL_EXT_vertex_attrib_64bit` | 10/10 | `glVertexAttribL1dEXT`, `glVertexAttribL2dEXT`, `glVertexAttribL3dEXT`, `glVertexAttribL4dEXT`, `glVertexAttribL1dvEXT`, `glVertexAttribL2dvEXT`, `glVertexAttribL3dvEXT`, `glVertexAttribL4dvEXT`, `glVertexAttribLPointerEXT`, `glGetVertexAttribLdvEXT` |
| `GL_EXT_vertex_shader` | 42/42 | `glBeginVertexShaderEXT`, `glEndVertexShaderEXT`, `glBindVertexShaderEXT`, `glGenVertexShadersEXT`, `glDeleteVertexShaderEXT`, `glShaderOp1EXT`, `glShaderOp2EXT`, `glShaderOp3EXT`, `glSwizzleEXT`, `glWriteMaskEXT`, `glInsertComponentEXT`, `glExtractComponentEXT`, `glGenSymbolsEXT`, `glSetInvariantEXT`, `glSetLocalConstantEXT`, `glVariantbvEXT`, `glVariantsvEXT`, `glVariantivEXT`, `glVariantfvEXT`, `glVariantdvEXT`, `glVariantubvEXT`, `glVariantusvEXT`, `glVariantuivEXT`, `glVariantPointerEXT`, `glEnableVariantClientStateEXT`, `glDisableVariantClientStateEXT`, `glBindLightParameterEXT`, `glBindMaterialParameterEXT`, `glBindTexGenParameterEXT`, `glBindTextureUnitParameterEXT`, `glBindParameterEXT`, `glIsVariantEnabledEXT`, `glGetVariantBooleanvEXT`, `glGetVariantIntegervEXT`, `glGetVariantFloatvEXT`, `glGetVariantPointervEXT`, `glGetInvariantBooleanvEXT`, `glGetInvariantIntegervEXT`, `glGetInvariantFloatvEXT`, `glGetLocalConstantBooleanvEXT`, `glGetLocalConstantIntegervEXT`, `glGetLocalConstantFloatvEXT` |
| `GL_EXT_vertex_weighting` | 3/3 | `glVertexWeightfEXT`, `glVertexWeightfvEXT`, `glVertexWeightPointerEXT` |
| `GL_EXT_win32_keyed_mutex` | 2/2 | `glAcquireKeyedMutexWin32EXT`, `glReleaseKeyedMutexWin32EXT` |
| `GL_EXT_window_rectangles` | 1/1 | `glWindowRectanglesEXT` |
| `GL_EXT_x11_sync_object` | 1/1 | `glImportSyncEXT` |

</details>

<details>
<summary>KHR (4 extensions)</summary>

| Extension | Missing / listed | Unresolved command names |
| --- | ---: | --- |
| `GL_KHR_blend_equation_advanced` | 1/1 | `glBlendBarrierKHR` |
| `GL_KHR_debug` | 11/11 | `glDebugMessageControl`, `glDebugMessageInsert`, `glDebugMessageCallback`, `glGetDebugMessageLog`, `glPushDebugGroup`, `glPopDebugGroup`, `glObjectLabel`, `glGetObjectLabel`, `glObjectPtrLabel`, `glGetObjectPtrLabel`, `glGetPointerv` |
| `GL_KHR_parallel_shader_compile` | 1/1 | `glMaxShaderCompilerThreadsKHR` |
| `GL_KHR_robustness` | 5/5 | `glGetGraphicsResetStatus`, `glReadnPixels`, `glGetnUniformfv`, `glGetnUniformiv`, `glGetnUniformuiv` |

</details>

<details>
<summary>NV (61 extensions)</summary>

| Extension | Missing / listed | Unresolved command names |
| --- | ---: | --- |
| `GL_NV_alpha_to_coverage_dither_control` | 1/1 | `glAlphaToCoverageDitherControlNV` |
| `GL_NV_bindless_multi_draw_indirect` | 2/2 | `glMultiDrawArraysIndirectBindlessNV`, `glMultiDrawElementsIndirectBindlessNV` |
| `GL_NV_bindless_multi_draw_indirect_count` | 2/2 | `glMultiDrawArraysIndirectBindlessCountNV`, `glMultiDrawElementsIndirectBindlessCountNV` |
| `GL_NV_bindless_texture` | 13/13 | `glGetTextureHandleNV`, `glGetTextureSamplerHandleNV`, `glMakeTextureHandleResidentNV`, `glMakeTextureHandleNonResidentNV`, `glGetImageHandleNV`, `glMakeImageHandleResidentNV`, `glMakeImageHandleNonResidentNV`, `glUniformHandleui64NV`, `glUniformHandleui64vNV`, `glProgramUniformHandleui64NV`, `glProgramUniformHandleui64vNV`, `glIsTextureHandleResidentNV`, `glIsImageHandleResidentNV` |
| `GL_NV_blend_equation_advanced` | 2/2 | `glBlendParameteriNV`, `glBlendBarrierNV` |
| `GL_NV_clip_space_w_scaling` | 1/1 | `glViewportPositionWScaleNV` |
| `GL_NV_command_list` | 17/17 | `glCreateStatesNV`, `glDeleteStatesNV`, `glIsStateNV`, `glStateCaptureNV`, `glGetCommandHeaderNV`, `glGetStageIndexNV`, `glDrawCommandsNV`, `glDrawCommandsAddressNV`, `glDrawCommandsStatesNV`, `glDrawCommandsStatesAddressNV`, `glCreateCommandListsNV`, `glDeleteCommandListsNV`, `glIsCommandListNV`, `glListDrawCommandsStatesClientNV`, `glCommandListSegmentsNV`, `glCompileCommandListNV`, `glCallCommandListNV` |
| `GL_NV_conditional_render` | 2/2 | `glBeginConditionalRenderNV`, `glEndConditionalRenderNV` |
| `GL_NV_conservative_raster` | 1/1 | `glSubpixelPrecisionBiasNV` |
| `GL_NV_conservative_raster_dilate` | 1/1 | `glConservativeRasterParameterfNV` |
| `GL_NV_conservative_raster_pre_snap_triangles` | 1/1 | `glConservativeRasterParameteriNV` |
| `GL_NV_copy_image` | 1/1 | `glCopyImageSubDataNV` |
| `GL_NV_depth_buffer_float` | 3/3 | `glDepthRangedNV`, `glClearDepthdNV`, `glDepthBoundsdNV` |
| `GL_NV_draw_texture` | 1/1 | `glDrawTextureNV` |
| `GL_NV_draw_vulkan_image` | 5/5 | `glDrawVkImageNV`, `glGetVkProcAddrNV`, `glWaitVkSemaphoreNV`, `glSignalVkSemaphoreNV`, `glSignalVkFenceNV` |
| `GL_NV_evaluators` | 9/9 | `glMapControlPointsNV`, `glMapParameterivNV`, `glMapParameterfvNV`, `glGetMapControlPointsNV`, `glGetMapParameterivNV`, `glGetMapParameterfvNV`, `glGetMapAttribParameterivNV`, `glGetMapAttribParameterfvNV`, `glEvalMapsNV` |
| `GL_NV_explicit_multisample` | 3/3 | `glGetMultisamplefvNV`, `glSampleMaskIndexedNV`, `glTexRenderbufferNV` |
| `GL_NV_fence` | 7/7 | `glDeleteFencesNV`, `glGenFencesNV`, `glIsFenceNV`, `glTestFenceNV`, `glGetFenceivNV`, `glFinishFenceNV`, `glSetFenceNV` |
| `GL_NV_fragment_coverage_to_color` | 1/1 | `glFragmentCoverageColorNV` |
| `GL_NV_fragment_program` | 6/6 | `glProgramNamedParameter4fNV`, `glProgramNamedParameter4fvNV`, `glProgramNamedParameter4dNV`, `glProgramNamedParameter4dvNV`, `glGetProgramNamedParameterfvNV`, `glGetProgramNamedParameterdvNV` |
| `GL_NV_framebuffer_mixed_samples` | 4/4 | `glRasterSamplesEXT`, `glCoverageModulationTableNV`, `glGetCoverageModulationTableNV`, `glCoverageModulationNV` |
| `GL_NV_framebuffer_multisample_coverage` | 1/1 | `glRenderbufferStorageMultisampleCoverageNV` |
| `GL_NV_geometry_program4` | 4/4 | `glProgramVertexLimitNV`, `glFramebufferTextureEXT`, `glFramebufferTextureLayerEXT`, `glFramebufferTextureFaceEXT` |
| `GL_NV_gpu_multicast` | 12/12 | `glRenderGpuMaskNV`, `glMulticastBufferSubDataNV`, `glMulticastCopyBufferSubDataNV`, `glMulticastCopyImageSubDataNV`, `glMulticastBlitFramebufferNV`, `glMulticastFramebufferSampleLocationsfvNV`, `glMulticastBarrierNV`, `glMulticastWaitSyncNV`, `glMulticastGetQueryObjectivNV`, `glMulticastGetQueryObjectuivNV`, `glMulticastGetQueryObjecti64vNV`, `glMulticastGetQueryObjectui64vNV` |
| `GL_NV_gpu_program4` | 16/16 | `glProgramLocalParameterI4iNV`, `glProgramLocalParameterI4ivNV`, `glProgramLocalParametersI4ivNV`, `glProgramLocalParameterI4uiNV`, `glProgramLocalParameterI4uivNV`, `glProgramLocalParametersI4uivNV`, `glProgramEnvParameterI4iNV`, `glProgramEnvParameterI4ivNV`, `glProgramEnvParametersI4ivNV`, `glProgramEnvParameterI4uiNV`, `glProgramEnvParameterI4uivNV`, `glProgramEnvParametersI4uivNV`, `glGetProgramLocalParameterIivNV`, `glGetProgramLocalParameterIuivNV`, `glGetProgramEnvParameterIivNV`, `glGetProgramEnvParameterIuivNV` |
| `GL_NV_gpu_program5` | 2/2 | `glProgramSubroutineParametersuivNV`, `glGetProgramSubroutineParameteruivNV` |
| `GL_NV_gpu_shader5` | 33/33 | `glUniform1i64NV`, `glUniform2i64NV`, `glUniform3i64NV`, `glUniform4i64NV`, `glUniform1i64vNV`, `glUniform2i64vNV`, `glUniform3i64vNV`, `glUniform4i64vNV`, `glUniform1ui64NV`, `glUniform2ui64NV`, `glUniform3ui64NV`, `glUniform4ui64NV`, `glUniform1ui64vNV`, `glUniform2ui64vNV`, `glUniform3ui64vNV`, `glUniform4ui64vNV`, `glGetUniformi64vNV`, `glProgramUniform1i64NV`, `glProgramUniform2i64NV`, `glProgramUniform3i64NV`, `glProgramUniform4i64NV`, `glProgramUniform1i64vNV`, `glProgramUniform2i64vNV`, `glProgramUniform3i64vNV`, `glProgramUniform4i64vNV`, `glProgramUniform1ui64NV`, `glProgramUniform2ui64NV`, `glProgramUniform3ui64NV`, `glProgramUniform4ui64NV`, `glProgramUniform1ui64vNV`, `glProgramUniform2ui64vNV`, `glProgramUniform3ui64vNV`, `glProgramUniform4ui64vNV` |
| `GL_NV_half_float` | 46/46 | `glVertex2hNV`, `glVertex2hvNV`, `glVertex3hNV`, `glVertex3hvNV`, `glVertex4hNV`, `glVertex4hvNV`, `glNormal3hNV`, `glNormal3hvNV`, `glColor3hNV`, `glColor3hvNV`, `glColor4hNV`, `glColor4hvNV`, `glTexCoord1hNV`, `glTexCoord1hvNV`, `glTexCoord2hNV`, `glTexCoord2hvNV`, `glTexCoord3hNV`, `glTexCoord3hvNV`, `glTexCoord4hNV`, `glTexCoord4hvNV`, `glMultiTexCoord1hNV`, `glMultiTexCoord1hvNV`, `glMultiTexCoord2hNV`, `glMultiTexCoord2hvNV`, `glMultiTexCoord3hNV`, `glMultiTexCoord3hvNV`, `glMultiTexCoord4hNV`, `glMultiTexCoord4hvNV`, `glVertexAttrib1hNV`, `glVertexAttrib1hvNV`, `glVertexAttrib2hNV`, `glVertexAttrib2hvNV`, `glVertexAttrib3hNV`, `glVertexAttrib3hvNV`, `glVertexAttrib4hNV`, `glVertexAttrib4hvNV`, `glVertexAttribs1hvNV`, `glVertexAttribs2hvNV`, `glVertexAttribs3hvNV`, `glVertexAttribs4hvNV`, `glFogCoordhNV`, `glFogCoordhvNV`, `glSecondaryColor3hNV`, `glSecondaryColor3hvNV`, `glVertexWeighthNV`, `glVertexWeighthvNV` |
| `GL_NV_internalformat_sample_query` | 1/1 | `glGetInternalformatSampleivNV` |
| `GL_NV_memory_attachment` | 6/6 | `glGetMemoryObjectDetachedResourcesuivNV`, `glResetMemoryObjectParameterNV`, `glTexAttachMemoryNV`, `glBufferAttachMemoryNV`, `glTextureAttachMemoryNV`, `glNamedBufferAttachMemoryNV` |
| `GL_NV_memory_object_sparse` | 4/4 | `glBufferPageCommitmentMemNV`, `glTexPageCommitmentMemNV`, `glNamedBufferPageCommitmentMemNV`, `glTexturePageCommitmentMemNV` |
| `GL_NV_mesh_shader` | 4/4 | `glDrawMeshTasksNV`, `glDrawMeshTasksIndirectNV`, `glMultiDrawMeshTasksIndirectNV`, `glMultiDrawMeshTasksIndirectCountNV` |
| `GL_NV_occlusion_query` | 7/7 | `glGenOcclusionQueriesNV`, `glDeleteOcclusionQueriesNV`, `glIsOcclusionQueryNV`, `glBeginOcclusionQueryNV`, `glEndOcclusionQueryNV`, `glGetOcclusionQueryivNV`, `glGetOcclusionQueryuivNV` |
| `GL_NV_parameter_buffer_object` | 3/3 | `glProgramBufferParametersfvNV`, `glProgramBufferParametersIivNV`, `glProgramBufferParametersIuivNV` |
| `GL_NV_path_rendering` | 83/83 | `glGenPathsNV`, `glDeletePathsNV`, `glIsPathNV`, `glPathCommandsNV`, `glPathCoordsNV`, `glPathSubCommandsNV`, `glPathSubCoordsNV`, `glPathStringNV`, `glPathGlyphsNV`, `glPathGlyphRangeNV`, `glWeightPathsNV`, `glCopyPathNV`, `glInterpolatePathsNV`, `glTransformPathNV`, `glPathParameterivNV`, `glPathParameteriNV`, `glPathParameterfvNV`, `glPathParameterfNV`, `glPathDashArrayNV`, `glPathStencilFuncNV`, `glPathStencilDepthOffsetNV`, `glStencilFillPathNV`, `glStencilStrokePathNV`, `glStencilFillPathInstancedNV`, `glStencilStrokePathInstancedNV`, `glPathCoverDepthFuncNV`, `glCoverFillPathNV`, `glCoverStrokePathNV`, `glCoverFillPathInstancedNV`, `glCoverStrokePathInstancedNV`, `glGetPathParameterivNV`, `glGetPathParameterfvNV`, `glGetPathCommandsNV`, `glGetPathCoordsNV`, `glGetPathDashArrayNV`, `glGetPathMetricsNV`, `glGetPathMetricRangeNV`, `glGetPathSpacingNV`, `glIsPointInFillPathNV`, `glIsPointInStrokePathNV`, `glGetPathLengthNV`, `glPointAlongPathNV`, `glMatrixLoad3x2fNV`, `glMatrixLoad3x3fNV`, `glMatrixLoadTranspose3x3fNV`, `glMatrixMult3x2fNV`, `glMatrixMult3x3fNV`, `glMatrixMultTranspose3x3fNV`, `glStencilThenCoverFillPathNV`, `glStencilThenCoverStrokePathNV`, `glStencilThenCoverFillPathInstancedNV`, `glStencilThenCoverStrokePathInstancedNV`, `glPathGlyphIndexRangeNV`, `glPathGlyphIndexArrayNV`, `glPathMemoryGlyphIndexArrayNV`, `glProgramPathFragmentInputGenNV`, `glGetProgramResourcefvNV`, `glPathColorGenNV`, `glPathTexGenNV`, `glPathFogGenNV`, `glGetPathColorGenivNV`, `glGetPathColorGenfvNV`, `glGetPathTexGenivNV`, `glGetPathTexGenfvNV`, `glMatrixFrustumEXT`, `glMatrixLoadIdentityEXT`, `glMatrixLoadTransposefEXT`, `glMatrixLoadTransposedEXT`, `glMatrixLoadfEXT`, `glMatrixLoaddEXT`, `glMatrixMultTransposefEXT`, `glMatrixMultTransposedEXT`, `glMatrixMultfEXT`, `glMatrixMultdEXT`, `glMatrixOrthoEXT`, `glMatrixPopEXT`, `glMatrixPushEXT`, `glMatrixRotatefEXT`, `glMatrixRotatedEXT`, `glMatrixScalefEXT`, `glMatrixScaledEXT`, `glMatrixTranslatefEXT`, `glMatrixTranslatedEXT` |
| `GL_NV_pixel_data_range` | 2/2 | `glPixelDataRangeNV`, `glFlushPixelDataRangeNV` |
| `GL_NV_point_sprite` | 2/2 | `glPointParameteriNV`, `glPointParameterivNV` |
| `GL_NV_present_video` | 6/6 | `glPresentFrameKeyedNV`, `glPresentFrameDualFillNV`, `glGetVideoivNV`, `glGetVideouivNV`, `glGetVideoi64vNV`, `glGetVideoui64vNV` |
| `GL_NV_primitive_restart` | 2/2 | `glPrimitiveRestartNV`, `glPrimitiveRestartIndexNV` |
| `GL_NV_query_resource` | 1/1 | `glQueryResourceNV` |
| `GL_NV_query_resource_tag` | 3/3 | `glGenQueryResourceTagNV`, `glDeleteQueryResourceTagNV`, `glQueryResourceTagNV` |
| `GL_NV_register_combiners` | 13/13 | `glCombinerParameterfvNV`, `glCombinerParameterfNV`, `glCombinerParameterivNV`, `glCombinerParameteriNV`, `glCombinerInputNV`, `glCombinerOutputNV`, `glFinalCombinerInputNV`, `glGetCombinerInputParameterfvNV`, `glGetCombinerInputParameterivNV`, `glGetCombinerOutputParameterfvNV`, `glGetCombinerOutputParameterivNV`, `glGetFinalCombinerInputParameterfvNV`, `glGetFinalCombinerInputParameterivNV` |
| `GL_NV_register_combiners2` | 2/2 | `glCombinerStageParameterfvNV`, `glGetCombinerStageParameterfvNV` |
| `GL_NV_sample_locations` | 3/3 | `glFramebufferSampleLocationsfvNV`, `glNamedFramebufferSampleLocationsfvNV`, `glResolveDepthValuesNV` |
| `GL_NV_scissor_exclusive` | 2/2 | `glScissorExclusiveNV`, `glScissorExclusiveArrayvNV` |
| `GL_NV_shader_buffer_load` | 14/14 | `glMakeBufferResidentNV`, `glMakeBufferNonResidentNV`, `glIsBufferResidentNV`, `glMakeNamedBufferResidentNV`, `glMakeNamedBufferNonResidentNV`, `glIsNamedBufferResidentNV`, `glGetBufferParameterui64vNV`, `glGetNamedBufferParameterui64vNV`, `glGetIntegerui64vNV`, `glUniformui64NV`, `glUniformui64vNV`, `glGetUniformui64vNV`, `glProgramUniformui64NV`, `glProgramUniformui64vNV` |
| `GL_NV_shading_rate_image` | 7/7 | `glBindShadingRateImageNV`, `glGetShadingRateImagePaletteNV`, `glGetShadingRateSampleLocationivNV`, `glShadingRateImageBarrierNV`, `glShadingRateImagePaletteNV`, `glShadingRateSampleOrderNV`, `glShadingRateSampleOrderCustomNV` |
| `GL_NV_texture_barrier` | 1/1 | `glTextureBarrierNV` |
| `GL_NV_texture_multisample` | 6/6 | `glTexImage2DMultisampleCoverageNV`, `glTexImage3DMultisampleCoverageNV`, `glTextureImage2DMultisampleNV`, `glTextureImage3DMultisampleNV`, `glTextureImage2DMultisampleCoverageNV`, `glTextureImage3DMultisampleCoverageNV` |
| `GL_NV_timeline_semaphore` | 3/3 | `glCreateSemaphoresNV`, `glSemaphoreParameterivNV`, `glGetSemaphoreParameterivNV` |
| `GL_NV_transform_feedback` | 12/12 | `glBeginTransformFeedbackNV`, `glEndTransformFeedbackNV`, `glTransformFeedbackAttribsNV`, `glBindBufferRangeNV`, `glBindBufferOffsetNV`, `glBindBufferBaseNV`, `glTransformFeedbackVaryingsNV`, `glActiveVaryingNV`, `glGetVaryingLocationNV`, `glGetActiveVaryingNV`, `glGetTransformFeedbackVaryingNV`, `glTransformFeedbackStreamAttribsNV` |
| `GL_NV_transform_feedback2` | 7/7 | `glBindTransformFeedbackNV`, `glDeleteTransformFeedbacksNV`, `glGenTransformFeedbacksNV`, `glIsTransformFeedbackNV`, `glPauseTransformFeedbackNV`, `glResumeTransformFeedbackNV`, `glDrawTransformFeedbackNV` |
| `GL_NV_vdpau_interop` | 10/10 | `glVDPAUInitNV`, `glVDPAUFiniNV`, `glVDPAURegisterVideoSurfaceNV`, `glVDPAURegisterOutputSurfaceNV`, `glVDPAUIsSurfaceNV`, `glVDPAUUnregisterSurfaceNV`, `glVDPAUGetSurfaceivNV`, `glVDPAUSurfaceAccessNV`, `glVDPAUMapSurfacesNV`, `glVDPAUUnmapSurfacesNV` |
| `GL_NV_vdpau_interop2` | 1/1 | `glVDPAURegisterVideoSurfaceWithPictureStructureNV` |
| `GL_NV_vertex_array_range` | 2/2 | `glFlushVertexArrayRangeNV`, `glVertexArrayRangeNV` |
| `GL_NV_vertex_attrib_integer_64bit` | 19/19 | `glVertexAttribL1i64NV`, `glVertexAttribL2i64NV`, `glVertexAttribL3i64NV`, `glVertexAttribL4i64NV`, `glVertexAttribL1i64vNV`, `glVertexAttribL2i64vNV`, `glVertexAttribL3i64vNV`, `glVertexAttribL4i64vNV`, `glVertexAttribL1ui64NV`, `glVertexAttribL2ui64NV`, `glVertexAttribL3ui64NV`, `glVertexAttribL4ui64NV`, `glVertexAttribL1ui64vNV`, `glVertexAttribL2ui64vNV`, `glVertexAttribL3ui64vNV`, `glVertexAttribL4ui64vNV`, `glGetVertexAttribLi64vNV`, `glGetVertexAttribLui64vNV`, `glVertexAttribLFormatNV` |
| `GL_NV_vertex_buffer_unified_memory` | 12/12 | `glBufferAddressRangeNV`, `glVertexFormatNV`, `glNormalFormatNV`, `glColorFormatNV`, `glIndexFormatNV`, `glTexCoordFormatNV`, `glEdgeFlagFormatNV`, `glSecondaryColorFormatNV`, `glFogCoordFormatNV`, `glVertexAttribFormatNV`, `glVertexAttribIFormatNV`, `glGetIntegerui64i_vNV` |
| `GL_NV_vertex_program` | 64/64 | `glAreProgramsResidentNV`, `glBindProgramNV`, `glDeleteProgramsNV`, `glExecuteProgramNV`, `glGenProgramsNV`, `glGetProgramParameterdvNV`, `glGetProgramParameterfvNV`, `glGetProgramivNV`, `glGetProgramStringNV`, `glGetTrackMatrixivNV`, `glGetVertexAttribdvNV`, `glGetVertexAttribfvNV`, `glGetVertexAttribivNV`, `glGetVertexAttribPointervNV`, `glIsProgramNV`, `glLoadProgramNV`, `glProgramParameter4dNV`, `glProgramParameter4dvNV`, `glProgramParameter4fNV`, `glProgramParameter4fvNV`, `glProgramParameters4dvNV`, `glProgramParameters4fvNV`, `glRequestResidentProgramsNV`, `glTrackMatrixNV`, `glVertexAttribPointerNV`, `glVertexAttrib1dNV`, `glVertexAttrib1dvNV`, `glVertexAttrib1fNV`, `glVertexAttrib1fvNV`, `glVertexAttrib1sNV`, `glVertexAttrib1svNV`, `glVertexAttrib2dNV`, `glVertexAttrib2dvNV`, `glVertexAttrib2fNV`, `glVertexAttrib2fvNV`, `glVertexAttrib2sNV`, `glVertexAttrib2svNV`, `glVertexAttrib3dNV`, `glVertexAttrib3dvNV`, `glVertexAttrib3fNV`, `glVertexAttrib3fvNV`, `glVertexAttrib3sNV`, `glVertexAttrib3svNV`, `glVertexAttrib4dNV`, `glVertexAttrib4dvNV`, `glVertexAttrib4fNV`, `glVertexAttrib4fvNV`, `glVertexAttrib4sNV`, `glVertexAttrib4svNV`, `glVertexAttrib4ubNV`, `glVertexAttrib4ubvNV`, `glVertexAttribs1dvNV`, `glVertexAttribs1fvNV`, `glVertexAttribs1svNV`, `glVertexAttribs2dvNV`, `glVertexAttribs2fvNV`, `glVertexAttribs2svNV`, `glVertexAttribs3dvNV`, `glVertexAttribs3fvNV`, `glVertexAttribs3svNV`, `glVertexAttribs4dvNV`, `glVertexAttribs4fvNV`, `glVertexAttribs4svNV`, `glVertexAttribs4ubvNV` |
| `GL_NV_vertex_program4` | 23/23 | `glVertexAttribI1iEXT`, `glVertexAttribI2iEXT`, `glVertexAttribI3iEXT`, `glVertexAttribI4iEXT`, `glVertexAttribI1uiEXT`, `glVertexAttribI2uiEXT`, `glVertexAttribI3uiEXT`, `glVertexAttribI4uiEXT`, `glVertexAttribI1ivEXT`, `glVertexAttribI2ivEXT`, `glVertexAttribI3ivEXT`, `glVertexAttribI4ivEXT`, `glVertexAttribI1uivEXT`, `glVertexAttribI2uivEXT`, `glVertexAttribI3uivEXT`, `glVertexAttribI4uivEXT`, `glVertexAttribI4bvEXT`, `glVertexAttribI4svEXT`, `glVertexAttribI4ubvEXT`, `glVertexAttribI4usvEXT`, `glVertexAttribIPointerEXT`, `glGetVertexAttribIivEXT`, `glGetVertexAttribIuivEXT` |
| `GL_NV_video_capture` | 12/12 | `glBeginVideoCaptureNV`, `glBindVideoCaptureStreamBufferNV`, `glBindVideoCaptureStreamTextureNV`, `glEndVideoCaptureNV`, `glGetVideoCaptureivNV`, `glGetVideoCaptureStreamivNV`, `glGetVideoCaptureStreamfvNV`, `glGetVideoCaptureStreamdvNV`, `glVideoCaptureNV`, `glVideoCaptureStreamParameterivNV`, `glVideoCaptureStreamParameterfvNV`, `glVideoCaptureStreamParameterdvNV` |
| `GL_NV_viewport_swizzle` | 1/1 | `glViewportSwizzleNV` |

</details>

<details>
<summary>Other registry groups (71 extensions)</summary>

| Extension | Missing / listed | Unresolved command names |
| --- | ---: | --- |
| `GL_3DFX_tbuffer` | 1/1 | `glTbufferMask3DFX` |
| `GL_APPLE_element_array` | 5/5 | `glElementPointerAPPLE`, `glDrawElementArrayAPPLE`, `glDrawRangeElementArrayAPPLE`, `glMultiDrawElementArrayAPPLE`, `glMultiDrawRangeElementArrayAPPLE` |
| `GL_APPLE_fence` | 8/8 | `glGenFencesAPPLE`, `glDeleteFencesAPPLE`, `glSetFenceAPPLE`, `glIsFenceAPPLE`, `glTestFenceAPPLE`, `glFinishFenceAPPLE`, `glTestObjectAPPLE`, `glFinishObjectAPPLE` |
| `GL_APPLE_flush_buffer_range` | 2/2 | `glBufferParameteriAPPLE`, `glFlushMappedBufferRangeAPPLE` |
| `GL_APPLE_object_purgeable` | 3/3 | `glObjectPurgeableAPPLE`, `glObjectUnpurgeableAPPLE`, `glGetObjectParameterivAPPLE` |
| `GL_APPLE_texture_range` | 2/2 | `glTextureRangeAPPLE`, `glGetTexParameterPointervAPPLE` |
| `GL_APPLE_vertex_array_object` | 4/4 | `glBindVertexArrayAPPLE`, `glDeleteVertexArraysAPPLE`, `glGenVertexArraysAPPLE`, `glIsVertexArrayAPPLE` |
| `GL_APPLE_vertex_array_range` | 3/3 | `glVertexArrayRangeAPPLE`, `glFlushVertexArrayRangeAPPLE`, `glVertexArrayParameteriAPPLE` |
| `GL_APPLE_vertex_program_evaluators` | 7/7 | `glEnableVertexAttribAPPLE`, `glDisableVertexAttribAPPLE`, `glIsVertexAttribEnabledAPPLE`, `glMapVertexAttrib1dAPPLE`, `glMapVertexAttrib1fAPPLE`, `glMapVertexAttrib2dAPPLE`, `glMapVertexAttrib2fAPPLE` |
| `GL_ATI_draw_buffers` | 1/1 | `glDrawBuffersATI` |
| `GL_ATI_element_array` | 3/3 | `glElementPointerATI`, `glDrawElementArrayATI`, `glDrawRangeElementArrayATI` |
| `GL_ATI_envmap_bumpmap` | 4/4 | `glTexBumpParameterivATI`, `glTexBumpParameterfvATI`, `glGetTexBumpParameterivATI`, `glGetTexBumpParameterfvATI` |
| `GL_ATI_fragment_shader` | 14/14 | `glGenFragmentShadersATI`, `glBindFragmentShaderATI`, `glDeleteFragmentShaderATI`, `glBeginFragmentShaderATI`, `glEndFragmentShaderATI`, `glPassTexCoordATI`, `glSampleMapATI`, `glColorFragmentOp1ATI`, `glColorFragmentOp2ATI`, `glColorFragmentOp3ATI`, `glAlphaFragmentOp1ATI`, `glAlphaFragmentOp2ATI`, `glAlphaFragmentOp3ATI`, `glSetFragmentShaderConstantATI` |
| `GL_ATI_map_object_buffer` | 2/2 | `glMapObjectBufferATI`, `glUnmapObjectBufferATI` |
| `GL_ATI_pn_triangles` | 2/2 | `glPNTrianglesiATI`, `glPNTrianglesfATI` |
| `GL_ATI_separate_stencil` | 2/2 | `glStencilOpSeparateATI`, `glStencilFuncSeparateATI` |
| `GL_ATI_vertex_array_object` | 12/12 | `glNewObjectBufferATI`, `glIsObjectBufferATI`, `glUpdateObjectBufferATI`, `glGetObjectBufferfvATI`, `glGetObjectBufferivATI`, `glFreeObjectBufferATI`, `glArrayObjectATI`, `glGetArrayObjectfvATI`, `glGetArrayObjectivATI`, `glVariantArrayObjectATI`, `glGetVariantArrayObjectfvATI`, `glGetVariantArrayObjectivATI` |
| `GL_ATI_vertex_attrib_array_object` | 3/3 | `glVertexAttribArrayObjectATI`, `glGetVertexAttribArrayObjectfvATI`, `glGetVertexAttribArrayObjectivATI` |
| `GL_ATI_vertex_streams` | 45/45 | `glVertexStream1sATI`, `glVertexStream1svATI`, `glVertexStream1iATI`, `glVertexStream1ivATI`, `glVertexStream1fATI`, `glVertexStream1fvATI`, `glVertexStream1dATI`, `glVertexStream1dvATI`, `glVertexStream2sATI`, `glVertexStream2svATI`, `glVertexStream2iATI`, `glVertexStream2ivATI`, `glVertexStream2fATI`, `glVertexStream2fvATI`, `glVertexStream2dATI`, `glVertexStream2dvATI`, `glVertexStream3sATI`, `glVertexStream3svATI`, `glVertexStream3iATI`, `glVertexStream3ivATI`, `glVertexStream3fATI`, `glVertexStream3fvATI`, `glVertexStream3dATI`, `glVertexStream3dvATI`, `glVertexStream4sATI`, `glVertexStream4svATI`, `glVertexStream4iATI`, `glVertexStream4ivATI`, `glVertexStream4fATI`, `glVertexStream4fvATI`, `glVertexStream4dATI`, `glVertexStream4dvATI`, `glNormalStream3bATI`, `glNormalStream3bvATI`, `glNormalStream3sATI`, `glNormalStream3svATI`, `glNormalStream3iATI`, `glNormalStream3ivATI`, `glNormalStream3fATI`, `glNormalStream3fvATI`, `glNormalStream3dATI`, `glNormalStream3dvATI`, `glClientActiveVertexStreamATI`, `glVertexBlendEnviATI`, `glVertexBlendEnvfATI` |
| `GL_GREMEDY_frame_terminator` | 1/1 | `glFrameTerminatorGREMEDY` |
| `GL_GREMEDY_string_marker` | 1/1 | `glStringMarkerGREMEDY` |
| `GL_HP_image_transform` | 6/6 | `glImageTransformParameteriHP`, `glImageTransformParameterfHP`, `glImageTransformParameterivHP`, `glImageTransformParameterfvHP`, `glGetImageTransformParameterivHP`, `glGetImageTransformParameterfvHP` |
| `GL_IBM_multimode_draw_arrays` | 2/2 | `glMultiModeDrawArraysIBM`, `glMultiModeDrawElementsIBM` |
| `GL_IBM_static_data` | 1/1 | `glFlushStaticDataIBM` |
| `GL_IBM_vertex_array_lists` | 8/8 | `glColorPointerListIBM`, `glSecondaryColorPointerListIBM`, `glEdgeFlagPointerListIBM`, `glFogCoordPointerListIBM`, `glIndexPointerListIBM`, `glNormalPointerListIBM`, `glTexCoordPointerListIBM`, `glVertexPointerListIBM` |
| `GL_INGR_blend_func_separate` | 1/1 | `glBlendFuncSeparateINGR` |
| `GL_INTEL_framebuffer_CMAA` | 1/1 | `glApplyFramebufferAttachmentCMAAINTEL` |
| `GL_INTEL_map_texture` | 3/3 | `glSyncTextureINTEL`, `glUnmapTexture2DINTEL`, `glMapTexture2DINTEL` |
| `GL_INTEL_parallel_arrays` | 4/4 | `glVertexPointervINTEL`, `glNormalPointervINTEL`, `glColorPointervINTEL`, `glTexCoordPointervINTEL` |
| `GL_INTEL_performance_query` | 10/10 | `glBeginPerfQueryINTEL`, `glCreatePerfQueryINTEL`, `glDeletePerfQueryINTEL`, `glEndPerfQueryINTEL`, `glGetFirstPerfQueryIdINTEL`, `glGetNextPerfQueryIdINTEL`, `glGetPerfCounterInfoINTEL`, `glGetPerfQueryDataINTEL`, `glGetPerfQueryIdByNameINTEL`, `glGetPerfQueryInfoINTEL` |
| `GL_MESA_framebuffer_flip_y` | 2/2 | `glFramebufferParameteriMESA`, `glGetFramebufferParameterivMESA` |
| `GL_MESA_map_buffer_client_pointer` | 2/2 | `glAddClientPointerRangeMESA`, `glReleaseClientPointerRangeMESA` |
| `GL_MESA_resize_buffers` | 1/1 | `glResizeBuffersMESA` |
| `GL_MESA_window_pos` | 24/24 | `glWindowPos2dMESA`, `glWindowPos2dvMESA`, `glWindowPos2fMESA`, `glWindowPos2fvMESA`, `glWindowPos2iMESA`, `glWindowPos2ivMESA`, `glWindowPos2sMESA`, `glWindowPos2svMESA`, `glWindowPos3dMESA`, `glWindowPos3dvMESA`, `glWindowPos3fMESA`, `glWindowPos3fvMESA`, `glWindowPos3iMESA`, `glWindowPos3ivMESA`, `glWindowPos3sMESA`, `glWindowPos3svMESA`, `glWindowPos4dMESA`, `glWindowPos4dvMESA`, `glWindowPos4fMESA`, `glWindowPos4fvMESA`, `glWindowPos4iMESA`, `glWindowPos4ivMESA`, `glWindowPos4sMESA`, `glWindowPos4svMESA` |
| `GL_NVX_conditional_render` | 2/2 | `glBeginConditionalRenderNVX`, `glEndConditionalRenderNVX` |
| `GL_NVX_gpu_multicast2` | 6/6 | `glUploadGpuMaskNVX`, `glMulticastViewportArrayvNVX`, `glMulticastViewportPositionWScaleNVX`, `glMulticastScissorArrayvNVX`, `glAsyncCopyBufferSubDataNVX`, `glAsyncCopyImageSubDataNVX` |
| `GL_NVX_linked_gpu_multicast` | 3/3 | `glLGPUNamedBufferSubDataNVX`, `glLGPUCopyImageSubDataNVX`, `glLGPUInterlockNVX` |
| `GL_NVX_progress_fence` | 4/4 | `glCreateProgressFenceNVX`, `glSignalSemaphoreui64NVX`, `glWaitSemaphoreui64NVX`, `glClientWaitSemaphoreui64NVX` |
| `GL_OES_byte_coordinates` | 22/22 | `glMultiTexCoord1bOES`, `glMultiTexCoord1bvOES`, `glMultiTexCoord2bOES`, `glMultiTexCoord2bvOES`, `glMultiTexCoord3bOES`, `glMultiTexCoord3bvOES`, `glMultiTexCoord4bOES`, `glMultiTexCoord4bvOES`, `glTexCoord1bOES`, `glTexCoord1bvOES`, `glTexCoord2bOES`, `glTexCoord2bvOES`, `glTexCoord3bOES`, `glTexCoord3bvOES`, `glTexCoord4bOES`, `glTexCoord4bvOES`, `glVertex2bOES`, `glVertex2bvOES`, `glVertex3bOES`, `glVertex3bvOES`, `glVertex4bOES`, `glVertex4bvOES` |
| `GL_OES_fixed_point` | 103/103 | `glAlphaFuncxOES`, `glClearColorxOES`, `glClearDepthxOES`, `glClipPlanexOES`, `glColor4xOES`, `glDepthRangexOES`, `glFogxOES`, `glFogxvOES`, `glFrustumxOES`, `glGetClipPlanexOES`, `glGetFixedvOES`, `glGetTexEnvxvOES`, `glGetTexParameterxvOES`, `glLightModelxOES`, `glLightModelxvOES`, `glLightxOES`, `glLightxvOES`, `glLineWidthxOES`, `glLoadMatrixxOES`, `glMaterialxOES`, `glMaterialxvOES`, `glMultMatrixxOES`, `glMultiTexCoord4xOES`, `glNormal3xOES`, `glOrthoxOES`, `glPointParameterxvOES`, `glPointSizexOES`, `glPolygonOffsetxOES`, `glRotatexOES`, `glScalexOES`, `glTexEnvxOES`, `glTexEnvxvOES`, `glTexParameterxOES`, `glTexParameterxvOES`, `glTranslatexOES`, `glAccumxOES`, `glBitmapxOES`, `glBlendColorxOES`, `glClearAccumxOES`, `glColor3xOES`, `glColor3xvOES`, `glColor4xvOES`, `glConvolutionParameterxOES`, `glConvolutionParameterxvOES`, `glEvalCoord1xOES`, `glEvalCoord1xvOES`, `glEvalCoord2xOES`, `glEvalCoord2xvOES`, `glFeedbackBufferxOES`, `glGetConvolutionParameterxvOES`, `glGetHistogramParameterxvOES`, `glGetLightxOES`, `glGetMapxvOES`, `glGetMaterialxOES`, `glGetPixelMapxv`, `glGetTexGenxvOES`, `glGetTexLevelParameterxvOES`, `glIndexxOES`, `glIndexxvOES`, `glLoadTransposeMatrixxOES`, `glMap1xOES`, `glMap2xOES`, `glMapGrid1xOES`, `glMapGrid2xOES`, `glMultTransposeMatrixxOES`, `glMultiTexCoord1xOES`, `glMultiTexCoord1xvOES`, `glMultiTexCoord2xOES`, `glMultiTexCoord2xvOES`, `glMultiTexCoord3xOES`, `glMultiTexCoord3xvOES`, `glMultiTexCoord4xvOES`, `glNormal3xvOES`, `glPassThroughxOES`, `glPixelMapx`, `glPixelStorex`, `glPixelTransferxOES`, `glPixelZoomxOES`, `glPrioritizeTexturesxOES`, `glRasterPos2xOES`, `glRasterPos2xvOES`, `glRasterPos3xOES`, `glRasterPos3xvOES`, `glRasterPos4xOES`, `glRasterPos4xvOES`, `glRectxOES`, `glRectxvOES`, `glTexCoord1xOES`, `glTexCoord1xvOES`, `glTexCoord2xOES`, `glTexCoord2xvOES`, `glTexCoord3xOES`, `glTexCoord3xvOES`, `glTexCoord4xOES`, `glTexCoord4xvOES`, `glTexGenxOES`, `glTexGenxvOES`, `glVertex2xOES`, `glVertex2xvOES`, `glVertex3xOES`, `glVertex3xvOES`, `glVertex4xOES`, `glVertex4xvOES` |
| `GL_OES_query_matrix` | 1/1 | `glQueryMatrixxOES` |
| `GL_OES_single_precision` | 6/6 | `glClearDepthfOES`, `glClipPlanefOES`, `glDepthRangefOES`, `glFrustumfOES`, `glGetClipPlanefOES`, `glOrthofOES` |
| `GL_OVR_multiview` | 2/2 | `glFramebufferTextureMultiviewOVR`, `glNamedFramebufferTextureMultiviewOVR` |
| `GL_PGI_misc_hints` | 1/1 | `glHintPGI` |
| `GL_SGIS_detail_texture` | 2/2 | `glDetailTexFuncSGIS`, `glGetDetailTexFuncSGIS` |
| `GL_SGIS_fog_function` | 2/2 | `glFogFuncSGIS`, `glGetFogFuncSGIS` |
| `GL_SGIS_multisample` | 2/2 | `glSampleMaskSGIS`, `glSamplePatternSGIS` |
| `GL_SGIS_pixel_texture` | 6/6 | `glPixelTexGenParameteriSGIS`, `glPixelTexGenParameterivSGIS`, `glPixelTexGenParameterfSGIS`, `glPixelTexGenParameterfvSGIS`, `glGetPixelTexGenParameterivSGIS`, `glGetPixelTexGenParameterfvSGIS` |
| `GL_SGIS_point_parameters` | 2/2 | `glPointParameterfSGIS`, `glPointParameterfvSGIS` |
| `GL_SGIS_sharpen_texture` | 2/2 | `glSharpenTexFuncSGIS`, `glGetSharpenTexFuncSGIS` |
| `GL_SGIS_texture4D` | 2/2 | `glTexImage4DSGIS`, `glTexSubImage4DSGIS` |
| `GL_SGIS_texture_color_mask` | 1/1 | `glTextureColorMaskSGIS` |
| `GL_SGIS_texture_filter4` | 2/2 | `glGetTexFilterFuncSGIS`, `glTexFilterFuncSGIS` |
| `GL_SGIX_async` | 6/6 | `glAsyncMarkerSGIX`, `glFinishAsyncSGIX`, `glPollAsyncSGIX`, `glGenAsyncMarkersSGIX`, `glDeleteAsyncMarkersSGIX`, `glIsAsyncMarkerSGIX` |
| `GL_SGIX_flush_raster` | 1/1 | `glFlushRasterSGIX` |
| `GL_SGIX_fragment_lighting` | 18/18 | `glFragmentColorMaterialSGIX`, `glFragmentLightfSGIX`, `glFragmentLightfvSGIX`, `glFragmentLightiSGIX`, `glFragmentLightivSGIX`, `glFragmentLightModelfSGIX`, `glFragmentLightModelfvSGIX`, `glFragmentLightModeliSGIX`, `glFragmentLightModelivSGIX`, `glFragmentMaterialfSGIX`, `glFragmentMaterialfvSGIX`, `glFragmentMaterialiSGIX`, `glFragmentMaterialivSGIX`, `glGetFragmentLightfvSGIX`, `glGetFragmentLightivSGIX`, `glGetFragmentMaterialfvSGIX`, `glGetFragmentMaterialivSGIX`, `glLightEnviSGIX` |
| `GL_SGIX_framezoom` | 1/1 | `glFrameZoomSGIX` |
| `GL_SGIX_igloo_interface` | 1/1 | `glIglooInterfaceSGIX` |
| `GL_SGIX_instruments` | 6/6 | `glGetInstrumentsSGIX`, `glInstrumentsBufferSGIX`, `glPollInstrumentsSGIX`, `glReadInstrumentsSGIX`, `glStartInstrumentsSGIX`, `glStopInstrumentsSGIX` |
| `GL_SGIX_list_priority` | 6/6 | `glGetListParameterfvSGIX`, `glGetListParameterivSGIX`, `glListParameterfSGIX`, `glListParameterfvSGIX`, `glListParameteriSGIX`, `glListParameterivSGIX` |
| `GL_SGIX_pixel_texture` | 1/1 | `glPixelTexGenSGIX` |
| `GL_SGIX_polynomial_ffd` | 4/4 | `glDeformationMap3dSGIX`, `glDeformationMap3fSGIX`, `glDeformSGIX`, `glLoadIdentityDeformationMapSGIX` |
| `GL_SGIX_reference_plane` | 1/1 | `glReferencePlaneSGIX` |
| `GL_SGIX_sprite` | 4/4 | `glSpriteParameterfSGIX`, `glSpriteParameterfvSGIX`, `glSpriteParameteriSGIX`, `glSpriteParameterivSGIX` |
| `GL_SGIX_tag_sample_buffer` | 1/1 | `glTagSampleBufferSGIX` |
| `GL_SGI_color_table` | 7/7 | `glColorTableSGI`, `glColorTableParameterfvSGI`, `glColorTableParameterivSGI`, `glCopyColorTableSGI`, `glGetColorTableSGI`, `glGetColorTableParameterfvSGI`, `glGetColorTableParameterivSGI` |
| `GL_SUNX_constant_data` | 1/1 | `glFinishTextureSUNX` |
| `GL_SUN_global_alpha` | 8/8 | `glGlobalAlphaFactorbSUN`, `glGlobalAlphaFactorsSUN`, `glGlobalAlphaFactoriSUN`, `glGlobalAlphaFactorfSUN`, `glGlobalAlphaFactordSUN`, `glGlobalAlphaFactorubSUN`, `glGlobalAlphaFactorusSUN`, `glGlobalAlphaFactoruiSUN` |
| `GL_SUN_mesh_array` | 1/1 | `glDrawMeshArraysSUN` |
| `GL_SUN_triangle_list` | 7/7 | `glReplacementCodeuiSUN`, `glReplacementCodeusSUN`, `glReplacementCodeubSUN`, `glReplacementCodeuivSUN`, `glReplacementCodeusvSUN`, `glReplacementCodeubvSUN`, `glReplacementCodePointerSUN` |
| `GL_SUN_vertex` | 40/40 | `glColor4ubVertex2fSUN`, `glColor4ubVertex2fvSUN`, `glColor4ubVertex3fSUN`, `glColor4ubVertex3fvSUN`, `glColor3fVertex3fSUN`, `glColor3fVertex3fvSUN`, `glNormal3fVertex3fSUN`, `glNormal3fVertex3fvSUN`, `glColor4fNormal3fVertex3fSUN`, `glColor4fNormal3fVertex3fvSUN`, `glTexCoord2fVertex3fSUN`, `glTexCoord2fVertex3fvSUN`, `glTexCoord4fVertex4fSUN`, `glTexCoord4fVertex4fvSUN`, `glTexCoord2fColor4ubVertex3fSUN`, `glTexCoord2fColor4ubVertex3fvSUN`, `glTexCoord2fColor3fVertex3fSUN`, `glTexCoord2fColor3fVertex3fvSUN`, `glTexCoord2fNormal3fVertex3fSUN`, `glTexCoord2fNormal3fVertex3fvSUN`, `glTexCoord2fColor4fNormal3fVertex3fSUN`, `glTexCoord2fColor4fNormal3fVertex3fvSUN`, `glTexCoord4fColor4fNormal3fVertex4fSUN`, `glTexCoord4fColor4fNormal3fVertex4fvSUN`, `glReplacementCodeuiVertex3fSUN`, `glReplacementCodeuiVertex3fvSUN`, `glReplacementCodeuiColor4ubVertex3fSUN`, `glReplacementCodeuiColor4ubVertex3fvSUN`, `glReplacementCodeuiColor3fVertex3fSUN`, `glReplacementCodeuiColor3fVertex3fvSUN`, `glReplacementCodeuiNormal3fVertex3fSUN`, `glReplacementCodeuiNormal3fVertex3fvSUN`, `glReplacementCodeuiColor4fNormal3fVertex3fSUN`, `glReplacementCodeuiColor4fNormal3fVertex3fvSUN`, `glReplacementCodeuiTexCoord2fVertex3fSUN`, `glReplacementCodeuiTexCoord2fVertex3fvSUN`, `glReplacementCodeuiTexCoord2fNormal3fVertex3fSUN`, `glReplacementCodeuiTexCoord2fNormal3fVertex3fvSUN`, `glReplacementCodeuiTexCoord2fColor4fNormal3fVertex3fSUN`, `glReplacementCodeuiTexCoord2fColor4fNormal3fVertex3fvSUN` |

</details>

<details>
<summary>Extensions without command declarations (312)</summary>

`GL_3DFX_multisample`, `GL_3DFX_texture_compression_FXT1`, `GL_AMD_blend_minmax_factor`,
`GL_AMD_conservative_depth`, `GL_AMD_depth_clamp_separate`, `GL_AMD_gcn_shader`,
`GL_AMD_gpu_shader_half_float`, `GL_AMD_gpu_shader_int16`, `GL_AMD_pinned_memory`,
`GL_AMD_query_buffer_object`, `GL_AMD_seamless_cubemap_per_texture`,
`GL_AMD_shader_atomic_counter_ops`, `GL_AMD_shader_ballot`,
`GL_AMD_shader_explicit_vertex_parameter`, `GL_AMD_shader_gpu_shader_half_float_fetch`,
`GL_AMD_shader_image_load_store_lod`, `GL_AMD_shader_stencil_export`,
`GL_AMD_shader_trinary_minmax`, `GL_AMD_texture_gather_bias_lod`, `GL_AMD_texture_texture4`,
`GL_AMD_transform_feedback3_lines_triangles`, `GL_AMD_transform_feedback4`,
`GL_AMD_vertex_shader_layer`, `GL_AMD_vertex_shader_viewport_index`,
`GL_APPLE_aux_depth_stencil`, `GL_APPLE_client_storage`, `GL_APPLE_float_pixels`,
`GL_APPLE_rgb_422`, `GL_APPLE_row_bytes`, `GL_APPLE_specular_vector`,
`GL_APPLE_transform_hint`, `GL_APPLE_ycbcr_422`, `GL_ARB_ES3_compatibility`,
`GL_ARB_arrays_of_arrays`, `GL_ARB_compatibility`, `GL_ARB_compressed_texture_pixel_storage`,
`GL_ARB_conditional_render_inverted`, `GL_ARB_conservative_depth`, `GL_ARB_cull_distance`,
`GL_ARB_depth_buffer_float`, `GL_ARB_depth_clamp`, `GL_ARB_depth_texture`,
`GL_ARB_derivative_control`, `GL_ARB_enhanced_layouts`, `GL_ARB_explicit_attrib_location`,
`GL_ARB_explicit_uniform_location`, `GL_ARB_fragment_coord_conventions`,
`GL_ARB_fragment_layer_viewport`, `GL_ARB_fragment_program_shadow`, `GL_ARB_fragment_shader`,
`GL_ARB_fragment_shader_interlock`, `GL_ARB_framebuffer_sRGB`, `GL_ARB_gpu_shader5`,
`GL_ARB_half_float_pixel`, `GL_ARB_half_float_vertex`, `GL_ARB_map_buffer_alignment`,
`GL_ARB_occlusion_query2`, `GL_ARB_pipeline_statistics_query`, `GL_ARB_pixel_buffer_object`,
`GL_ARB_point_sprite`, `GL_ARB_post_depth_coverage`, `GL_ARB_query_buffer_object`,
`GL_ARB_robust_buffer_access_behavior`, `GL_ARB_robustness_isolation`,
`GL_ARB_seamless_cube_map`, `GL_ARB_seamless_cubemap_per_texture`,
`GL_ARB_shader_atomic_counter_ops`, `GL_ARB_shader_ballot`, `GL_ARB_shader_bit_encoding`,
`GL_ARB_shader_clock`, `GL_ARB_shader_draw_parameters`, `GL_ARB_shader_group_vote`,
`GL_ARB_shader_image_size`, `GL_ARB_shader_precision`, `GL_ARB_shader_stencil_export`,
`GL_ARB_shader_texture_image_samples`, `GL_ARB_shader_texture_lod`,
`GL_ARB_shader_viewport_layer_array`, `GL_ARB_shading_language_100`,
`GL_ARB_shading_language_420pack`, `GL_ARB_shading_language_packing`, `GL_ARB_shadow`,
`GL_ARB_shadow_ambient`, `GL_ARB_sparse_texture2`, `GL_ARB_sparse_texture_clamp`,
`GL_ARB_spirv_extensions`, `GL_ARB_stencil_texturing`, `GL_ARB_texture_border_clamp`,
`GL_ARB_texture_buffer_object_rgb32`, `GL_ARB_texture_compression_bptc`,
`GL_ARB_texture_compression_rgtc`, `GL_ARB_texture_cube_map`, `GL_ARB_texture_cube_map_array`,
`GL_ARB_texture_env_add`, `GL_ARB_texture_env_combine`, `GL_ARB_texture_env_crossbar`,
`GL_ARB_texture_env_dot3`, `GL_ARB_texture_filter_anisotropic`,
`GL_ARB_texture_filter_minmax`, `GL_ARB_texture_float`, `GL_ARB_texture_gather`,
`GL_ARB_texture_mirror_clamp_to_edge`, `GL_ARB_texture_mirrored_repeat`,
`GL_ARB_texture_non_power_of_two`, `GL_ARB_texture_query_levels`, `GL_ARB_texture_query_lod`,
`GL_ARB_texture_rectangle`, `GL_ARB_texture_rg`, `GL_ARB_texture_rgb10_a2ui`,
`GL_ARB_texture_stencil8`, `GL_ARB_texture_swizzle`,
`GL_ARB_transform_feedback_overflow_query`, `GL_ARB_vertex_array_bgra`,
`GL_ARB_vertex_type_10f_11f_11f_rev`, `GL_ATI_meminfo`, `GL_ATI_pixel_format_float`,
`GL_ATI_text_fragment_shader`, `GL_ATI_texture_env_combine3`, `GL_ATI_texture_float`,
`GL_ATI_texture_mirror_once`, `GL_EXT_422_pixels`, `GL_EXT_EGL_sync`, `GL_EXT_abgr`,
`GL_EXT_bgra`, `GL_EXT_blend_logic_op`, `GL_EXT_blend_subtract`, `GL_EXT_clip_volume_hint`,
`GL_EXT_cmyka`, `GL_EXT_framebuffer_multisample_blit_scaled`, `GL_EXT_framebuffer_sRGB`,
`GL_EXT_index_array_formats`, `GL_EXT_index_texture`, `GL_EXT_misc_attribute`,
`GL_EXT_multiview_tessellation_geometry_shader`, `GL_EXT_multiview_texture_multisample`,
`GL_EXT_multiview_timer_query`, `GL_EXT_packed_depth_stencil`, `GL_EXT_packed_float`,
`GL_EXT_packed_pixels`, `GL_EXT_pixel_buffer_object`, `GL_EXT_pixel_transform_color_table`,
`GL_EXT_post_depth_coverage`, `GL_EXT_rescale_normal`, `GL_EXT_separate_specular_color`,
`GL_EXT_shader_framebuffer_fetch`, `GL_EXT_shader_image_load_formatted`,
`GL_EXT_shader_integer_mix`, `GL_EXT_shader_samples_identical`, `GL_EXT_shadow_funcs`,
`GL_EXT_shared_texture_palette`, `GL_EXT_sparse_texture2`, `GL_EXT_stencil_wrap`,
`GL_EXT_texture`, `GL_EXT_texture_compression_latc`, `GL_EXT_texture_compression_rgtc`,
`GL_EXT_texture_compression_s3tc`, `GL_EXT_texture_cube_map`, `GL_EXT_texture_env_add`,
`GL_EXT_texture_env_combine`, `GL_EXT_texture_env_dot3`, `GL_EXT_texture_filter_anisotropic`,
`GL_EXT_texture_filter_minmax`, `GL_EXT_texture_lod_bias`, `GL_EXT_texture_mirror_clamp`,
`GL_EXT_texture_sRGB`, `GL_EXT_texture_sRGB_R8`, `GL_EXT_texture_sRGB_RG8`,
`GL_EXT_texture_sRGB_decode`, `GL_EXT_texture_shadow_lod`, `GL_EXT_texture_shared_exponent`,
`GL_EXT_texture_snorm`, `GL_EXT_texture_swizzle`, `GL_EXT_vertex_array_bgra`,
`GL_HP_convolution_border_modes`, `GL_HP_occlusion_test`, `GL_HP_texture_lighting`,
`GL_IBM_cull_vertex`, `GL_IBM_rasterpos_clip`, `GL_IBM_texture_mirrored_repeat`,
`GL_INGR_color_clamp`, `GL_INGR_interlace_read`, `GL_INTEL_blackhole_render`,
`GL_INTEL_conservative_rasterization`, `GL_INTEL_fragment_shader_ordering`,
`GL_KHR_blend_equation_advanced_coherent`, `GL_KHR_context_flush_control`, `GL_KHR_no_error`,
`GL_KHR_robust_buffer_access_behavior`, `GL_KHR_shader_subgroup`,
`GL_KHR_texture_compression_astc_hdr`, `GL_KHR_texture_compression_astc_ldr`,
`GL_KHR_texture_compression_astc_sliced_3d`, `GL_MESAX_texture_stack`,
`GL_MESA_framebuffer_flip_x`, `GL_MESA_framebuffer_swap_xy`, `GL_MESA_pack_invert`,
`GL_MESA_program_binary_formats`, `GL_MESA_shader_integer_functions`,
`GL_MESA_texture_const_bandwidth`, `GL_MESA_tile_raster_order`, `GL_MESA_ycbcr_texture`,
`GL_NVX_blend_equation_advanced_multi_draw_buffers`, `GL_NVX_gpu_memory_info`,
`GL_NV_blend_equation_advanced_coherent`, `GL_NV_blend_minmax_factor`, `GL_NV_blend_square`,
`GL_NV_compute_program5`, `GL_NV_compute_shader_derivatives`,
`GL_NV_conservative_raster_pre_snap`, `GL_NV_conservative_raster_underestimation`,
`GL_NV_copy_depth_to_color`, `GL_NV_deep_texture3D`, `GL_NV_depth_clamp`,
`GL_NV_fill_rectangle`, `GL_NV_float_buffer`, `GL_NV_fog_distance`, `GL_NV_fragment_program2`,
`GL_NV_fragment_program4`, `GL_NV_fragment_program_option`,
`GL_NV_fragment_shader_barycentric`, `GL_NV_fragment_shader_interlock`,
`GL_NV_geometry_shader4`, `GL_NV_geometry_shader_passthrough`,
`GL_NV_gpu_program5_mem_extended`, `GL_NV_light_max_exponent`, `GL_NV_multisample_coverage`,
`GL_NV_multisample_filter_hint`, `GL_NV_packed_depth_stencil`,
`GL_NV_parameter_buffer_object2`, `GL_NV_path_rendering_shared_edge`,
`GL_NV_primitive_shading_rate`, `GL_NV_representative_fragment_test`,
`GL_NV_robustness_video_memory_purge`, `GL_NV_sample_mask_override_coverage`,
`GL_NV_shader_atomic_counters`, `GL_NV_shader_atomic_float`, `GL_NV_shader_atomic_float64`,
`GL_NV_shader_atomic_fp16_vector`, `GL_NV_shader_atomic_int64`, `GL_NV_shader_buffer_store`,
`GL_NV_shader_storage_buffer_object`, `GL_NV_shader_subgroup_partitioned`,
`GL_NV_shader_texture_footprint`, `GL_NV_shader_thread_group`, `GL_NV_shader_thread_shuffle`,
`GL_NV_stereo_view_rendering`, `GL_NV_tessellation_program5`, `GL_NV_texgen_emboss`,
`GL_NV_texgen_reflection`, `GL_NV_texture_compression_vtc`, `GL_NV_texture_env_combine4`,
`GL_NV_texture_expand_normal`, `GL_NV_texture_rectangle`,
`GL_NV_texture_rectangle_compressed`, `GL_NV_texture_shader`, `GL_NV_texture_shader2`,
`GL_NV_texture_shader3`, `GL_NV_uniform_buffer_std430_layout`,
`GL_NV_uniform_buffer_unified_memory`, `GL_NV_vertex_array_range2`, `GL_NV_vertex_program1_1`,
`GL_NV_vertex_program2`, `GL_NV_vertex_program2_option`, `GL_NV_vertex_program3`,
`GL_NV_viewport_array2`, `GL_OES_compressed_paletted_texture`, `GL_OES_read_format`,
`GL_OML_interlace`, `GL_OML_resample`, `GL_OML_subsample`, `GL_OVR_multiview2`,
`GL_PGI_vertex_hints`, `GL_REND_screen_coordinates`, `GL_S3_s3tc`, `GL_SGIS_generate_mipmap`,
`GL_SGIS_point_line_texgen`, `GL_SGIS_texture_border_clamp`, `GL_SGIS_texture_edge_clamp`,
`GL_SGIS_texture_lod`, `GL_SGIS_texture_select`, `GL_SGIX_async_histogram`,
`GL_SGIX_async_pixel`, `GL_SGIX_blend_alpha_minmax`, `GL_SGIX_calligraphic_fragment`,
`GL_SGIX_clipmap`, `GL_SGIX_convolution_accuracy`, `GL_SGIX_depth_pass_instrument`,
`GL_SGIX_depth_texture`, `GL_SGIX_fog_offset`, `GL_SGIX_interlace`, `GL_SGIX_ir_instrument1`,
`GL_SGIX_pixel_tiles`, `GL_SGIX_resample`, `GL_SGIX_scalebias_hint`, `GL_SGIX_shadow`,
`GL_SGIX_shadow_ambient`, `GL_SGIX_subsample`, `GL_SGIX_texture_add_env`,
`GL_SGIX_texture_coordinate_clamp`, `GL_SGIX_texture_lod_bias`,
`GL_SGIX_texture_multi_buffer`, `GL_SGIX_texture_scale_bias`, `GL_SGIX_vertex_preclip`,
`GL_SGIX_ycrcb`, `GL_SGIX_ycrcb_subsample`, `GL_SGIX_ycrcba`, `GL_SGI_color_matrix`,
`GL_SGI_texture_color_table`, `GL_SUN_convolution_border_modes`, `GL_SUN_slice_accum`,
`GL_WIN_phong_shading`, `GL_WIN_specular_fog`

</details>

## WGL extensions

The provider advertises none of these 57 registry extensions. There are
119 distinct unresolved commands exclusive to extensions in this API.
The tables include missing names shared with other extensions or versions.
Counts apply to each extension separately. A zero in the missing column
still leaves tokens, limits, behavior and discovery to verify.

<details>
<summary>AMD (1 extensions)</summary>

| Extension | Missing / listed | Unresolved command names |
| --- | ---: | --- |
| `WGL_AMD_gpu_association` | 9/9 | `wglGetGPUIDsAMD`, `wglGetGPUInfoAMD`, `wglGetContextGPUIDAMD`, `wglCreateAssociatedContextAMD`, `wglCreateAssociatedContextAttribsAMD`, `wglDeleteAssociatedContextAMD`, `wglMakeAssociatedContextCurrentAMD`, `wglGetCurrentAssociatedContextAMD`, `wglBlitContextFramebufferAMD` |

</details>

<details>
<summary>ARB (7 extensions)</summary>

| Extension | Missing / listed | Unresolved command names |
| --- | ---: | --- |
| `WGL_ARB_buffer_region` | 4/4 | `wglCreateBufferRegionARB`, `wglDeleteBufferRegionARB`, `wglSaveBufferRegionARB`, `wglRestoreBufferRegionARB` |
| `WGL_ARB_create_context` | 1/1 | `wglCreateContextAttribsARB` |
| `WGL_ARB_extensions_string` | 1/1 | `wglGetExtensionsStringARB` |
| `WGL_ARB_make_current_read` | 2/2 | `wglMakeContextCurrentARB`, `wglGetCurrentReadDCARB` |
| `WGL_ARB_pbuffer` | 5/5 | `wglCreatePbufferARB`, `wglGetPbufferDCARB`, `wglReleasePbufferDCARB`, `wglDestroyPbufferARB`, `wglQueryPbufferARB` |
| `WGL_ARB_pixel_format` | 3/3 | `wglGetPixelFormatAttribivARB`, `wglGetPixelFormatAttribfvARB`, `wglChoosePixelFormatARB` |
| `WGL_ARB_render_texture` | 3/3 | `wglBindTexImageARB`, `wglReleaseTexImageARB`, `wglSetPbufferAttribARB` |

</details>

<details>
<summary>EXT (6 extensions)</summary>

| Extension | Missing / listed | Unresolved command names |
| --- | ---: | --- |
| `WGL_EXT_display_color_table` | 4/4 | `wglCreateDisplayColorTableEXT`, `wglLoadDisplayColorTableEXT`, `wglBindDisplayColorTableEXT`, `wglDestroyDisplayColorTableEXT` |
| `WGL_EXT_extensions_string` | 1/1 | `wglGetExtensionsStringEXT` |
| `WGL_EXT_make_current_read` | 2/2 | `wglMakeContextCurrentEXT`, `wglGetCurrentReadDCEXT` |
| `WGL_EXT_pbuffer` | 5/5 | `wglCreatePbufferEXT`, `wglGetPbufferDCEXT`, `wglReleasePbufferDCEXT`, `wglDestroyPbufferEXT`, `wglQueryPbufferEXT` |
| `WGL_EXT_pixel_format` | 3/3 | `wglGetPixelFormatAttribivEXT`, `wglGetPixelFormatAttribfvEXT`, `wglChoosePixelFormatEXT` |
| `WGL_EXT_swap_control` | 2/2 | `wglSwapIntervalEXT`, `wglGetSwapIntervalEXT` |

</details>

<details>
<summary>NV (9 extensions)</summary>

| Extension | Missing / listed | Unresolved command names |
| --- | ---: | --- |
| `WGL_NV_DX_interop` | 8/8 | `wglDXSetResourceShareHandleNV`, `wglDXOpenDeviceNV`, `wglDXCloseDeviceNV`, `wglDXRegisterObjectNV`, `wglDXUnregisterObjectNV`, `wglDXObjectAccessNV`, `wglDXLockObjectsNV`, `wglDXUnlockObjectsNV` |
| `WGL_NV_copy_image` | 1/1 | `wglCopyImageSubDataNV` |
| `WGL_NV_delay_before_swap` | 1/1 | `wglDelayBeforeSwapNV` |
| `WGL_NV_gpu_affinity` | 5/5 | `wglEnumGpusNV`, `wglEnumGpuDevicesNV`, `wglCreateAffinityDCNV`, `wglEnumGpusFromAffinityDCNV`, `wglDeleteDCNV` |
| `WGL_NV_present_video` | 3/3 | `wglEnumerateVideoDevicesNV`, `wglBindVideoDeviceNV`, `wglQueryCurrentContextNV` |
| `WGL_NV_swap_group` | 6/6 | `wglJoinSwapGroupNV`, `wglBindSwapBarrierNV`, `wglQuerySwapGroupNV`, `wglQueryMaxSwapGroupsNV`, `wglQueryFrameCountNV`, `wglResetFrameCountNV` |
| `WGL_NV_vertex_array_range` | 2/2 | `wglAllocateMemoryNV`, `wglFreeMemoryNV` |
| `WGL_NV_video_capture` | 5/5 | `wglBindVideoCaptureDeviceNV`, `wglEnumerateVideoCaptureDevicesNV`, `wglLockVideoCaptureDeviceNV`, `wglQueryVideoCaptureDeviceNV`, `wglReleaseVideoCaptureDeviceNV` |
| `WGL_NV_video_output` | 6/6 | `wglGetVideoDeviceNV`, `wglReleaseVideoDeviceNV`, `wglBindVideoImageNV`, `wglReleaseVideoImageNV`, `wglSendPbufferToVideoNV`, `wglGetVideoInfoNV` |

</details>

<details>
<summary>Other registry groups (8 extensions)</summary>

| Extension | Missing / listed | Unresolved command names |
| --- | ---: | --- |
| `WGL_3DL_stereo_control` | 1/1 | `wglSetStereoEmitterState3DL` |
| `WGL_I3D_digital_video_control` | 2/2 | `wglGetDigitalVideoParametersI3D`, `wglSetDigitalVideoParametersI3D` |
| `WGL_I3D_gamma` | 4/4 | `wglGetGammaTableParametersI3D`, `wglSetGammaTableParametersI3D`, `wglGetGammaTableI3D`, `wglSetGammaTableI3D` |
| `WGL_I3D_genlock` | 12/12 | `wglEnableGenlockI3D`, `wglDisableGenlockI3D`, `wglIsEnabledGenlockI3D`, `wglGenlockSourceI3D`, `wglGetGenlockSourceI3D`, `wglGenlockSourceEdgeI3D`, `wglGetGenlockSourceEdgeI3D`, `wglGenlockSampleRateI3D`, `wglGetGenlockSampleRateI3D`, `wglGenlockSourceDelayI3D`, `wglGetGenlockSourceDelayI3D`, `wglQueryGenlockMaxSourceDelayI3D` |
| `WGL_I3D_image_buffer` | 4/4 | `wglCreateImageBufferI3D`, `wglDestroyImageBufferI3D`, `wglAssociateImageBufferEventsI3D`, `wglReleaseImageBufferEventsI3D` |
| `WGL_I3D_swap_frame_lock` | 4/4 | `wglEnableFrameLockI3D`, `wglDisableFrameLockI3D`, `wglIsEnabledFrameLockI3D`, `wglQueryFrameLockMasterI3D` |
| `WGL_I3D_swap_frame_usage` | 4/4 | `wglGetFrameUsageI3D`, `wglBeginFrameTrackingI3D`, `wglEndFrameTrackingI3D`, `wglQueryFrameTrackingI3D` |
| `WGL_OML_sync_control` | 6/6 | `wglGetSyncValuesOML`, `wglGetMscRateOML`, `wglSwapBuffersMscOML`, `wglSwapLayerBuffersMscOML`, `wglWaitForMscOML`, `wglWaitForSbcOML` |

</details>

<details>
<summary>Extensions without command declarations (26)</summary>

`WGL_3DFX_multisample`, `WGL_ARB_context_flush_control`, `WGL_ARB_create_context_no_error`,
`WGL_ARB_create_context_profile`, `WGL_ARB_create_context_robustness`,
`WGL_ARB_framebuffer_sRGB`, `WGL_ARB_multisample`, `WGL_ARB_pixel_format_float`,
`WGL_ARB_robustness_application_isolation`, `WGL_ARB_robustness_share_group_isolation`,
`WGL_ATI_pixel_format_float`, `WGL_ATI_render_texture_rectangle`, `WGL_EXT_colorspace`,
`WGL_EXT_create_context_es2_profile`, `WGL_EXT_create_context_es_profile`,
`WGL_EXT_depth_float`, `WGL_EXT_framebuffer_sRGB`, `WGL_EXT_multisample`,
`WGL_EXT_pixel_format_packed_float`, `WGL_EXT_swap_control_tear`, `WGL_NV_DX_interop2`,
`WGL_NV_float_buffer`, `WGL_NV_multigpu_context`, `WGL_NV_multisample_coverage`,
`WGL_NV_render_depth_texture`, `WGL_NV_render_texture_rectangle`

</details>
