use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use conquer_once::spin::Lazy;
use core::sync::atomic::{AtomicUsize, Ordering};
use futures_util::stream::StreamExt;
use raw_cpuid::CpuId;
use spin::Mutex;
use x86_64::instructions::port::Port;

use crate::framebuffer::{
    COLOR_AMBER, COLOR_COBALT, COLOR_CRISP_FG, COLOR_EMERALD, COLOR_MATRIX_BG, COLOR_MATRIX_FG,
    COLOR_MUTED, COLOR_OBSIDIAN_BG, COLOR_ROSE,
};
use crate::task::keyboard::{InputEvent, InputStream};
use crate::{
    allocator, diskfs, dmesg, elf, framebuffer, fs, gui, hlt_loop, interrupts, ipc, kprint,
    kprint_colored, kprintln, ktest, memory, mouse, net, pci, process, rtc, scheduler, speaker,
    syscall, vfs,
};

const MAX_HISTORY: usize = 32;
const MAX_SH_DEPTH: usize = 8;
static SH_DEPTH: AtomicUsize = AtomicUsize::new(0);

const BUILTIN_COMMANDS: &[&str] = &[
    "arp", "beep", "calc", "cat", "cd", "clear", "color", "cp", "cpuinfo", "date", "demo",
    "desktop", "df", "diskcat", "diskformat", "diskinfo", "diskls", "diskrm", "diskwrite",
    "dmesg", "dns", "echo", "edit", "elfinfo", "env", "exec", "export", "gui", "help", "hexdump",
    "kill", "ktest", "ls", "lspci", "man", "meminfo", "mkdir", "mouse", "neofetch", "netinfo",
    "ping", "pipe", "ps", "pwd", "reboot", "renice", "rm", "sched", "schedtest", "sh", "shutdown",
    "spawn", "stat", "syscall", "top", "touch", "tree", "uname", "uptime", "write",
];

fn autocomplete(line: &mut String) {
    // Only autocomplete the command token (first word with no whitespace yet).
    if line.is_empty() || line.contains(' ') {
        return;
    }
    let prefix = line.as_str();
    let matches: Vec<&str> = BUILTIN_COMMANDS
        .iter()
        .copied()
        .filter(|cmd| cmd.starts_with(prefix))
        .collect();

    if matches.len() == 1 {
        let full = matches[0];
        let suffix = &full[prefix.len()..];
        line.push_str(suffix);
        line.push(' ');
        kprint!("{} ", suffix);
    } else if matches.len() > 1 {
        kprintln!();
        kprint_colored!(COLOR_MUTED, "{}\n", matches.join("  "));
        print_prompt();
        kprint!("{}", line);
    }
}

static ENV: Lazy<Mutex<BTreeMap<String, String>>> = Lazy::new(|| {
    let mut map = BTreeMap::new();
    map.insert(String::from("OS"), String::from("Onyx Kernel v2.0.0"));
    map.insert(String::from("ARCH"), String::from("x86_64"));
    map.insert(String::from("USER"), String::from("root"));
    map.insert(String::from("HOME"), String::from("/home"));
    map.insert(String::from("PATH"), String::from("/bin"));
    Mutex::new(map)
});

/// Executes a shell command line with output captured (used by the bare-metal GUI terminal).
pub fn execute_captured(cmd: &str) -> String {
    framebuffer::start_capture();
    run_line(cmd);
    framebuffer::stop_capture()
}

pub fn refresh_status_bar() {
    let dt = rtc::read_datetime();
    let time_str = format!("{:02}:{:02}:{:02} UTC", dt.hour, dt.minute, dt.second);
    let mem = memory::stats();
    let (heap_used, heap_total) = allocator::heap_stats();
    let mem_str = format!(
        "RAM {}M  HEAP {}K/{}K",
        mem.total_usable_bytes / (1024 * 1024),
        heap_used / 1024,
        heap_total / 1024
    );
    framebuffer::update_status_bar(&time_str, &mem_str, interrupts::ticks());
}

fn print_prompt() {
    refresh_status_bar();
    let cwd = fs::pwd();
    kprint_colored!(COLOR_EMERALD, "onyx@kernel");
    kprint_colored!(COLOR_MUTED, ":");
    kprint_colored!(COLOR_COBALT, "{}", cwd);
    kprint_colored!(COLOR_CRISP_FG, "$ ");
}

fn replace_input_line(current: &mut String, next: &str) {
    for _ in 0..current.len() {
        kprint!("\x08");
    }
    current.clear();
    current.push_str(next);
    kprint!("{}", current);
}

fn expand_vars(input: &str) -> String {
    let env = ENV.lock();
    let mut out = String::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut plain_start = 0;
    while i < bytes.len() {
        if bytes[i] == b'$' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
            {
                end += 1;
            }
            if end > start {
                out.push_str(&input[plain_start..i]);
                let key = &input[start..end];
                if let Some(val) = env.get(key) {
                    out.push_str(val);
                }
                i = end;
                plain_start = end;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&input[plain_start..]);
    out
}

fn run_line(raw: &str) {
    for stmt in raw.split(';') {
        let trimmed = stmt.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let expanded = expand_vars(trimmed);
        execute_with_redirection(&expanded);
    }
}

fn execute_with_redirection(line: &str) {
    // Handle >> and > output redirection first.
    let (cmd_part, redirect): (&str, Option<(&str, bool)>) =
        if let Some((left, right)) = line.split_once(">>") {
            (left.trim(), Some((right.trim(), true)))
        } else if let Some((left, right)) = line.split_once('>') {
            (left.trim(), Some((right.trim(), false)))
        } else {
            (line.trim(), None)
        };

    // Handle multi-stage pipes (`cmd | grep ... | head ... | wc`).
    if cmd_part.contains('|') {
        let mut stages = cmd_part.split('|');
        let first = stages.next().unwrap_or("").trim();
        framebuffer::start_capture();
        dispatch(first);
        let mut acc = framebuffer::stop_capture();
        for stage in stages {
            acc = apply_pipe_stage(&acc, stage.trim());
        }
        if let Some((path, append)) = redirect {
            let res = if append {
                vfs::append_file(path, &acc)
            } else {
                vfs::write_file(path, &acc)
            };
            if let Err(e) = res {
                kprint_colored!(COLOR_ROSE, "redirect: ");
                kprintln!("{}", e);
            }
        } else {
            kprint!("{}", acc);
        }
        return;
    }

    if let Some((path, append)) = redirect {
        framebuffer::start_capture();
        dispatch(cmd_part);
        let captured = framebuffer::stop_capture();
        let res = if append {
            vfs::append_file(path, &captured)
        } else {
            vfs::write_file(path, &captured)
        };
        if let Err(e) = res {
            kprint_colored!(COLOR_ROSE, "redirect: ");
            kprintln!("{}", e);
        }
        return;
    }

    dispatch(cmd_part);
}

fn apply_pipe_stage(input: &str, stage: &str) -> String {
    let mut parts = stage.splitn(2, ' ');
    let op = parts.next().unwrap_or("");
    let arg = parts.next().unwrap_or("").trim();

    match op {
        "grep" => {
            let mut out = String::new();
            for line in input.lines() {
                if line.contains(arg) {
                    out.push_str(line);
                    out.push('\n');
                }
            }
            out
        }
        "head" => {
            let n = arg.parse::<usize>().unwrap_or(10);
            let mut out = String::new();
            for line in input.lines().take(n) {
                out.push_str(line);
                out.push('\n');
            }
            out
        }
        "wc" => {
            let lines = input.lines().count();
            let words = input.split_whitespace().count();
            let bytes = input.len();
            format!("{} lines  {} words  {} bytes\n", lines, words, bytes)
        }
        _ => String::from(input),
    }
}

fn dispatch(line: &str) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return;
    }

    let mut parts = trimmed.splitn(2, ' ');
    let cmd = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("").trim();

    match cmd {
        "help" => cmd_help(),
        "man" => cmd_man(rest),
        "clear" => framebuffer::clear(),
        "uname" => cmd_uname(),
        "neofetch" => cmd_neofetch(),
        "uptime" => cmd_uptime(),
        "date" => cmd_date(),
        "meminfo" => cmd_meminfo(),
        "cpuinfo" => cmd_cpuinfo(),
        "lspci" => cmd_lspci(),
        "netinfo" => cmd_netinfo(),
        "arp" => cmd_arp(),
        "ping" => cmd_ping(rest),
        "dns" => cmd_dns(rest),
        "dmesg" => cmd_dmesg(),
        "pipe" => cmd_pipe(rest),
        "syscall" => cmd_syscall(),
        "ktest" => {
            let _ = ktest::run_all();
        }
        "sched" => cmd_sched(),
        "schedtest" => cmd_schedtest(),
        "mouse" => cmd_mouse(),
        "df" => cmd_df(),
        "top" => cmd_top(rest),
        "gui" | "desktop" => cmd_gui(),
        "edit" => cmd_edit(rest),
        "elfinfo" => cmd_elfinfo(rest),
        "exec" => cmd_exec(rest),
        "diskinfo" => cmd_diskinfo(),
        "diskformat" => cmd_diskformat(),
        "diskls" => cmd_diskls(),
        "diskwrite" => cmd_diskwrite(rest),
        "diskcat" => cmd_diskcat(rest),
        "diskrm" => cmd_diskrm(rest),
        "beep" => cmd_beep(rest),
        "demo" => {
            framebuffer::draw_graphics_demo();
            kprintln!("Rendered raw framebuffer graphics demo. Type 'clear' to return.");
        }
        "pwd" => kprintln!("{}", fs::pwd()),
        "ls" => cmd_ls(if rest.is_empty() { None } else { Some(rest) }),
        "tree" => cmd_tree(if rest.is_empty() { "/" } else { rest }),
        "cd" => cmd_cd(rest),
        "cat" => cmd_cat(rest),
        "stat" => cmd_stat(rest),
        "cp" => cmd_cp(rest),
        "hexdump" => cmd_hexdump(rest),
        "mkdir" => cmd_mkdir(rest),
        "touch" => cmd_touch(rest),
        "write" => cmd_write(rest),
        "rm" => cmd_rm(rest),
        "sh" => cmd_sh(rest),
        "env" => cmd_env(),
        "export" => cmd_export(rest),
        "calc" => cmd_calc(rest),
        "ps" => cmd_ps(),
        "spawn" => cmd_spawn(rest),
        "renice" => cmd_renice(rest),
        "kill" => cmd_kill(rest),
        "echo" => kprintln!("{}", rest),
        "color" => cmd_color(rest),
        "reboot" => cmd_reboot(),
        "shutdown" => cmd_shutdown(),
        other => {
            kprint_colored!(COLOR_ROSE, "unknown command: ");
            kprintln!("{} (type 'help' for available commands)", other);
        }
    }
}

fn cmd_help() {
    kprint_colored!(COLOR_COBALT, "Onyx Kernel v2.0.0 Built-in Commands\n");
    kprint_colored!(COLOR_MUTED, "Supports: cmd1 ; cmd2 | grep/head/wc | > / >> | $VAR\n");
    let entries = [
        ("help / man <cmd>", "List commands or view command manual"),
        ("uname / neofetch", "Kernel v2.0.0 version & full telemetry"),
        ("uptime / date / top", "PIT ticks, RTC clock, live system monitor"),
        ("meminfo / cpuinfo", "RAM, 16 MiB heap, CPUID features"),
        ("lspci / dmesg / mouse", "PCI bus, kernel log, PS/2 mouse status"),
        ("netinfo / arp", "E1000 RX+TX NIC status & ARP table"),
        ("ping <ip> [n] / dns", "Real IPv4 ICMP ping & UDP DNS lookup"),
        ("sched / schedtest", "Preemptive x86_64 thread scheduler test"),
        ("gui / desktop", "Launch bare-metal graphical OS desktop"),
        ("edit <path>", "Interactive line editor (RamFS & /disk)"),
        ("syscall / ktest", "16-call int 0x80 & 20-test self-suite"),
        ("elfinfo / exec <p>", "Inspect & run Ring-3 ELF64 binaries"),
        ("df / diskinfo/format", "OnyxFS disk usage & ATA Slave tools"),
        ("diskls/write/cat/rm", "Direct persistent OnyxFS file ops"),
        ("ls / tree / cd / pwd", "Unified VFS navigation (/, /disk, /proc)"),
        ("cat / write / cp / rm", "Unified VFS file ops (+ stat, hexdump)"),
        ("pipe / ps / spawn", "IPC pipes, process table, renice, kill"),
        ("sh / env / export", "Shell scripting & $VAR environment"),
        ("calc / beep / demo", "Integer math, PIT speaker, gfx demo"),
        ("color / clear / echo", "Terminal themes & viewport controls"),
        ("reboot / shutdown", "8042 reset / QEMU ACPI poweroff"),
    ];
    for (name, desc) in &entries {
        kprint_colored!(COLOR_EMERALD, "  {:<22}", name);
        kprintln!("{}", desc);
    }
}

fn cmd_man(cmd: &str) {
    let text = match cmd {
        "exec" => "exec <elf-path> — loads ET_EXEC EM_X86_64 ELF into Ring-3 PML4[64] and runs via iretq.",
        "ping" => "ping <a.b.c.d> [count] — sends real IPv4 ICMP Echo Requests over E1000 RX+TX DMA and prints RTT.",
        "dns" => "dns <hostname> — sends a real RFC 1035 UDP DNS A-record query to 10.0.2.3:53.",
        "gui" => "gui — launches the double-buffered bare-metal Onyx Desktop with PS/2 mouse & floating windows.",
        "schedtest" => "schedtest — spawns 3 real kernel threads on 16 KiB stacks and benchmarks x86_64 context switches.",
        "edit" => "edit <path> — interactive line editor (:l list, :w save, :wq save+quit, :d N delete, :q quit).",
        "top" => "top [-n 1] — live refreshing telemetry dashboard (press q or Ctrl+C to exit).",
        "pipe" => "pipe create <n> | pipe send <n> <msg> | pipe recv <n> | pipe ls",
        "sh" => "sh <path> — executes commands line-by-line from a VFS script (e.g. sh /etc/init.sh).",
        "ktest" => "ktest — runs all 20 Ring-0, Ring-3, E1000 ICMP, scheduler, GUI, VFS, and ATA tests.",
        "" => "usage: man <command> (try: exec, ping, dns, gui, schedtest, edit, top, ktest)",
        _ => "No manual entry found; see 'help'.",
    };
    kprintln!("{}", text);
}

fn cmd_uname() {
    kprintln!("Onyx Kernel v2.0.0 x86_64-unknown-none #![no_std] Rust (Ring-0 + Ring-3 + GUI + Net)");
}

fn cmd_neofetch() {
    let dt = rtc::read_datetime();
    let mem = memory::stats();
    let (heap_used, heap_total) = allocator::heap_stats();
    let cpuid = CpuId::new();
    let cpu_brand = cpuid
        .get_processor_brand_string()
        .map(|b| String::from(b.as_str().trim()))
        .unwrap_or_else(|| String::from("x86_64 CPU"));
    let pci_count = pci::device_count();
    let disk_str = match diskfs::drive_info() {
        Some(d) => format!("{} ({} MiB)", d.model, d.size_mib()),
        None => String::from("none"),
    };
    let net_str = match net::info() {
        Some(n) => format!(
            "e1000 {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} ({})",
            n.mac[0], n.mac[1], n.mac[2], n.mac[3], n.mac[4], n.mac[5],
            if n.link_up { "UP" } else { "DOWN" }
        ),
        None => String::from("none"),
    };

    kprint_colored!(COLOR_COBALT, "   ____  _   ___   ____  __   \n");
    kprint_colored!(COLOR_COBALT, "  / __ \\| \\ | \\ \\ / /\\ \\/ /   ");
    kprint_colored!(COLOR_EMERALD, "onyx@kernel\n");
    kprint_colored!(COLOR_COBALT, " | |  | |  \\| |\\ V /  \\  /    ");
    kprintln!("OS:      Onyx Kernel v2.0.0 (x86_64)");
    kprint_colored!(COLOR_COBALT, " | |  | | . ` | | |   /  \\    ");
    kprintln!("CPU:     {}", cpu_brand);
    kprint_colored!(COLOR_COBALT, " | |__| | |\\  | | |  / /\\ \\   ");
    kprintln!(
        "Memory:  {} MiB usable ({} frames)",
        mem.total_usable_bytes / (1024 * 1024),
        mem.total_frames
    );
    kprint_colored!(COLOR_COBALT, "  \\____/|_| \\_| |_| /_/  \\_\\  ");
    kprintln!("Heap:    {} KiB / {} KiB used", heap_used / 1024, heap_total / 1024);
    kprintln!("                              Disk:    {}", disk_str);
    kprintln!("                              NIC:     {}", net_str);
    kprintln!("                              PCI:     {} device(s) enumerated", pci_count);
    kprintln!("                              RTC:     {}", dt);
    kprintln!(
        "                              Stats:   {} ticks | {} IRQs | {} syscalls",
        interrupts::ticks(),
        interrupts::irq_count(),
        syscall::syscall_count()
    );
}

fn cmd_uptime() {
    let ticks = interrupts::ticks();
    let seconds = ticks / 18;
    kprintln!(
        "ticks: {}  uptime: {}m {}s  irqs: {}  syscalls: {} (PIT ~18.2 Hz)",
        ticks,
        seconds / 60,
        seconds % 60,
        interrupts::irq_count(),
        syscall::syscall_count()
    );
}

fn cmd_date() {
    let dt = rtc::read_datetime();
    kprintln!("{} (epoch ~{})", dt, dt.to_unix_epoch());
}

fn cmd_meminfo() {
    let mem = memory::stats();
    let (heap_used, heap_total) = allocator::heap_stats();
    kprint_colored!(COLOR_COBALT, "Physical Memory (Bootloader Map)\n");
    kprintln!(
        "  Usable RAM:       {} MiB ({} bytes)",
        mem.total_usable_bytes / (1024 * 1024),
        mem.total_usable_bytes
    );
    kprintln!(
        "  4 KiB Frames:     {} total, {} allocated ({} KiB)",
        mem.total_frames,
        mem.allocated_frames,
        (mem.allocated_frames * 4096) / 1024
    );
    kprint_colored!(COLOR_COBALT, "Kernel Heap (linked_list_allocator)\n");
    kprintln!(
        "  Heap Range:       0x{:x} ({} KiB)",
        allocator::HEAP_START,
        allocator::HEAP_SIZE / 1024
    );
    kprintln!(
        "  Heap Usage:       {} bytes used / {} bytes free ({} bytes total)",
        heap_used,
        heap_total.saturating_sub(heap_used),
        heap_total
    );
}

fn cmd_cpuinfo() {
    let cpuid = CpuId::new();
    kprint_colored!(COLOR_COBALT, "CPU Identification (CPUID)\n");
    kprintln!(
        "  Vendor:   {}",
        cpuid.get_vendor_info().map(|v| String::from(v.as_str())).unwrap_or_else(|| String::from("unknown"))
    );
    kprintln!(
        "  Brand:    {}",
        cpuid.get_processor_brand_string().map(|b| String::from(b.as_str().trim())).unwrap_or_else(|| String::from("unavailable"))
    );
    if let Some(fi) = cpuid.get_feature_info() {
        let mut flags = Vec::new();
        if fi.has_sse() { flags.push("sse"); }
        if fi.has_sse2() { flags.push("sse2"); }
        if fi.has_sse3() { flags.push("sse3"); }
        if fi.has_sse41() { flags.push("sse4.1"); }
        if fi.has_sse42() { flags.push("sse4.2"); }
        if fi.has_avx() { flags.push("avx"); }
        if fi.has_apic() { flags.push("apic"); }
        if fi.has_msr() { flags.push("msr"); }
        if fi.has_tsc() { flags.push("tsc"); }
        if fi.has_fpu() { flags.push("fpu"); }
        kprintln!("  Features: {}", flags.join(" "));
    }
}

fn cmd_lspci() {
    let devices = pci::scan();
    kprint_colored!(COLOR_MUTED, "  {:<9} {:<11} {:<18} {}\n", "BDF", "VENDOR:DEV", "VENDOR", "CLASS");
    for dev in &devices {
        kprintln!(
            "  {:02x}:{:02x}.{:<2} {:04x}:{:04x}   {:<18} {} (0x{:02x}.{:02x})",
            dev.bus, dev.device, dev.function, dev.vendor_id, dev.device_id,
            dev.vendor_name(), dev.class_name(), dev.class_code, dev.subclass
        );
    }
    kprintln!("Total PCI devices: {}", devices.len());
}

fn cmd_netinfo() {
    match net::info() {
        Some(n) => {
            kprint_colored!(COLOR_COBALT, "Intel E1000 Gigabit Ethernet (8086:100e)\n");
            kprintln!("  BDF:        {:02x}:{:02x}.{}", n.bdf.0, n.bdf.1, n.bdf.2);
            kprintln!("  BAR0 MMIO:  0x{:08x}", n.bar0_phys);
            kprintln!(
                "  MAC:        {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
                n.mac[0], n.mac[1], n.mac[2], n.mac[3], n.mac[4], n.mac[5]
            );
            kprintln!("  Link:       {}", if n.link_up { "UP" } else { "DOWN" });
            kprintln!(
                "  IPv4 / GW:  {}.{}.{}.{} / {}.{}.{}.{}  (DNS {}.{}.{}.{})",
                n.ip[0], n.ip[1], n.ip[2], n.ip[3],
                n.gateway[0], n.gateway[1], n.gateway[2], n.gateway[3],
                n.dns[0], n.dns[1], n.dns[2], n.dns[3]
            );
            kprintln!("  TX / RX:    {} sent / {} received", n.tx_packets, n.rx_packets);
        }
        None => kprintln!("netinfo: no Intel E1000 NIC detected"),
    }
}

fn cmd_arp() {
    net::poll_rx();
    let table = net::arp_table();
    if table.is_empty() {
        kprintln!("ARP cache is empty (try 'ping 10.0.2.2' first).");
        return;
    }
    kprint_colored!(COLOR_COBALT, "Kernel ARP Neighbor Cache\n");
    for (ip, mac) in table {
        kprintln!(
            "  {}.{}.{}.{:<10} -> {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            ip[0], ip[1], ip[2], ip[3],
            mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
        );
    }
}

fn parse_ipv4(s: &str) -> Option<[u8; 4]> {
    let mut octets = [0u8; 4];
    let mut parts = s.split('.');
    for o in &mut octets {
        *o = parts.next()?.parse::<u8>().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(octets)
}

fn cmd_ping(arg: &str) {
    let mut iter = arg.split_whitespace();
    let host_str = iter.next().unwrap_or("10.0.2.2");
    let count = iter
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(3)
        .clamp(1, 10);

    let target = match parse_ipv4(host_str) {
        Some(ip) => ip,
        None => match net::dns_lookup(host_str) {
            Ok(ip) => {
                kprintln!(
                    "Resolved {} -> {}.{}.{}.{}",
                    host_str, ip[0], ip[1], ip[2], ip[3]
                );
                ip
            }
            Err(e) => {
                kprint_colored!(COLOR_ROSE, "ping: ");
                kprintln!("cannot resolve '{}': {}", host_str, e);
                return;
            }
        },
    };

    kprintln!(
        "PING {}.{}.{}.{} (40 bytes ICMP Echo over E1000 RX+TX DMA):",
        target[0], target[1], target[2], target[3]
    );
    let mut received = 0u16;
    for seq in 1..=count {
        match net::icmp_ping(target, seq) {
            Ok(rep) => {
                received += 1;
                let rtt_ms = rep.rtt_ticks * 55;
                kprint_colored!(COLOR_EMERALD, "  {} bytes from {}.{}.{}.{}: ", rep.bytes, rep.from[0], rep.from[1], rep.from[2], rep.from[3]);
                kprintln!("icmp_seq={} ttl={} time~{}ms ({} ticks)", rep.seq, rep.ttl, rtt_ms, rep.rtt_ticks);
            }
            Err(e) => {
                kprint_colored!(COLOR_ROSE, "  seq={}: {}\n", seq, e);
            }
        }
    }
    kprintln!(
        "--- {}.{}.{}.{} ping statistics: {} transmitted, {} received ---",
        target[0], target[1], target[2], target[3], count, received
    );
}

fn cmd_dns(host: &str) {
    let target = if host.is_empty() { "example.com" } else { host };
    kprintln!("Querying DNS 10.0.2.3:53 (UDP/RFC1035) for '{}'...", target);
    match net::dns_lookup(target) {
        Ok(ip) => {
            kprint_colored!(COLOR_EMERALD, "  A {} -> {}.{}.{}.{}\n", target, ip[0], ip[1], ip[2], ip[3]);
        }
        Err(e) => {
            kprint_colored!(COLOR_ROSE, "dns: ");
            kprintln!("{}", e);
        }
    }
}

fn cmd_sched() {
    kprint_colored!(
        COLOR_COBALT,
        "Preemptive x86_64 Kernel Thread Scheduler (total context switches: {})\n",
        scheduler::context_switches()
    );
    kprint_colored!(
        COLOR_MUTED,
        "  {:<5} {:<16} {:<9} {:<5} {:<8} {:<10} {}\n",
        "TID", "NAME", "STATE", "PRIO", "TICKS", "SWITCHES", "RSP"
    );
    for t in scheduler::snapshot() {
        kprintln!(
            "  {:<5} {:<16} {:<9} {:<5} {:<8} {:<10} 0x{:016x}",
            t.tid,
            t.name,
            t.state.as_str(),
            t.priority,
            t.ticks,
            t.switches,
            t.rsp
        );
    }
}

fn cmd_schedtest() {
    kprint_colored!(
        COLOR_COBALT,
        "Running 3-Thread x86_64 Context-Switch Benchmark (3 x 16 KiB stacks)...\n"
    );
    let res = scheduler::run_benchmark();
    let ok = res.checksum == res.expected_checksum && res.switches_delta >= 30;
    if ok {
        kprint_colored!(COLOR_EMERALD, "  [PASS] ");
    } else {
        kprint_colored!(COLOR_ROSE, "  [FAIL] ");
    }
    kprintln!(
        "workers={} switches={} interleavings={} checksum={}/{}",
        res.workers, res.switches_delta, res.interleavings, res.checksum, res.expected_checksum
    );
}

fn cmd_mouse() {
    let ms = mouse::state();
    kprint_colored!(COLOR_COBALT, "PS/2 Auxiliary Mouse (8042 / IRQ12)\n");
    kprintln!(
        "  Initialized: {}\n  Position:    ({}, {})\n  Buttons:     L={} R={} M={}\n  IRQ Packets: {}",
        mouse::is_initialized(),
        ms.x,
        ms.y,
        ms.left,
        ms.right,
        ms.middle,
        ms.packets
    );
}

fn cmd_df() {
    kprint_colored!(COLOR_COBALT, "Filesystem Usage\n");
    kprintln!("  /       ramfs     in-memory hierarchical VFS");
    kprintln!("  /proc   procfs    7 live kernel telemetry files");
    match diskfs::list_files() {
        Ok(files) => {
            let used_bytes: u32 = files.iter().map(|f| f.size).sum();
            let used_slots = files.len();
            let cap_bytes = diskfs::MAX_FILES * diskfs::MAX_FILE_SIZE;
            kprintln!(
                "  /disk   onyxfs    {}/{} slots used ({} B / {} KiB)",
                used_slots,
                diskfs::MAX_FILES,
                used_bytes,
                cap_bytes / 1024
            );
        }
        Err(_) => {
            kprintln!("  /disk   onyxfs    unformatted (run 'diskformat')");
        }
    }
}

fn render_top_frame() {
    let mem = memory::stats();
    let (h_used, h_total) = allocator::heap_stats();
    let dt = rtc::read_datetime();
    let net_line = match net::info() {
        Some(n) => format!("E1000 {} TX={} RX={}", if n.link_up { "UP" } else { "DOWN" }, n.tx_packets, n.rx_packets),
        None => String::from("no NIC"),
    };
    kprint_colored!(COLOR_COBALT, "=== ONYX TOP === ");
    kprintln!(
        "{:02}:{:02}:{:02} UTC | Ticks: {} | IRQs: {} | Syscalls: {} | CtxSw: {}",
        dt.hour,
        dt.minute,
        dt.second,
        interrupts::ticks(),
        interrupts::irq_count(),
        syscall::syscall_count(),
        scheduler::context_switches()
    );
    kprintln!(
        "RAM: {} MiB | Heap: {} KiB / {} KiB | Net: {}",
        mem.total_usable_bytes / (1024 * 1024),
        h_used / 1024,
        h_total / 1024,
        net_line
    );
    cmd_ps();
}

fn cmd_top(rest: &str) {
    if rest.contains("-n 1") || rest.contains("once") {
        render_top_frame();
        return;
    }
    kprintln!("Live Onyx TOP (press 'q' or Ctrl+C to exit)...");
    let mut last_tick = 0u64;
    loop {
        net::poll_rx();
        while let Some(ev) = crate::task::keyboard::try_pop_event() {
            match ev {
                InputEvent::Char('q') | InputEvent::Char('Q') | InputEvent::CtrlC | InputEvent::Escape => {
                    kprintln!("Exited top.");
                    return;
                }
                _ => {}
            }
        }
        let now = interrupts::ticks();
        if last_tick == 0 || now.wrapping_sub(last_tick) >= 18 {
            last_tick = now;
            framebuffer::clear();
            refresh_status_bar();
            render_top_frame();
            kprint_colored!(COLOR_MUTED, "\n[Press 'q' or Ctrl+C to return to shell]\n");
        } else {
            x86_64::instructions::hlt();
        }
    }
}

fn cmd_gui() {
    kprintln!("Launching Onyx Bare-Metal Graphical Desktop (press ESC or click Exit GUI to return)...");
    if let Err(e) = gui::run_desktop() {
        kprint_colored!(COLOR_ROSE, "gui: ");
        kprintln!("{}", e);
    } else {
        kprintln!("Returned from Onyx Graphical Desktop.");
    }
}

fn read_blocking_line() -> Option<String> {
    let mut buf = String::new();
    loop {
        if let Some(ev) = crate::task::keyboard::try_pop_event() {
            match ev {
                InputEvent::Enter => {
                    kprintln!();
                    return Some(buf);
                }
                InputEvent::CtrlC | InputEvent::Escape => {
                    kprintln!("^C");
                    return None;
                }
                InputEvent::Backspace => {
                    if buf.pop().is_some() {
                        kprint!("\x08");
                    }
                }
                InputEvent::Char(ch) => {
                    buf.push(ch);
                    kprint!("{}", ch);
                }
                _ => {}
            }
        } else {
            x86_64::instructions::hlt();
        }
    }
}

fn cmd_edit(path: &str) {
    if path.is_empty() {
        kprintln!("usage: edit <path> (e.g. edit /disk/note.txt)");
        return;
    }
    let mut lines: Vec<String> = match vfs::cat(path) {
        Ok(content) => content.lines().map(|l| l.to_string()).collect(),
        Err(_) => Vec::new(),
    };
    kprint_colored!(COLOR_COBALT, "Onyx Line Editor — {}\n", path);
    kprint_colored!(
        COLOR_MUTED,
        "Type text to append a line, or :l (list), :d <n> (delete), :c (clear), :w (save), :wq (save+quit), :q (quit)\n"
    );
    if !lines.is_empty() {
        for (i, l) in lines.iter().enumerate() {
            kprintln!("  {:>3} | {}", i + 1, l);
        }
    }

    loop {
        kprint_colored!(COLOR_AMBER, "edit> ");
        let input = match read_blocking_line() {
            Some(s) => s,
            None => {
                kprintln!("edit: aborted without saving.");
                return;
            }
        };
        let trimmed = input.trim();
        if trimmed == ":q" {
            kprintln!("edit: exited.");
            return;
        } else if trimmed == ":l" {
            if lines.is_empty() {
                kprintln!("  (empty buffer)");
            } else {
                for (i, l) in lines.iter().enumerate() {
                    kprintln!("  {:>3} | {}", i + 1, l);
                }
            }
        } else if trimmed == ":c" {
            lines.clear();
            kprintln!("edit: buffer cleared.");
        } else if let Some(num_str) = trimmed.strip_prefix(":d ") {
            if let Ok(n) = num_str.trim().parse::<usize>() {
                if n >= 1 && n <= lines.len() {
                    lines.remove(n - 1);
                    kprintln!("edit: deleted line {}.", n);
                } else {
                    kprintln!("edit: line {} out of range.", n);
                }
            }
        } else if trimmed == ":w" || trimmed == ":wq" {
            let mut body = lines.join("\n");
            if !body.is_empty() {
                body.push('\n');
            }
            match vfs::write_file(path, &body) {
                Ok(()) => kprintln!("edit: wrote {} bytes to '{}'.", body.len(), path),
                Err(e) => {
                    kprint_colored!(COLOR_ROSE, "edit: save failed: ");
                    kprintln!("{}", e);
                }
            }
            if trimmed == ":wq" {
                return;
            }
        } else {
            lines.push(input);
        }
    }
}

fn cmd_dmesg() {
    for line in dmesg::entries() {
        kprintln!("{}", line);
    }
}

fn cmd_pipe(rest: &str) {
    let mut iter = rest.splitn(3, ' ');
    let op = iter.next().unwrap_or("");
    let name = iter.next().unwrap_or("");
    let msg = iter.next().unwrap_or("");
    match op {
        "create" => match ipc::create(name) {
            Ok(()) => kprintln!("created pipe '{}'", name),
            Err(e) => kprintln!("pipe: {}", e),
        },
        "send" => match ipc::send(name, msg) {
            Ok(()) => kprintln!("sent {} bytes to '{}'", msg.len(), name),
            Err(e) => kprintln!("pipe: {}", e),
        },
        "recv" => match ipc::recv(name) {
            Ok(Some(m)) => kprintln!("{}", m),
            Ok(None) => kprintln!("(empty)"),
            Err(e) => kprintln!("pipe: {}", e),
        },
        "ls" | "" => {
            let list = ipc::list();
            if list.is_empty() {
                kprintln!("(no active pipes)");
            } else {
                for (n, len) in list {
                    kprintln!("  {:<20} {} queued", n, len);
                }
            }
        }
        _ => kprintln!("usage: pipe <create|send|recv|ls> [name] [msg]"),
    }
}

fn cmd_syscall() {
    kprint_colored!(COLOR_COBALT, "Testing int 0x80 Software Interrupt Syscalls (16-call ABI v2.0.0)\n");
    let msg = b"  SYS_WRITE: hello from int 0x80!\n";
    let written = syscall::invoke(syscall::SYS_WRITE, msg.as_ptr() as u64, msg.len() as u64);
    let pid = syscall::invoke(syscall::SYS_GETPID, 0, 0);
    let uptime = syscall::invoke(syscall::SYS_UPTIME, 0, 0);
    let ram = syscall::invoke(syscall::SYS_MEMINFO, 0, 0);
    let sysver = syscall::invoke(syscall::SYS_SYSINFO, 0, 0);
    let pcount = syscall::invoke(syscall::SYS_PROC_COUNT, 0, 0);
    let fb = syscall::invoke(syscall::SYS_FB_INFO, 0, 0);
    kprintln!("  SYS_WRITE      -> {} bytes", written);
    kprintln!("  SYS_GETPID     -> {}", pid);
    kprintln!("  SYS_UPTIME     -> {} ticks", uptime);
    kprintln!("  SYS_MEMINFO    -> {} MiB", ram / (1024 * 1024));
    kprintln!("  SYS_PROC_COUNT -> {}", pcount);
    kprintln!("  SYS_FB_INFO    -> {}x{}", fb >> 32, fb & 0xFFFF_FFFF);
    kprintln!("  SYS_SYSINFO    -> 0x{:08x} (v{}.{}.{})", sysver, (sysver >> 16) & 0xFF, (sysver >> 8) & 0xFF, sysver & 0xFF);
    kprintln!("  Total int 0x80 invocations: {}", syscall::syscall_count());
}

fn cmd_elfinfo(path: &str) {
    if path.is_empty() {
        kprintln!("usage: elfinfo <path>");
        return;
    }
    match vfs::read_bytes(path) {
        Ok(bytes) => match elf::parse(&bytes) {
            Ok(info) => {
                kprint_colored!(COLOR_COBALT, "ELF64 Image: {} ({} bytes)\n", path, bytes.len());
                kprintln!("  Type:    ET_EXEC ({})  Machine: EM_X86_64 (0x{:x})", info.elf_type, info.machine);
                kprintln!("  Entry:   0x{:016x}", info.entry);
                for (i, ph) in info.phdrs.iter().enumerate() {
                    kprintln!(
                        "  PH[{}]:   type={} flags=0x{:x} vaddr=0x{:x} off=0x{:x} filesz={} memsz={}",
                        i, ph.p_type, ph.p_flags, ph.p_vaddr, ph.p_offset, ph.p_filesz, ph.p_memsz
                    );
                }
            }
            Err(e) => kprintln!("elfinfo: {}", e),
        },
        Err(e) => kprintln!("elfinfo: {}", e),
    }
}

fn cmd_exec(path: &str) {
    if path.is_empty() {
        kprintln!("usage: exec <elf-path>");
        return;
    }
    match vfs::read_bytes(path) {
        Ok(bytes) => match elf::load_and_exec(&bytes) {
            Ok(code) => {
                kprint_colored!(COLOR_EMERALD, "exec: ");
                kprintln!("'{}' exited with code {}", path, code);
            }
            Err(e) => {
                kprint_colored!(COLOR_ROSE, "exec: ");
                kprintln!("{}", e);
            }
        },
        Err(e) => kprintln!("exec: {}", e),
    }
}

fn cmd_diskinfo() {
    match diskfs::drive_info() {
        Some(info) => {
            kprint_colored!(COLOR_COBALT, "ATA Primary Slave Disk\n");
            kprintln!("  Model:      {}", info.model);
            kprintln!("  Capacity:   {} MiB ({} sectors)", info.size_mib(), info.sectors_lba28);
            kprintln!(
                "  OnyxFS:     {}",
                if diskfs::is_formatted() { "FORMATTED (ONYXFS01)" } else { "UNFORMATTED (run 'diskformat')" }
            );
        }
        None => kprintln!("diskinfo: no ATA Primary Slave disk detected"),
    }
}

fn cmd_diskformat() {
    match diskfs::format() {
        Ok(()) => kprintln!("diskformat: formatted ATA Primary Slave with ONYXFS01 (32 slots x 4 KiB)"),
        Err(e) => kprintln!("diskformat: {}", e),
    }
}

fn cmd_diskls() {
    match diskfs::list_files() {
        Ok(files) => {
            if files.is_empty() {
                kprintln!("(empty OnyxFS)");
                return;
            }
            for f in files {
                kprintln!("  {:<24} {} B  (LBA {}, {} sec)", f.name, f.size, f.start_lba, f.sector_count);
            }
        }
        Err(e) => kprintln!("diskls: {}", e),
    }
}

fn cmd_diskwrite(rest: &str) {
    let mut iter = rest.splitn(2, ' ');
    let name = iter.next().unwrap_or("").trim();
    let text = iter.next().unwrap_or("");
    if name.is_empty() {
        kprintln!("usage: diskwrite <name> <text>");
        return;
    }
    match diskfs::write_file(name, text.as_bytes()) {
        Ok(()) => kprintln!("diskwrite: wrote {} bytes to '{}'", text.len(), name),
        Err(e) => kprintln!("diskwrite: {}", e),
    }
}

fn cmd_diskcat(name: &str) {
    match diskfs::read_file(name) {
        Ok(bytes) => {
            let text = core::str::from_utf8(&bytes).unwrap_or("<binary data>");
            kprint!("{}", text);
            if !text.ends_with('\n') {
                kprintln!();
            }
        }
        Err(e) => kprintln!("diskcat: {}", e),
    }
}

fn cmd_diskrm(name: &str) {
    match diskfs::delete_file(name) {
        Ok(()) => kprintln!("deleted '{}' from OnyxFS", name),
        Err(e) => kprintln!("diskrm: {}", e),
    }
}

fn cmd_beep(rest: &str) {
    let mut iter = rest.split_whitespace();
    let freq = iter.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(440);
    let ticks = iter.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(4);
    kprintln!("Playing {} Hz tone for {} ticks on PIT Channel 2...", freq, ticks);
    speaker::beep(freq, ticks);
}

fn cmd_ls(path: Option<&str>) {
    match vfs::ls(path) {
        Ok(entries) => {
            if entries.is_empty() {
                kprint_colored!(COLOR_MUTED, "(empty)\n");
                return;
            }
            for (name, is_dir, size) in entries {
                if is_dir {
                    kprint_colored!(COLOR_COBALT, "  {}/", name);
                    kprint_colored!(COLOR_MUTED, "  <dir>\n");
                } else {
                    kprint_colored!(COLOR_CRISP_FG, "  {:<22}", name);
                    kprint_colored!(COLOR_MUTED, "{} B\n", size);
                }
            }
        }
        Err(e) => kprintln!("ls: {}", e),
    }
}

fn cmd_tree(root: &str) {
    kprintln!("{}", root);
    if let Ok(entries) = vfs::ls(Some(root)) {
        for (name, is_dir, _) in entries {
            kprintln!("  |-- {}{}", name, if is_dir { "/" } else { "" });
        }
    }
}

fn cmd_cd(path: &str) {
    let target = if path.is_empty() { "/home" } else { path };
    if let Err(e) = fs::cd(target) {
        kprintln!("cd: {}", e);
    }
}

fn cmd_cat(path: &str) {
    if path.is_empty() {
        kprintln!("usage: cat <file>");
        return;
    }
    match vfs::cat(path) {
        Ok(content) => {
            kprint!("{}", content);
            if !content.ends_with('\n') {
                kprintln!();
            }
        }
        Err(e) => kprintln!("cat: {}", e),
    }
}

fn cmd_stat(path: &str) {
    match vfs::stat(path) {
        Ok(st) => {
            kprintln!("path:  {}", st.path);
            kprintln!("kind:  {}", st.kind);
            kprintln!("size:  {} B", st.size);
            kprintln!("mount: {}", st.mount);
        }
        Err(e) => kprintln!("stat: {}", e),
    }
}

fn cmd_cp(rest: &str) {
    let mut iter = rest.split_whitespace();
    let src = iter.next().unwrap_or("");
    let dst = iter.next().unwrap_or("");
    if src.is_empty() || dst.is_empty() {
        kprintln!("usage: cp <src> <dst>");
        return;
    }
    match vfs::cp(src, dst) {
        Ok(n) => kprintln!("copied {} bytes: {} -> {}", n, src, dst),
        Err(e) => kprintln!("cp: {}", e),
    }
}

fn cmd_hexdump(path: &str) {
    if path.is_empty() {
        kprintln!("usage: hexdump <file>");
        return;
    }
    match vfs::read_bytes(path) {
        Ok(bytes) => {
            if bytes.is_empty() {
                kprintln!("(empty file)");
                return;
            }
            for (offset, chunk) in bytes.chunks(16).enumerate() {
                kprint_colored!(COLOR_MUTED, "{:08x}  ", offset * 16);
                for i in 0..16 {
                    if i < chunk.len() {
                        kprint!("{:02x} ", chunk[i]);
                    } else {
                        kprint!("   ");
                    }
                    if i == 7 {
                        kprint!(" ");
                    }
                }
                kprint!(" |");
                for &b in chunk {
                    let ch = if (0x20..=0x7E).contains(&b) { b as char } else { '.' };
                    kprint!("{}", ch);
                }
                kprintln!("|");
            }
        }
        Err(e) => kprintln!("hexdump: {}", e),
    }
}

fn cmd_mkdir(path: &str) {
    if let Err(e) = fs::mkdir(path) {
        kprintln!("mkdir: {}", e);
    }
}

fn cmd_touch(path: &str) {
    if let Err(e) = fs::touch(path) {
        kprintln!("touch: {}", e);
    }
}

fn cmd_write(rest: &str) {
    let mut iter = rest.splitn(2, ' ');
    let path = iter.next().unwrap_or("").trim();
    let content = iter.next().unwrap_or("");
    if path.is_empty() {
        kprintln!("usage: write <file> <text>");
        return;
    }
    if let Err(e) = vfs::write_file(path, content) {
        kprintln!("write: {}", e);
    }
}

fn cmd_rm(path: &str) {
    if let Err(e) = vfs::rm(path) {
        kprintln!("rm: {}", e);
    }
}

fn cmd_sh(path: &str) {
    if path.is_empty() {
        kprintln!("usage: sh <script-path>");
        return;
    }
    let depth = SH_DEPTH.fetch_add(1, Ordering::Relaxed);
    if depth >= MAX_SH_DEPTH {
        SH_DEPTH.fetch_sub(1, Ordering::Relaxed);
        kprintln!("sh: max script recursion depth ({}) exceeded", MAX_SH_DEPTH);
        return;
    }
    match vfs::cat(path) {
        Ok(script) => {
            for line in script.lines() {
                run_line(line);
            }
        }
        Err(e) => kprintln!("sh: {}", e),
    }
    SH_DEPTH.fetch_sub(1, Ordering::Relaxed);
}

fn cmd_env() {
    let env = ENV.lock();
    for (k, v) in env.iter() {
        kprintln!("{}={}", k, v);
    }
}

fn cmd_export(rest: &str) {
    if let Some((k, v)) = rest.split_once('=') {
        ENV.lock().insert(k.trim().to_string(), v.trim().to_string());
    } else {
        kprintln!("usage: export KEY=VALUE");
    }
}

fn cmd_calc(rest: &str) {
    let parts: Vec<&str> = rest.split_whitespace().collect();
    if parts.len() != 3 {
        kprintln!("usage: calc <a> <+|-|*|/|%> <b>");
        return;
    }
    let a = match parts[0].parse::<i64>() {
        Ok(n) => n,
        Err(_) => { kprintln!("invalid integer: {}", parts[0]); return; }
    };
    let b = match parts[2].parse::<i64>() {
        Ok(n) => n,
        Err(_) => { kprintln!("invalid integer: {}", parts[2]); return; }
    };
    let res = match parts[1] {
        "+" => a.checked_add(b),
        "-" => a.checked_sub(b),
        "*" => a.checked_mul(b),
        "/" => a.checked_div(b),
        "%" => a.checked_rem(b),
        _ => {
            kprintln!("invalid operator: {}", parts[1]);
            return;
        }
    };
    match res {
        Some(v) => kprintln!("{}", v),
        None => kprintln!("arithmetic overflow or division by zero"),
    }
}

fn cmd_ps() {
    kprint_colored!(COLOR_MUTED, "  {:<5} {:<5} {:<16} {:<9} {:<5} {}\n", "PID", "PPID", "NAME", "STATE", "PRIO", "CPU_TICKS");
    for proc in process::list_processes() {
        let color = match proc.state {
            process::ProcessState::Running => COLOR_EMERALD,
            process::ProcessState::Ready => COLOR_COBALT,
            process::ProcessState::Sleeping => COLOR_MUTED,
            process::ProcessState::Terminated => COLOR_ROSE,
        };
        kprint!("  {:<5} {:<5} {:<16} ", proc.pid, proc.ppid, proc.name);
        kprint_colored!(color, "{:<9}", proc.state.as_str());
        kprintln!(" {:<5} {}", proc.priority, proc.cpu_ticks);
    }
}

fn cmd_spawn(name: &str) {
    if name.is_empty() {
        kprintln!("usage: spawn <name>");
        return;
    }
    let pid = process::spawn_process(name);
    kprintln!("spawned '{}' with PID {}", name, pid);
}

fn cmd_renice(rest: &str) {
    let mut iter = rest.split_whitespace();
    let pid = iter.next().and_then(|s| s.parse::<u32>().ok());
    let prio = iter.next().and_then(|s| s.parse::<u8>().ok());
    match (pid, prio) {
        (Some(p), Some(pr)) => match process::renice(p, pr) {
            Ok(()) => kprintln!("updated PID {} priority to {}", p, pr),
            Err(e) => kprintln!("renice: {}", e),
        },
        _ => kprintln!("usage: renice <pid> <0|1|2>"),
    }
}

fn cmd_kill(arg: &str) {
    match arg.parse::<u32>() {
        Ok(pid) => match process::kill_process(pid) {
            Ok(()) => kprintln!("terminated PID {}", pid),
            Err(e) => kprintln!("kill: {}", e),
        },
        Err(_) => kprintln!("usage: kill <pid>"),
    }
}

fn cmd_color(theme: &str) {
    match theme {
        "obsidian" => framebuffer::set_palette(COLOR_CRISP_FG, COLOR_OBSIDIAN_BG),
        "matrix" => framebuffer::set_palette(COLOR_MATRIX_FG, COLOR_MATRIX_BG),
        "amber" => framebuffer::set_palette(COLOR_AMBER, COLOR_OBSIDIAN_BG),
        "cobalt" => framebuffer::set_palette(COLOR_COBALT, COLOR_OBSIDIAN_BG),
        _ => kprintln!("usage: color <obsidian|matrix|amber|cobalt>"),
    }
    refresh_status_bar();
}

fn cmd_reboot() {
    kprintln!("Rebooting via 8042 keyboard controller...");
    unsafe {
        Port::<u8>::new(0x64).write(0xFE);
    }
    hlt_loop();
}

fn cmd_shutdown() {
    kprintln!("Shutting down (QEMU ACPI poweroff)...");
    unsafe {
        Port::<u16>::new(0x604).write(0x2000);  // QEMU i440FX / PIIX4
        Port::<u16>::new(0xB004).write(0x2000); // Bochs / older QEMU
        Port::<u16>::new(0x4004).write(0x3400); // VirtualBox
    }
    kprintln!("Hardware poweroff unsupported; halting CPU.");
    hlt_loop();
}

pub async fn run_shell() {
    let mut input = InputStream::new();
    let mut line = String::new();
    let mut history: Vec<String> = Vec::new();
    let mut history_idx: Option<usize> = None;

    if let Ok(motd) = fs::cat("/etc/motd") {
        kprintln!();
        kprint_colored!(COLOR_MUTED, "{}", motd);
        kprintln!();
    }
    print_prompt();

    while let Some(event) = input.next().await {
        match event {
            InputEvent::Enter => {
                kprintln!();
                let submitted = line.clone();
                if !submitted.trim().is_empty() {
                    if history.len() >= MAX_HISTORY {
                        history.remove(0);
                    }
                    history.push(submitted.clone());
                }
                history_idx = None;
                line.clear();
                run_line(&submitted);
                print_prompt();
            }
            InputEvent::Backspace => {
                if line.pop().is_some() {
                    kprint!("\x08");
                }
            }
            InputEvent::Tab => {
                autocomplete(&mut line);
            }
            InputEvent::Escape => {}
            InputEvent::CtrlC => {
                kprintln!("^C");
                line.clear();
                history_idx = None;
                print_prompt();
            }
            InputEvent::CtrlL => {
                framebuffer::clear();
                print_prompt();
                kprint!("{}", line);
            }
            InputEvent::Char(ch) => {
                line.push(ch);
                kprint!("{}", ch);
            }
            InputEvent::ArrowUp => {
                if history.is_empty() {
                    continue;
                }
                let next_idx = match history_idx {
                    None => history.len() - 1,
                    Some(0) => 0,
                    Some(i) => i - 1,
                };
                history_idx = Some(next_idx);
                let cmd = history[next_idx].clone();
                replace_input_line(&mut line, &cmd);
            }
            InputEvent::ArrowDown => {
                if let Some(i) = history_idx {
                    if i + 1 < history.len() {
                        history_idx = Some(i + 1);
                        let cmd = history[i + 1].clone();
                        replace_input_line(&mut line, &cmd);
                    } else {
                        history_idx = None;
                        replace_input_line(&mut line, "");
                    }
                }
            }
        }
    }
}
