use core::ptr::{addr_of, addr_of_mut, read_volatile, write_volatile};
use core::sync::atomic::{AtomicU64, Ordering};
use spin::Mutex;

use crate::{memory, pci};

const INTEL_VENDOR_ID: u16 = 0x8086;
const E1000_DEVICE_ID: u16 = 0x100E; // Intel 82540EM Gigabit Ethernet
const E1000_MMIO_VIRT: u64 = 0x0000_3000_0000_0000;
const E1000_MMIO_PAGES: u64 = 32; // 128 KiB

// Register offsets
const REG_CTRL: usize = 0x0000;
const REG_STATUS: usize = 0x0008;
const REG_EERD: usize = 0x0014;
const REG_TCTL: usize = 0x0400;
const REG_TIPG: usize = 0x0410;
const REG_TDBAL: usize = 0x3800;
const REG_TDBAH: usize = 0x3804;
const REG_TDLEN: usize = 0x3808;
const REG_TDH: usize = 0x3810;
const REG_TDT: usize = 0x3818;
const REG_RAL0: usize = 0x5400;
const REG_RAH0: usize = 0x5404;

const CTRL_SLU: u32 = 1 << 6;
const TX_DESC_COUNT: usize = 8;
const TX_CMD_EOP: u8 = 1 << 0;
const TX_CMD_IFCS: u8 = 1 << 1;
const TX_CMD_RS: u8 = 1 << 3;
const TX_STATUS_DD: u8 = 1 << 0;

#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct TxDesc {
    addr: u64,
    length: u16,
    cso: u8,
    cmd: u8,
    status: u8,
    css: u8,
    special: u16,
}

impl TxDesc {
    const fn empty() -> Self {
        Self {
            addr: 0,
            length: 0,
            cso: 0,
            cmd: 0,
            status: TX_STATUS_DD,
            css: 0,
            special: 0,
        }
    }
}

#[repr(C, align(16))]
struct TxRing([TxDesc; TX_DESC_COUNT]);

#[repr(C, align(16))]
struct TxBuffer([u8; 256]);

#[repr(C, align(4096))]
struct TxDma {
    ring: TxRing,
    buf: TxBuffer,
    tail: usize,
}

static TX_DMA: Mutex<TxDma> = Mutex::new(TxDma {
    ring: TxRing([TxDesc::empty(); TX_DESC_COUNT]),
    buf: TxBuffer([0u8; 256]),
    tail: 0,
});
static TX_PACKETS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug)]
pub struct NetInfo {
    pub bdf: (u8, u8, u8),
    pub bar0_phys: u64,
    pub mac: [u8; 6],
    pub link_up: bool,
    pub ip: [u8; 4],
    pub gateway: [u8; 4],
    pub tx_packets: u64,
}

static NET_STATE: Mutex<Option<NetInfo>> = Mutex::new(None);

#[inline]
unsafe fn mmio_read(offset: usize) -> u32 {
    read_volatile((E1000_MMIO_VIRT as usize + offset) as *const u32)
}

#[inline]
unsafe fn mmio_write(offset: usize, value: u32) {
    write_volatile((E1000_MMIO_VIRT as usize + offset) as *mut u32, value);
}

unsafe fn read_eeprom_word(addr: u8) -> Option<u16> {
    mmio_write(REG_EERD, 1 | ((addr as u32) << 8));
    for _ in 0..100_000 {
        let val = mmio_read(REG_EERD);
        if (val & (1 << 4)) != 0 {
            return Some((val >> 16) as u16);
        }
    }
    None
}

unsafe fn read_mac() -> [u8; 6] {
    let ral = mmio_read(REG_RAL0);
    let rah = mmio_read(REG_RAH0);
    let mac = [
        (ral & 0xFF) as u8,
        ((ral >> 8) & 0xFF) as u8,
        ((ral >> 16) & 0xFF) as u8,
        ((ral >> 24) & 0xFF) as u8,
        (rah & 0xFF) as u8,
        ((rah >> 8) & 0xFF) as u8,
    ];
    if mac.iter().any(|&b| b != 0) {
        return mac;
    }

    let w0 = read_eeprom_word(0).unwrap_or(0);
    let w1 = read_eeprom_word(1).unwrap_or(0);
    let w2 = read_eeprom_word(2).unwrap_or(0);
    [
        (w0 & 0xFF) as u8,
        (w0 >> 8) as u8,
        (w1 & 0xFF) as u8,
        (w1 >> 8) as u8,
        (w2 & 0xFF) as u8,
        (w2 >> 8) as u8,
    ]
}

/// Probes PCI for Intel E1000 (8086:100e), maps BAR0 MMIO, brings link up, and initializes TX DMA ring.
pub fn init() -> Option<NetInfo> {
    let dev = pci::find_device(INTEL_VENDOR_ID, E1000_DEVICE_ID)?;

    // Enable PCI Memory Space (bit 1) and Bus Master DMA (bit 2).
    let cmd = pci::config_read_u32(dev.bus, dev.device, dev.function, 0x04);
    pci::config_write_u32(dev.bus, dev.device, dev.function, 0x04, cmd | 0x06);

    let bar0_raw = pci::config_read_u32(dev.bus, dev.device, dev.function, 0x10);
    // Reject I/O-space BARs (bit 0 == 1).
    if (bar0_raw & 0x1) != 0 {
        return None;
    }
    let bar0_phys = if (bar0_raw & 0x6) == 0x4 {
        let bar1_hi = pci::config_read_u32(dev.bus, dev.device, dev.function, 0x14) as u64;
        (bar1_hi << 32) | ((bar0_raw & 0xFFFF_FFF0) as u64)
    } else {
        (bar0_raw & 0xFFFF_FFF0) as u64
    };
    if bar0_phys == 0 {
        return None;
    }

    if memory::map_mmio_pages(bar0_phys, E1000_MMIO_VIRT, E1000_MMIO_PAGES).is_err() {
        return None;
    }

    let mut tx = TX_DMA.lock();
    tx.ring = TxRing([TxDesc::empty(); TX_DESC_COUNT]);
    let ring_virt = addr_of!(tx.ring) as u64;
    let ring_phys = memory::translate_addr(ring_virt)?;

    let (mac, link_up) = unsafe {
        let mac = read_mac();
        let ctrl = mmio_read(REG_CTRL);
        mmio_write(REG_CTRL, ctrl | CTRL_SLU);

        // Disable TX before reprogramming descriptor ring registers.
        mmio_write(REG_TCTL, 0);
        mmio_write(REG_TDBAL, (ring_phys & 0xFFFF_FFFF) as u32);
        mmio_write(REG_TDBAH, (ring_phys >> 32) as u32);
        mmio_write(REG_TDLEN, (TX_DESC_COUNT * core::mem::size_of::<TxDesc>()) as u32);
        mmio_write(REG_TDH, 0);
        mmio_write(REG_TDT, 0);

        // Enable TX (EN | PSP | CT=0x10 | COLD=0x40) and standard IEEE 802.3 inter-packet gap.
        mmio_write(REG_TCTL, 0x0104_00FA);
        mmio_write(REG_TIPG, 0x0060_200A);

        let status = mmio_read(REG_STATUS);
        (mac, (status & 0x02) != 0)
    };

    tx.tail = 0;
    drop(tx);
    TX_PACKETS.store(0, Ordering::Relaxed);

    let info = NetInfo {
        bdf: (dev.bus, dev.device, dev.function),
        bar0_phys,
        mac,
        link_up,
        ip: [10, 0, 2, 15],
        gateway: [10, 0, 2, 2],
        tx_packets: 0,
    };
    *NET_STATE.lock() = Some(info);
    Some(info)
}

pub fn info() -> Option<NetInfo> {
    let guard = NET_STATE.lock();
    let mut info = (*guard)?;
    info.link_up = unsafe { (mmio_read(REG_STATUS) & 0x02) != 0 };
    info.tx_packets = TX_PACKETS.load(Ordering::Relaxed);
    Some(info)
}

/// Builds a 42-byte Ethernet + ARP Request frame and transmits it via real E1000 DMA TX descriptor.
pub fn send_arp_request(target_ip: [u8; 4]) -> Result<u64, &'static str> {
    let net = info().ok_or("E1000 NIC not initialized")?;

    let mut frame = [0u8; 42];
    // Ethernet Header (14 bytes)
    frame[0..6].copy_from_slice(&[0xFF; 6]); // Broadcast dst
    frame[6..12].copy_from_slice(&net.mac); // Src MAC
    frame[12..14].copy_from_slice(&0x0806u16.to_be_bytes()); // EtherType: ARP
    // ARP Payload (28 bytes)
    frame[14..16].copy_from_slice(&1u16.to_be_bytes()); // HTYPE: Ethernet
    frame[16..18].copy_from_slice(&0x0800u16.to_be_bytes()); // PTYPE: IPv4
    frame[18] = 6; // HLEN
    frame[19] = 4; // PLEN
    frame[20..22].copy_from_slice(&1u16.to_be_bytes()); // OPER: Request
    frame[22..28].copy_from_slice(&net.mac); // SHA
    frame[28..32].copy_from_slice(&net.ip); // SPA
    frame[32..38].copy_from_slice(&[0u8; 6]); // THA
    frame[38..42].copy_from_slice(&target_ip); // TPA

    let mut tx = TX_DMA.lock();
    let buf_virt = addr_of!(tx.buf) as u64;
    let buf_phys = memory::translate_addr(buf_virt).ok_or("TX buffer physical translation failed")?;

    let idx = tx.tail % TX_DESC_COUNT;
    let prev_idx = (idx + TX_DESC_COUNT - 1) % TX_DESC_COUNT;
    let next_idx = (idx + 1) % TX_DESC_COUNT;

    // Ensure the previous descriptor completed before overwriting the shared TX buffer.
    unsafe {
        let prev_status = addr_of!(tx.ring.0[prev_idx].status);
        let curr_status = addr_of!(tx.ring.0[idx].status);
        let mut ready = false;
        for _ in 0..500_000 {
            if (read_volatile(prev_status) & TX_STATUS_DD) != 0
                && (read_volatile(curr_status) & TX_STATUS_DD) != 0
            {
                ready = true;
                break;
            }
        }
        if !ready {
            return Err("E1000 TX buffer busy");
        }
    }

    tx.buf.0[..42].copy_from_slice(&frame);

    unsafe {
        let desc_ptr = addr_of_mut!(tx.ring.0[idx]);
        (*desc_ptr).addr = buf_phys;
        (*desc_ptr).length = 42;
        (*desc_ptr).cso = 0;
        (*desc_ptr).cmd = TX_CMD_EOP | TX_CMD_IFCS | TX_CMD_RS;
        (*desc_ptr).status = 0;
        (*desc_ptr).css = 0;
        (*desc_ptr).special = 0;

        core::sync::atomic::fence(Ordering::SeqCst);
        tx.tail = next_idx;
        mmio_write(REG_TDT, next_idx as u32);

        let mut completed = false;
        let status_ptr = addr_of!((*desc_ptr).status);
        for _ in 0..500_000 {
            if (read_volatile(status_ptr) & TX_STATUS_DD) != 0 {
                completed = true;
                break;
            }
        }
        if !completed {
            return Err("E1000 TX descriptor timeout");
        }
    }
    drop(tx);

    let count = TX_PACKETS.fetch_add(1, Ordering::Relaxed) + 1;
    Ok(count)
}
