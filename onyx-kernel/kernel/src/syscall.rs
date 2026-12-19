use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};
use spin::Mutex;
use x86_64::instructions::interrupts;
use x86_64::structures::idt::InterruptStackFrame;

use crate::{allocator, interrupts as irq, memory, rtc};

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

        // Trigger software interrupt 0x80 into our IDT syscall handler.
        unsafe {
            asm!("int 0x80", options(nomem, nostack));
        }

        SYSCALL_SLOT.lock().result
    })
}

/// IDT interrupt handler for vector `0x80`.
/// Reads the request from `SYSCALL_SLOT`, executes it, and writes back the return value.
pub extern "x86-interrupt" fn syscall_handler(_stack_frame: InterruptStackFrame) {
    SYSCALL_COUNT.fetch_add(1, Ordering::Relaxed);

    let (num, arg0, arg1) = if let Some(slot) = SYSCALL_SLOT.try_lock() {
        (slot.num, slot.arg0, slot.arg1)
    } else {
        return;
    };

    let result = match num {
        SYS_WRITE => {
            if arg0 == 0 || arg1 == 0 {
                0
            } else {
                let len = (arg1 as usize).min(4096);
                let slice = unsafe { core::slice::from_raw_parts(arg0 as *const u8, len) };
                if let Ok(s) = core::str::from_utf8(slice) {
                    crate::kprint!("{}", s);
                    len as u64
                } else {
                    u64::MAX
                }
            }
        }
        // Returns PID of the active shell task (PID 2).
        SYS_GETPID => 2,
        // Returns live PIT timer ticks.
        SYS_UPTIME => irq::ticks(),
        // Returns usable physical RAM bytes (arg0 == 0) or kernel heap used bytes (arg0 == 1).
        SYS_MEMINFO => {
            if arg0 == 1 {
                let (used, _total) = allocator::heap_stats();
                used as u64
            } else {
                memory::stats().total_usable_bytes
            }
        }
        // Returns current Unix epoch seconds from CMOS RTC.
        SYS_TIME_EPOCH => rtc::read_datetime().to_unix_epoch(),
        _ => u64::MAX,
    };

    if let Some(mut slot) = SYSCALL_SLOT.try_lock() {
        slot.result = result;
    }
}
