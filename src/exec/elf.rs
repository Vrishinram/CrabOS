use alloc::vec::Vec;

pub const USER_SPACE_BASE: u64 = 0x0000_0080_0000_0000;
pub const USER_SPACE_END: u64 = 0x0000_0080_1000_0000;

const PT_LOAD: u32 = 1;
const PF_X: u32 = 1 << 0;
const PF_W: u32 = 1 << 1;

#[repr(C, packed)]
struct Elf64Header {
    e_ident: [u8; 16],
    e_type: u16,
    e_machine: u16,
    e_version: u32,
    e_entry: u64,
    e_phoff: u64,
    e_shoff: u64,
    e_flags: u32,
    e_ehsize: u16,
    e_phentsize: u16,
    e_phnum: u16,
    e_shentsize: u16,
    e_shnum: u16,
    e_shstrndx: u16,
}

#[repr(C, packed)]
struct Elf64Phdr {
    p_type: u32,
    p_flags: u32,
    p_offset: u64,
    p_vaddr: u64,
    p_paddr: u64,
    p_filesz: u64,
    p_memsz: u64,
    p_align: u64,
}

pub struct LoadSegment {
    pub vaddr: u64,
    pub filesz: u64,
    pub memsz: u64,
    pub offset: u64,
    pub writable: bool,
    pub executable: bool,
}

pub struct ParsedElf {
    pub entry: u64,
    pub segments: Vec<LoadSegment>,
}

pub fn parse_elf64(bytes: &[u8]) -> Result<ParsedElf, &'static str> {
    if bytes.len() < core::mem::size_of::<Elf64Header>() {
        return Err("ELF too small");
    }
    let eh = unsafe { &*(bytes.as_ptr() as *const Elf64Header) };
    if &eh.e_ident[0..4] != b"\x7FELF" {
        return Err("invalid ELF magic");
    }
    if eh.e_ident[4] != 2 || eh.e_ident[5] != 1 {
        return Err("requires 64-bit little-endian ELF");
    }
    let e_type = eh.e_type;
    let e_machine = eh.e_machine;
    let e_entry = eh.e_entry;
    let e_phoff = eh.e_phoff as usize;
    let e_phentsize = eh.e_phentsize as usize;
    let e_phnum = eh.e_phnum as usize;

    if e_type != 2 {
        return Err("requires ET_EXEC executable");
    }
    if e_machine != 0x3E {
        return Err("requires x86_64 ELF");
    }
    if e_entry < USER_SPACE_BASE || e_entry >= USER_SPACE_END {
        return Err("ELF entry outside Ring 3 user space");
    }

    let mut segments = Vec::new();
    for i in 0..e_phnum {
        let off = e_phoff
            .checked_add(i * e_phentsize)
            .ok_or("program header overflow")?;
        if off + core::mem::size_of::<Elf64Phdr>() > bytes.len() {
            return Err("truncated program header");
        }
        let ph = unsafe { &*(bytes.as_ptr().add(off) as *const Elf64Phdr) };
        if ph.p_type != PT_LOAD {
            continue;
        }
        let p_vaddr = ph.p_vaddr;
        let p_filesz = ph.p_filesz;
        let p_memsz = ph.p_memsz;
        let p_offset = ph.p_offset;
        let p_flags = ph.p_flags;

        if p_memsz < p_filesz {
            return Err("invalid segment memsz < filesz");
        }
        let end = p_vaddr
            .checked_add(p_memsz)
            .ok_or("segment vaddr overflow")?;
        if p_vaddr < USER_SPACE_BASE || end > USER_SPACE_END {
            return Err("segment outside Ring 3 user space");
        }
        if (p_offset as usize)
            .checked_add(p_filesz as usize)
            .map(|e| e > bytes.len())
            .unwrap_or(true)
        {
            return Err("segment extends past EOF");
        }

        segments.push(LoadSegment {
            vaddr: p_vaddr,
            filesz: p_filesz,
            memsz: p_memsz,
            offset: p_offset,
            writable: (p_flags & PF_W) != 0,
            executable: (p_flags & PF_X) != 0,
        });
    }

    if segments.is_empty() {
        return Err("no PT_LOAD segments");
    }

    Ok(ParsedElf {
        entry: e_entry,
        segments,
    })
}
