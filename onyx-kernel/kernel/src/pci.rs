use alloc::vec::Vec;
use x86_64::instructions::port::Port;

const CONFIG_ADDRESS: u16 = 0xCF8;
const CONFIG_DATA: u16 = 0xCFC;

#[derive(Clone, Copy, Debug)]
pub struct PciDevice {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
    pub vendor_id: u16,
    pub device_id: u16,
    pub class_code: u8,
    pub subclass: u8,
    #[allow(dead_code)]
    pub prog_if: u8,
    pub header_type: u8,
}

impl PciDevice {
    pub fn class_name(&self) -> &'static str {
        match self.class_code {
            0x00 => "Unclassified",
            0x01 => "Mass Storage",
            0x02 => "Network",
            0x03 => "Display",
            0x04 => "Multimedia",
            0x05 => "Memory",
            0x06 => "Bridge",
            0x07 => "Communication",
            0x08 => "System Peripheral",
            0x09 => "Input Device",
            0x0B => "Processor",
            0x0C => "Serial Bus",
            0x0D => "Wireless",
            _ => "Other",
        }
    }

    pub fn vendor_name(&self) -> &'static str {
        match self.vendor_id {
            0x8086 => "Intel",
            0x1234 => "QEMU/Bochs",
            0x1AF4 => "Red Hat/VirtIO",
            0x1B36 => "Red Hat (QEMU)",
            0x1022 => "AMD",
            0x10EC => "Realtek",
            0x15AD => "VMware",
            0x80EE => "VirtualBox",
            _ => "Unknown",
        }
    }
}

pub fn config_read_u32(bus: u8, device: u8, function: u8, offset: u8) -> u32 {
    let address: u32 = ((bus as u32) << 16)
        | ((device as u32) << 11)
        | ((function as u32) << 8)
        | ((offset as u32) & 0xFC)
        | 0x8000_0000;

    unsafe {
        let mut addr_port = Port::<u32>::new(CONFIG_ADDRESS);
        let mut data_port = Port::<u32>::new(CONFIG_DATA);
        addr_port.write(address);
        data_port.read()
    }
}

pub fn config_write_u32(bus: u8, device: u8, function: u8, offset: u8, value: u32) {
    let address: u32 = ((bus as u32) << 16)
        | ((device as u32) << 11)
        | ((function as u32) << 8)
        | ((offset as u32) & 0xFC)
        | 0x8000_0000;

    unsafe {
        let mut addr_port = Port::<u32>::new(CONFIG_ADDRESS);
        let mut data_port = Port::<u32>::new(CONFIG_DATA);
        addr_port.write(address);
        data_port.write(value);
    }
}

fn read_device(bus: u8, device: u8, function: u8) -> Option<PciDevice> {
    let id_reg = config_read_u32(bus, device, function, 0x00);
    let vendor_id = (id_reg & 0xFFFF) as u16;
    if vendor_id == 0xFFFF {
        return None;
    }
    let device_id = ((id_reg >> 16) & 0xFFFF) as u16;

    let class_reg = config_read_u32(bus, device, function, 0x08);
    let prog_if = ((class_reg >> 8) & 0xFF) as u8;
    let subclass = ((class_reg >> 16) & 0xFF) as u8;
    let class_code = ((class_reg >> 24) & 0xFF) as u8;

    let hdr_reg = config_read_u32(bus, device, function, 0x0C);
    let header_type = ((hdr_reg >> 16) & 0xFF) as u8;

    Some(PciDevice {
        bus,
        device,
        function,
        vendor_id,
        device_id,
        class_code,
        subclass,
        prog_if,
        header_type,
    })
}

/// Enumerates PCI configuration space across buses 0..8, devices 0..32, functions 0..8.
pub fn scan() -> Vec<PciDevice> {
    let mut devices = Vec::new();
    for bus in 0..8u8 {
        for device in 0..32u8 {
            if let Some(dev0) = read_device(bus, device, 0) {
                let is_multifunction = (dev0.header_type & 0x80) != 0;
                devices.push(dev0);
                if is_multifunction {
                    for func in 1..8u8 {
                        if let Some(dev_fn) = read_device(bus, device, func) {
                            devices.push(dev_fn);
                        }
                    }
                }
            }
        }
    }
    devices
}

pub fn find_device(vendor_id: u16, device_id: u16) -> Option<PciDevice> {
    scan()
        .into_iter()
        .find(|d| d.vendor_id == vendor_id && d.device_id == device_id)
}

pub fn device_count() -> usize {
    scan().len()
}
