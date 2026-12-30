# CrabOS v1.0

Ultra-lightweight, zero-dependency 64-bit x86_64 bare-metal operating system written in pure `#![no_std]` + `alloc` Rust — featuring persistent **FAT32 disk storage**, **Ring 3 user space** with ELF64 binaries, **Intel `e1000` Gigabit networking** (`ARP`/`IPv4`/`ICMP ping`), **CMOS RTC** clock, and an **iOS / iPadOS-inspired `1024×768×32` Glassmorphism Desktop UI** with the custom anti-aliased **Crest** Crab logo.

## Screenshots

| Desktop & Live Verification | Apps & Dynamic Island |
| --- | --- |
| ![CrabOS v1.0 Glassmorphism Desktop](docs/desktop.png) | ![Notes, Calculator, and Dynamic Island](docs/apps.png) |
| *Live VirtualBox 7.2 run: 8/8 `selftest`, `ping`, Ring 3, `DISK:FAT32`, `NET:UP`, 8-icon floating Dock* | *Persistent Notes (`/disk/notes.txt`), iOS Calculator, and Dynamic Island* |

| Aurora Wallpaper & Crest Logo | About CrabOS Sheet |
| --- | --- |
| ![Aurora Mesh Wallpaper with Crest Crab Emblem](docs/wallpaper.png) | ![About CrabOS Frosted Glass Sheet](docs/about.png) |
| *Aurora mesh wallpaper with anti-aliased Crest Crab emblem* | *Frosted glass About CrabOS sheet* |

## Measured Footprint

- **Kernel ELF (`build/crabos.elf`)**: **210 KB** (includes kernel + GUI + Crest logo + FAT32 + Ring 3 ELF64 loader + e1000 TCP/IP stack + 34 KB of embedded Ring 3 `/bin/*` binaries!)
  - `.boot`: 294 B | `.text`: 134,879 B | `.rodata`: 61,184 B | `.data`: 9,432 B | `.bss`: 115,664 B
  - Total runtime image (`0x100000..0x151000`): **324 KiB**
- **Bootable GRUB ISO (`build/crabos.iso`)**: **5.5 MB**
- **Persistent FAT32 Disk (`build/disk.img` / `build/crabos-disk.vdi`)**: **16 MiB** (dynamic VDI)
- **Minimal WSL Rust Toolchain**: **677 MB** (`~/.rustup` 656 MB + `~/.cargo` 21 MB)

## OS Pillars (All Live-Verified in QEMU & Oracle VM VirtualBox 7.2)

1. **64-bit x86_64 Microkernel**: Multiboot1 → 32-to-64-bit long mode, GDT + TSS (Ring 0 & Ring 3 + dedicated 16 KiB Double Fault & syscall stacks), 256-entry IDT (`int 0x80` DPL=3), 8259 PIC (IRQ0/1/2/4/12), 100 Hz PIT timer, ACPI poweroff (QEMU & VirtualBox) + reboot.
2. **Memory Management**: Multiboot1 E820 parser & BGRX normalization, static bitmap 4 KiB physical frame allocator, 4-level x86_64 virtual paging (`USER` isolation on `p4[1]`, `WRITE_THROUGH`/`CACHE_DISABLE` MMIO), **16 MiB** hybrid O(1) slab (`16..=2048 B`) + coalescing free-list heap at `0x4000_0000`.
3. **Persistent Disk Storage (`/disk`)**:
   - **ATA PIO LBA28 IDE driver** (`src/drivers/ata.rs`) probing Primary & Secondary Master/Slave, flushing write cache (`0xE7`).
   - **Read/Write FAT32 filesystem** (`src/fs/fat32.rs`) supporting MBR or superfloppy BPB, cluster chains, file/dir create/overwrite/delete.
   - **Unified VFS** (`src/fs/mod.rs`) seamlessly routing `/disk/*` to FAT32 and `/`, `/bin`, `/etc`, `/proc`, `/tmp` to RAMFS.
4. **Hardware-Isolated Ring 3 User Space (`/bin/*`)**:
   - **ELF64 loader** (`src/exec/elf.rs`, `src/exec/mod.rs`) mapping programs at `0x0000_0080_0000_0000` with strict `USER` page permissions, `NX`/`RO` segment protection, and clean frame reclamation on exit/fault.
   - **`int 0x80` syscall ABI**: `SYS_WRITE (1)`, `SYS_EXIT (2)`, `SYS_UPTIME (3)`, `SYS_GETPID (4)`, `SYS_YIELD (5)`.
   - **Standalone Ring 3 binaries** (`user/*.S`): `/bin/hello`, `/bin/fib` (`fib(20) = 6765`), `/bin/sysinfo`, and `/bin/fault_test` (triggers hardware `#PF` at CPL=3 and terminates safely without crashing the OS).
5. **PCI & Intel `e1000` Networking**:
   - **PCI bus enumerator** (`src/drivers/pci.rs`) + **Intel `82540EM` driver** (`src/drivers/e1000.rs`) with identity-mapped DMA RX/TX descriptor rings.
   - **Ethernet II / ARP / IPv4 / ICMP stack** (`src/net/mod.rs`): live ARP table, Echo Reply server, and `ping <ip> [count]` (`0 ms` RTT to `10.0.2.2` verified on both QEMU and VirtualBox!).
6. **iOS / iPadOS Glassmorphism Desktop UI (`src/gui/`)**:
   - Anti-aliased **Crest** Crab logo (`src/gui/logo.rs`) in **Aurora/Sunset/Ocean** mesh wallpapers, Status Bar, Dock squircle, and **About CrabOS** glass sheet.
   - Real **CMOS RTC** clock (`src/drivers/rtc.rs`), **Dynamic Island**, emerald Wi-Fi indicator when `e1000` is UP, **Dark/Light** themes, **Control Center** (`F4`), and **8-icon floating Dock**.
   - **5 Windows**: **Terminal**, **System Monitor** (`DISK:FAT32`, `NET:UP`, RAM/Heap bars, live tasks), **Files** (unified VFS + Quick Look), **Notes** (editable, saves persistently to `/disk/notes.txt`), and **Calculator** (iOS circular keys).
   - Automatic `80×25` VGA text + COM1 serial fallback when booted headless without a linear framebuffer.

## Build & Run

```powershell
# Build Ring 3 ELF64 binaries, 16 MiB FAT32 disk image, kernel ELF, and bootable ISO
wsl -d Ubuntu -- bash -lc "cd /mnt/d/Crab && ./scripts/build.sh"

# Launch CrabOS v1.0 interactively in Oracle VM VirtualBox (128 MB, e1000 NAT, persistent VDI)
.\scripts\vbox.ps1 -StartGui

# Run automated VirtualBox verification + capture live desktop screenshot
.\scripts\vbox.ps1 -TestHeadless

# Launch in QEMU headless (with FAT32 disk.img + e1000 user networking)
.\scripts\run.ps1
```

## Shell Commands

- **System & Clock**: `help`, `uname`, `date`, `uptime`, `cpuinfo`, `clear`, `reboot`, `halt`
- **Memory & Disk**: `mem`, `vmem <hex_addr>`, `disk`
- **Ring 3 User Space**: `exec /bin/hello`, `exec /bin/fib`, `exec /bin/sysinfo`, `exec /bin/fault_test`
- **Networking**: `lspci`, `ifconfig`, `arp`, `ping <ip> [count]`
- **Tasks**: `ps`, `spawn <name> [interval_ms]`, `kill <id>`
- **Unified VFS**: `ls`, `cd`, `pwd`, `cat`, `write`, `touch`, `mkdir`, `rm`, `tree` (supports `/disk/*`, `/bin/*`, `/proc/*`)
- **GUI & Apps**: `gui [notes|calc|about|clean|reset|control|theme <dark|light>|wallpaper <aurora|sunset|ocean>|focus <win>]`
- **Diagnostics**: `bench`, `selftest` (8-check suite covering frames, paging, heap, RAMFS, PIT, FAT32, Ring 3 isolation, and e1000 ICMP ping)
