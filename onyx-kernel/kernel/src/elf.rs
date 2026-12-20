use alloc::vec::Vec;

use crate::usermode::{self, USER_CODE_BASE, USER_CODE_SIZE, USER_SHARED_PAGE};

const ELF_MAGIC: [u8; 4] = [0x7F, b'E', b'L', b'F'];
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const ET_EXEC: u16 = 2;
const EM_X86_64: u16 = 0x3E;
const PT_LOAD: u32 = 1;

const EHDR_SIZE: usize = 64;
const PHDR_SIZE: usize = 56;

#[derive(Clone, Debug)]
pub struct ProgramHeader {
    pub p_type: u32,
    pub p_flags: u32,
    pub p_offset: u64,
    pub p_vaddr: u64,
    pub p_filesz: u64,
    pub p_memsz: u64,
}

#[derive(Clone, Debug)]
pub struct ElfInfo {
    pub entry: u64,
    pub elf_type: u16,
    pub machine: u16,
    pub phdrs: Vec<ProgramHeader>,
}

fn read_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn read_u64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
        b[off + 4],
        b[off + 5],
        b[off + 6],
        b[off + 7],
    ])
}

/// Validates and parses an ELF64 x86_64 executable image.
pub fn parse(bytes: &[u8]) -> Result<ElfInfo, &'static str> {
    if bytes.len() < EHDR_SIZE {
        return Err("file too small for ELF64 header");
    }
    if bytes[0..4] != ELF_MAGIC {
        return Err("invalid ELF magic");
    }
    if bytes[4] != ELFCLASS64 {
        return Err("not an ELF64 binary");
    }
    if bytes[5] != ELFDATA2LSB {
        return Err("not little-endian ELF");
    }
    let elf_type = read_u16(bytes, 16);
    if elf_type != ET_EXEC {
        return Err("only ET_EXEC executables supported");
    }
    let machine = read_u16(bytes, 18);
    if machine != EM_X86_64 {
        return Err("not an x86_64 ELF binary");
    }

    let entry = read_u64(bytes, 24);
    let phoff = read_u64(bytes, 32) as usize;
    let phentsize = read_u16(bytes, 54) as usize;
    let phnum = read_u16(bytes, 56) as usize;

    if phentsize < PHDR_SIZE && phnum > 0 {
        return Err("invalid ELF program header size");
    }

    let mut phdrs = Vec::with_capacity(phnum);
    for i in 0..phnum {
        let off = phoff
            .checked_add(i * phentsize)
            .ok_or("program header offset overflow")?;
        if off + PHDR_SIZE > bytes.len() {
            return Err("truncated ELF program header table");
        }
        phdrs.push(ProgramHeader {
            p_type: read_u32(bytes, off),
            p_flags: read_u32(bytes, off + 4),
            p_offset: read_u64(bytes, off + 8),
            p_vaddr: read_u64(bytes, off + 16),
            p_filesz: read_u64(bytes, off + 32),
            p_memsz: read_u64(bytes, off + 40),
        });
    }

    Ok(ElfInfo {
        entry,
        elf_type,
        machine,
        phdrs,
    })
}

/// Loads all `PT_LOAD` segments of an ELF64 executable into the Ring-3 user arena
/// and transfers CPU execution to Ring-3 (`CPL=3`). Returns the process exit code.
pub fn load_and_exec(bytes: &[u8]) -> Result<i64, &'static str> {
    let info = parse(bytes)?;
    if info.entry < USER_CODE_BASE || info.entry >= USER_CODE_BASE + USER_CODE_SIZE {
        return Err("ELF entry point outside user code arena");
    }

    usermode::ensure_arena_mapped()?;
    usermode::clear_code_arena();

    for ph in &info.phdrs {
        if ph.p_type != PT_LOAD {
            continue;
        }
        if ph.p_memsz < ph.p_filesz {
            return Err("PT_LOAD memsz < filesz");
        }
        let seg_end = ph
            .p_vaddr
            .checked_add(ph.p_memsz)
            .ok_or("PT_LOAD address overflow")?;
        if ph.p_vaddr < USER_CODE_BASE || seg_end > USER_CODE_BASE + USER_CODE_SIZE {
            return Err("PT_LOAD segment outside user code arena");
        }
        let file_start = ph.p_offset as usize;
        let file_end = file_start
            .checked_add(ph.p_filesz as usize)
            .ok_or("PT_LOAD file offset overflow")?;
        if file_end > bytes.len() {
            return Err("PT_LOAD segment exceeds ELF file size");
        }
        unsafe {
            let dst = ph.p_vaddr as *mut u8;
            core::ptr::copy_nonoverlapping(bytes[file_start..file_end].as_ptr(), dst, ph.p_filesz as usize);
            let bss_len = (ph.p_memsz - ph.p_filesz) as usize;
            if bss_len > 0 {
                core::ptr::write_bytes(dst.add(ph.p_filesz as usize), 0, bss_len);
            }
        }
    }

    Ok(usermode::run_user_code(info.entry))
}

/// Builds a minimal, standards-compliant 64-bit ELF64 `ET_EXEC` binary loaded at `USER_CODE_BASE`.
pub fn build_user_elf(segment_bytes: &[u8]) -> Vec<u8> {
    let seg_offset = (EHDR_SIZE + PHDR_SIZE) as u64; // 120
    let seg_len = segment_bytes.len() as u64;
    let mut elf = Vec::with_capacity(seg_offset as usize + segment_bytes.len());

    // Elf64_Ehdr (64 bytes)
    elf.extend_from_slice(&ELF_MAGIC);
    elf.push(ELFCLASS64);
    elf.push(ELFDATA2LSB);
    elf.push(1); // EV_CURRENT
    elf.push(0); // ELFOSABI_NONE
    elf.extend_from_slice(&[0u8; 8]); // padding
    elf.extend_from_slice(&ET_EXEC.to_le_bytes());
    elf.extend_from_slice(&EM_X86_64.to_le_bytes());
    elf.extend_from_slice(&1u32.to_le_bytes()); // e_version
    elf.extend_from_slice(&USER_CODE_BASE.to_le_bytes()); // e_entry
    elf.extend_from_slice(&(EHDR_SIZE as u64).to_le_bytes()); // e_phoff
    elf.extend_from_slice(&0u64.to_le_bytes()); // e_shoff
    elf.extend_from_slice(&0u32.to_le_bytes()); // e_flags
    elf.extend_from_slice(&(EHDR_SIZE as u16).to_le_bytes()); // e_ehsize
    elf.extend_from_slice(&(PHDR_SIZE as u16).to_le_bytes()); // e_phentsize
    elf.extend_from_slice(&1u16.to_le_bytes()); // e_phnum
    elf.extend_from_slice(&0u16.to_le_bytes()); // e_shentsize
    elf.extend_from_slice(&0u16.to_le_bytes()); // e_shnum
    elf.extend_from_slice(&0u16.to_le_bytes()); // e_shstrndx

    // Elf64_Phdr (56 bytes) — PT_LOAD R|W|X at USER_CODE_BASE
    elf.extend_from_slice(&PT_LOAD.to_le_bytes());
    elf.extend_from_slice(&7u32.to_le_bytes()); // PF_R | PF_W | PF_X
    elf.extend_from_slice(&seg_offset.to_le_bytes());
    elf.extend_from_slice(&USER_CODE_BASE.to_le_bytes()); // p_vaddr
    elf.extend_from_slice(&USER_CODE_BASE.to_le_bytes()); // p_paddr
    elf.extend_from_slice(&seg_len.to_le_bytes()); // p_filesz
    elf.extend_from_slice(&seg_len.to_le_bytes()); // p_memsz
    elf.extend_from_slice(&0x1000u64.to_le_bytes()); // p_align

    elf.extend_from_slice(segment_bytes);
    elf
}

/// Builds `/bin/hello.elf`: genuine Ring-3 x86_64 machine code that executes:
///   1. SYS_WRITE("Hello from Ring-3 ELF64 usermode!\n") via `int 0x80`
///   2. SYS_GETPID() via `int 0x80`
///   3. SYS_EXIT(0) via `int 0x80`
pub fn build_hello_elf() -> Vec<u8> {
    let msg = b"Hello from Ring-3 ELF64 usermode!\n";
    let msg_addr = USER_CODE_BASE + 0x100;
    let mbox = USER_SHARED_PAGE;

    let mut code: Vec<u8> = Vec::new();
    // mov rbx, USER_SHARED_PAGE
    code.extend_from_slice(&[0x48, 0xBB]);
    code.extend_from_slice(&mbox.to_le_bytes());

    // SYS_WRITE (num = 1, arg0 = msg_addr, arg1 = msg.len())
    // mov qword ptr [rbx + 0], 1
    code.extend_from_slice(&[0x48, 0xC7, 0x03, 0x01, 0x00, 0x00, 0x00]);
    // mov rax, msg_addr ; mov [rbx + 8], rax
    code.extend_from_slice(&[0x48, 0xB8]);
    code.extend_from_slice(&msg_addr.to_le_bytes());
    code.extend_from_slice(&[0x48, 0x89, 0x43, 0x08]);
    // mov qword ptr [rbx + 16], msg.len()
    code.extend_from_slice(&[0x48, 0xC7, 0x43, 0x10]);
    code.extend_from_slice(&(msg.len() as u32).to_le_bytes());
    // int 0x80
    code.extend_from_slice(&[0xCD, 0x80]);

    // SYS_GETPID (num = 2, arg0 = 0, arg1 = 0)
    code.extend_from_slice(&[0x48, 0xC7, 0x03, 0x02, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0x48, 0xC7, 0x43, 0x08, 0x00, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0x48, 0xC7, 0x43, 0x10, 0x00, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0xCD, 0x80]);

    // SYS_EXIT (num = 0, arg0 = 0, arg1 = 0)
    code.extend_from_slice(&[0x48, 0xC7, 0x03, 0x00, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0x48, 0xC7, 0x43, 0x08, 0x00, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0x48, 0xC7, 0x43, 0x10, 0x00, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0xCD, 0x80]);

    // Fallback spin (unreachable)
    code.extend_from_slice(&[0xEB, 0xFE]);

    assert!(code.len() <= 0x100);
    code.resize(0x100, 0x90); // NOP pad to 0x100
    code.extend_from_slice(msg);

    build_user_elf(&code)
}

/// Builds `/bin/fault.elf`: intentionally executes privileged `cli` in Ring-3 (`CPL=3`)
/// to trigger `#GP` and prove hardware privilege isolation returns cleanly to Ring-0.
pub fn build_fault_elf() -> Vec<u8> {
    let code = [0xFAu8, 0xEB, 0xFE]; // cli; jmp $
    build_user_elf(&code)
}
