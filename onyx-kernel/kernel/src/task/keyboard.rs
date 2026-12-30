use conquer_once::spin::OnceCell;
use core::pin::Pin;
use core::sync::atomic::{AtomicU8, Ordering};
use core::task::{Context, Poll};
use crossbeam_queue::ArrayQueue;
use futures_util::stream::Stream;
use futures_util::task::AtomicWaker;
use pc_keyboard::{layouts, DecodedKey, HandleControl, KeyCode, Keyboard, ScancodeSet1};
use spin::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputEvent {
    Char(char),
    Enter,
    Backspace,
    Tab,
    Escape,
    CtrlC,
    CtrlL,
    ArrowUp,
    ArrowDown,
}

static INPUT_QUEUE: OnceCell<ArrayQueue<InputEvent>> = OnceCell::uninit();
static WAKER: AtomicWaker = AtomicWaker::new();

static PS2_KEYBOARD: Mutex<Option<Keyboard<layouts::Us104Key, ScancodeSet1>>> = Mutex::new(None);
// Simple 3-byte ANSI escape decoder for serial arrow keys: 0 = idle, 1 = ESC, 2 = ESC '['.
static SERIAL_ESC_STATE: AtomicU8 = AtomicU8::new(0);

fn push_event(event: InputEvent) {
    if let Ok(queue) = INPUT_QUEUE.try_get() {
        if queue.push(event).is_ok() {
            WAKER.wake();
        }
    }
}

/// Called by the PS/2 keyboard IRQ33 handler. Must not block or allocate.
pub(crate) fn add_scancode(scancode: u8) {
    if let Some(mut guard) = PS2_KEYBOARD.try_lock() {
        let kb = guard.get_or_insert_with(|| {
            Keyboard::new(ScancodeSet1::new(), layouts::Us104Key, HandleControl::Ignore)
        });
        if let Ok(Some(key_event)) = kb.add_byte(scancode) {
            if let Some(key) = kb.process_keyevent(key_event) {
                match key {
                    DecodedKey::Unicode('\n') | DecodedKey::Unicode('\r') => {
                        push_event(InputEvent::Enter);
                    }
                    DecodedKey::Unicode('\x08') => {
                        push_event(InputEvent::Backspace);
                    }
                    DecodedKey::Unicode('\t') => {
                        push_event(InputEvent::Tab);
                    }
                    DecodedKey::Unicode('\x1b') => {
                        push_event(InputEvent::Escape);
                    }
                    DecodedKey::RawKey(KeyCode::Escape) => {
                        push_event(InputEvent::Escape);
                    }
                    DecodedKey::Unicode(ch) if ch.is_ascii_graphic() || ch == ' ' => {
                        push_event(InputEvent::Char(ch));
                    }
                    DecodedKey::RawKey(KeyCode::ArrowUp) => {
                        push_event(InputEvent::ArrowUp);
                    }
                    DecodedKey::RawKey(KeyCode::ArrowDown) => {
                        push_event(InputEvent::ArrowDown);
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Called by the COM1 serial IRQ36 handler. Decodes ASCII, Tab, Ctrl+C/L, and ANSI Up/Down arrows.
pub(crate) fn add_serial_byte(byte: u8) {
    let state = SERIAL_ESC_STATE.load(Ordering::Relaxed);
    match state {
        1 => {
            if byte == b'[' {
                SERIAL_ESC_STATE.store(2, Ordering::Relaxed);
            } else if byte == 0x1B {
                SERIAL_ESC_STATE.store(0, Ordering::Relaxed);
                push_event(InputEvent::Escape);
            } else {
                SERIAL_ESC_STATE.store(0, Ordering::Relaxed);
            }
            return;
        }
        2 => {
            SERIAL_ESC_STATE.store(0, Ordering::Relaxed);
            match byte {
                b'A' => push_event(InputEvent::ArrowUp),
                b'B' => push_event(InputEvent::ArrowDown),
                _ => {}
            }
            return;
        }
        _ => {}
    }

    match byte {
        0x1B => SERIAL_ESC_STATE.store(1, Ordering::Relaxed),
        0x03 => push_event(InputEvent::CtrlC),
        0x0C => push_event(InputEvent::CtrlL),
        b'\r' | b'\n' => push_event(InputEvent::Enter),
        0x08 | 0x7F => push_event(InputEvent::Backspace),
        b'\t' => push_event(InputEvent::Tab),
        0x20..=0x7E => push_event(InputEvent::Char(byte as char)),
        _ => {}
    }
}

pub fn try_pop_event() -> Option<InputEvent> {
    INPUT_QUEUE.try_get().ok()?.pop()
}

pub struct InputStream {
    _private: (),
}

impl InputStream {
    pub fn new() -> Self {
        INPUT_QUEUE
            .try_init_once(|| ArrayQueue::new(256))
            .expect("InputStream::new should only be called once");
        Self { _private: () }
    }
}

impl Stream for InputStream {
    type Item = InputEvent;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<InputEvent>> {
        let queue = INPUT_QUEUE
            .try_get()
            .expect("INPUT_QUEUE not initialized");

        if let Some(ev) = queue.pop() {
            return Poll::Ready(Some(ev));
        }

        WAKER.register(cx.waker());
        match queue.pop() {
            Some(ev) => {
                WAKER.take();
                Poll::Ready(Some(ev))
            }
            None => Poll::Pending,
        }
    }
}
