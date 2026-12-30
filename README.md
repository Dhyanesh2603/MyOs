# MyOs (Onyx OS Monorepo)

Monorepo containing two operating system projects:

1. **Onyx Kernel (`onyx-kernel/`, v1.0.0)** — Bare-metal `#![no_std]`, `#![no_main]` `x86_64` operating system kernel written in Rust. Release tag: `onyx-kernel-v1.0.0` (14/14 `ktest` passing, verified in QEMU under BIOS and UEFI/OVMF).
2. **Onyx OS Web Desktop (`src/`)** — Browser desktop environment built with React 19, TypeScript, Tailwind CSS, Framer Motion, Web Audio API, and IndexedDB. Live deployment: [https://os-onyx.vercel.app](https://os-onyx.vercel.app).

## Onyx Kernel (`onyx-kernel/`)

See [`onyx-kernel/README.md`](onyx-kernel/README.md) for architecture diagrams, module inventory, and shell command references.

### Subsystems
- **Boot**: BIOS (SeaBIOS) and UEFI (OVMF) raw bootable disk images via `bootloader_api` v0.11.
- **CPU & Interrupts**: GDT + TSS (`IST0` 20 KiB double-fault stack, `RSP0` 20 KiB Ring-0 syscall stack), IDT, dual 8259 PIC (`IRQ32` timer, `IRQ33` PS/2 keyboard, `IRQ36` COM1 serial).
- **Ring-3 Usermode & ELF64**: `USER_ACCESSIBLE` PML4[64] arena (`0x0000_2000_0000_0000`), `iretq` launcher, 10-syscall `int 0x80` ABI, `#GP`/`#PF`/`#UD` fault isolation, and 4 embedded ELF64 binaries (`/bin/hello.elf`, `/bin/fault.elf`, `/bin/bench.elf`, `/bin/disktest.elf`).
- **Storage & VFS**: Primary Slave ATA PIO driver (`0x1F0`/`0x3F6`), persistent `OnyxFS` (`ONYXFS01`, 32 slots x 4 KiB), RamFS with binary nodes, and dynamic `/proc/*` telemetry.
- **Networking & IPC**: Intel E1000 (`8086:100e`) uncached PCI MMIO driver with DMA TX descriptor ring transmitting 42-byte Ethernet ARP requests, named FIFO IPC pipes, and `dmesg` ring-buffer logs.
- **Console & Shell**: Linear framebuffer with pinned zero-alloc status bar, PS/2 + COM1 serial input, `Tab` autocomplete, `Ctrl+C`/`Ctrl+L`, history, `;` chaining, `| grep/head/wc` pipes, `>`/`>>` redirection, `$VAR` expansion, and `sh /etc/init.sh` scripting.

### Build & Verify

```powershell
# Build bare-metal kernel ELF and BIOS/UEFI/Data disk images
cd onyx-kernel\builder
cargo run --release

# Run automated 3-boot QEMU verification suite (BIOS + Cold Reboot + UEFI/OVMF)
python ..\scripts\verify_qemu.py
```

## Onyx OS Web Desktop (`src/`)

```text
+-----------------------------------------------------------------------+
|                            Onyx UI Shell                              |
|  Top Capsules | Launchpad | Desktop Grid | Dock | Control Center      |
|  Spotlight (Ctrl+K) | Copilot (Ctrl+J) | Shortcuts (Ctrl+/)           |
+-----------------------------------+-----------------------------------+
                                    |
+-----------------------------------v-----------------------------------+
|                        Core Subsystem Layer                           |
|  WindowManager + Session Persistence | ProcessStore | Audio Mixer     |
|  IndexedDB POSIX VFS + Host Bridge | Personal OS Store | Theme Engine |
+-----------------------------------------------------------------------+
```

### Core Features
- **Window Compositor & Session Persistence**: Floating window manager with Aero Snap, FancyZones, Mission Control, `ErrorBoundary` isolation, and `localStorage` session restore (`onyx_session_v1`).
- **Desktop & Shell**: `92x96` snap grid with anti-overlap rearrangement, Launchpad pinning, light/dark themes, icon packs, global shortcuts overlay (`Ctrl+/`), Spotlight (`Ctrl+K` with `todo:`, `note:`, `timer <N>m`), Copilot drawer (`Ctrl+J`, optional BYOK OpenAI-compatible or Gemini), and PWA manifest (`public/manifest.webmanifest`).
- **VFS & Audio**: IndexedDB-backed POSIX VFS with W3C host folder mounting and cross-app Open With support; 5-channel Web Audio mixer (`master`, `music`, `ambient`, `sfx`, `games`).

### Built-in Applications

| Application | App ID | Category | Description |
| :--- | :--- | :--- | :--- |
| Personal OS | `personal-os` | Productivity | Tasks, missions, projects, Git visualizer, DSA tracker, academics, and knowledge graph. |
| Onyx Browser | `browser` | Productivity | Multi-tab browser with persistent tabs, bookmarks, history, and reader fallback. |
| Files | `file-explorer` | System | POSIX file manager with Quick Look (`Spacebar`), host folder mounting, and Open With menus. |
| Code Editor | `code-editor` | Development | Monospaced editor with line gutter and sandboxed code runner. |
| Terminal | `terminal` | Development | `onyxsh` shell with pipes (`|`), filters, `tree`, and Tab autocomplete. |
| Settings | `system-settings` | System | Theme, icon pack, desktop grid, typography, and accessibility settings. |
| Activity Monitor | `task-manager` | System | Process telemetry, memory tracking, and task termination. |
| OnyxBoard | `flowboard` | Productivity | Infinite vector whiteboard with sticky cards, shapes, bezier connectors, and freehand pen. |
| Notes | `notes` | Productivity | Markdown notebook with tags and live preview. |
| Onyx Paint | `paint` | Media | Drawing canvas with flood fill, shapes, and VFS image loading. |
| OnyxShot | `flowshot` | Utilities | Screen capture and annotation tool. |
| OnyxCam | `flowcam` | Media | Webcam booth with live canvas shaders. |
| Onyx Tape | `flowtape` | Media | Audio recorder with VU meters and WebM export. |
| Pocket Synth | `synth` | Media | 2-octave polyphonic synth, 16-step sequencer, and oscilloscope. |
| Music Player | `music` | Media | Procedural synth playback with FFT visualizer. |
| Gallery | `gallery` | Media | Image browser with zoom, rotation, and slideshow. |
| Onyx 2048 | `retro-2048` | Games | 4x4 sliding puzzle with high-score persistence. |
| Onyx Sweeper | `retro-sweeper` | Games | Minesweeper with safe first clicks and flagging. |
| Onyx Pong | `cyber-pong` | Games | 2-player local/AI/P2P pong. |
| Onyx Snake Arena | `snake-arena` | Games | 2-player grid snake battle. |
| Onyx Connect 4 | `connect-four` | Games | Strategy game with Minimax AI and P2P sync. |
| Calculator | `calculator` | Utilities | Arithmetic calculator with tape. |
| App Store | `app-store` | Utilities | Package manager and custom web-app creator. |

### Run Locally

```powershell
npm install
npm run dev
```
