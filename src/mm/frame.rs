use super::multiboot::MemoryMap;
use crate::sync::IrqSpinLock;

pub const PAGE_SIZE: u64 = 4096;
/// Supports up to 256 MiB of physical RAM in an 8 KiB static bitmap.
pub const MAX_FRAMES: usize = 65_536;
const BITMAP_WORDS: usize = MAX_FRAMES / 64;

#[derive(Clone, Copy)]
pub struct FrameStats {
    pub total_frames: usize,
    pub used_frames: usize,
    pub free_frames: usize,
    pub usable_kib: u64,
}

struct FrameAllocator {
    bitmap: [u64; BITMAP_WORDS], // 0 = free, 1 = used
    total_frames: usize,
    free_frames: usize,
    next_hint: usize,
}

impl FrameAllocator {
    const fn new() -> Self {
        Self {
            bitmap: [u64::MAX; BITMAP_WORDS],
            total_frames: 0,
            free_frames: 0,
            next_hint: 0,
        }
    }

    #[inline]
    fn is_used(&self, frame: usize) -> bool {
        (self.bitmap[frame / 64] & (1u64 << (frame % 64))) != 0
    }

    #[inline]
    fn mark_used(&mut self, frame: usize) {
        if frame < MAX_FRAMES && !self.is_used(frame) {
            self.bitmap[frame / 64] |= 1u64 << (frame % 64);
            self.free_frames = self.free_frames.saturating_sub(1);
        }
    }

    #[inline]
    fn mark_free(&mut self, frame: usize) {
        if frame < MAX_FRAMES && self.is_used(frame) {
            self.bitmap[frame / 64] &= !(1u64 << (frame % 64));
            self.free_frames += 1;
        }
    }

    fn alloc(&mut self) -> Option<u64> {
        if self.free_frames == 0 {
            return None;
        }
        let start_word = self.next_hint / 64;
        for offset in 0..BITMAP_WORDS {
            let word_idx = (start_word + offset) % BITMAP_WORDS;
            let word = self.bitmap[word_idx];
            if word != u64::MAX {
                let bit = (!word).trailing_zeros() as usize;
                let frame = word_idx * 64 + bit;
                self.bitmap[word_idx] |= 1u64 << bit;
                self.free_frames -= 1;
                self.next_hint = (frame + 1) % MAX_FRAMES;
                return Some((frame as u64) * PAGE_SIZE);
            }
        }
        None
    }

    fn dealloc(&mut self, phys: u64) {
        let frame = (phys / PAGE_SIZE) as usize;
        if frame < MAX_FRAMES && self.is_used(frame) {
            self.mark_free(frame);
            if frame < self.next_hint {
                self.next_hint = frame;
            }
        }
    }
}

static ALLOCATOR: IrqSpinLock<FrameAllocator> = IrqSpinLock::new(FrameAllocator::new());

#[inline]
pub const fn align_up(addr: u64, align: u64) -> u64 {
    (addr + align - 1) & !(align - 1)
}

#[inline]
pub const fn align_down(addr: u64, align: u64) -> u64 {
    addr & !(align - 1)
}

pub fn init(mmap: &MemoryMap, kernel_end: u64) {
    let mut alloc = ALLOCATOR.lock();
    let min_usable = align_up(kernel_end.max(0x0010_0000), PAGE_SIZE);
    let max_addr = (MAX_FRAMES as u64) * PAGE_SIZE;

    let prot_start = align_down(mmap.protected_start, PAGE_SIZE);
    let prot_end = align_up(mmap.protected_end, PAGE_SIZE);

    for region in mmap.slice() {
        if region.region_type != 1 || region.len == 0 {
            continue;
        }
        let start = align_up(region.base, PAGE_SIZE).max(min_usable);
        let end = align_down(region.base.saturating_add(region.len), PAGE_SIZE).min(max_addr);
        if end <= start {
            continue;
        }

        let mut addr = start;
        while addr < end {
            let in_mbi = prot_end > prot_start && addr >= prot_start && addr < prot_end;
            if !in_mbi {
                let frame = (addr / PAGE_SIZE) as usize;
                alloc.mark_free(frame);
            }
            addr += PAGE_SIZE;
        }
    }

    // Track total managed usable frames above kernel_end
    alloc.total_frames = alloc.free_frames;
    alloc.next_hint = (min_usable / PAGE_SIZE) as usize;

    // Ensure frame 0 is always marked used
    alloc.mark_used(0);
}

pub fn alloc_frame() -> Option<u64> {
    ALLOCATOR.lock().alloc()
}

pub fn alloc_zeroed_frame() -> Option<u64> {
    let phys = alloc_frame()?;
    unsafe {
        core::ptr::write_bytes(phys as usize as *mut u8, 0, PAGE_SIZE as usize);
    }
    Some(phys)
}

pub fn dealloc_frame(phys: u64) {
    ALLOCATOR.lock().dealloc(phys);
}

pub fn stats() -> FrameStats {
    let alloc = ALLOCATOR.lock();
    let used = alloc.total_frames.saturating_sub(alloc.free_frames);
    FrameStats {
        total_frames: alloc.total_frames,
        used_frames: used,
        free_frames: alloc.free_frames,
        usable_kib: (alloc.total_frames as u64) * (PAGE_SIZE / 1024),
    }
}
