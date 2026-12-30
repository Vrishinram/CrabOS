#!/usr/bin/env bash
set -euo pipefail

if ! command -v cargo >/dev/null 2>&1; then
    if [ -f "$HOME/.cargo/env" ]; then
        # shellcheck disable=SC1091
        source "$HOME/.cargo/env"
    fi
fi

mkdir -p build build/user

# 1. Assemble standalone Ring 3 ELF64 user programs (/bin/*)
echo "=== Building Ring 3 ELF64 User Programs ==="
for prog in hello fib sysinfo fault_test; do
    as --64 "user/${prog}.S" -o "build/user/${prog}.o"
    ld -m elf_x86_64 -T user/user.ld -z max-page-size=0x1000 -nostdlib --strip-all \
        "build/user/${prog}.o" -o "build/user/${prog}.elf"
    rm -f "build/user/${prog}.o"
done
ls -lh build/user/*.elf
echo

# 2. Build persistent 16 MiB FAT32 disk image (preserve across rebuilds if already present)
DISK_IMG="build/disk.img"
if [ ! -f "$DISK_IMG" ] && command -v mformat >/dev/null 2>&1; then
    echo "=== Creating 16 MiB FAT32 Disk Image ($DISK_IMG) ==="
    dd if=/dev/zero of="$DISK_IMG" bs=1M count=16 status=none
    mformat -i "$DISK_IMG" -F -v CRABDISK ::
    mmd -i "$DISK_IMG" ::/docs
    printf "Welcome to CrabOS v1.0 Notes!\nEdit this file in Notes or shell.\nChanges persist across VM reboots.\n" > /tmp/crab_notes.txt
    printf "CrabOS Persistent FAT32 Storage\nMounted automatically at /disk.\n" > /tmp/crab_welcome.txt
    mcopy -i "$DISK_IMG" /tmp/crab_notes.txt ::/notes.txt
    mcopy -i "$DISK_IMG" /tmp/crab_welcome.txt ::/docs/welcome.txt
    rm -f /tmp/crab_notes.txt /tmp/crab_welcome.txt
    echo "Seeded /notes.txt and /docs/welcome.txt on $DISK_IMG"
    echo
fi

# 3. Build CrabOS kernel (release, zero dependencies)
cargo build --release

RAW_ELF="target/x86_64-unknown-none/release/crabos"
OUT_ELF="build/crabos.elf"

objcopy -O elf32-i386 "$RAW_ELF" "$OUT_ELF"

# Verify Multiboot1 magic (0x1BADB002) lies within the first 8192 bytes of the ELF file
MB_LINE="$(od -An -tx4 -N 8192 -w4 -v "$OUT_ELF" | grep -n "1badb002" | head -n 1 || true)"
if [ -z "$MB_LINE" ]; then
    echo "ERROR: Multiboot1 magic 0x1BADB002 not found in first 8192 bytes of $OUT_ELF!" >&2
    exit 1
fi
WORD_IDX="$(echo "$MB_LINE" | cut -d: -f1)"
BYTE_OFFSET=$(( (WORD_IDX - 1) * 4 ))
echo "Multiboot1 header verified at file offset ${BYTE_OFFSET} bytes (< 8192)."

echo
echo "=== Artifact Sizes ==="
ls -lh "$OUT_ELF" "$DISK_IMG" 2>/dev/null || ls -lh "$OUT_ELF"
echo
echo "=== Section Sizes ==="
readelf -S "$OUT_ELF"
echo
echo "=== ELF Header ==="
readelf -h "$OUT_ELF" | grep -E "Class:|Machine:|Entry point"

# 4. Build bootable GRUB ISO for Oracle VM VirtualBox / real hardware
if command -v grub-mkrescue >/dev/null 2>&1 && command -v xorriso >/dev/null 2>&1; then
    ISO_DIR="build/isodir"
    OUT_ISO="build/crabos.iso"
    rm -rf "$ISO_DIR"
    mkdir -p "$ISO_DIR/boot/grub"
    cp "$OUT_ELF" "$ISO_DIR/boot/crabos.elf"
    cat > "$ISO_DIR/boot/grub/grub.cfg" <<'EOF'
set timeout=0
set default=0

menuentry "CrabOS" {
    insmod all_video
    set gfxpayload=1024x768x32
    multiboot /boot/crabos.elf
    boot
}
EOF
    grub-mkrescue -o "$OUT_ISO" "$ISO_DIR" >/dev/null 2>&1
    rm -rf "$ISO_DIR"
    echo
    echo "=== Bootable ISO Size ==="
    ls -lh "$OUT_ISO"
else
    echo
    echo "(Skipping ISO generation: grub-mkrescue / xorriso not installed)"
fi
