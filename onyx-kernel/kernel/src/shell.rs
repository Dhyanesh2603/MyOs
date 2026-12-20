use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use futures_util::stream::StreamExt;
use raw_cpuid::CpuId;
use x86_64::instructions::port::Port;

use crate::framebuffer::{
    COLOR_AMBER, COLOR_COBALT, COLOR_CRISP_FG, COLOR_EMERALD, COLOR_MATRIX_BG, COLOR_MATRIX_FG,
    COLOR_MUTED, COLOR_OBSIDIAN_BG, COLOR_ROSE,
};
use crate::task::keyboard::{InputEvent, InputStream};
use crate::{
    allocator, diskfs, elf, framebuffer, fs, hlt_loop, interrupts, kprint, kprint_colored,
    kprintln, ktest, memory, pci, process, rtc, speaker, syscall,
};

const MAX_HISTORY: usize = 32;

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
        "clear" => framebuffer::clear(),
        "uname" => cmd_uname(),
        "neofetch" => cmd_neofetch(),
        "uptime" => cmd_uptime(),
        "date" => cmd_date(),
        "meminfo" => cmd_meminfo(),
        "cpuinfo" => cmd_cpuinfo(),
        "lspci" => cmd_lspci(),
        "syscall" => cmd_syscall(),
        "ktest" => {
            let _ = ktest::run_all();
        }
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
        "cd" => cmd_cd(rest),
        "cat" => cmd_cat(rest),
        "hexdump" => cmd_hexdump(rest),
        "mkdir" => cmd_mkdir(rest),
        "touch" => cmd_touch(rest),
        "write" => cmd_write(rest),
        "rm" => cmd_rm(rest),
        "ps" => cmd_ps(),
        "spawn" => cmd_spawn(rest),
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
    kprint_colored!(COLOR_COBALT, "Onyx Kernel v0.3.0 Built-in Commands\n");
    kprint_colored!(COLOR_MUTED, "------------------------------------\n");
    let entries = [
        ("help", "List all available kernel commands"),
        ("clear", "Clear the console viewport"),
        ("uname", "Show kernel version and target architecture"),
        ("neofetch", "Display full bare-metal system telemetry card"),
        ("uptime", "Show PIT ticks, IRQ count, and uptime"),
        ("date", "Read live CMOS Real-Time Clock (UTC)"),
        ("meminfo", "Show physical RAM and 2 MiB kernel heap stats"),
        ("cpuinfo", "Query CPUID vendor, brand, and feature flags"),
        ("lspci", "Enumerate PCI configuration space devices"),
        ("syscall", "Test software interrupt int 0x80 syscalls"),
        ("ktest", "Run 10-test Ring-0 + Ring-3 self-test suite"),
        ("elfinfo <path>", "Inspect ELF64 header and PT_LOAD segments"),
        ("exec <path>", "Load & execute ELF64 binary in Ring-3 (CPL=3)"),
        ("diskinfo", "Show ATA Primary Slave & OnyxFS status"),
        ("diskformat", "Format ATA disk with persistent OnyxFS"),
        ("diskls", "List persistent files on OnyxFS"),
        ("diskwrite <f> <t>", "Write persistent file to ATA disk"),
        ("diskcat <file>", "Read persistent file from ATA disk"),
        ("diskrm <file>", "Delete persistent file from OnyxFS"),
        ("beep [hz] [ticks]", "Play tone on PIT Channel 2 PC speaker"),
        ("demo", "Render raw framebuffer pixel graphics showcase"),
        ("ls [path]", "List directory entries in RamFS"),
        ("cd <path>", "Change working directory"),
        ("pwd", "Print current working directory"),
        ("cat <file>", "Print contents of a RamFS file"),
        ("hexdump <file>", "Dump RamFS file bytes in hex + ASCII"),
        ("mkdir <dir>", "Create a RamFS directory"),
        ("touch <file>", "Create an empty RamFS file"),
        ("write <file> <text>", "Write text to a RamFS file"),
        ("rm <path>", "Remove a RamFS file or empty directory"),
        ("ps", "List kernel processes and CPU ticks"),
        ("spawn <name>", "Spawn a tracked kernel task entry"),
        ("kill <pid>", "Terminate a user-spawned kernel task"),
        ("echo <text>", "Print text to console"),
        ("color <theme>", "Switch palette: obsidian|matrix|amber|cobalt"),
        ("reboot", "Reset system via 8042 keyboard controller"),
        ("shutdown", "Power off (QEMU ACPI) or halt CPU"),
    ];
    for (name, desc) in &entries {
        kprint_colored!(COLOR_EMERALD, "  {:<20}", name);
        kprintln!("{}", desc);
    }
}

fn cmd_uname() {
    kprintln!("Onyx Kernel v0.3.0 x86_64-unknown-none #![no_std] Rust (Ring-0 + Ring-3)");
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
    let ticks = interrupts::ticks();
    let irqs = interrupts::irq_count();
    let syscalls = syscall::syscall_count();
    let disk_str = match diskfs::drive_info() {
        Some(d) => format!("{} ({} MiB)", d.model, d.size_mib()),
        None => String::from("none attached"),
    };

    kprint_colored!(COLOR_COBALT, "   ____  _   ___   ____  __   \n");
    kprint_colored!(COLOR_COBALT, "  / __ \\| \\ | \\ \\ / /\\ \\/ /   ");
    kprint_colored!(COLOR_EMERALD, "onyx@kernel\n");
    kprint_colored!(COLOR_COBALT, " | |  | |  \\| |\\ V /  \\  /    ");
    kprintln!("OS:      Onyx Kernel v0.3.0 (x86_64)");
    kprint_colored!(COLOR_COBALT, " | |  | | . ` | | |   /  \\    ");
    kprintln!("CPU:     {}", cpu_brand);
    kprint_colored!(COLOR_COBALT, " | |__| | |\\  | | |  / /\\ \\   ");
    kprintln!(
        "Memory:  {} MiB usable ({} frames)",
        mem.total_usable_bytes / (1024 * 1024),
        mem.total_frames
    );
    kprint_colored!(COLOR_COBALT, "  \\____/|_| \\_| |_| /_/  \\_\\  ");
    kprintln!(
        "Heap:    {} KiB / {} KiB used",
        heap_used / 1024,
        heap_total / 1024
    );
    kprintln!("                              Disk:    {}", disk_str);
    kprintln!(
        "                              PCI:     {} device(s) enumerated",
        pci_count
    );
    kprintln!("                              RTC:     {}", dt);
    kprintln!(
        "                              Stats:   {} ticks | {} IRQs | {} syscalls",
        ticks, irqs, syscalls
    );
}

fn cmd_uptime() {
    let ticks = interrupts::ticks();
    let seconds = ticks / 18;
    let mins = seconds / 60;
    let secs = seconds % 60;
    kprintln!(
        "ticks: {}  uptime: {}m {}s  irqs: {}  syscalls: {} (PIT ~18.2 Hz)",
        ticks,
        mins,
        secs,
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
    let total_mib = mem.total_usable_bytes / (1024 * 1024);
    let alloc_kib = (mem.allocated_frames * 4096) / 1024;
    let heap_free = heap_total.saturating_sub(heap_used);

    kprint_colored!(COLOR_COBALT, "Physical Memory (Bootloader Map)\n");
    kprintln!(
        "  Usable RAM:       {} MiB ({} bytes)",
        total_mib, mem.total_usable_bytes
    );
    kprintln!(
        "  4 KiB Frames:     {} total, {} allocated ({} KiB)",
        mem.total_frames, mem.allocated_frames, alloc_kib
    );

    kprint_colored!(COLOR_COBALT, "Kernel Heap (linked_list_allocator)\n");
    kprintln!(
        "  Heap Range:       0x{:x} ({} KiB)",
        allocator::HEAP_START,
        allocator::HEAP_SIZE / 1024
    );
    kprintln!(
        "  Heap Usage:       {} bytes used / {} bytes free ({} bytes total)",
        heap_used, heap_free, heap_total
    );
}

fn cmd_cpuinfo() {
    let cpuid = CpuId::new();
    kprint_colored!(COLOR_COBALT, "CPU Identification (CPUID)\n");
    if let Some(vf) = cpuid.get_vendor_info() {
        kprintln!("  Vendor:   {}", vf.as_str());
    } else {
        kprintln!("  Vendor:   unknown");
    }
    if let Some(brand) = cpuid.get_processor_brand_string() {
        kprintln!("  Brand:    {}", brand.as_str().trim());
    } else {
        kprintln!("  Brand:    unavailable");
    }
    if let Some(fi) = cpuid.get_feature_info() {
        kprint!("  Features: ");
        let mut flags = Vec::new();
        if fi.has_sse() {
            flags.push("sse");
        }
        if fi.has_sse2() {
            flags.push("sse2");
        }
        if fi.has_sse3() {
            flags.push("sse3");
        }
        if fi.has_sse41() {
            flags.push("sse4.1");
        }
        if fi.has_sse42() {
            flags.push("sse4.2");
        }
        if fi.has_avx() {
            flags.push("avx");
        }
        if fi.has_apic() {
            flags.push("apic");
        }
        if fi.has_msr() {
            flags.push("msr");
        }
        if fi.has_tsc() {
            flags.push("tsc");
        }
        if fi.has_xsave() {
            flags.push("xsave");
        }
        if fi.has_fpu() {
            flags.push("fpu");
        }
        kprintln!("{}", flags.join(" "));
    }
}

fn cmd_lspci() {
    let devices = pci::scan();
    kprint_colored!(
        COLOR_MUTED,
        "  {:<9} {:<11} {:<18} {}\n",
        "BDF",
        "VENDOR:DEV",
        "VENDOR",
        "CLASS"
    );
    for dev in &devices {
        kprintln!(
            "  {:02x}:{:02x}.{:<2} {:04x}:{:04x}   {:<18} {} (0x{:02x}.{:02x})",
            dev.bus,
            dev.device,
            dev.function,
            dev.vendor_id,
            dev.device_id,
            dev.vendor_name(),
            dev.class_name(),
            dev.class_code,
            dev.subclass
        );
    }
    kprintln!("Total PCI devices: {}", devices.len());
}

fn cmd_syscall() {
    kprint_colored!(COLOR_COBALT, "Testing int 0x80 Software Interrupt Syscalls\n");
    let msg = b"  SYS_WRITE: hello from int 0x80!\n";
    let written = syscall::invoke(syscall::SYS_WRITE, msg.as_ptr() as u64, msg.len() as u64);
    let pid = syscall::invoke(syscall::SYS_GETPID, 0, 0);
    let uptime = syscall::invoke(syscall::SYS_UPTIME, 0, 0);
    let ram = syscall::invoke(syscall::SYS_MEMINFO, 0, 0);
    let heap_used = syscall::invoke(syscall::SYS_MEMINFO, 1, 0);
    let epoch = syscall::invoke(syscall::SYS_TIME_EPOCH, 0, 0);

    kprintln!("  SYS_WRITE      -> {} bytes", written);
    kprintln!("  SYS_GETPID     -> {}", pid);
    kprintln!("  SYS_UPTIME     -> {} ticks", uptime);
    kprintln!("  SYS_MEMINFO(0) -> {} MiB usable RAM", ram / (1024 * 1024));
    kprintln!("  SYS_MEMINFO(1) -> {} bytes heap used", heap_used);
    kprintln!("  SYS_TIME_EPOCH -> {}", epoch);
    kprintln!("  Total int 0x80 invocations: {}", syscall::syscall_count());
}

fn cmd_elfinfo(path: &str) {
    if path.is_empty() {
        kprintln!("usage: elfinfo <path>");
        return;
    }
    match fs::read_bytes(path) {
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
            Err(e) => {
                kprint_colored!(COLOR_ROSE, "elfinfo: ");
                kprintln!("{}", e);
            }
        },
        Err(e) => {
            kprint_colored!(COLOR_ROSE, "elfinfo: ");
            kprintln!("{}", e);
        }
    }
}

fn cmd_exec(path: &str) {
    if path.is_empty() {
        kprintln!("usage: exec <elf-path>");
        return;
    }
    match fs::read_bytes(path) {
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
        Err(e) => {
            kprint_colored!(COLOR_ROSE, "exec: ");
            kprintln!("{}", e);
        }
    }
}

fn cmd_diskinfo() {
    match diskfs::drive_info() {
        Some(info) => {
            let formatted = diskfs::is_formatted();
            kprint_colored!(COLOR_COBALT, "ATA Primary Slave Disk\n");
            kprintln!("  Model:      {}", info.model);
            kprintln!("  Capacity:   {} MiB ({} sectors)", info.size_mib(), info.sectors_lba28);
            kprintln!(
                "  OnyxFS:     {}",
                if formatted { "FORMATTED (ONYXFS01)" } else { "UNFORMATTED (run 'diskformat')" }
            );
        }
        None => {
            kprint_colored!(COLOR_ROSE, "diskinfo: ");
            kprintln!("no ATA Primary Slave disk detected");
        }
    }
}

fn cmd_diskformat() {
    match diskfs::format() {
        Ok(()) => {
            kprint_colored!(COLOR_EMERALD, "diskformat: ");
            kprintln!("formatted ATA Primary Slave with ONYXFS01 (32 slots x 4 KiB)");
        }
        Err(e) => {
            kprint_colored!(COLOR_ROSE, "diskformat: ");
            kprintln!("{}", e);
        }
    }
}

fn cmd_diskls() {
    match diskfs::list_files() {
        Ok(files) => {
            if files.is_empty() {
                kprint_colored!(COLOR_MUTED, "(empty OnyxFS)\n");
                return;
            }
            for f in files {
                kprint_colored!(COLOR_CRISP_FG, "  {:<24}", f.name);
                kprint_colored!(COLOR_MUTED, "{} B  (LBA {}, {} sec)\n", f.size, f.start_lba, f.sector_count);
            }
        }
        Err(e) => {
            kprint_colored!(COLOR_ROSE, "diskls: ");
            kprintln!("{}", e);
        }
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
        Ok(()) => {
            kprint_colored!(COLOR_EMERALD, "diskwrite: ");
            kprintln!("wrote {} bytes to '{}'", text.len(), name);
        }
        Err(e) => {
            kprint_colored!(COLOR_ROSE, "diskwrite: ");
            kprintln!("{}", e);
        }
    }
}

fn cmd_diskcat(name: &str) {
    if name.is_empty() {
        kprintln!("usage: diskcat <name>");
        return;
    }
    match diskfs::read_file(name) {
        Ok(bytes) => {
            let text = core::str::from_utf8(&bytes).unwrap_or("<binary data>");
            kprint!("{}", text);
            if !text.ends_with('\n') {
                kprintln!();
            }
        }
        Err(e) => {
            kprint_colored!(COLOR_ROSE, "diskcat: ");
            kprintln!("{}", e);
        }
    }
}

fn cmd_diskrm(name: &str) {
    if name.is_empty() {
        kprintln!("usage: diskrm <name>");
        return;
    }
    match diskfs::delete_file(name) {
        Ok(()) => kprintln!("deleted '{}' from OnyxFS", name),
        Err(e) => {
            kprint_colored!(COLOR_ROSE, "diskrm: ");
            kprintln!("{}", e);
        }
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
    match fs::ls(path) {
        Ok(entries) => {
            if entries.is_empty() {
                kprint_colored!(COLOR_MUTED, "(empty)\n");
                return;
            }
            for (name, is_dir, size) in entries {
                if is_dir {
                    kprint_colored!(COLOR_COBALT, "  {}/", name);
                    kprint_colored!(COLOR_MUTED, "  <dir, {} entries>\n", size);
                } else {
                    kprint_colored!(COLOR_CRISP_FG, "  {:<20}", name);
                    kprint_colored!(COLOR_MUTED, "{} B\n", size);
                }
            }
        }
        Err(e) => {
            kprint_colored!(COLOR_ROSE, "ls: ");
            kprintln!("{}", e);
        }
    }
}

fn cmd_cd(path: &str) {
    let target = if path.is_empty() { "/home" } else { path };
    if let Err(e) = fs::cd(target) {
        kprint_colored!(COLOR_ROSE, "cd: ");
        kprintln!("{}", e);
    }
}

fn cmd_cat(path: &str) {
    if path.is_empty() {
        kprintln!("usage: cat <file>");
        return;
    }
    match fs::cat(path) {
        Ok(content) => {
            kprint!("{}", content);
            if !content.ends_with('\n') {
                kprintln!();
            }
        }
        Err(e) => {
            kprint_colored!(COLOR_ROSE, "cat: ");
            kprintln!("{}", e);
        }
    }
}

fn cmd_hexdump(path: &str) {
    if path.is_empty() {
        kprintln!("usage: hexdump <file>");
        return;
    }
    match fs::read_bytes(path) {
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
                    let ch = if (0x20..=0x7E).contains(&b) {
                        b as char
                    } else {
                        '.'
                    };
                    kprint!("{}", ch);
                }
                kprintln!("|");
            }
        }
        Err(e) => {
            kprint_colored!(COLOR_ROSE, "hexdump: ");
            kprintln!("{}", e);
        }
    }
}

fn cmd_mkdir(path: &str) {
    if path.is_empty() {
        kprintln!("usage: mkdir <dir>");
        return;
    }
    if let Err(e) = fs::mkdir(path) {
        kprint_colored!(COLOR_ROSE, "mkdir: ");
        kprintln!("{}", e);
    }
}

fn cmd_touch(path: &str) {
    if path.is_empty() {
        kprintln!("usage: touch <file>");
        return;
    }
    if let Err(e) = fs::touch(path) {
        kprint_colored!(COLOR_ROSE, "touch: ");
        kprintln!("{}", e);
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
    if let Err(e) = fs::write_file(path, content) {
        kprint_colored!(COLOR_ROSE, "write: ");
        kprintln!("{}", e);
    }
}

fn cmd_rm(path: &str) {
    if path.is_empty() {
        kprintln!("usage: rm <path>");
        return;
    }
    if let Err(e) = fs::rm(path) {
        kprint_colored!(COLOR_ROSE, "rm: ");
        kprintln!("{}", e);
    }
}

fn cmd_ps() {
    kprint_colored!(
        COLOR_MUTED,
        "  {:<5} {:<16} {:<9} {:<8} {}\n",
        "PID",
        "NAME",
        "STATE",
        "START",
        "CPU_TICKS"
    );
    for proc in process::list_processes() {
        let color = match proc.state {
            process::ProcessState::Running => COLOR_EMERALD,
            process::ProcessState::Ready => COLOR_COBALT,
            process::ProcessState::Sleeping => COLOR_MUTED,
            process::ProcessState::Terminated => COLOR_ROSE,
        };
        kprint!("  {:<5} {:<16} ", proc.pid, proc.name);
        kprint_colored!(color, "{:<9}", proc.state.as_str());
        kprintln!(" {:<8} {}", proc.created_tick, proc.cpu_ticks);
    }
}

fn cmd_spawn(name: &str) {
    if name.is_empty() {
        kprintln!("usage: spawn <name>");
        return;
    }
    let pid = process::spawn_process(name);
    kprint_colored!(COLOR_EMERALD, "spawned ");
    kprintln!("'{}' with PID {}", name, pid);
}

fn cmd_kill(arg: &str) {
    match arg.parse::<u32>() {
        Ok(pid) => match process::kill_process(pid) {
            Ok(()) => kprintln!("terminated PID {}", pid),
            Err(e) => {
                kprint_colored!(COLOR_ROSE, "kill: ");
                kprintln!("{}", e);
            }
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
        let mut port = Port::<u8>::new(0x64);
        port.write(0xFE);
    }
    hlt_loop();
}

fn cmd_shutdown() {
    kprintln!("Shutting down (QEMU ACPI poweroff)...");
    unsafe {
        let mut port = Port::<u16>::new(0x604);
        port.write(0x2000);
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
                dispatch(&submitted);
                print_prompt();
            }
            InputEvent::Backspace => {
                if line.pop().is_some() {
                    kprint!("\x08");
                }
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
