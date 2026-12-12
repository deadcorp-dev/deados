"""Compile authored .rc resources to AMD64 or i386 COFF with GNU windres."""
from pathlib import Path
import os
import subprocess


def build(source, output, machine="x64"):
    source, output = Path(source).resolve(), Path(output).resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    command = ["x86_64-w64-mingw32-windres", "--target=" + {"x64": "pe-x86-64", "x86": "pe-i386"}[machine],
               "--preprocessor=/usr/bin/cpp", "--input-format=rc", "--output-format=coff"]
    if os.name == "nt":
        def linux(path):
            if len(path.drive) != 2 or path.drive[1] != ":":
                raise ValueError("Resource build requires local drive paths")
            return "/mnt/" + path.drive[0].lower() + path.as_posix()[2:]
        command = ["wsl", "--user", "root", "-e", *command,
                   "--input=" + linux(source), "--output=" + linux(output)]
    else:
        command += ["--input=" + str(source), "--output=" + str(output)]
    subprocess.run(command, check=True)
    return output
