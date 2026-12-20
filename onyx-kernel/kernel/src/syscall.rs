use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};
use spin::Mutex;
use x86_64::instructions::interrupts;
use x86_64::structures::idt::InterruptStackFrame;
use x86_64::PrivilegeLevel;

use crate::{allocator, interrupts as irq, memory, rtc, usermode};

pub const SYS_EXIT: u64 = 0;
pub const SYS_WRITE: u64 = 1;
pub const SYS_GETPID: u64 = 2;
pub const SYS_UPTIME: u64 = 3;
pub const SYS_MEMINFO: u64 = 4;
pub const SYS_TIME_EPOCH: u64 = 5;

static SYSCALL_COUNT: AtomicU64 = AtomicU64::new(0);

struct SyscallSlot {
    num: u64,
    arg0: u64,
    arg1: u64,
    result: u64,
}

static SYSCALL_SLOT: Mutex<SyscallSlot> = Mutex::new(SyscallSlot {
    num: 0,
    arg0: 0,
    arg1: 0,
    result: 0,
});

pub fn init() {
    SYSCALL_COUNT.store(0, Ordering::Relaxed);
}

pub fn syscall_count() -> u64 {
    SYSCALL_COUNT.load(Ordering::Relaxed)
}

/// Dispatches a Ring-0 system call through the real `int 0x80` IDT vector.
pub fn invoke(num: u64, arg0: u64, arg1: u64) -> u64 {
    interrupts::without_interrupts(|| {
        {
            let mut slot = SYSCALL_SLOT.lock();
            slot.num = num;
            slot.arg0 = arg0;
            slot.arg1 = arg1;
            slot.result = u64::MAX;
        }

        unsafe {
            asm!("int 0x80", options(nomem, nostack));
        }

        SYSCALL_SLOT.lock().result
    })
}

fn dispatch_common(num: u64, arg0: u64, arg1: u64, from_user: bool) -> u64 {
    match num {
        SYS_WRITE => {
            if arg0 == 0 || arg1 == 0 {
                return 0;
            }
            let len = (arg1 as usize).min(4096);
            if from_user && !usermode::is_valid_user_range(arg0, len as u64) {
                return u64::MAX;
            }
            let slice = unsafe { core::slice::from_raw_parts(arg0 as *const u8, len) };
            if let Ok(s) = core::str::from_utf8(slice) {
                crate::kprint!("{}", s);
                len as u64
            } else {
                u64::MAX
            }
        }
        SYS_GETPID => {
            if from_user { 10 } else { 2 }
        }
        SYS_UPTIME => irq::ticks(),
        SYS_MEMINFO => {
            if arg0 == 1 {
                let (used, _total) = allocator::heap_stats();
                used as u64
            } else {
                memory::stats().total_usable_bytes
            }
        }
        SYS_TIME_EPOCH => rtc::read_datetime().to_unix_epoch(),
        _ => u64::MAX,
    }
}

/// IDT interrupt handler for vector `0x80` (callable from both Ring-0 and Ring-3).
pub extern "x86-interrupt" fn syscall_handler(mut stack_frame: InterruptStackFrame) {
    SYSCALL_COUNT.fetch_add(1, Ordering::Relaxed);
    let from_user = stack_frame.code_segment.rpl() == PrivilegeLevel::Ring3;

    if from_user {
        let mbox_ptr = usermode::mailbox_ptr();
        let (num, arg0, arg1) = unsafe {
            let m = &*mbox_ptr;
            (m.num, m.arg0, m.arg1)
        };
        if num == SYS_EXIT {
            usermode::return_to_kernel(&mut stack_frame, arg0 as i64);
            return;
        }
        let result = dispatch_common(num, arg0, arg1, true);
        unsafe {
            (*mbox_ptr).result = result;
        }
        return;
    }

    let (num, arg0, arg1) = if let Some(slot) = SYSCALL_SLOT.try_lock() {
        (slot.num, slot.arg0, slot.arg1)
    } else {
        return;
    };

    if num == SYS_EXIT {
        if let Some(mut slot) = SYSCALL_SLOT.try_lock() {
            slot.result = arg0;
        }
        return;
    }

    let result = dispatch_common(num, arg0, arg1, false);
    if let Some(mut slot) = SYSCALL_SLOT.try_lock() {
        slot.result = result;
    }
}
