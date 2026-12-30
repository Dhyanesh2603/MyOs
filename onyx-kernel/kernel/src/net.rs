use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::ptr::{addr_of, addr_of_mut, read_volatile, write_volatile};
use core::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use spin::Mutex;
use x86_64::instructions::interrupts;

use crate::{interrupts as irq, memory, pci};

const INTEL_VENDOR_ID: u16 = 0x8086;
const E1000_DEVICE_ID: u16 = 0x100E; // Intel 82540EM Gigabit Ethernet
const E1000_MMIO_VIRT: u64 = 0x0000_3000_0000_0000;
const E1000_MMIO_PAGES: u64 = 32; // 128 KiB

// Register offsets
const REG_CTRL: usize = 0x0000;
const REG_STATUS: usize = 0x0008;
const REG_EERD: usize = 0x0014;
const REG_MDIC: usize = 0x0020;
const REG_IMC: usize = 0x00D8;
const REG_ICR: usize = 0x00C0;
const REG_RCTL: usize = 0x0100;
const REG_TCTL: usize = 0x0400;
const REG_TIPG: usize = 0x0410;
const REG_RDBAL: usize = 0x2800;
const REG_RDBAH: usize = 0x2804;
const REG_RDLEN: usize = 0x2808;
const REG_RDH: usize = 0x2810;
const REG_RDT: usize = 0x2818;
const REG_TDBAL: usize = 0x3800;
const REG_TDBAH: usize = 0x3804;
const REG_TDLEN: usize = 0x3808;
const REG_TDH: usize = 0x3810;
const REG_TDT: usize = 0x3818;
const REG_MTA_BASE: usize = 0x5200;
const REG_RAL0: usize = 0x5400;
const REG_RAH0: usize = 0x5404;

const CTRL_ASDE: u32 = 1 << 5;
const CTRL_SLU: u32 = 1 << 6;

// RCTL bits: EN | UPE | MPE | BAM | BSIZE=2048 | SECRC
const RCTL_EN: u32 = 1 << 1;
const RCTL_UPE: u32 = 1 << 3;
const RCTL_MPE: u32 = 1 << 4;
const RCTL_BAM: u32 = 1 << 15;
const RCTL_SECRC: u32 = 1 << 26;

const TX_DESC_COUNT: usize = 8;
const RX_DESC_COUNT: usize = 16;
const TX_CMD_EOP: u8 = 1 << 0;
const TX_CMD_IFCS: u8 = 1 << 1;
const TX_CMD_RS: u8 = 1 << 3;
const TX_STATUS_DD: u8 = 1 << 0;
const RX_STATUS_DD: u8 = 1 << 0;

const ETHERTYPE_IPV4: u16 = 0x0800;
const ETHERTYPE_ARP: u16 = 0x0806;
const IP_PROTO_ICMP: u8 = 1;
const IP_PROTO_UDP: u8 = 17;

pub const DEFAULT_IP: [u8; 4] = [10, 0, 2, 15];
pub const DEFAULT_GATEWAY: [u8; 4] = [10, 0, 2, 2];
pub const DEFAULT_DNS: [u8; 4] = [10, 0, 2, 3];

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
#[derive(Clone, Copy)]
struct RxDesc {
    addr: u64,
    length: u16,
    checksum: u16,
    status: u8,
    errors: u8,
    special: u16,
}

impl RxDesc {
    const fn empty() -> Self {
        Self {
            addr: 0,
            length: 0,
            checksum: 0,
            status: 0,
            errors: 0,
            special: 0,
        }
    }
}

#[repr(C, align(4096))]
struct TxRing([TxDesc; TX_DESC_COUNT]);

/// 2048-byte aligned TX buffer never crosses a 4 KiB physical page boundary.
#[repr(C, align(2048))]
struct TxBuffer([u8; 1536]);

#[repr(C, align(4096))]
struct TxDma {
    ring: TxRing,
    buf: TxBuffer,
    tail: usize,
}

#[repr(C, align(4096))]
struct RxRing([RxDesc; RX_DESC_COUNT]);

/// Each 2048-byte RX buffer is 2048-byte aligned, so it never crosses a 4 KiB page boundary.
#[repr(C, align(2048))]
#[derive(Clone, Copy)]
struct RxBuf([u8; 2048]);

#[repr(C, align(4096))]
struct RxDma {
    ring: RxRing,
    bufs: [RxBuf; RX_DESC_COUNT],
    next_rx: usize,
    ready: bool,
}

static TX_DMA: Mutex<TxDma> = Mutex::new(TxDma {
    ring: TxRing([TxDesc::empty(); TX_DESC_COUNT]),
    buf: TxBuffer([0u8; 1536]),
    tail: 0,
});

static RX_DMA: Mutex<RxDma> = Mutex::new(RxDma {
    ring: RxRing([RxDesc::empty(); RX_DESC_COUNT]),
    bufs: [RxBuf([0u8; 2048]); RX_DESC_COUNT],
    next_rx: 0,
    ready: false,
});

static TX_PACKETS: AtomicU64 = AtomicU64::new(0);
static RX_PACKETS: AtomicU64 = AtomicU64::new(0);
static IP_ID: AtomicU16 = AtomicU16::new(1);

#[derive(Clone, Copy, Debug)]
pub struct NetInfo {
    pub bdf: (u8, u8, u8),
    pub bar0_phys: u64,
    pub mac: [u8; 6],
    pub link_up: bool,
    pub ip: [u8; 4],
    pub gateway: [u8; 4],
    pub dns: [u8; 4],
    pub tx_packets: u64,
    pub rx_packets: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct PingResult {
    pub from: [u8; 4],
    pub seq: u16,
    pub ttl: u8,
    pub rtt_ticks: u64,
    pub bytes: usize,
}

#[derive(Clone, Copy, Debug)]
struct IcmpReply {
    src_ip: [u8; 4],
    id: u16,
    seq: u16,
    ttl: u8,
    tick: u64,
    payload_len: usize,
}

#[derive(Clone, Debug)]
struct UdpPacket {
    #[allow(dead_code)]
    src_ip: [u8; 4],
    #[allow(dead_code)]
    src_port: u16,
    dst_port: u16,
    payload: Vec<u8>,
}

static NET_STATE: Mutex<Option<NetInfo>> = Mutex::new(None);
static ARP_CACHE: Mutex<Vec<([u8; 4], [u8; 6])>> = Mutex::new(Vec::new());
static ICMP_REPLIES: Mutex<VecDeque<IcmpReply>> = Mutex::new(VecDeque::new());
static UDP_RX: Mutex<VecDeque<UdpPacket>> = Mutex::new(VecDeque::new());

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

/// Probes PCI for Intel E1000 (8086:100e), maps BAR0 MMIO, brings link up, and initializes TX + RX DMA rings.
pub fn init() -> Option<NetInfo> {
    let dev = pci::find_device(INTEL_VENDOR_ID, E1000_DEVICE_ID)?;

    // Enable PCI Memory Space (bit 1) and Bus Master DMA (bit 2).
    let cmd = pci::config_read_u32(dev.bus, dev.device, dev.function, 0x04);
    pci::config_write_u32(dev.bus, dev.device, dev.function, 0x04, cmd | 0x06);

    let bar0_raw = pci::config_read_u32(dev.bus, dev.device, dev.function, 0x10);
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

    // Prepare TX ring
    let mut tx = TX_DMA.lock();
    tx.ring = TxRing([TxDesc::empty(); TX_DESC_COUNT]);
    let tx_ring_phys = memory::translate_addr(addr_of!(tx.ring) as u64)?;

    // Prepare RX ring and per-buffer physical addresses
    let mut rx = RX_DMA.lock();
    rx.ring = RxRing([RxDesc::empty(); RX_DESC_COUNT]);
    let rx_ring_phys = memory::translate_addr(addr_of!(rx.ring) as u64)?;
    for i in 0..RX_DESC_COUNT {
        let buf_virt = addr_of!(rx.bufs[i].0) as u64;
        let buf_phys = memory::translate_addr(buf_virt)?;
        rx.ring.0[i].addr = buf_phys;
        rx.ring.0[i].status = 0;
    }
    rx.next_rx = 0;

    let (mac, link_up) = unsafe {
        let mac = read_mac();

        // Disable interrupts and stop TX/RX cleanly (avoiding CTRL_RST's 500ms PHY autoneg stall).
        mmio_write(REG_IMC, 0xFFFF_FFFF);
        mmio_write(REG_RCTL, 0);
        mmio_write(REG_TCTL, 0);
        let _ = mmio_read(REG_ICR);

        let ctrl = mmio_read(REG_CTRL);
        mmio_write(REG_CTRL, (ctrl | CTRL_SLU | CTRL_ASDE) & !(1 << 30) & !(1 << 31));

        // Clear multicast table and explicitly program Receive Address 0 (MAC + Address Valid bit).
        for i in 0..128 {
            mmio_write(REG_MTA_BASE + i * 4, 0);
        }
        let ral = (mac[0] as u32)
            | ((mac[1] as u32) << 8)
            | ((mac[2] as u32) << 16)
            | ((mac[3] as u32) << 24);
        let rah = (mac[4] as u32) | ((mac[5] as u32) << 8) | (1 << 31);
        mmio_write(REG_RAL0, ral);
        mmio_write(REG_RAH0, rah);

        // Configure TX ring
        mmio_write(REG_TDBAL, (tx_ring_phys & 0xFFFF_FFFF) as u32);
        mmio_write(REG_TDBAH, (tx_ring_phys >> 32) as u32);
        mmio_write(REG_TDLEN, (TX_DESC_COUNT * core::mem::size_of::<TxDesc>()) as u32);
        mmio_write(REG_TDH, 0);
        mmio_write(REG_TDT, 0);
        mmio_write(REG_TCTL, 0x0104_00FA);
        mmio_write(REG_TIPG, 0x0060_200A);

        // Configure RX ring: enable RCTL BEFORE writing RDT so QEMU's set_rdt()
        // sees RCTL_EN=1 and calls qemu_flush_queued_packets().
        mmio_write(REG_RDBAL, (rx_ring_phys & 0xFFFF_FFFF) as u32);
        mmio_write(REG_RDBAH, (rx_ring_phys >> 32) as u32);
        mmio_write(REG_RDLEN, (RX_DESC_COUNT * core::mem::size_of::<RxDesc>()) as u32);
        mmio_write(REG_RDH, 0);
        mmio_write(REG_RCTL, RCTL_EN | RCTL_UPE | RCTL_MPE | RCTL_BAM | RCTL_SECRC);
        mmio_write(REG_RDT, (RX_DESC_COUNT - 2) as u32);
        mmio_write(REG_RDT, (RX_DESC_COUNT - 1) as u32);

        // Toggle PCI Bus Master 0->1 after RX is enabled to trigger QEMU e1000_write_config() flush.
        let pci_cmd = pci::config_read_u32(dev.bus, dev.device, dev.function, 0x04);
        pci::config_write_u32(dev.bus, dev.device, dev.function, 0x04, (pci_cmd & !0x04) | 0x02);
        pci::config_write_u32(dev.bus, dev.device, dev.function, 0x04, pci_cmd | 0x06);

        // Restart IEEE 802.3 MII PHY auto-negotiation (PHY 1, reg 0 BMCR = AUTOEN | RESTART_AN)
        // so QEMU/hardware cleanly completes link-up and flushes RX queues (fixes UEFI/OVMF).
        mmio_write(REG_MDIC, (1 << 26) | (1 << 21) | 0x1200);
        for _ in 0..100_000 {
            if (mmio_read(REG_MDIC) & (1 << 28)) != 0 {
                break;
            }
            core::hint::spin_loop();
        }

        let status = mmio_read(REG_STATUS);
        (mac, (status & 0x02) != 0)
    };

    tx.tail = 0;
    rx.ready = true;
    drop(rx);
    drop(tx);
    TX_PACKETS.store(0, Ordering::Relaxed);
    RX_PACKETS.store(0, Ordering::Relaxed);

    let info = NetInfo {
        bdf: (dev.bus, dev.device, dev.function),
        bar0_phys,
        mac,
        link_up,
        ip: DEFAULT_IP,
        gateway: DEFAULT_GATEWAY,
        dns: DEFAULT_DNS,
        tx_packets: 0,
        rx_packets: 0,
    };
    *NET_STATE.lock() = Some(info);
    Some(info)
}

pub fn info() -> Option<NetInfo> {
    let guard = NET_STATE.lock();
    let mut info = (*guard)?;
    info.link_up = unsafe { (mmio_read(REG_STATUS) & 0x02) != 0 };
    info.tx_packets = TX_PACKETS.load(Ordering::Relaxed);
    info.rx_packets = RX_PACKETS.load(Ordering::Relaxed);
    Some(info)
}

/// Waits up to `max_ticks` PIT ticks for IEEE 802.3 MII PHY auto-negotiation to complete Link UP.
pub fn wait_link_up(max_ticks: u64) {
    if NET_STATE.lock().is_none() {
        return;
    }
    let start = irq::ticks();
    while unsafe { (mmio_read(REG_STATUS) & 0x02) == 0 } {
        if irq::ticks().wrapping_sub(start) >= max_ticks {
            break;
        }
        if interrupts::are_enabled() {
            x86_64::instructions::hlt();
        } else {
            core::hint::spin_loop();
        }
    }
    if let Some(ref mut st) = *NET_STATE.lock() {
        st.link_up = unsafe { (mmio_read(REG_STATUS) & 0x02) != 0 };
    }
}

pub fn arp_table() -> Vec<([u8; 4], [u8; 6])> {
    ARP_CACHE.lock().clone()
}

fn arp_insert(ip: [u8; 4], mac: [u8; 6]) {
    let mut cache = ARP_CACHE.lock();
    if let Some(entry) = cache.iter_mut().find(|(e_ip, _)| *e_ip == ip) {
        entry.1 = mac;
    } else {
        if cache.len() >= 32 {
            cache.remove(0);
        }
        cache.push((ip, mac));
    }
}

fn arp_lookup(ip: [u8; 4]) -> Option<[u8; 6]> {
    ARP_CACHE
        .lock()
        .iter()
        .find(|(e_ip, _)| *e_ip == ip)
        .map(|(_, mac)| *mac)
}

/// Computes RFC 1071 16-bit one's complement internet checksum.
fn internet_checksum(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let mut i = 0;
    while i + 1 < data.len() {
        let word = u16::from_be_bytes([data[i], data[i + 1]]) as u32;
        sum = sum.wrapping_add(word);
        i += 2;
    }
    if i < data.len() {
        sum = sum.wrapping_add((data[i] as u32) << 8);
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

/// Transmits a raw Ethernet frame (14..=1514 bytes) via the E1000 TX DMA ring.
pub fn send_raw_frame(frame: &[u8]) -> Result<u64, &'static str> {
    if frame.len() < 14 || frame.len() > 1514 {
        return Err("invalid Ethernet frame length");
    }
    if info().is_none() {
        return Err("E1000 NIC not initialized");
    }

    let mut tx = TX_DMA.lock();
    let buf_virt = addr_of!(tx.buf.0) as u64;
    let buf_phys =
        memory::translate_addr(buf_virt).ok_or("TX buffer physical translation failed")?;

    let idx = tx.tail % TX_DESC_COUNT;
    let prev_idx = (idx + TX_DESC_COUNT - 1) % TX_DESC_COUNT;
    let next_idx = (idx + 1) % TX_DESC_COUNT;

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

    tx.buf.0[..frame.len()].copy_from_slice(frame);

    unsafe {
        let desc_ptr = addr_of_mut!(tx.ring.0[idx]);
        (*desc_ptr).addr = buf_phys;
        (*desc_ptr).length = frame.len() as u16;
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

/// Polls the E1000 RX DMA ring, processing all received Ethernet frames (ARP, IPv4/ICMP, UDP).
pub fn poll_rx() -> usize {
    let net = match info() {
        Some(n) => n,
        None => return 0,
    };

    let mut frames: Vec<Vec<u8>> = Vec::new();
    {
        let mut rx = RX_DMA.lock();
        if !rx.ready {
            return 0;
        }
        for _ in 0..RX_DESC_COUNT {
            let idx = rx.next_rx;
            let status = unsafe { read_volatile(addr_of!(rx.ring.0[idx].status)) };
            if (status & RX_STATUS_DD) == 0 {
                // Re-poke RDT if no packets have been received yet so QEMU's set_rdt()
                // flushes queued packets once link auto-negotiation completes (UEFI/OVMF).
                if RX_PACKETS.load(Ordering::Relaxed) == 0 {
                    let tail = (idx + RX_DESC_COUNT - 1) % RX_DESC_COUNT;
                    unsafe { mmio_write(REG_RDT, tail as u32); }
                }
                break;
            }
            let len = unsafe { read_volatile(addr_of!(rx.ring.0[idx].length)) } as usize;
            let take = len.min(2048);
            if take >= 14 {
                frames.push(rx.bufs[idx].0[..take].to_vec());
            }
            unsafe {
                write_volatile(addr_of_mut!(rx.ring.0[idx].status), 0);
                core::sync::atomic::fence(Ordering::SeqCst);
                mmio_write(REG_RDT, idx as u32);
            }
            rx.next_rx = (idx + 1) % RX_DESC_COUNT;
            RX_PACKETS.fetch_add(1, Ordering::Relaxed);
        }
    }

    let count = frames.len();
    for frame in &frames {
        handle_rx_frame(frame, &net);
    }
    count
}

fn handle_rx_frame(frame: &[u8], net: &NetInfo) {
    if frame.len() < 14 {
        return;
    }
    let ethertype = u16::from_be_bytes([frame[12], frame[13]]);
    match ethertype {
        ETHERTYPE_ARP => handle_arp(&frame[14..], net),
        ETHERTYPE_IPV4 => handle_ipv4(&frame[14..], &frame[6..12], net),
        _ => {}
    }
}

fn handle_arp(pkt: &[u8], net: &NetInfo) {
    if pkt.len() < 28 {
        return;
    }
    let htype = u16::from_be_bytes([pkt[0], pkt[1]]);
    let ptype = u16::from_be_bytes([pkt[2], pkt[3]]);
    let oper = u16::from_be_bytes([pkt[6], pkt[7]]);
    if htype != 1 || ptype != ETHERTYPE_IPV4 {
        return;
    }

    let mut sha = [0u8; 6];
    let mut spa = [0u8; 4];
    let mut tpa = [0u8; 4];
    sha.copy_from_slice(&pkt[8..14]);
    spa.copy_from_slice(&pkt[14..18]);
    tpa.copy_from_slice(&pkt[24..28]);

    arp_insert(spa, sha);

    // Respond to ARP Request targeting our IPv4 address.
    if oper == 1 && tpa == net.ip {
        let mut reply = [0u8; 42];
        reply[0..6].copy_from_slice(&sha);
        reply[6..12].copy_from_slice(&net.mac);
        reply[12..14].copy_from_slice(&ETHERTYPE_ARP.to_be_bytes());
        reply[14..16].copy_from_slice(&1u16.to_be_bytes());
        reply[16..18].copy_from_slice(&ETHERTYPE_IPV4.to_be_bytes());
        reply[18] = 6;
        reply[19] = 4;
        reply[20..22].copy_from_slice(&2u16.to_be_bytes()); // ARP Reply
        reply[22..28].copy_from_slice(&net.mac);
        reply[28..32].copy_from_slice(&net.ip);
        reply[32..38].copy_from_slice(&sha);
        reply[38..42].copy_from_slice(&spa);
        let _ = send_raw_frame(&reply);
    }
}

fn handle_ipv4(pkt: &[u8], src_mac: &[u8], net: &NetInfo) {
    if pkt.len() < 20 {
        return;
    }
    let version = pkt[0] >> 4;
    let ihl = ((pkt[0] & 0x0F) as usize) * 4;
    if version != 4 || ihl < 20 || pkt.len() < ihl {
        return;
    }
    let total_len = (u16::from_be_bytes([pkt[2], pkt[3]]) as usize).min(pkt.len());
    if total_len < ihl {
        return;
    }
    let ttl = pkt[8];
    let proto = pkt[9];
    let src_ip = [pkt[12], pkt[13], pkt[14], pkt[15]];
    let dst_ip = [pkt[16], pkt[17], pkt[18], pkt[19]];
    let payload = &pkt[ihl..total_len];

    if src_mac.len() == 6 && src_ip[0] == 10 && src_ip[1] == 0 && src_ip[2] == 2 {
        let mut mac = [0u8; 6];
        mac.copy_from_slice(src_mac);
        arp_insert(src_ip, mac);
    }

    match proto {
        IP_PROTO_ICMP => handle_icmp(src_ip, dst_ip, ttl, payload, src_mac, net),
        IP_PROTO_UDP => handle_udp(src_ip, payload),
        _ => {}
    }
}

fn handle_icmp(
    src_ip: [u8; 4],
    dst_ip: [u8; 4],
    ttl: u8,
    payload: &[u8],
    src_mac: &[u8],
    net: &NetInfo,
) {
    if payload.len() < 8 {
        return;
    }
    let icmp_type = payload[0];
    let id = u16::from_be_bytes([payload[4], payload[5]]);
    let seq = u16::from_be_bytes([payload[6], payload[7]]);

    if icmp_type == 0 {
        // Echo Reply
        let mut q = ICMP_REPLIES.lock();
        if q.len() >= 32 {
            q.pop_front();
        }
        q.push_back(IcmpReply {
            src_ip,
            id,
            seq,
            ttl,
            tick: irq::ticks(),
            payload_len: payload.len(),
        });
    } else if icmp_type == 8 && dst_ip == net.ip && src_mac.len() == 6 {
        // Incoming Echo Request -> send Echo Reply!
        let mut icmp_reply = payload.to_vec();
        icmp_reply[0] = 0; // Echo Reply
        icmp_reply[2] = 0;
        icmp_reply[3] = 0;
        let csum = internet_checksum(&icmp_reply);
        icmp_reply[2..4].copy_from_slice(&csum.to_be_bytes());
        let mut dst_mac = [0u8; 6];
        dst_mac.copy_from_slice(src_mac);
        let _ = send_ipv4_packet(dst_mac, src_ip, IP_PROTO_ICMP, &icmp_reply);
    }
}

fn handle_udp(src_ip: [u8; 4], payload: &[u8]) {
    if payload.len() < 8 {
        return;
    }
    let src_port = u16::from_be_bytes([payload[0], payload[1]]);
    let dst_port = u16::from_be_bytes([payload[2], payload[3]]);
    let udp_len = u16::from_be_bytes([payload[4], payload[5]]) as usize;
    if udp_len < 8 || udp_len > payload.len() {
        return;
    }
    let mut q = UDP_RX.lock();
    if q.len() >= 16 {
        q.pop_front();
    }
    q.push_back(UdpPacket {
        src_ip,
        src_port,
        dst_port,
        payload: payload[8..udp_len].to_vec(),
    });
}

/// Builds a 42-byte Ethernet + ARP Request frame and transmits it via real E1000 DMA TX descriptor.
pub fn send_arp_request(target_ip: [u8; 4]) -> Result<u64, &'static str> {
    let net = info().ok_or("E1000 NIC not initialized")?;

    let mut frame = [0u8; 42];
    frame[0..6].copy_from_slice(&[0xFF; 6]);
    frame[6..12].copy_from_slice(&net.mac);
    frame[12..14].copy_from_slice(&ETHERTYPE_ARP.to_be_bytes());
    frame[14..16].copy_from_slice(&1u16.to_be_bytes());
    frame[16..18].copy_from_slice(&ETHERTYPE_IPV4.to_be_bytes());
    frame[18] = 6;
    frame[19] = 4;
    frame[20..22].copy_from_slice(&1u16.to_be_bytes()); // ARP Request
    frame[22..28].copy_from_slice(&net.mac);
    frame[28..32].copy_from_slice(&net.ip);
    frame[32..38].copy_from_slice(&[0u8; 6]);
    frame[38..42].copy_from_slice(&target_ip);

    send_raw_frame(&frame)
}

fn next_hop(net: &NetInfo, dst_ip: [u8; 4]) -> [u8; 4] {
    if dst_ip[0] == net.ip[0] && dst_ip[1] == net.ip[1] && dst_ip[2] == net.ip[2] {
        dst_ip
    } else {
        net.gateway
    }
}

/// Resolves an IPv4 address to its Ethernet MAC using the ARP cache or a real ARP Request/Reply exchange.
pub fn arp_resolve(target_ip: [u8; 4]) -> Result<[u8; 6], &'static str> {
    let net = info().ok_or("E1000 NIC not initialized")?;
    let hop = next_hop(&net, target_ip);

    // If PHY auto-negotiation is still settling (<500ms after boot), wait briefly for Link UP.
    let link_wait_start = irq::ticks();
    while unsafe { (mmio_read(REG_STATUS) & 0x02) == 0 } {
        if irq::ticks().wrapping_sub(link_wait_start) >= 16 {
            break;
        }
        if interrupts::are_enabled() {
            x86_64::instructions::hlt();
        } else {
            core::hint::spin_loop();
        }
    }

    poll_rx();
    if let Some(mac) = arp_lookup(hop) {
        return Ok(mac);
    }

    for attempt in 0..2 {
        send_arp_request(hop)?;
        let start = irq::ticks();
        let max_ticks = if attempt == 0 { 18u64 } else { 25u64 };
        for iter in 0..200_000u32 {
            poll_rx();
            if let Some(mac) = arp_lookup(hop) {
                return Ok(mac);
            }
            if irq::ticks().wrapping_sub(start) >= max_ticks {
                break;
            }
            if iter % 1024 == 0 && interrupts::are_enabled() {
                x86_64::instructions::hlt();
            } else {
                core::hint::spin_loop();
            }
        }
    }

    Err("ARP resolution timeout")
}

fn send_ipv4_packet(
    dst_mac: [u8; 6],
    dst_ip: [u8; 4],
    proto: u8,
    payload: &[u8],
) -> Result<u64, &'static str> {
    let net = info().ok_or("E1000 NIC not initialized")?;
    let total_ip_len = 20 + payload.len();
    let total_frame_len = 14 + total_ip_len;
    if total_frame_len > 1514 {
        return Err("IPv4 packet exceeds Ethernet MTU");
    }

    let mut frame = Vec::with_capacity(total_frame_len);
    // Ethernet header
    frame.extend_from_slice(&dst_mac);
    frame.extend_from_slice(&net.mac);
    frame.extend_from_slice(&ETHERTYPE_IPV4.to_be_bytes());

    // IPv4 header (20 bytes)
    let id = IP_ID.fetch_add(1, Ordering::Relaxed);
    let mut ip_hdr = [0u8; 20];
    ip_hdr[0] = 0x45; // IPv4, IHL=5
    ip_hdr[1] = 0;
    ip_hdr[2..4].copy_from_slice(&(total_ip_len as u16).to_be_bytes());
    ip_hdr[4..6].copy_from_slice(&id.to_be_bytes());
    ip_hdr[6..8].copy_from_slice(&0x4000u16.to_be_bytes()); // Don't Fragment
    ip_hdr[8] = 64; // TTL
    ip_hdr[9] = proto;
    ip_hdr[12..16].copy_from_slice(&net.ip);
    ip_hdr[16..20].copy_from_slice(&dst_ip);
    let csum = internet_checksum(&ip_hdr);
    ip_hdr[10..12].copy_from_slice(&csum.to_be_bytes());

    frame.extend_from_slice(&ip_hdr);
    frame.extend_from_slice(payload);

    send_raw_frame(&frame)
}

/// Sends a real ICMP Echo Request over IPv4/E1000 DMA and awaits the matching Echo Reply.
pub fn icmp_ping(target_ip: [u8; 4], seq: u16) -> Result<PingResult, &'static str> {
    let dst_mac = arp_resolve(target_ip)?;

    let icmp_id: u16 = 0x4F58; // "OX"
    let mut icmp = [0u8; 40]; // 8-byte header + 32-byte payload
    icmp[0] = 8; // Echo Request
    icmp[1] = 0;
    icmp[4..6].copy_from_slice(&icmp_id.to_be_bytes());
    icmp[6..8].copy_from_slice(&seq.to_be_bytes());
    let tag = b"ONYX-KERNEL-V2-ICMP-ECHO-PAYLOAD";
    icmp[8..40].copy_from_slice(tag);
    let csum = internet_checksum(&icmp);
    icmp[2..4].copy_from_slice(&csum.to_be_bytes());

    // Clear stale replies matching this seq
    {
        let mut q = ICMP_REPLIES.lock();
        q.retain(|r| !(r.id == icmp_id && r.seq == seq));
    }

    let start_tick = irq::ticks();
    send_ipv4_packet(dst_mac, target_ip, IP_PROTO_ICMP, &icmp)?;

    let timeout_ticks = 36u64;
    for iter in 0..300_000u32 {
        poll_rx();
        {
            let mut q = ICMP_REPLIES.lock();
            if let Some(pos) = q
                .iter()
                .position(|r| r.id == icmp_id && r.seq == seq)
            {
                let rep = q.remove(pos).unwrap();
                return Ok(PingResult {
                    from: rep.src_ip,
                    seq: rep.seq,
                    ttl: rep.ttl,
                    rtt_ticks: rep.tick.saturating_sub(start_tick),
                    bytes: rep.payload_len,
                });
            }
        }
        if irq::ticks().wrapping_sub(start_tick) >= timeout_ticks {
            break;
        }
        if iter % 1024 == 0 && interrupts::are_enabled() {
            x86_64::instructions::hlt();
        } else {
            core::hint::spin_loop();
        }
    }

    Err("ICMP echo reply timeout")
}

/// Sends a real UDP datagram over IPv4/E1000 DMA.
pub fn send_udp(
    dst_ip: [u8; 4],
    src_port: u16,
    dst_port: u16,
    data: &[u8],
) -> Result<u64, &'static str> {
    let dst_mac = arp_resolve(dst_ip)?;
    let udp_len = (8 + data.len()) as u16;
    let mut udp = Vec::with_capacity(udp_len as usize);
    udp.extend_from_slice(&src_port.to_be_bytes());
    udp.extend_from_slice(&dst_port.to_be_bytes());
    udp.extend_from_slice(&udp_len.to_be_bytes());
    udp.extend_from_slice(&0u16.to_be_bytes()); // UDP checksum optional in IPv4
    udp.extend_from_slice(data);
    send_ipv4_packet(dst_mac, dst_ip, IP_PROTO_UDP, &udp)
}

/// Performs a live RFC 1035 DNS A-record lookup via UDP to QEMU's SLIRP DNS server (10.0.2.3:53).
pub fn dns_lookup(hostname: &str) -> Result<[u8; 4], &'static str> {
    let net = info().ok_or("E1000 NIC not initialized")?;
    let trimmed = hostname.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed.len() > 200 {
        return Err("invalid hostname");
    }

    let tx_id: u16 = 0x5100u16.wrapping_add(IP_ID.fetch_add(1, Ordering::Relaxed) & 0x00FF);
    let src_port: u16 = 49152u16.wrapping_add(tx_id & 0x0FFF);

    // Build RFC 1035 DNS query
    let mut query = Vec::with_capacity(64);
    query.extend_from_slice(&tx_id.to_be_bytes());
    query.extend_from_slice(&0x0100u16.to_be_bytes()); // Standard query, RD=1
    query.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
    query.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT=0
    query.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT=0
    query.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT=0

    for label in trimmed.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err("invalid DNS label");
        }
        query.push(label.len() as u8);
        query.extend_from_slice(label.as_bytes());
    }
    query.push(0); // Root terminator
    query.extend_from_slice(&1u16.to_be_bytes()); // QTYPE = A
    query.extend_from_slice(&1u16.to_be_bytes()); // QCLASS = IN

    {
        let mut q = UDP_RX.lock();
        q.retain(|p| p.dst_port != src_port);
    }

    let start_tick = irq::ticks();
    send_udp(net.dns, src_port, 53, &query)?;

    let timeout_ticks = 54u64; // ~3s
    for iter in 0..400_000u32 {
        poll_rx();
        let maybe_resp = {
            let mut q = UDP_RX.lock();
            q.iter()
                .position(|p| p.dst_port == src_port)
                .and_then(|pos| q.remove(pos))
        };
        if let Some(pkt) = maybe_resp {
            if let Some(ip) = parse_dns_a_response(&pkt.payload, tx_id) {
                return Ok(ip);
            }
            return Err("DNS response had no A record");
        }
        if irq::ticks().wrapping_sub(start_tick) >= timeout_ticks {
            break;
        }
        if iter % 1024 == 0 && interrupts::are_enabled() {
            x86_64::instructions::hlt();
        } else {
            core::hint::spin_loop();
        }
    }

    Err("DNS query timeout")
}

fn skip_dns_name(buf: &[u8], mut off: usize) -> Option<usize> {
    let mut jumps = 0usize;
    while off < buf.len() && jumps < 32 {
        let len = buf[off];
        if len == 0 {
            return Some(off + 1);
        }
        if (len & 0xC0) == 0xC0 {
            return if off + 2 <= buf.len() {
                Some(off + 2)
            } else {
                None
            };
        }
        off = off.checked_add(1 + len as usize)?;
        jumps += 1;
    }
    None
}

fn parse_dns_a_response(buf: &[u8], expected_id: u16) -> Option<[u8; 4]> {
    if buf.len() < 12 {
        return None;
    }
    let id = u16::from_be_bytes([buf[0], buf[1]]);
    if id != expected_id {
        return None;
    }
    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    let mut off = 12usize;

    for _ in 0..qdcount {
        off = skip_dns_name(buf, off)?;
        off = off.checked_add(4)?; // QTYPE + QCLASS
        if off > buf.len() {
            return None;
        }
    }

    for _ in 0..ancount {
        off = skip_dns_name(buf, off)?;
        if off + 10 > buf.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([buf[off], buf[off + 1]]);
        let rclass = u16::from_be_bytes([buf[off + 2], buf[off + 3]]);
        let rdlen = u16::from_be_bytes([buf[off + 8], buf[off + 9]]) as usize;
        off += 10;
        if off + rdlen > buf.len() {
            return None;
        }
        if rtype == 1 && rclass == 1 && rdlen == 4 {
            return Some([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]);
        }
        off += rdlen;
    }
    None
}
