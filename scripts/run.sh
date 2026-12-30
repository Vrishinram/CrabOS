#!/usr/bin/env bash
set -euo pipefail

ELF="build/crabos.elf"
DISK="build/disk.img"
if [ ! -f "$ELF" ]; then
    ./scripts/build.sh
fi

MODE="--headless"
if [ "${1:-}" = "--vga" ]; then
    MODE="--vga"
elif [ "${1:-}" = "--headless" ]; then
    MODE="--headless"
elif [ -n "${DISPLAY:-}" ]; then
    MODE="--vga"
fi

COMMON_ARGS=(
    -kernel "$ELF"
    -m 128M
    -no-reboot
    -device isa-debug-exit,iobase=0xf4,iosize=0x04
    -netdev user,id=net0
    -device e1000,netdev=net0
)

if [ -f "$DISK" ]; then
    COMMON_ARGS+=(-drive "file=$DISK,format=raw,if=ide,index=0")
fi

if [ "$MODE" = "--headless" ]; then
    exec qemu-system-x86_64 "${COMMON_ARGS[@]}" -nographic
else
    exec qemu-system-x86_64 "${COMMON_ARGS[@]}" -serial stdio
fi
