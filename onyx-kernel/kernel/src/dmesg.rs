use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use spin::Mutex;
use x86_64::instructions::interrupts;

const MAX_LOG_ENTRIES: usize = 128;

static LOG_BUFFER: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn log(msg: &str) {
    let ticks = crate::interrupts::ticks();
    interrupts::without_interrupts(|| {
        if let Some(mut buf) = LOG_BUFFER.try_lock() {
            if buf.len() >= MAX_LOG_ENTRIES {
                buf.remove(0);
            }
            buf.push(format!("[{:>6}] {}", ticks, msg));
        }
    });
}

pub fn entries() -> Vec<String> {
    interrupts::without_interrupts(|| LOG_BUFFER.lock().clone())
}
