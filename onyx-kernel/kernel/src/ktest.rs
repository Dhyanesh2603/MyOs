use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::framebuffer::{COLOR_COBALT, COLOR_EMERALD, COLOR_ROSE};
use crate::{
    allocator, ata, elf, fs, gui, ipc, kprint_colored, kprintln, mouse, net, pci, process, rtc,
    scheduler, syscall, vfs,
};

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
    let (_used, total) = allocator::heap_stats();
    let boxed = Box::new(0xDEAD_BEEF_CAFE_BABEu64);
    let mut vec = Vec::with_capacity(256);
    for i in 0..256u64 {
        vec.push(i * i);
    }
    let mut map = BTreeMap::new();
    map.insert("onyx", 42u32);
    total >= 16 * 1024 * 1024
        && *boxed == 0xDEAD_BEEF_CAFE_BABEu64
        && vec[15] == 225
        && map.get("onyx") == Some(&42)
}

fn test_int3_breakpoint() -> bool {
    x86_64::instructions::interrupts::int3();
    true
}

fn test_int80_syscall() -> bool {
    let pid = syscall::invoke(syscall::SYS_GETPID, 0, 0);
    let uptime = syscall::invoke(syscall::SYS_UPTIME, 0, 0);
    let ram = syscall::invoke(syscall::SYS_MEMINFO, 0, 0);
    let ver = syscall::invoke(syscall::SYS_SYSINFO, 0, 0);
    let pcount = syscall::invoke(syscall::SYS_PROC_COUNT, 0, 0);
    pid == 2 && uptime != u64::MAX && ram > 0 && ver == 0x0002_0000 && pcount >= 3
}

fn test_ramfs_roundtrip() -> bool {
    let path = "/tmp/.ktest";
    let payload = "onyx-ramfs-selftest-v2.0";
    if fs::write_file(path, payload).is_err() {
        return false;
    }
    let ok = fs::cat(path).map(|s| s == payload).unwrap_or(false);
    let removed = fs::rm(path).is_ok();
    ok && removed
}

fn test_cmos_rtc() -> bool {
    let dt = rtc::read_datetime();
    dt.year >= 2020
        && (1..=12).contains(&dt.month)
        && (1..=31).contains(&dt.day)
        && dt.hour < 24
        && dt.minute < 60
        && dt.second < 60
}

fn test_pci_enum() -> bool {
    pci::device_count() >= 1
}

fn test_process_lifecycle() -> bool {
    let pid = process::spawn_process("ktest-worker");
    let found = process::list_processes()
        .iter()
        .any(|p| p.pid == pid && p.name == "ktest-worker");
    let reniced = process::renice(pid, 0).is_ok();
    let killed = process::kill_process(pid).is_ok();
    let termed = process::list_processes()
        .iter()
        .any(|p| p.pid == pid && p.state == process::ProcessState::Terminated);
    found && reniced && killed && termed
}

fn test_ata_identify() -> bool {
    ata::identify().is_some()
}

fn test_elf64_parse() -> bool {
    match fs::read_bytes("/bin/hello.elf") {
        Ok(bytes) => match elf::parse(&bytes) {
            Ok(info) => info.machine == 0x3E && info.phdrs.iter().any(|p| p.p_type == 1),
            Err(_) => false,
        },
        Err(_) => false,
    }
}

fn test_ring3_usermode_exec() -> bool {
    match fs::read_bytes("/bin/hello.elf") {
        Ok(bytes) => elf::load_and_exec(&bytes) == Ok(0),
        Err(_) => false,
    }
}

fn test_ring3_fault_isolation() -> bool {
    match fs::read_bytes("/bin/fault.elf") {
        Ok(bytes) => elf::load_and_exec(&bytes) == Ok(-13),
        Err(_) => false,
    }
}

fn test_procfs_virtual() -> bool {
    let v = vfs::cat("/proc/version").unwrap_or_default();
    let m = vfs::cat("/proc/meminfo").unwrap_or_default();
    let s = vfs::cat("/proc/sched").unwrap_or_default();
    v.contains("v2.0.0") && m.contains("MemTotal") && s.contains("context_switches")
}

fn test_ipc_pipe_roundtrip() -> bool {
    let _ = ipc::create("ktest-pipe");
    if ipc::send("ktest-pipe", "ping").is_err() {
        return false;
    }
    matches!(ipc::recv("ktest-pipe"), Ok(Some(ref s)) if s == "ping")
}

fn test_e1000_arp_resolve() -> bool {
    match net::info() {
        Some(n) => {
            let mac_ok = n.mac.iter().any(|&b| b != 0);
            let arp_ok = net::arp_resolve(net::DEFAULT_GATEWAY).is_ok();
            mac_ok && n.link_up && arp_ok
        }
        None => false,
    }
}

fn test_e1000_icmp_ping() -> bool {
    match net::icmp_ping(net::DEFAULT_GATEWAY, 42) {
        Ok(rep) => rep.from == net::DEFAULT_GATEWAY && rep.seq == 42 && rep.bytes >= 8,
        Err(_) => false,
    }
}

fn test_scheduler_multithread() -> bool {
    let res = scheduler::run_benchmark();
    res.checksum == res.expected_checksum && res.switches_delta >= 30 && res.interleavings >= 10
}

fn test_ps2_mouse_init() -> bool {
    mouse::is_initialized()
}

fn test_gui_compositor_smoke() -> bool {
    gui::smoke_test()
}

fn test_ring3_netping_elf() -> bool {
    match fs::read_bytes("/bin/netping.elf") {
        Ok(bytes) => elf::load_and_exec(&bytes) == Ok(0),
        Err(_) => false,
    }
}

fn test_ring3_sysprobe_elf() -> bool {
    match fs::read_bytes("/bin/sysprobe.elf") {
        Ok(bytes) => elf::load_and_exec(&bytes) == Ok(0),
        Err(_) => false,
    }
}

pub fn run_all() -> (usize, usize) {
    kprint_colored!(
        COLOR_COBALT,
        "Running Onyx Kernel v2.0.0 Self-Test Suite (20 tests)\n"
    );
    let results = [
        report("heap_alloc (16 MiB heap Box/Vec/BTreeMap)", test_heap_alloc()),
        report("int3_breakpoint (IDT exception recovery)", test_int3_breakpoint()),
        report("int80_syscall (16-call ABI v2.0.0)", test_int80_syscall()),
        report("ramfs_roundtrip (write/cat/rm /tmp/.ktest)", test_ramfs_roundtrip()),
        report("cmos_rtc (valid UTC timestamp decode)", test_cmos_rtc()),
        report("pci_enum (host bus scan >= 1 device)", test_pci_enum()),
        report("process_lifecycle (spawn/renice/list/kill)", test_process_lifecycle()),
        report("ata_identify (Primary Slave IDE PIO)", test_ata_identify()),
        report("elf64_parse (/bin/hello.elf EM_X86_64 PT_LOAD)", test_elf64_parse()),
        report("ring3_usermode_exec (CPL=3 int 0x80 exit=0)", test_ring3_usermode_exec()),
        report("ring3_fault_isolation (#GP cli -> code -13)", test_ring3_fault_isolation()),
        report("procfs_virtual (/proc/version, meminfo, sched)", test_procfs_virtual()),
        report("ipc_pipe_roundtrip (create/send/recv)", test_ipc_pipe_roundtrip()),
        report("e1000_arp_resolve (RX+TX DMA ARP 10.0.2.2)", test_e1000_arp_resolve()),
        report("e1000_icmp_ping (real IPv4 ICMP Echo Reply)", test_e1000_icmp_ping()),
        report("scheduler_multithread (3 stacks x86_64 ctx-sw)", test_scheduler_multithread()),
        report("ps2_mouse_init (8042 AUX + IRQ12 enabled)", test_ps2_mouse_init()),
        report("gui_compositor_smoke (double-buf desktop WM)", test_gui_compositor_smoke()),
        report("ring3_netping_elf (CPL=3 SYS_NET_PING exit=0)", test_ring3_netping_elf()),
        report("ring3_sysprobe_elf (CPL=3 v2 syscalls exit=0)", test_ring3_sysprobe_elf()),
    ];
    let passed = results.iter().filter(|&&r| r).count();
    let total = results.len();
    kprintln!("KTEST SUMMARY: {}/{} PASSED", passed, total);
    (passed, total)
}
