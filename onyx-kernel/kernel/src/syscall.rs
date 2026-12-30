use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};
use spin::Mutex;
use x86_64::instructions::interrupts;
use x86_64::structures::idt::InterruptStackFrame;
use x86_64::PrivilegeLevel;

use crate::{
    allocator, framebuffer, interrupts as irq, memory, net, process, rtc, scheduler,
    task::keyboard::{self, InputEvent},
    usermode, vfs,
};

pub const SYS_EXIT: u64 = 0;
pub const SYS_WRITE: u64 = 1;
pub const SYS_GETPID: u64 = 2;
pub const SYS_UPTIME: u64 = 3;
pub const SYS_MEMINFO: u64 = 4;
pub const SYS_TIME_EPOCH: u64 = 5;
pub const SYS_SLEEP: u64 = 6;
pub const SYS_FILE_READ: u64 = 7;
pub const SYS_FILE_WRITE: u64 = 8;
pub const SYS_SYSINFO: u64 = 9;
pub const SYS_GETCHAR: u64 = 10;
pub const SYS_YIELD: u64 = 11;
pub const SYS_NET_PING: u64 = 12;
pub const SYS_LIST_DIR: u64 = 13;
pub const SYS_PROC_COUNT: u64 = 14;
pub const SYS_FB_INFO: u64 = 15;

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

fn read_user_str(addr: u64, len: u64, from_user: bool) -> Option<&'static str> {
    if len == 0 {
        return Some("");
    }
    if addr == 0 {
        return None;
    }
    let capped = (len as usize).min(4096);
    if from_user && !usermode::is_valid_user_range(addr, capped as u64) {
        return None;
    }
    let slice = unsafe { core::slice::from_raw_parts(addr as *const u8, capped) };
    core::str::from_utf8(slice).ok()
}

fn dispatch_common(num: u64, arg0: u64, arg1: u64, from_user: bool) -> u64 {
    match num {
        SYS_WRITE => {
            if let Some(s) = read_user_str(arg0, arg1, from_user) {
                crate::kprint!("{}", s);
                s.len() as u64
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
        SYS_SLEEP => {
            let ticks = arg0.min(50);
            if !from_user || ticks == 0 {
                return ticks;
            }
            let start = irq::ticks();
            while irq::ticks().wrapping_sub(start) < ticks {
                interrupts::enable_and_hlt();
                interrupts::disable();
            }
            ticks
        }
        SYS_FILE_READ => {
            if !from_user {
                return u64::MAX;
            }
            let path = match read_user_str(arg0, arg1, from_user) {
                Some(p) if !p.is_empty() => p,
                _ => return u64::MAX,
            };
            match vfs::read_bytes(path) {
                Ok(bytes) => {
                    let max_copy = 4096usize - 64;
                    let take = bytes.len().min(max_copy);
                    let dst = (usermode::USER_SHARED_PAGE + 64) as *mut u8;
                    unsafe {
                        core::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, take);
                    }
                    take as u64
                }
                Err(_) => u64::MAX,
            }
        }
        SYS_FILE_WRITE => {
            let path = match read_user_str(arg0, arg1, from_user) {
                Some(p) if !p.is_empty() => p,
                _ => return u64::MAX,
            };
            if !from_user {
                return u64::MAX;
            }
            let (payload_ptr, payload_len) = unsafe {
                let ptr_loc = (usermode::USER_SHARED_PAGE + 32) as *const u64;
                let len_loc = (usermode::USER_SHARED_PAGE + 40) as *const u64;
                (*ptr_loc, *len_loc)
            };
            let payload = match read_user_str(payload_ptr, payload_len, true) {
                Some(s) => s,
                None => return u64::MAX,
            };
            match vfs::write_file(path, payload) {
                Ok(()) => payload.len() as u64,
                Err(_) => u64::MAX,
            }
        }
        SYS_SYSINFO => 0x0002_0000, // v2.0.0 encoded as (major << 16) | (minor << 8) | patch
        SYS_GETCHAR => match keyboard::try_pop_event() {
            Some(InputEvent::Char(c)) => c as u64,
            Some(InputEvent::Enter) => b'\n' as u64,
            Some(InputEvent::Backspace) => 8,
            Some(InputEvent::Escape) => 27,
            _ => u64::MAX,
        },
        SYS_YIELD => {
            if from_user {
                scheduler::yield_now();
            }
            scheduler::context_switches()
        }
        SYS_NET_PING => {
            let ip = [
                ((arg0 >> 24) & 0xFF) as u8,
                ((arg0 >> 16) & 0xFF) as u8,
                ((arg0 >> 8) & 0xFF) as u8,
                (arg0 & 0xFF) as u8,
            ];
            let seq = (arg1 & 0xFFFF) as u16;
            if from_user {
                interrupts::enable();
                let res = net::icmp_ping(ip, seq);
                interrupts::disable();
                match res {
                    Ok(rep) => rep.rtt_ticks,
                    Err(_) => u64::MAX,
                }
            } else {
                // Ring-0 invoke() runs inside without_interrupts(); just poll non-blocking.
                match net::send_arp_request(ip) {
                    Ok(tx) => tx,
                    Err(_) => u64::MAX,
                }
            }
        }
        SYS_LIST_DIR => {
            if !from_user {
                return u64::MAX;
            }
            let path = read_user_str(arg0, arg1, true).unwrap_or("/");
            match vfs::ls(Some(path)) {
                Ok(entries) => {
                    let mut out = alloc::string::String::new();
                    for (name, is_dir, _) in entries {
                        out.push_str(&name);
                        if is_dir {
                            out.push('/');
                        }
                        out.push('\n');
                    }
                    let max_copy = 4096usize - 64;
                    let take = out.len().min(max_copy);
                    let dst = (usermode::USER_SHARED_PAGE + 64) as *mut u8;
                    unsafe {
                        core::ptr::copy_nonoverlapping(out.as_ptr(), dst, take);
                    }
                    take as u64
                }
                Err(_) => u64::MAX,
            }
        }
        SYS_PROC_COUNT => process::list_processes().len() as u64,
        SYS_FB_INFO => match framebuffer::fb_info() {
            Some(info) => ((info.width as u64) << 32) | (info.height as u64),
            None => 0,
        },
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
