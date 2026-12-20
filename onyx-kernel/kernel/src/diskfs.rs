use alloc::string::String;
use alloc::vec::Vec;

use crate::ata::{self, AtaDriveInfo};

pub const MAGIC: &[u8; 8] = b"ONYXFS01";
pub const VERSION: u32 = 1;
pub const MAX_FILES: usize = 32;
pub const TABLE_START_LBA: u32 = 1;
pub const TABLE_SECTORS: u32 = 4; // 32 entries * 64 bytes = 2048 bytes
pub const DATA_START_LBA: u32 = 5;
pub const SECTORS_PER_SLOT: u32 = 8; // 4 KiB per file slot
pub const MAX_FILE_SIZE: usize = (SECTORS_PER_SLOT as usize) * 512;
const ENTRY_SIZE: usize = 64;
const ENTRIES_PER_SECTOR: usize = 512 / ENTRY_SIZE; // 8

#[derive(Clone, Debug)]
pub struct DiskFileEntry {
    pub name: String,
    pub size: u32,
    pub start_lba: u32,
    pub sector_count: u32,
}

#[derive(Clone, Debug)]
struct RawEntry {
    used: bool,
    name: [u8; 32],
    size: u32,
    start_lba: u32,
    sector_count: u32,
}

impl RawEntry {
    fn empty() -> Self {
        Self {
            used: false,
            name: [0u8; 32],
            size: 0,
            start_lba: 0,
            sector_count: 0,
        }
    }

    fn decode(bytes: &[u8]) -> Self {
        let used = bytes[0] != 0;
        let mut name = [0u8; 32];
        name.copy_from_slice(&bytes[1..33]);
        let size = u32::from_le_bytes([bytes[33], bytes[34], bytes[35], bytes[36]]);
        let start_lba = u32::from_le_bytes([bytes[37], bytes[38], bytes[39], bytes[40]]);
        let sector_count = u32::from_le_bytes([bytes[41], bytes[42], bytes[43], bytes[44]]);
        Self {
            used,
            name,
            size,
            start_lba,
            sector_count,
        }
    }

    fn encode(&self, out: &mut [u8]) {
        out.fill(0);
        out[0] = if self.used { 1 } else { 0 };
        out[1..33].copy_from_slice(&self.name);
        out[33..37].copy_from_slice(&self.size.to_le_bytes());
        out[37..41].copy_from_slice(&self.start_lba.to_le_bytes());
        out[41..45].copy_from_slice(&self.sector_count.to_le_bytes());
    }

    fn name_str(&self) -> String {
        let end = self.name.iter().position(|&b| b == 0).unwrap_or(self.name.len());
        String::from(core::str::from_utf8(&self.name[..end]).unwrap_or("?"))
    }
}

pub fn drive_info() -> Option<AtaDriveInfo> {
    ata::identify()
}

pub fn is_available() -> bool {
    ata::identify().is_some()
}

pub fn is_formatted() -> bool {
    let mut sec = [0u8; 512];
    if ata::read_sector(0, &mut sec).is_err() {
        return false;
    }
    &sec[0..8] == MAGIC
}

pub fn format() -> Result<(), &'static str> {
    if !is_available() {
        return Err("no ATA Primary Slave disk attached");
    }

    let mut superblock = [0u8; 512];
    superblock[0..8].copy_from_slice(MAGIC);
    superblock[8..12].copy_from_slice(&VERSION.to_le_bytes());
    superblock[12..16].copy_from_slice(&(MAX_FILES as u32).to_le_bytes());
    superblock[16..20].copy_from_slice(&DATA_START_LBA.to_le_bytes());
    ata::write_sector(0, &superblock)?;

    let empty = [0u8; 512];
    for i in 0..TABLE_SECTORS {
        ata::write_sector(TABLE_START_LBA + i, &empty)?;
    }
    Ok(())
}

fn read_table() -> Result<Vec<RawEntry>, &'static str> {
    if !is_formatted() {
        return Err("disk is not formatted with OnyxFS (run 'diskformat')");
    }
    let mut entries = Vec::with_capacity(MAX_FILES);
    let mut sec = [0u8; 512];
    for i in 0..TABLE_SECTORS {
        ata::read_sector(TABLE_START_LBA + i, &mut sec)?;
        for j in 0..ENTRIES_PER_SECTOR {
            let off = j * ENTRY_SIZE;
            entries.push(RawEntry::decode(&sec[off..off + ENTRY_SIZE]));
        }
    }
    Ok(entries)
}

fn write_table(entries: &[RawEntry]) -> Result<(), &'static str> {
    let mut sec = [0u8; 512];
    for i in 0..TABLE_SECTORS as usize {
        sec.fill(0);
        for j in 0..ENTRIES_PER_SECTOR {
            let idx = i * ENTRIES_PER_SECTOR + j;
            if idx < entries.len() {
                let off = j * ENTRY_SIZE;
                entries[idx].encode(&mut sec[off..off + ENTRY_SIZE]);
            }
        }
        ata::write_sector(TABLE_START_LBA + i as u32, &sec)?;
    }
    Ok(())
}

pub fn list_files() -> Result<Vec<DiskFileEntry>, &'static str> {
    let table = read_table()?;
    let mut out = Vec::new();
    for entry in table {
        if entry.used {
            out.push(DiskFileEntry {
                name: entry.name_str(),
                size: entry.size,
                start_lba: entry.start_lba,
                sector_count: entry.sector_count,
            });
        }
    }
    Ok(out)
}

pub fn write_file(name: &str, data: &[u8]) -> Result<(), &'static str> {
    if name.is_empty() || name.len() > 31 {
        return Err("filename must be 1..31 bytes");
    }
    if name.bytes().any(|b| b == 0 || b == b'/') {
        return Err("filename cannot contain NUL or '/'");
    }
    if data.len() > MAX_FILE_SIZE {
        return Err("file exceeds 4 KiB slot limit");
    }

    let mut table = read_table()?;
    let slot_idx = match table.iter().position(|e| e.used && e.name_str() == name) {
        Some(existing) => existing,
        None => table
            .iter()
            .position(|e| !e.used)
            .ok_or("OnyxFS file table full (32 files max)")?,
    };

    let start_lba = DATA_START_LBA + (slot_idx as u32) * SECTORS_PER_SLOT;
    let sector_count = ((data.len() + 511) / 512).max(1) as u32;

    let mut sec = [0u8; 512];
    for s in 0..sector_count {
        sec.fill(0);
        let begin = (s as usize) * 512;
        if begin < data.len() {
            let end = (begin + 512).min(data.len());
            sec[..(end - begin)].copy_from_slice(&data[begin..end]);
        }
        ata::write_sector(start_lba + s, &sec)?;
    }

    let mut raw = RawEntry::empty();
    raw.used = true;
    let name_bytes = name.as_bytes();
    raw.name[..name_bytes.len()].copy_from_slice(name_bytes);
    raw.size = data.len() as u32;
    raw.start_lba = start_lba;
    raw.sector_count = sector_count;
    table[slot_idx] = raw;

    write_table(&table)
}

pub fn read_file(name: &str) -> Result<Vec<u8>, &'static str> {
    let table = read_table()?;
    let entry = table
        .iter()
        .find(|e| e.used && e.name_str() == name)
        .ok_or("file not found on OnyxFS")?;

    let total = entry.size as usize;
    if total > MAX_FILE_SIZE {
        return Err("corrupt OnyxFS entry: size exceeds slot limit");
    }
    if entry.sector_count > SECTORS_PER_SLOT {
        return Err("corrupt OnyxFS entry: sector count exceeds slot limit");
    }
    let data_end_lba = DATA_START_LBA + (MAX_FILES as u32) * SECTORS_PER_SLOT;
    if entry.start_lba < DATA_START_LBA || entry.start_lba >= data_end_lba {
        return Err("corrupt OnyxFS entry: invalid start LBA");
    }
    let mut out = Vec::with_capacity(total);
    let mut sec = [0u8; 512];

    for s in 0..entry.sector_count {
        let lba = entry
            .start_lba
            .checked_add(s)
            .ok_or("corrupt OnyxFS entry: LBA overflow")?;
        if lba >= data_end_lba {
            return Err("corrupt OnyxFS entry: LBA out of bounds");
        }
        ata::read_sector(lba, &mut sec)?;
        let remaining = total.saturating_sub(out.len());
        let take = remaining.min(512);
        out.extend_from_slice(&sec[..take]);
        if out.len() >= total {
            break;
        }
    }
    Ok(out)
}

pub fn delete_file(name: &str) -> Result<(), &'static str> {
    let mut table = read_table()?;
    let idx = table
        .iter()
        .position(|e| e.used && e.name_str() == name)
        .ok_or("file not found on OnyxFS")?;
    table[idx] = RawEntry::empty();
    write_table(&table)
}
