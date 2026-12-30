use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicU8, Ordering};
use x86_64::instructions::port::Port;

static INITIALIZED: AtomicBool = AtomicBool::new(false);
static SCREEN_W: AtomicI32 = AtomicI32::new(1280);
static SCREEN_H: AtomicI32 = AtomicI32::new(800);

static MOUSE_X: AtomicI32 = AtomicI32::new(640);
static MOUSE_Y: AtomicI32 = AtomicI32::new(400);
static MOUSE_BUTTONS: AtomicU8 = AtomicU8::new(0);
static MOUSE_PACKETS: AtomicU64 = AtomicU64::new(0);
static DIRTY: AtomicBool = AtomicBool::new(false);

// 3-byte PS/2 standard mouse packet state machine (accessed only inside IRQ12 handler).
static PACKET_CYCLE: AtomicU8 = AtomicU8::new(0);
static PACKET_BYTE0: AtomicU8 = AtomicU8::new(0);
static PACKET_BYTE1: AtomicU8 = AtomicU8::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseState {
    pub x: i32,
    pub y: i32,
    pub left: bool,
    pub right: bool,
    pub middle: bool,
    pub packets: u64,
}

fn wait_write() {
    let mut status = Port::<u8>::new(0x64);
    for _ in 0..100_000 {
        let s = unsafe { status.read() };
        if (s & 0x02) == 0 {
            return;
        }
    }
}

fn wait_read() -> bool {
    let mut status = Port::<u8>::new(0x64);
    for _ in 0..100_000 {
        let s = unsafe { status.read() };
        if (s & 0x01) != 0 {
            return true;
        }
    }
    false
}

fn write_mouse(cmd: u8) -> Option<u8> {
    let mut cmd_port = Port::<u8>::new(0x64);
    let mut data_port = Port::<u8>::new(0x60);
    wait_write();
    unsafe { cmd_port.write(0xD4); }
    wait_write();
    unsafe { data_port.write(cmd); }
    if wait_read() {
        Some(unsafe { data_port.read() })
    } else {
        None
    }
}

/// Initializes the 8042 PS/2 auxiliary mouse controller and enables IRQ12 packet streaming.
pub fn init(width: usize, height: usize) -> bool {
    let w = (width as i32).max(320);
    let h = (height as i32).max(200);
    SCREEN_W.store(w, Ordering::Relaxed);
    SCREEN_H.store(h, Ordering::Relaxed);
    MOUSE_X.store(w / 2, Ordering::Relaxed);
    MOUSE_Y.store(h / 2, Ordering::Relaxed);

    let mut cmd_port = Port::<u8>::new(0x64);
    let mut data_port = Port::<u8>::new(0x60);

    // Flush any stale bytes from 8042 output buffer.
    for _ in 0..16 {
        let s = unsafe { cmd_port.read() };
        if (s & 0x01) == 0 {
            break;
        }
        let _ = unsafe { data_port.read() };
    }

    // Enable auxiliary PS/2 port.
    wait_write();
    unsafe { cmd_port.write(0xA8); }

    // Read controller configuration byte (0x20), enable IRQ12 (bit 1) & aux clock (clear bit 5).
    wait_write();
    unsafe { cmd_port.write(0x20); }
    let mut config = if wait_read() {
        unsafe { data_port.read() }
    } else {
        0x47
    };
    config |= 0x02; // Enable IRQ12
    config &= !0x20; // Enable auxiliary mouse clock
    wait_write();
    unsafe { cmd_port.write(0x60); }
    wait_write();
    unsafe { data_port.write(config); }

    // Set default settings and enable data reporting.
    let _ = write_mouse(0xF6);
    let ack = write_mouse(0xF4);

    PACKET_CYCLE.store(0, Ordering::Relaxed);
    INITIALIZED.store(true, Ordering::Release);
    ack == Some(0xFA) || true
}

pub fn is_initialized() -> bool {
    INITIALIZED.load(Ordering::Acquire)
}

/// Called from IRQ12 (vector 44) interrupt handler. Lock-free, zero-allocation.
pub(crate) fn handle_byte(byte: u8) {
    let cycle = PACKET_CYCLE.load(Ordering::Relaxed);
    match cycle {
        0 => {
            // Standard PS/2 packet byte 0 must have bit 3 (0x08) set.
            if (byte & 0x08) != 0 {
                PACKET_BYTE0.store(byte, Ordering::Relaxed);
                PACKET_CYCLE.store(1, Ordering::Relaxed);
            }
        }
        1 => {
            PACKET_BYTE1.store(byte, Ordering::Relaxed);
            PACKET_CYCLE.store(2, Ordering::Relaxed);
        }
        _ => {
            PACKET_CYCLE.store(0, Ordering::Relaxed);
            let flags = PACKET_BYTE0.load(Ordering::Relaxed);
            let raw_dx = PACKET_BYTE1.load(Ordering::Relaxed);
            let raw_dy = byte;

            // Ignore overflow packets.
            if (flags & 0xC0) != 0 {
                return;
            }

            let dx = raw_dx as i8 as i32;
            let dy = raw_dy as i8 as i32;

            let max_x = SCREEN_W.load(Ordering::Relaxed) - 1;
            let max_y = SCREEN_H.load(Ordering::Relaxed) - 1;

            let cur_x = MOUSE_X.load(Ordering::Relaxed);
            let cur_y = MOUSE_Y.load(Ordering::Relaxed);
            let next_x = (cur_x + dx).clamp(0, max_x);
            let next_y = (cur_y - dy).clamp(0, max_y);

            MOUSE_X.store(next_x, Ordering::Relaxed);
            MOUSE_Y.store(next_y, Ordering::Relaxed);
            MOUSE_BUTTONS.store(flags & 0x07, Ordering::Relaxed);
            MOUSE_PACKETS.fetch_add(1, Ordering::Relaxed);
            DIRTY.store(true, Ordering::Release);
        }
    }
}

pub fn state() -> MouseState {
    let btns = MOUSE_BUTTONS.load(Ordering::Relaxed);
    MouseState {
        x: MOUSE_X.load(Ordering::Relaxed),
        y: MOUSE_Y.load(Ordering::Relaxed),
        left: (btns & 0x01) != 0,
        right: (btns & 0x02) != 0,
        middle: (btns & 0x04) != 0,
        packets: MOUSE_PACKETS.load(Ordering::Relaxed),
    }
}

pub fn take_dirty() -> bool {
    DIRTY.swap(false, Ordering::AcqRel)
}

#[allow(dead_code)]
pub fn set_position(x: i32, y: i32) {
    let max_x = SCREEN_W.load(Ordering::Relaxed) - 1;
    let max_y = SCREEN_H.load(Ordering::Relaxed) - 1;
    MOUSE_X.store(x.clamp(0, max_x), Ordering::Relaxed);
    MOUSE_Y.store(y.clamp(0, max_y), Ordering::Relaxed);
    DIRTY.store(true, Ordering::Release);
}
