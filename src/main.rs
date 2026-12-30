#![no_std]
#![no_main]

extern crate alloc;

mod arch;
mod drivers;
mod exec;
mod fs;
mod gui;
mod mm;
mod net;
mod shell;
mod sync;
mod task;

use alloc::string::String;
use core::panic::PanicInfo;

use arch::{gdt, idt, io, pic, pit};
use drivers::{ata, console, e1000, mouse, pci, rtc};
use drivers::vga::Color;
use mm::{frame, heap, multiboot};
use task::{executor, tasks};

extern "C" {
    static __kernel_start: u8;
    static __kernel_end: u8;
}

#[no_mangle]
pub extern "C" fn kernel_main(multiboot_magic: u32, multiboot_info_addr: u32) -> ! {
    console::init();
    console::set_color(Color::LightCyan, Color::Black);
    kprintln!("CrabOS v1.0.0 (x86_64 bare-metal pure-Rust OS)");
    console::set_color(Color::LightGray, Color::Black);

    let k_start = core::ptr::addr_of!(__kernel_start) as u64;
    let k_end = core::ptr::addr_of!(__kernel_end) as u64;
    let dt = rtc::read();
    kprintln!(
        "[boot] kernel range: {:#x}..{:#x} ({} KiB) | {:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
        k_start, k_end, (k_end - k_start) / 1024,
        dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second
    );

    if multiboot_magic == multiboot::MULTIBOOT_MAGIC {
        kprintln!("[boot] multiboot1 verified (mbi={:#x})", multiboot_info_addr);
    } else {
        kprintln!("[boot] warning: unexpected magic {:#x}, using fallback memory map", multiboot_magic);
    }

    let mmap = multiboot::parse(multiboot_magic, multiboot_info_addr);
    kprintln!(
        "[mm]   detected {} E820 region(s), {} MiB usable RAM",
        mmap.count,
        mmap.total_usable_bytes / (1024 * 1024)
    );

    gdt::init();
    idt::init();
    pic::init();
    pit::init(100);
    kprintln!("[arch] GDT/TSS (Ring 0+3), IDT (int 0x80), PIC, PIT (100 Hz) ready");

    frame::init(&mmap, k_end);
    let fstats = frame::stats();
    kprintln!("[mm]   frame allocator: {} free frames ({} KiB)", fstats.free_frames, fstats.usable_kib);

    if let Err(err) = heap::init() {
        panic!("heap init failed: {}", err);
    }
    kprintln!(
        "[mm]   kernel heap mapped at {:#x} ({} MiB slab + coalescing)",
        heap::HEAP_START,
        heap::HEAP_SIZE / (1024 * 1024)
    );

    fs::init();
    kprintln!("[fs]   RAMFS + /proc + Ring 3 /bin (hello, fib, sysinfo, fault_test)");

    if let Some(dinfo) = ata::init() {
        kprintln!(
            "[disk] ATA '{}' ({} MiB) detected",
            dinfo.model,
            (dinfo.sectors as u64 * 512) / (1024 * 1024)
        );
        match fs::mount_fat32() {
            Ok(finfo) => kprintln!("[disk] FAT32 '{}' mounted at /disk", finfo.label),
            Err(e) => kprintln!("[disk] FAT32 mount skipped: {}", e),
        }
    } else {
        kprintln!("[disk] no ATA hard disk attached");
    }

    let pci_devs = pci::scan();
    match e1000::init(&pci_devs) {
        Ok(m) => kprintln!(
            "[net]  Intel e1000 MAC={:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} IP=10.0.2.15",
            m[0], m[1], m[2], m[3], m[4], m[5]
        ),
        Err(e) => kprintln!("[net]  {}", e),
    }

    if let Some(fb) = mmap.framebuffer {
        mouse::init(fb.width as i32, fb.height as i32);
        match gui::init(fb) {
            Ok(()) => {
                kprintln!("CrabOS v1.0.0 (x86_64 pure-Rust OS)");
                kprintln!(
                    "[boot] {} MiB RAM | kernel {} KiB | FAT32={} | e1000={}",
                    mmap.total_usable_bytes / (1024 * 1024),
                    (k_end - k_start) / 1024,
                    if fs::fat32::is_mounted() { "/disk" } else { "off" },
                    if e1000::is_present() { "10.0.2.15" } else { "off" }
                );
                kprintln!(
                    "[gui]  desktop {}x{}x{} pitch={} rgb=({},{},{}) mapped @ {:#x}",
                    fb.width, fb.height, fb.bpp, fb.pitch,
                    fb.red_pos, fb.green_pos, fb.blue_pos,
                    gui::fb::FB_VIRT_START
                );
                kprintln!("[exec] Ring 3 ELF64 ready | try: exec /bin/hello | ping 10.0.2.2");
            }
            Err(err) => {
                kprintln!("[gui]  fallback to text mode: {}", err);
            }
        }
    } else {
        kprintln!("[gui]  no linear framebuffer; running text mode");
    }

    io::sti();
    kprintln!("[sched] interrupts enabled, starting cooperative async executor");

    executor::spawn(String::from("heartbeat"), true, tasks::heartbeat_task());
    if e1000::is_present() {
        executor::spawn(String::from("net"), true, net::net_task());
    }
    if gui::is_active() {
        executor::spawn(String::from("gui"), true, gui::gui_task());
    }
    executor::spawn(String::from("shell"), true, shell::shell_task());
    executor::run();
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    io::cli();
    console::emergency_println(format_args!("\n!!! KERNEL PANIC !!!"));
    if let Some(loc) = info.location() {
        console::emergency_println(format_args!(
            "location: {}:{}:{}",
            loc.file(), loc.line(), loc.column()
        ));
    }
    console::emergency_println(format_args!("message:  {}", info.message()));
    loop {
        io::hlt();
    }
}
