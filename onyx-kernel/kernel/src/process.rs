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
    pub ppid: u32,
    pub name: String,
    pub state: ProcessState,
    pub priority: u8, // 0 = High, 1 = Normal, 2 = Low
    #[allow(dead_code)]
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
        table.add("idle", 0, ProcessState::Sleeping, 2, 0);
        table.add("kernel-init", 0, ProcessState::Running, 0, 0);
        table.add("onyx-shell", 1, ProcessState::Running, 1, 0);
        table
    }

    fn add(&mut self, name: &str, ppid: u32, state: ProcessState, priority: u8, created_tick: u64) -> u32 {
        let pid = self.next_pid;
        self.next_pid += 1;
        self.entries.push(ProcessEntry {
            pid,
            ppid,
            name: String::from(name),
            state,
            priority: priority.min(2),
            created_tick,
            cpu_ticks: 0,
        });
        pid
    }

    pub fn spawn(&mut self, name: &str, tick: u64) -> u32 {
        self.add(name, 2, ProcessState::Ready, 1, tick)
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

    pub fn renice(&mut self, pid: u32, priority: u8) -> Result<(), &'static str> {
        if priority > 2 {
            return Err("priority must be 0 (high), 1 (normal), or 2 (low)");
        }
        let entry = self
            .entries
            .iter_mut()
            .find(|p| p.pid == pid)
            .ok_or("process not found")?;
        entry.priority = priority;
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

pub fn renice(pid: u32, priority: u8) -> Result<(), &'static str> {
    PROCESS_TABLE.lock().renice(pid, priority)
}

pub fn on_timer_tick() {
    if let Some(mut table) = PROCESS_TABLE.try_lock() {
        table.on_tick();
    }
}
