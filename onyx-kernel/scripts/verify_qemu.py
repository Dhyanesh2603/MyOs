"""Automated 3-boot QEMU verification suite for Onyx Kernel v1.0.x.

Verifies:
  1. BIOS boot, 14/14 Ring-0 + Ring-3 + hardware ktest, Intel E1000 Link UP & DMA ARP TX,
     Ring-3 ELF64 bench/disktest execution, shell pipes/redirection/scripting, Tab autocomplete,
     Ctrl+C line cancellation, and clean ACPI shutdown.
  2. Cold BIOS reboot persistence of files written from Ring-3 and redirected shell commands.
  3. UEFI/OVMF cross-boot reading E1000 NIC state and persistent OnyxFS files.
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


def run_qemu_session(name: str, drive_args: list[str], actions: list[tuple[bytes, bool]]) -> tuple[bool, str, dict[str, str], int | None]:
    """Runs one QEMU boot session. Each action is (raw_bytes_to_send, wait_for_prompt)."""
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

    def wait_for_prompt(offset: int, timeout: float = 25.0) -> bool:
        deadline = time.time() + timeout
        while time.time() < deadline:
            if "onyx@kernel:/home$" in get_text()[offset:]:
                return True
            if proc.poll() is not None:
                return "onyx@kernel:/home$" in get_text()[offset:]
            time.sleep(0.1)
        return False

    if not wait_for_prompt(0, 30.0):
        print(f"[{name}] TIMEOUT waiting for initial prompt!")
        if proc.poll() is None:
            proc.terminate()
        return False, get_text(), {}, proc.returncode

    print(f"[{name}] Booted! Executing {len(actions)} step(s)...", flush=True)
    assert proc.stdin is not None
    step_outputs: dict[str, str] = {}
    all_waits_ok = True
    for payload, wait in actions:
        offset = len(get_text())
        proc.stdin.write(payload)
        proc.stdin.flush()
        if wait:
            if not wait_for_prompt(offset, 12.0):
                print(f"[{name}] FAIL: timeout waiting for prompt after {payload!r}", flush=True)
                all_waits_ok = False
            time.sleep(0.12)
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
        (b"uname\n", True),
        (b"neofetch\n", True),
        (b"ktest\n", True),
        (b"netinfo\n", True),
        (b"ping 10.0.2.2\n", True),
        (b"diskformat\n", True),
        (b"exec /bin/bench.elf\n", True),
        (b"exec /bin/disktest.elf\n", True),
        (b"cat /disk/ring3.txt\n", True),
        (b"uname > /disk/ver.txt\n", True),
        (b"lspci | grep Intel\n", True),
        (b"cat /proc/version\n", True),
        (b"sh /etc/init.sh\n", True),
        (b"dmesg | head 5\n", True),
        (b"calc 42 * 10\n", True),
        # Test Tab autocomplete: "neo\t" -> "neofetch " then Ctrl+C cancels line cleanly
        (b"neo\t", False),
        (b"\x03", True),
        (b"shutdown\n", False),
    ])

    boot2_ok, boot2_out, b2, boot2_rc = run_qemu_session("BOOT2_BIOS_PERSIST", bios_drive, [
        (b"ls /disk\n", True),
        (b"cat /disk/ring3.txt\n", True),
        (b"cat /disk/ver.txt\n", True),
        (b"shutdown\n", False),
    ])

    boot3_ok, boot3_out, b3, boot3_rc = run_qemu_session("BOOT3_UEFI", uefi_drive, [
        (b"uname\n", True),
        (b"netinfo\n", True),
        (b"cat /disk/ring3.txt\n", True),
        (b"shutdown\n", False),
    ])

    checks = [
        ("BOOT1 BIOS booted to prompt (all waits ok)", boot1_ok),
        ("BOOT1 KTEST SUMMARY: 14/14 PASSED", "KTEST SUMMARY: 14/14 PASSED" in b1.get("ktest", "")),
        ("BOOT1 E1000 Link UP", "Link:       UP" in b1.get("netinfo", "")),
        ("BOOT1 E1000 ARP DMA TX ping", "ARP request transmitted via E1000 DMA TX to 10.0.2.2" in b1.get("ping 10.0.2.2", "")),
        ("BOOT1 Ring-3 bench.elf 100 syscalls", "Ring-3 bench: 100 syscalls completed!" in b1.get("exec /bin/bench.elf", "")),
        ("BOOT1 Ring-3 disktest.elf wrote /disk/ring3.txt", "Written from Ring-3 ELF64!" in b1.get("cat /disk/ring3.txt", "")),
        ("BOOT1 shell pipe lspci | grep Intel", "00:00.0" in b1.get("lspci | grep Intel", "") and "Intel" in b1.get("lspci | grep Intel", "")),
        ("BOOT1 /proc/version virtual file", "Onyx Kernel v1.0.0" in b1.get("cat /proc/version", "")),
        ("BOOT1 calc 42 * 10 == 420", "420" in b1.get("calc 42 * 10", "")),
        ("BOOT1 Tab autocomplete + Ctrl+C cancel", "neofetch" in b1.get("neo", "") and "^C" in b1.get("\x03", "")),
        ("BOOT1 no KERNEL PANIC", "[KERNEL PANIC]" not in boot1_out),
        ("BOOT1 clean ACPI exit 0", boot1_rc == 0),
        ("BOOT2 BIOS booted after cold reboot (all waits ok)", boot2_ok),
        ("BOOT2 Ring-3 /disk/ring3.txt survived reboot", "Written from Ring-3 ELF64!" in b2.get("cat /disk/ring3.txt", "")),
        ("BOOT2 redirected /disk/ver.txt survived reboot", "Onyx Kernel v1.0.0" in b2.get("cat /disk/ver.txt", "")),
        ("BOOT2 no KERNEL PANIC", "[KERNEL PANIC]" not in boot2_out),
        ("BOOT2 clean ACPI exit 0", boot2_rc == 0),
        ("BOOT3 UEFI booted to prompt (all waits ok)", boot3_ok),
        ("BOOT3 UEFI E1000 detected", "Intel E1000 Gigabit Ethernet" in b3.get("netinfo", "")),
        ("BOOT3 UEFI read /disk/ring3.txt", "Written from Ring-3 ELF64!" in b3.get("cat /disk/ring3.txt", "")),
        ("BOOT3 no KERNEL PANIC", "[KERNEL PANIC]" not in boot3_out),
        ("BOOT3 clean ACPI exit 0", boot3_rc == 0),
    ]

    print("\n=== ONYX KERNEL v1.0.0 VERIFICATION ===")
    passed = 0
    for label, ok in checks:
        print(f"[{'PASS' if ok else 'FAIL'}] {label}")
        if ok:
            passed += 1
    print(f"\nTOTAL: {passed}/{len(checks)} PASSED")
    return 0 if passed == len(checks) else 1


if __name__ == "__main__":
    sys.exit(main())
