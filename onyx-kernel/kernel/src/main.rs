#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]

extern crate alloc;

mod allocator;
mod ata;
mod diskfs;
mod dmesg;
mod elf;
mod framebuffer;
mod fs;
mod gdt;
mod gui;
mod interrupts;
mod ipc;
mod ktest;
mod memory;
mod mouse;
mod net;
mod pci;
mod process;
mod rtc;
mod scheduler;
mod serial;
mod shell;
mod speaker;
mod syscall;
mod task;
mod usermode;
mod vfs;

use bootloader_api::config::Mapping;
use bootloader_api::{entry_point, BootInfo, BootloaderConfig};
use core::panic::PanicInfo;
use x86_64::VirtAddr;

use crate::task::executor::Executor;
use crate::task::Task;

pub static BOOTLOADER_CONFIG: BootloaderConfig = {
    let mut config = BootloaderConfig::new_default();
    config.mappings.physical_memory = Some(Mapping::Dynamic);
    config
};

entry_point!(kernel_main, config = &BOOTLOADER_CONFIG);

pub fn hlt_loop() -> ! {
    loop {
        x86_64::instructions::hlt();
    }
}

fn kernel_main(boot_info: &'static mut BootInfo) -> ! {
    serial::init();
    serial_println!("\n=== Onyx Kernel v2.0.0 boot ===");

    let (fb_w, fb_h) = if let Some(fb) = boot_info.framebuffer.as_mut() {
        let info = fb.info();
        framebuffer::init(fb);
        (info.width, info.height)
    } else {
        serial_println!("[WARN] No framebuffer provided by bootloader");
        (1280, 800)
    };
    framebuffer::status_ok("Serial + Framebuffer", "COM1 0x3F8 (IRQ4) & double-buf compositor");

    gdt::init();
    framebuffer::status_ok("GDT & TSS", "Ring-0/Ring-3 segments + IST0 + RSP0");

    interrupts::init_idt();
    interrupts::init_pics();
    syscall::init();
    framebuffer::status_ok("IDT, PIC & Syscalls", "IRQ0/1/4/12 + 16-call DPL3 int 0x80");

    let phys_mem_offset = VirtAddr::new(
        boot_info
            .physical_memory_offset
            .into_option()
            .expect("physical_memory_offset not mapped by bootloader"),
    );
    let mut mapper = unsafe { memory::init(phys_mem_offset) };
    let mut frame_allocator =
        unsafe { memory::BootInfoFrameAllocator::init(&boot_info.memory_regions) };
    let mem_stats = memory::stats();
    framebuffer::status_ok("Paging & Frame Alloc", "OffsetPageTable (CR3) + MMIO mapper");
    serial_println!(
        "       usable RAM: {} MiB ({} frames)",
        mem_stats.total_usable_bytes / (1024 * 1024),
        mem_stats.total_frames
    );

    allocator::init_heap(&mut mapper, &mut frame_allocator)
        .expect("kernel heap initialization failed");
    memory::store_manager(mapper, frame_allocator);
    framebuffer::status_ok("Kernel Heap", "16 MiB mapped at 0x4444_4444_0000");

    let dt = rtc::read_datetime();
    let pci_count = pci::device_count();
    let ata_info = ata::identify();
    let mouse_ok = mouse::init(fb_w, fb_h);
    serial_println!(
        "       RTC: {}  |  PCI: {}  |  PS/2 Mouse: {}",
        dt,
        pci_count,
        if mouse_ok { "IRQ12 ready" } else { "unavailable" }
    );
    if let Some(ref d) = ata_info {
        serial_println!(
            "       ATA Slave: {} ({} MiB, {} sectors)",
            d.model,
            d.size_mib(),
            d.sectors_lba28
        );
    }
    framebuffer::status_ok("Hardware Drivers", "RTC, PCI, PIT2, PS/2 Mouse, ATA PIO");

    if let Some(n) = net::init() {
        serial_println!(
            "       E1000 MAC: {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}  link={}",
            n.mac[0], n.mac[1], n.mac[2], n.mac[3], n.mac[4], n.mac[5],
            if n.link_up { "UP" } else { "DOWN" }
        );
        framebuffer::status_ok("Intel E1000 NIC", "8086:100e RX+TX DMA (ARP/IPv4/ICMP/UDP)");
    } else {
        framebuffer::status_ok("Network", "no E1000 NIC detected");
    }

    fs::init();
    ipc::init();
    process::init();
    scheduler::init();
    framebuffer::status_ok("VFS, IPC & Scheduler", "/, /disk, /proc + x86_64 multi-thread");

    shell::refresh_status_bar();

    x86_64::instructions::interrupts::enable();
    net::wait_link_up(24);
    framebuffer::status_ok("Hardware Interrupts", "sti enabled; launching Onyx v2.0.0 shell");

    let mut executor = Executor::new();
    executor.spawn(Task::new(shell::run_shell()));
    executor.run();
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    x86_64::instructions::interrupts::disable();
    framebuffer::panic_print(info);
    hlt_loop();
}
