use bootloader_api::info::{MemoryRegionKind, MemoryRegions};
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use spin::Mutex;
use x86_64::registers::control::Cr3;
use x86_64::structures::paging::mapper::MapToError;
use x86_64::structures::paging::{
    FrameAllocator, Mapper, OffsetPageTable, Page, PageTable, PageTableFlags, PhysFrame, Size4KiB,
    Translate,
};
use x86_64::{PhysAddr, VirtAddr};

static TOTAL_USABLE_BYTES: AtomicU64 = AtomicU64::new(0);
static TOTAL_FRAMES: AtomicUsize = AtomicUsize::new(0);
static ALLOCATED_FRAMES: AtomicUsize = AtomicUsize::new(0);

pub struct MemoryManager {
    pub mapper: OffsetPageTable<'static>,
    pub frame_allocator: BootInfoFrameAllocator,
}

static MEMORY_MANAGER: Mutex<Option<MemoryManager>> = Mutex::new(None);

#[derive(Clone, Copy, Debug)]
pub struct MemoryStats {
    pub total_usable_bytes: u64,
    pub total_frames: usize,
    pub allocated_frames: usize,
}

pub fn stats() -> MemoryStats {
    MemoryStats {
        total_usable_bytes: TOTAL_USABLE_BYTES.load(Ordering::Relaxed),
        total_frames: TOTAL_FRAMES.load(Ordering::Relaxed),
        allocated_frames: ALLOCATED_FRAMES.load(Ordering::Relaxed),
    }
}

pub fn store_manager(mapper: OffsetPageTable<'static>, frame_allocator: BootInfoFrameAllocator) {
    *MEMORY_MANAGER.lock() = Some(MemoryManager {
        mapper,
        frame_allocator,
    });
}

/// Maps `page_count` contiguous 4 KiB pages starting at `start_virt` as `PRESENT | WRITABLE | USER_ACCESSIBLE`.
pub fn map_user_pages(start_virt: u64, page_count: u64) -> Result<(), MapToError<Size4KiB>> {
    let mut guard = MEMORY_MANAGER.lock();
    let mgr = guard
        .as_mut()
        .expect("MemoryManager not initialized before map_user_pages");

    let flags =
        PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::USER_ACCESSIBLE;

    for i in 0..page_count {
        let addr = VirtAddr::new(start_virt + i * 4096);
        let page: Page<Size4KiB> = Page::containing_address(addr);
        let frame = mgr
            .frame_allocator
            .allocate_frame()
            .ok_or(MapToError::FrameAllocationFailed)?;
        unsafe {
            mgr.mapper
                .map_to(page, frame, flags, &mut mgr.frame_allocator)?
                .flush();
            core::ptr::write_bytes(addr.as_mut_ptr::<u8>(), 0, 4096);
        }
    }
    Ok(())
}

/// Maps `page_count` contiguous 4 KiB physical MMIO frames to `virt_start` with `PRESENT | WRITABLE | NO_CACHE`.
pub fn map_mmio_pages(
    phys_start: u64,
    virt_start: u64,
    page_count: u64,
) -> Result<(), MapToError<Size4KiB>> {
    let mut guard = MEMORY_MANAGER.lock();
    let mgr = guard
        .as_mut()
        .expect("MemoryManager not initialized before map_mmio_pages");

    let flags = PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::NO_CACHE;

    for i in 0..page_count {
        let phys = PhysAddr::new((phys_start & !0xFFF) + i * 4096);
        let virt = VirtAddr::new((virt_start & !0xFFF) + i * 4096);
        let frame = PhysFrame::containing_address(phys);
        let page = Page::containing_address(virt);
        unsafe {
            mgr.mapper
                .map_to(page, frame, flags, &mut mgr.frame_allocator)?
                .flush();
        }
    }
    Ok(())
}

/// Translates a virtual address to its backing physical address via the active CR3 page table.
pub fn translate_addr(virt: u64) -> Option<u64> {
    let guard = MEMORY_MANAGER.lock();
    let mgr = guard.as_ref()?;
    mgr.mapper
        .translate_addr(VirtAddr::new(virt))
        .map(|p| p.as_u64())
}

/// Initialize a new `OffsetPageTable` using the active level-4 page table in CR3.
///
/// # Safety
/// The caller must guarantee that the complete physical memory is mapped to virtual
/// memory at the passed `physical_memory_offset`.
pub unsafe fn init(physical_memory_offset: VirtAddr) -> OffsetPageTable<'static> {
    let level_4_table = active_level_4_table(physical_memory_offset);
    OffsetPageTable::new(level_4_table, physical_memory_offset)
}

unsafe fn active_level_4_table(physical_memory_offset: VirtAddr) -> &'static mut PageTable {
    let (level_4_table_frame, _) = Cr3::read();
    let phys = level_4_table_frame.start_address();
    let virt = physical_memory_offset + phys.as_u64();
    let page_table_ptr: *mut PageTable = virt.as_mut_ptr();
    &mut *page_table_ptr
}

/// A `FrameAllocator` that yields usable 4 KiB physical frames from the bootloader memory map.
pub struct BootInfoFrameAllocator {
    memory_regions: &'static MemoryRegions,
    next: usize,
}

impl BootInfoFrameAllocator {
    /// # Safety
    /// The caller must guarantee that the passed memory regions are valid and that
    /// all `Usable` regions are genuinely unused.
    pub unsafe fn init(memory_regions: &'static MemoryRegions) -> Self {
        let mut usable_bytes: u64 = 0;
        let mut frame_count: usize = 0;
        for region in memory_regions.iter() {
            if region.kind == MemoryRegionKind::Usable {
                let start = (region.start.saturating_add(4095)) & !4095;
                let end = region.end & !4095;
                if end > start {
                    let len = end - start;
                    usable_bytes = usable_bytes.saturating_add(len);
                    frame_count = frame_count.saturating_add((len / 4096) as usize);
                }
            }
        }
        TOTAL_USABLE_BYTES.store(usable_bytes, Ordering::Relaxed);
        TOTAL_FRAMES.store(frame_count, Ordering::Relaxed);
        ALLOCATED_FRAMES.store(0, Ordering::Relaxed);

        Self {
            memory_regions,
            next: 0,
        }
    }

    fn usable_frames(&self) -> impl Iterator<Item = PhysFrame> + '_ {
        self.memory_regions
            .iter()
            .filter(|r| r.kind == MemoryRegionKind::Usable)
            .filter_map(|r| {
                let start = (r.start.saturating_add(4095)) & !4095;
                let end = r.end & !4095;
                if end > start { Some(start..end) } else { None }
            })
            .flat_map(|r| r.step_by(4096))
            .map(|addr| PhysFrame::containing_address(PhysAddr::new(addr)))
    }
}

unsafe impl FrameAllocator<Size4KiB> for BootInfoFrameAllocator {
    fn allocate_frame(&mut self) -> Option<PhysFrame<Size4KiB>> {
        let frame = self.usable_frames().nth(self.next);
        if frame.is_some() {
            self.next += 1;
            ALLOCATED_FRAMES.fetch_add(1, Ordering::Relaxed);
        }
        frame
    }
}
