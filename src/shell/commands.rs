use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::arch::{io, pit};
use crate::drivers::{ata, console, e1000, pci, rtc};
use crate::exec;
use crate::fs::{self, fat32};
use crate::mm::{frame, heap, paging};
use crate::net;
use crate::task::{executor, tasks};
use crate::kprintln;

extern "C" {
    static __kernel_start: u8;
    static __text_start: u8;
    static __text_end: u8;
    static __rodata_start: u8;
    static __rodata_end: u8;
    static __data_start: u8;
    static __data_end: u8;
    static __bss_start: u8;
    static __bss_end: u8;
    static __kernel_end: u8;
}

pub fn execute(line: &str, cwd: &mut String) {
    let mut parts = line.split_whitespace();
    let Some(cmd) = parts.next() else {
        return;
    };
    let rest = line[cmd.len()..].trim_start();
    let args: Vec<&str> = parts.collect();

    match cmd {
        "help" => cmd_help(),
        "uname" => kprintln!("CrabOS 1.0.0 x86_64 | pure no_std+alloc Rust | FAT32 | Ring 3 | e1000 | iOS GUI"),
        "date" => cmd_date(),
        "uptime" => cmd_uptime(),
        "cpuinfo" => cmd_cpuinfo(),
        "mem" => cmd_mem(),
        "vmem" => cmd_vmem(&args),
        "disk" => cmd_disk(),
        "lspci" => cmd_lspci(),
        "ifconfig" => cmd_ifconfig(),
        "arp" => cmd_arp(),
        "ping" => cmd_ping(&args),
        "exec" => cmd_exec(&args, cwd),
        "ps" => cmd_ps(),
        "spawn" => cmd_spawn(&args),
        "kill" => cmd_kill(&args),
        "ls" => cmd_ls(&args, cwd),
        "cd" => cmd_cd(&args, cwd),
        "pwd" => kprintln!("{}", cwd),
        "cat" => cmd_cat(&args, cwd),
        "write" => cmd_write(rest, cwd),
        "touch" => cmd_touch(&args, cwd),
        "mkdir" => cmd_mkdir(&args, cwd),
        "rm" => cmd_rm(&args, cwd),
        "tree" => cmd_tree(&args, cwd),
        "gui" => cmd_gui(&args),
        "bench" => cmd_bench(),
        "selftest" => cmd_selftest(),
        "clear" => console::clear_screen(),
        "reboot" => {
            kprintln!("Rebooting...");
            io::reboot();
        }
        "halt" => {
            kprintln!("Halting CrabOS. Goodbye!");
            io::qemu_shutdown();
        }
        _ => kprintln!("Unknown command '{}'. Type 'help' for available commands.", cmd),
    }
}

fn cmd_help() {
    kprintln!(
        "Commands:\n\
         \x20 help                 Show this command list\n\
         \x20 uname / date         OS version and real CMOS RTC clock\n\
         \x20 uptime / cpuinfo     Uptime, ticks, CPUID vendor/model/RDTSC\n\
         \x20 mem / vmem <hex>     Memory stats & 4-level page table walker\n\
         \x20 disk                 ATA PIO disk & FAT32 /disk volume info\n\
         \x20 exec <path>          Run isolated Ring 3 ELF64 binary (e.g. /bin/hello)\n\
         \x20 lspci / ifconfig     PCI devices & Intel e1000 NIC status\n\
         \x20 arp / ping <ip> [n]  ARP cache & ICMP Echo ping (e.g. ping 10.0.2.2)\n\
         \x20 ps / spawn / kill    Cooperative async task manager\n\
         \x20 ls/cd/pwd/tree       Unified VFS (RAMFS + /proc + /bin + FAT32 /disk)\n\
         \x20 cat/write/touch/mkdir/rm   Read, write & manage files/dirs\n\
         \x20 gui [cmd]            notes|calc|about|clean|reset|theme|wallpaper|focus\n\
         \x20 bench / selftest     Micro-benchmarks & 8-check subsystem verification\n\
         \x20 clear / reboot / halt"
    );
}

fn cmd_date() {
    let dt = rtc::read();
    kprintln!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
        dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second
    );
}

fn cmd_uptime() {
    let ms = pit::uptime_ms();
    let (polls, idle) = executor::cpu_stats();
    kprintln!(
        "up {}.{:03} s ({} ticks @ {} Hz) | polls={} idle_hlt={} heartbeats={} execs={}",
        ms / 1000,
        ms % 1000,
        pit::ticks(),
        pit::hz(),
        polls,
        idle,
        tasks::heartbeat_count(),
        exec::exec_count()
    );
}

fn cmd_cpuinfo() {
    let vendor_bytes = io::cpuid_vendor();
    let vendor = core::str::from_utf8(&vendor_bytes).unwrap_or("Unknown");
    let (brand_buf, brand_len) = io::cpuid_brand();
    let brand = core::str::from_utf8(&brand_buf[..brand_len]).unwrap_or("x86_64");
    kprintln!("Vendor: {}", vendor);
    kprintln!("Model:  {}", brand);
    kprintln!("RDTSC:  {}", io::rdtsc());
}

fn cmd_mem() {
    let k_start = core::ptr::addr_of!(__kernel_start) as usize;
    let k_end = core::ptr::addr_of!(__kernel_end) as usize;
    let text_sz = core::ptr::addr_of!(__text_end) as usize - core::ptr::addr_of!(__text_start) as usize;
    let rodata_sz = core::ptr::addr_of!(__rodata_end) as usize - core::ptr::addr_of!(__rodata_start) as usize;
    let data_sz = core::ptr::addr_of!(__data_end) as usize - core::ptr::addr_of!(__data_start) as usize;
    let bss_sz = core::ptr::addr_of!(__bss_end) as usize - core::ptr::addr_of!(__bss_start) as usize;

    let f = frame::stats();
    let h = heap::stats();

    kprintln!("Kernel Image ({:#x}..{:#x}): {} KiB total", k_start, k_end, (k_end - k_start) / 1024);
    kprintln!("  .text={} B  .rodata={} B  .data={} B  .bss={} B", text_sz, rodata_sz, data_sz, bss_sz);
    kprintln!(
        "Physical Frames (4 KiB): {} total ({} KiB), {} used, {} free",
        f.total_frames, f.usable_kib, f.used_frames, f.free_frames
    );
    kprintln!(
        "Kernel Heap ({:#x}): {} KiB total, {} B used, {} free blocks",
        heap::HEAP_START,
        h.total_bytes / 1024,
        h.used_bytes,
        h.free_blocks
    );
    kprintln!(
        "  allocs={} frees={} slab_hits={} fallback_hits={}",
        h.alloc_count, h.free_count, h.slab_hits, h.fallback_hits
    );
}

fn parse_hex_u64(s: &str) -> Option<u64> {
    let stripped = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    u64::from_str_radix(stripped, 16).ok()
}

fn cmd_vmem(args: &[&str]) {
    let Some(raw) = args.first() else {
        kprintln!("Usage: vmem <hex_addr>");
        return;
    };
    let Some(virt) = parse_hex_u64(raw) else {
        kprintln!("Invalid hex address: {}", raw);
        return;
    };
    match paging::translate(virt) {
        Some((phys, flags)) => {
            kprintln!(
                "vmem {:#018x} -> phys {:#018x} [P={} W={} U={} PS={} NX={}]",
                virt,
                phys,
                (flags & paging::PRESENT != 0) as u8,
                (flags & paging::WRITABLE != 0) as u8,
                (flags & paging::USER != 0) as u8,
                (flags & paging::HUGE != 0) as u8,
                (flags & paging::NO_EXECUTE != 0) as u8,
            );
        }
        None => kprintln!("vmem {:#018x} -> UNMAPPED", virt),
    }
}

fn cmd_disk() {
    match ata::info() {
        Some(d) => {
            kprintln!(
                "ATA Disk: '{}' | {} sectors ({} MiB) | base={:#x} slave={}",
                d.model,
                d.sectors,
                (d.sectors as u64 * 512) / (1024 * 1024),
                d.base,
                d.slave
            );
            if let Some(f) = fat32::volume_info() {
                kprintln!(
                    "FAT32 /disk: label='{}' spc={} clusters={} root_cluster={}",
                    f.label, f.sectors_per_cluster, f.total_clusters, f.root_cluster
                );
            } else {
                kprintln!("FAT32: not mounted");
            }
        }
        None => kprintln!("No ATA hard disk detected"),
    }
}

fn cmd_lspci() {
    let devs = pci::scan();
    if devs.is_empty() {
        kprintln!("No PCI devices found");
        return;
    }
    for d in devs {
        kprintln!(
            "{:02x}:{:02x}.{}  {:04x}:{:04x}  {}  BAR0={:#x}",
            d.bus,
            d.dev,
            d.func,
            d.vendor_id,
            d.device_id,
            pci::class_name(d.class, d.subclass),
            d.bar0
        );
    }
}

fn cmd_ifconfig() {
    match e1000::mac() {
        Some(m) => {
            let (rx, tx) = e1000::stats();
            kprintln!("e1000: UP  MAC={:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", m[0], m[1], m[2], m[3], m[4], m[5]);
            kprintln!(
                "  inet {}.{}.{}.{}  netmask {}.{}.{}.{}  gw {}.{}.{}.{}",
                net::LOCAL_IP[0], net::LOCAL_IP[1], net::LOCAL_IP[2], net::LOCAL_IP[3],
                net::SUBNET_MASK[0], net::SUBNET_MASK[1], net::SUBNET_MASK[2], net::SUBNET_MASK[3],
                net::GATEWAY_IP[0], net::GATEWAY_IP[1], net::GATEWAY_IP[2], net::GATEWAY_IP[3]
            );
            kprintln!("  RX packets: {}  TX packets: {}", rx, tx);
        }
        None => kprintln!("e1000: not detected"),
    }
}

fn cmd_arp() {
    let table = net::arp_table();
    if table.is_empty() {
        kprintln!("(ARP cache empty)");
        return;
    }
    for (ip, m) in table {
        kprintln!(
            "{}.{}.{}.{}  ->  {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            ip[0], ip[1], ip[2], ip[3], m[0], m[1], m[2], m[3], m[4], m[5]
        );
    }
}

fn cmd_ping(args: &[&str]) {
    let target = args.first().copied().unwrap_or("10.0.2.2");
    let count = args.get(1).and_then(|s| s.parse::<u16>().ok()).unwrap_or(2).clamp(1, 8);
    let Some(ip) = net::parse_ipv4(target) else {
        kprintln!("Usage: ping <a.b.c.d> [count]");
        return;
    };
    kprintln!("PING {}.{}.{}.{} ({} packets):", ip[0], ip[1], ip[2], ip[3], count);
    match net::ping(ip, count, false) {
        Ok((sent, recv)) => kprintln!("--- {} transmitted, {} received ---", sent, recv),
        Err(e) => kprintln!("ping failed: {}", e),
    }
}

fn cmd_exec(args: &[&str], cwd: &str) {
    let Some(&path) = args.first() else {
        kprintln!("Usage: exec <elf_path> (e.g. exec /bin/hello)");
        return;
    };
    let abs = fs::canonicalize(cwd, path);
    let bytes = match fs::read_file(&abs) {
        Ok(b) => b,
        Err(e) => {
            kprintln!("exec: {}: {}", abs, e);
            return;
        }
    };
    match exec::run_elf(&bytes) {
        Ok(code) => kprintln!("[exec] {} exited with code {}", abs, code),
        Err(e) => kprintln!("exec: failed: {}", e),
    }
}

fn cmd_ps() {
    kprintln!("ID   STATE     POLLS   NAME");
    for t in executor::list_tasks() {
        let tag = if t.protected { "*" } else { "" };
        kprintln!("{:<4} {:<9} {:<7} {}{}", t.id, t.state.as_str(), t.polls, t.name, tag);
    }
}

fn cmd_spawn(args: &[&str]) {
    let Some(&name) = args.first() else {
        kprintln!("Usage: spawn <name> [interval_ms]");
        return;
    };
    let interval = args.get(1).and_then(|s| s.parse::<u64>().ok()).unwrap_or(500);
    let id = tasks::spawn_worker(String::from(name), interval);
    kprintln!("Spawned worker '{}' (id={}, interval={} ms)", name, id, interval);
}

fn cmd_kill(args: &[&str]) {
    let Some(id) = args.first().and_then(|s| s.parse::<u64>().ok()) else {
        kprintln!("Usage: kill <id>");
        return;
    };
    match executor::kill(id) {
        Ok(()) => kprintln!("Terminated task {}", id),
        Err(e) => kprintln!("kill failed: {}", e),
    }
}

fn cmd_ls(args: &[&str], cwd: &str) {
    let target = fs::canonicalize(cwd, args.first().copied().unwrap_or("."));
    match fs::list(&target) {
        Ok(entries) => {
            if entries.is_empty() {
                kprintln!("(empty)");
                return;
            }
            for e in entries {
                if e.is_dir {
                    kprintln!("{}/", e.name);
                } else {
                    kprintln!("{:<20} {} B", e.name, e.size);
                }
            }
        }
        Err(e) => kprintln!("ls: {}", e),
    }
}

fn cmd_cd(args: &[&str], cwd: &mut String) {
    let target = fs::canonicalize(cwd, args.first().copied().unwrap_or("/"));
    if fs::is_dir(&target) {
        *cwd = target;
    } else if fs::exists(&target) {
        kprintln!("cd: not a directory: {}", target);
    } else {
        kprintln!("cd: no such directory: {}", target);
    }
}

fn cmd_cat(args: &[&str], cwd: &str) {
    let Some(&path) = args.first() else {
        kprintln!("Usage: cat <file>");
        return;
    };
    let abs = fs::canonicalize(cwd, path);
    match fs::read_file(&abs) {
        Ok(bytes) => {
            let text = core::str::from_utf8(&bytes).unwrap_or("<binary data>");
            if text.ends_with('\n') {
                crate::kprint!("{}", text);
            } else {
                kprintln!("{}", text);
            }
        }
        Err(e) => kprintln!("cat: {}", e),
    }
}

fn cmd_write(rest: &str, cwd: &str) {
    let Some((file, text)) = rest.split_once(' ') else {
        kprintln!("Usage: write <file> <text...>");
        return;
    };
    let abs = fs::canonicalize(cwd, file);
    let data = text.trim_start();
    match fs::write_file(&abs, data.as_bytes()) {
        Ok(()) => {
            crate::gui::refresh_files();
            kprintln!("Wrote {} bytes to {}", data.len(), abs);
        }
        Err(e) => kprintln!("write: {}", e),
    }
}

fn cmd_touch(args: &[&str], cwd: &str) {
    let Some(&path) = args.first() else {
        kprintln!("Usage: touch <file>");
        return;
    };
    let abs = fs::canonicalize(cwd, path);
    if fs::exists(&abs) {
        return;
    }
    if let Err(e) = fs::write_file(&abs, b"") {
        kprintln!("touch: {}", e);
    }
}

fn cmd_mkdir(args: &[&str], cwd: &str) {
    let Some(&path) = args.first() else {
        kprintln!("Usage: mkdir <dir>");
        return;
    };
    let abs = fs::canonicalize(cwd, path);
    if let Err(e) = fs::mkdir(&abs) {
        kprintln!("mkdir: {}", e);
    }
}

fn cmd_rm(args: &[&str], cwd: &str) {
    let Some(&path) = args.first() else {
        kprintln!("Usage: rm <path>");
        return;
    };
    let abs = fs::canonicalize(cwd, path);
    if let Err(e) = fs::remove(&abs) {
        kprintln!("rm: {}", e);
    }
}

fn cmd_tree(args: &[&str], cwd: &str) {
    let target = fs::canonicalize(cwd, args.first().copied().unwrap_or(cwd));
    match fs::tree_lines(&target) {
        Ok(lines) => {
            for l in lines {
                kprintln!("{}", l);
            }
        }
        Err(e) => kprintln!("tree: {}", e),
    }
}

fn cmd_gui(args: &[&str]) {
    if !crate::gui::is_active() {
        kprintln!("GUI inactive (running in VGA text + COM1 serial mode)");
        return;
    }
    match args.first().copied() {
        Some("focus") => match args.get(1).copied() {
            Some("term") | Some("terminal") => crate::gui::focus_window(0),
            Some("mon") | Some("monitor") => crate::gui::focus_window(1),
            Some("files") | Some("fs") => crate::gui::focus_window(2),
            Some("notes") => crate::gui::focus_window(3),
            Some("calc") => crate::gui::focus_window(4),
            _ => kprintln!("Usage: gui focus <term|mon|files|notes|calc>"),
        },
        Some("notes") => crate::gui::focus_window(3),
        Some("calc") => crate::gui::focus_window(4),
        Some("theme") => match args.get(1).copied() {
            Some("dark") => crate::gui::set_theme(true),
            Some("light") => crate::gui::set_theme(false),
            _ => kprintln!("Usage: gui theme <dark|light>"),
        },
        Some("wallpaper") => match args.get(1).copied() {
            Some("aurora") => crate::gui::set_wallpaper(crate::gui::fb::WallpaperStyle::Aurora),
            Some("sunset") => crate::gui::set_wallpaper(crate::gui::fb::WallpaperStyle::Sunset),
            Some("ocean") => crate::gui::set_wallpaper(crate::gui::fb::WallpaperStyle::Ocean),
            _ => kprintln!("Usage: gui wallpaper <aurora|sunset|ocean>"),
        },
        Some("reset") => crate::gui::reset_layout(),
        Some("control") => crate::gui::toggle_control_center(),
        Some("about") => crate::gui::toggle_about(),
        Some("clean") | Some("desktop") => crate::gui::hide_windows(),
        _ => {
            if let Some((w, h, bpp, theme, wp)) = crate::gui::status_summary() {
                kprintln!(
                    "GUI: {}x{}x{} | theme={} wall={} | F1=Term F2=Mon F3=Files F4=Ctrl",
                    w, h, bpp, theme, wp
                );
            }
        }
    }
}

fn cmd_bench() {
    let t0 = io::rdtsc();
    let ms0 = pit::uptime_ms();
    let mut sum = 0u64;
    for i in 0..10_000u64 {
        let b = Box::new(i.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        sum = sum.wrapping_add(*b);
        drop(b);
    }
    let dt_slab = io::rdtsc().wrapping_sub(t0);
    let dms_slab = pit::uptime_ms().saturating_sub(ms0);

    let mut data: Vec<u32> = Vec::with_capacity(2048);
    let mut seed = 0x1234_5678u32;
    for _ in 0..2048 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        data.push(seed);
    }
    let t1 = io::rdtsc();
    data.sort_unstable();
    let dt_sort = io::rdtsc().wrapping_sub(t1);

    let buf = vec![0x5Au8; 65536];
    let t2 = io::rdtsc();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in &buf {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let dt_hash = io::rdtsc().wrapping_sub(t2);

    kprintln!("Benchmarks:");
    kprintln!("  slab 10k alloc/free : {} cycles ({} ms) [sink={:#x}]", dt_slab, dms_slab, sum);
    kprintln!("  sort 2048 u32       : {} cycles [min={} max={}]", dt_sort, data[0], data[2047]);
    kprintln!("  fnv1a 64 KiB        : {} cycles [hash={:#018x}]", dt_hash, hash);
}

fn cmd_selftest() {
    let mut all_ok = true;

    // 1. Physical frame allocator round-trip
    let f_before = frame::stats().free_frames;
    let frame_ok = match frame::alloc_frame() {
        Some(phys) => {
            let mid = frame::stats().free_frames;
            frame::dealloc_frame(phys);
            let after = frame::stats().free_frames;
            phys != 0 && (phys & 0xFFF) == 0 && mid + 1 == f_before && after == f_before
        }
        None => false,
    };
    kprintln!("[{}] Physical frame alloc/dealloc round-trip", if frame_ok { "PASS" } else { "FAIL" });
    all_ok &= frame_ok;

    // 2. Dynamic 4-level paging map / write / translate / read / unmap
    let test_virt = 0x5000_0000u64;
    let test_pat = 0xCAFE_BABE_DEAD_BEEFu64;
    let page_ok = match frame::alloc_zeroed_frame() {
        Some(phys) => {
            let mut ok = paging::map_page(test_virt, phys, paging::PRESENT | paging::WRITABLE | paging::NO_EXECUTE).is_ok();
            if ok {
                unsafe {
                    (test_virt as *mut u64).write_volatile(test_pat);
                    ok &= (test_virt as *const u64).read_volatile() == test_pat;
                }
                ok &= matches!(paging::translate(test_virt), Some((p, _)) if p == phys);
                ok &= matches!(paging::unmap_page(test_virt), Ok(p) if p == phys);
                ok &= paging::translate(test_virt).is_none();
            }
            frame::dealloc_frame(phys);
            ok
        }
        None => false,
    };
    kprintln!("[{}] Paging map/write/translate/unmap at {:#x}", if page_ok { "PASS" } else { "FAIL" }, test_virt);
    all_ok &= page_ok;

    // 3. Heap slab + large coalescing allocation leak check
    let h_before = heap::stats().used_bytes;
    let heap_ok = {
        let b16 = vec![1u8; 16];
        let b32 = vec![2u8; 32];
        let b64 = vec![3u8; 64];
        let b128 = vec![4u8; 128];
        let b256 = vec![5u8; 256];
        let b512 = vec![6u8; 512];
        let b1k = vec![7u8; 1024];
        let b2k = vec![8u8; 2048];
        let b16k = vec![9u8; 16384];
        let contents_ok = b16[15] == 1 && b32[31] == 2 && b64[63] == 3 && b128[127] == 4
            && b256[255] == 5 && b512[511] == 6 && b1k[1023] == 7 && b2k[2047] == 8 && b16k[16383] == 9;
        drop((b16, b32, b64, b128, b256, b512, b1k, b2k, b16k));
        contents_ok && heap::stats().used_bytes == h_before
    };
    kprintln!("[{}] Heap slab (16..2048B) + coalescing (16KiB) zero-leak check", if heap_ok { "PASS" } else { "FAIL" });
    all_ok &= heap_ok;

    // 4. RAMFS mkdir / write / read / verify / remove
    let fs_ok = (|| -> bool {
        let _ = fs::remove("/tmp/__st/data.txt");
        let _ = fs::remove("/tmp/__st");
        if fs::mkdir("/tmp/__st").is_err() { return false; }
        let payload = b"crabos-ramfs-selftest-ok";
        if fs::write_file("/tmp/__st/data.txt", payload).is_err() { return false; }
        let read_ok = fs::read_file("/tmp/__st/data.txt").map(|d| d.as_slice() == payload).unwrap_or(false);
        let rm_ok = fs::remove("/tmp/__st/data.txt").is_ok() && fs::remove("/tmp/__st").is_ok();
        read_ok && rm_ok
    })();
    kprintln!("[{}] RAMFS mkdir/write/read/verify/remove", if fs_ok { "PASS" } else { "FAIL" });
    all_ok &= fs_ok;

    // 5. PIT timer tick advancement
    let t_start = pit::ticks();
    let mut spins = 0u64;
    while pit::ticks() == t_start && spins < 50_000_000 {
        spins += 1;
        core::hint::spin_loop();
    }
    let pit_ok = pit::ticks() > t_start;
    kprintln!("[{}] PIT timer tick advancement ({} -> {})", if pit_ok { "PASS" } else { "FAIL" }, t_start, pit::ticks());
    all_ok &= pit_ok;

    // 6. FAT32 Disk persistence CRUD
    if fat32::is_mounted() {
        let fat_ok = (|| -> bool {
            let _ = fs::remove("/disk/sttest.txt");
            let payload = b"crabos-fat32-selftest-ok";
            if fs::write_file("/disk/sttest.txt", payload).is_err() { return false; }
            let read_ok = fs::read_file("/disk/sttest.txt").map(|d| d.as_slice() == payload).unwrap_or(false);
            let rm_ok = fs::remove("/disk/sttest.txt").is_ok();
            read_ok && rm_ok
        })();
        kprintln!("[{}] FAT32 /disk write/read/verify/remove", if fat_ok { "PASS" } else { "FAIL" });
        all_ok &= fat_ok;
    } else {
        kprintln!("[SKIP] FAT32 /disk (no ATA disk attached)");
    }

    // 7. Ring 3 User Space ELF64 + Hardware Memory Isolation (#PF trap)
    let r3_ok = (|| -> bool {
        let Ok(hello) = fs::read_file("/bin/hello") else { return false; };
        let Ok(fib) = fs::read_file("/bin/fib") else { return false; };
        let Ok(ft) = fs::read_file("/bin/fault_test") else { return false; };
        let c1 = exec::run_elf(&hello);
        let c2 = exec::run_elf(&fib);
        let c3 = exec::run_elf(&ft);
        matches!(c1, Ok(0)) && matches!(c2, Ok(0)) && matches!(c3, Ok(142))
    })();
    kprintln!("[{}] Ring 3 ELF64 exec + CPL=3 isolation (#PF caught)", if r3_ok { "PASS" } else { "FAIL" });
    all_ok &= r3_ok;

    // 8. Intel e1000 NIC & live ICMP ping 10.0.2.2
    if e1000::is_present() {
        let net_ok = matches!(net::ping(net::GATEWAY_IP, 1, true), Ok((1, 1)));
        kprintln!("[{}] Intel e1000 ARP + ICMP ping 10.0.2.2", if net_ok { "PASS" } else { "FAIL" });
        all_ok &= net_ok;
    } else {
        kprintln!("[SKIP] Intel e1000 ICMP ping (no NIC attached)");
    }

    if all_ok {
        kprintln!("SELFTEST: ALL PASSED");
    } else {
        kprintln!("SELFTEST: FAILED");
    }
}
