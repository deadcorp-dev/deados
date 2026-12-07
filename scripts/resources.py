"""Compile authored .rc resources to AMD64 COFF with GNU windres."""
from pathlib import Path
import os
import subprocess


def build(source, output):
    source, output = Path(source).resolve(), Path(output).resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    command = ["x86_64-w64-mingw32-windres", "--target=pe-x86-64",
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
