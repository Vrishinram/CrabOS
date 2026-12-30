use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use super::ramfs::DirEntry;
use crate::drivers::ata::{self, SECTOR_SIZE};
use crate::sync::IrqSpinLock;

const EOC: u32 = 0x0FFF_FFF8;
const EOC_WRITE: u32 = 0x0FFF_FFFF;
const ATTR_DIR: u8 = 0x10;
const ATTR_VOLUME: u8 = 0x08;
const ATTR_LFN: u8 = 0x0F;

#[allow(dead_code)]
#[derive(Clone)]
pub struct Fat32Info {
    pub part_lba: u32,
    pub fat_lba: u32,
    pub data_lba: u32,
    pub sectors_per_cluster: u8,
    pub num_fats: u8,
    pub fat_size: u32,
    pub root_cluster: u32,
    pub total_clusters: u32,
    pub label: String,
}

static FAT: IrqSpinLock<Option<Fat32Info>> = IrqSpinLock::new(None);

#[inline]
fn rd_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

#[inline]
fn rd_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

#[inline]
fn wr_u16(b: &mut [u8], off: usize, val: u16) {
    let bytes = val.to_le_bytes();
    b[off] = bytes[0];
    b[off + 1] = bytes[1];
}

#[inline]
fn wr_u32(b: &mut [u8], off: usize, val: u32) {
    let bytes = val.to_le_bytes();
    b[off..off + 4].copy_from_slice(&bytes);
}

fn is_fat32_bpb(sec: &[u8]) -> bool {
    if sec[510] != 0x55 || sec[511] != 0xAA {
        return false;
    }
    let bps = rd_u16(sec, 11);
    let spc = sec[13];
    let fat_sz16 = rd_u16(sec, 22);
    let fat_sz32 = rd_u32(sec, 36);
    bps == 512 && spc > 0 && spc.is_power_of_two() && fat_sz16 == 0 && fat_sz32 > 0
}

pub fn mount() -> Result<Fat32Info, &'static str> {
    if !ata::is_present() {
        return Err("no ATA disk detected");
    }

    let mut sec0 = [0u8; SECTOR_SIZE];
    ata::read_sectors(0, 1, &mut sec0)?;

    let part_lba = if is_fat32_bpb(&sec0) {
        0u32
    } else if sec0[510] == 0x55 && sec0[511] == 0xAA {
        // Scan MBR partition table for FAT32 (0x0B or 0x0C)
        let mut found = None;
        for i in 0..4 {
            let off = 446 + i * 16;
            let ptype = sec0[off + 4];
            if ptype == 0x0B || ptype == 0x0C {
                let lba = rd_u32(&sec0, off + 8);
                if lba > 0 {
                    found = Some(lba);
                    break;
                }
            }
        }
        let lba = found.ok_or("no FAT32 partition in MBR")?;
        ata::read_sectors(lba, 1, &mut sec0)?;
        if !is_fat32_bpb(&sec0) {
            return Err("invalid FAT32 BPB on partition");
        }
        lba
    } else {
        return Err("unrecognized disk format (not FAT32)");
    };

    let spc = sec0[13];
    let reserved = rd_u16(&sec0, 14) as u32;
    let num_fats = sec0[16];
    let tot16 = rd_u16(&sec0, 19) as u32;
    let tot32 = rd_u32(&sec0, 32);
    let total_sectors = if tot16 != 0 { tot16 } else { tot32 };
    let fat_size = rd_u32(&sec0, 36);
    let root_cluster = rd_u32(&sec0, 44);
    let fat_lba = part_lba + reserved;
    let data_lba = fat_lba + (num_fats as u32) * fat_size;
    let data_sectors = total_sectors.saturating_sub(reserved + (num_fats as u32) * fat_size);
    let total_clusters = data_sectors / (spc as u32);

    let mut lbl_end = 11usize;
    let lbl_slice = &sec0[71..82];
    while lbl_end > 0 && (lbl_slice[lbl_end - 1] == b' ' || lbl_slice[lbl_end - 1] == 0) {
        lbl_end -= 1;
    }
    let label = String::from(core::str::from_utf8(&lbl_slice[..lbl_end]).unwrap_or("CRABDISK"));

    let info = Fat32Info {
        part_lba,
        fat_lba,
        data_lba,
        sectors_per_cluster: spc,
        num_fats,
        fat_size,
        root_cluster,
        total_clusters,
        label,
    };

    *FAT.lock() = Some(info.clone());
    Ok(info)
}

#[inline]
pub fn is_mounted() -> bool {
    FAT.lock().is_some()
}

pub fn volume_info() -> Option<Fat32Info> {
    FAT.lock().clone()
}

#[inline]
fn cluster_lba(info: &Fat32Info, cluster: u32) -> u32 {
    info.data_lba + (cluster - 2) * (info.sectors_per_cluster as u32)
}

#[inline]
fn cluster_bytes(info: &Fat32Info) -> usize {
    (info.sectors_per_cluster as usize) * SECTOR_SIZE
}

fn read_cluster(info: &Fat32Info, cluster: u32, buf: &mut [u8]) -> Result<(), &'static str> {
    let lba = cluster_lba(info, cluster);
    ata::read_sectors(lba, info.sectors_per_cluster, buf)
}

fn write_cluster(info: &Fat32Info, cluster: u32, buf: &[u8]) -> Result<(), &'static str> {
    let lba = cluster_lba(info, cluster);
    ata::write_sectors(lba, info.sectors_per_cluster, buf)
}

fn read_fat_entry(info: &Fat32Info, cluster: u32) -> Result<u32, &'static str> {
    let byte_off = cluster * 4;
    let sector = info.fat_lba + (byte_off / SECTOR_SIZE as u32);
    let offset = (byte_off % SECTOR_SIZE as u32) as usize;
    let mut sec = [0u8; SECTOR_SIZE];
    ata::read_sectors(sector, 1, &mut sec)?;
    Ok(rd_u32(&sec, offset) & 0x0FFF_FFFF)
}

fn write_fat_entry(info: &Fat32Info, cluster: u32, value: u32) -> Result<(), &'static str> {
    let byte_off = cluster * 4;
    let sec_in_fat = byte_off / SECTOR_SIZE as u32;
    let offset = (byte_off % SECTOR_SIZE as u32) as usize;
    let mut sec = [0u8; SECTOR_SIZE];

    for f in 0..(info.num_fats as u32) {
        let sector = info.fat_lba + f * info.fat_size + sec_in_fat;
        ata::read_sectors(sector, 1, &mut sec)?;
        let old = rd_u32(&sec, offset);
        let new_val = (old & 0xF000_0000) | (value & 0x0FFF_FFFF);
        wr_u32(&mut sec, offset, new_val);
        ata::write_sectors(sector, 1, &sec)?;
    }
    Ok(())
}

fn alloc_cluster(info: &Fat32Info) -> Result<u32, &'static str> {
    let max_cluster = info.total_clusters.saturating_add(2);
    let mut sec = [0u8; SECTOR_SIZE];
    let entries_per_sec = SECTOR_SIZE / 4;

    for sec_idx in 0..info.fat_size {
        ata::read_sectors(info.fat_lba + sec_idx, 1, &mut sec)?;
        for e in 0..entries_per_sec {
            let cluster = sec_idx * (entries_per_sec as u32) + (e as u32);
            if cluster < 2 || cluster >= max_cluster {
                continue;
            }
            let val = rd_u32(&sec, e * 4) & 0x0FFF_FFFF;
            if val == 0 {
                write_fat_entry(info, cluster, EOC_WRITE)?;
                // Zero-fill newly allocated cluster
                let zeros = vec![0u8; cluster_bytes(info)];
                write_cluster(info, cluster, &zeros)?;
                return Ok(cluster);
            }
        }
    }
    Err("FAT32 disk full")
}

fn free_chain(info: &Fat32Info, start: u32) -> Result<(), &'static str> {
    let mut curr = start;
    let mut safety = 0u32;
    while curr >= 2 && curr < EOC && safety < info.total_clusters + 4 {
        let next = read_fat_entry(info, curr)?;
        write_fat_entry(info, curr, 0)?;
        curr = next;
        safety += 1;
    }
    Ok(())
}

fn to_short_name(name: &str) -> Result<[u8; 11], &'static str> {
    let mut out = [b' '; 11];
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, e),
        _ => (name, ""),
    };
    if stem.is_empty() || stem.len() > 8 || ext.len() > 3 {
        return Err("name must fit 8.3 format (e.g. notes.txt)");
    }
    for (i, b) in stem.bytes().enumerate() {
        out[i] = b.to_ascii_uppercase();
    }
    for (i, b) in ext.bytes().enumerate() {
        out[8 + i] = b.to_ascii_uppercase();
    }
    Ok(out)
}

fn from_short_name(raw: &[u8]) -> String {
    let mut stem_end = 8usize;
    while stem_end > 0 && raw[stem_end - 1] == b' ' {
        stem_end -= 1;
    }
    let mut ext_end = 11usize;
    while ext_end > 8 && raw[ext_end - 1] == b' ' {
        ext_end -= 1;
    }
    let mut s = String::new();
    for &b in &raw[..stem_end] {
        s.push((b.to_ascii_lowercase()) as char);
    }
    if ext_end > 8 {
        s.push('.');
        for &b in &raw[8..ext_end] {
            s.push((b.to_ascii_lowercase()) as char);
        }
    }
    s
}

#[derive(Clone)]
struct RawDirSlot {
    cluster: u32,
    byte_off: usize,
    name: String,
    short: [u8; 11],
    attr: u8,
    first_cluster: u32,
    size: u32,
}

fn read_dir_slots(info: &Fat32Info, dir_cluster: u32) -> Result<Vec<RawDirSlot>, &'static str> {
    let cbytes = cluster_bytes(info);
    let mut buf = vec![0u8; cbytes];
    let mut out = Vec::new();
    let mut curr = dir_cluster;
    let mut safety = 0u32;

    while curr >= 2 && curr < EOC && safety < 1024 {
        read_cluster(info, curr, &mut buf)?;
        let mut off = 0usize;
        while off + 32 <= cbytes {
            let first = buf[off];
            if first == 0x00 {
                return Ok(out);
            }
            let attr = buf[off + 11];
            if first != 0xE5 && attr != ATTR_LFN && (attr & ATTR_VOLUME) == 0 {
                let mut short = [0u8; 11];
                short.copy_from_slice(&buf[off..off + 11]);
                let name = from_short_name(&short);
                if name != "." && name != ".." {
                    let hi = rd_u16(&buf, off + 20) as u32;
                    let lo = rd_u16(&buf, off + 26) as u32;
                    let size = rd_u32(&buf, off + 28);
                    out.push(RawDirSlot {
                        cluster: curr,
                        byte_off: off,
                        name,
                        short,
                        attr,
                        first_cluster: (hi << 16) | lo,
                        size,
                    });
                }
            }
            off += 32;
        }
        curr = read_fat_entry(info, curr)?;
        safety += 1;
    }

    Ok(out)
}

fn resolve_dir(info: &Fat32Info, segs: &[&str]) -> Result<u32, &'static str> {
    let mut curr = info.root_cluster;
    for &seg in segs {
        let target = to_short_name(seg)?;
        let slots = read_dir_slots(info, curr)?;
        let slot = slots
            .into_iter()
            .find(|s| s.short == target)
            .ok_or("directory not found")?;
        if (slot.attr & ATTR_DIR) == 0 {
            return Err("path component is not a directory");
        }
        curr = slot.first_cluster;
    }
    Ok(curr)
}

fn split_rel(rel: &str) -> Vec<&str> {
    rel.split('/').filter(|s| !s.is_empty()).collect()
}

fn update_dir_entry(info: &Fat32Info, cluster: u32, byte_off: usize, entry: &[u8; 32]) -> Result<(), &'static str> {
    let cbytes = cluster_bytes(info);
    let mut buf = vec![0u8; cbytes];
    read_cluster(info, cluster, &mut buf)?;
    buf[byte_off..byte_off + 32].copy_from_slice(entry);
    write_cluster(info, cluster, &buf)
}

fn find_or_alloc_free_slot(info: &Fat32Info, dir_cluster: u32) -> Result<(u32, usize), &'static str> {
    let cbytes = cluster_bytes(info);
    let mut buf = vec![0u8; cbytes];
    let mut curr = dir_cluster;
    let mut prev = dir_cluster;

    while curr >= 2 && curr < EOC {
        read_cluster(info, curr, &mut buf)?;
        let mut off = 0usize;
        while off + 32 <= cbytes {
            if buf[off] == 0x00 || buf[off] == 0xE5 {
                return Ok((curr, off));
            }
            off += 32;
        }
        prev = curr;
        curr = read_fat_entry(info, curr)?;
    }

    let new_c = alloc_cluster(info)?;
    write_fat_entry(info, prev, new_c)?;
    Ok((new_c, 0))
}

fn encode_dir_entry(short: &[u8; 11], attr: u8, first_cluster: u32, size: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[0..11].copy_from_slice(short);
    e[11] = attr;
    wr_u16(&mut e, 20, (first_cluster >> 16) as u16);
    wr_u16(&mut e, 26, (first_cluster & 0xFFFF) as u16);
    wr_u32(&mut e, 28, size);
    e
}

pub fn list(rel: &str) -> Result<Vec<DirEntry>, &'static str> {
    let guard = FAT.lock();
    let info = guard.as_ref().ok_or("FAT32 disk not mounted")?;
    let segs = split_rel(rel);
    let dir_cluster = resolve_dir(info, &segs)?;
    let slots = read_dir_slots(info, dir_cluster)?;
    Ok(slots
        .into_iter()
        .map(|s| DirEntry {
            name: s.name,
            is_dir: (s.attr & ATTR_DIR) != 0,
            size: s.size as usize,
        })
        .collect())
}

pub fn exists(rel: &str) -> bool {
    let guard = FAT.lock();
    let Some(info) = guard.as_ref() else {
        return false;
    };
    let segs = split_rel(rel);
    if segs.is_empty() {
        return true;
    }
    let parent = &segs[..segs.len() - 1];
    let name = segs[segs.len() - 1];
    let Ok(dir_cluster) = resolve_dir(info, parent) else {
        return false;
    };
    let Ok(target) = to_short_name(name) else {
        return false;
    };
    read_dir_slots(info, dir_cluster)
        .map(|slots| slots.iter().any(|s| s.short == target))
        .unwrap_or(false)
}

pub fn is_dir(rel: &str) -> bool {
    let guard = FAT.lock();
    let Some(info) = guard.as_ref() else {
        return false;
    };
    let segs = split_rel(rel);
    if segs.is_empty() {
        return true;
    }
    resolve_dir(info, &segs).is_ok()
}

pub fn read_file(rel: &str) -> Result<Vec<u8>, &'static str> {
    let guard = FAT.lock();
    let info = guard.as_ref().ok_or("FAT32 disk not mounted")?;
    let segs = split_rel(rel);
    if segs.is_empty() {
        return Err("is a directory");
    }
    let dir_cluster = resolve_dir(info, &segs[..segs.len() - 1])?;
    let target = to_short_name(segs[segs.len() - 1])?;
    let slot = read_dir_slots(info, dir_cluster)?
        .into_iter()
        .find(|s| s.short == target)
        .ok_or("file not found on /disk")?;
    if (slot.attr & ATTR_DIR) != 0 {
        return Err("is a directory");
    }

    let mut remaining = slot.size as usize;
    let mut data = Vec::with_capacity(remaining);
    let cbytes = cluster_bytes(info);
    let mut cbuf = vec![0u8; cbytes];
    let mut curr = slot.first_cluster;

    while remaining > 0 && curr >= 2 && curr < EOC {
        read_cluster(info, curr, &mut cbuf)?;
        let take = remaining.min(cbytes);
        data.extend_from_slice(&cbuf[..take]);
        remaining -= take;
        if remaining > 0 {
            curr = read_fat_entry(info, curr)?;
        }
    }
    Ok(data)
}

pub fn write_file(rel: &str, data: &[u8]) -> Result<(), &'static str> {
    let guard = FAT.lock();
    let info = guard.as_ref().ok_or("FAT32 disk not mounted")?;
    let segs = split_rel(rel);
    if segs.is_empty() {
        return Err("cannot overwrite /disk root");
    }
    let dir_cluster = resolve_dir(info, &segs[..segs.len() - 1])?;
    let short = to_short_name(segs[segs.len() - 1])?;
    let existing = read_dir_slots(info, dir_cluster)?
        .into_iter()
        .find(|s| s.short == short);

    if let Some(ref s) = existing {
        if (s.attr & ATTR_DIR) != 0 {
            return Err("target is a directory");
        }
        if s.first_cluster >= 2 {
            free_chain(info, s.first_cluster)?;
        }
    }

    let cbytes = cluster_bytes(info);
    let mut first_cluster = 0u32;
    let mut prev_cluster = 0u32;
    let mut offset = 0usize;
    let mut cbuf = vec![0u8; cbytes];

    while offset < data.len() {
        let new_c = alloc_cluster(info)?;
        if first_cluster == 0 {
            first_cluster = new_c;
        } else {
            write_fat_entry(info, prev_cluster, new_c)?;
        }
        let take = (data.len() - offset).min(cbytes);
        cbuf.fill(0);
        cbuf[..take].copy_from_slice(&data[offset..offset + take]);
        write_cluster(info, new_c, &cbuf)?;
        prev_cluster = new_c;
        offset += take;
    }

    let entry = encode_dir_entry(&short, 0x20, first_cluster, data.len() as u32);
    if let Some(s) = existing {
        update_dir_entry(info, s.cluster, s.byte_off, &entry)?;
    } else {
        let (dc, doff) = find_or_alloc_free_slot(info, dir_cluster)?;
        update_dir_entry(info, dc, doff, &entry)?;
    }
    Ok(())
}

pub fn mkdir(rel: &str) -> Result<(), &'static str> {
    let guard = FAT.lock();
    let info = guard.as_ref().ok_or("FAT32 disk not mounted")?;
    let segs = split_rel(rel);
    if segs.is_empty() {
        return Err("already exists");
    }
    let parent_cluster = resolve_dir(info, &segs[..segs.len() - 1])?;
    let short = to_short_name(segs[segs.len() - 1])?;
    if read_dir_slots(info, parent_cluster)?.iter().any(|s| s.short == short) {
        return Err("already exists");
    }

    let new_cluster = alloc_cluster(info)?;
    let dot_parent = if parent_cluster == info.root_cluster { 0 } else { parent_cluster };
    let mut cbuf = vec![0u8; cluster_bytes(info)];
    let dot = encode_dir_entry(b".          ", ATTR_DIR, new_cluster, 0);
    let dotdot = encode_dir_entry(b"..         ", ATTR_DIR, dot_parent, 0);
    cbuf[0..32].copy_from_slice(&dot);
    cbuf[32..64].copy_from_slice(&dotdot);
    write_cluster(info, new_cluster, &cbuf)?;

    let (dc, doff) = find_or_alloc_free_slot(info, parent_cluster)?;
    let entry = encode_dir_entry(&short, ATTR_DIR, new_cluster, 0);
    update_dir_entry(info, dc, doff, &entry)
}

pub fn remove(rel: &str) -> Result<(), &'static str> {
    let guard = FAT.lock();
    let info = guard.as_ref().ok_or("FAT32 disk not mounted")?;
    let segs = split_rel(rel);
    if segs.is_empty() {
        return Err("cannot remove /disk root");
    }
    let dir_cluster = resolve_dir(info, &segs[..segs.len() - 1])?;
    let short = to_short_name(segs[segs.len() - 1])?;
    let slot = read_dir_slots(info, dir_cluster)?
        .into_iter()
        .find(|s| s.short == short)
        .ok_or("no such file or directory")?;

    if (slot.attr & ATTR_DIR) != 0 {
        let children = read_dir_slots(info, slot.first_cluster)?;
        if !children.is_empty() {
            return Err("directory not empty");
        }
    }

    if slot.first_cluster >= 2 {
        free_chain(info, slot.first_cluster)?;
    }

    let mut deleted = [0u8; 32];
    deleted[0] = 0xE5;
    update_dir_entry(info, slot.cluster, slot.byte_off, &deleted)
}
