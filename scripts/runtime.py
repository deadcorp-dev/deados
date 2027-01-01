"""Build freestanding PE runtime providers and their real export forwarders."""
from pathlib import Path
import json
from datetime import datetime, timezone
import os
import re
import shutil
import struct
import subprocess

ROOT = Path(__file__).resolve().parents[1]
# Both machines share provider sources. The i386 set is what a 32-bit
# process loads from SysWOW64.
MACHINES = {
    "x64": {"target": "x86_64-pc-windows-msvc", "coff": 0x8664, "output": "target/user",
            "build": "target/runtime-build", "runtime": 0x180000000,
            "forwarder": lambda index: 0x180000000 + index * 0x1000000},
    "x86": {"target": "i686-pc-windows-msvc", "coff": 0x14c, "output": "target/user32",
            "build": "target/runtime-build-i686", "runtime": 0x6b000000,
            "forwarder": lambda index: 0x70000000 + index * 0x100000},
}
# Interfaces the i386 Windows ABI does not define: table-based unwinding and
# the C scope handler are AMD64 contracts.
AMD64_ONLY = {"RtlAddGrowableFunctionTable", "RtlGrowFunctionTable", "RtlDeleteGrowableFunctionTable",
              "RtlAddFunctionTable", "RtlDeleteFunctionTable", "RtlLookupFunctionEntry", "RtlVirtualUnwind", "RtlUnwindEx", "__C_specific_handler"}
# The owned msvcrt.dll implements AMD64 scope handling only.
X86_ABSENT = {"msvcrt.dll"}
# The legacy Direct3D 8 runtime is a WoW64 provider on x64 Windows.
X86_ONLY = {"d3d8.dll": ["Direct3DCreate8"]}
PROVIDER_ORDINALS = {
    # Windows 10.0.26300 WoW64 export table.
    ("d3d8.dll", "Direct3DCreate8"): 5,
    # WSOCK32 forwards these MSWSOCK functions on Windows build 26100.
    ("wsock32.dll", "AcceptEx"): 1141,
    ("wsock32.dll", "GetAcceptExSockaddrs"): 1142,
    # Windows 10 build 26100 WinLDAP export table.
    ("wldap32.dll", "ldap_err2string"): 22,
    ("wldap32.dll", "ldap_first_entry"): 26,
    ("wldap32.dll", "ldap_next_entry"): 27,
    ("wldap32.dll", "ldap_get_dn"): 30,
    ("wldap32.dll", "ldap_first_attribute"): 32,
    ("wldap32.dll", "ldap_next_attribute"): 33,
    ("wldap32.dll", "ldap_get_values_len"): 35,
    ("wldap32.dll", "ldap_msgfree"): 41,
    ("wldap32.dll", "ldap_unbind_s"): 46,
    ("wldap32.dll", "ldap_search_s"): 50,
    ("wldap32.dll", "ldap_simple_bind_s"): 60,
    ("wldap32.dll", "ldap_value_free_len"): 79,
    ("wldap32.dll", "ldap_init"): 143,
    ("wldap32.dll", "ldap_memfree"): 200,
    ("wldap32.dll", "ldap_set_option"): 211,
    ("wldap32.dll", "ber_free"): 301,
    ("winspool.drv", "GetDefaultPrinterW"): 203,
    ("oleaut32.dll", "LoadTypeLib"): 161,
    ("oleaut32.dll", "VariantTimeToSystemTime"): 185,
    ("oleaut32.dll", "VarUI4FromStr"): 277,
    ("dsound.dll", "DirectSoundCreate"): 1,
    ("dsound.dll", "DirectSoundEnumerateA"): 2,
    ("dsound.dll", "DirectSoundEnumerateW"): 3,
    ("dsound.dll", "DirectSoundCreate8"): 11,
    ("comctl32.dll", "InitCommonControls"): 17,
    ("comctl32.dll", "SetWindowSubclass"): 410,
    ("comctl32.dll", "GetWindowSubclass"): 411,
    ("comctl32.dll", "RemoveWindowSubclass"): 412,
    ("comctl32.dll", "DefSubclassProc"): 413,
    ("shlwapi.dll", "SHCreateMemStream"): 12,
    ("shell32.dll", "SHChangeNotifyRegister"): 2,
    ("shell32.dll", "SHChangeNotifyDeregister"): 4,
    ("shell32.dll", "SHCreateStdEnumFmtEtc"): 74,
    ("ws2_32.dll", "accept"): 1,
    ("ws2_32.dll", "bind"): 2,
    ("ws2_32.dll", "closesocket"): 3,
    ("ws2_32.dll", "connect"): 4,
    ("ws2_32.dll", "getpeername"): 5,
    ("ws2_32.dll", "getsockname"): 6,
    ("ws2_32.dll", "getsockopt"): 7,
    ("ws2_32.dll", "htonl"): 8,
    ("ws2_32.dll", "htons"): 9,
    ("ws2_32.dll", "ioctlsocket"): 10,
    ("ws2_32.dll", "inet_addr"): 11,
    ("ws2_32.dll", "inet_ntoa"): 12,
    ("ws2_32.dll", "listen"): 13,
    ("ws2_32.dll", "ntohl"): 14,
    ("ws2_32.dll", "ntohs"): 15,
    ("ws2_32.dll", "recv"): 16,
    ("ws2_32.dll", "recvfrom"): 17,
    ("ws2_32.dll", "select"): 18,
    ("ws2_32.dll", "send"): 19,
    ("ws2_32.dll", "sendto"): 20,
    ("ws2_32.dll", "setsockopt"): 21,
    ("ws2_32.dll", "shutdown"): 22,
    ("ws2_32.dll", "socket"): 23,
    ("ws2_32.dll", "gethostbyaddr"): 51,
    ("ws2_32.dll", "gethostbyname"): 52,
    ("ws2_32.dll", "getprotobyname"): 53,
    ("ws2_32.dll", "getprotobynumber"): 54,
    ("ws2_32.dll", "getservbyname"): 55,
    ("ws2_32.dll", "getservbyport"): 56,
    ("ws2_32.dll", "gethostname"): 57,
    ("ws2_32.dll", "WSAAsyncSelect"): 101,
    ("dwmapi.dll", "DwmEnableComposition"): 102,
    ("uxtheme.dll", "DrawThemeBackgroundEx"): 47,
    ("ws2_32.dll", "WSAGetLastError"): 111,
    ("ws2_32.dll", "WSASetLastError"): 112,
    ("ws2_32.dll", "WSAStartup"): 115,
    ("ws2_32.dll", "WSACleanup"): 116,
    ("ws2_32.dll", "__WSAFDIsSet"): 151,
    ("shell32.dll", "RunFileDlg"): 61,
    ("shell32.dll", "ILFree"): 155,
    ("shell32.dll", "ILCreateFromPathW"): 190,
    ("shell32.dll", "IsUserAnAdmin"): 680,
    ("shlwapi.dll", "IsCharSpaceW"): 29,
    ("shlwapi.dll", "QISearch"): 219,
    ("shlwapi.dll", "IsOS"): 437,
    ("oleaut32.dll", "SysAllocString"): 2,
    ("oleaut32.dll", "SysAllocStringLen"): 4,
    ("oleaut32.dll", "SysReAllocStringLen"): 5,
    ("oleaut32.dll", "SysFreeString"): 6,
    ("oleaut32.dll", "SysStringLen"): 7,
    ("oleaut32.dll", "VariantInit"): 8,
    ("oleaut32.dll", "VariantClear"): 9,
    ("oleaut32.dll", "VariantCopy"): 10,
    ("oleaut32.dll", "VariantChangeType"): 12,
    ("oleaut32.dll", "SafeArrayCreate"): 15,
    ("oleaut32.dll", "SafeArrayDestroy"): 16,
    ("oleaut32.dll", "SafeArrayGetDim"): 17,
    ("oleaut32.dll", "SafeArrayGetUBound"): 19,
    ("oleaut32.dll", "SafeArrayGetLBound"): 20,
    ("oleaut32.dll", "SafeArrayAccessData"): 23,
    ("oleaut32.dll", "SafeArrayUnaccessData"): 24,
    ("oleaut32.dll", "SafeArrayGetElement"): 25,
    ("oleaut32.dll", "SafeArrayPutElement"): 26,
    ("oleaut32.dll", "SafeArrayCopy"): 27,
    ("oleaut32.dll", "DispGetParam"): 28,
    ("oleaut32.dll", "SafeArrayRedim"): 40,
    ("oleaut32.dll", "SafeArrayGetVartype"): 77,
    ("oleaut32.dll", "VariantChangeTypeEx"): 147,
    ("oleaut32.dll", "SafeArrayPtrOfIndex"): 148,
    ("oleaut32.dll", "SysStringByteLen"): 149,
    ("oleaut32.dll", "SysAllocStringByteLen"): 150,
    ("oleaut32.dll", "LoadRegTypeLib"): 162,
    ("oleaut32.dll", "GetErrorInfo"): 200,
    ("oleaut32.dll", "VarBstrCmp"): 314,
    ("oleaut32.dll", "SafeArrayCreateVector"): 411,
}


# WSOCK32 and WS2_32 differ at ordinals 10 through 12.
PROVIDER_ORDINALS.update({
    ("wsock32.dll", name): {"inet_addr": 10, "inet_ntoa": 11, "ioctlsocket": 12}.get(name, ordinal)
    for (library, name), ordinal in PROVIDER_ORDINALS.items() if library == "ws2_32.dll"
})


def provider_exports(root, machine):
    exports = json.loads((root / "user/runtime/exports.json").read_text(encoding="utf-8"))
    if machine == "x86":
        exports.update(X86_ONLY)
        return {library: [name for name in names if name not in AMD64_ONLY]
                for library, names in exports.items() if library not in X86_ABSENT}
    return exports


def native_services(root):
    """Service numbers that user/win32 declares with ntdll::native!."""
    declaration = re.compile(r'\bnative! \{ (0x[0-9a-f]+);\s+pub unsafe extern "system" fn (\w+)\(')
    services = {}
    for source in sorted((root / "user/win32/src").rglob("*.rs")):
        for number, name in declaration.findall(source.read_text(encoding="utf-8")):
            if name in services:
                raise ValueError("native service declared twice: " + name)
            services[name] = int(number, 16)
    if len(set(services.values())) != len(services):
        raise ValueError("native services share a number")
    return services


def service_stub(number):
    """The x64 system call stub of NTDLL: mov r10, rcx; mov eax, number;
    syscall; ret. Native clients recognize these instructions, copy them and
    write their own entry over the 16 bytes."""
    return b"\x4c\x8b\xd1\xb8" + struct.pack("<I", number) + bytes.fromhex("0f05c3 666690 6690")


def service_object(machine, services):
    """A COFF object that defines one public function per native service."""
    code = b"".join(service_stub(number) for number in services.values())
    symbols, strings = b"", b""
    for index, name in enumerate(services):
        symbols += struct.pack("<IIIhHBB", 0, 4 + len(strings), index * 16, 1, 0x20, 2, 0)
        strings += name.encode("ascii") + b"\0"
    header = struct.pack("<HHIIIHH", machine, 1, 0, 60 + len(code), len(services), 0, 0)
    # Executable code, readable, aligned on 16 bytes.
    section = struct.pack("<8sIIIIIIHHI", b".text", 0, 0, len(code), 60, 0, 0, 0, 0, 0x60500020)
    return header + section + code + symbols + struct.pack("<I", 4 + len(strings)) + strings


def exported_names(path):
    """Names in a PE export directory, for checking forwarder targets."""
    data = Path(path).read_bytes()
    header = struct.unpack_from("<I", data, 0x3C)[0]
    optional = header + 24
    magic = struct.unpack_from("<H", data, optional)[0]
    rva = struct.unpack_from("<I", data, optional + (96 if magic == 0x10B else 112))[0]
    count, size = struct.unpack_from("<HH", data, header + 6)[0], struct.unpack_from("<H", data, header + 20)[0]
    sections = [struct.unpack_from("<IIII", data, optional + size + 40 * index + 8) for index in range(count)]

    def offset(address):
        for virtual_size, virtual, raw_size, raw in sections:
            if virtual <= address < virtual + max(virtual_size, raw_size):
                return address - virtual + raw
        raise ValueError("export RVA outside sections")
    if not rva:
        return set()
    directory = offset(rva)
    names, table = struct.unpack_from("<I", data, directory + 24)[0], struct.unpack_from("<I", data, directory + 32)[0]
    result = set()
    for index in range(names):
        start = offset(struct.unpack_from("<I", data, offset(table) + 4 * index)[0])
        result.add(data[start:data.index(b"\0", start)].decode("ascii"))
    return result


def release_id():
    # Capture real build provenance. SOURCE_DATE_EPOCH permits reproducible release builds.
    epoch = os.environ.get("SOURCE_DATE_EPOCH")
    date = (datetime.fromtimestamp(int(epoch), timezone.utc) if epoch else datetime.now(timezone.utc)).strftime("%Y%m%d")
    revision = subprocess.check_output(["git", "rev-parse", "--short=8", "HEAD"], cwd=ROOT, text=True).strip()
    dirty = subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT, text=True).strip()
    version = next(line.split('"')[1] for line in (ROOT / "user/runtime/Cargo.toml").read_text().splitlines() if line.startswith('version ='))
    return f"{date}-{version}-release-g{revision}" + ("-dirty" if dirty else "")


def build(release=None):
    release = release or release_id()
    providers = build_machine("x64", release)
    build_machine("x86", release)
    return providers


def base_version_resource(directory, library, machine):
    """Use the same NT compatibility version as the boot profile and PEB."""
    from resources import build as build_resources
    registry = json.loads((ROOT / "boot/registry.json").read_text(encoding="utf-8"))
    profile = registry["SOFTWARE"][r"Microsoft\Windows NT\CurrentVersion"]
    parts = [int(profile[field]["data"]) for field in (
        "CurrentMajorVersionNumber", "CurrentMinorVersionNumber", "CurrentBuildNumber"
    )] + [0]
    if not all(0 <= n <= 65535 for n in parts):
        raise ValueError("NT file version components must fit in WORDs")
    version = ".".join(map(str, parts))
    numbers = ",".join(map(str, parts))
    source = directory / (library + ".rc")
    source.write_text(fr"""1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 2
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "ProductName", "DeadOS\0"
            VALUE "FileDescription", "DeadOS base API provider\0"
            VALUE "OriginalFilename", "{library}\0"
            VALUE "FileVersion", "{version}\0"
            VALUE "ProductVersion", "{version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
""", encoding="ascii")
    return build_resources(source, directory / (library + "-version.obj"), machine)


def compile_runtime(machine, target, release=None, *, features=()):
    profile = MACHINES[machine]
    TARGET = profile["target"]
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    host = next(line.split(": ", 1)[1] for line in subprocess.check_output(["rustc", "-Vv"], text=True).splitlines() if line.startswith("host: "))
    linker = sysroot / "lib/rustlib" / host / "bin" / ("rust-lld.exe" if os.name == "nt" else "rust-lld")
    environment = dict(os.environ)
    environment.pop("CARGO_ENCODED_RUSTFLAGS", None)
    environment["DEADOS_RELEASE_ID"] = release or release_id()
    environment["RUSTFLAGS"] = " ".join([
        "-Clinker=" + str(linker), "-Clink-arg=/noentry", "-Clink-arg=/nodefaultlib",
        "-Clink-arg=/subsystem:windows", "-Clink-arg=/base:" + hex(profile["runtime"]), "-Clink-arg=/Brepro",
    ])
    subprocess.run([
        "cargo", "build", "--release", "--locked", "--offline", "--target", TARGET,
        "--manifest-path", str(ROOT / "user/runtime/Cargo.toml"), "--target-dir", str(target),
        *(["--features", ",".join(features)] if features else []),
    ], cwd=ROOT, env=environment, check=True)
    return target / TARGET / "release/deados_runtime.dll", linker


def build_machine(machine, release=None):
    profile = MACHINES[machine]
    target = ROOT / profile["build"]
    dll, linker = compile_runtime(machine, target, release)
    output = ROOT / profile["output"]
    output.mkdir(exist_ok=True)
    shutil.copyfile(dll, output / "deados_runtime.dll")
    exports = provider_exports(ROOT, machine)
    if machine == "x86":
        available = exported_names(output / "deados_runtime.dll")
        missing = sorted({name for names in exports.values() for name in names} - available)
        if missing:
            raise RuntimeError("i386 runtime lacks declared exports: " + ", ".join(missing))
    definitions = target / "definitions"
    definitions.mkdir(exist_ok=True)
    # lld produces only an import library for a .def with no object input.
    # This authored COFF data section gives a forwarder-only DLL its image
    # input without inventing code or a DLL initialization callback.
    marker = b"DeadOS runtime export provider\0"
    metadata = definitions / "provider.obj"
    metadata.write_bytes(
        struct.pack("<HHIIIHH", profile["coff"], 1, 0, 0, 0, 0, 0)
        + struct.pack("<8sIIIIIIHHI", b".rdata\0\0", 0, 0, len(marker), 60, 0, 0, 0, 0, 0x40000040)
        + marker
    )
    for index, (library, names) in enumerate(exports.items(), start=1):
        if library == 'msvcrt.dll':
            from crt_runtime import build as build_crt
            build_crt(ROOT,linker,output,profile["forwarder"](index))
            continue
        resources = []
        if library in ("kernel32.dll", "kernelbase.dll"):
            resources.append(str(base_version_resource(definitions, library, machine)))
        if library == 'shell32.dll':
            from resources import build as build_resources
            resources.append(str(build_resources(ROOT/'user/resources/shell32.rc',definitions/'shell32-resources.obj',machine)))
        # Native AMD64 clients can resolve NTDLL exports by reading the
        # PE export table directly. NTDLL owns the system call stubs that
        # the runtime imports. The linker emits callable import thunks for
        # its other exports, backed by the common runtime. Keep private
        # transports as forwarders, including the process bootstrap.
        native = machine == "x64" and library == "ntdll.dll"
        if native:
            stubs = definitions / "services.obj"
            stubs.write_bytes(service_object(profile["coff"], native_services(ROOT)))
            resources += [str(stubs), str(dll.with_suffix(".dll.lib"))]
        definition = definitions / (library + ".def")
        definition.write_text("LIBRARY " + library + "\nEXPORTS\n" + "".join(
            "    " + name + ("" if native and not name.startswith("Deados") else "=deados_runtime." + name)
            + (f" @{PROVIDER_ORDINALS[library, name]}" if (library, name) in PROVIDER_ORDINALS else "")
            + "\n" for name in names
        ), encoding="utf-8")
        subprocess.run([
            str(linker), "-flavor", "link", "/dll", "/noentry", "/nodefaultlib", "/machine:" + machine,
            # I386 providers contain only forwarders and data, with no handlers.
            *(["/safeseh:no"] if machine == "x86" else []),
            "/subsystem:windows", "/Brepro", "/base:" + hex(profile["forwarder"](index)),
            "/def:" + str(definition), "/out:" + str(output / library),
            str(metadata), *resources,
        ], cwd=ROOT, check=True)
        if not (output / library).is_file():
            raise RuntimeError("Provider DLL was not produced: " + library)
    return ["deados_runtime.dll", *exports]


if __name__ == "__main__":
    print(json.dumps({"providers": build()}))
