use alloc::string::String;
use alloc::vec::Vec;
use conquer_once::spin::Lazy;
use spin::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessState {
    Running,
    Ready,
    Sleeping,
    Terminated,
}

impl ProcessState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProcessState::Running => "RUNNING",
            ProcessState::Ready => "READY",
            ProcessState::Sleeping => "SLEEP",
            ProcessState::Terminated => "TERM",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProcessEntry {
    pub pid: u32,
    pub name: String,
    pub state: ProcessState,
    pub created_tick: u64,
    pub cpu_ticks: u64,
}

pub struct ProcessTable {
    next_pid: u32,
    entries: Vec<ProcessEntry>,
}

impl ProcessTable {
    fn new() -> Self {
        let mut table = Self {
            next_pid: 0,
            entries: Vec::new(),
        };
        table.add("idle", ProcessState::Sleeping, 0);
        table.add("kernel-init", ProcessState::Running, 0);
        table.add("onyx-shell", ProcessState::Running, 0);
        table
    }

    fn add(&mut self, name: &str, state: ProcessState, created_tick: u64) -> u32 {
        let pid = self.next_pid;
        self.next_pid += 1;
        self.entries.push(ProcessEntry {
            pid,
            name: String::from(name),
            state,
            created_tick,
            cpu_ticks: 0,
        });
        pid
    }

    pub fn spawn(&mut self, name: &str, tick: u64) -> u32 {
        self.add(name, ProcessState::Ready, tick)
    }

    pub fn kill(&mut self, pid: u32) -> Result<(), &'static str> {
        if pid <= 2 {
            return Err("cannot kill protected kernel process (PID 0-2)");
        }
        let entry = self
            .entries
            .iter_mut()
            .find(|p| p.pid == pid)
            .ok_or("process not found")?;
        if entry.state == ProcessState::Terminated {
            return Err("process already terminated");
        }
        entry.state = ProcessState::Terminated;
        Ok(())
    }

    pub fn on_tick(&mut self) {
        for entry in &mut self.entries {
            if entry.state == ProcessState::Running || entry.state == ProcessState::Ready {
                entry.cpu_ticks = entry.cpu_ticks.saturating_add(1);
            }
        }
    }

    pub fn list(&self) -> Vec<ProcessEntry> {
        self.entries.clone()
    }
}

pub static PROCESS_TABLE: Lazy<Mutex<ProcessTable>> = Lazy::new(|| Mutex::new(ProcessTable::new()));

pub fn init() {
    let _ = &*PROCESS_TABLE;
}

pub fn list_processes() -> Vec<ProcessEntry> {
    PROCESS_TABLE.lock().list()
}

pub fn spawn_process(name: &str) -> u32 {
    let tick = crate::interrupts::ticks();
    PROCESS_TABLE.lock().spawn(name, tick)
}

pub fn kill_process(pid: u32) -> Result<(), &'static str> {
    PROCESS_TABLE.lock().kill(pid)
}

/// Called from timer interrupt handler. Uses `try_lock()` to avoid deadlocks if
/// interrupted code currently holds the process table lock.
pub fn on_timer_tick() {
    if let Some(mut table) = PROCESS_TABLE.try_lock() {
        table.on_tick();
    }
}
