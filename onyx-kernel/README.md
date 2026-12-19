# Onyx Kernel

A bare-metal `#![no_std]`, `#![no_main]` x86_64 operating system kernel written from scratch in Rust, living alongside the Onyx OS web desktop in `d:\MyOs\onyx-kernel`.

**Status:** `v0.2.0` — Live-verified in QEMU 6.2.0 (both BIOS and UEFI/OVMF boot to prompt; `7/7` Ring-0 `ktest` self-tests passed with zero panics).

## Architecture

```text
+--------------------------------------------------------------------+
| Interactive Kernel Shell (async task; PS/2 + COM1 Serial input)    |
| help | neofetch | ktest | date | lspci | syscall | hexdump | demo  |
+---------------------------------+----------------------------------+
| Syscall Layer (int 0x80)        | Kernel Self-Tests (ktest 7/7)    |
| RamFS (in-memory VFS)           | Process Table (PID 0-2+)         |
+---------------------------------+----------------------------------+
| Async Executor (Waker + ArrayQueue + enable_and_hlt idle sleep)    |
| Unified InputStream (PS/2 Scancode IRQ33 + COM1 Serial IRQ36)      |
+--------------------------------------------------------------------+
| Hardware Drivers                                                   |
| CMOS RTC (0x70/0x71) | PCI Scanner (0xCF8/0xCFC) | PIT2 Speaker    |
| Linear Framebuffer + Pinned Status Bar | COM1 UART (0x3F8)         |
+--------------------------------------------------------------------+
| Memory Management                                                  |
| 2 MiB Kernel Heap (linked_list_allocator @ 0x4444_4444_0000)       |
| 4-Level Paging (OffsetPageTable / CR3) + BootInfoFrameAllocator    |
+--------------------------------------------------------------------+
| CPU & Interrupts                                                   |
| GDT + TSS (20 KiB IST0) | IDT + Dual 8259 PIC (IRQ32/33/36)        |
+--------------------------------------------------------------------+
| bootloader_api 0.11 (UEFI & BIOS Bootable Disk Images)             |
+--------------------------------------------------------------------+
```

## Directory Layout

- `kernel/` — Ring-0 `#![no_std]` Rust kernel crate (`x86_64-unknown-none`)
  - `src/main.rs` — Entry point, bootloader configuration (`Mapping::Dynamic`), boot sequence, panic handler
  - `src/serial.rs` — Bidirectional 16550 UART serial driver (`COM1` / `0x3F8`, IRQ4 RX enabled)
  - `src/framebuffer.rs` — Linear pixel framebuffer console (RGB/BGR/U8, `font8x8`, pinned zero-alloc top status bar, viewport scrolling, color palettes, raw pixel graphics demo)
  - `src/gdt.rs` — Global Descriptor Table and Task State Segment with dedicated 20 KiB IST0 double-fault stack
  - `src/interrupts.rs` — IDT exception handlers, dual 8259 PIC (`IRQ32` timer, `IRQ33` PS/2 keyboard, `IRQ36` COM1 serial), and `int 0x80` syscall vector
  - `src/memory.rs` — `OffsetPageTable` initialization from `CR3` and `BootInfoFrameAllocator` with memory telemetry
  - `src/allocator.rs` — 2 MiB kernel heap mapped with `PRESENT | WRITABLE` flags at `0x4444_4444_0000`
  - `src/rtc.rs` — CMOS Real-Time Clock driver (`0x70`/`0x71`, double-read snapshot, BCD/12h decoding, Unix epoch calculation)
  - `src/pci.rs` — PCI configuration space bus scanner (`0xCF8`/`0xCFC`, buses `0..8`, multifunction detection)
  - `src/speaker.rs` — PIT Channel 2 PC speaker tone driver (`0x42`/`0x43`/`0x61`)
  - `src/syscall.rs` — Real `int 0x80` software interrupt syscall dispatch (`SYS_WRITE`, `SYS_GETPID`, `SYS_UPTIME`, `SYS_MEMINFO`, `SYS_TIME_EPOCH`)
  - `src/ktest.rs` — 7-test Ring-0 kernel self-test suite (`heap_alloc`, `int3_breakpoint`, `int80_syscall`, `ramfs_roundtrip`, `cmos_rtc`, `pci_enum`, `process_lifecycle`)
  - `src/task/` — Cooperative async `Executor`, `Task`, and unified PS/2 + Serial `InputStream` with ANSI arrow-key decoding
  - `src/fs.rs` — In-memory hierarchical RamFS seeded with `/etc/os-release`, `/etc/motd`, `/home/readme.txt`, `/bin`, `/tmp`
  - `src/process.rs` — Kernel process table tracking PID 0 (`idle`), PID 1 (`kernel-init`), PID 2 (`onyx-shell`), and spawned tasks
  - `src/shell.rs` — Interactive Ring-0 shell with 29 built-in commands and arrow-key command history
- `builder/` — Host Rust tool (`onyx-builder`) that builds the kernel ELF, packages BIOS/UEFI disk images, and launches QEMU (native or WSL fallback)
- `.gitignore` — Excludes `kernel/target/`, `builder/target/`, and `dist/`

## Prerequisites

- Rust `nightly-x86_64-pc-windows-gnullvm` with `rust-src`, `llvm-tools-preview`, and `x86_64-unknown-none`
- QEMU (`qemu-system-x86_64`) + OVMF (`ovmf`) — native on `PATH` or inside WSL `Ubuntu-22.04`

```powershell
rustup toolchain install nightly-x86_64-pc-windows-gnullvm --component rust-src,llvm-tools-preview
rustup target add x86_64-unknown-none --toolchain nightly-x86_64-pc-windows-gnullvm
```

## Build

Build the kernel ELF and generate both bootable UEFI and BIOS disk images:

```powershell
cd d:\MyOs\onyx-kernel\builder
cargo run --release
```

Outputs:
- `d:\MyOs\onyx-kernel\dist\onyx-uefi.img` (2.06 MiB / 2,162,688 bytes)
- `d:\MyOs\onyx-kernel\dist\onyx-bios.img` (2.47 MiB / 2,589,696 bytes)

## Boot in QEMU

Via WSL `Ubuntu-22.04` (verified on QEMU 6.2.0 + OVMF):

```powershell
# BIOS (headless serial console)
wsl -d Ubuntu-22.04 -- qemu-system-x86_64 -drive format=raw,file=/mnt/d/MyOs/onyx-kernel/dist/onyx-bios.img -display none -serial stdio -no-reboot -m 256M

# UEFI (OVMF firmware, headless serial console)
wsl -d Ubuntu-22.04 -- qemu-system-x86_64 -bios /usr/share/ovmf/OVMF.fd -drive format=raw,file=/mnt/d/MyOs/onyx-kernel/dist/onyx-uefi.img -display none -serial stdio -no-reboot -m 256M
```

Or via `onyx-builder`:

```powershell
cd d:\MyOs\onyx-kernel\builder
cargo run --release -- --run --headless
cargo run --release -- --run --headless --uefi
```

## Shell Commands (29 Built-ins)

| Command | Description |
| --- | --- |
| `help` | List all built-in commands |
| `clear` | Clear the console viewport (keeps pinned status bar) |
| `uname` | Print kernel version and architecture |
| `neofetch` | Display bare-metal system telemetry card |
| `uptime` | Print PIT timer ticks, IRQ count, syscall count, and uptime |
| `date` | Read live CMOS Real-Time Clock (UTC) and Unix epoch |
| `meminfo` | Print usable RAM, 4 KiB frame count, and 2 MiB heap usage |
| `cpuinfo` | Query live CPUID vendor, brand, and feature flags |
| `lspci` | Enumerate PCI configuration space devices |
| `syscall` | Exercise `int 0x80` software interrupt syscalls |
| `ktest` | Run the 7-test Ring-0 kernel self-test suite |
| `beep [hz] [ticks]` | Play a square-wave tone on PIT Channel 2 PC speaker |
| `demo` | Render raw framebuffer RGB spectrum and telemetry bars |
| `ls [path]` | List RamFS directory entries |
| `cd <path>` | Change working directory |
| `pwd` | Print current working directory |
| `cat <file>` | Read file contents |
| `hexdump <file>` | Dump file bytes in hex + ASCII |
| `mkdir <dir>` | Create a directory |
| `touch <file>` | Create an empty file |
| `write <file> <text>` | Write text to a file |
| `rm <path>` | Remove a file or empty directory |
| `ps` | List kernel processes and CPU ticks |
| `spawn <name>` | Spawn a tracked kernel task |
| `kill <pid>` | Terminate a user-spawned task (PID > 2) |
| `echo <text>` | Echo text to the console |
| `color <theme>` | Switch console palette (`obsidian`, `matrix`, `amber`, `cobalt`) |
| `reboot` | Reset system via the 8042 keyboard controller (`0x64` <- `0xFE`) |
| `shutdown` | Trigger QEMU ACPI poweroff (`0x604` <- `0x2000`) or halt |
