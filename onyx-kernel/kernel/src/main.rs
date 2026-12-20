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
mod interrupts;
mod ipc;
mod ktest;
mod memory;
mod net;
mod pci;
mod process;
mod rtc;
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

use crate::framebuffer::COLOR_ROSE;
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
    serial_println!("\n=== Onyx Kernel v1.0.0 boot ===");

    if let Some(fb) = boot_info.framebuffer.as_mut() {
        framebuffer::init(fb);
    } else {
        serial_println!("[WARN] No framebuffer provided by bootloader");
    }
    framebuffer::status_ok("Serial + Framebuffer", "COM1 0x3F8 (IRQ4) & pinned status bar");

    gdt::init();
    framebuffer::status_ok("GDT & TSS", "Ring-0/Ring-3 segments + IST0 + RSP0");

    interrupts::init_idt();
    interrupts::init_pics();
    syscall::init();
    framebuffer::status_ok("IDT, PIC & Syscalls", "IRQ32/33/36 + 10-call DPL3 int 0x80");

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
    framebuffer::status_ok("Kernel Heap", "2 MiB mapped at 0x4444_4444_0000");

    let dt = rtc::read_datetime();
    let pci_count = pci::device_count();
    let ata_info = ata::identify();
    serial_println!("       RTC: {}  |  PCI devices: {}", dt, pci_count);
    if let Some(ref d) = ata_info {
        serial_println!(
            "       ATA Slave: {} ({} MiB, {} sectors)",
            d.model,
            d.size_mib(),
            d.sectors_lba28
        );
    }
    framebuffer::status_ok("Hardware Drivers", "RTC, PCI, PIT2 speaker & ATA PIO disk");

    if let Some(n) = net::init() {
        serial_println!(
            "       E1000 MAC: {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}  link={}",
            n.mac[0], n.mac[1], n.mac[2], n.mac[3], n.mac[4], n.mac[5],
            if n.link_up { "UP" } else { "DOWN" }
        );
        framebuffer::status_ok("Intel E1000 NIC", "8086:100e MMIO mapped, DMA TX ready");
    } else {
        framebuffer::status_ok("Network", "no E1000 NIC detected");
    }

    fs::init();
    ipc::init();
    process::init();
    framebuffer::status_ok("Unified VFS & IPC", "/ (RamFS), /disk (OnyxFS), /proc, pipes");

    shell::refresh_status_bar();

    x86_64::instructions::interrupts::enable();
    framebuffer::status_ok("Hardware Interrupts", "sti enabled; starting async executor");

    let mut executor = Executor::new();
    executor.spawn(Task::new(shell::run_shell()));
    executor.run();
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    kprint_colored!(COLOR_ROSE, "\n[KERNEL PANIC] ");
    kprintln!("{}", info);
    serial_println!("\n[KERNEL PANIC] {}", info);
    hlt_loop();
}
