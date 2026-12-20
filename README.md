# Onyx OS Monorepo (`MyOs`)

This repository houses **two** complete, complementary operating system projects:

1. **Onyx OS Web Desktop (`src/`)** — A polished, hardware-accelerated browser desktop OS built with React 19, TypeScript, Tailwind CSS, Framer Motion, Web Audio API, and IndexedDB.
   - **Live Deployment:** [https://os-onyx.vercel.app](https://os-onyx.vercel.app)
2. **Onyx Kernel (`onyx-kernel/`, v1.0.0)** — A real bare-metal `#![no_std]`, `#![no_main]` **x86_64 operating system kernel written from scratch in Rust**, featuring Ring-3 (`CPL=3`) ELF64 usermode, hardware fault isolation, an ATA PIO disk driver with persistent `OnyxFS`, a unified VFS (`/`, `/disk`, `/proc`), an Intel E1000 Gigabit Ethernet NIC driver with real DMA ARP TX, named IPC pipes, a 10-syscall `int 0x80` ABI, and a piped/redirectable shell.
   - **Release Tag:** `onyx-kernel-v1.0.0` · **14/14 `ktest` PASSED** · **BIOS & UEFI/OVMF Verified in QEMU**

- **Repository:** [https://github.com/Dhyanesh2603/MyOs](https://github.com/Dhyanesh2603/MyOs)

---

## Project 1: Onyx Kernel (`onyx-kernel/`, v1.0.0)

See [`onyx-kernel/README.md`](onyx-kernel/README.md) for full architecture diagrams, module inventory, and command references.

### Key Capabilities
- **Bootloaders**: Both **BIOS (SeaBIOS)** and **UEFI (OVMF)** raw bootable disk images via `bootloader_api` v0.11
- **CPU & Protection**: GDT + TSS (`IST0` 20 KiB double-fault stack, `RSP0` 20 KiB Ring-0 syscall stack), IDT, dual 8259 PIC (`IRQ32` timer, `IRQ33` PS/2 keyboard, `IRQ36` COM1 serial)
- **Ring-3 (`CPL=3`) Usermode & ELF64**: Dynamic `USER_ACCESSIBLE` PML4[64] arena (`0x0000_2000_0000_0000`), `iretq` launcher, 10-syscall `int 0x80` ABI, `#GP`/`#PF`/`#UD` fault isolation, and 4 embedded ELF64 binaries (`/bin/hello.elf`, `/bin/fault.elf`, `/bin/bench.elf`, `/bin/disktest.elf`)
- **Storage & Unified VFS**: Primary Slave ATA PIO driver (`0x1F0`/`0x3F6`), persistent `OnyxFS` (`ONYXFS01`, 32 slots × 4 KiB), RamFS with binary nodes, and dynamic `/proc/*` live telemetry
- **Networking & IPC**: Intel E1000 (`8086:100e`) uncached PCI MMIO driver with DMA TX descriptor ring transmitting real 42-byte Ethernet ARP requests, plus named FIFO IPC pipes and `dmesg` ring-buffer logs
- **Console & Interactive Shell**: Linear framebuffer with pinned zero-alloc top status bar, unified PS/2 + COM1 serial input, `Tab` command autocomplete, `Ctrl+C` / `Ctrl+L`, arrow-key history, `;` chaining, `| grep/head/wc` pipes, `>`/`>>` redirection, `$VAR` expansion, and `sh /etc/init.sh` scripting

### Build & Verify Onyx Kernel

```powershell
# Build bare-metal kernel ELF + BIOS/UEFI/Data disk images
cd onyx-kernel\builder
cargo run --release

# Run the automated 3-boot QEMU verification suite (BIOS + Cold Reboot + UEFI/OVMF)
python ..\scripts\verify_qemu.py
```

---

## Project 2: Onyx OS Web Desktop (`src/`)

```text
+-----------------------------------------------------------------------+
|                            Onyx UI Shell                              |
|  Top Capsules | Launchpad | Desktop Grid | Dock | Control Center      |
|  Actionable Spotlight (Ctrl+K) | Copilot (Ctrl+J) | Shortcuts (Ctrl+/)|
+-----------------------------------+-----------------------------------+
                                    |
+-----------------------------------v-----------------------------------+
|                        Core Subsystem Layer                           |
|  WindowManager + Session Persistence | ProcessStore | Audio Mixer     |
|  IndexedDB POSIX VFS + Host Bridge | Personal OS Store | Theme Engine |
+-----------------------------------------------------------------------+
```

### Highlights
- **Appearance & Icon Packs**: Obsidian Dark Mode, polished Daylight Light Mode across shell chrome and guest apps, and multi-theme icon packs with **Monochrome (Nothing OS)** as the primary default.
- **Desktop Grid & Anti-Overlap Physics**: Strict `92×96` snap grid with live spring hover rearrangement so icons never overlap, plus Launchpad drag-and-drop pinning.
- **Window Compositor & Session Persistence**: 120 FPS floating window manager with Aero Snap, FancyZones, Mission Control, `ErrorBoundary` isolation, and automatic `localStorage` session restore on reload (`onyx_session_v1`).
- **Global Shortcuts (`Ctrl+/`)**: Searchable, categorized keyboard shortcut overlay.
- **Actionable Spotlight (`Ctrl+K`)**: Quick-capture `todo:`, `note:`, and `timer <N>m` commands plus live search across Personal OS tasks and missions.
- **Interactive Calendar Agenda**: Real month grid synced with Personal OS due dates, task completion toggles, and quick-add.
- **Onyx Copilot (`Ctrl+J`)**: Floating glass drawer with optional BYOK AI settings (Local Smart, OpenAI-compatible, or Gemini) and real OS tool execution.
- **Per-App Audio Mixer**: 5 independent channels (`master`, `music`, `ambient`, `sfx`, `games`) inside Control Center wired to Web Audio engines.
- **Browser & Cross-App VFS**: Persistent tabs, bookmarks bar, and searchable history in Onyx Browser; right-click **Open With...** in File Explorer (including image loading into Onyx Paint).
- **PWA Support**: Standalone installable web app manifest (`public/manifest.webmanifest`).

### Application Catalog

| Application | App ID | Category | Description |
| :--- | :--- | :--- | :--- |
| **Personal OS** | `personal-os` | Productivity | Command hub with Momentum engine, Tasks & Todos tab, Missions, Projects, Git visualizer, DSA tracker, Academics, and Knowledge Graph. |
| **Onyx Browser** | `browser` | Productivity | Multi-tab browser with persistent tabs, bookmarks bar, searchable history, and proxy/reader fallback. |
| **Files** | `file-explorer` | System | POSIX file manager with Quick Look (`Spacebar`), W3C host folder mounting, and right-click **Open With...** menus. |
| **Code Editor** | `code-editor` | Development | Monospaced editor with line gutter and sandboxed code runner. |
| **Terminal** | `terminal` | Development | `onyxsh` Unix pipeline shell with pipes (`|`), filters, `tree`, and Tab autocomplete. |
| **Settings** | `system-settings` | System | Appearance, Light/Dark themes, icon pack selector, desktop grid, typography, and accessibility. |
| **Activity Monitor** | `task-manager` | System | Process telemetry, memory tracking, and task termination. |
| **OnyxBoard** | `flowboard` | Productivity | Infinite vector whiteboard with sticky cards, shapes, bezier connectors, and freehand pen. |
| **Notes** | `notes` | Productivity | Markdown notebook with tags and live preview. |
| **Onyx Paint** | `paint` | Media | Full-page drawing studio with precision cursor tracking, flood fill, shapes, and VFS image loading. |
| **OnyxShot** | `flowshot` | Utilities | Screen capture and annotation studio. |
| **OnyxCam** | `flowcam` | Media | Webcam booth with live canvas shaders. |
| **Onyx Tape** | `flowtape` | Media | Dual-reel cassette recorder with ballistic VU meters and WebM export. |
| **Pocket Synth** | `synth` | Media | 2-octave polyphonic synth, 16-step sequencer, and CRT oscilloscope. |
| **Music Player** | `music` | Media | Procedural synth compositions with 60 FPS FFT visualizer. |
| **Gallery** | `gallery` | Media | Image browser with zoom, rotation, and slideshow mode. |
| **Onyx 2048** | `retro-2048` | Games | 4×4 sliding puzzle with smooth spring tile animations and high-score persistence. |
| **Onyx Sweeper** | `retro-sweeper` | Games | Classic Minesweeper with safe first clicks and flagging. |
| **Onyx Pong** | `cyber-pong` | Games | 2-player local/AI/P2P arcade pong. |
| **Onyx Snake Arena** | `snake-arena` | Games | 2-player Tron lightcycle snake grid battle. |
| **Onyx Connect 4** | `connect-four` | Games | Gravity grid strategy game with Minimax AI bot and P2P sync. |
| **Calculator** | `calculator` | Utilities | Arithmetic calculator with calculation tape. |
| **App Store** | `app-store` | Utilities | Package manager and custom web-app creator. |

### Run the Web Desktop Locally

```powershell
npm install
npm run dev
```
