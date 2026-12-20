# Onyx Kernel v1.0.0

A complete bare-metal `#![no_std]`, `#![no_main]` x86_64 operating system written from scratch in Rust — featuring **Ring-3 (`CPL=3`) usermode**, an **ELF64 binary loader**, **hardware privilege fault isolation**, **unified VFS** (`/` RamFS, `/disk` persistent ATA `OnyxFS`, `/proc` live telemetry), an **Intel E1000 Gigabit Ethernet NIC driver** with real DMA ARP TX, **named IPC pipes**, **kernel ring-buffer logging (`dmesg`)**, a **10-syscall `int 0x80` ABI**, and a **piped/redirectable interactive shell**.

**Release:** `v1.0.0` (tag: `onyx-kernel-v1.0.0`) — **19/19 live QEMU 6.2.0 checks PASSED**, **`14/14` Ring-0 + Ring-3 + Hardware `ktest` PASSED**, cold-reboot persistence proven across **BIOS and UEFI/OVMF**, zero panics.

## Architecture

```text
+----------------------------------------------------------------------+
| Ring-3 Usermode (CPL=3) — PML4[64] @ 0x0000_2000_0000_0000           |
| /bin/hello.elf | /bin/fault.elf (#GP) | /bin/bench.elf | disktest.elf|
+---------------------------------+------------------------------------+
| Interactive Shell v1.0.0 (Ring-0 async; PS/2 + COM1 Serial)          |
| Pipes (grep/head/wc) | > / >> | ; | $VAR | sh /etc/init.sh | calc    |
+---------------------------------+------------------------------------+
| Unified VFS (vfs.rs)            | Syscall Layer (10-call int 0x80)   |
| / RamFS | /disk OnyxFS | /proc  | Named IPC Pipes (ipc.rs) | dmesg   |
+---------------------------------+------------------------------------+
| Hardware Drivers                                                     |
| Intel E1000 NIC (8086:100e MMIO, DMA TX ARP) | ATA PIO Primary Slave |
| CMOS RTC (0x70/0x71) | PCI Scanner | PIT2 Speaker | COM1 UART (IRQ4) |
| Linear Framebuffer + Pinned 24px Status Bar + Output Capture Engine  |
+----------------------------------------------------------------------+
| Memory & CPU                                                         |
| 2 MiB Kernel Heap (@ 0x4444_4444_0000) | 4-Level Paging + MMIO Map   |
| GDT + TSS (Ring-0/3 + IST0 + RSP0) | IDT + Dual 8259 PIC (32/33/36)  |
+----------------------------------------------------------------------+
| bootloader_api 0.11 (UEFI/OVMF & BIOS Bootable Disk Images)          |
+----------------------------------------------------------------------+
```

## Module Map (`d:\MyOs\onyx-kernel\kernel\src\`)

- **Core & Interrupts**: `main.rs`, `gdt.rs`, `interrupts.rs`, `memory.rs` (`OffsetPageTable` + `map_user_pages` + `map_mmio_pages` + `translate_addr`), `allocator.rs` (2 MiB heap + `is_initialized()` guard), `dmesg.rs`
- **Ring-3 & Syscalls**: `usermode.rs` (`iretq` transition & return), `syscall.rs` (10-syscall `int 0x80` ABI: `SYS_EXIT`..`SYS_SYSINFO`), `elf.rs` (`ET_EXEC`/`EM_X86_64` loader + 4 embedded ELF64 binaries)
- **Storage & Unified VFS**: `ata.rs` (Primary Slave IDE PIO), `diskfs.rs` (`ONYXFS01` persistent filesystem), `fs.rs` (RamFS w/ `FsNode::Binary` + `/etc/init.sh`), `vfs.rs` (unified `/`, `/disk`, `/proc` dispatcher)
- **Networking, IPC & Processes**: `net.rs` (Intel E1000 `8086:100e` MMIO + TX DMA ring + ARP request), `ipc.rs` (named message pipes), `process.rs` (`ppid`, `priority`, `renice`, IRQ-safe tick accounting)
- **Drivers, Console & Shell**: `rtc.rs`, `pci.rs`, `speaker.rs`, `serial.rs`, `framebuffer.rs` (pinned status bar + capture buffer for pipes/redirection), `task/`, `ktest.rs` (14 tests), `shell.rs`

## Build & Run

```powershell
cd d:\MyOs\onyx-kernel\builder
cargo run --release
```

Produces `dist/onyx-uefi.img` (2.06 MiB), `dist/onyx-bios.img` (2.47 MiB), and `dist/onyx-data.img` (16.00 MiB).

Boot in QEMU (WSL `Ubuntu-22.04` with `qemu-system-x86` + `ovmf`):

```powershell
# BIOS + persistent ATA disk + Intel E1000 NIC
wsl -d Ubuntu-22.04 -- qemu-system-x86_64 `
  -drive format=raw,file=/mnt/d/MyOs/onyx-kernel/dist/onyx-bios.img,index=0,media=disk `
  -drive format=raw,file=/mnt/d/MyOs/onyx-kernel/dist/onyx-data.img,index=1,media=disk `
  -netdev user,id=net0 -device e1000,netdev=net0 `
  -display none -serial stdio -no-reboot -m 256M

# UEFI (OVMF) + persistent ATA disk + Intel E1000 NIC
wsl -d Ubuntu-22.04 -- qemu-system-x86_64 `
  -bios /usr/share/ovmf/OVMF.fd `
  -drive format=raw,file=/mnt/d/MyOs/onyx-kernel/dist/onyx-uefi.img,index=0,media=disk `
  -drive format=raw,file=/mnt/d/MyOs/onyx-kernel/dist/onyx-data.img,index=1,media=disk `
  -netdev user,id=net0 -device e1000,netdev=net0 `
  -display none -serial stdio -no-reboot -m 256M
```

## Shell v1.0.0 Highlights

- **Piping & Redirection**: `lspci | grep Intel`, `dmesg | head 5`, `cat /proc/meminfo | wc`, `uname > /disk/ver.txt`, `echo ok >> /disk/ver.txt`
- **Chaining, Scripting & Env**: `cd /disk ; ls`, `export FOO=bar ; echo $FOO`, `sh /etc/init.sh`
- **Networking**: `netinfo`, `ping 10.0.2.2`
- **Ring-3 ELF64**: `elfinfo /bin/hello.elf`, `exec /bin/hello.elf`, `exec /bin/fault.elf`, `exec /bin/bench.elf`, `exec /bin/disktest.elf`
- **Unified VFS & Disk**: `ls /`, `tree /`, `cat /proc/version`, `stat /disk/ring3.txt`, `cp`, `hexdump`, `diskinfo`, `diskformat`, `diskls`, `diskwrite`, `diskcat`, `diskrm`
- **IPC, Procs & Self-Tests**: `pipe create|send|recv|ls`, `ps`, `spawn`, `renice <pid> <0|1|2>`, `kill`, `ktest` (14/14), `dmesg`, `calc`, `man`, `beep`, `demo`, `color`, `reboot`, `shutdown`
