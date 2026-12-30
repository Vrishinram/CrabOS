pub mod fat32;
pub mod ramfs;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

pub use ramfs::DirEntry;

pub fn init() {
    ramfs::init();
}

pub fn mount_fat32() -> Result<fat32::Fat32Info, &'static str> {
    let info = fat32::mount()?;
    // Ensure /disk mountpoint exists visibly in root RAMFS
    let _ = ramfs::mkdir("/disk");
    Ok(info)
}

pub fn canonicalize(cwd: &str, input: &str) -> String {
    ramfs::canonicalize(cwd, input)
}

fn split_disk(abs: &str) -> Option<&str> {
    if abs == "/disk" {
        Some("")
    } else {
        abs.strip_prefix("/disk/")
    }
}

pub fn exists(abs: &str) -> bool {
    if let Some(rel) = split_disk(abs) {
        if fat32::is_mounted() {
            return fat32::exists(rel);
        }
    }
    ramfs::exists(abs)
}

pub fn is_dir(abs: &str) -> bool {
    if let Some(rel) = split_disk(abs) {
        if fat32::is_mounted() {
            return fat32::is_dir(rel);
        }
    }
    ramfs::is_dir(abs)
}

pub fn list(abs: &str) -> Result<Vec<DirEntry>, &'static str> {
    if let Some(rel) = split_disk(abs) {
        if fat32::is_mounted() {
            return fat32::list(rel);
        }
    }
    ramfs::list(abs)
}

pub fn read_file(abs: &str) -> Result<Vec<u8>, &'static str> {
    if let Some(rel) = split_disk(abs) {
        if fat32::is_mounted() {
            return fat32::read_file(rel);
        }
    }
    ramfs::read_file(abs)
}

pub fn write_file(abs: &str, data: &[u8]) -> Result<(), &'static str> {
    if let Some(rel) = split_disk(abs) {
        if fat32::is_mounted() {
            return fat32::write_file(rel, data);
        }
        return Err("no FAT32 disk mounted at /disk");
    }
    ramfs::write_file(abs, data)
}

pub fn mkdir(abs: &str) -> Result<(), &'static str> {
    if let Some(rel) = split_disk(abs) {
        if fat32::is_mounted() {
            return fat32::mkdir(rel);
        }
        return Err("no FAT32 disk mounted at /disk");
    }
    ramfs::mkdir(abs)
}

pub fn remove(abs: &str) -> Result<(), &'static str> {
    if let Some(rel) = split_disk(abs) {
        if fat32::is_mounted() {
            return fat32::remove(rel);
        }
        return Err("no FAT32 disk mounted at /disk");
    }
    ramfs::remove(abs)
}

pub fn tree_lines(abs: &str) -> Result<Vec<String>, &'static str> {
    if let Some(rel) = split_disk(abs) {
        if fat32::is_mounted() {
            let mut out = Vec::new();
            out.push(String::from(abs));
            collect_fat_tree(rel, "", &mut out)?;
            return Ok(out);
        }
    }
    ramfs::tree_lines(abs)
}

fn collect_fat_tree(rel: &str, prefix: &str, out: &mut Vec<String>) -> Result<(), &'static str> {
    let entries = fat32::list(rel)?;
    let len = entries.len();
    for (idx, e) in entries.into_iter().enumerate() {
        let last = idx + 1 == len;
        let branch = if last { "`-- " } else { "|-- " };
        let child_prefix = if last { "    " } else { "|   " };
        if e.is_dir {
            out.push(format!("{}{}{}/", prefix, branch, e.name));
            let sub = if rel.is_empty() {
                e.name
            } else {
                format!("{}/{}", rel, e.name)
            };
            let next_prefix = format!("{}{}", prefix, child_prefix);
            let _ = collect_fat_tree(&sub, &next_prefix, out);
        } else {
            out.push(format!("{}{}{} ({} B)", prefix, branch, e.name, e.size));
        }
    }
    Ok(())
}
