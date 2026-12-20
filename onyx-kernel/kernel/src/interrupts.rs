use conquer_once::spin::Lazy;
use core::sync::atomic::{AtomicU64, Ordering};
use pic8259::ChainedPics;
use spin::Mutex;
use x86_64::instructions::port::Port;
use x86_64::registers::control::Cr2;
use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame, PageFaultErrorCode};
use x86_64::PrivilegeLevel;

use crate::framebuffer::COLOR_ROSE;
use crate::{gdt, hlt_loop, kprint_colored, kprintln, process, serial, syscall, task, usermode};

pub const PIC_1_OFFSET: u8 = 32;
pub const PIC_2_OFFSET: u8 = PIC_1_OFFSET + 8;

pub static PICS: Mutex<ChainedPics> =
    Mutex::new(unsafe { ChainedPics::new(PIC_1_OFFSET, PIC_2_OFFSET) });

pub static TICKS: AtomicU64 = AtomicU64::new(0);
pub static IRQ_COUNT: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy)]
#[repr(u8)]
pub enum InterruptIndex {
    Timer = PIC_1_OFFSET,
    Keyboard = PIC_1_OFFSET + 1,
    Com1 = PIC_1_OFFSET + 4,
}

impl InterruptIndex {
    fn as_u8(self) -> u8 {
        self as u8
    }
}

static IDT: Lazy<InterruptDescriptorTable> = Lazy::new(|| {
    let mut idt = InterruptDescriptorTable::new();
    idt.breakpoint.set_handler_fn(breakpoint_handler);
    idt.invalid_opcode.set_handler_fn(invalid_opcode_handler);
    idt.general_protection_fault
        .set_handler_fn(general_protection_fault_handler);
    idt.page_fault.set_handler_fn(page_fault_handler);
    unsafe {
        idt.double_fault
            .set_handler_fn(double_fault_handler)
            .set_stack_index(gdt::DOUBLE_FAULT_IST_INDEX);
        idt[0x80]
            .set_handler_fn(syscall::syscall_handler)
            .set_privilege_level(PrivilegeLevel::Ring3);
    }
    idt[InterruptIndex::Timer.as_u8()].set_handler_fn(timer_interrupt_handler);
    idt[InterruptIndex::Keyboard.as_u8()].set_handler_fn(keyboard_interrupt_handler);
    idt[InterruptIndex::Com1.as_u8()].set_handler_fn(com1_interrupt_handler);
    idt
});

pub fn init_idt() {
    IDT.load();
}

pub fn init_pics() {
    unsafe {
        let mut pics = PICS.lock();
        pics.initialize();
        // Explicitly unmask IRQ0 (timer), IRQ1 (PS/2 keyboard), and IRQ4 (COM1 serial).
        pics.write_masks(0b1110_1100, 0b1111_1111);
    }
}

pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

pub fn irq_count() -> u64 {
    IRQ_COUNT.load(Ordering::Relaxed)
}

extern "x86-interrupt" fn breakpoint_handler(stack_frame: InterruptStackFrame) {
    kprintln!(
        "[EXCEPTION] BREAKPOINT @ 0x{:x}",
        stack_frame.instruction_pointer.as_u64()
    );
}

extern "x86-interrupt" fn invalid_opcode_handler(mut stack_frame: InterruptStackFrame) {
    if stack_frame.code_segment.rpl() == PrivilegeLevel::Ring3 {
        kprint_colored!(
            COLOR_ROSE,
            "[USER FAULT] #UD invalid opcode in Ring-3 @ 0x{:x} — terminating user process\n",
            stack_frame.instruction_pointer.as_u64()
        );
        usermode::abort_from_fault(&mut stack_frame, -4);
        return;
    }
    kprint_colored!(COLOR_ROSE, "\n[EXCEPTION] INVALID OPCODE\n");
    kprintln!("{:#?}", stack_frame);
    hlt_loop();
}

extern "x86-interrupt" fn general_protection_fault_handler(
    mut stack_frame: InterruptStackFrame,
    error_code: u64,
) {
    if stack_frame.code_segment.rpl() == PrivilegeLevel::Ring3 {
        kprint_colored!(
            COLOR_ROSE,
            "[USER FAULT] #GP protection fault in Ring-3 (err=0x{:x}) @ 0x{:x} — isolating and returning to Ring-0\n",
            error_code,
            stack_frame.instruction_pointer.as_u64()
        );
        usermode::abort_from_fault(&mut stack_frame, -13);
        return;
    }
    kprint_colored!(
        COLOR_ROSE,
        "\n[EXCEPTION] GENERAL PROTECTION FAULT (err=0x{:x})\n",
        error_code
    );
    kprintln!("{:#?}", stack_frame);
    hlt_loop();
}

extern "x86-interrupt" fn page_fault_handler(
    mut stack_frame: InterruptStackFrame,
    error_code: PageFaultErrorCode,
) {
    if stack_frame.code_segment.rpl() == PrivilegeLevel::Ring3 {
        kprint_colored!(
            COLOR_ROSE,
            "[USER FAULT] #PF page fault in Ring-3 addr={:?} err={:?} @ 0x{:x} — returning to Ring-0\n",
            Cr2::read(),
            error_code,
            stack_frame.instruction_pointer.as_u64()
        );
        usermode::abort_from_fault(&mut stack_frame, -14);
        return;
    }
    kprint_colored!(COLOR_ROSE, "\n[EXCEPTION] PAGE FAULT\n");
    kprintln!("Accessed Address: {:?}", Cr2::read());
    kprintln!("Error Code: {:?}", error_code);
    kprintln!("{:#?}", stack_frame);
    hlt_loop();
}

extern "x86-interrupt" fn double_fault_handler(
    stack_frame: InterruptStackFrame,
    _error_code: u64,
) -> ! {
    panic!("EXCEPTION: DOUBLE FAULT\n{:#?}", stack_frame);
}

extern "x86-interrupt" fn timer_interrupt_handler(_stack_frame: InterruptStackFrame) {
    TICKS.fetch_add(1, Ordering::Relaxed);
    IRQ_COUNT.fetch_add(1, Ordering::Relaxed);
    process::on_timer_tick();
    unsafe {
        PICS.lock()
            .notify_end_of_interrupt(InterruptIndex::Timer.as_u8());
    }
}

extern "x86-interrupt" fn keyboard_interrupt_handler(_stack_frame: InterruptStackFrame) {
    IRQ_COUNT.fetch_add(1, Ordering::Relaxed);
    let mut port = Port::new(0x60);
    let scancode: u8 = unsafe { port.read() };
    task::keyboard::add_scancode(scancode);

    unsafe {
        PICS.lock()
            .notify_end_of_interrupt(InterruptIndex::Keyboard.as_u8());
    }
}

extern "x86-interrupt" fn com1_interrupt_handler(_stack_frame: InterruptStackFrame) {
    IRQ_COUNT.fetch_add(1, Ordering::Relaxed);
    while let Some(byte) = serial::try_read_byte() {
        task::keyboard::add_serial_byte(byte);
    }
    unsafe {
        PICS.lock()
            .notify_end_of_interrupt(InterruptIndex::Com1.as_u8());
    }
}
