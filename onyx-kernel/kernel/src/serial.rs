use conquer_once::spin::Lazy;
use core::fmt;
use spin::Mutex;
use uart_16550::SerialPort;
use x86_64::instructions::interrupts;
use x86_64::instructions::port::Port;

const COM1_BASE: u16 = 0x3F8;

pub static SERIAL1: Lazy<Mutex<SerialPort>> = Lazy::new(|| {
    let mut serial_port = unsafe { SerialPort::new(COM1_BASE) };
    serial_port.init();
    // Ensure OUT2 (bit 3) is set in MCR so 8259 PIC receives COM1 IRQ4,
    // and enable Received Data Available interrupt in IER (bit 0).
    unsafe {
        Port::<u8>::new(COM1_BASE + 1).write(0x01); // IER: RX data available
        Port::<u8>::new(COM1_BASE + 4).write(0x0B); // MCR: DTR | RTS | OUT2
    }
    Mutex::new(serial_port)
});

pub fn init() {
    let _ = &*SERIAL1;
}

/// Non-blocking read of one byte from COM1 if LSR data-ready bit (bit 0) is set.
pub fn try_read_byte() -> Option<u8> {
    unsafe {
        let mut lsr = Port::<u8>::new(COM1_BASE + 5);
        if (lsr.read() & 0x01) != 0 {
            Some(Port::<u8>::new(COM1_BASE).read())
        } else {
            None
        }
    }
}

#[doc(hidden)]
pub fn _print(args: fmt::Arguments) {
    use fmt::Write;
    interrupts::without_interrupts(|| {
        let _ = SERIAL1.lock().write_fmt(args);
    });
}

#[macro_export]
macro_rules! serial_print {
    ($($arg:tt)*) => {
        $crate::serial::_print(format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! serial_println {
    () => ($crate::serial_print!("\n"));
    ($fmt:expr) => ($crate::serial_print!(concat!($fmt, "\n")));
    ($fmt:expr, $($arg:tt)*) => ($crate::serial_print!(concat!($fmt, "\n"), $($arg)*));
}
