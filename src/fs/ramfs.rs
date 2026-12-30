use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::arch::io;
use crate::arch::pit;
use crate::mm::{frame, heap};
use crate::sync::IrqSpinLock;
use crate::task::executor;
use crate::task::tasks;

pub enum Node {
    File(Vec<u8>),
    Dir(BTreeMap<String, Node>),
}

#[derive(Clone)]
pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: usize,
}

struct RamFs {
    root: Node,
}

impl RamFs {
    const fn new() -> Self {
        Self {
            root: Node::Dir(BTreeMap::new()),
        }
    }
}

static FS: IrqSpinLock<RamFs> = IrqSpinLock::new(RamFs::new());

const PROC_FILES: [&str; 4] = ["uptime", "meminfo", "cpuinfo", "tasks"];

pub fn canonicalize(cwd: &str, input: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let is_abs = input.starts_with('/');
    if !is_abs {
        for p in cwd.split('/') {
            if !p.is_empty() && p != "." {
                parts.push(p);
            }
        }
    }
    for p in input.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            seg => parts.push(seg),
        }
    }
    if parts.is_empty() {
        return String::from("/");
    }
    let mut out = String::new();
    for p in parts {
        out.push('/');
        out.push_str(p);
    }
    out
}

fn split_parent_name(abs: &str) -> Result<(Vec<&str>, &str), &'static str> {
    if abs == "/" {
        return Err("cannot modify root directory");
    }
    let mut segs: Vec<&str> = abs.split('/').filter(|s| !s.is_empty()).collect();
    let name = segs.pop().ok_or("invalid path")?;
    Ok((segs, name))
}

fn get_node<'a>(root: &'a Node, abs: &str) -> Option<&'a Node> {
    let mut curr = root;
    for seg in abs.split('/').filter(|s| !s.is_empty()) {
        match curr {
            Node::Dir(map) => curr = map.get(seg)?,
            Node::File(_) => return None,
        }
    }
    Some(curr)
}

fn get_dir_mut<'a>(root: &'a mut Node, segs: &[&str]) -> Result<&'a mut BTreeMap<String, Node>, &'static str> {
    let mut curr = root;
    for &seg in segs {
        curr = match curr {
            Node::Dir(map) => map.get_mut(seg).ok_or("parent directory not found")?,
            Node::File(_) => return Err("path component is not a directory"),
        };
    }
    match curr {
        Node::Dir(map) => Ok(map),
        Node::File(_) => Err("target is not a directory"),
    }
}

fn read_proc(name: &str) -> Option<Vec<u8>> {
    let text = match name {
        "uptime" => {
            let ms = pit::uptime_ms();
            let (polls, idle) = executor::cpu_stats();
            format!(
                "{}.{:03} s ({} ticks)\npolls={} idle_hlt={} heartbeats={}\n",
                ms / 1000,
                ms % 1000,
                pit::ticks(),
                polls,
                idle,
                tasks::heartbeat_count()
            )
        }
        "meminfo" => {
            let f = frame::stats();
            let h = heap::stats();
            format!(
                "MemTotal:   {} KiB\nMemFree:    {} KiB\nMemUsed:    {} KiB\n\
                 HeapTotal:  {} KiB\nHeapUsed:   {} B\nHeapAllocs: {}\nHeapFrees:  {}\n\
                 SlabHits:   {}\nFallback:   {}\n",
                f.usable_kib,
                (f.free_frames as u64) * 4,
                (f.used_frames as u64) * 4,
                h.total_bytes / 1024,
                h.used_bytes,
                h.alloc_count,
                h.free_count,
                h.slab_hits,
                h.fallback_hits
            )
        }
        "cpuinfo" => {
            let vendor_bytes = io::cpuid_vendor();
            let vendor = core::str::from_utf8(&vendor_bytes).unwrap_or("Unknown");
            let (brand_buf, brand_len) = io::cpuid_brand();
            let brand = core::str::from_utf8(&brand_buf[..brand_len]).unwrap_or("x86_64");
            format!(
                "arch:   x86_64 (64-bit long mode)\nvendor: {}\nmodel:  {}\ntsc:    {}\n",
                vendor,
                brand,
                io::rdtsc()
            )
        }
        "tasks" => {
            let list = executor::list_tasks();
            let mut s = String::new();
            for t in list {
                s.push_str(&format!(
                    "{}\t{}\t{}\t{}\n",
                    t.id,
                    t.state.as_str(),
                    t.polls,
                    t.name
                ));
            }
            s
        }
        _ => return None,
    };
    Some(text.into_bytes())
}

pub fn init() {
    let _ = mkdir("/etc");
    let _ = mkdir("/bin");
    let _ = mkdir("/tmp");
    let _ = mkdir("/proc");
    let _ = write_file("/bin/hello", include_bytes!("../../build/user/hello.elf"));
    let _ = write_file("/bin/fib", include_bytes!("../../build/user/fib.elf"));
    let _ = write_file("/bin/sysinfo", include_bytes!("../../build/user/sysinfo.elf"));
    let _ = write_file("/bin/fault_test", include_bytes!("../../build/user/fault_test.elf"));
    let _ = write_file(
        "/etc/version",
        b"CrabOS 1.0.0 (x86_64 bare-metal Rust microkernel)\n",
    );
    let _ = write_file(
        "/etc/motd",
        b"Welcome to CrabOS v1.0 -- ultra-lightweight pure-Rust x86_64 OS.\nFeatures: FAT32 /disk, Ring 3 ELF64 /bin, e1000 TCP/IP ping, iOS GUI.\n",
    );
    let _ = write_file(
        "/README.txt",
        b"CrabOS v1.0 Features:\n\
          - Zero-dependency no_std + alloc Rust kernel\n\
          - Persistent FAT32 disk at /disk (ATA PIO IDE)\n\
          - Ring 3 user space + int 0x80 syscalls + ELF64 loader (/bin)\n\
          - Intel e1000 Gigabit NIC + Ethernet/ARP/IPv4/ICMP ping\n\
          - iOS glassmorphism Desktop UI with Notes & Calculator\n",
    );
}

pub fn exists(abs: &str) -> bool {
    if let Some(name) = abs.strip_prefix("/proc/") {
        return PROC_FILES.contains(&name);
    }
    let fs = FS.lock();
    get_node(&fs.root, abs).is_some()
}

pub fn is_dir(abs: &str) -> bool {
    let fs = FS.lock();
    matches!(get_node(&fs.root, abs), Some(Node::Dir(_)))
}

pub fn list(abs: &str) -> Result<Vec<DirEntry>, &'static str> {
    if abs == "/proc" {
        let mut entries = Vec::new();
        for name in PROC_FILES {
            let size = read_proc(name).map(|v| v.len()).unwrap_or(0);
            entries.push(DirEntry {
                name: name.to_string(),
                is_dir: false,
                size,
            });
        }
        return Ok(entries);
    }

    let fs = FS.lock();
    match get_node(&fs.root, abs) {
        Some(Node::Dir(map)) => Ok(map
            .iter()
            .map(|(k, v)| match v {
                Node::Dir(_) => DirEntry {
                    name: k.clone(),
                    is_dir: true,
                    size: 0,
                },
                Node::File(data) => DirEntry {
                    name: k.clone(),
                    is_dir: false,
                    size: data.len(),
                },
            })
            .collect()),
        Some(Node::File(_)) => Err("not a directory"),
        None => Err("no such file or directory"),
    }
}

pub fn read_file(abs: &str) -> Result<Vec<u8>, &'static str> {
    if let Some(name) = abs.strip_prefix("/proc/") {
        return read_proc(name).ok_or("no such /proc entry");
    }
    let fs = FS.lock();
    match get_node(&fs.root, abs) {
        Some(Node::File(data)) => Ok(data.clone()),
        Some(Node::Dir(_)) => Err("is a directory"),
        None => Err("no such file"),
    }
}

pub fn write_file(abs: &str, data: &[u8]) -> Result<(), &'static str> {
    if abs.starts_with("/proc/") || abs == "/proc" {
        return Err("/proc is read-only");
    }
    let (segs, name) = split_parent_name(abs)?;
    let mut fs = FS.lock();
    let dir = get_dir_mut(&mut fs.root, &segs)?;
    if let Some(Node::Dir(_)) = dir.get(name) {
        return Err("target is a directory");
    }
    dir.insert(name.to_string(), Node::File(data.to_vec()));
    Ok(())
}

pub fn mkdir(abs: &str) -> Result<(), &'static str> {
    if abs.starts_with("/proc/") {
        return Err("/proc is read-only");
    }
    let (segs, name) = split_parent_name(abs)?;
    let mut fs = FS.lock();
    let dir = get_dir_mut(&mut fs.root, &segs)?;
    if dir.contains_key(name) {
        return Err("already exists");
    }
    dir.insert(name.to_string(), Node::Dir(BTreeMap::new()));
    Ok(())
}

pub fn remove(abs: &str) -> Result<(), &'static str> {
    if abs == "/proc" || abs.starts_with("/proc/") {
        return Err("/proc is read-only");
    }
    let (segs, name) = split_parent_name(abs)?;
    let mut fs = FS.lock();
    let dir = get_dir_mut(&mut fs.root, &segs)?;
    if let Some(Node::Dir(children)) = dir.get(name) {
        if !children.is_empty() {
            return Err("directory not empty");
        }
    }
    dir.remove(name)
        .map(|_| ())
        .ok_or("no such file or directory")
}

pub fn tree_lines(abs: &str) -> Result<Vec<String>, &'static str> {
    let mut out = Vec::new();
    out.push(abs.to_string());
    if abs == "/proc" {
        for (i, name) in PROC_FILES.iter().enumerate() {
            let branch = if i + 1 == PROC_FILES.len() { "`-- " } else { "|-- " };
            out.push(format!("{}{}", branch, name));
        }
        return Ok(out);
    }

    let fs = FS.lock();
    let node = get_node(&fs.root, abs).ok_or("no such file or directory")?;
    if let Node::Dir(map) = node {
        collect_tree(map, "", abs == "/", &mut out);
    }
    Ok(out)
}

fn collect_tree(map: &BTreeMap<String, Node>, prefix: &str, is_root: bool, out: &mut Vec<String>) {
    let len = map.len();
    for (idx, (name, node)) in map.iter().enumerate() {
        let last = idx + 1 == len;
        let branch = if last { "`-- " } else { "|-- " };
        let child_prefix = if last { "    " } else { "|   " };
        match node {
            Node::File(data) => {
                out.push(format!("{}{}{} ({} B)", prefix, branch, name, data.len()));
            }
            Node::Dir(children) => {
                out.push(format!("{}{}{}/", prefix, branch, name));
                let next_prefix = format!("{}{}", prefix, child_prefix);
                if is_root && name == "proc" {
                    for (pi, pf) in PROC_FILES.iter().enumerate() {
                        let pb = if pi + 1 == PROC_FILES.len() { "`-- " } else { "|-- " };
                        out.push(format!("{}{}{}", next_prefix, pb, pf));
                    }
                } else {
                    collect_tree(children, &next_prefix, false, out);
                }
            }
        }
    }
}
