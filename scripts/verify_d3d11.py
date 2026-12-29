"""Run the Direct3D SDK resource probe on Windows and a private QEMU fixture."""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile

import runtime
import verify_compositor

ROOT = runtime.ROOT
OUT = ROOT / "target/d3d11-lab"


def sdk_tools():
    files = Path(os.environ["ProgramFiles(x86)"])
    vswhere = files / "Microsoft Visual Studio/Installer/vswhere.exe"
    studio = Path(subprocess.check_output([
        vswhere, "-latest", "-products", "*", "-requires",
        "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath",
    ], text=True).strip())
    vc = max((studio / "VC/Tools/MSVC").glob("*/bin/Hostx64/x64/cl.exe")).parents[3]
    kit = files / "Windows Kits/10"
    sdk = max((kit / "Include").glob("*/um/d3d11.h")).parents[1]
    return vc, kit, sdk


def d3d9_blobs(work, fxc):
    with (work / "d3d9_shaders.h").open("w", encoding="ascii") as header:
        for entry in ("tinted", "projected", "dual", "weighted", "reorder", "lightmap", "addmap",
                      "layer_tint", "layer_first", "layer_defined", "layer_diffuse", "one_diffuse", "one_tint",
                      "select_channels", "metrics", "mix_normal", "layer_fraction",
                      "position", "instanced", "paired", "directions",
                      "mapped_vertex", "mapped_pixel", "mapped_color", "mapped_range",
                      "mapped_branch_vertex", "mapped_branch_pixel", "mapped_diverge", "mapped_loop_vertex"):
            vertex = entry in ("position", "instanced", "paired", "directions", "mapped_vertex", "mapped_branch_vertex",
                               "mapped_loop_vertex")
            version = "3_0" if entry.startswith("mapped_") else "2_0"
            profile = ("vs_" if vertex else "ps_") + version
            source = "d3d9_vertex.hlsl" if vertex else "d3d9.hlsl"
            blob = work / (entry + ".bin")
            subprocess.run([fxc, "/nologo", "/T", profile, "/E", entry, "/Fo", blob,
                            ROOT / "user/tests/modules" / source], cwd=ROOT, check=True)
            data = blob.read_bytes()
            words = ", ".join(hex(int.from_bytes(data[i:i+4], "little")) for i in range(0, len(data), 4))
            header.write(f"static const DWORD {entry}_code[] = {{{words}}};\n")


def d3d9_shaders(work, fxc):
    d3d9_blobs(work, fxc)
    abi = work / "libdeados_abi.rlib"
    subprocess.run(["rustc", "--edition", "2024", "--crate-name", "deados_abi",
                    "--crate-type=rlib", "-O", "crates/abi/src/lib.rs", "-o", abi],
                   cwd=ROOT, check=True)
    softgl = work / "libdeados_softgl.rlib"
    subprocess.run(["rustc", "--edition", "2024", "--crate-name", "deados_softgl",
                    "--crate-type=rlib", "-O", "user/softgl/src/lib.rs", "-o", softgl,
                    "--extern", f"deados_abi={abi}"],
                   cwd=ROOT, check=True)
    checks = work / "d3d9-program-tests.exe"
    env = dict(os.environ, DEADOS_LIGHTMAP=str(work / "lightmap.bin"), DEADOS_ADDMAP=str(work / "addmap.bin"),
               DEADOS_LAYER_TINT=str(work / "layer_tint.bin"), DEADOS_LAYER_FIRST=str(work / "layer_first.bin"),
               DEADOS_LAYER_DEFINED=str(work / "layer_defined.bin"), DEADOS_LAYER_DIFFUSE=str(work / "layer_diffuse.bin"),
               DEADOS_ONE_TINT=str(work / "one_tint.bin"), DEADOS_ONE_DIFFUSE=str(work / "one_diffuse.bin"),
               DEADOS_DUAL=str(work / "dual.bin"), DEADOS_PAIRED=str(work / "paired.bin"),
               DEADOS_TINTED=str(work / "tinted.bin"), DEADOS_PROJECTED=str(work / "projected.bin"),
               DEADOS_CHANNELS=str(work / "select_channels.bin"), DEADOS_METRICS=str(work / "metrics.bin"),
               DEADOS_MIX_NORMAL=str(work / "mix_normal.bin"), DEADOS_FRACTION=str(work / "layer_fraction.bin"),
               DEADOS_DIRECTIONS=str(work / "directions.bin"),
               DEADOS_MAPPED_VERTEX=str(work / "mapped_vertex.bin"),
               DEADOS_MAPPED_PIXEL=str(work / "mapped_pixel.bin"),
               DEADOS_MAPPED_COLOR=str(work / "mapped_color.bin"),
               DEADOS_MAPPED_RANGE=str(work / "mapped_range.bin"),
               DEADOS_BRANCH_VERTEX=str(work / "mapped_branch_vertex.bin"),
               DEADOS_BRANCH_PIXEL=str(work / "mapped_branch_pixel.bin"),
               DEADOS_DIVERGE=str(work / "mapped_diverge.bin"),
               DEADOS_LOOP_VERTEX=str(work / "mapped_loop_vertex.bin"),
               DEADOS_POSITION=str(work / "position.bin"), DEADOS_INSTANCED=str(work / "instanced.bin"))
    subprocess.run(["rustc", "--edition", "2024", "--test", "user/tests/modules/d3d9_program.rs",
                    "--extern", f"deados_softgl={softgl}", "-L", f"dependency={work}",
                    "-o", checks], env=env, cwd=ROOT, check=True)
    subprocess.run([checks], cwd=ROOT, check=True)
    return softgl


def compile_blend(tree, arch):
    vc, kit, sdk = sdk_tools()
    fxc = kit / "bin" / sdk.name / "x64/fxc.exe"
    for entry, profile in (
        ("blend_vs", "vs_4_0"), ("blend_ps", "ps_4_0"), ("sample_ps", "ps_4_0"),
        ("strip_ps", "ps_4_0"), ("modulate_ps", "ps_4_0"), ("pair_ps", "ps_4_0"), ("product_ps", "ps_4_0"),
        ("dual_ps", "ps_4_0"), ("tint_first_ps", "ps_4_0"), ("tint_product_ps", "ps_4_0"),
    ):
        subprocess.run([fxc, "/nologo", "/T", profile, "/E", entry, "/Vn", entry,
                        "/Fh", tree.parent / (entry + ".h"), "user/tests/modules/d3d11_blend.hlsl"],
                       cwd=ROOT, check=True)
    for entry, profile in (("mrtVertex", "vs_4_0"), ("mrtPixel", "ps_4_0"), ("mrtLast", "ps_4_0")):
        subprocess.run([fxc, "/nologo", "/T", profile, "/E", entry, "/Vn", entry + "40_code",
                        "/Fh", tree.parent / (entry + "40.h"), "user/tests/modules/d3d11.hlsl"],
                       cwd=ROOT, check=True)
    exe = tree / "d3d.exe"
    subprocess.run([
        vc / "bin/Hostx64" / arch / "cl.exe", "/nologo", "/O2", "/GS-", "/GR-", "/Zl", "/Oi", "/std:c++17",
        *("/I" + str(p) for p in (tree.parent, vc / "include", sdk / "shared", sdk / "um", sdk / "ucrt")),
        "/Fo" + str(tree.parent) + "/", "/Fe" + str(exe),
        "user/tests/modules/d3d11_blend.cpp", "user/tests/modules/d3d9_start.cpp",
        "/link", "/nodefaultlib", "/entry:start", "/subsystem:console",
        "/libpath:" + str(kit / "Lib" / sdk.name / "um" / arch),
        "d3d11.lib", "d3d10.lib", "d3d10_1.lib", "user32.lib", "kernel32.lib", "/Brepro",
    ], cwd=ROOT, check=True)
    return exe


def compile_probe(tree, *, modern_only=False, arch="x64"):
    vc, kit, sdk = sdk_tools()
    fxc = kit / "bin" / sdk.name / "x64/fxc.exe"
    softgl = d3d9_shaders(tree.parent, fxc)
    with (tree.parent / "shaders.h").open("w", encoding="ascii") as header:
        for entry, profile in (("vertex", "vs_4_1"), ("pixel", "ps_4_1"), ("textured", "ps_4_1"), ("layered", "ps_4_1"),
                               ("tiles40", "vs_4_0"), ("pixel40", "ps_4_0"), ("textured40", "ps_4_0"),
                               ("msRead40", "ps_4_0"), ("msOffset", "ps_4_1"),
                               ("msInfo", "ps_4_1"), ("msVertex", "vs_4_1"),
                               ("shadowRead40", "ps_4_0"), ("shadowCompare40", "ps_4_0"),
                               ("shadowOffset", "ps_4_1"), ("shadowLinear", "ps_4_1"),
                               ("shadowVertex", "vs_4_1"), ("shadowMS", "ps_4_1"),
                               ("cascadeRead", "ps_4_1"), ("cascadeTest", "ps_4_1"),
                               ("cascadeMSRead", "ps_4_1"),
                               ("layerStrip40", "gs_4_0"), ("layerColor40", "ps_4_0"),
                               ("viewportTriangle40", "gs_4_0"), ("viewportColor40", "ps_4_0"),
                               ("viewportStrip", "gs_4_1"), ("multiViewColor", "ps_4_1"),
                               ("sampleNumber", "ps_4_1"), ("sampleColor", "ps_4_1"),
                               ("sampleLinear", "ps_4_1"), ("sampleMixed", "ps_4_1"),
                               ("sampleAlpha", "ps_4_1"),
                               ("outputCoverage", "ps_4_1"), ("sampleCoverage", "ps_4_1"),
                               ("selectedCoverage", "ps_4_1"),
                               ("depthCoverage", "ps_4_1"), ("inputCoverage", "ps_5_0"),
                               ("centroidColor40", "ps_4_0"), ("centroidLinear40", "ps_4_0"),
                               ("pixelLinear40", "ps_4_0"), ("centroidGradient40", "ps_4_0"),
                               ("centroidMixed", "ps_4_1"), ("centroidMask", "ps_4_1"),
                               ("pixelPosition40", "ps_4_0"), ("positionXY40", "ps_4_0"),
                               ("centroidPosition40", "ps_4_0"), ("positionDelta40", "ps_4_0"),
                               ("samplePosition", "ps_4_1"), ("mixedPosition", "ps_4_1"),
                               ("faceColor40", "ps_4_0"), ("faceTint40", "ps_4_0"),
                               ("faceBits40", "ps_4_0"), ("faceSample", "ps_4_1"), ("faceMask", "ps_4_1"),
                               ("primitiveColor40", "ps_4_0"), ("primitiveSample", "ps_4_1"),
                               ("primitiveStrip40", "gs_4_0"), ("primitiveOutput40", "ps_4_0"),
                               ("writeDepth40", "ps_4_0"), ("colorDepth40", "ps_4_0"), ("rampDepth40", "ps_4_0"),
                               ("sampleDepth", "ps_4_1"), ("maskedDepth", "ps_4_1"),
                               ("alphaClip40", "ps_4_0"), ("vectorClip40", "ps_4_0"), ("discardFace40", "ps_4_0"),
                               ("discardOnly40", "ps_4_0"), ("discardGradient40", "ps_4_0"), ("discardAll40", "ps_4_0"),
                               ("discardZero40", "ps_4_0"), ("discardGE40", "ps_4_0"), ("discardSample", "ps_4_1"),
                               ("branchNested40", "ps_4_0"), ("branchZero40", "ps_4_0"),
                               ("branchGradient40", "ps_4_0"), ("branchDepth40", "ps_4_0"),
                               ("branchSample", "ps_4_1"), ("branchTexture40", "ps_4_0"),
                               ("branchVertex40", "vs_4_0"), ("branchGeometry40", "gs_4_0"),
                               ("returnNested40", "ps_4_0"), ("returnTexture40", "ps_4_0"),
                               ("returnDepth40", "ps_4_0"), ("returnSample", "ps_4_1"),
                               ("returnVertex40", "vs_4_0"), ("returnGeometry40", "gs_4_0"),
                               ("returnZero40", "ps_4_0"),
                               ("loopColor40", "ps_4_0"), ("loopSkip40", "ps_4_0"),
                               ("loopNested40", "ps_4_0"), ("loopReturn40", "ps_4_0"),
                               ("loopTexture40", "ps_4_0"), ("loopSample", "ps_4_1"),
                               ("loopVertex40", "vs_4_0"), ("loopGeometry40", "gs_4_0"),
                               ("switchColor40", "ps_4_0"), ("switchBits40", "ps_4_0"),
                               ("switchNested40", "ps_4_0"), ("switchLoop40", "ps_4_0"),
                               ("switchLoopInside40", "ps_4_0"), ("switchClip40", "ps_4_0"),
                               ("switchTexture40", "ps_4_0"), ("switchSample", "ps_4_1"),
                               ("switchVertex40", "vs_4_0"), ("switchGeometry40", "gs_4_0"),
                               ("dotColor40", "ps_4_0"), ("dotLighting40", "ps_4_0"),
                               ("dotDepth40", "ps_4_0"), ("dotTexture40", "ps_4_0"),
                               ("dotSample", "ps_4_1"),
                               ("dotVertex40", "vs_4_0"), ("dotGeometry40", "gs_4_0"),
                               ("rootNormal40", "ps_4_0"), ("rootInverse40", "ps_4_0"),
                               ("rootClamp40", "ps_4_0"), ("rootSigned40", "ps_4_0"),
                               ("rootDepth40", "ps_4_0"), ("rootTexture40", "ps_4_0"),
                               ("rootSample", "ps_4_1"),
                               ("rootVertex40", "vs_4_0"), ("rootGeometry40", "gs_4_0"),
                               ("fracModes40", "ps_4_0"), ("fracWrap40", "ps_4_0"),
                               ("fracMirror40", "ps_4_0"), ("fracDepth40", "ps_4_0"),
                               ("fracTexture40", "ps_4_0"), ("fracSample", "ps_4_1"),
                               ("fracVertex40", "vs_4_0"), ("fracGeometry40", "gs_4_0"),
                               ("cmpPairs40", "ps_4_0"), ("cmpVector40", "ps_4_0"),
                               ("cmpGate40", "ps_4_0"), ("cmpClip40", "ps_4_0"),
                               ("cmpTexture40", "ps_4_0"), ("cmpSample", "ps_4_1"),
                               ("cmpVertex40", "vs_4_0"), ("cmpGeometry40", "gs_4_0"),
                               ("icPairs40", "ps_4_0"), ("icVector40", "ps_4_0"),
                               ("icLoop40", "ps_4_0"), ("icSample", "ps_4_1"),
                               ("icVertex40", "vs_4_0"), ("icGeometry40", "gs_4_0"),
                               ("bwShift40", "ps_4_0"), ("bwLogic40", "ps_4_0"),
                               ("bwVector40", "ps_4_0"), ("bwLoop40", "ps_4_0"),
                               ("bwSample", "ps_4_1"), ("bwVertex40", "vs_4_0"), ("bwGeometry40", "gs_4_0"),
                               ("imProducts40", "ps_4_0"), ("imBounds40", "ps_4_0"),
                               ("imDivide40", "ps_4_0"), ("imVector40", "ps_4_0"),
                               ("imLoop40", "ps_4_0"), ("imSample", "ps_4_1"),
                               ("imVertex40", "vs_4_0"), ("imGeometry40", "gs_4_0"),
                               ("trExp40", "ps_4_0"), ("trLog40", "ps_4_0"),
                               ("trSin40", "ps_4_0"), ("trCos40", "ps_4_0"),
                               ("trPair40", "ps_4_0"), ("trMods40", "ps_4_0"),
                               ("trPower40", "ps_4_0"), ("trDepth40", "ps_4_0"),
                               ("trSample", "ps_4_1"), ("trVertex40", "vs_4_0"),
                               ("trGeometry40", "gs_4_0"), ("transcendental", "cs_4_1"),
                               ("gaGeometryDivide40", "gs_4_0"), ("gaGeometrySigned40", "gs_4_0"),
                               ("gaGeometryUnsigned40", "gs_4_0"), ("gaGeometryClamp40", "gs_4_0"),
                               ("gaVertex40", "vs_4_0"), ("gaPixel40", "ps_4_0"), ("gaSample", "ps_4_1"),
                               ("gtGeometryLoad40", "gs_4_0"), ("gtGeometryLevel40", "gs_4_0"),
                               ("gtGeometryInfo40", "gs_4_0"), ("gtGeometryArray40", "gs_4_0"),
                               ("gtGeometryBuffer40", "gs_4_0"), ("gtGeometryShadow40", "gs_4_0"),
                               ("gtGeometryMS", "gs_4_1"),
                               ("gpGeometryExpand40", "gs_4_0"), ("gpGeometryEnds40", "gs_4_0"),
                               ("gpGeometryEdges40", "gs_4_0"), ("gpGeometryLoop40", "gs_4_0"),
                               ("gjGeometryLine40", "gs_4_0"), ("gjGeometryTriangle40", "gs_4_0"),
                               ("gjGeometryLoop40", "gs_4_0"), ("gjGeometryFace40", "gs_4_0"),
                               ("gjGeometryID40", "gs_4_0"),
                               ("vfVertex40", "vs_4_0"), ("vfVertexShort40", "vs_4_0"),
                               ("viVertexUint40", "vs_4_0"), ("viVertexSint40", "vs_4_0"),
                               ("viVertexMixed40", "vs_4_0"),
                               ("tbVertexFloat40", "vs_4_0"), ("tbVertexSint40", "vs_4_0"),
                               ("tbVertexUint40", "vs_4_0"), ("tbGeometry40", "gs_4_0"),
                               ("tbPixel40", "ps_4_0"),
                               ("cvVertex40", "vs_4_0"), ("cvGeometry40", "gs_4_0"),
                               ("cvPixel40", "ps_4_0"), ("cvPartial40", "ps_4_0"),
                               ("flatVertex40", "vs_4_0"), ("flatGeometry40", "gs_4_0"),
                               ("flatPixel40", "ps_4_0"), ("flatMixed40", "ps_4_0"),
                               ("flatSample", "ps_4_1"),
                               ("wideVertex40", "vs_4_0"), ("wideGeometry40", "gs_4_0"),
                               ("widePixel40", "ps_4_0"), ("wideLoop40", "ps_4_0"),
                               ("cbgVertex40", "vs_4_0"), ("cbgGeometry40", "gs_4_0"),
                               ("cbgPixel40", "ps_4_0"),
                               ("dynVertex40", "vs_4_0"), ("dynGeometry40", "gs_4_0"),
                               ("dynPixel40", "ps_4_0"),
                               ("icbVertex40", "vs_4_0"), ("icbGeometry40", "gs_4_0"),
                               ("icbPixel40", "ps_4_0"), ("icbCompute40", "cs_4_0"),
                               ("ioVertex40", "vs_4_0"), ("ioGeometry40", "gs_4_0"),
                               ("ioPixel40", "ps_4_0"), ("ioWideVertex", "vs_4_1"),
                               ("ioWideGeometry", "gs_4_1"),
                               ("mrtVertex40", "vs_4_0"), ("mrtPixel40", "ps_4_0"),
                               ("mrtLast40", "ps_4_0"),
                               ("r32Vertex40", "vs_4_0"), ("r32Color40", "ps_4_0"),
                               ("packedVertex", "vs_4_1"), ("packedRaw", "cs_4_1"),
                               ("r32Read40", "ps_4_0"),
                               ("rgbVertex40", "vs_4_0"), ("rgbUV40", "vs_4_0"),
                               ("rgbSample40", "ps_4_0"), ("rgbRead40", "ps_4_0"),
                               ("cubeLevel40", "ps_4_0"), ("cubeGrad40", "ps_4_0"),
                               ("lineDirect40", "ps_4_0"),
                               ("lineLevel40", "ps_4_0"), ("lineLoad40", "ps_4_0"),
                               ("lineFetch40", "ps_4_0"), ("lineInfo40", "ps_4_0"),
                               ("lineGrad40", "ps_4_0"), ("lineAuto40", "ps_4_0"),
                               ("lineRead40", "cs_4_0"),
                               ("volumeLoad40", "ps_4_0"), ("volumeLevel40", "ps_4_0"),
                               ("volumeGrad40", "ps_4_0"), ("volumeAuto40", "ps_4_0"),
                               ("volumeRead40", "cs_4_0"),
                               ("cubeAuto40", "ps_4_0"), ("cubeRead40", "cs_4_0"),
                               ("cubeArrayLevel", "ps_4_1"), ("cubeArrayGrad", "ps_4_1"),
                               ("cubeArrayAuto", "ps_4_1"), ("cubeArrayRead", "cs_4_1"),
                               ("bcSigned40", "ps_4_0"),
                               ("r8Vertex40", "vs_4_0"), ("a8Vertex40", "vs_4_0"),
                               ("r16Vertex40", "vs_4_0"),
                               ("weighted40", "ps_4_0"), ("reorder40", "ps_4_0"), ("combined40", "ps_4_0"), ("compute40", "cs_4_0"),
                               ("arrayLoad", "ps_4_1"), ("arrayLevel", "ps_4_1"), ("arrayInfo", "ps_4_1"),
                               ("arrayUV", "ps_4_1"), ("arrayPair", "ps_4_1"), ("arrayGrid", "vs_4_1"),
                               ("dimensions", "ps_4_1"), ("firstSize", "ps_4_1"),
                               ("texelSize", "ps_4_1"), ("neighbor", "ps_4_1"), ("dimensionGrid", "vs_4_1"),
                               ("biased", "ps_4_1"), ("varyingBias", "ps_4_1"),
                               ("offsetSample", "ps_4_1"), ("offsetLevel", "ps_4_1"),
                               ("offsetGrad", "ps_4_1"), ("offsetLoad", "ps_4_1"),
                               ("shiftedLoad", "vs_4_1"), ("shiftedLevel", "vs_4_1"),
                               ("weighted", "ps_4_1"), ("splitChannels", "ps_4_1"), ("reorder", "ps_4_1"), ("combined", "ps_4_1"), ("scaledUV", "ps_4_1"),
                               ("directedUV", "ps_4_1"), ("perPixelUV", "ps_4_1"),
                               ("curvedUV", "ps_4_1"), ("lookupUV", "ps_4_1"),
                               ("filtered", "vs_4_1"), ("texels", "vs_4_1"), ("fetch", "vs_4_1"), ("palette", "cs_4_1"),
                               ("tiles", "vs_4_1"), ("shifted", "vs_4_1"),
                               ("instanced", "vs_4_1"), ("geometry", "gs_4_1"), ("compute", "cs_4_1"), ("bits", "cs_4_1"), ("pair", "cs_4_1"), ("fields", "cs_4_1"), ("exchange", "cs_4_1"),
                               ("rawmap", "cs_4_1"), ("images", "cs_4_1"), ("images40", "cs_4_0"),
                               ("floats", "cs_4_1"), ("floats40", "cs_4_0"),
                               ("weightedSum40", "cs_4_0"), ("weightedSum", "cs_4_1"),
                               ("mixbits", "cs_4_1"), ("rawmix", "cs_4_1"),
                               ("matrixTile40", "cs_4_0"), ("matrixTile", "cs_4_1"),
                               ("rawTile", "cs_4_1"), ("rowId", "cs_4_1"),
                               ("chooseInput", "cs_4_1"),
                               ("selectWords", "cs_4_1"),
                               ("invertWords", "cs_4_1"), ("subtractWords", "cs_4_1"), ("lessWords", "cs_4_1"), ("geWords", "cs_4_1"),
                               ("combineWords", "cs_4_1"), ("shiftWords", "cs_4_1"), ("signedWords", "cs_4_1"),
                               ("guarded", "cs_4_1"), ("clipRows", "cs_4_1"), ("insideRows40", "cs_4_0"),
                               ("packTiles40", "cs_4_0"), ("packTiles", "cs_4_1"),
                               ("unpackTiles", "cs_4_1"), ("groupColor", "cs_4_1"), ("groupRow", "cs_4_1"),
                               ("sharedTile", "cs_4_1"), ("broadcast", "cs_4_1"), ("sharedRow40", "cs_4_0"),
                               ("scale", "cs_4_1"), ("magnitude", "cs_4_1"),
                               ("integer", "cs_4_1"), ("vectors", "cs_4_1"), ("transform", "cs_4_1"), ("convert", "cs_4_1"),
                               ("project", "cs_4_1"), ("rounding", "cs_4_1"),
                               ("roots", "cs_4_1"), ("fractions", "cs_4_1"), ("bars", "cs_4_1")):
            function = entry.removesuffix("40") if profile.endswith("_4_0") else entry
            source = f"d3d11_{function}.hlsl" if profile.startswith("cs_") else "d3d11.hlsl"
            blob = tree.parent / (entry + ".dxbc")
            subprocess.run([fxc, "/nologo", "/T", profile, "/E", function, "/Qstrip_reflect",
                            "/Fo", blob, ROOT / "user/tests/modules" / source], cwd=ROOT, check=True)
            data = ", ".join(map(str, blob.read_bytes()))
            header.write(f"alignas(4) static const BYTE {entry}_code[] = {{{data}}};\n")
    # Exercise the shared color lowering with the same entry points
    # as the D3D10/11 blend and D3D12 graphics probes.
    for entry, profile, source in [("product_ps", "ps_4_0", "d3d11_blend.hlsl"),
                                   ("dual_ps", "ps_4_0", "d3d11_blend.hlsl"),
                                   ("tint_first_ps", "ps_4_0", "d3d11_blend.hlsl"),
                                   ("tint_product_ps", "ps_4_0", "d3d11_blend.hlsl"),
                                   ("tint_first", "ps_5_0", "d3d12_draw.hlsl"),
                                   ("tint_product", "ps_5_0", "d3d12_draw.hlsl"),
                                   ("pair", "ps_5_0", "d3d12_draw.hlsl"),
                                   ("strip_mix", "ps_5_0", "d3d12_draw.hlsl"),
                                   ("strip_info", "vs_5_0", "d3d12_draw.hlsl"),
                                   ("raw_cs", "cs_5_0", "d3d12_compute.hlsl"),
                                   ("pair_cs", "cs_5_0", "d3d12_compute.hlsl"),
                                   ("float_cs", "cs_5_0", "d3d12_compute.hlsl"),
                                   ("square", "ps_5_0", "d3d12_draw.hlsl")]:
        subprocess.run([fxc, "/nologo", "/T", profile, "/E", entry,
                        "/Fo", tree.parent / ("frame_" + entry + ".dxbc"),
                        ROOT / "user/tests/modules" / source], cwd=ROOT, check=True)
    checks = tree.parent / "program-tests.exe"
    env = dict(os.environ, DEADOS_VS=str(tree.parent / "vertex.dxbc"),
               DEADOS_PRODUCT=str(tree.parent / "frame_product_ps.dxbc"),
               DEADOS_DUAL_PS=str(tree.parent / "frame_dual_ps.dxbc"),
               DEADOS_PAIR_PS=str(tree.parent / "frame_pair.dxbc"),
               DEADOS_STRIP_PS=str(tree.parent / "frame_strip_mix.dxbc"),
               DEADOS_STRIP_VS=str(tree.parent / "frame_strip_info.dxbc"),
               DEADOS_RAW_CS50=str(tree.parent / "frame_raw_cs.dxbc"),
               DEADOS_PAIR_CS50=str(tree.parent / "frame_pair_cs.dxbc"),
               DEADOS_FLOAT_CS50=str(tree.parent / "frame_float_cs.dxbc"),
               DEADOS_FIRST40=str(tree.parent / "frame_tint_first_ps.dxbc"),
               DEADOS_PRODUCT40=str(tree.parent / "frame_tint_product_ps.dxbc"),
               DEADOS_FIRST50=str(tree.parent / "frame_tint_first.dxbc"),
               DEADOS_PRODUCT50=str(tree.parent / "frame_tint_product.dxbc"),
               DEADOS_SQUARE=str(tree.parent / "frame_square.dxbc"),
               DEADOS_MS_READ=str(tree.parent / "msRead40.dxbc"), DEADOS_MS_OFFSET=str(tree.parent / "msOffset.dxbc"),
               DEADOS_MS_INFO=str(tree.parent / "msInfo.dxbc"), DEADOS_MS_VERTEX=str(tree.parent / "msVertex.dxbc"),
               DEADOS_SHADOW_READ=str(tree.parent / "shadowRead40.dxbc"), DEADOS_SHADOW_CMP=str(tree.parent / "shadowCompare40.dxbc"),
               DEADOS_SHADOW_OFFSET=str(tree.parent / "shadowOffset.dxbc"), DEADOS_SHADOW_LINEAR=str(tree.parent / "shadowLinear.dxbc"),
               DEADOS_SHADOW_VS=str(tree.parent / "shadowVertex.dxbc"), DEADOS_SHADOW_MS=str(tree.parent / "shadowMS.dxbc"),
               DEADOS_CASCADE_READ=str(tree.parent / "cascadeRead.dxbc"), DEADOS_CASCADE_CMP=str(tree.parent / "cascadeTest.dxbc"),
               DEADOS_CASCADE_MS=str(tree.parent / "cascadeMSRead.dxbc"),
               DEADOS_TILES40=str(tree.parent / "tiles40.dxbc"),
               DEADOS_PIXEL40=str(tree.parent / "pixel40.dxbc"),
               DEADOS_COMPUTE40=str(tree.parent / "compute40.dxbc"),
               DEADOS_INSTANCED=str(tree.parent / "instanced.dxbc"),
               DEADOS_TILES=str(tree.parent / "tiles.dxbc"), DEADOS_SHIFTED=str(tree.parent / "shifted.dxbc"),
               DEADOS_FETCH=str(tree.parent / "fetch.dxbc"), DEADOS_PALETTE=str(tree.parent / "palette.dxbc"),
               DEADOS_DIRECTED_UV=str(tree.parent / "directedUV.dxbc"),
               DEADOS_PER_PIXEL_UV=str(tree.parent / "perPixelUV.dxbc"),
               DEADOS_ARRAY_LOAD=str(tree.parent / "arrayLoad.dxbc"),
               DEADOS_ARRAY_LEVEL=str(tree.parent / "arrayLevel.dxbc"),
               DEADOS_ARRAY_INFO=str(tree.parent / "arrayInfo.dxbc"),
               DEADOS_ARRAY_UV=str(tree.parent / "arrayUV.dxbc"),
               DEADOS_ARRAY_PAIR=str(tree.parent / "arrayPair.dxbc"),
               DEADOS_ARRAY_GRID=str(tree.parent / "arrayGrid.dxbc"),
               DEADOS_DIMENSIONS=str(tree.parent / "dimensions.dxbc"),
               DEADOS_FIRST_SIZE=str(tree.parent / "firstSize.dxbc"),
               DEADOS_NEIGHBOR=str(tree.parent / "neighbor.dxbc"),
               DEADOS_TEXEL_SIZE=str(tree.parent / "texelSize.dxbc"),
               DEADOS_DIMENSION_GRID=str(tree.parent / "dimensionGrid.dxbc"),
               DEADOS_BIASED=str(tree.parent / "biased.dxbc"),
               DEADOS_VARYINGBIAS=str(tree.parent / "varyingBias.dxbc"),
               DEADOS_OFFSETSAMPLE=str(tree.parent / "offsetSample.dxbc"),
               DEADOS_OFFSETLEVEL=str(tree.parent / "offsetLevel.dxbc"),
               DEADOS_OFFSETGRAD=str(tree.parent / "offsetGrad.dxbc"),
               DEADOS_OFFSETLOAD=str(tree.parent / "offsetLoad.dxbc"),
               DEADOS_SHIFTEDLOAD=str(tree.parent / "shiftedLoad.dxbc"),
               DEADOS_SHIFTEDLEVEL=str(tree.parent / "shiftedLevel.dxbc"),
               DEADOS_SCALED_UV=str(tree.parent / "scaledUV.dxbc"),
               DEADOS_CURVED_UV=str(tree.parent / "curvedUV.dxbc"),
               DEADOS_LOOKUP_UV=str(tree.parent / "lookupUV.dxbc"),
               DEADOS_SPLIT_CHANNELS=str(tree.parent / "splitChannels.dxbc"),
               DEADOS_COMBINED=str(tree.parent / "combined.dxbc"),
               DEADOS_FILTERED=str(tree.parent / "filtered.dxbc"), DEADOS_TEXELS=str(tree.parent / "texels.dxbc"),
               DEADOS_PS=str(tree.parent / "pixel.dxbc"), DEADOS_TEXTURE=str(tree.parent / "textured.dxbc"),
               DEADOS_LAYERED=str(tree.parent / "layered.dxbc"), DEADOS_GS=str(tree.parent / "geometry.dxbc"),
               DEADOS_LAYER_STRIP=str(tree.parent / "layerStrip40.dxbc"), DEADOS_LAYER_COLOR=str(tree.parent / "layerColor40.dxbc"),
               DEADOS_VP_TRIANGLE=str(tree.parent / "viewportTriangle40.dxbc"), DEADOS_VP_COLOR=str(tree.parent / "viewportColor40.dxbc"),
               DEADOS_VP_STRIP=str(tree.parent / "viewportStrip.dxbc"), DEADOS_VP_MULTI=str(tree.parent / "multiViewColor.dxbc"),
               DEADOS_SAMPLE_NUMBER=str(tree.parent / "sampleNumber.dxbc"), DEADOS_SAMPLE_COLOR=str(tree.parent / "sampleColor.dxbc"),
               DEADOS_SAMPLE_LINEAR=str(tree.parent / "sampleLinear.dxbc"), DEADOS_SAMPLE_MIXED=str(tree.parent / "sampleMixed.dxbc"),
               DEADOS_SAMPLE_ALPHA=str(tree.parent / "sampleAlpha.dxbc"),
               DEADOS_OUTPUT_COVERAGE=str(tree.parent / "outputCoverage.dxbc"),
               DEADOS_SAMPLE_COVERAGE=str(tree.parent / "sampleCoverage.dxbc"),
               DEADOS_SELECTED_COVERAGE=str(tree.parent / "selectedCoverage.dxbc"),
               DEADOS_DEPTH_COVERAGE=str(tree.parent / "depthCoverage.dxbc"),
               DEADOS_INPUT_COVERAGE=str(tree.parent / "inputCoverage.dxbc"),
               DEADOS_CENTROID_COLOR=str(tree.parent / "centroidColor40.dxbc"),
               DEADOS_CENTROID_LINEAR=str(tree.parent / "centroidLinear40.dxbc"),
               DEADOS_PIXEL_LINEAR=str(tree.parent / "pixelLinear40.dxbc"),
               DEADOS_CENTROID_GRADIENT=str(tree.parent / "centroidGradient40.dxbc"),
               DEADOS_CENTROID_MIXED=str(tree.parent / "centroidMixed.dxbc"),
               DEADOS_CENTROID_MASK=str(tree.parent / "centroidMask.dxbc"),
               DEADOS_PIXEL_POSITION=str(tree.parent / "pixelPosition40.dxbc"),
               DEADOS_POSITION_XY=str(tree.parent / "positionXY40.dxbc"),
               DEADOS_CENTROID_POSITION=str(tree.parent / "centroidPosition40.dxbc"),
               DEADOS_POSITION_DELTA=str(tree.parent / "positionDelta40.dxbc"),
               DEADOS_SAMPLE_POSITION=str(tree.parent / "samplePosition.dxbc"),
               DEADOS_MIXED_POSITION=str(tree.parent / "mixedPosition.dxbc"),
               DEADOS_FACE_COLOR=str(tree.parent / "faceColor40.dxbc"),
               DEADOS_FACE_TINT=str(tree.parent / "faceTint40.dxbc"),
               DEADOS_FACE_BITS=str(tree.parent / "faceBits40.dxbc"),
               DEADOS_FACE_SAMPLE=str(tree.parent / "faceSample.dxbc"),
               DEADOS_FACE_MASK=str(tree.parent / "faceMask.dxbc"),
               DEADOS_PRIMITIVE_COLOR=str(tree.parent / "primitiveColor40.dxbc"),
               DEADOS_PRIMITIVE_SAMPLE=str(tree.parent / "primitiveSample.dxbc"),
               DEADOS_PRIMITIVE_STRIP=str(tree.parent / "primitiveStrip40.dxbc"),
               DEADOS_PRIMITIVE_OUTPUT=str(tree.parent / "primitiveOutput40.dxbc"),
               DEADOS_WRITE_DEPTH=str(tree.parent / "writeDepth40.dxbc"),
               DEADOS_COLOR_DEPTH=str(tree.parent / "colorDepth40.dxbc"),
               DEADOS_RAMP_DEPTH=str(tree.parent / "rampDepth40.dxbc"),
               DEADOS_SAMPLE_DEPTH=str(tree.parent / "sampleDepth.dxbc"),
               DEADOS_MASKED_DEPTH=str(tree.parent / "maskedDepth.dxbc"),
               DEADOS_ALPHA_CLIP=str(tree.parent / "alphaClip40.dxbc"),
               DEADOS_VECTOR_CLIP=str(tree.parent / "vectorClip40.dxbc"),
               DEADOS_DISCARD_FACE=str(tree.parent / "discardFace40.dxbc"),
               DEADOS_DISCARD_ONLY=str(tree.parent / "discardOnly40.dxbc"),
               DEADOS_DISCARD_GRADIENT=str(tree.parent / "discardGradient40.dxbc"),
               DEADOS_DISCARD_ALL=str(tree.parent / "discardAll40.dxbc"),
               DEADOS_DISCARD_ZERO=str(tree.parent / "discardZero40.dxbc"),
               DEADOS_DISCARD_GE=str(tree.parent / "discardGE40.dxbc"),
               DEADOS_DISCARD_SAMPLE=str(tree.parent / "discardSample.dxbc"),
               DEADOS_BRANCH_NESTED=str(tree.parent / "branchNested40.dxbc"),
               DEADOS_BRANCH_ZERO=str(tree.parent / "branchZero40.dxbc"),
               DEADOS_BRANCH_GRADIENT=str(tree.parent / "branchGradient40.dxbc"),
               DEADOS_BRANCH_DEPTH=str(tree.parent / "branchDepth40.dxbc"),
               DEADOS_BRANCH_SAMPLE=str(tree.parent / "branchSample.dxbc"),
               DEADOS_BRANCH_VERTEX=str(tree.parent / "branchVertex40.dxbc"),
               DEADOS_BRANCH_GEOMETRY=str(tree.parent / "branchGeometry40.dxbc"),
               DEADOS_BRANCH_TEXTURE=str(tree.parent / "branchTexture40.dxbc"),
               DEADOS_RETURN_NESTED=str(tree.parent / "returnNested40.dxbc"),
               DEADOS_RETURN_TEXTURE=str(tree.parent / "returnTexture40.dxbc"),
               DEADOS_RETURN_DEPTH=str(tree.parent / "returnDepth40.dxbc"),
               DEADOS_RETURN_SAMPLE=str(tree.parent / "returnSample.dxbc"),
               DEADOS_RETURN_VERTEX=str(tree.parent / "returnVertex40.dxbc"),
               DEADOS_RETURN_GEOMETRY=str(tree.parent / "returnGeometry40.dxbc"),
               DEADOS_RETURN_ZERO=str(tree.parent / "returnZero40.dxbc"),
               DEADOS_LOOP_COLOR=str(tree.parent / "loopColor40.dxbc"),
               DEADOS_LOOP_SKIP=str(tree.parent / "loopSkip40.dxbc"),
               DEADOS_LOOP_NESTED=str(tree.parent / "loopNested40.dxbc"),
               DEADOS_LOOP_RETURN=str(tree.parent / "loopReturn40.dxbc"),
               DEADOS_LOOP_TEXTURE=str(tree.parent / "loopTexture40.dxbc"),
               DEADOS_LOOP_SAMPLE=str(tree.parent / "loopSample.dxbc"),
               DEADOS_LOOP_VERTEX=str(tree.parent / "loopVertex40.dxbc"),
               DEADOS_LOOP_GEOMETRY=str(tree.parent / "loopGeometry40.dxbc"),
               DEADOS_SWITCH_COLOR=str(tree.parent / "switchColor40.dxbc"),
               DEADOS_SWITCH_BITS=str(tree.parent / "switchBits40.dxbc"),
               DEADOS_SWITCH_NESTED=str(tree.parent / "switchNested40.dxbc"),
               DEADOS_SWITCH_LOOP=str(tree.parent / "switchLoop40.dxbc"),
               DEADOS_SWITCH_LOOP_INSIDE=str(tree.parent / "switchLoopInside40.dxbc"),
               DEADOS_SWITCH_CLIP=str(tree.parent / "switchClip40.dxbc"),
               DEADOS_SWITCH_TEXTURE=str(tree.parent / "switchTexture40.dxbc"),
               DEADOS_SWITCH_SAMPLE=str(tree.parent / "switchSample.dxbc"),
               DEADOS_SWITCH_VERTEX=str(tree.parent / "switchVertex40.dxbc"),
               DEADOS_SWITCH_GEOMETRY=str(tree.parent / "switchGeometry40.dxbc"),
               DEADOS_DOT_COLOR=str(tree.parent / "dotColor40.dxbc"),
               DEADOS_DOT_LIGHTING=str(tree.parent / "dotLighting40.dxbc"),
               DEADOS_DOT_DEPTH=str(tree.parent / "dotDepth40.dxbc"),
               DEADOS_DOT_TEXTURE=str(tree.parent / "dotTexture40.dxbc"),
               DEADOS_DOT_SAMPLE=str(tree.parent / "dotSample.dxbc"),
               DEADOS_DOT_VERTEX=str(tree.parent / "dotVertex40.dxbc"),
               DEADOS_DOT_GEOMETRY=str(tree.parent / "dotGeometry40.dxbc"),
               DEADOS_ROOT_NORMAL=str(tree.parent / "rootNormal40.dxbc"),
               DEADOS_ROOT_INVERSE=str(tree.parent / "rootInverse40.dxbc"),
               DEADOS_ROOT_CLAMP=str(tree.parent / "rootClamp40.dxbc"),
               DEADOS_ROOT_SIGNED=str(tree.parent / "rootSigned40.dxbc"),
               DEADOS_ROOT_DEPTH=str(tree.parent / "rootDepth40.dxbc"),
               DEADOS_ROOT_TEXTURE=str(tree.parent / "rootTexture40.dxbc"),
               DEADOS_ROOT_SAMPLE=str(tree.parent / "rootSample.dxbc"),
               DEADOS_ROOT_VERTEX=str(tree.parent / "rootVertex40.dxbc"),
               DEADOS_ROOT_GEOMETRY=str(tree.parent / "rootGeometry40.dxbc"),
               DEADOS_ROOTS=str(tree.parent / "roots.dxbc"),
               DEADOS_FRAC_MODES=str(tree.parent / "fracModes40.dxbc"),
               DEADOS_FRAC_WRAP=str(tree.parent / "fracWrap40.dxbc"),
               DEADOS_FRAC_MIRROR=str(tree.parent / "fracMirror40.dxbc"),
               DEADOS_FRAC_DEPTH=str(tree.parent / "fracDepth40.dxbc"),
               DEADOS_FRAC_TEXTURE=str(tree.parent / "fracTexture40.dxbc"),
               DEADOS_FRAC_SAMPLE=str(tree.parent / "fracSample.dxbc"),
               DEADOS_FRAC_VERTEX=str(tree.parent / "fracVertex40.dxbc"),
               DEADOS_FRAC_GEOMETRY=str(tree.parent / "fracGeometry40.dxbc"),
               DEADOS_CMP_PAIRS=str(tree.parent / "cmpPairs40.dxbc"),
               DEADOS_CMP_VECTOR=str(tree.parent / "cmpVector40.dxbc"),
               DEADOS_CMP_GATE=str(tree.parent / "cmpGate40.dxbc"),
               DEADOS_CMP_CLIP=str(tree.parent / "cmpClip40.dxbc"),
               DEADOS_CMP_TEXTURE=str(tree.parent / "cmpTexture40.dxbc"),
               DEADOS_CMP_SAMPLE=str(tree.parent / "cmpSample.dxbc"),
               DEADOS_CMP_VERTEX=str(tree.parent / "cmpVertex40.dxbc"),
               DEADOS_CMP_GEOMETRY=str(tree.parent / "cmpGeometry40.dxbc"),
               DEADOS_IC_PAIRS=str(tree.parent / "icPairs40.dxbc"),
               DEADOS_IC_VECTOR=str(tree.parent / "icVector40.dxbc"),
               DEADOS_IC_LOOP=str(tree.parent / "icLoop40.dxbc"),
               DEADOS_IC_SAMPLE=str(tree.parent / "icSample.dxbc"),
               DEADOS_IC_VERTEX=str(tree.parent / "icVertex40.dxbc"),
               DEADOS_IC_GEOMETRY=str(tree.parent / "icGeometry40.dxbc"),
               DEADOS_BW_SHIFT=str(tree.parent / "bwShift40.dxbc"),
               DEADOS_BW_LOGIC=str(tree.parent / "bwLogic40.dxbc"),
               DEADOS_BW_VECTOR=str(tree.parent / "bwVector40.dxbc"),
               DEADOS_BW_LOOP=str(tree.parent / "bwLoop40.dxbc"),
               DEADOS_BW_SAMPLE=str(tree.parent / "bwSample.dxbc"),
               DEADOS_BW_VERTEX=str(tree.parent / "bwVertex40.dxbc"),
               DEADOS_BW_GEOMETRY=str(tree.parent / "bwGeometry40.dxbc"),
               DEADOS_IM_PRODUCTS=str(tree.parent / "imProducts40.dxbc"),
               DEADOS_IM_BOUNDS=str(tree.parent / "imBounds40.dxbc"),
               DEADOS_IM_DIVIDE=str(tree.parent / "imDivide40.dxbc"),
               DEADOS_IM_VECTOR=str(tree.parent / "imVector40.dxbc"),
               DEADOS_IM_LOOP=str(tree.parent / "imLoop40.dxbc"),
               DEADOS_IM_SAMPLE=str(tree.parent / "imSample.dxbc"),
               DEADOS_IM_VERTEX=str(tree.parent / "imVertex40.dxbc"),
               DEADOS_IM_GEOMETRY=str(tree.parent / "imGeometry40.dxbc"),
               DEADOS_TR_EXP=str(tree.parent / "trExp40.dxbc"),
               DEADOS_TR_LOG=str(tree.parent / "trLog40.dxbc"),
               DEADOS_TR_SIN=str(tree.parent / "trSin40.dxbc"),
               DEADOS_TR_COS=str(tree.parent / "trCos40.dxbc"),
               DEADOS_TR_PAIR=str(tree.parent / "trPair40.dxbc"),
               DEADOS_TR_MODS=str(tree.parent / "trMods40.dxbc"),
               DEADOS_TR_POWER=str(tree.parent / "trPower40.dxbc"),
               DEADOS_TR_DEPTH=str(tree.parent / "trDepth40.dxbc"),
               DEADOS_TR_SAMPLE=str(tree.parent / "trSample.dxbc"),
               DEADOS_TR_VERTEX=str(tree.parent / "trVertex40.dxbc"),
               DEADOS_TR_GEOMETRY=str(tree.parent / "trGeometry40.dxbc"),
               DEADOS_TR_COMPUTE=str(tree.parent / "transcendental.dxbc"),
               DEADOS_GA_DIVIDE=str(tree.parent / "gaGeometryDivide40.dxbc"),
               DEADOS_GA_SIGNED=str(tree.parent / "gaGeometrySigned40.dxbc"),
               DEADOS_GA_UNSIGNED=str(tree.parent / "gaGeometryUnsigned40.dxbc"),
               DEADOS_GA_CLAMP=str(tree.parent / "gaGeometryClamp40.dxbc"),
               DEADOS_GA_VERTEX=str(tree.parent / "gaVertex40.dxbc"),
               DEADOS_GA_PIXEL=str(tree.parent / "gaPixel40.dxbc"),
               DEADOS_GA_SAMPLE=str(tree.parent / "gaSample.dxbc"),
               DEADOS_GT_LOAD=str(tree.parent / "gtGeometryLoad40.dxbc"),
               DEADOS_GT_LEVEL=str(tree.parent / "gtGeometryLevel40.dxbc"),
               DEADOS_GT_INFO=str(tree.parent / "gtGeometryInfo40.dxbc"),
               DEADOS_GT_ARRAY=str(tree.parent / "gtGeometryArray40.dxbc"),
               DEADOS_GT_BUFFER=str(tree.parent / "gtGeometryBuffer40.dxbc"),
               DEADOS_GT_SHADOW=str(tree.parent / "gtGeometryShadow40.dxbc"),
               DEADOS_GT_MS=str(tree.parent / "gtGeometryMS.dxbc"),
               DEADOS_GP_EXPAND=str(tree.parent / "gpGeometryExpand40.dxbc"),
               DEADOS_GP_ENDS=str(tree.parent / "gpGeometryEnds40.dxbc"),
               DEADOS_GP_EDGES=str(tree.parent / "gpGeometryEdges40.dxbc"),
               DEADOS_GP_LOOP=str(tree.parent / "gpGeometryLoop40.dxbc"),
               DEADOS_GJ_LINE=str(tree.parent / "gjGeometryLine40.dxbc"),
               DEADOS_GJ_TRIANGLE=str(tree.parent / "gjGeometryTriangle40.dxbc"),
               DEADOS_GJ_LOOP=str(tree.parent / "gjGeometryLoop40.dxbc"),
               DEADOS_GJ_FACE=str(tree.parent / "gjGeometryFace40.dxbc"),
               DEADOS_GJ_ID=str(tree.parent / "gjGeometryID40.dxbc"),
               DEADOS_VF_VERTEX=str(tree.parent / "vfVertex40.dxbc"),
               DEADOS_VF_SHORT=str(tree.parent / "vfVertexShort40.dxbc"),
               DEADOS_VI_UINT=str(tree.parent / "viVertexUint40.dxbc"),
               DEADOS_VI_SINT=str(tree.parent / "viVertexSint40.dxbc"),
               DEADOS_VI_MIXED=str(tree.parent / "viVertexMixed40.dxbc"),
               DEADOS_TB_FLOAT=str(tree.parent / "tbVertexFloat40.dxbc"),
               DEADOS_TB_SINT=str(tree.parent / "tbVertexSint40.dxbc"),
               DEADOS_TB_UINT=str(tree.parent / "tbVertexUint40.dxbc"),
               DEADOS_TB_GEOMETRY=str(tree.parent / "tbGeometry40.dxbc"),
               DEADOS_TB_PIXEL=str(tree.parent / "tbPixel40.dxbc"),
               DEADOS_CV_VERTEX=str(tree.parent / "cvVertex40.dxbc"),
               DEADOS_CV_GEOMETRY=str(tree.parent / "cvGeometry40.dxbc"),
               DEADOS_CV_PIXEL=str(tree.parent / "cvPixel40.dxbc"),
               DEADOS_CV_PARTIAL=str(tree.parent / "cvPartial40.dxbc"),
               DEADOS_FLAT_VERTEX=str(tree.parent / "flatVertex40.dxbc"),
               DEADOS_FLAT_GEOMETRY=str(tree.parent / "flatGeometry40.dxbc"),
               DEADOS_FLAT_PIXEL=str(tree.parent / "flatPixel40.dxbc"),
               DEADOS_FLAT_MIXED=str(tree.parent / "flatMixed40.dxbc"),
               DEADOS_FLAT_SAMPLE=str(tree.parent / "flatSample.dxbc"),
               DEADOS_WIDE_VERTEX=str(tree.parent / "wideVertex40.dxbc"),
               DEADOS_WIDE_GEOMETRY=str(tree.parent / "wideGeometry40.dxbc"),
               DEADOS_WIDE_PIXEL=str(tree.parent / "widePixel40.dxbc"),
               DEADOS_WIDE_LOOP=str(tree.parent / "wideLoop40.dxbc"),
               DEADOS_CBG_VERTEX=str(tree.parent / "cbgVertex40.dxbc"),
               DEADOS_CBG_GEOMETRY=str(tree.parent / "cbgGeometry40.dxbc"),
               DEADOS_CBG_PIXEL=str(tree.parent / "cbgPixel40.dxbc"),
               DEADOS_DYN_VERTEX=str(tree.parent / "dynVertex40.dxbc"),
               DEADOS_DYN_GEOMETRY=str(tree.parent / "dynGeometry40.dxbc"),
               DEADOS_DYN_PIXEL=str(tree.parent / "dynPixel40.dxbc"),
               DEADOS_ICB_VERTEX=str(tree.parent / "icbVertex40.dxbc"),
               DEADOS_ICB_GEOMETRY=str(tree.parent / "icbGeometry40.dxbc"),
               DEADOS_ICB_PIXEL=str(tree.parent / "icbPixel40.dxbc"),
               DEADOS_ICB_COMPUTE=str(tree.parent / "icbCompute40.dxbc"),
               DEADOS_IO_VERTEX=str(tree.parent / "ioVertex40.dxbc"),
               DEADOS_IO_GEOMETRY=str(tree.parent / "ioGeometry40.dxbc"),
               DEADOS_IO_PIXEL=str(tree.parent / "ioPixel40.dxbc"),
               DEADOS_IO_WIDE_VERTEX=str(tree.parent / "ioWideVertex.dxbc"),
               DEADOS_IO_WIDE_GEOMETRY=str(tree.parent / "ioWideGeometry.dxbc"),
               DEADOS_MRT_VERTEX=str(tree.parent / "mrtVertex40.dxbc"),
               DEADOS_MRT_PIXEL=str(tree.parent / "mrtPixel40.dxbc"),
               DEADOS_MRT_LAST=str(tree.parent / "mrtLast40.dxbc"),
               DEADOS_R32_VERTEX=str(tree.parent / "r32Vertex40.dxbc"),
               DEADOS_R32_COLOR=str(tree.parent / "r32Color40.dxbc"),
               DEADOS_PACKED_RAW=str(tree.parent / "packedRaw.dxbc"),
               DEADOS_PACKED_VERTEX=str(tree.parent / "packedVertex.dxbc"),
               DEADOS_R32_READ=str(tree.parent / "r32Read40.dxbc"),
               DEADOS_RGB_VERTEX=str(tree.parent / "rgbVertex40.dxbc"),
               DEADOS_RGB_UV=str(tree.parent / "rgbUV40.dxbc"),
               DEADOS_RGB_SAMPLE=str(tree.parent / "rgbSample40.dxbc"),
               DEADOS_RGB_READ=str(tree.parent / "rgbRead40.dxbc"),
               DEADOS_CUBE_LEVEL=str(tree.parent / "cubeLevel40.dxbc"),
               DEADOS_CUBE_GRAD=str(tree.parent / "cubeGrad40.dxbc"),
               DEADOS_CUBE_AUTO=str(tree.parent / "cubeAuto40.dxbc"),
               DEADOS_LINE_DIRECT=str(tree.parent / "lineDirect40.dxbc"),
               DEADOS_LINE_LEVEL=str(tree.parent / "lineLevel40.dxbc"),
               DEADOS_LINE_FETCH=str(tree.parent / "lineFetch40.dxbc"),
               DEADOS_LINE_AUTO=str(tree.parent / "lineAuto40.dxbc"),
               DEADOS_LINE_CS=str(tree.parent / "lineRead40.dxbc"),
               DEADOS_VOLUME_LOAD=str(tree.parent / "volumeLoad40.dxbc"),
               DEADOS_VOLUME_GRAD=str(tree.parent / "volumeGrad40.dxbc"),
               DEADOS_VOLUME_AUTO=str(tree.parent / "volumeAuto40.dxbc"),
               DEADOS_VOLUME_CS=str(tree.parent / "volumeRead40.dxbc"),
               DEADOS_CUBE_READ=str(tree.parent / "cubeRead40.dxbc"),
               DEADOS_CUBE_ARRAY_LEVEL=str(tree.parent / "cubeArrayLevel.dxbc"),
               DEADOS_CUBE_ARRAY_GRAD=str(tree.parent / "cubeArrayGrad.dxbc"),
               DEADOS_CUBE_ARRAY_AUTO=str(tree.parent / "cubeArrayAuto.dxbc"),
               DEADOS_CUBE_ARRAY_READ=str(tree.parent / "cubeArrayRead.dxbc"),
               DEADOS_BC_SIGNED=str(tree.parent / "bcSigned40.dxbc"),
               DEADOS_R8_VERTEX=str(tree.parent / "r8Vertex40.dxbc"),
               DEADOS_A8_VERTEX=str(tree.parent / "a8Vertex40.dxbc"),
               DEADOS_R16_VERTEX=str(tree.parent / "r16Vertex40.dxbc"),
               DEADOS_FRACTIONS=str(tree.parent / "fractions.dxbc"),
               DEADOS_CS=str(tree.parent / "compute.dxbc"), DEADOS_BITS=str(tree.parent / "bits.dxbc"),
               DEADOS_IMAGES=str(tree.parent / "images.dxbc"), DEADOS_IMAGES40=str(tree.parent / "images40.dxbc"),
               DEADOS_RAWMAP=str(tree.parent / "rawmap.dxbc"),
               DEADOS_CHOOSE_INPUT=str(tree.parent / "chooseInput.dxbc"),
               DEADOS_SELECT_WORDS=str(tree.parent / "selectWords.dxbc"),
               DEADOS_INVERT_WORDS=str(tree.parent / "invertWords.dxbc"),
               DEADOS_SUBTRACT_WORDS=str(tree.parent / "subtractWords.dxbc"),
               DEADOS_LESS_WORDS=str(tree.parent / "lessWords.dxbc"),
               DEADOS_GE_WORDS=str(tree.parent / "geWords.dxbc"),
               DEADOS_SHIFT_WORDS=str(tree.parent / "shiftWords.dxbc"),
               DEADOS_SIGNED_WORDS=str(tree.parent / "signedWords.dxbc"),
               DEADOS_COMBINE_WORDS=str(tree.parent / "combineWords.dxbc"),
               DEADOS_GUARDED=str(tree.parent / "guarded.dxbc"),
               DEADOS_CLIP_ROWS=str(tree.parent / "clipRows.dxbc"),
               DEADOS_FLOATS=str(tree.parent / "floats.dxbc"), DEADOS_FLOATS40=str(tree.parent / "floats40.dxbc"),
               DEADOS_PAIR=str(tree.parent / "pair.dxbc"), DEADOS_EXCHANGE=str(tree.parent / "exchange.dxbc"),
               DEADOS_INTEGER=str(tree.parent / "integer.dxbc"),
               DEADOS_VECTORS=str(tree.parent / "vectors.dxbc"), DEADOS_TRANSFORM=str(tree.parent / "transform.dxbc"),
               DEADOS_CONVERT=str(tree.parent / "convert.dxbc"), DEADOS_PROJECT=str(tree.parent / "project.dxbc"),
               DEADOS_ROUNDING=str(tree.parent / "rounding.dxbc"), DEADOS_BARS=str(tree.parent / "bars.dxbc"))
    subprocess.run(["rustc", "--edition", "2024", "--test", "user/tests/modules/d3d11_program.rs",
                    "--extern", f"deados_softgl={softgl}", "-L", f"dependency={tree.parent}",
                    "-o", checks], env=env, cwd=ROOT, check=True)
    subprocess.run([checks], cwd=ROOT, check=True)
    exe = tree / "d3d.exe"
    subprocess.run([
        vc / "bin/Hostx64" / arch / "cl.exe", "/nologo", "/O2", "/GS-", "/GR-", "/Zl", "/Oi", "/std:c++17",
        *("/I" + str(p) for p in (tree.parent, vc / "include", sdk / "shared", sdk / "um", sdk / "ucrt")),
        *([] if modern_only else ["/DDEADOS_GRAPHICS_SUITE", "user/tests/modules/d3d9.cpp"]),
        "/Fo" + str(tree.parent) + "/", "/Fe" + str(exe),
        "user/tests/modules/d3d11.cpp",
        "/link", "/nodefaultlib", "/entry:start", "/subsystem:console",
        "/libpath:" + str(kit / "Lib" / sdk.name / "um" / arch),
        "d3d9.lib", "d3d11.lib", "d3d10.lib", "d3d10_1.lib", "dxgi.lib", "user32.lib", "kernel32.lib", "gdi32.lib", "/Brepro",
    ], cwd=ROOT, check=True)
    return exe


def coverage_image(mode):
    """Select a private x64 runtime for a standard VGA comparison."""
    if not mode:
        return []
    feature = mode + "-coverage"
    dll, _ = runtime.compile_runtime("x64", OUT / feature / "runtime", features=(feature,))
    return ["--dev-lab", "--d3d11-lab-runtime", dll.relative_to(ROOT).as_posix()]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--distro", default="Debian", help="WSL distribution with the image tools")
    parser.add_argument("--qemu", type=Path, help="Run the guest with a local QEMU executable outside WSL")
    parser.add_argument("--reuse-build", action="store_true", help="Reuse an up-to-date scripts/build.py build")
    parser.add_argument("--coverage", choices=("reference", "gen6"), help="Exercise reference tiles or Gen6 fallback on QEMU")
    parser.add_argument("--require-compute", action="store_true",
                        help="Require committed compute results from the VirGL2 device")
    parser.add_argument("--virgl", action="store_true", help="Check VirGL execution and visible presentation in QEMU")
    parser.add_argument("--trace-dir", type=Path,
                        help="Save a private serial trace per VM and sample Windows VirGL host counters")
    parser.add_argument("--readback-only", action="store_true",
                        help="Compare VirGL results without checking the SDL window on a local emulator")
    parser.add_argument("--arch", choices=("x86", "x64"), default="x64", help="SDK application architecture")
    parser.add_argument("--blend", action="store_true", help="Exercise D3D10, 10.1 and 11 blending, depth and texture sampling")
    parser.add_argument("--modern-only", action="store_true", help="Run the D3D10/11 probe independently of the D3D9 HAL")
    parser.add_argument("--record", action="store_true", help="Encode the QEMU cube frames with host FFmpeg")
    parser.add_argument("--capture", action="store_true", help="Save the bars, instances, grids and final Direct3D desktop under target/d3d11-lab")
    args = parser.parse_args()
    if args.require_compute and (not args.virgl or args.blend):
        parser.error("--require-compute requires --virgl and the compute probe")
    if args.readback_only and not (args.virgl and args.qemu):
        parser.error("--readback-only requires --virgl and --qemu")
    if os.name == "nt" and args.qemu and args.virgl and not args.readback_only:
        parser.error("VirGL screen comparison requires Linux Xvfb. Use --readback-only for local Windows QEMU.")
    if args.virgl and (args.record or args.capture):
        parser.error("VirGL scanout has no QEMU surface for PNG capture")
    if args.coverage and args.arch != "x64":
        parser.error("The private coverage runtime requires x64")
    if args.blend and (args.record or args.capture or args.coverage or args.modern_only):
        parser.error("--blend runs a separate blending and texture probe")
    if args.modern_only and args.coverage:
        parser.error("The coverage verifier requires D3D9 and D3D10/11 together")
    if args.virgl and args.coverage:
        parser.error("--virgl uses the standard runtime")
    if not args.reuse_build:
        subprocess.run([sys.executable, "-B", "scripts/build.py"], cwd=ROOT, check=True)
    distro = ["wsl", "-d", args.distro, "--"]
    wsl = [*distro, "python3", "-B"]
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=OUT) as directory:
        work = Path(directory)
        tree = work / "tree"
        tree.mkdir()
        exe = (compile_blend(tree, args.arch) if args.blend else
               compile_probe(tree, modern_only=args.modern_only, arch=args.arch))
        digest = hashlib.sha256(exe.read_bytes()).hexdigest()
        version = subprocess.check_output(["cmd.exe", "/d", "/c", "ver"], text=True).strip()
        key = hashlib.sha256((digest + version).encode()).hexdigest()[:20]
        reference = OUT / f"windows-{key}.txt"
        print(version, args.arch, digest, flush=True)
        if not reference.exists():
            result = subprocess.run([exe], cwd=work, capture_output=True, timeout=60)
            if result.returncode:
                raise RuntimeError(result.stdout.decode(errors="replace"))
            reference.write_bytes(result.stdout)
        iso = work / "probe.iso"

        def relative(path):
            return path.relative_to(ROOT).as_posix()

        subprocess.run([*wsl, "scripts/image.py", ".", "--fixture-tree", relative(tree),
                        *coverage_image(args.coverage), "--output", relative(iso)], cwd=ROOT, check=True)
        frames = work / "frames"
        capture = OUT / (work.name + "-d3d.png")
        verifier = verify_compositor.verifier(distro, args.qemu, args.virgl)
        subprocess.run([*verifier, relative(iso),
                        "--d3d-reference", relative(reference),
                        *(["--trace-dir", args.trace_dir] if args.trace_dir else []),
                        *(["--readback-only"] if args.readback_only else []),
                        *(["--require-compute"] if args.require_compute else []),
                        *(["--coverage", args.coverage] if args.coverage else []),
                        *(["--d3d-frames", relative(frames)] if args.record else []),
                        *(["--d3d-capture", relative(capture)] if args.capture else [])], cwd=ROOT, check=True)
        if args.capture:
            print("Compute capture", capture.with_name(capture.stem + "-bars.png"))
            print("Instances capture", capture.with_name(capture.stem + "-instances.png"))
            print("Combined textures capture", capture.with_name(capture.stem + "-combined.png"))
            print("Dependent texture capture", capture.with_name(capture.stem + "-uv.png"))
            print("Biased offset capture", capture.with_name(capture.stem + "-offset.png"))
            print("Mirror and border capture", capture.with_name(capture.stem + "-address.png"))
            print("Mixed filter capture", capture.with_name(capture.stem + "-mm.png"))
            print("Texture array capture", capture.with_name(capture.stem + "-array.png"))
            print("Array render target capture", capture.with_name(capture.stem + "-rt.png"))
            print("ID grid capture", capture.with_name(capture.stem + "-ids.png"))
            print("Vertex texture capture", capture.with_name(capture.stem + "-texels.png"))
            print("Filtered grid capture", capture.with_name(capture.stem + "-filtered.png"))
            print("Texture dimensions capture", capture.with_name(capture.stem + "-dimensions.png"))
            print("Vertex fetch capture", capture.with_name(capture.stem + "-fetch.png"))
            print("Combined creation capture", capture.with_name(capture.stem + "-create.png"))
            print("Direct3D 10 capture", capture.with_name(capture.stem + "-ten.png"))
            print("Direct3D 10.1 capture", capture.with_name(capture.stem + "-ten1.png"))
            print("Desktop capture", capture)
        if args.record:
            movie = OUT / (work.name + "-cube.gif")
            subprocess.run(["ffmpeg", "-v", "error", "-n", "-framerate", "16",
                            "-i", frames / "%02d.png", "-filter_complex",
                            "crop=320:240:344:244,split[a][b];[a]palettegen[p];[b][p]paletteuse",
                            "-loop", "0", movie], check=True)
            print("Cube recording", movie)


if __name__ == "__main__":
    main()
