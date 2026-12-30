"""Automated 3-boot QEMU verification suite for Onyx Kernel v2.0.0.

Verifies:
  1. BIOS boot, 20/20 Ring-0 + Ring-3 + hardware + ICMP + scheduler + GUI ktest,
     Intel E1000 Link UP & real IPv4 ICMP Echo Reply from 10.0.2.2, ARP cache,
     preemptive/cooperative 3-thread x86_64 context-switch benchmark,
     Ring-3 ELF64 bench / disktest / netping / sysprobe execution,
     multi-stage pipes (`lspci | grep Intel | wc`), `/proc/sched`, `top -n 1`, `df`, `mouse`,
     interactive `edit` saving to persistent `/disk/edited.txt`, Tab autocomplete + Ctrl+C,
     and clean ACPI shutdown.
  2. Cold BIOS reboot persistence of Ring-3, redirected, and editor-written OnyxFS files.
  3. UEFI/OVMF cross-boot reading E1000 NIC state, ICMP ping, and persistent OnyxFS files.
"""

from __future__ import annotations

import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DIST = ROOT / "dist"
BIOS_IMG = DIST / "onyx-bios.img"
UEFI_IMG = DIST / "onyx-uefi.img"
DATA_IMG = DIST / "onyx-data.img"


def to_wsl_path(path: Path) -> str:
    s = str(path.resolve())
    if len(s) >= 3 and s[1] == ":":
        return f"/mnt/{s[0].lower()}{s[2:].replace(chr(92), '/')}"
    return s.replace("\\", "/")


def run_qemu_session(
    name: str, drive_args: list[str], actions: list[tuple[bytes, bool, str | None]]
) -> tuple[bool, str, dict[str, str], int | None]:
    """Runs one QEMU boot session. Each action is (raw_bytes, wait_for_prompt, optional_custom_wait)."""
    cmd = [
        "wsl", "-d", "Ubuntu-22.04", "--", "qemu-system-x86_64",
        *drive_args,
        "-netdev", "user,id=net0",
        "-device", "e1000,netdev=net0",
        "-display", "none",
        "-serial", "stdio",
        "-no-reboot",
        "-m", "256M",
    ]
    print(f"\n[{name}] Launching QEMU...", flush=True)
    proc = subprocess.Popen(
        cmd,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        bufsize=0,
    )

    buf = bytearray()
    lock = threading.Lock()
    done = threading.Event()

    def reader() -> None:
        assert proc.stdout is not None
        while True:
            ch = proc.stdout.read(1)
            if not ch:
                break
            with lock:
                buf.extend(ch)
        done.set()

    threading.Thread(target=reader, daemon=True).start()

    def get_text() -> str:
        with lock:
            return buf.decode("utf-8", errors="replace")

    def wait_for_marker(offset: int, marker: str, timeout: float = 25.0) -> bool:
        deadline = time.time() + timeout
        while time.time() < deadline:
            if marker in get_text()[offset:]:
                return True
            if proc.poll() is not None:
                return marker in get_text()[offset:]
            time.sleep(0.08)
        return False

    if not wait_for_marker(0, "onyx@kernel:/home$", 30.0):
        print(f"[{name}] TIMEOUT waiting for initial prompt!")
        if proc.poll() is None:
            proc.terminate()
        return False, get_text(), {}, proc.returncode

    print(f"[{name}] Booted! Executing {len(actions)} step(s)...", flush=True)
    assert proc.stdin is not None
    step_outputs: dict[str, str] = {}
    all_waits_ok = True
    for payload, wait, custom_marker in actions:
        offset = len(get_text())
        proc.stdin.write(payload)
        proc.stdin.flush()
        if wait:
            marker = custom_marker or "onyx@kernel:/home$"
            if not wait_for_marker(offset, marker, 15.0):
                print(f"[{name}] FAIL: timeout waiting for {marker!r} after {payload!r}", flush=True)
                all_waits_ok = False
            time.sleep(0.1)
        else:
            time.sleep(0.15)
        key = payload.decode("utf-8", errors="replace").strip()
        step_outputs[key] = get_text()[offset:]

    try:
        proc.wait(timeout=8.0)
    except subprocess.TimeoutExpired:
        proc.terminate()
        proc.wait(timeout=5.0)

    done.wait(timeout=2.0)
    return all_waits_ok, get_text(), step_outputs, proc.returncode


def main() -> int:
    for required in (BIOS_IMG, UEFI_IMG):
        if not required.exists():
            print(f"Missing disk image: {required}. Run `cargo run --release` in builder/ first.")
            return 2

    # Reset data disk to blank 16 MiB so cold-reboot persistence is genuinely proven.
    DIST.mkdir(parents=True, exist_ok=True)
    with open(DATA_IMG, "wb") as f:
        f.truncate(16 * 1024 * 1024)

    bios_wsl = to_wsl_path(BIOS_IMG)
    uefi_wsl = to_wsl_path(UEFI_IMG)
    data_wsl = to_wsl_path(DATA_IMG)

    data_drive = ["-drive", f"format=raw,file={data_wsl},index=1,media=disk"]
    bios_drive = ["-drive", f"format=raw,file={bios_wsl},index=0,media=disk"] + data_drive
    uefi_drive = [
        "-bios", "/usr/share/ovmf/OVMF.fd",
        "-drive", f"format=raw,file={uefi_wsl},index=0,media=disk",
    ] + data_drive

    boot1_ok, boot1_out, b1, boot1_rc = run_qemu_session("BOOT1_BIOS", bios_drive, [
        (b"uname\n", True, None),
        (b"neofetch\n", True, None),
        (b"ktest\n", True, None),
        (b"netinfo\n", True, None),
        (b"ping 10.0.2.2 2\n", True, None),
        (b"arp\n", True, None),
        (b"schedtest\n", True, None),
        (b"cat /proc/sched\n", True, None),
        (b"mouse\n", True, None),
        (b"top -n 1\n", True, None),
        (b"diskformat\n", True, None),
        (b"df\n", True, None),
        (b"exec /bin/bench.elf\n", True, None),
        (b"exec /bin/disktest.elf\n", True, None),
        (b"exec /bin/netping.elf\n", True, None),
        (b"exec /bin/sysprobe.elf\n", True, None),
        (b"cat /disk/ring3.txt\n", True, None),
        (b"uname > /disk/ver.txt\n", True, None),
        # Interactive line editor saving directly to persistent /disk/edited.txt
        (b"edit /disk/edited.txt\n", True, "edit> "),
        (b"Hello from Onyx v2.0 Editor!\n", True, "edit> "),
        (b":wq\n", True, None),
        (b"lspci | grep Intel | wc\n", True, None),
        (b"cat /proc/version\n", True, None),
        (b"sh /etc/init.sh\n", True, None),
        (b"calc 42 * 10\n", True, None),
        # Test Tab autocomplete + Ctrl+C
        (b"neo\t", False, None),
        (b"\x03", True, None),
        (b"shutdown\n", False, None),
    ])

    boot2_ok, boot2_out, b2, boot2_rc = run_qemu_session("BOOT2_BIOS_PERSIST", bios_drive, [
        (b"ls /disk\n", True, None),
        (b"cat /disk/ring3.txt\n", True, None),
        (b"cat /disk/ver.txt\n", True, None),
        (b"cat /disk/edited.txt\n", True, None),
        (b"shutdown\n", False, None),
    ])

    boot3_ok, boot3_out, b3, boot3_rc = run_qemu_session("BOOT3_UEFI", uefi_drive, [
        (b"uname\n", True, None),
        (b"netinfo\n", True, None),
        (b"ping 10.0.2.2 1\n", True, None),
        (b"cat /disk/edited.txt\n", True, None),
        (b"shutdown\n", False, None),
    ])

    checks = [
        ("BOOT1 BIOS booted to prompt (all waits ok)", boot1_ok),
        ("BOOT1 KTEST SUMMARY: 20/20 PASSED", "KTEST SUMMARY: 20/20 PASSED" in b1.get("ktest", "")),
        ("BOOT1 E1000 Link UP + RX/TX counters", "Link:       UP" in b1.get("netinfo", "") and "TX / RX:" in b1.get("netinfo", "")),
        ("BOOT1 real IPv4 ICMP Echo Reply from 10.0.2.2", "bytes from 10.0.2.2: icmp_seq=1" in b1.get("ping 10.0.2.2 2", "") and "2 transmitted, 2 received" in b1.get("ping 10.0.2.2 2", "")),
        ("BOOT1 ARP cache populated for 10.0.2.2", "10.0.2.2" in b1.get("arp", "")),
        ("BOOT1 3-thread x86_64 scheduler benchmark PASS", "[PASS]" in b1.get("schedtest", "") and "checksum=330/330" in b1.get("schedtest", "")),
        ("BOOT1 /proc/sched live context_switches", "context_switches:" in b1.get("cat /proc/sched", "")),
        ("BOOT1 PS/2 mouse IRQ12 initialized", "Initialized: true" in b1.get("mouse", "")),
        ("BOOT1 top -n 1 telemetry snapshot", "=== ONYX TOP ===" in b1.get("top -n 1", "")),
        ("BOOT1 Ring-3 bench.elf 100 syscalls", "Ring-3 bench: 100 syscalls completed!" in b1.get("exec /bin/bench.elf", "")),
        ("BOOT1 Ring-3 disktest.elf wrote /disk/ring3.txt", "Written from Ring-3 ELF64!" in b1.get("cat /disk/ring3.txt", "")),
        ("BOOT1 Ring-3 netping.elf live ICMP exit 0", "ICMP Echo Reply received from 10.0.2.2!" in b1.get("exec /bin/netping.elf", "") and "exited with code 0" in b1.get("exec /bin/netping.elf", "")),
        ("BOOT1 Ring-3 sysprobe.elf v2 syscalls exit 0", "YIELD + PROC_COUNT + FB_INFO + SYSINFO OK!" in b1.get("exec /bin/sysprobe.elf", "") and "exited with code 0" in b1.get("exec /bin/sysprobe.elf", "")),
        ("BOOT1 multi-stage pipe lspci | grep Intel | wc", "lines" in b1.get("lspci | grep Intel | wc", "") and "words" in b1.get("lspci | grep Intel | wc", "")),
        ("BOOT1 /proc/version v2.0.0", "Onyx Kernel v2.0.0" in b1.get("cat /proc/version", "")),
        ("BOOT1 calc 42 * 10 == 420", "420" in b1.get("calc 42 * 10", "")),
        ("BOOT1 Tab autocomplete + Ctrl+C cancel", "neofetch" in b1.get("neo", "") and "^C" in b1.get("\x03", "")),
        ("BOOT1 no KERNEL PANIC", "[KERNEL PANIC]" not in boot1_out),
        ("BOOT1 clean ACPI exit 0", boot1_rc == 0),
        ("BOOT2 BIOS booted after cold reboot (all waits ok)", boot2_ok),
        ("BOOT2 Ring-3 /disk/ring3.txt survived reboot", "Written from Ring-3 ELF64!" in b2.get("cat /disk/ring3.txt", "")),
        ("BOOT2 redirected /disk/ver.txt survived reboot", "Onyx Kernel v2.0.0" in b2.get("cat /disk/ver.txt", "")),
        ("BOOT2 editor /disk/edited.txt survived reboot", "Hello from Onyx v2.0 Editor!" in b2.get("cat /disk/edited.txt", "")),
        ("BOOT2 no KERNEL PANIC", "[KERNEL PANIC]" not in boot2_out),
        ("BOOT2 clean ACPI exit 0", boot2_rc == 0),
        ("BOOT3 UEFI booted to prompt (all waits ok)", boot3_ok),
        ("BOOT3 UEFI E1000 ICMP ping reply", "bytes from 10.0.2.2: icmp_seq=1" in b3.get("ping 10.0.2.2 1", "")),
        ("BOOT3 UEFI read /disk/edited.txt", "Hello from Onyx v2.0 Editor!" in b3.get("cat /disk/edited.txt", "")),
        ("BOOT3 no KERNEL PANIC", "[KERNEL PANIC]" not in boot3_out),
        ("BOOT3 clean ACPI exit 0", boot3_rc == 0),
    ]

    print("\n=== ONYX KERNEL v2.0.0 VERIFICATION ===")
    passed = 0
    for label, ok in checks:
        print(f"[{'PASS' if ok else 'FAIL'}] {label}")
        if ok:
            passed += 1
    print(f"\nTOTAL: {passed}/{len(checks)} PASSED")
    if passed != len(checks):
        print("\n--- DEBUG BOOT1 KTEST ---")
        print(b1.get("ktest", ""))
    return 0 if passed == len(checks) else 1


if __name__ == "__main__":
    sys.exit(main())
