"""Build DeadOS and DeadBoot, optionally assembling a hybrid BIOS/UEFI image."""
from pathlib import Path
import argparse,json,os,subprocess,sys,tempfile

ROOT=Path(__file__).resolve().parents[1]
p=argparse.ArgumentParser(description=__doc__)
p.add_argument('--iso',action='store_true')
a=p.parse_args()
# Keep the OS dependency-free across the kernel, applications and separately
# built DLL workspaces. Host build tools and the Rust toolchain are not cargo
# dependencies of the OS. Inspect resolved packages (including transitive
# dependencies) rather than relying on a particular Cargo.toml's spelling.
for manifest in ('Cargo.toml','user/Cargo.toml','user/runtime/Cargo.toml','user/msvcrt/Cargo.toml'):
    metadata=json.loads(subprocess.check_output(['cargo','metadata','--format-version=1','--locked','--offline',
        '--manifest-path',str(ROOT/manifest)],cwd=ROOT,text=True))
    for package in metadata['packages']:
        path=Path(package['manifest_path']).resolve()
        if package['source'] is not None or not path.is_relative_to(ROOT) or not package['name'].startswith('deados-'):
            raise RuntimeError(f"External Cargo dependency in {manifest}: {package['name']} ({path})")
sysroot=Path(subprocess.check_output(['rustc','--print','sysroot'],text=True).strip())
linker=sysroot/'lib/rustlib/x86_64-pc-windows-msvc/bin/rust-lld.exe'
(ROOT/'target').mkdir(exist_ok=True)
(ROOT/'target/user').mkdir(exist_ok=True)
import os,shutil
notices=Path(tempfile.mkdtemp(prefix='rust-notices-',dir=ROOT/'target'))
shutil.copyfile(sysroot/'share/doc/rust/COPYRIGHT-library.html',notices/'COPYRIGHT-library.html')
shutil.copytree(sysroot/'share/doc/rust/licenses',notices/'licenses')
(notices/'TOOLCHAIN.txt').write_text(subprocess.check_output(['rustc','-Vv'],text=True),encoding='utf-8')
(ROOT/'target/rust-notices.json').write_text(json.dumps({'directory':notices.name})+'\n',encoding='utf-8')
from runtime import build as build_runtime, release_id
# Explorer and both ShellAbout providers must describe the same build.
release = release_id()
user_env=dict(os.environ)
user_env['DEADOS_RELEASE_ID']=release
user_env['RUSTFLAGS']='-Clinker='+str(linker)+' -Clink-arg=/entry:start -Clink-arg=/nodefaultlib -Clink-arg=/subsystem:windows -Clink-arg=/base:0x140000000 -Clink-arg=/stack:262144,262144'
# The restored imported application keeps the original PE reserve/commit policy.
imported_env=dict(user_env)
imported_env['RUSTFLAGS']=user_env['RUSTFLAGS'].replace('/stack:262144,262144','/stack:524288,65536')
subprocess.run(['cargo','build','-p','deados-winver','-p','deados-explorer','-p','deados-run','-p','deados-taskmgr','-p','deados-devmgr','-p','deados-cmd','-p','deados-winmine','-p','deados-gears','-p','deados-triangle','-p','deados-notepad','-p','deados-calc','-p','deados-dwm','--release','--locked','--offline','--manifest-path',str(ROOT/'user/Cargo.toml'),
    '--target','x86_64-pc-windows-msvc','--target-dir',str(ROOT/'target/user-build')],cwd=ROOT,env=imported_env,check=True)
from resources import build as build_resources
explorer_resource=build_resources(ROOT/'user/resources/explorer.rc',ROOT/'target/user-build/explorer-resources.obj')
# Only Explorer receives this resource object; it is not a global linker flag
# applied to libraries or unrelated applications.
subprocess.run(['cargo','rustc','-p','deados-explorer','--bin','explorer','--release','--locked','--offline',
    '--manifest-path',str(ROOT/'user/Cargo.toml'),'--target','x86_64-pc-windows-msvc',
    '--target-dir',str(ROOT/'target/user-build'),'--','-C','link-arg='+str(explorer_resource)],
    cwd=ROOT,env=imported_env,check=True)
taskmgr_resource=build_resources(ROOT/'user/resources/taskmgr.rc',ROOT/'target/user-build/taskmgr-resources.obj')
subprocess.run(['cargo','rustc','-p','deados-taskmgr','--release','--locked','--offline',
    '--manifest-path',str(ROOT/'user/Cargo.toml'),'--target','x86_64-pc-windows-msvc',
    '--target-dir',str(ROOT/'target/user-build'),'--','-C','link-arg='+str(taskmgr_resource)],
    cwd=ROOT,env=imported_env,check=True)
devmgr_resource=build_resources(ROOT/'user/resources/devmgr.rc',ROOT/'target/user-build/devmgr-resources.obj')
subprocess.run(['cargo','rustc','-p','deados-devmgr','--release','--locked','--offline',
    '--manifest-path',str(ROOT/'user/Cargo.toml'),'--target','x86_64-pc-windows-msvc',
    '--target-dir',str(ROOT/'target/user-build'),'--','-C','link-arg='+str(devmgr_resource)],
    cwd=ROOT,env=imported_env,check=True)
dxdiag_resource=build_resources(ROOT/'user/resources/dxdiag.rc',ROOT/'target/user-build/dxdiag-resources.obj')
subprocess.run(['cargo','rustc','-p','deados-dxdiag','--release','--locked','--offline',
    '--manifest-path',str(ROOT/'user/Cargo.toml'),'--target','x86_64-pc-windows-msvc',
    '--target-dir',str(ROOT/'target/user-build'),'--','-C','link-arg='+str(dxdiag_resource)],
    cwd=ROOT,env=imported_env,check=True)
(ROOT/'target/user').mkdir(exist_ok=True)
for program in ['explorer','control','run','winver','taskmgr','devmgmt','dxdiag','cmd','winmine','glxgears','notepad','calc','dwm']:
    shutil.copyfile(ROOT/'target/user-build/x86_64-pc-windows-msvc/release'/(program+'.exe'),ROOT/'target/user'/(program+'.exe'))
build_runtime(release)
from pe_contract import verify as verify_pe_contracts
verify_pe_contracts(ROOT)
subprocess.run(['cargo','build','--release','--locked','--offline','-p','deados-kernel',
                '--target','x86_64-unknown-none'],cwd=ROOT,check=True)
from build_deadboot import build as build_deadboot
build_deadboot(ROOT)
if a.iso:
    if sys.platform=='win32':
        root='/mnt/'+ROOT.drive[0].lower()+ROOT.as_posix()[2:]
        subprocess.run(['wsl','--user','root','-e','python3',root+'/scripts/image.py',root],check=True)
    else:
        subprocess.run([sys.executable,str(ROOT/'scripts/image.py'),str(ROOT)],check=True)
