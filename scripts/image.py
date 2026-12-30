"""Assemble the production BIOS/UEFI ISO from explicit DeadOS build inputs."""
from pathlib import Path
import hashlib
import io
import zipfile
import argparse,json,shutil,struct,subprocess,tempfile
from runtime import provider_exports

parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('root',type=Path)
parser.add_argument('--output',type=Path)
parser.add_argument('--putty', type=Path, metavar='ZIP',
    help='Include the official PuTTY 0.85 x64 clients on a separate ISO')
wireless = parser.add_mutually_exclusive_group()
wireless.add_argument('--iwl6300-wifi', action='store_true',
    help='Enable desktop Intel 6300 Wi-Fi on the default entry')
wireless.add_argument('--iwl6300-lab', action='store_true',
    help='Enable local NETDIAG /WLAN experiments on the default entry')
wireless.add_argument('--iwl6300-scan', action='store_true',
    help='Run one passive Intel 6300 scan after runtime calibration on the default entry')
wireless.add_argument('--iwl6300-runtime', action='store_true',
    help='Run Intel 6300 INIT calibration and replay records into runtime firmware')
wireless.add_argument('--iwl6300-calibrate', action='store_true',
    help='Test the Intel 6300 initialization command queue after RX ALIVE')
wireless.add_argument('--iwl6300-rx', action='store_true',
    help='Enable the Intel 6300 initialization RX test on the default boot entry')
parser.add_argument('--wifi-profile-key', type=Path,
    help='Reuse a private 16-byte random profile key across local Wi-Fi image builds')
parser.add_argument('--wifi-profile-drive', choices=list('CDEFG'),
    help='Save encrypted profiles on this drive (default C, D-G use DEADOS.WFI at the root)')
parser.add_argument('--wlan-firmware', nargs=2, metavar=('VVVV:DDDD', 'FILE'),
    help='Stage one locally supplied wireless firmware image for a PCI vendor and device')
parser.add_argument('--compat32-fixture',type=Path,
    help='Explicit verification-only PE32 boot module; requires a separate output ISO')
parser.add_argument('--provider-fixture', type=Path,
    help='Add the provider comparison executable to a new verification ISO')
# Older local build commands can keep their flags. Selection now happens
# in the kernel for every image, independently of development services.
for option in ("--intel-graphics", "--intel-blt", "--intel-rcs"):
    parser.add_argument(option, action="store_true", help=argparse.SUPPRESS)
parser.add_argument('--dev-lab', action='store_true', help='Enable private development diagnostics')
parser.add_argument('--virgl-kernel', choices=('virgl-profile','virgl-reset-test','virgl-reference'),
    help='Select a separately built VirGL test kernel for a private fixture ISO')
parser.add_argument('--d3d11-lab-runtime', type=Path,
    help='Use instrumented coverage callbacks for a private verification fixture')
parser.add_argument('--qemu-s3', action='store_true',
    help='Use ACPI S3 for Sleep on the supported SeaBIOS guest')
parser.add_argument('--brief-vm', action='store_true',
    help='Omit successful virtual memory allocation and release lines on COM1')
parser.add_argument('--fixture-tree', type=Path,
    help='Add a verification-only tree of boot files to a new, private ISO')
parser.add_argument('--fixture-writable', action='append', default=[], metavar='PATH',
    help='Copy a relative verification tree file into private RAM at boot')
parser.add_argument('--fixture-writable-dir', action='append', default=[], metavar='PATH',
    help='Allow new DOSFS entries directly inside a verification tree directory')
parser.add_argument('--fixture-nt-build', type=int, metavar='NUMBER',
    help='Set the NT build in the private boot registry for version-dependent API tests')
controller = parser.add_mutually_exclusive_group()
controller.add_argument('--verify-ehci', action='store_true',
    help='Check EHCI storage and DMA teardown on a separate verification ISO')
controller.add_argument('--verify-xhci', action='store_true',
    help='Enumerate USB root ports and stop xHCI on a separate verification ISO')
controller.add_argument('--verify-hda', action='store_true',
    help='Run the HDA tone fixture on a separate verification ISO')
parser.add_argument('--legacy-grub', action='store_true',
    help='Build the BIOS-only GRUB comparison image instead of DeadBoot')
args=parser.parse_args()
if (args.intel_graphics or args.intel_blt or args.intel_rcs) and (
        not args.output or args.output.exists() or args.output.is_symlink()
        or args.output.resolve() == (args.root/'target/deados.iso').resolve()):
    parser.error('Intel acceleration is automatic. Remove obsolete graphics flags to build the standard ISO.')
if (args.iwl6300_rx or args.iwl6300_calibrate or args.iwl6300_runtime or args.iwl6300_scan or args.iwl6300_lab or args.iwl6300_wifi) and (not args.wlan_firmware or args.wlan_firmware[0] != '8086:4238'):
    parser.error('Intel 6300 tests require --wlan-firmware 8086:4238 FILE')
if (args.wifi_profile_key or args.wifi_profile_drive) and not args.iwl6300_wifi:
    parser.error('Wi-Fi profile options require --iwl6300-wifi')
verify_controller = args.verify_hda or args.verify_xhci or args.verify_ehci
writable = set(args.fixture_writable)
directories = set(args.fixture_writable_dir)
if args.virgl_kernel and not args.dev_lab:
    parser.error('--virgl-kernel requires --dev-lab')
if args.d3d11_lab_runtime and not args.dev_lab:
    parser.error('--d3d11-lab-runtime requires --dev-lab')
if args.dev_lab and not args.fixture_tree:
    parser.error('--dev-lab requires a private fixture ISO')
if (writable or directories) and not args.fixture_tree:
    parser.error('Writable fixtures require --fixture-tree')
if args.fixture_nt_build is not None and (not args.fixture_tree or not 0 <= args.fixture_nt_build <= 65535):
    parser.error('--fixture-nt-build requires --fixture-tree and a build number in 0..65535')
if args.fixture_tree and (args.compat32_fixture or verify_controller or args.provider_fixture
        or not args.output or args.output.exists() or not args.fixture_tree.is_dir()
        or args.output.resolve() == (args.root/'target/deados.iso').resolve()):
    parser.error('A verification tree requires a new, separate ISO')
if args.provider_fixture and (args.compat32_fixture or verify_controller or not args.output
        or args.output.exists() or args.output.resolve() == (args.root/'target/deados.iso').resolve()):
    parser.error('Provider verification requires a new, separate ISO')
if verify_controller and (args.compat32_fixture or not args.output or args.output.exists()
        or args.output.resolve() == (args.root/'target/deados.iso').resolve()):
    parser.error('Controller verification requires a new, separate ISO')
root=args.root.resolve()
if args.putty and (not args.output or args.output.exists() or args.output.is_symlink()
        or args.output.resolve() == (root/'target/deados.iso').resolve()):
    parser.error('PuTTY requires a new, separate ISO')
if args.compat32_fixture and (args.output is None or
        args.output.resolve()==(root/'target/deados.iso').resolve()):
    parser.error('compat32 verification requires a separate output ISO')
if args.compat32_fixture and args.output.exists():
    parser.error('compat32 verification refuses to overwrite an existing ISO')
# A local application fixture can include private binaries. Keep the staging
# tree on the host's temporary filesystem and discard it after mastering.
stage = tempfile.TemporaryDirectory(prefix='deados-image-')
image = Path(stage.name)
(image/'boot').mkdir(parents=True,exist_ok=True)
licenses=image/'licenses';licenses.mkdir()
shutil.copyfile(root/'LICENSE',licenses/'DeadOS-LICENSE')
shutil.copyfile(root/'NOTICE.md',licenses/'DeadOS-NOTICE.md')
shutil.copyfile(root/'DESIGN-REFERENCES.txt',licenses/'DESIGN-REFERENCES.txt')
for component in ['wine','reactos','rust-allocator','llvm','mesa-demos','iwl6300']:
    shutil.copytree(root/'licenses'/component,licenses/component)
if args.legacy_grub:
    (image/'boot/grub').mkdir()
    grub_licenses=licenses/'grub';grub_licenses.mkdir()
    shutil.copyfile('/usr/share/doc/grub-common/copyright',grub_licenses/'copyright')
    shutil.copyfile('/usr/share/common-licenses/GPL-3',grub_licenses/'GPL-3')
    grub_packages=subprocess.check_output(['dpkg-query','-W','-f=${source:Package} ${source:Version}\n','grub-common','grub-pc-bin'],text=True).splitlines()
    if len(grub_packages)!=2 or len(set(grub_packages))!=1:raise SystemExit('Matching Debian GRUB source versions required')
    (grub_licenses/'SOURCE.txt').write_text(grub_packages[0]+'\nhttps://sources.debian.org/src/'+grub_packages[0].replace(' ','/')+'/\n',encoding='utf-8')
notices=(root/'target'/json.loads((root/'target/rust-notices.json').read_text(encoding='utf-8'))['directory']).resolve()
if notices.parent!=(root/'target').resolve() or not notices.name.startswith('rust-notices-'):raise SystemExit('Invalid toolchain notice directory')
shutil.copytree(notices,licenses/'rust')
kernel_dir = root/'target'
if args.virgl_kernel:
    kernel_dir = kernel_dir/args.virgl_kernel
shutil.copyfile(kernel_dir/'x86_64-unknown-none/release/deados-kernel',image/'boot/deados-kernel')
modules=[]
if args.wlan_firmware:
    import hashlib, re, struct
    identity, source = args.wlan_firmware
    if not re.fullmatch(r'[0-9a-fA-F]{4}:[0-9a-fA-F]{4}', identity):
        parser.error('Expected a WLAN PCI ID in VVVV:DDDD form')
    vendor, device = (int(part, 16) for part in identity.split(':'))
    if vendor in (0, 0xffff) or not Path(source).is_file():
        parser.error('Invalid WLAN vendor or missing firmware file')
    with Path(source).open('rb') as stream:
        payload = stream.read((4 << 20) + 1)
    if not 0 < len(payload) <= 4 << 20:
        parser.error('WLAN firmware must contain 1 byte to 4 MiB')
    header = struct.pack('<8sHHI', b'DWLAN001', vendor, device, len(payload))
    digest = hashlib.sha256(header + payload).digest()
    (image/'boot/wlan.fw').write_bytes(header + digest + payload)
    modules.append(('wlan.fw', 'wlan-firmware'))
if args.iwl6300_wifi:
    import secrets
    if args.wifi_profile_key:
        with args.wifi_profile_key.open('rb') as stream:
            key = stream.read(17)
        if len(key) != 16 or not any(key):
            parser.error('Expected a private 16-byte random Wi-Fi profile key')
    else:
        key = secrets.token_bytes(16)
    drive = (args.wifi_profile_drive or 'C').encode('ascii')
    (image/'boot/wifi.key').write_bytes(drive + key)
    modules.append(('wifi.key', 'wifi-profile-key'))
    print('Private Wi-Fi image includes the profile key. Keep it private.', flush=True)
from registry_image import build
for name in build(root,output=image/'boot',nt_build=args.fixture_nt_build):
    modules.append((name,'registry-'+name))
for name in ['explorer.exe','control.exe','run.exe','winver.exe','taskmgr.exe','devmgmt.exe','dxdiag.exe','cmd.exe','winmine.exe','glxgears.exe','notepad.exe','calc.exe']:
    shutil.copyfile(root/'target/user'/name,image/'boot'/name)
    modules.append((name,name))
shutil.copyfile(root/'target/user/dwm.exe',image/'boot/dwm.exe')
modules.append(('dwm.exe','compositor:dwm.exe'))
if args.putty:
    # Pin the complete w64/putty.zip from the upstream 0.85 SHA256SUMS.
    archive = args.putty.read_bytes()
    if hashlib.sha256(archive).hexdigest() != 'e0b36e5381ecc78dd06a291bab25fb9d95bc991d0d864cf2741a5bde82816668':
        parser.error('Expected the official PuTTY 0.85 w64/putty.zip (SHA-256 mismatch)')
    with zipfile.ZipFile(io.BytesIO(archive)) as clients:
        for name in ('putty.exe', 'plink.exe', 'pscp.exe', 'psftp.exe', 'scp.exe'):
            source = 'PSCP.EXE' if name == 'scp.exe' else name.upper()
            (image/'boot'/name).write_bytes(clients.read(source))
            modules.append((name, 'file:/Windows/System32/' + name))
    shutil.copytree(root/'licenses/putty', licenses/'putty')
providers=['deados_runtime.dll',*provider_exports(root,'x64')]
for name in providers:
    source = root/'target/user'/name
    if name == 'deados_runtime.dll' and args.d3d11_lab_runtime:
        source = args.d3d11_lab_runtime
    shutil.copyfile(source,image/'boot'/name)
    # The boot namespace only infers System32 for .exe and .dll files.
    modules.append((name, name if name.endswith('.dll') else 'file:/Windows/System32/'+name))
providers32=['deados_runtime.dll',*provider_exports(root,'x86')]
for name in providers32:
    source='x86-'+name
    shutil.copyfile(root/'target/user32'/name,image/'boot'/source)
    modules.append((source,'file:/Windows/SysWOW64/'+name))
for family,names in [('selawik',['selawk.ttf','selawkb.ttf','selawkl.ttf','selawksl.ttf','selawksb.ttf']),('reactos-tahoma',['tahoma.ttf','tahomabd.ttf']),('wine-system',['system.ttf'])]:
    for name in names:
        shutil.copyfile(root/'fonts'/family/name,image/'boot'/name)
        modules.append((name,'font-'+name))
for family,names in [('selawik',['OFL.txt']),('reactos-tahoma',['LICENSE.txt','NOTICE.md']),('wine-system',['COPYING.LIB','NOTICE.md'])]:
    destination=licenses/family;destination.mkdir(parents=True,exist_ok=True)
    for name in names:shutil.copyfile(root/'fonts'/family/name,destination/name)
for family,names in [('wine-system',['README.md','system.sfd','genttf.ff'])]:
    destination=licenses/family/'source';destination.mkdir(parents=True,exist_ok=True)
    for name in names:shutil.copyfile(root/'fonts'/family/'source'/name,destination/name)
shutil.copytree(root/'fonts/reactos-vga',licenses/'reactos-vga')
command = 'verbose-boot dev-lab' if args.dev_lab else 'verbose-boot'
if args.qemu_s3:
    command += ' qemu-s3'
if args.brief_vm:
    command += ' brief-vm'
if args.iwl6300_rx:
    command += ' iwl6300-rx'
if args.iwl6300_calibrate:
    command += ' iwl6300-calibrate'
if args.iwl6300_wifi:
    command += ' iwl6300-wifi'
if args.iwl6300_lab:
    command += ' iwl6300-lab'
if args.iwl6300_scan:
    command += ' iwl6300-scan'
if args.iwl6300_runtime:
    command += ' iwl6300-runtime'
if verify_controller:
    command += ' verify-ehci' if args.verify_ehci else ' verify-xhci' if args.verify_xhci else ' verify-hda'
if args.compat32_fixture:
    name='deados-compat32-test.exe'
    shutil.copyfile(args.compat32_fixture,image/'boot'/name)
    modules.append((name,name))
    command += ' verify-compat32'
if args.fixture_tree:
    command += ' trace-loader'
    if args.dev_lab:
        import hashlib
        kernel_id = hashlib.sha256((image/'boot/deados-kernel').read_bytes()).hexdigest()[:16]
        command += ' lab-kernel=' + kernel_id
        print('DevLink kernel', kernel_id, flush=True)
    # Keep the executable, configuration and media in the same boot
    # volume. A single module also preserves spaces in asset names.
    with (image/'boot/fixture-tree').open('xb') as archive:
        archive.write(b'DOSTREE3' if directories else b'DOSTREE2' if writable else b'DOSTREE1')
        for source in sorted(args.fixture_tree.rglob('*')):
            if source.is_symlink():
                parser.error('Verification files cannot be symlinks')
            name = source.relative_to(args.fixture_tree).as_posix()
            directory = name in directories and source.is_dir()
            if not directory and not source.is_file():
                continue
            size = 0 if directory else source.stat().st_size
            if (len(name) > 109 or not name.isascii() or not name.isprintable()
                    or any(c in name for c in '\\:*?"<>|') or size >= 1 << 32):
                parser.error(f'Unsupported boot file {name}')
            flags = 0
            if directory:
                directories.remove(name)
                flags = 1 << 30
            elif name in writable:
                writable.remove(name)
                flags = 1 << 31
            archive.write(struct.pack('<II', len(name) | flags, size))
            archive.write(name.encode('ascii'))
            archive.write(bytes(-archive.tell() % 4096))
            if directory:
                continue
            start = archive.tell()
            with source.open('rb') as data:
                shutil.copyfileobj(data, archive)
            if archive.tell() - start != size:
                parser.error(f'File changed during verification build: {name}')
    if writable:
        parser.error(f'Unknown writable fixture files: {sorted(writable)}')
    if directories:
        parser.error(f'Unknown writable fixture directories: {sorted(directories)}')
    modules.append(('fixture-tree','fixture-tree'))
if args.provider_fixture:
    shutil.copyfile(args.provider_fixture, image/'boot/ct.exe')
    modules.append(('ct.exe','file:/ct.exe'))
    shutil.copyfile(args.provider_fixture.parent / 'section.bin', image/'boot/section.bin')
    modules.append(('section.bin','file:/section.bin'))
    for leaf in ('deados_private_dep.dll', 'deados_private_top.dll'):
        shutil.copyfile(args.provider_fixture.parent / 'altered' / leaf, image/'boot'/leaf)
        modules.append((leaf,'file:/altered/'+leaf))
output=args.output or root/'target/deados.iso'
if not args.legacy_grub:
    from deadboot import build as build_deadboot
    build_deadboot(root, image, modules, output, command, 0 if args.fixture_tree and not args.dev_lab else 5,
                   install=not (args.fixture_tree or args.compat32_fixture or args.provider_fixture
                                or (args.wlan_firmware and not args.iwl6300_wifi) or verify_controller))
else:
    config=(root/'boot/grub.cfg').read_text(encoding='utf-8')
    config=config.replace('    start_deados verbose-boot\n',f'    start_deados {command}\n')
    if args.fixture_tree:
        config=config.replace('set timeout=5','set timeout=0').replace('set deados_verbose="$1"','set deados_verbose=""')
    marker='    echo "GRUB: boot modules generated by image.py" # DEADOS_BOOT_MODULES'
    if config.count(marker)!=1:raise SystemExit('Expected exactly one boot module insertion marker')
    config=config.replace(marker,'\n'.join(f'    load_deados_module /boot/{name} {label}' for name,label in modules))
    (image/'boot/grub/grub.cfg').write_text(config,encoding='utf-8')
    subprocess.run(['grub-script-check',str(image/'boot/grub/grub.cfg')],check=True)
    subprocess.run(['grub-mkrescue','-d','/usr/lib/grub/i386-pc',
        '--install-modules=biosdisk iso9660 normal multiboot2 all_video search search_fs_uuid configfile echo sleep test',
        '--fonts=','--themes=','--locales=','-o',str(output),str(image)],check=True)
stage.cleanup()
if not args.fixture_tree and not args.provider_fixture and not verify_controller and not args.compat32_fixture and not (root/'target/deados-data.raw').exists():
    from storage_image import create
    create(root/'target/deados-data.raw')
