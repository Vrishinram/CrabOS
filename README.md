<div align="center">

<img src="https://capsule-render.vercel.app/api?type=waving&color=0:0B0F1A,50:1E1B4B,100:FF5733&height=210&section=header&text=CrabOS%20v1.0&fontSize=52&fontColor=FFFFFF&fontAlignY=38&desc=Zero-Dependency%20Pure-Rust%20x86_64%20Bare-Metal%20Operating%20System&descAlignY=58&descSize=16" width="100%" alt="CrabOS v1.0 Banner"/>

<p>
  <strong>A 210 KB `#![no_std]` Rust x86_64 kernel with persistent FAT32 storage, Ring 3 ELF64 isolation, Intel e1000 networking, CMOS RTC, and an iOS-inspired 1024&times;768&times;32 Glassmorphism Desktop UI.</strong>
</p>

<p>
  <img src="https://img.shields.io/badge/Rust-%23!%5Bno__std%5D-CE412B?style=for-the-badge&logo=rust&logoColor=white" alt="Rust no_std"/>
  <img src="https://img.shields.io/badge/Arch-x86__64%20Long%20Mode-1E1B4B?style=for-the-badge" alt="x86_64"/>
  <img src="https://img.shields.io/badge/Kernel-210%20KB%20ELF-FF5733?style=for-the-badge" alt="210 KB Kernel"/>
  <img src="https://img.shields.io/badge/Dependencies-Zero%20Crates-00D4AA?style=for-the-badge" alt="Zero Dependencies"/>
  <img src="https://img.shields.io/badge/Verified-QEMU%20%26%20VirtualBox%207.2-007ACC?style=for-the-badge&logo=virtualbox&logoColor=white" alt="Verified on QEMU and VirtualBox"/>
</p>

<p>
  <a href="#-screenshots">Screenshots</a> &bull;
  <a href="#-overview">Overview</a> &bull;
  <a href="#-os-pillars">OS Pillars</a> &bull;
  <a href="#-architecture">Architecture</a> &bull;
  <a href="#-measured-footprint">Footprint</a> &bull;
  <a href="#-build--run">Build &amp; Run</a> &bull;
  <a href="#-shell-commands">Shell</a>
</p>

</div>

---

## 📸 Screenshots

| Desktop &amp; Live Verification | Apps &amp; Dynamic Island |
| :---: | :---: |
| <img src="docs/desktop.png" alt="CrabOS v1.0 Glassmorphism Desktop" width="100%"/> | <img src="docs/apps.png" alt="Notes, Calculator, and Dynamic Island" width="100%"/> |
| *Live VirtualBox 7.2 run: 8/8 `selftest`, `ping`, Ring 3, `DISK:FAT32`, `NET:UP`, 8-icon floating Dock* | *Persistent Notes (`/disk/notes.txt`), iOS Calculator, and Dynamic Island* |

| Aurora Wallpaper &amp; Crest Logo | About CrabOS Sheet |
| :---: | :---: |
| <img src="docs/wallpaper.png" alt="Aurora Mesh Wallpaper with Crest Crab Emblem" width="100%"/> | <img src="docs/about.png" alt="About CrabOS Frosted Glass Sheet" width="100%"/> |
| *Aurora mesh wallpaper with anti-aliased Crest Crab emblem* | *Frosted glass About CrabOS sheet* |

---

## 🎯 Overview

**CrabOS v1.0** is an ultra-lightweight, zero-dependency 64-bit x86_64 bare-metal operating system written entirely in pure `#![no_std]` + `alloc` Rust. Every subsystem — from the Multiboot1 long-mode trampoline and 4-level paging to the hybrid slab allocator, ATA PIO FAT32 filesystem, Ring 3 ELF64 loader, Intel `e1000` networking stack, and software-rendered Glassmorphism UI — is built from scratch with **zero third-party crates**.

> [!NOTE]
> All 6 OS pillars and the 8-check `selftest` suite are **live-verified** on both **QEMU** and **Oracle VM VirtualBox 7.2**, including reboot-persistent FAT32 writes, `0 ms` ICMP ping to `10.0.2.2`, and hardware-trapped Ring 3 `#PF` fault isolation.

---

## ✨ OS Pillars

| Pillar | Capabilities |
| :--- | :--- |
| **1. 64-bit x86_64 Microkernel** | Multiboot1 → 32-to-64-bit long mode, GDT + TSS (Ring 0 &amp; Ring 3 + dedicated 16 KiB Double Fault &amp; syscall stacks), 256-entry IDT (`int 0x80` DPL=3), 8259 PIC (IRQ0/1/2/4/12), 100 Hz PIT timer, ACPI poweroff (QEMU &amp; VirtualBox) + reboot |
| **2. Memory Management** | Multiboot1 E820 parser &amp; BGRX normalization, static bitmap 4 KiB physical frame allocator, 4-level x86_64 virtual paging (`USER` isolation on `p4[1]`, `WRITE_THROUGH`/`CACHE_DISABLE` MMIO), **16 MiB** hybrid O(1) slab (`16..=2048 B`) + coalescing free-list heap at `0x4000_0000` |
| **3. Persistent Disk Storage (`/disk`)** | **ATA PIO LBA28 IDE driver** (`src/drivers/ata.rs`) probing Primary &amp; Secondary Master/Slave with write cache flush (`0xE7`), **Read/Write FAT32** (`src/fs/fat32.rs`) supporting MBR or superfloppy BPB, cluster chains &amp; CRUD, **Unified VFS** (`src/fs/mod.rs`) routing `/disk/*` to FAT32 and `/`, `/bin`, `/etc`, `/proc`, `/tmp` to RAMFS |
| **4. Ring 3 User Space (`/bin/*`)** | **ELF64 loader** (`src/exec/elf.rs`, `src/exec/mod.rs`) mapping programs at `0x0000_0080_0000_0000` with strict `USER` permissions, `NX`/`RO` protection &amp; frame reclamation; **`int 0x80` syscall ABI** (`SYS_WRITE`, `SYS_EXIT`, `SYS_UPTIME`, `SYS_GETPID`, `SYS_YIELD`); standalone Ring 3 binaries `/bin/hello`, `/bin/fib` (`fib(20) = 6765`), `/bin/sysinfo`, and `/bin/fault_test` (safely traps `#PF` at CPL=3) |
| **5. PCI &amp; Intel `e1000` Networking** | **PCI bus enumerator** (`src/drivers/pci.rs`) + **Intel `82540EM` driver** (`src/drivers/e1000.rs`) with identity-mapped DMA RX/TX descriptor rings; **Ethernet II / ARP / IPv4 / ICMP stack** (`src/net/mod.rs`) with live ARP table, Echo Reply server &amp; `ping <ip> [count]` (`0 ms` RTT to `10.0.2.2`) |
| **6. iOS / iPadOS Glassmorphism UI** | Anti-aliased **Crest** Crab logo (`src/gui/logo.rs`) in **Aurora/Sunset/Ocean** mesh wallpapers, **CMOS RTC** clock (`src/drivers/rtc.rs`), **Dynamic Island**, emerald Wi-Fi indicator, **Dark/Light** themes, **Control Center** (`F4`), **8-icon floating Dock**, and **5 apps**: Terminal, System Monitor, Files, Notes (`/disk/notes.txt`), and Calculator (with automatic `80×25` VGA + COM1 serial fallback) |

---

## 🏗️ Architecture

```mermaid
flowchart TB
    subgraph HW["Boot & Hardware Layer"]
        MB["Multiboot1 (GRUB2)"] --> TR["32-to-64-bit Long Mode"]
        TR --> CPU["GDT / TSS / IDT / PIC / 100Hz PIT / RTC"]
    end

    subgraph KERNEL["CrabOS Microkernel (Ring 0 — 210 KB ELF)"]
        MM["Memory: E820 + Frame Bitmap + 4-Level Paging + 16 MiB Slab Heap"]
        VFS["Unified VFS: RAMFS + /proc + /bin + /disk (FAT32)"]
        DRV["Drivers: ATA PIO · PCI · Intel e1000 · PS/2 KB/Mouse · COM1 · VGA"]
        NET["Network Stack: Ethernet II / ARP / IPv4 / ICMP"]
        EXEC["ELF64 Loader & int 0x80 Syscall Gate"]
        TASK["Async Future Executor & Interactive Shell"]
    end

    subgraph UI["User & Presentation Layers"]
        R3["Ring 3 Space (CPL=3 @ 0x80_0000_0000): hello · fib · sysinfo · fault_test"]
        GUI["Glassmorphism Desktop (1024x768x32): Terminal · Monitor · Files · Notes · Calc"]
    end

    CPU --> MM
    MM --> VFS
    MM --> EXEC
    DRV --> VFS
    DRV --> NET
    EXEC --> R3
    TASK --> GUI
    VFS --> GUI
    NET --> GUI
```

---

## 📊 Measured Footprint

| Artifact / Section | Size | Details |
| :--- | :--- | :--- |
| **Kernel ELF (`build/crabos.elf`)** | **210 KB** | Kernel + GUI + Crest logo + FAT32 + ELF64 loader + e1000 stack + 34 KB embedded `/bin/*` binaries |
| `.boot` / `.text` / `.rodata` | `294 B` / `134,879 B` / `61,184 B` | Optimized with `opt-level = "z"`, `lto = "fat"`, `codegen-units = 1`, `strip = "symbols"` |
| `.data` / `.bss` | `9,432 B` / `115,664 B` | Total runtime image (`0x100000..0x151000`): **324 KiB** |
| **Bootable GRUB ISO (`build/crabos.iso`)** | **5.5 MB** | Ready for QEMU &amp; Oracle VM VirtualBox |
| **Persistent FAT32 Disk (`build/disk.img`)** | **16 MiB** | Converted to dynamic `build/crabos-disk.vdi` for VirtualBox |
| **Minimal WSL Rust Toolchain** | **677 MB** | `~/.rustup` (656 MB) + `~/.cargo` (21 MB) |

---

## 🛠️ Tech Stack

| Layer | Technology |
| :--- | :--- |
| **Kernel Language** | Rust (`#![no_std]` + `alloc`, `x86_64-unknown-none`, zero external crates) |
| **User Space** | x86_64 Assembly (`user/*.S`), custom linker script (`user/user.ld`), ELF64 |
| **Bootloader** | Multiboot1 + GRUB2 (`xorriso`, `grub-pc-bin`) |
| **Storage &amp; Network** | ATA PIO LBA28, FAT32 (`mtools`), PCI, Intel `82540EM` (`e1000`) |
| **Graphics** | Linear Framebuffer (`1024×768×32` BGRX), 4×4 supersampled Crest Crab emblem |
| **Virtualization &amp; Build** | WSL Ubuntu, QEMU 10.2.1, Oracle VM VirtualBox 7.2, PowerShell 5.1 |

---

## 🚀 Build &amp; Run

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

---

## 💻 Shell Commands

| Category | Commands |
| :--- | :--- |
| **System &amp; Clock** | `help`, `uname`, `date`, `uptime`, `cpuinfo`, `clear`, `reboot`, `halt` |
| **Memory &amp; Disk** | `mem`, `vmem <hex_addr>`, `disk` |
| **Ring 3 User Space** | `exec /bin/hello`, `exec /bin/fib`, `exec /bin/sysinfo`, `exec /bin/fault_test` |
| **Networking** | `lspci`, `ifconfig`, `arp`, `ping <ip> [count]` |
| **Tasks** | `ps`, `spawn <name> [interval_ms]`, `kill <id>` |
| **Unified VFS** | `ls`, `cd`, `pwd`, `cat`, `write`, `touch`, `mkdir`, `rm`, `tree` (supports `/disk/*`, `/bin/*`, `/proc/*`) |
| **GUI &amp; Apps** | `gui [notes\|calc\|about\|clean\|reset\|control\|theme <dark\|light>\|wallpaper <aurora\|sunset\|ocean>\|focus <win>]` |
| **Diagnostics** | `bench`, `selftest` (8-check suite: frames, paging, heap, RAMFS, PIT, FAT32, Ring 3 isolation, e1000 ICMP ping) |

---

## 📁 Project Structure

```text
CrabOS/
├── .cargo/config.toml        # Static relocation, linker script & page-size flags
├── Cargo.toml                # Zero-dependency release-optimized manifest
├── linker.ld                 # Kernel memory layout (1 MiB load address)
├── Makefile                  # Build convenience wrapper
├── docs/                     # Verified VirtualBox 7.2 desktop screenshots
├── scripts/                  # build.sh, run.sh, run.ps1, vbox.ps1
├── user/                     # Ring 3 ELF64 assembly apps & user.ld
└── src/
    ├── arch/                 # boot, gdt, idt, interrupts, io, pic, pit
    ├── drivers/              # ata, console, e1000, keyboard, mouse, pci, rtc, serial, vga
    ├── exec/                 # ELF64 loader & int 0x80 syscall trampoline
    ├── fs/                   # ramfs, fat32, unified VFS
    ├── gui/                  # fb, font, logo (Crest Crab), desktop (5 apps + Dock)
    ├── mm/                   # multiboot, frame bitmap, 4-level paging, 16 MiB slab heap
    ├── net/                  # Ethernet II, ARP, IPv4, ICMP ping
    ├── shell/                # Interactive shell & command dispatcher
    ├── task/                 # Async Future executor & background tasks
    ├── main.rs               # Kernel entry point
    └── sync.rs               # IrqSpinLock & lock-free RingBuffer
```

---

<div align="center">

<p><strong>Built with ⚡ by Vrishin Ram K</strong></p>

<p>
  <a href="https://github.com/Vrishinram"><img src="https://img.shields.io/badge/GitHub-181717?style=for-the-badge&logo=github&logoColor=white" alt="GitHub"/></a>
  <a href="https://linkedin.com/in/vrishin-ram-k"><img src="https://img.shields.io/badge/LinkedIn-0077B5?style=for-the-badge&logo=linkedin&logoColor=white" alt="LinkedIn"/></a>
  <a href="https://portfolio-vrishinrams-projects.vercel.app"><img src="https://img.shields.io/badge/Portfolio-00D4AA?style=for-the-badge&logo=googlechrome&logoColor=black" alt="Portfolio"/></a>
</p>

<img src="https://capsule-render.vercel.app/api?type=waving&color=0:0B0F1A,50:1E1B4B,100:FF5733&height=90&section=footer" width="100%" alt="Footer Wave"/>

</div>
