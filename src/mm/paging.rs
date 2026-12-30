use super::frame::{self, PAGE_SIZE};
use crate::arch::io::{invlpg, read_cr3};

pub const PRESENT: u64 = 1 << 0;
pub const WRITABLE: u64 = 1 << 1;
pub const USER: u64 = 1 << 2;
pub const WRITE_THROUGH: u64 = 1 << 3;
pub const CACHE_DISABLE: u64 = 1 << 4;
pub const HUGE: u64 = 1 << 7;
pub const NO_EXECUTE: u64 = 1 << 63;

const ADDR_MASK: u64 = 0x000F_FFFF_FFFF_F000;

#[inline]
fn table_mut(phys: u64) -> &'static mut [u64; 512] {
    unsafe { &mut *((phys & ADDR_MASK) as usize as *mut [u64; 512]) }
}

#[inline]
fn indices(virt: u64) -> (usize, usize, usize, usize) {
    let p4 = ((virt >> 39) & 0x1FF) as usize;
    let p3 = ((virt >> 30) & 0x1FF) as usize;
    let p2 = ((virt >> 21) & 0x1FF) as usize;
    let p1 = ((virt >> 12) & 0x1FF) as usize;
    (p4, p3, p2, p1)
}

fn ensure_next_table(entry: &mut u64, allow_user: bool) -> Result<u64, &'static str> {
    if (*entry & PRESENT) != 0 {
        if (*entry & HUGE) != 0 {
            return Err("cannot descend into huge page");
        }
        if allow_user {
            *entry |= USER;
        }
        return Ok(*entry & ADDR_MASK);
    }
    let new_frame = frame::alloc_zeroed_frame().ok_or("out of physical frames")?;
    let mut flags = PRESENT | WRITABLE;
    if allow_user {
        flags |= USER;
    }
    *entry = new_frame | flags;
    Ok(new_frame)
}

pub fn map_page(virt: u64, phys: u64, flags: u64) -> Result<(), &'static str> {
    if (virt & (PAGE_SIZE - 1)) != 0 || (phys & (PAGE_SIZE - 1)) != 0 {
        return Err("unaligned virtual or physical address");
    }
    let allow_user = (flags & USER) != 0;
    let (i4, i3, i2, i1) = indices(virt);
    let p4 = table_mut(read_cr3());
    let p3 = table_mut(ensure_next_table(&mut p4[i4], allow_user)?);
    let p2 = table_mut(ensure_next_table(&mut p3[i3], allow_user)?);
    let p1 = table_mut(ensure_next_table(&mut p2[i2], allow_user)?);

    p1[i1] = (phys & ADDR_MASK) | flags | PRESENT;
    unsafe {
        invlpg(virt);
    }
    Ok(())
}

pub fn unmap_page(virt: u64) -> Result<u64, &'static str> {
    if (virt & (PAGE_SIZE - 1)) != 0 {
        return Err("unaligned virtual address");
    }
    let (i4, i3, i2, i1) = indices(virt);
    let p4 = table_mut(read_cr3());
    if (p4[i4] & PRESENT) == 0 {
        return Err("PML4 entry not present");
    }
    let p3 = table_mut(p4[i4]);
    if (p3[i3] & PRESENT) == 0 || (p3[i3] & HUGE) != 0 {
        return Err("PDPT entry not present or huge");
    }
    let p2 = table_mut(p3[i3]);
    if (p2[i2] & PRESENT) == 0 || (p2[i2] & HUGE) != 0 {
        return Err("PD entry not present or huge");
    }
    let p1 = table_mut(p2[i2]);
    let entry = p1[i1];
    if (entry & PRESENT) == 0 {
        return Err("PT entry not present");
    }
    p1[i1] = 0;
    unsafe {
        invlpg(virt);
    }
    Ok(entry & ADDR_MASK)
}

/// Returns `(physical_address, flags)` for a mapped virtual address.
pub fn translate(virt: u64) -> Option<(u64, u64)> {
    let (i4, i3, i2, i1) = indices(virt);
    let p4 = table_mut(read_cr3());
    let e4 = p4[i4];
    if (e4 & PRESENT) == 0 {
        return None;
    }

    let p3 = table_mut(e4);
    let e3 = p3[i3];
    if (e3 & PRESENT) == 0 {
        return None;
    }
    if (e3 & HUGE) != 0 {
        let phys = (e3 & 0x000F_FFFF_C000_0000) | (virt & 0x3FFF_FFFF);
        return Some((phys, e3 & !ADDR_MASK));
    }

    let p2 = table_mut(e3);
    let e2 = p2[i2];
    if (e2 & PRESENT) == 0 {
        return None;
    }
    if (e2 & HUGE) != 0 {
        let phys = (e2 & 0x000F_FFFF_FFE0_0000) | (virt & 0x1F_FFFF);
        return Some((phys, e2 & !ADDR_MASK));
    }

    let p1 = table_mut(e2);
    let e1 = p1[i1];
    if (e1 & PRESENT) == 0 {
        return None;
    }
    let phys = (e1 & ADDR_MASK) | (virt & 0xFFF);
    Some((phys, e1 & !ADDR_MASK))
}
