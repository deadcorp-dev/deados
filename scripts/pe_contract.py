"""Check the built PE applications against the actual exported DLL providers."""
from pathlib import Path
import hashlib
import json
import struct
from runtime import PROVIDER_ORDINALS, native_services, service_stub


class Image:
    def __init__(self, path):
        self.path = Path(path)
        self.data = self.path.read_bytes()
        if self.data[:2] != b'MZ':
            raise ValueError(f'{path}: missing DOS header')
        pe = self.unpack('<I', 0x3c)[0]
        if self.data[pe:pe+4] != b'PE\0\0':
            raise ValueError(f'{path}: missing PE header')
        machine, count, _, _, _, optional_size, self.flags = self.unpack('<HHIIIHH', pe+4)
        self.optional = pe+24
        self.optional_size = optional_size
        if machine != 0x8664 or self.unpack('<H', self.optional)[0] != 0x20b or optional_size < 128:
            raise ValueError(f'{path}: expected AMD64 PE32+')
        if not 1 <= count <= 96:
            raise ValueError(f'{path}: invalid section count')
        self.sections = [self.unpack('<IIII', self.optional+optional_size+40*i+8) for i in range(count)]
        self.base = self.unpack('<Q', self.optional+24)[0]
        self.image_bytes = self.unpack('<I', self.optional+56)[0]
        self.subsystem = self.unpack('<H', self.optional+68)[0]
        self.stack_reserve, self.stack_commit = self.unpack('<QQ', self.optional+72)

    def unpack(self, fmt, offset):
        try:
            return struct.unpack_from(fmt, self.data, offset)
        except struct.error as error:
            raise ValueError(f'{self.path}: truncated PE structure') from error

    def offset(self, rva, size=1):
        for _, address, raw_size, raw in self.sections:
            if address <= rva and rva-address+size <= raw_size and raw+rva-address+size <= len(self.data):
                return raw+rva-address
        raise ValueError(f'{self.path}: RVA {rva:#x} has no file-backed bytes')

    def executable(self, rva):
        if not isinstance(rva, int):
            return False
        for index, (_, address, raw_size, _) in enumerate(self.sections):
            if address <= rva < address + raw_size:
                characteristics = self.unpack('<I', self.optional + self.optional_size + 40*index + 36)[0]
                return bool(characteristics & 0x20000000)
        return False

    def string(self, rva):
        start = self.offset(rva)
        end = self.data.find(b'\0', start, min(len(self.data), start+4096))
        if end < 0:
            raise ValueError(f'{self.path}: unterminated PE string')
        self.offset(rva, end-start+1)
        return self.data[start:end].decode('ascii')

    def directory(self, index):
        if self.unpack('<I', self.optional+108)[0] <= index:
            return 0, 0
        return self.unpack('<II', self.optional+112+index*8)

    def imports(self):
        rva, size = self.directory(1)
        result = {}
        if not rva:
            return result
        for offset in range(0, min(size, 4096), 20):
            lookup, _, _, name, iat = self.unpack('<IIIII', self.offset(rva+offset, 20))
            if not any((lookup, name, iat)):
                return result
            names = []
            for index in range(4096):
                value = self.unpack('<Q', self.offset((lookup or iat)+8*index, 8))[0]
                if not value:
                    break
                names.append('#'+str(value & 0xffff) if value >> 63 else self.string(value+2))
            else:
                raise ValueError(f'{self.path}: unterminated import lookup')
            library = self.string(name).lower()
            if library in result:
                raise ValueError(f'{self.path}: duplicate import descriptor')
            result[library] = names
        raise ValueError(f'{self.path}: unterminated import descriptors')

    def exports(self):
        rva, size = self.directory(0)
        result = {}
        if not rva:
            return result
        directory = self.offset(rva, 40)
        _, functions, names, function_rva, name_rva, ordinal_rva = self.unpack('<IIIIII', directory+16)
        if functions > 65536 or names > functions:
            raise ValueError(f'{self.path}: invalid export table')
        for index in range(names):
            name = self.string(self.unpack('<I', self.offset(name_rva+4*index, 4))[0])
            ordinal = self.unpack('<H', self.offset(ordinal_rva+2*index, 2))[0]
            if ordinal >= functions:
                raise ValueError(f'{self.path}: invalid export ordinal')
            address = self.unpack('<I', self.offset(function_rva+4*ordinal, 4))[0]
            if not 0 < address < self.image_bytes or name in result:
                raise ValueError(f'{self.path}: invalid named export')
            result[name] = self.string(address) if rva <= address < rva+size else address
        return result

    def export_ordinal(self, ordinal):
        rva, size = self.directory(0)
        if not rva:
            return None
        base, functions, _, table = self.unpack('<IIII', self.offset(rva, 40)+16)
        index = ordinal-base
        if not 0 <= index < functions:
            return None
        address = self.unpack('<I', self.offset(table+4*index, 4))[0]
        if address == 0:
            return None
        if not address < self.image_bytes:
            raise ValueError(f'{self.path}: invalid ordinal export')
        return self.string(address) if rva <= address < rva+size else address

    def identity(self):
        return {'sha256': hashlib.sha256(self.data).hexdigest(), 'bytes': len(self.data),
                'image_bytes': self.image_bytes, 'stack_reserve': self.stack_reserve,
                'stack_commit': self.stack_commit, 'imports': self.imports()}


def verify(root):
    root = Path(root)
    output = root/'target/user'
    declared = json.loads((root/'user/runtime/exports.json').read_text(encoding='utf-8'))
    runtime = Image(output/'deados_runtime.dll')
    if not runtime.flags & 0x2000:
        raise ValueError('Runtime provider is not a DLL')
    common = runtime.exports()
    records = {'deados_runtime.dll': runtime.identity()}
    providers = {}
    for library, names in declared.items():
        image = Image(output/library)
        actual = image.exports()
        internal = set()
        native = set()
        if library == 'msvcrt.dll':
            contract = json.loads((root/'user/msvcrt/contract.json').read_text(encoding='utf-8'))
            internal = set(contract['build_internal_exports'])
            entry = image.unpack('<I',image.optional+16)[0]
            if not entry or actual.get(contract['entry']) != entry:
                raise ValueError('CRT has no genuine owned DLL entry')
        if not image.flags & 0x2000 or set(actual) != set(names) | internal:
            raise ValueError(f'{library}: DLL export contract changed')
        if library == 'ntdll.dll':
            native = {name for name in names if not name.startswith('Deados')}
            services = native_services(root)
            imports = image.imports()
            if set(imports) != {'deados_runtime.dll'} or set(imports['deados_runtime.dll']) != native - set(services):
                raise ValueError('NTDLL native imports do not match its public exports')
            called = runtime.imports()
            if set(called) != {'ntdll.dll'} or not set(called['ntdll.dll']) <= set(services) <= native:
                raise ValueError('Runtime imports anything but the native services of NTDLL')
            for name, number in services.items():
                if image.data[image.offset(actual[name], 16):][:16] != service_stub(number):
                    raise ValueError(f'{library}!{name}: expected a system call stub')
            if len({actual[name] for name in native}) != len(native):
                raise ValueError('NTDLL has duplicate native entry points')
        for name in names:
            if library == 'ntdll.dll' and name in native:
                implemented = name in common if name not in services else name not in common
                if not image.executable(actual[name]) or not implemented:
                    raise ValueError(f'{library}!{name}: expected callable native entry')
            elif library == 'msvcrt.dll':
                if not isinstance(actual[name], int):
                    raise ValueError(f'{library}!{name}: CRT state/implementation forwarded out of its owner')
            elif actual[name] != 'deados_runtime.'+name or not isinstance(common.get(name), int):
                raise ValueError(f'{library}!{name}: missing implemented runtime export')
        for (dll, name), ordinal in PROVIDER_ORDINALS.items():
            if library == dll and image.export_ordinal(ordinal) != 'deados_runtime.'+name:
                raise ValueError(f'{dll} ordinal {ordinal} does not resolve to {name}')
        providers[library] = actual
        records[library] = image.identity()
    # CRT uses public heap/file APIs and the public NT targeted-unwind ABI.
    # C scope tables remain CRT-owned; stack walking stays in the NT provider.
    crt = Image(output/'msvcrt.dll')
    if set(crt.imports()) != {'kernel32.dll', 'ntdll.dll'}:
        raise ValueError('CRT must use ordinary kernel32 and NT unwind imports')
    if set(crt.imports()['ntdll.dll']) != {'RtlUnwindEx'}:
        raise ValueError('CRT NT imports must use the public targeted-unwind ABI')
    for library, names in crt.imports().items():
        for name in names:
            if name not in providers[library]:
                raise ValueError('CRT has an unresolved public import: '+library+'!'+name)
    if any(name in common for name in ['_fmode','_commode','_wcmdln','__wgetmainargs','atexit','_onexit','_cexit','_exit']):
        raise ValueError('Common Win32 runtime still owns CRT state')
    required = {
        'winver': {'ShellAboutW', 'ExitProcess'},
        'control': {'OpenEventW', 'SetEvent', 'CloseHandle', 'ExitProcess'},
        'explorer': {'CreateWindowExW', 'DrawTextW', 'LoadMenuW', 'GetSubMenu', 'TrackPopupMenu', 'DestroyMenu', 'DialogBoxIndirectParamW', 'SHDesktopService'},
        'run': {'SHRunDialogW', 'GetCommandLineW', 'ExitProcess'},
        'taskmgr': {'InitCommonControlsEx', 'DialogBoxParamW', 'CreateToolhelp32Snapshot', 'Process32FirstW', 'Process32NextW', 'GetSystemTimes', 'GetProcessTimes', 'K32GetProcessMemoryInfo', 'K32GetPerformanceInfo', 'GetMenu', 'SetMenu', 'LoadMenuW'},
        'devmgmt': {'InitCommonControlsEx','CM_Get_Device_ID_List_SizeW','CM_Get_Device_ID_ListW','CM_Locate_DevNodeW','CM_Get_DevNode_Status','CM_Get_DevNode_Registry_PropertyW','ImageList_LoadImageW','CreateWindowExW','LoadMenuW'},
        'dxdiag': {'InitCommonControlsEx','DialogBoxParamW','GetNativeSystemInfo','GlobalMemoryStatusEx','EnumDisplayDevicesW','EnumDisplaySettingsW','CM_Get_DevNode_Registry_PropertyW','DeadosQueryDisplayDiagnostics','Direct3DCreate9','wglCreateContext','glReadPixels','SwapBuffers','D3D10CreateDeviceAndSwapChain','D3D10CreateDeviceAndSwapChain1','D3D11CreateDeviceAndSwapChain','D3D11CreateDevice','QueryPerformanceCounter','QueryPerformanceFrequency','GetProcAddress','WriteFile'},
        'glxgears': {'CreateWindowExW','ChoosePixelFormat','SetPixelFormat','SwapBuffers','wglCreateContext','wglMakeCurrent','wglDeleteContext','glFrustum','glNewList','glCallList','glNormal3f','glVertex3f','SetTimer','GetTickCount64'},
        'winmine': {'CreateWindowExW','DrawTextW','GetTickCount64','CreateMenu','SetMenu'},
        'notepad': {'CreateWindowExW','CreateFileW','ReadFile','WriteFile','SetMenu'},
        'dwm': {'VirtualAlloc', 'ExitProcess', 'DeadOSCompositor'},
        'calc': {'CreateWindowExW','SetWindowTextW','GetMessageW','SetMenu'},
        'cmd': {'AllocConsole','FreeConsole','ReadConsoleW','WriteConsoleW','GetStdHandle','GetCurrentDirectoryW','SetCurrentDirectoryW','FindFirstFileW','CreateProcessW'},
    }
    for program, functions in required.items():
        image = Image(output/(program+'.exe'))
        imports = image.imports()
        if image.flags & 0x2000 or image.subsystem != 2 or (image.stack_reserve, image.stack_commit) != (524288, 65536):
            raise ValueError(f'{program}: original PE process contract changed')
        if not functions <= {name for names in imports.values() for name in names}:
            raise ValueError(f'{program}: original imported application path missing')
        for library, names in imports.items():
            if program == 'dwm' and library == 'deados_runtime.dll':
                if set(names) != {'DeadOSCompositor'} or not isinstance(common.get('DeadOSCompositor'), int):
                    raise ValueError('Missing private compositor transport')
                continue
            if library not in providers:
                raise ValueError(f'{program}: unresolved provider imports from {library}')
            provider = Image(output/library)
            for name in names:
                if name.startswith('#'):
                    if provider.export_ordinal(int(name[1:])) not in providers[library].values():
                        raise ValueError(f'{program}: unresolved ordinal {library}!{name}')
                elif name not in providers[library]:
                    raise ValueError(f'{program}: unresolved import {library}!{name}')
        records[program+'.exe'] = image.identity()
    # Functional parity and release approval retain their separate gates.
    receipt = {'providers_and_imported_app_contracts_verified': True,
               'restored_imported_applications': list(required),
               'remaining_static_application': None, 'images': records}
    (root/'target/user-build-info.json').write_text(json.dumps(receipt, indent=2)+'\n', encoding='utf-8')
    return receipt


if __name__ == '__main__':
    verify(Path(__file__).resolve().parents[1])
    print('Actual PE exports, forwarders, imported application contracts and stack policy verified.')
