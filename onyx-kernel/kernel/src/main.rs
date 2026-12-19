#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]

extern crate alloc;

mod allocator;
mod framebuffer;
mod fs;
mod gdt;
mod interrupts;
mod ktest;
mod memory;
mod pci;
mod process;
mod rtc;
mod serial;
mod shell;
mod speaker;
mod syscall;
mod task;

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
    serial_println!("\n=== Onyx Kernel v0.2.0 boot ===");

    if let Some(fb) = boot_info.framebuffer.as_mut() {
        framebuffer::init(fb);
    } else {
        serial_println!("[WARN] No framebuffer provided by bootloader");
    }
    framebuffer::status_ok("Serial + Framebuffer", "COM1 0x3F8 (IRQ4) & pinned status bar");

    gdt::init();
    framebuffer::status_ok("GDT & TSS", "kernel code/data + 20 KiB IST0 stack");

    interrupts::init_idt();
    interrupts::init_pics();
    syscall::init();
    framebuffer::status_ok("IDT, PIC & Syscalls", "IRQ32/33/36 + int 0x80 dispatch");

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
    framebuffer::status_ok("Paging & Frame Alloc", "OffsetPageTable (CR3) initialized");
    serial_println!(
        "       usable RAM: {} MiB ({} frames)",
        mem_stats.total_usable_bytes / (1024 * 1024),
        mem_stats.total_frames
    );

    allocator::init_heap(&mut mapper, &mut frame_allocator)
        .expect("kernel heap initialization failed");
    framebuffer::status_ok("Kernel Heap", "2 MiB mapped at 0x4444_4444_0000");

    let dt = rtc::read_datetime();
    let pci_count = pci::device_count();
    serial_println!("       RTC: {}  |  PCI devices: {}", dt, pci_count);
    framebuffer::status_ok("Hardware Drivers", "CMOS RTC, PCI bus scan & PIT2 speaker");

    fs::init();
    process::init();
    framebuffer::status_ok("RamFS & Process Table", "/etc, /home, /bin, /tmp; PID 0-2");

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
