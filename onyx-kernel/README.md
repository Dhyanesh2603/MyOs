# Onyx Kernel

A bare-metal `#![no_std]`, `#![no_main]` x86_64 operating system written from scratch in Rust — featuring **Ring-3 (`CPL=3`) usermode**, an **ELF64 binary loader**, **hardware privilege fault isolation**, an **ATA PIO disk driver**, and a persistent **`OnyxFS` (`ONYXFS01`)** block filesystem — living alongside the Onyx OS web desktop in `d:\MyOs\onyx-kernel`.

**Status:** `v0.3.0` — Live-verified across **3 QEMU 6.2.0 boots** (BIOS + cold-reboot disk persistence + UEFI/OVMF), **`10/10` Ring-0 + Ring-3 `ktest` PASSED**, **16/16 automated checks PASSED**, zero panics.

## Architecture

```text
+--------------------------------------------------------------------+
| Ring-3 Usermode (CPL=3) — PML4[64] @ 0x0000_2000_0000_0000         |
| /bin/hello.elf (int 0x80 write/getpid/exit) | /bin/fault.elf (#GP) |
+---------------------------------+----------------------------------+
| Interactive Kernel Shell (Ring-0 async task; PS/2 + COM1 Serial)   |
| 37 commands: ktest, exec, elfinfo, diskinfo/format/write/cat/ls/rm |
+---------------------------------+----------------------------------+
| ELF64 Loader (elf.rs)           | Syscall Layer (DPL3 int 0x80)    |
| Ring-3 Fault Isolation (#GP/#PF)| Kernel Self-Tests (ktest 10/10)  |
+---------------------------------+----------------------------------+
| RamFS (in-memory VFS w/ Binary) | OnyxFS (ONYXFS01 persistent FS)  |
| Process Table (PID 0-2+)        | Async Executor (enable_and_hlt)  |
+--------------------------------------------------------------------+
| Hardware Drivers                                                   |
| ATA Primary Slave PIO (0x1F0/0x3F6) | CMOS RTC | PCI | PIT2 Spkr   |
| Linear Framebuffer + Pinned Status Bar | COM1 UART (0x3F8, IRQ4)   |
+--------------------------------------------------------------------+
| Memory Management                                                  |
| 2 MiB Kernel Heap (linked_list_allocator @ 0x4444_4444_0000)       |
| 4-Level Paging (OffsetPageTable / CR3) + Dynamic User Page Mapper  |
+--------------------------------------------------------------------+
| CPU & Interrupts                                                   |
| GDT + TSS (Ring-0/3 + IST0 + RSP0) | IDT + 8259 PIC (IRQ32/33/36)  |
+--------------------------------------------------------------------+
| bootloader_api 0.11 (UEFI & BIOS Bootable Disk Images)             |
+--------------------------------------------------------------------+
```

## Directory Layout

- `kernel/` — Ring-0/Ring-3 `#![no_std]` Rust kernel (`x86_64-unknown-none`)
  - `src/main.rs` — Entry point, `Mapping::Dynamic` bootloader config, boot sequence, panic handler
  - `src/gdt.rs` — Ring-0 + Ring-3 GDT segments and TSS with 20 KiB `IST0` double-fault stack + 20 KiB `RSP0` syscall stack
  - `src/interrupts.rs` — IDT exceptions, dual 8259 PIC (`IRQ32`/`33`/`36`), DPL3 `int 0x80` gate, and Ring-3 `#GP`/`#PF`/`#UD` fault isolation
  - `src/memory.rs` — `OffsetPageTable` (CR3), `BootInfoFrameAllocator`, and dynamic `map_user_pages()` manager
  - `src/allocator.rs` — 2 MiB kernel heap mapped at `0x4444_4444_0000`
  - `src/usermode.rs` — `iretq` Ring-3 launcher (`USER_CODE_BASE`, `USER_SHARED_PAGE`, `USER_STACK_BASE`) + clean `InterruptStackFrame` return to Ring-0
  - `src/syscall.rs` — `int 0x80` syscall dispatch (`SYS_EXIT`, `SYS_WRITE`, `SYS_GETPID`, `SYS_UPTIME`, `SYS_MEMINFO`, `SYS_TIME_EPOCH`) with user pointer validation
  - `src/elf.rs` — ELF64 `ET_EXEC` / `EM_X86_64` parser, loader, and embedded builders for `/bin/hello.elf` and `/bin/fault.elf`
  - `src/ata.rs` — Primary IDE ATA PIO driver targeting Primary Slave (`0x1F0..0x1F7`, `0x3F6`, LBA28 read/write/flush)
  - `src/diskfs.rs` — Persistent `OnyxFS` (`ONYXFS01`) block filesystem (superblock LBA 0, 32-entry table LBA 1..4, fixed 8-sector / 4 KiB slots LBA 5+)
  - `src/rtc.rs`, `src/pci.rs`, `src/speaker.rs`, `src/serial.rs`, `src/framebuffer.rs` — Hardware drivers and pinned-status-bar framebuffer console
  - `src/fs.rs` — Hierarchical RamFS supporting both text files and `FsNode::Binary` ELF executables
  - `src/process.rs` — Kernel process table (PID 0–2+ with IRQ-safe timer tick accounting)
  - `src/ktest.rs` — 10-test Ring-0 + Ring-3 self-test suite
  - `src/task/` — Cooperative async `Executor`, `Task`, and unified PS/2 + COM1 `InputStream`
  - `src/shell.rs` — Interactive Ring-0 shell (37 built-in commands + arrow-key history)
- `builder/` — Host Rust tool (`onyx-builder`) generating `onyx-uefi.img`, `onyx-bios.img`, and 16 MiB `onyx-data.img`
- `.gitignore` — Excludes `kernel/target/`, `builder/target/`, and `dist/`

## Build & Run

```powershell
cd d:\MyOs\onyx-kernel\builder
cargo run --release
```

Outputs:
- `d:\MyOs\onyx-kernel\dist\onyx-uefi.img` (2.06 MiB)
- `d:\MyOs\onyx-kernel\dist\onyx-bios.img` (2.47 MiB)
- `d:\MyOs\onyx-kernel\dist\onyx-data.img` (16.00 MiB persistent ATA disk)

Boot in QEMU (WSL `Ubuntu-22.04` with `qemu-system-x86` + `ovmf`):

```powershell
# BIOS + persistent ATA disk
wsl -d Ubuntu-22.04 -- qemu-system-x86_64 `
  -drive format=raw,file=/mnt/d/MyOs/onyx-kernel/dist/onyx-bios.img,index=0,media=disk `
  -drive format=raw,file=/mnt/d/MyOs/onyx-kernel/dist/onyx-data.img,index=1,media=disk `
  -display none -serial stdio -no-reboot -m 256M

# UEFI (OVMF) + persistent ATA disk
wsl -d Ubuntu-22.04 -- qemu-system-x86_64 `
  -bios /usr/share/ovmf/OVMF.fd `
  -drive format=raw,file=/mnt/d/MyOs/onyx-kernel/dist/onyx-uefi.img,index=0,media=disk `
  -drive format=raw,file=/mnt/d/MyOs/onyx-kernel/dist/onyx-data.img,index=1,media=disk `
  -display none -serial stdio -no-reboot -m 256M
```

Or via `onyx-builder`:

```powershell
cd d:\MyOs\onyx-kernel\builder
cargo run --release -- --run --headless
cargo run --release -- --run --headless --uefi
```

## New v0.3.0 Shell Commands

| Command | Description |
| --- | --- |
| `elfinfo <path>` | Inspect ELF64 header, entry point, and `PT_LOAD` segments |
| `exec <path>` | Load and run an ELF64 executable in Ring-3 (`CPL=3`) |
| `diskinfo` | Show ATA Primary Slave model, capacity, and `OnyxFS` status |
| `diskformat` | Format ATA Primary Slave with `ONYXFS01` (32 slots x 4 KiB) |
| `diskls` | List persistent files on `OnyxFS` |
| `diskwrite <f> <text>` | Write a persistent file to ATA disk |
| `diskcat <file>` | Read a persistent file from ATA disk |
| `diskrm <file>` | Delete a persistent file from `OnyxFS` |

Plus all 29 v0.2.0 commands (`help`, `clear`, `uname`, `neofetch`, `uptime`, `date`, `meminfo`, `cpuinfo`, `lspci`, `syscall`, `ktest`, `beep`, `demo`, `ls`, `cd`, `pwd`, `cat`, `hexdump`, `mkdir`, `touch`, `write`, `rm`, `ps`, `spawn`, `kill`, `echo`, `color`, `reboot`, `shutdown`).
