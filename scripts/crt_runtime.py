"""Build the owned CRT DLL with ordinary kernel32 imports and its own lifetime."""
import json, os, shutil, subprocess
from pathlib import Path

def build(root, linker, output, base):
    root=Path(root); target=root/'target/msvcrt-build'
    contract=json.loads((root/'user/msvcrt/contract.json').read_text(encoding='utf-8'))
    environment=dict(os.environ);environment.pop('CARGO_ENCODED_RUSTFLAGS',None)
    environment['RUSTFLAGS']=' '.join(['-Clinker='+str(linker),'-Clink-arg=/entry:'+contract['entry'],
        '-Clink-arg=/nodefaultlib','-Clink-arg=/subsystem:windows','-Clink-arg=/base:'+hex(base),'-Clink-arg=/Brepro'])
    subprocess.run(['cargo','build','--release','--locked','--offline','--target','x86_64-pc-windows-msvc',
        '--manifest-path',str(root/'user/msvcrt/Cargo.toml'),'--target-dir',str(target)],
        cwd=root,env=environment,check=True)
    shutil.copyfile(target/'x86_64-pc-windows-msvc/release/msvcrt.dll',Path(output)/'msvcrt.dll')
