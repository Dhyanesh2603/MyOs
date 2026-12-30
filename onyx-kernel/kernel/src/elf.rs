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
        b[off], b[off + 1], b[off + 2], b[off + 3], b[off + 4], b[off + 5], b[off + 6], b[off + 7],
    ])
}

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
    const MAX_PHDRS: usize = 64;
    if phnum > MAX_PHDRS {
        return Err("too many ELF program headers");
    }
    if phnum > 0 {
        let table_bytes = phnum
            .checked_mul(phentsize)
            .ok_or("program header table size overflow")?;
        if phoff > bytes.len() || table_bytes > bytes.len() - phoff {
            return Err("truncated ELF program header table");
        }
    }

    let mut phdrs = Vec::with_capacity(phnum);
    for i in 0..phnum {
        let entry_off = i
            .checked_mul(phentsize)
            .ok_or("program header offset overflow")?;
        let off = phoff
            .checked_add(entry_off)
            .ok_or("program header offset overflow")?;
        let end = off
            .checked_add(PHDR_SIZE)
            .ok_or("program header end overflow")?;
        if end > bytes.len() {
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

pub fn build_user_elf(segment_bytes: &[u8]) -> Vec<u8> {
    let seg_offset = (EHDR_SIZE + PHDR_SIZE) as u64;
    let seg_len = segment_bytes.len() as u64;
    let mut elf = Vec::with_capacity(seg_offset as usize + segment_bytes.len());

    elf.extend_from_slice(&ELF_MAGIC);
    elf.push(ELFCLASS64);
    elf.push(ELFDATA2LSB);
    elf.push(1);
    elf.push(0);
    elf.extend_from_slice(&[0u8; 8]);
    elf.extend_from_slice(&ET_EXEC.to_le_bytes());
    elf.extend_from_slice(&EM_X86_64.to_le_bytes());
    elf.extend_from_slice(&1u32.to_le_bytes());
    elf.extend_from_slice(&USER_CODE_BASE.to_le_bytes());
    elf.extend_from_slice(&(EHDR_SIZE as u64).to_le_bytes());
    elf.extend_from_slice(&0u64.to_le_bytes());
    elf.extend_from_slice(&0u32.to_le_bytes());
    elf.extend_from_slice(&(EHDR_SIZE as u16).to_le_bytes());
    elf.extend_from_slice(&(PHDR_SIZE as u16).to_le_bytes());
    elf.extend_from_slice(&1u16.to_le_bytes());
    elf.extend_from_slice(&0u16.to_le_bytes());
    elf.extend_from_slice(&0u16.to_le_bytes());
    elf.extend_from_slice(&0u16.to_le_bytes());

    elf.extend_from_slice(&PT_LOAD.to_le_bytes());
    elf.extend_from_slice(&7u32.to_le_bytes());
    elf.extend_from_slice(&seg_offset.to_le_bytes());
    elf.extend_from_slice(&USER_CODE_BASE.to_le_bytes());
    elf.extend_from_slice(&USER_CODE_BASE.to_le_bytes());
    elf.extend_from_slice(&seg_len.to_le_bytes());
    elf.extend_from_slice(&seg_len.to_le_bytes());
    elf.extend_from_slice(&0x1000u64.to_le_bytes());

    elf.extend_from_slice(segment_bytes);
    elf
}

fn emit_mov_rbx_mbox(code: &mut Vec<u8>) {
    code.extend_from_slice(&[0x48, 0xBB]);
    code.extend_from_slice(&USER_SHARED_PAGE.to_le_bytes());
}

fn emit_syscall(code: &mut Vec<u8>, num: u32, arg0: u64, arg1: u32) {
    code.extend_from_slice(&[0x48, 0xC7, 0x03]);
    code.extend_from_slice(&num.to_le_bytes());
    code.extend_from_slice(&[0x48, 0xB8]);
    code.extend_from_slice(&arg0.to_le_bytes());
    code.extend_from_slice(&[0x48, 0x89, 0x43, 0x08]);
    code.extend_from_slice(&[0x48, 0xC7, 0x43, 0x10]);
    code.extend_from_slice(&arg1.to_le_bytes());
    code.extend_from_slice(&[0xCD, 0x80]);
}

/// `/bin/hello.elf`: SYS_WRITE + SYS_GETPID + SYS_EXIT(0) in Ring-3.
pub fn build_hello_elf() -> Vec<u8> {
    let msg = b"Hello from Ring-3 ELF64 usermode!\n";
    let msg_addr = USER_CODE_BASE + 0x100;
    let mut code = Vec::new();
    emit_mov_rbx_mbox(&mut code);
    emit_syscall(&mut code, 1, msg_addr, msg.len() as u32);
    emit_syscall(&mut code, 2, 0, 0);
    emit_syscall(&mut code, 0, 0, 0);
    code.extend_from_slice(&[0xEB, 0xFE]);
    code.resize(0x100, 0x90);
    code.extend_from_slice(msg);
    build_user_elf(&code)
}

/// `/bin/fault.elf`: Executes privileged `cli` in CPL=3 to trigger isolated `#GP`.
pub fn build_fault_elf() -> Vec<u8> {
    let code = [0xFAu8, 0xEB, 0xFE];
    build_user_elf(&code)
}

/// `/bin/bench.elf`: Executes 100 real Ring-3 -> Ring-0 `SYS_GETPID` (`int 0x80`) syscalls in a loop.
pub fn build_bench_elf() -> Vec<u8> {
    let msg = b"Ring-3 bench: 100 syscalls completed!\n";
    let msg_addr = USER_CODE_BASE + 0x100;
    let mut code = Vec::new();
    emit_mov_rbx_mbox(&mut code);
    // mov rcx, 100
    code.extend_from_slice(&[0x48, 0xC7, 0xC1, 0x64, 0x00, 0x00, 0x00]);
    // loop_start:
    let loop_start = code.len();
    emit_syscall(&mut code, 2, 0, 0);
    // dec rcx ; jnz loop_start
    code.extend_from_slice(&[0x48, 0xFF, 0xC9]);
    let rel = (loop_start as isize) - ((code.len() + 2) as isize);
    code.extend_from_slice(&[0x75, rel as u8]);
    // SYS_WRITE + SYS_EXIT(0)
    emit_syscall(&mut code, 1, msg_addr, msg.len() as u32);
    emit_syscall(&mut code, 0, 0, 0);
    code.extend_from_slice(&[0xEB, 0xFE]);
    assert!(code.len() <= 0x100);
    code.resize(0x100, 0x90);
    code.extend_from_slice(msg);
    build_user_elf(&code)
}

/// `/bin/disktest.elf`: Ring-3 ELF64 binary writing directly to persistent `/disk/ring3.txt` via `SYS_FILE_WRITE`.
pub fn build_disktest_elf() -> Vec<u8> {
    let path = b"/disk/ring3.txt";
    let payload = b"Written from Ring-3 ELF64!\n";
    let msg = b"Ring-3 disktest: wrote /disk/ring3.txt\n";

    let path_addr = USER_CODE_BASE + 0x100;
    let payload_addr = USER_CODE_BASE + 0x140;
    let msg_addr = USER_CODE_BASE + 0x180;

    let mut code = Vec::new();
    emit_mov_rbx_mbox(&mut code);
    // Store payload_ptr at [rbx + 32] and payload_len at [rbx + 40]
    code.extend_from_slice(&[0x48, 0xB8]);
    code.extend_from_slice(&payload_addr.to_le_bytes());
    code.extend_from_slice(&[0x48, 0x89, 0x43, 0x20]);
    code.extend_from_slice(&[0x48, 0xC7, 0x43, 0x28]);
    code.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    // SYS_FILE_WRITE (num = 8, arg0 = path_addr, arg1 = path.len())
    emit_syscall(&mut code, 8, path_addr, path.len() as u32);
    // SYS_WRITE (num = 1, arg0 = msg_addr, arg1 = msg.len())
    emit_syscall(&mut code, 1, msg_addr, msg.len() as u32);
    // SYS_EXIT(0)
    emit_syscall(&mut code, 0, 0, 0);
    code.extend_from_slice(&[0xEB, 0xFE]);

    assert!(code.len() <= 0x100);
    code.resize(0x100, 0x90);
    code.extend_from_slice(path);
    code.resize(0x140, 0x00);
    code.extend_from_slice(payload);
    code.resize(0x180, 0x00);
    code.extend_from_slice(msg);
    build_user_elf(&code)
}

/// `/bin/netping.elf`: Ring-3 ELF64 binary sending a live ICMP ping to 10.0.2.2 via `SYS_NET_PING` (12).
/// Exits with 0 if ICMP Echo Reply received, or 1 on timeout/error.
pub fn build_netping_elf() -> Vec<u8> {
    let ok_msg = b"Ring-3 netping: ICMP Echo Reply received from 10.0.2.2!\n";
    let fail_msg = b"Ring-3 netping: ICMP ping failed!\n";

    let ok_addr = USER_CODE_BASE + 0x100;
    let fail_addr = USER_CODE_BASE + 0x160;

    let mut code = Vec::new();
    emit_mov_rbx_mbox(&mut code);
    // SYS_NET_PING (num=12, arg0=0x0A00_0202 (10.0.2.2), arg1=seq 7)
    emit_syscall(&mut code, 12, 0x0A00_0202, 7);
    // mov rax, [rbx + 24]  (mbox.result)
    code.extend_from_slice(&[0x48, 0x8B, 0x43, 0x18]);
    // cmp rax, -1 (0xFFFFFFFFFFFFFFFF)
    code.extend_from_slice(&[0x48, 0x83, 0xF8, 0xFF]);
    // je fail_branch (patched below)
    code.extend_from_slice(&[0x74, 0x00]);
    let je_patch = code.len() - 1;

    // Success branch: SYS_WRITE(ok_msg) + SYS_EXIT(0)
    emit_syscall(&mut code, 1, ok_addr, ok_msg.len() as u32);
    emit_syscall(&mut code, 0, 0, 0);

    // Patch je offset to fail branch
    let fail_start = code.len();
    code[je_patch] = (fail_start - (je_patch + 1)) as u8;

    // Fail branch: SYS_WRITE(fail_msg) + SYS_EXIT(1)
    emit_syscall(&mut code, 1, fail_addr, fail_msg.len() as u32);
    emit_syscall(&mut code, 0, 1, 0);
    code.extend_from_slice(&[0xEB, 0xFE]);

    assert!(code.len() <= 0x100);
    code.resize(0x100, 0x90);
    code.extend_from_slice(ok_msg);
    code.resize(0x160, 0x00);
    code.extend_from_slice(fail_msg);
    build_user_elf(&code)
}

/// `/bin/sysprobe.elf`: Ring-3 ELF64 program exercising v2.0 syscalls (YIELD, PROC_COUNT, FB_INFO, SYSINFO).
pub fn build_sysprobe_elf() -> Vec<u8> {
    let msg = b"Ring-3 sysprobe: YIELD + PROC_COUNT + FB_INFO + SYSINFO OK!\n";
    let msg_addr = USER_CODE_BASE + 0x100;

    let mut code = Vec::new();
    emit_mov_rbx_mbox(&mut code);
    emit_syscall(&mut code, 11, 0, 0); // SYS_YIELD
    emit_syscall(&mut code, 14, 0, 0); // SYS_PROC_COUNT
    emit_syscall(&mut code, 15, 0, 0); // SYS_FB_INFO
    emit_syscall(&mut code, 9, 0, 0);  // SYS_SYSINFO
    emit_syscall(&mut code, 1, msg_addr, msg.len() as u32);
    emit_syscall(&mut code, 0, 0, 0);
    code.extend_from_slice(&[0xEB, 0xFE]);

    assert!(code.len() <= 0x100);
    code.resize(0x100, 0x90);
    code.extend_from_slice(msg);
    build_user_elf(&code)
}
