use core::fmt;
use x86_64::instructions::port::Port;

const CMOS_INDEX_PORT: u16 = 0x70;
const CMOS_DATA_PORT: u16 = 0x71;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl fmt::Display for DateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

impl DateTime {
    /// Approximate Unix epoch seconds (UTC) using the Gregorian calendar formula.
    pub fn to_unix_epoch(&self) -> u64 {
        let y = self.year as i64 - if self.month <= 2 { 1 } else { 0 };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = (y - era * 400) as u64;
        let m = self.month as u64;
        let d = self.day as u64;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146097 + doe as i64 - 719468;
        if days < 0 {
            return 0;
        }
        (days as u64) * 86400
            + (self.hour as u64) * 3600
            + (self.minute as u64) * 60
            + (self.second as u64)
    }
}

fn read_register(reg: u8) -> u8 {
    unsafe {
        let mut index = Port::<u8>::new(CMOS_INDEX_PORT);
        let mut data = Port::<u8>::new(CMOS_DATA_PORT);
        // Bit 7 keeps NMI enabled (0)
        index.write(reg & 0x7F);
        data.read()
    }
}

fn update_in_progress() -> bool {
    (read_register(0x0A) & 0x80) != 0
}

fn bcd_to_bin(val: u8) -> u8 {
    ((val & 0xF0) >> 4) * 10 + (val & 0x0F)
}

/// Reads the CMOS Real-Time Clock twice until two consecutive snapshots match
/// (avoiding rollover glitches during an update cycle).
pub fn read_datetime() -> DateTime {
    let mut second;
    let mut minute;
    let mut hour;
    let mut day;
    let mut month;
    let mut year;

    loop {
        while update_in_progress() {}
        second = read_register(0x00);
        minute = read_register(0x02);
        hour = read_register(0x04);
        day = read_register(0x07);
        month = read_register(0x08);
        year = read_register(0x09);

        while update_in_progress() {}
        let second2 = read_register(0x00);
        let minute2 = read_register(0x02);
        let hour2 = read_register(0x04);
        let day2 = read_register(0x07);
        let month2 = read_register(0x08);
        let year2 = read_register(0x09);

        if second == second2
            && minute == minute2
            && hour == hour2
            && day == day2
            && month == month2
            && year == year2
        {
            break;
        }
    }

    let status_b = read_register(0x0B);
    let is_binary = (status_b & 0x04) != 0;
    let is_24h = (status_b & 0x02) != 0;

    if !is_binary {
        second = bcd_to_bin(second);
        minute = bcd_to_bin(minute);
        // Preserve 12h PM bit (0x80) while converting the lower 7 bits.
        let pm_bit = hour & 0x80;
        hour = bcd_to_bin(hour & 0x7F) | pm_bit;
        day = bcd_to_bin(day);
        month = bcd_to_bin(month);
        year = bcd_to_bin(year);
    }

    if !is_24h {
        let pm = (hour & 0x80) != 0;
        let h = hour & 0x7F;
        hour = match (pm, h) {
            (false, 12) => 0,
            (false, v) => v,
            (true, 12) => 12,
            (true, v) => v.saturating_add(12) % 24,
        };
    }

    DateTime {
        year: 2000 + year as u16,
        month,
        day,
        hour,
        minute,
        second,
    }
}
