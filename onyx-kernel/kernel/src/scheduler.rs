use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::arch::global_asm;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use spin::Mutex;
use x86_64::instructions::interrupts;

const THREAD_STACK_SIZE: usize = 16 * 1024; // 16 KiB per kernel thread

#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub struct CpuContext {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub rbp: u64,
    pub rbx: u64,
    pub rsp: u64,
}

global_asm!(
    ".global onyx_switch_context",
    "onyx_switch_context:",
    "    mov [rdi + 0],  r15",
    "    mov [rdi + 8],  r14",
    "    mov [rdi + 16], r13",
    "    mov [rdi + 24], r12",
    "    mov [rdi + 32], rbp",
    "    mov [rdi + 40], rbx",
    "    mov [rdi + 48], rsp",
    "    mov r15, [rsi + 0]",
    "    mov r14, [rsi + 8]",
    "    mov r13, [rsi + 16]",
    "    mov r12, [rsi + 24]",
    "    mov rbp, [rsi + 32]",
    "    mov rbx, [rsi + 40]",
    "    mov rsp, [rsi + 48]",
    "    ret",
    ".global onyx_thread_trampoline",
    "onyx_thread_trampoline:",
    "    sti",
    "    mov rdi, r12",
    "    mov rsi, r13",
    "    call onyx_thread_entry",
    "2:",
    "    hlt",
    "    jmp 2b",
);

extern "C" {
    fn onyx_switch_context(old: *mut CpuContext, new: *const CpuContext);
    fn onyx_thread_trampoline();
}

#[no_mangle]
extern "C" fn onyx_thread_entry(entry_addr: u64, arg: u64) -> ! {
    let f: fn(u64) = unsafe { core::mem::transmute(entry_addr as usize) };
    f(arg);
    mark_current_finished();
    loop {
        yield_now();
        x86_64::instructions::hlt();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadState {
    Running,
    Ready,
    Finished,
}

impl ThreadState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ThreadState::Running => "RUNNING",
            ThreadState::Ready => "READY",
            ThreadState::Finished => "DONE",
        }
    }
}

struct KernelThread {
    tid: u32,
    name: String,
    state: ThreadState,
    priority: u8,
    ticks: u64,
    switches: u64,
    ctx: Box<CpuContext>,
    _stack: Option<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct ThreadSnapshot {
    pub tid: u32,
    pub name: String,
    pub state: ThreadState,
    pub priority: u8,
    pub ticks: u64,
    pub switches: u64,
    pub rsp: u64,
}

struct Scheduler {
    threads: Vec<KernelThread>,
    current: usize,
    next_tid: u32,
}

impl Scheduler {
    fn new() -> Self {
        let mut s = Self {
            threads: Vec::new(),
            current: 0,
            next_tid: 1,
        };
        // TID 0 represents the main boot/shell kernel thread (runs on bootloader stack).
        s.threads.push(KernelThread {
            tid: 0,
            name: String::from("kernel-main"),
            state: ThreadState::Running,
            priority: 0,
            ticks: 0,
            switches: 0,
            ctx: Box::new(CpuContext::default()),
            _stack: None,
        });
        s
    }

    fn spawn(&mut self, name: &str, entry: fn(u64), arg: u64, priority: u8) -> u32 {
        let tid = self.next_tid;
        self.next_tid += 1;

        let mut stack = vec![0u8; THREAD_STACK_SIZE];
        let stack_base = stack.as_mut_ptr() as u64;
        // Ensure 16-byte alignment at stack top, then reserve 8 bytes for trampoline return addr.
        let aligned_top = (stack_base + THREAD_STACK_SIZE as u64) & !0xFu64;
        let init_rsp = aligned_top - 8;

        unsafe {
            *(init_rsp as *mut u64) = onyx_thread_trampoline as *const () as u64;
        }

        let mut ctx = Box::new(CpuContext::default());
        ctx.r12 = entry as usize as u64;
        ctx.r13 = arg;
        ctx.rsp = init_rsp;

        self.threads.push(KernelThread {
            tid,
            name: String::from(name),
            state: ThreadState::Ready,
            priority: priority.min(2),
            ticks: 0,
            switches: 0,
            ctx,
            _stack: Some(stack),
        });
        tid
    }

    fn pick_next(&self) -> Option<usize> {
        let n = self.threads.len();
        if n <= 1 {
            return None;
        }
        // Round-robin scanning from current + 1, preferring higher priority among ready threads
        // while still guaranteeing forward progress.
        let mut best: Option<(usize, u8)> = None;
        for step in 1..=n {
            let idx = (self.current + step) % n;
            if idx == self.current {
                continue;
            }
            let t = &self.threads[idx];
            if t.state == ThreadState::Ready {
                match best {
                    None => best = Some((idx, t.priority)),
                    Some((_, best_prio)) if t.priority < best_prio => {
                        best = Some((idx, t.priority));
                    }
                    _ => {}
                }
            }
        }
        best.map(|(idx, _)| idx)
    }

    fn reap_finished(&mut self) {
        if self.current != 0 {
            return;
        }
        self.threads
            .retain(|t| t.tid == 0 || t.state != ThreadState::Finished);
    }
}

static SCHEDULER: Mutex<Option<Scheduler>> = Mutex::new(None);
static CONTEXT_SWITCHES: AtomicU64 = AtomicU64::new(0);
static NEED_RESCHED: AtomicBool = AtomicBool::new(false);
static QUANTUM_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn init() {
    interrupts::without_interrupts(|| {
        *SCHEDULER.lock() = Some(Scheduler::new());
    });
    CONTEXT_SWITCHES.store(0, Ordering::Relaxed);
    NEED_RESCHED.store(false, Ordering::Relaxed);
}

pub fn context_switches() -> u64 {
    CONTEXT_SWITCHES.load(Ordering::Relaxed)
}

pub fn on_timer_tick() {
    if let Some(mut guard) = SCHEDULER.try_lock() {
        if let Some(sched) = guard.as_mut() {
            if let Some(cur) = sched.threads.get_mut(sched.current) {
                cur.ticks = cur.ticks.saturating_add(1);
            }
        }
    }
    let q = QUANTUM_COUNTER.fetch_add(1, Ordering::Relaxed) + 1;
    if q % 2 == 0 {
        NEED_RESCHED.store(true, Ordering::Release);
    }
}

pub fn spawn_thread(name: &str, entry: fn(u64), arg: u64, priority: u8) -> u32 {
    interrupts::without_interrupts(|| {
        let mut guard = SCHEDULER.lock();
        let sched = guard.get_or_insert_with(Scheduler::new);
        sched.spawn(name, entry, arg, priority)
    })
}

fn mark_current_finished() {
    interrupts::without_interrupts(|| {
        if let Some(sched) = SCHEDULER.lock().as_mut() {
            let cur = sched.current;
            if cur != 0 {
                sched.threads[cur].state = ThreadState::Finished;
            }
        }
    });
}

/// Performs a real x86_64 register + stack context switch to the next Ready kernel thread.
pub fn yield_now() {
    let was_enabled = interrupts::are_enabled();
    interrupts::disable();
    NEED_RESCHED.store(false, Ordering::Relaxed);

    let pair: Option<(*mut CpuContext, *const CpuContext)> = {
        let mut guard = SCHEDULER.lock();
        if let Some(sched) = guard.as_mut() {
            if let Some(next_idx) = sched.pick_next() {
                let old_idx = sched.current;
                if sched.threads[old_idx].state == ThreadState::Running {
                    sched.threads[old_idx].state = ThreadState::Ready;
                }
                sched.threads[next_idx].state = ThreadState::Running;
                sched.threads[next_idx].switches =
                    sched.threads[next_idx].switches.saturating_add(1);
                sched.current = next_idx;

                let old_ptr: *mut CpuContext = &mut *sched.threads[old_idx].ctx;
                let new_ptr: *const CpuContext = &*sched.threads[next_idx].ctx;
                CONTEXT_SWITCHES.fetch_add(1, Ordering::Relaxed);
                Some((old_ptr, new_ptr))
            } else {
                None
            }
        } else {
            None
        }
    };

    if let Some((old_ptr, new_ptr)) = pair {
        unsafe {
            onyx_switch_context(old_ptr, new_ptr);
        }
    }

    if was_enabled {
        interrupts::enable();
    }
}

#[allow(dead_code)]
pub fn maybe_preempt() {
    if NEED_RESCHED.swap(false, Ordering::AcqRel) {
        yield_now();
    }
}

pub fn snapshot() -> Vec<ThreadSnapshot> {
    interrupts::without_interrupts(|| {
        let guard = SCHEDULER.lock();
        match guard.as_ref() {
            Some(sched) => sched
                .threads
                .iter()
                .map(|t| ThreadSnapshot {
                    tid: t.tid,
                    name: t.name.clone(),
                    state: t.state,
                    priority: t.priority,
                    ticks: t.ticks,
                    switches: t.switches,
                    rsp: t.ctx.rsp,
                })
                .collect(),
            None => Vec::new(),
        }
    })
}

pub fn reap_finished() {
    interrupts::without_interrupts(|| {
        if let Some(sched) = SCHEDULER.lock().as_mut() {
            sched.reap_finished();
        }
    });
}

// --- Real multi-thread preemptive/cooperative benchmark ---
static BENCH_SUM: AtomicU64 = AtomicU64::new(0);
static BENCH_DONE: AtomicUsize = AtomicUsize::new(0);
static BENCH_INTERLEAVE: AtomicUsize = AtomicUsize::new(0);
static BENCH_LAST_WORKER: AtomicU64 = AtomicU64::new(0);

fn bench_worker(worker_id: u64) {
    for step in 1..=10u64 {
        let prev = BENCH_LAST_WORKER.swap(worker_id, Ordering::AcqRel);
        if prev != 0 && prev != worker_id {
            BENCH_INTERLEAVE.fetch_add(1, Ordering::Relaxed);
        }
        BENCH_SUM.fetch_add(worker_id * step, Ordering::Relaxed);
        yield_now();
    }
    BENCH_DONE.fetch_add(1, Ordering::Release);
}

#[derive(Clone, Copy, Debug)]
pub struct SchedBenchResult {
    pub workers: usize,
    pub switches_delta: u64,
    pub interleavings: usize,
    pub checksum: u64,
    pub expected_checksum: u64,
}

/// Spawns 3 real kernel threads on independent 16 KiB stacks, interleaves execution via
/// `onyx_switch_context`, and reaps them cleanly once all complete.
pub fn run_benchmark() -> SchedBenchResult {
    BENCH_SUM.store(0, Ordering::SeqCst);
    BENCH_DONE.store(0, Ordering::SeqCst);
    BENCH_INTERLEAVE.store(0, Ordering::SeqCst);
    BENCH_LAST_WORKER.store(0, Ordering::SeqCst);

    let before_switches = context_switches();
    let _t1 = spawn_thread("sched-w1", bench_worker, 1, 0);
    let _t2 = spawn_thread("sched-w2", bench_worker, 2, 0);
    let _t3 = spawn_thread("sched-w3", bench_worker, 3, 0);

    // Yield from main thread until all 3 worker threads finish their 10 iterations each.
    let mut guard_iters = 0usize;
    while BENCH_DONE.load(Ordering::Acquire) < 3 && guard_iters < 1000 {
        yield_now();
        guard_iters += 1;
    }

    reap_finished();

    let after_switches = context_switches();
    // Expected: (1 + 2 + 3) * (1+2+...+10) = 6 * 55 = 330
    SchedBenchResult {
        workers: 3,
        switches_delta: after_switches.saturating_sub(before_switches),
        interleavings: BENCH_INTERLEAVE.load(Ordering::Relaxed),
        checksum: BENCH_SUM.load(Ordering::Acquire),
        expected_checksum: 330,
    }
}
