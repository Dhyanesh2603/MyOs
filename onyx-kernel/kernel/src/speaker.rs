use x86_64::instructions::port::Port;

const PIT_BASE_FREQ: u32 = 1_193_180;
const PIT_COMMAND_PORT: u16 = 0x43;
const PIT_CHANNEL2_PORT: u16 = 0x42;
const SPEAKER_PORT: u16 = 0x61;

/// Plays a square-wave tone on the PC speaker using PIT Channel 2.
pub fn beep(freq_hz: u32, duration_ticks: u64) {
    let freq = freq_hz.clamp(20, 20_000);
    let divisor = (PIT_BASE_FREQ / freq) as u16;
    let ticks = duration_ticks.clamp(1, 54);

    unsafe {
        let mut cmd = Port::<u8>::new(PIT_COMMAND_PORT);
        let mut ch2 = Port::<u8>::new(PIT_CHANNEL2_PORT);
        let mut speaker = Port::<u8>::new(SPEAKER_PORT);

        // Configure Channel 2: lobyte/hibyte, square wave generator (mode 3), binary.
        cmd.write(0xB6);
        ch2.write((divisor & 0xFF) as u8);
        ch2.write(((divisor >> 8) & 0xFF) as u8);

        // Enable speaker gate (bits 0 and 1).
        let tmp = speaker.read();
        if (tmp & 0x03) != 0x03 {
            speaker.write(tmp | 0x03);
        }
    }

    let start = crate::interrupts::ticks();
    while crate::interrupts::ticks().wrapping_sub(start) < ticks {
        x86_64::instructions::hlt();
    }

    unsafe {
        let mut speaker = Port::<u8>::new(SPEAKER_PORT);
        let tmp = speaker.read() & 0xFC;
        speaker.write(tmp);
    }
}
