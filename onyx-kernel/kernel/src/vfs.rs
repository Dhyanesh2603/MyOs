use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use raw_cpuid::CpuId;

use crate::{allocator, diskfs, fs, interrupts, memory, net, pci, scheduler, syscall};

#[derive(Clone, Debug)]
pub struct VfsStat {
    pub path: String,
    pub kind: &'static str,
    pub size: usize,
    pub mount: &'static str,
}

pub fn normalize(path: &str) -> String {
    let mut parts: Vec<String> = if path.starts_with('/') {
        Vec::new()
    } else {
        fs::pwd()
            .split('/')
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .collect()
    };

    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other.to_string()),
        }
    }

    if parts.is_empty() {
        String::from("/")
    } else {
        let mut out = String::new();
        for p in parts {
            out.push('/');
            out.push_str(&p);
        }
        out
    }
}

fn read_proc_file(name: &str) -> Result<String, &'static str> {
    match name {
        "version" => Ok(String::from(
            "Onyx Kernel v2.0.0 x86_64-unknown-none #![no_std] Rust (Ring-0 + Ring-3 + GUI + Net)\n",
        )),
        "uptime" => {
            let ticks = interrupts::ticks();
            Ok(format!(
                "ticks={} seconds={} irqs={} syscalls={}\n",
                ticks,
                ticks / 18,
                interrupts::irq_count(),
                syscall::syscall_count()
            ))
        }
        "meminfo" => {
            let mem = memory::stats();
            let (used, total) = allocator::heap_stats();
            Ok(format!(
                "MemTotal: {} KiB\nFramesTotal: {}\nFramesAlloc: {}\nHeapTotal: {} B\nHeapUsed: {} B\nHeapFree: {} B\n",
                mem.total_usable_bytes / 1024,
                mem.total_frames,
                mem.allocated_frames,
                total,
                used,
                total.saturating_sub(used)
            ))
        }
        "cpuinfo" => {
            let cpuid = CpuId::new();
            let vendor = cpuid
                .get_vendor_info()
                .map(|v| String::from(v.as_str()))
                .unwrap_or_else(|| String::from("unknown"));
            let brand = cpuid
                .get_processor_brand_string()
                .map(|b| String::from(b.as_str().trim()))
                .unwrap_or_else(|| String::from("unavailable"));
            Ok(format!("vendor: {}\nbrand: {}\n", vendor, brand))
        }
        "pci" => {
            let mut out = String::new();
            for dev in pci::scan() {
                out.push_str(&format!(
                    "{:02x}:{:02x}.{} {:04x}:{:04x} {} ({})\n",
                    dev.bus,
                    dev.device,
                    dev.function,
                    dev.vendor_id,
                    dev.device_id,
                    dev.vendor_name(),
                    dev.class_name()
                ));
            }
            Ok(out)
        }
        "net" => match net::info() {
            Some(n) => {
                let mut out = format!(
                    "iface: e1000\nbdf: {:02x}:{:02x}.{}\nbar0: 0x{:x}\nmac: {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}\nlink: {}\nip: {}.{}.{}.{}\ngateway: {}.{}.{}.{}\ndns: {}.{}.{}.{}\ntx_packets: {}\nrx_packets: {}\n",
                    n.bdf.0,
                    n.bdf.1,
                    n.bdf.2,
                    n.bar0_phys,
                    n.mac[0], n.mac[1], n.mac[2], n.mac[3], n.mac[4], n.mac[5],
                    if n.link_up { "UP" } else { "DOWN" },
                    n.ip[0], n.ip[1], n.ip[2], n.ip[3],
                    n.gateway[0], n.gateway[1], n.gateway[2], n.gateway[3],
                    n.dns[0], n.dns[1], n.dns[2], n.dns[3],
                    n.tx_packets,
                    n.rx_packets
                );
                for (ip, mac) in net::arp_table() {
                    out.push_str(&format!(
                        "arp: {}.{}.{}.{} -> {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}\n",
                        ip[0], ip[1], ip[2], ip[3],
                        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
                    ));
                }
                Ok(out)
            }
            None => Ok(String::from("iface: none\n")),
        },
        "sched" => {
            let mut out = format!("context_switches: {}\n", scheduler::context_switches());
            for t in scheduler::snapshot() {
                out.push_str(&format!(
                    "tid={} name={} state={} prio={} ticks={} switches={}\n",
                    t.tid,
                    t.name,
                    t.state.as_str(),
                    t.priority,
                    t.ticks,
                    t.switches
                ));
            }
            Ok(out)
        }
        _ => Err("no such virtual file in /proc"),
    }
}

pub fn ls(path: Option<&str>) -> Result<Vec<(String, bool, usize)>, &'static str> {
    let norm = match path {
        Some(p) if !p.trim().is_empty() => normalize(p.trim()),
        _ => fs::pwd(),
    };

    if norm == "/" {
        let mut entries = fs::ls(Some("/"))?;
        entries.push((String::from("disk"), true, 0));
        entries.push((String::from("proc"), true, 7));
        return Ok(entries);
    }

    if norm == "/proc" {
        let names = ["cpuinfo", "meminfo", "net", "pci", "sched", "uptime", "version"];
        let mut out = Vec::new();
        for name in names {
            let size = read_proc_file(name).map(|s| s.len()).unwrap_or(0);
            out.push((String::from(name), false, size));
        }
        return Ok(out);
    }

    if norm == "/disk" {
        let files = diskfs::list_files()?;
        return Ok(files
            .into_iter()
            .map(|f| (f.name, false, f.size as usize))
            .collect());
    }

    fs::ls(Some(&norm))
}

fn is_under_mount(norm: &str, mount: &str) -> bool {
    norm == mount
        || (norm.starts_with(mount) && norm.as_bytes().get(mount.len()) == Some(&b'/'))
}

pub fn read_bytes(path: &str) -> Result<Vec<u8>, &'static str> {
    let norm = normalize(path);
    if norm == "/proc" || norm == "/disk" {
        return Err("is a directory");
    }
    if let Some(name) = norm.strip_prefix("/proc/") {
        return read_proc_file(name).map(|s| s.into_bytes());
    }
    if let Some(name) = norm.strip_prefix("/disk/") {
        return diskfs::read_file(name);
    }
    fs::read_bytes(&norm)
}

pub fn cat(path: &str) -> Result<String, &'static str> {
    let norm = normalize(path);
    if norm == "/proc" || norm == "/disk" {
        return Err("is a directory");
    }
    if let Some(name) = norm.strip_prefix("/proc/") {
        return read_proc_file(name);
    }
    if let Some(name) = norm.strip_prefix("/disk/") {
        let bytes = diskfs::read_file(name)?;
        return String::from_utf8(bytes).map_err(|_| "binary file (use hexdump)");
    }
    fs::cat(&norm)
}

pub fn write_file(path: &str, content: &str) -> Result<(), &'static str> {
    let norm = normalize(path);
    if is_under_mount(&norm, "/proc") {
        return Err("/proc is read-only virtual telemetry");
    }
    if norm == "/disk" {
        return Err("is a directory");
    }
    if let Some(name) = norm.strip_prefix("/disk/") {
        return diskfs::write_file(name, content.as_bytes());
    }
    fs::write_file(&norm, content)
}

pub fn append_file(path: &str, content: &str) -> Result<(), &'static str> {
    let existing = match cat(path) {
        Ok(s) => s,
        Err("no such file or directory") | Err("file not found on OnyxFS") => String::new(),
        Err(e) => return Err(e),
    };
    let mut combined = existing;
    combined.push_str(content);
    write_file(path, &combined)
}

pub fn rm(path: &str) -> Result<(), &'static str> {
    let norm = normalize(path);
    if is_under_mount(&norm, "/proc") {
        return Err("/proc is read-only");
    }
    if norm == "/disk" {
        return Err("cannot remove mount point /disk");
    }
    if let Some(name) = norm.strip_prefix("/disk/") {
        return diskfs::delete_file(name);
    }
    fs::rm(&norm)
}

pub fn cp(src: &str, dst: &str) -> Result<usize, &'static str> {
    let data = read_bytes(src)?;
    let len = data.len();
    let norm_dst = normalize(dst);
    if is_under_mount(&norm_dst, "/proc") {
        return Err("/proc is read-only");
    }
    if norm_dst == "/disk" {
        return Err("is a directory");
    }
    if let Some(name) = norm_dst.strip_prefix("/disk/") {
        diskfs::write_file(name, &data)?;
        return Ok(len);
    }
    let text = String::from_utf8(data).map_err(|_| "binary copy to RamFS unsupported via cp")?;
    fs::write_file(&norm_dst, &text)?;
    Ok(len)
}

pub fn stat(path: &str) -> Result<VfsStat, &'static str> {
    let norm = normalize(path);
    if norm == "/proc" {
        return Ok(VfsStat {
            path: norm,
            kind: "dir",
            size: 7,
            mount: "procfs",
        });
    }
    if let Some(name) = norm.strip_prefix("/proc/") {
        let data = read_proc_file(name)?;
        return Ok(VfsStat {
            path: norm,
            kind: "virtual",
            size: data.len(),
            mount: "procfs",
        });
    }
    if norm == "/disk" {
        let count = diskfs::list_files().map(|f| f.len()).unwrap_or(0);
        return Ok(VfsStat {
            path: norm,
            kind: "dir",
            size: count,
            mount: "onyxfs (ata-slave)",
        });
    }
    if let Some(name) = norm.strip_prefix("/disk/") {
        let data = diskfs::read_file(name)?;
        return Ok(VfsStat {
            path: norm,
            kind: "file",
            size: data.len(),
            mount: "onyxfs (ata-slave)",
        });
    }
    match read_bytes(&norm) {
        Ok(b) => Ok(VfsStat {
            path: norm,
            kind: "file",
            size: b.len(),
            mount: "ramfs",
        }),
        Err(_) => {
            let entries = fs::ls(Some(&norm))?;
            Ok(VfsStat {
                path: norm,
                kind: "dir",
                size: entries.len(),
                mount: "ramfs",
            })
        }
    }
}
