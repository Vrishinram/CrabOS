pub const MULTIBOOT_MAGIC: u32 = 0x2BAD_B002;
const MAX_REGIONS: usize = 64;

#[repr(C, packed)]
struct MultibootInfo {
    flags: u32,
    mem_lower: u32,
    mem_upper: u32,
    boot_device: u32,
    cmdline: u32,
    mods_count: u32,
    mods_addr: u32,
    syms: [u32; 4],
    mmap_length: u32,
    mmap_addr: u32,
    drives_length: u32,
    drives_addr: u32,
    config_table: u32,
    boot_loader_name: u32,
    apm_table: u32,
    vbe_control_info: u32,
    vbe_mode_info: u32,
    vbe_mode: u16,
    vbe_interface_seg: u16,
    vbe_interface_off: u16,
    vbe_interface_len: u16,
    framebuffer_addr: u64,
    framebuffer_pitch: u32,
    framebuffer_width: u32,
    framebuffer_height: u32,
    framebuffer_bpp: u8,
    framebuffer_type: u8,
    color_info: [u8; 6],
}

#[repr(C, packed)]
struct MmapEntry {
    size: u32,
    addr: u64,
    len: u64,
    region_type: u32,
}

#[derive(Clone, Copy)]
pub struct FramebufferInfo {
    pub addr: u64,
    pub pitch: u32,
    pub width: u32,
    pub height: u32,
    pub bpp: u8,
    pub red_pos: u8,
    pub green_pos: u8,
    pub blue_pos: u8,
}

#[derive(Clone, Copy)]
pub struct MemoryRegion {
    pub base: u64,
    pub len: u64,
    pub region_type: u32,
}

pub struct MemoryMap {
    pub regions: [MemoryRegion; MAX_REGIONS],
    pub count: usize,
    pub protected_start: u64,
    pub protected_end: u64,
    pub total_usable_bytes: u64,
    pub framebuffer: Option<FramebufferInfo>,
}

impl MemoryMap {
    pub fn slice(&self) -> &[MemoryRegion] {
        &self.regions[..self.count]
    }
}

pub fn parse(magic: u32, mbi_addr: u32) -> MemoryMap {
    let mut map = MemoryMap {
        regions: [MemoryRegion {
            base: 0,
            len: 0,
            region_type: 0,
        }; MAX_REGIONS],
        count: 0,
        protected_start: 0,
        protected_end: 0,
        total_usable_bytes: 0,
        framebuffer: None,
    };

    if magic != MULTIBOOT_MAGIC || mbi_addr == 0 {
        // Safe fallback: assume 32 MiB starting at 1 MiB
        map.regions[0] = MemoryRegion {
            base: 0x0010_0000,
            len: 31 * 1024 * 1024,
            region_type: 1,
        };
        map.count = 1;
        map.total_usable_bytes = map.regions[0].len;
        return map;
    }

    unsafe {
        let info = &*(mbi_addr as usize as *const MultibootInfo);
        let flags = info.flags;
        let mmap_length = info.mmap_length;
        let mmap_addr = info.mmap_addr;
        let mem_upper = info.mem_upper;

        map.protected_start = mbi_addr as u64;
        map.protected_end = mbi_addr as u64 + core::mem::size_of::<MultibootInfo>() as u64;

        if (flags & (1 << 6)) != 0 && mmap_length > 0 && mmap_addr != 0 {
            let start = mmap_addr as u64;
            let end = start + mmap_length as u64;
            if start < map.protected_start {
                map.protected_start = start;
            }
            if end > map.protected_end {
                map.protected_end = end;
            }

            let mut cursor = mmap_addr as usize;
            let mmap_end = cursor + mmap_length as usize;
            while cursor + 4 <= mmap_end && map.count < MAX_REGIONS {
                let entry = &*(cursor as *const MmapEntry);
                let size = entry.size;
                let base = entry.addr;
                let len = entry.len;
                let rtype = entry.region_type;

                map.regions[map.count] = MemoryRegion {
                    base,
                    len,
                    region_type: rtype,
                };
                map.count += 1;
                if rtype == 1 {
                    map.total_usable_bytes = map.total_usable_bytes.saturating_add(len);
                }

                let step = (size as usize).saturating_add(4);
                if step < 24 {
                    break;
                }
                cursor = cursor.saturating_add(step);
            }
        } else if (flags & 1) != 0 {
            let upper_bytes = (mem_upper as u64) * 1024;
            map.regions[0] = MemoryRegion {
                base: 0x0010_0000,
                len: upper_bytes,
                region_type: 1,
            };
            map.count = 1;
            map.total_usable_bytes = upper_bytes;
        }

        // Multiboot1 framebuffer info (flag bit 12)
        if (flags & (1 << 12)) != 0 {
            let fb_addr = info.framebuffer_addr;
            let fb_pitch = info.framebuffer_pitch;
            let fb_width = info.framebuffer_width;
            let fb_height = info.framebuffer_height;
            let fb_bpp = info.framebuffer_bpp;
            let fb_type = info.framebuffer_type;
            let ci = info.color_info;

            if fb_type == 1
                && fb_addr != 0
                && (fb_bpp == 32 || fb_bpp == 24)
                && fb_width >= 640
                && fb_height >= 480
            {
                // Standard x86 32-bit VESA linear framebuffers use BGRX (16, 8, 0);
                // VirtualBox VBE/GRUB2 may report the RGB fields rotated as (0, 16, 8).
                let (red_pos, green_pos, blue_pos) = if fb_bpp == 32 && ci[0] == 0 && ci[2] == 16 && ci[4] == 8 {
                    (16, 8, 0)
                } else {
                    (ci[0], ci[2], ci[4])
                };
                map.framebuffer = Some(FramebufferInfo {
                    addr: fb_addr,
                    pitch: fb_pitch,
                    width: fb_width,
                    height: fb_height,
                    bpp: fb_bpp,
                    red_pos,
                    green_pos,
                    blue_pos,
                });
            }
        }
    }

    map
}
