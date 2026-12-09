"""Assemble the production BIOS ISO from explicit DeadOS build inputs."""
from pathlib import Path
import argparse,json,shutil,subprocess,tempfile

parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('root',type=Path)
parser.add_argument('--output',type=Path)
args=parser.parse_args()
root=args.root.resolve()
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
providers=['deados_runtime.dll',*json.loads((root/'user/runtime/exports.json').read_text(encoding='utf-8'))]
for name in providers:
    shutil.copyfile(root/'target/user'/name,image/'boot'/name)
    modules.append('    module2 /boot/'+name+' '+name)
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
config=config.replace('    boot','\n'.join(modules)+'\n    boot')
(image/'boot/grub/grub.cfg').write_text(config,encoding='utf-8')
output=args.output or root/'target/deados.iso'
subprocess.run(['grub-mkrescue','-d','/usr/lib/grub/i386-pc',
    '--install-modules=biosdisk iso9660 normal multiboot2 all_video search search_fs_uuid configfile',
    '--fonts=','--themes=','--locales=','-o',str(output),str(image)],check=True)
if not (root/'target/deados-data.raw').exists():
    from storage_image import create
    create(root/'target/deados-data.raw')
