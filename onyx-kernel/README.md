# Onyx Kernel v2.0.0

A complete bare-metal `#![no_std]` x86_64 operating system written from scratch in Rust, booting on both **Legacy BIOS** and **UEFI (OVMF)** with real hardware drivers, Ring-3 ELF64 user-space execution, a bidirectional Intel E1000 TCP/IP networking stack, an x86_64 multi-thread context-switching scheduler, a PS/2 mouse driver, and a double-buffered bare-metal graphical desktop environment.

## Architecture & Subsystems

| Subsystem | Implementation |
| --- | --- |
| **Boot & Memory** | `bootloader` 0.11 (BIOS + UEFI/OVMF), CR3 `OffsetPageTable`, 4 KiB frame allocator, **16 MiB kernel heap** (`0x4444_4444_0000`), MMIO uncached mapper |
| **Interrupts & CPU** | GDT + TSS (Ring-0/Ring-3 segments, IST0 double-fault stack, RSP0 syscall stack), IDT with Ring-3 fault isolation (`#DE`..`#XM`), chained 8259 PIC (IRQ0 timer, IRQ1 PS/2 keyboard, IRQ4 COM1 serial, IRQ12 PS/2 mouse) |
| **Ring-3 User Mode & ABI** | Hardware `iretq` CPL=0 -> CPL=3 transitions, ELF64 `ET_EXEC` `EM_X86_64` loader, **16-call `int 0x80` DPL=3 syscall ABI** (`SYS_EXIT`, `SYS_WRITE`, `SYS_GETPID`, `SYS_UPTIME`, `SYS_MEMINFO`, `SYS_TIME_EPOCH`, `SYS_SLEEP`, `SYS_FILE_READ`, `SYS_FILE_WRITE`, `SYS_SYSINFO`, `SYS_GETCHAR`, `SYS_YIELD`, `SYS_NET_PING`, `SYS_LIST_DIR`, `SYS_PROC_COUNT`, `SYS_FB_INFO`) |
| **Userland ELF64 Binaries** | `/bin/hello.elf`, `/bin/fault.elf` (Ring-3 `#GP` isolation), `/bin/bench.elf` (100 syscalls), `/bin/disktest.elf` (Ring-3 persistent disk write), `/bin/netping.elf` (Ring-3 live ICMP ping), `/bin/sysprobe.elf` (v2.0 syscalls) |
| **Networking (E1000)** | Intel 82540EM (`8086:100e`) BAR0 MMIO + IEEE 802.3 MII PHY auto-negotiation + **RX & TX DMA rings**, Ethernet, ARP cache & responder, IPv4 (RFC 1071 checksum), ICMP Echo Request/Reply (`ping`), UDP + RFC 1035 DNS A-record resolver (`dns`) |
| **Multitasking Scheduler** | Real x86_64 register & stack context switcher (`onyx_switch_context` in `global_asm!`), 16 KiB per-thread kernel stacks, priority round-robin scheduling, `sched`, `schedtest`, `/proc/sched` |
| **Storage & Unified VFS** | ATA Primary Slave PIO LBA28 driver + persistent `ONYXFS01` filesystem mounted at `/disk` alongside RamFS (`/`) and virtual ProcFS (`/proc`) |
| **Bare-Metal Graphics & Input** | Linear framebuffer console + double-buffered **Onyx Bare-Metal Graphical Desktop (`gui`)** with PS/2 auxiliary mouse driver (IRQ12), draggable floating windows (Terminal, System Monitor, File Explorer, E1000 Network Lab), top bar, and bottom dock |
| **Interactive Shell & Tools** | Multi-stage pipes (`a | b | c`), `>` / `>>` redirection, `$VAR` expansion, `sh` scripts, Tab autocomplete, history, interactive line editor (`edit`), live `top`, `df`, `arp`, `ping`, `dns`, `mouse`, `ktest` (20/20 tests) |

## Building & Running

```powershell
# Build release kernel + UEFI & BIOS bootable disk images
cd d:\MyOs\onyx-kernel\builder
cargo run --release
```

### Interactive Graphical Window (WSLg GTK + PS/2 Mouse + Serial)

```powershell
wsl -d Ubuntu-22.04 -- qemu-system-x86_64 `
  -drive format=raw,file=/mnt/d/MyOs/onyx-kernel/dist/onyx-bios.img,index=0,media=disk `
  -drive format=raw,file=/mnt/d/MyOs/onyx-kernel/dist/onyx-data.img,index=1,media=disk `
  -netdev user,id=net0 -device e1000,netdev=net0 `
  -display gtk -serial stdio -no-reboot -m 256M
```

Once booted, type `gui` to launch the bare-metal graphical desktop (or `ktest`, `ping 10.0.2.2`, `schedtest`, `top`, `edit /disk/note.txt`).

### Automated 3-Boot Verification Suite (30 Checks)

```powershell
python d:\MyOs\onyx-kernel\scripts\verify_qemu.py
```

Verifies BIOS boot, `20/20` `ktest`, real IPv4 ICMP ping, ARP cache, 3-thread x86_64 context switching, Ring-3 ELF64 binaries (`bench`, `disktest`, `netping`, `sysprobe`), multi-stage pipes, interactive `edit`, cold-reboot OnyxFS persistence, and UEFI/OVMF cross-boot ICMP ping + persistent storage reads.
