#!/bin/sh
# Boot a live VirtIO-VGA GL guest without any data disks. Run at the repo root.
set -eu
host="$PWD/target/virgl/host/usr"
libs="$host/lib/x86_64-linux-gnu"
if [ -f "$libs/qemu/hw-display-virtio-vga-gl.so" ]; then
    export PATH="$host/bin:$PATH"
    export LD_LIBRARY_PATH="$libs${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    export QEMU_MODULE_DIR="$libs/qemu"
fi

if [ -c /dev/dxg ] && [ -z "${GALLIUM_DRIVER:-}" ]; then
    export GALLIUM_DRIVER=d3d12
fi
if [ "${1:-}" = --verify ]; then
    shift
    export SDL_VIDEODRIVER=x11
    exec xvfb-run -a -s '-screen 0 2560x1600x24' python3 -B scripts/verify_deadboot.py --virgl "$@"
fi
if [ "$#" -gt 1 ]; then
    echo "Usage: sh scripts/virgl.sh [ISO] or sh scripts/virgl.sh --verify ISO --code CODE --vars VARS" >&2
    exit 2
fi
exec qemu-system-x86_64 -machine q35 -m 1G -smp 2 -cpu max -nic none \
    -display sdl,gl=on -vga none -device virtio-vga-gl,xres=1024,yres=768 \
    -serial stdio -boot order=d -cdrom "${1:-target/deados.iso}"
