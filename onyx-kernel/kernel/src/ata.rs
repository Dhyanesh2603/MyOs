use alloc::string::String;
use x86_64::instructions::port::Port;

// Primary IDE bus I/O ports (targeting Primary Slave drive = index 1).
const ATA_DATA: u16 = 0x1F0;
const ATA_ERROR: u16 = 0x1F1;
const ATA_SECTOR_COUNT: u16 = 0x1F2;
const ATA_LBA_LOW: u16 = 0x1F3;
const ATA_LBA_MID: u16 = 0x1F4;
const ATA_LBA_HIGH: u16 = 0x1F5;
const ATA_DRIVE_HEAD: u16 = 0x1F6;
const ATA_STATUS_CMD: u16 = 0x1F7;
const ATA_ALT_STATUS: u16 = 0x3F6;

const STATUS_ERR: u8 = 0x01;
const STATUS_DRQ: u8 = 0x08;
const STATUS_DF: u8 = 0x20;
const STATUS_BSY: u8 = 0x80;

const CMD_READ_SECTORS: u8 = 0x20;
const CMD_WRITE_SECTORS: u8 = 0x30;
const CMD_CACHE_FLUSH: u8 = 0xE7;
const CMD_IDENTIFY: u8 = 0xEC;

const POLL_TIMEOUT: usize = 500_000;

#[derive(Clone, Debug)]
pub struct AtaDriveInfo {
    pub model: String,
    pub sectors_lba28: u32,
}

impl AtaDriveInfo {
    pub fn size_mib(&self) -> u64 {
        (self.sectors_lba28 as u64 * 512) / (1024 * 1024)
    }
}

#[inline]
fn io_delay() {
    // Reading alternate status 4 times creates ~400ns settle delay after drive select.
    unsafe {
        let mut alt = Port::<u8>::new(ATA_ALT_STATUS);
        for _ in 0..4 {
            let _ = alt.read();
        }
    }
}

fn wait_not_busy() -> Result<u8, &'static str> {
    unsafe {
        let mut status_port = Port::<u8>::new(ATA_STATUS_CMD);
        for _ in 0..POLL_TIMEOUT {
            let st = status_port.read();
            if st == 0xFF {
                return Err("ATA bus floating (no drive)");
            }
            if (st & STATUS_BSY) == 0 {
                return Ok(st);
            }
        }
    }
    Err("ATA BSY timeout")
}

fn wait_drq() -> Result<(), &'static str> {
    unsafe {
        let mut status_port = Port::<u8>::new(ATA_STATUS_CMD);
        for _ in 0..POLL_TIMEOUT {
            let st = status_port.read();
            if st == 0xFF {
                return Err("ATA bus floating (no drive)");
            }
            if (st & (STATUS_ERR | STATUS_DF)) != 0 {
                return Err("ATA error/device fault");
            }
            if (st & STATUS_BSY) == 0 && (st & STATUS_DRQ) != 0 {
                return Ok(());
            }
        }
    }
    Err("ATA DRQ timeout")
}

/// Identifies the ATA Primary Slave disk (index 1, drive select `0xB0`).
pub fn identify() -> Option<AtaDriveInfo> {
    unsafe {
        Port::<u8>::new(ATA_DRIVE_HEAD).write(0xB0); // Primary Slave
        io_delay();

        Port::<u8>::new(ATA_SECTOR_COUNT).write(0);
        Port::<u8>::new(ATA_LBA_LOW).write(0);
        Port::<u8>::new(ATA_LBA_MID).write(0);
        Port::<u8>::new(ATA_LBA_HIGH).write(0);
        Port::<u8>::new(ATA_STATUS_CMD).write(CMD_IDENTIFY);

        let initial_status = Port::<u8>::new(ATA_STATUS_CMD).read();
        if initial_status == 0 || initial_status == 0xFF {
            return None;
        }

        if wait_not_busy().is_err() {
            return None;
        }

        // Non-zero LBA mid/high indicates ATAPI/SATA, not standard ATA.
        let mid = Port::<u8>::new(ATA_LBA_MID).read();
        let high = Port::<u8>::new(ATA_LBA_HIGH).read();
        if mid != 0 || high != 0 {
            return None;
        }

        if wait_drq().is_err() {
            return None;
        }

        let mut words = [0u16; 256];
        let mut data_port = Port::<u16>::new(ATA_DATA);
        for w in &mut words {
            *w = data_port.read();
        }

        // Words 27..47 hold 40-char ASCII model string, byte-swapped within each 16-bit word.
        let mut model_bytes = [0u8; 40];
        for i in 0..20 {
            let word = words[27 + i];
            model_bytes[i * 2] = (word >> 8) as u8;
            model_bytes[i * 2 + 1] = (word & 0xFF) as u8;
        }
        let model_str = core::str::from_utf8(&model_bytes)
            .unwrap_or("ATA Disk")
            .trim();
        let model = if model_str.is_empty() {
            String::from("ATA Disk")
        } else {
            String::from(model_str)
        };

        let sectors_lba28 = (words[60] as u32) | ((words[61] as u32) << 16);
        if sectors_lba28 == 0 {
            return None;
        }

        Some(AtaDriveInfo {
            model,
            sectors_lba28,
        })
    }
}

/// Reads a single 512-byte sector at 28-bit `lba` from ATA Primary Slave.
pub fn read_sector(lba: u32, buf: &mut [u8; 512]) -> Result<(), &'static str> {
    if lba > 0x0FFF_FFFF {
        return Err("LBA exceeds 28-bit limit");
    }
    wait_not_busy()?;

    unsafe {
        // 0xF0 = LBA mode (0x40) | Primary Slave (0x10) | base (0xA0)
        Port::<u8>::new(ATA_DRIVE_HEAD).write(0xF0 | ((lba >> 24) as u8 & 0x0F));
        io_delay();
        Port::<u8>::new(ATA_ERROR).write(0);
        Port::<u8>::new(ATA_SECTOR_COUNT).write(1);
        Port::<u8>::new(ATA_LBA_LOW).write((lba & 0xFF) as u8);
        Port::<u8>::new(ATA_LBA_MID).write(((lba >> 8) & 0xFF) as u8);
        Port::<u8>::new(ATA_LBA_HIGH).write(((lba >> 16) & 0xFF) as u8);
        Port::<u8>::new(ATA_STATUS_CMD).write(CMD_READ_SECTORS);
        io_delay();
    }

    wait_drq()?;

    unsafe {
        let mut data_port = Port::<u16>::new(ATA_DATA);
        for i in 0..256 {
            let word = data_port.read();
            buf[i * 2] = (word & 0xFF) as u8;
            buf[i * 2 + 1] = (word >> 8) as u8;
        }
    }
    Ok(())
}

/// Writes a single 512-byte sector at 28-bit `lba` to ATA Primary Slave and flushes cache.
pub fn write_sector(lba: u32, buf: &[u8; 512]) -> Result<(), &'static str> {
    if lba > 0x0FFF_FFFF {
        return Err("LBA exceeds 28-bit limit");
    }
    wait_not_busy()?;

    unsafe {
        Port::<u8>::new(ATA_DRIVE_HEAD).write(0xF0 | ((lba >> 24) as u8 & 0x0F));
        io_delay();
        Port::<u8>::new(ATA_ERROR).write(0);
        Port::<u8>::new(ATA_SECTOR_COUNT).write(1);
        Port::<u8>::new(ATA_LBA_LOW).write((lba & 0xFF) as u8);
        Port::<u8>::new(ATA_LBA_MID).write(((lba >> 8) & 0xFF) as u8);
        Port::<u8>::new(ATA_LBA_HIGH).write(((lba >> 16) & 0xFF) as u8);
        Port::<u8>::new(ATA_STATUS_CMD).write(CMD_WRITE_SECTORS);
        io_delay();
    }

    wait_drq()?;

    unsafe {
        let mut data_port = Port::<u16>::new(ATA_DATA);
        for i in 0..256 {
            let word = u16::from_le_bytes([buf[i * 2], buf[i * 2 + 1]]);
            data_port.write(word);
        }
    }
    let st = wait_not_busy()?;
    if (st & (STATUS_ERR | STATUS_DF)) != 0 {
        return Err("ATA write error/device fault");
    }
    unsafe {
        Port::<u8>::new(ATA_STATUS_CMD).write(CMD_CACHE_FLUSH);
        io_delay();
    }
    let flush_st = wait_not_busy()?;
    if (flush_st & (STATUS_ERR | STATUS_DF)) != 0 {
        return Err("ATA cache flush error/device fault");
    }
    Ok(())
}
