use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::framebuffer::{COLOR_COBALT, COLOR_EMERALD, COLOR_ROSE};
use crate::{fs, kprint_colored, kprintln, pci, process, rtc, syscall};

fn report(name: &str, ok: bool) -> bool {
    if ok {
        kprint_colored!(COLOR_EMERALD, "  [PASS] ");
    } else {
        kprint_colored!(COLOR_ROSE, "  [FAIL] ");
    }
    kprintln!("{}", name);
    ok
}

fn test_heap_alloc() -> bool {
    let boxed = Box::new(0xDEAD_BEEF_CAFE_BABEu64);
    let mut vec = Vec::with_capacity(256);
    for i in 0..256u64 {
        vec.push(i * i);
    }
    let mut map = BTreeMap::new();
    map.insert("onyx", 42u32);
    *boxed == 0xDEAD_BEEF_CAFE_BABEu64 && vec[15] == 225 && map.get("onyx") == Some(&42)
}

fn test_int3_breakpoint() -> bool {
    x86_64::instructions::interrupts::int3();
    true
}

fn test_int80_syscall() -> bool {
    let pid = syscall::invoke(syscall::SYS_GETPID, 0, 0);
    let uptime = syscall::invoke(syscall::SYS_UPTIME, 0, 0);
    let ram = syscall::invoke(syscall::SYS_MEMINFO, 0, 0);
    pid == 2 && uptime != u64::MAX && ram > 0
}

fn test_ramfs_roundtrip() -> bool {
    let path = "/tmp/.ktest";
    let payload = "onyx-ramfs-selftest-v0.2";
    if fs::write_file(path, payload).is_err() {
        return false;
    }
    let ok = fs::cat(path).map(|s| s == payload).unwrap_or(false);
    let removed = fs::rm(path).is_ok();
    ok && removed
}

fn test_cmos_rtc() -> bool {
    let dt = rtc::read_datetime();
    dt.year >= 2020 && (1..=12).contains(&dt.month) && (1..=31).contains(&dt.day) && dt.hour < 24 && dt.minute < 60 && dt.second < 60
}

fn test_pci_enum() -> bool {
    pci::device_count() >= 1
}

fn test_process_lifecycle() -> bool {
    let pid = process::spawn_process("ktest-worker");
    let found = process::list_processes().iter().any(|p| p.pid == pid && p.name == "ktest-worker");
    let killed = process::kill_process(pid).is_ok();
    let termed = process::list_processes()
        .iter()
        .any(|p| p.pid == pid && p.state == process::ProcessState::Terminated);
    found && killed && termed
}

pub fn run_all() -> (usize, usize) {
    kprint_colored!(COLOR_COBALT, "Running Ring-0 Kernel Self-Test Suite (7 tests)\n");
    let results = [
        report("heap_alloc (Box/Vec/BTreeMap on 2 MiB heap)", test_heap_alloc()),
        report("int3_breakpoint (IDT exception recovery)", test_int3_breakpoint()),
        report("int80_syscall (SYS_GETPID/UPTIME/MEMINFO)", test_int80_syscall()),
        report("ramfs_roundtrip (write/cat/rm /tmp/.ktest)", test_ramfs_roundtrip()),
        report("cmos_rtc (valid UTC timestamp decode)", test_cmos_rtc()),
        report("pci_enum (host bus scan >= 1 device)", test_pci_enum()),
        report("process_lifecycle (spawn/list/kill)", test_process_lifecycle()),
    ];
    let passed = results.iter().filter(|&&r| r).count();
    let total = results.len();
    kprintln!("KTEST SUMMARY: {}/{} PASSED", passed, total);
    (passed, total)
}
