"""Assemble the production BIOS ISO from explicit DeadOS build inputs."""
from pathlib import Path
import argparse,json,shutil,struct,subprocess,tempfile
from runtime import provider_exports

parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('root',type=Path)
parser.add_argument('--output',type=Path)
parser.add_argument('--compat32-fixture',type=Path,
    help='Explicit verification-only PE32 boot module; requires a separate output ISO')
parser.add_argument('--provider-fixture', type=Path,
    help='Add the provider comparison executable to a new verification ISO')
parser.add_argument('--fixture-tree', type=Path,
    help='Add a verification-only tree of boot files to a new, private ISO')
parser.add_argument('--fixture-writable', action='append', default=[], metavar='PATH',
    help='Copy a relative verification tree file into private RAM at boot')
parser.add_argument('--verify-hda', action='store_true',
    help='Run the HDA tone fixture on a separate verification ISO')
args=parser.parse_args()
writable = set(args.fixture_writable)
if writable and not args.fixture_tree:
    parser.error('--fixture-writable requires --fixture-tree')
if args.fixture_tree and (args.compat32_fixture or args.verify_hda or args.provider_fixture
        or not args.output or args.output.exists() or not args.fixture_tree.is_dir()
        or args.output.resolve() == (args.root/'target/deados.iso').resolve()):
    parser.error('A verification tree requires a new, separate ISO')
if args.provider_fixture and (args.compat32_fixture or args.verify_hda or not args.output
        or args.output.exists() or args.output.resolve() == (args.root/'target/deados.iso').resolve()):
    parser.error('Provider verification requires a new, separate ISO')
if args.verify_hda and (args.compat32_fixture or not args.output or args.output.exists()
        or args.output.resolve() == (args.root/'target/deados.iso').resolve()):
    parser.error('HDA verification requires a new, separate ISO')
root=args.root.resolve()
if args.compat32_fixture and (args.output is None or
        args.output.resolve()==(root/'target/deados.iso').resolve()):
    parser.error('compat32 verification requires a separate output ISO')
if args.compat32_fixture and args.output.exists():
    parser.error('compat32 verification refuses to overwrite an existing ISO')
# A local application fixture can include private binaries. Keep the staging
# tree on the host's temporary filesystem and discard it after mastering.
if args.fixture_tree or args.provider_fixture:
    stage = tempfile.TemporaryDirectory(prefix='image-fixture-')
    image = Path(stage.name)
else:
    image=Path(tempfile.mkdtemp(prefix='image-desktop-',dir=root/'target'))
(image/'boot/grub').mkdir(parents=True,exist_ok=True)
licenses=image/'licenses';licenses.mkdir()
shutil.copyfile(root/'LICENSE',licenses/'DeadOS-LICENSE')
shutil.copyfile(root/'NOTICE.md',licenses/'DeadOS-NOTICE.md')
shutil.copyfile(root/'DESIGN-REFERENCES.txt',licenses/'DESIGN-REFERENCES.txt')
for component in ['wine','reactos','rust-allocator','llvm']:
    shutil.copytree(root/'licenses'/component,licenses/component)
grub_licenses=licenses/'grub';grub_licenses.mkdir()
shutil.copyfile('/usr/share/doc/grub-common/copyright',grub_licenses/'copyright')
shutil.copyfile('/usr/share/common-licenses/GPL-3',grub_licenses/'GPL-3')
grub_packages=subprocess.check_output(['dpkg-query','-W','-f=${source:Package} ${source:Version}\n','grub-common','grub-pc-bin'],text=True).splitlines()
if len(grub_packages)!=2 or len(set(grub_packages))!=1:raise SystemExit('Matching Debian GRUB source versions required')
(grub_licenses/'SOURCE.txt').write_text(grub_packages[0]+'\nhttps://sources.debian.org/src/'+grub_packages[0].replace(' ','/')+'/\n',encoding='utf-8')
notices=(root/'target'/json.loads((root/'target/rust-notices.json').read_text(encoding='utf-8'))['directory']).resolve()
if notices.parent!=(root/'target').resolve() or not notices.name.startswith('rust-notices-'):raise SystemExit('Invalid toolchain notice directory')
shutil.copytree(notices,licenses/'rust')
shutil.copyfile(root/'target/x86_64-unknown-none/release/deados-kernel',image/'boot/deados-kernel')
config=(root/'boot/grub.cfg').read_text(encoding='utf-8')
modules=[]
from registry_image import build
for name in build(root,output=image/'boot'):
    modules.append('    module2 /boot/'+name+' registry-'+name)
for name in ['explorer.exe','run.exe','winver.exe','taskmgr.exe','devmgmt.exe','cmd.exe','winmine.exe','notepad.exe','calc.exe']:
    shutil.copyfile(root/'target/user'/name,image/'boot'/name)
    modules.append('    module2 /boot/'+name+' '+name)
shutil.copyfile(root/'target/user/dwm.exe',image/'boot/dwm.exe')
modules.append('    module2 /boot/dwm.exe compositor:dwm.exe')
providers=['deados_runtime.dll',*provider_exports(root,'x64')]
for name in providers:
    shutil.copyfile(root/'target/user'/name,image/'boot'/name)
    modules.append('    module2 /boot/'+name+' '+name)
providers32=['deados_runtime.dll',*provider_exports(root,'x86')]
for name in providers32:
    source='x86-'+name
    shutil.copyfile(root/'target/user32'/name,image/'boot'/source)
    modules.append('    module2 /boot/'+source+' file:/Windows/SysWOW64/'+name)
for family,names in [('selawik',['selawk.ttf','selawkb.ttf','selawkl.ttf','selawksl.ttf','selawksb.ttf']),('reactos-tahoma',['tahoma.ttf','tahomabd.ttf']),('wine-system',['system.ttf'])]:
    for name in names:
        shutil.copyfile(root/'fonts'/family/name,image/'boot'/name)
        modules.append('    module2 /boot/'+name+' font-'+name)
for family,names in [('selawik',['OFL.txt']),('reactos-tahoma',['LICENSE.txt','NOTICE.md']),('wine-system',['COPYING.LIB','NOTICE.md'])]:
    destination=licenses/family;destination.mkdir(parents=True,exist_ok=True)
    for name in names:shutil.copyfile(root/'fonts'/family/name,destination/name)
for family,names in [('wine-system',['README.md','system.sfd','genttf.ff'])]:
    destination=licenses/family/'source';destination.mkdir(parents=True,exist_ok=True)
    for name in names:shutil.copyfile(root/'fonts'/family/'source'/name,destination/name)
shutil.copytree(root/'fonts/reactos-vga',licenses/'reactos-vga')
if args.verify_hda:
    original='    start_deados verbose-boot\n'
    if config.count(original)!=1:raise SystemExit('Expected default verbose boot entry')
    config=config.replace(original,'    start_deados verbose-boot verify-hda\n')
if args.compat32_fixture:
    name='deados-compat32-test.exe'
    shutil.copyfile(args.compat32_fixture,image/'boot'/name)
    modules.append('    module2 /boot/'+name+' '+name)
    original='    start_deados verbose-boot\n'
    if config.count(original)!=1:raise SystemExit('Expected default verbose boot entry')
    config=config.replace(original,'    start_deados verbose-boot verify-compat32\n')
if args.fixture_tree:
    config = config.replace('set timeout=5', 'set timeout=0').replace(
        '    start_deados verbose-boot\n', '    start_deados verbose-boot trace-loader\n')
    # Avoid scrolling the emulated framebuffer for each staged file.
    config = config.replace('set deados_verbose="$1"', 'set deados_verbose=""')
    # Keep the executable, configuration and media in the same boot
    # volume. A single module also preserves spaces in asset names.
    with (image/'boot/fixture-tree').open('xb') as archive:
        archive.write(b'DOSTREE2' if writable else b'DOSTREE1')
        for source in sorted(args.fixture_tree.rglob('*')):
            if source.is_symlink():
                parser.error('Verification files cannot be symlinks')
            if not source.is_file():
                continue
            name = source.relative_to(args.fixture_tree).as_posix()
            size = source.stat().st_size
            if (len(name) > 109 or not name.isascii() or not name.isprintable()
                    or any(c in name for c in '\\:*?"<>|') or size >= 1 << 32):
                parser.error(f'Unsupported boot file {name}')
            flags = 0
            if name in writable:
                writable.remove(name)
                flags = 1 << 31
            archive.write(struct.pack('<II', len(name) | flags, size))
            archive.write(name.encode('ascii'))
            archive.write(bytes(-archive.tell() % 4096))
            start = archive.tell()
            with source.open('rb') as data:
                shutil.copyfileobj(data, archive)
            if archive.tell() - start != size:
                parser.error(f'File changed during verification build: {name}')
    if writable:
        parser.error(f'Unknown writable fixture files: {sorted(writable)}')
    modules.append('    module2 /boot/fixture-tree fixture-tree')
if args.provider_fixture:
    shutil.copyfile(args.provider_fixture, image/'boot/ct.exe')
    modules.append('    module2 /boot/ct.exe file:/ct.exe')
    shutil.copyfile(args.provider_fixture.parent / 'section.bin', image/'boot/section.bin')
    modules.append('    module2 /boot/section.bin file:/section.bin')
    for leaf in ('deados_private_dep.dll', 'deados_private_top.dll'):
        shutil.copyfile(args.provider_fixture.parent / 'altered' / leaf, image/'boot'/leaf)
        modules.append(f'    module2 /boot/{leaf} file:/altered/{leaf}')
marker='    echo "GRUB: boot modules generated by image.py" # DEADOS_BOOT_MODULES'
if config.count(marker)!=1:raise SystemExit('Expected exactly one boot module insertion marker')
config=config.replace(marker,'\n'.join(line.replace('module2 ','load_deados_module ',1) for line in modules))
(image/'boot/grub/grub.cfg').write_text(config,encoding='utf-8')
subprocess.run(['grub-script-check',str(image/'boot/grub/grub.cfg')],check=True)
output=args.output or root/'target/deados.iso'
subprocess.run(['grub-mkrescue','-d','/usr/lib/grub/i386-pc',
    '--install-modules=biosdisk iso9660 normal multiboot2 all_video search search_fs_uuid configfile echo sleep test',
    '--fonts=','--themes=','--locales=','-o',str(output),str(image)],check=True)
if args.fixture_tree or args.provider_fixture:
    stage.cleanup()
if not args.fixture_tree and not args.provider_fixture and not args.verify_hda and not args.compat32_fixture and not (root/'target/deados-data.raw').exists():
    from storage_image import create
    create(root/'target/deados-data.raw')
