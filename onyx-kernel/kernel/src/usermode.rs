use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use x86_64::instructions::segmentation::{DS, ES, Segment};
use x86_64::registers::rflags::RFlags;
use x86_64::structures::idt::InterruptStackFrame;
use x86_64::VirtAddr;

use crate::{gdt, memory};

/// Fixed user-space virtual memory arena (fresh PML4 slot 64).
pub const USER_CODE_BASE: u64 = 0x0000_2000_0000_0000;
pub const USER_CODE_PAGES: u64 = 4; // 16 KiB
pub const USER_CODE_SIZE: u64 = USER_CODE_PAGES * 4096;

pub const USER_SHARED_PAGE: u64 = 0x0000_2000_0001_0000;
pub const USER_SHARED_PAGES: u64 = 1; // 4 KiB

pub const USER_STACK_BASE: u64 = 0x0000_2000_0002_0000;
pub const USER_STACK_PAGES: u64 = 4; // 16 KiB
pub const USER_STACK_SIZE: u64 = USER_STACK_PAGES * 4096;
pub const USER_STACK_TOP: u64 = USER_STACK_BASE + USER_STACK_SIZE - 16;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct UserSyscallMailbox {
    pub num: u64,
    pub arg0: u64,
    pub arg1: u64,
    pub result: u64,
}

static ARENA_MAPPED: AtomicBool = AtomicBool::new(false);
static IN_USERMODE: AtomicBool = AtomicBool::new(false);
static KERNEL_SAVED_RSP: AtomicU64 = AtomicU64::new(0);
static KERNEL_RETURN_RIP: AtomicU64 = AtomicU64::new(0);
static USER_EXIT_CODE: AtomicI64 = AtomicI64::new(0);

/// Ensures the Ring-3 code, shared syscall mailbox, and stack pages are mapped once.
pub fn ensure_arena_mapped() -> Result<(), &'static str> {
    if ARENA_MAPPED.load(Ordering::Acquire) {
        return Ok(());
    }
    memory::map_user_pages(USER_CODE_BASE, USER_CODE_PAGES)
        .map_err(|_| "failed to map user code pages")?;
    memory::map_user_pages(USER_SHARED_PAGE, USER_SHARED_PAGES)
        .map_err(|_| "failed to map user shared page")?;
    memory::map_user_pages(USER_STACK_BASE, USER_STACK_PAGES)
        .map_err(|_| "failed to map user stack pages")?;
    ARENA_MAPPED.store(true, Ordering::Release);
    Ok(())
}

/// Clears the user code arena and stack before loading a new ELF64 binary.
pub fn clear_code_arena() {
    unsafe {
        core::ptr::write_bytes(USER_CODE_BASE as *mut u8, 0, USER_CODE_SIZE as usize);
        core::ptr::write_bytes(USER_SHARED_PAGE as *mut u8, 0, 4096);
        core::ptr::write_bytes(USER_STACK_BASE as *mut u8, 0, USER_STACK_SIZE as usize);
    }
}

pub fn is_valid_user_range(addr: u64, len: u64) -> bool {
    if len == 0 {
        return true;
    }
    let end = match addr.checked_add(len) {
        Some(e) => e,
        None => return false,
    };
    let in_code = addr >= USER_CODE_BASE && end <= USER_CODE_BASE + USER_CODE_SIZE;
    let in_shared = addr >= USER_SHARED_PAGE && end <= USER_SHARED_PAGE + 4096;
    let in_stack = addr >= USER_STACK_BASE && end <= USER_STACK_BASE + USER_STACK_SIZE;
    in_code || in_shared || in_stack
}

pub fn mailbox_ptr() -> *mut UserSyscallMailbox {
    USER_SHARED_PAGE as *mut UserSyscallMailbox
}

/// Transitions the CPU from Ring-0 (`CPL=0`) to Ring-3 (`CPL=3`) via `iretq`,
/// running machine code at `entry_rip`. Returns cleanly when the user process
/// executes `SYS_EXIT` (`int 0x80`) or triggers an isolated Ring-3 fault.
pub fn run_user_code(entry_rip: u64) -> i64 {
    let user_cs = gdt::user_code_selector().0 as u64;
    let user_ss = gdt::user_data_selector().0 as u64;
    let kernel_ds = gdt::kernel_data_selector();

    USER_EXIT_CODE.store(0, Ordering::Relaxed);
    IN_USERMODE.store(true, Ordering::Release);

    unsafe {
        asm!(
            // Save Ring-0 callee-saved registers on the kernel stack.
            "push rbx",
            "push rbp",
            "push r12",
            "push r13",
            "push r14",
            "push r15",
            // Record kernel RSP and return label (2:) so syscall/fault handler can iretq back here.
            "mov [rip + {saved_rsp}], rsp",
            "lea rax, [rip + 2f]",
            "mov [rip + {return_rip}], rax",
            // Load Ring-3 data selectors into DS/ES.
            "mov ax, {user_ss:x}",
            "mov ds, ax",
            "mov es, ax",
            // Build hardware iretq frame: SS, RSP, RFLAGS (IF=1 -> 0x202), CS, RIP.
            "push {user_ss}",
            "push {user_rsp}",
            "push 0x202",
            "push {user_cs}",
            "push {entry_rip}",
            "iretq",
            // Return landing pad after return_to_kernel() rewrites InterruptStackFrame.
            "2:",
            "pop r15",
            "pop r14",
            "pop r13",
            "pop r12",
            "pop rbp",
            "pop rbx",
            saved_rsp = sym KERNEL_SAVED_RSP,
            return_rip = sym KERNEL_RETURN_RIP,
            user_ss = in(reg) user_ss,
            user_rsp = in(reg) USER_STACK_TOP,
            user_cs = in(reg) user_cs,
            entry_rip = in(reg) entry_rip,
            out("rax") _,
            clobber_abi("system"),
        );

        DS::set_reg(kernel_ds);
        ES::set_reg(kernel_ds);
    }

    IN_USERMODE.store(false, Ordering::Release);
    USER_EXIT_CODE.load(Ordering::Acquire)
}

/// Rewrites the interrupt stack frame so returning from `int 0x80` (`SYS_EXIT`)
/// jumps cleanly back into Ring-0 `run_user_code()`.
pub fn return_to_kernel(stack_frame: &mut InterruptStackFrame, exit_code: i64) {
    if !IN_USERMODE.load(Ordering::Acquire) {
        return;
    }
    USER_EXIT_CODE.store(exit_code, Ordering::Release);
    let saved_rsp = KERNEL_SAVED_RSP.load(Ordering::Acquire);
    let return_rip = KERNEL_RETURN_RIP.load(Ordering::Acquire);

    unsafe {
        stack_frame.as_mut().update(|frame| {
            frame.instruction_pointer = VirtAddr::new(return_rip);
            frame.code_segment = gdt::kernel_code_selector();
            frame.cpu_flags = RFlags::INTERRUPT_FLAG;
            frame.stack_pointer = VirtAddr::new(saved_rsp);
            frame.stack_segment = gdt::kernel_data_selector();
        });
    }
}

/// Called by `#GP`, `#PF`, or `#UD` handlers when a Ring-3 process faults.
pub fn abort_from_fault(stack_frame: &mut InterruptStackFrame, exit_code: i64) {
    return_to_kernel(stack_frame, exit_code);
}
