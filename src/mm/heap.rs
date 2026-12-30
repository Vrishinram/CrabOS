use core::alloc::{GlobalAlloc, Layout};
use core::ptr::{self, NonNull};

use super::frame::{self, PAGE_SIZE};
use super::paging::{self, NO_EXECUTE, PRESENT, WRITABLE};
use crate::sync::IrqSpinLock;

/// Mapped at 1 GiB (fresh PDPT slot `p3_table[1]`, no conflict with 0..1 GiB huge pages).
pub const HEAP_START: u64 = 0x4000_0000;
pub const HEAP_SIZE: usize = 16 * 1024 * 1024; // 16 MiB

const SLAB_CLASSES: [usize; 8] = [16, 32, 64, 128, 256, 512, 1024, 2048];
const MIN_BLOCK: usize = 16;

#[derive(Clone, Copy)]
pub struct HeapStats {
    pub total_bytes: usize,
    pub used_bytes: usize,
    pub alloc_count: u64,
    pub free_count: u64,
    pub slab_hits: u64,
    pub fallback_hits: u64,
    pub free_blocks: usize,
}

#[repr(C)]
struct FreeNode {
    size: usize,
    next: *mut FreeNode,
}

#[repr(C)]
struct SlabNode {
    next: *mut SlabNode,
}

struct HybridHeap {
    slabs: [*mut SlabNode; SLAB_CLASSES.len()],
    free_head: *mut FreeNode,
    total_bytes: usize,
    used_bytes: usize,
    alloc_count: u64,
    free_count: u64,
    slab_hits: u64,
    fallback_hits: u64,
    initialized: bool,
}

unsafe impl Send for HybridHeap {}

impl HybridHeap {
    const fn new() -> Self {
        Self {
            slabs: [ptr::null_mut(); SLAB_CLASSES.len()],
            free_head: ptr::null_mut(),
            total_bytes: 0,
            used_bytes: 0,
            alloc_count: 0,
            free_count: 0,
            slab_hits: 0,
            fallback_hits: 0,
            initialized: false,
        }
    }

    unsafe fn init(&mut self, start: usize, size: usize) {
        debug_assert!(start % MIN_BLOCK == 0 && size % MIN_BLOCK == 0);
        let head = start as *mut FreeNode;
        (*head).size = size;
        (*head).next = ptr::null_mut();
        self.free_head = head;
        self.total_bytes = size;
        self.used_bytes = 0;
        self.initialized = true;
    }

    #[inline]
    fn slab_index(layout: Layout) -> Option<usize> {
        let req = layout.size().max(layout.align());
        SLAB_CLASSES.iter().position(|&c| c >= req)
    }

    #[inline]
    fn align_up(val: usize, align: usize) -> usize {
        (val + align - 1) & !(align - 1)
    }

    unsafe fn alloc_from_freelist(&mut self, size: usize, align: usize) -> *mut u8 {
        let alloc_size = Self::align_up(size.max(MIN_BLOCK), MIN_BLOCK);
        let alloc_align = align.max(MIN_BLOCK);

        let mut prev: *mut FreeNode = ptr::null_mut();
        let mut curr = self.free_head;

        while !curr.is_null() {
            let block_start = curr as usize;
            let block_size = (*curr).size;
            let block_end = block_start + block_size;
            let aligned_start = Self::align_up(block_start, alloc_align);

            if let Some(alloc_end) = aligned_start.checked_add(alloc_size) {
                if alloc_end <= block_end {
                    let front_pad = aligned_start - block_start;
                    let back_pad = block_end - alloc_end;
                    let next = (*curr).next;

                    // Create trailing free node if there is leftover space
                    let after_alloc = if back_pad >= MIN_BLOCK {
                        let tail = alloc_end as *mut FreeNode;
                        (*tail).size = back_pad;
                        (*tail).next = next;
                        tail
                    } else {
                        next
                    };

                    if front_pad >= MIN_BLOCK {
                        (*curr).size = front_pad;
                        (*curr).next = after_alloc;
                    } else if !prev.is_null() {
                        (*prev).next = after_alloc;
                    } else {
                        self.free_head = after_alloc;
                    }

                    return aligned_start as *mut u8;
                }
            }

            prev = curr;
            curr = (*curr).next;
        }

        ptr::null_mut()
    }

    unsafe fn dealloc_to_freelist(&mut self, ptr: *mut u8, size: usize) {
        let block_start = ptr as usize;
        let block_size = Self::align_up(size.max(MIN_BLOCK), MIN_BLOCK);
        let block_end = block_start + block_size;

        let mut prev: *mut FreeNode = ptr::null_mut();
        let mut curr = self.free_head;

        while !curr.is_null() && (curr as usize) < block_start {
            prev = curr;
            curr = (*curr).next;
        }

        let node = block_start as *mut FreeNode;
        (*node).size = block_size;
        (*node).next = curr;

        // Coalesce with next block
        if !curr.is_null() && block_end == curr as usize {
            (*node).size += (*curr).size;
            (*node).next = (*curr).next;
        }

        // Coalesce with previous block
        if !prev.is_null() {
            let prev_end = (prev as usize) + (*prev).size;
            if prev_end == block_start {
                (*prev).size += (*node).size;
                (*prev).next = (*node).next;
            } else {
                (*prev).next = node;
            }
        } else {
            self.free_head = node;
        }
    }

    unsafe fn refill_slab(&mut self, idx: usize) -> bool {
        let class_size = SLAB_CLASSES[idx];
        let count = match class_size {
            16..=128 => 32,
            256..=512 => 8,
            _ => 2,
        };
        let chunk_size = class_size * count;
        let chunk = self.alloc_from_freelist(chunk_size, class_size);
        if chunk.is_null() {
            // Try a single slot if memory is fragmented
            let single = self.alloc_from_freelist(class_size, class_size);
            if single.is_null() {
                return false;
            }
            let node = single as *mut SlabNode;
            (*node).next = self.slabs[idx];
            self.slabs[idx] = node;
            return true;
        }

        for i in (0..count).rev() {
            let node = chunk.add(i * class_size) as *mut SlabNode;
            (*node).next = self.slabs[idx];
            self.slabs[idx] = node;
        }
        true
    }

    unsafe fn alloc(&mut self, layout: Layout) -> *mut u8 {
        if !self.initialized || layout.size() == 0 {
            return ptr::null_mut();
        }

        if let Some(idx) = Self::slab_index(layout) {
            if self.slabs[idx].is_null() && !self.refill_slab(idx) {
                return ptr::null_mut();
            }
            let node = self.slabs[idx];
            self.slabs[idx] = (*node).next;
            self.used_bytes += SLAB_CLASSES[idx];
            self.alloc_count += 1;
            self.slab_hits += 1;
            return node as *mut u8;
        }

        let size = Self::align_up(layout.size().max(MIN_BLOCK), MIN_BLOCK);
        let ptr = self.alloc_from_freelist(size, layout.align());
        if !ptr.is_null() {
            self.used_bytes += size;
            self.alloc_count += 1;
            self.fallback_hits += 1;
        }
        ptr
    }

    unsafe fn dealloc(&mut self, ptr: *mut u8, layout: Layout) {
        if ptr.is_null() || !self.initialized || layout.size() == 0 {
            return;
        }

        if let Some(idx) = Self::slab_index(layout) {
            let node = ptr as *mut SlabNode;
            (*node).next = self.slabs[idx];
            self.slabs[idx] = node;
            self.used_bytes = self.used_bytes.saturating_sub(SLAB_CLASSES[idx]);
            self.free_count += 1;
            return;
        }

        let size = Self::align_up(layout.size().max(MIN_BLOCK), MIN_BLOCK);
        self.dealloc_to_freelist(ptr, size);
        self.used_bytes = self.used_bytes.saturating_sub(size);
        self.free_count += 1;
    }

    fn count_free_blocks(&self) -> usize {
        let mut count = 0usize;
        let mut curr = self.free_head;
        while !curr.is_null() {
            count += 1;
            curr = unsafe { (*curr).next };
        }
        count
    }
}

pub struct KernelAllocator(IrqSpinLock<HybridHeap>);

unsafe impl GlobalAlloc for KernelAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.0.lock().alloc(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        self.0.lock().dealloc(ptr, layout);
    }
}

#[global_allocator]
static ALLOCATOR: KernelAllocator = KernelAllocator(IrqSpinLock::new(HybridHeap::new()));

pub fn init() -> Result<(), &'static str> {
    let pages = HEAP_SIZE as u64 / PAGE_SIZE;
    for i in 0..pages {
        let virt = HEAP_START + i * PAGE_SIZE;
        let phys = frame::alloc_frame().ok_or("out of physical frames while mapping heap")?;
        paging::map_page(virt, phys, PRESENT | WRITABLE | NO_EXECUTE)?;
    }
    unsafe {
        ALLOCATOR.0.lock().init(HEAP_START as usize, HEAP_SIZE);
    }
    Ok(())
}

pub fn stats() -> HeapStats {
    let heap = ALLOCATOR.0.lock();
    HeapStats {
        total_bytes: heap.total_bytes,
        used_bytes: heap.used_bytes,
        alloc_count: heap.alloc_count,
        free_count: heap.free_count,
        slab_hits: heap.slab_hits,
        fallback_hits: heap.fallback_hits,
        free_blocks: heap.count_free_blocks(),
    }
}

#[allow(dead_code)]
pub fn verify_non_null<T>(p: *mut T) -> Option<NonNull<T>> {
    NonNull::new(p)
}
