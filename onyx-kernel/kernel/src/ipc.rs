use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::vec::Vec;
use conquer_once::spin::Lazy;
use spin::Mutex;

static PIPES: Lazy<Mutex<BTreeMap<String, VecDeque<String>>>> =
    Lazy::new(|| Mutex::new(BTreeMap::new()));

pub fn init() {
    let _ = &*PIPES;
}

pub fn create(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("pipe name required");
    }
    let mut pipes = PIPES.lock();
    if pipes.contains_key(name) {
        return Err("pipe already exists");
    }
    pipes.insert(String::from(name), VecDeque::new());
    Ok(())
}

pub fn send(name: &str, msg: &str) -> Result<(), &'static str> {
    let mut pipes = PIPES.lock();
    let queue = pipes.get_mut(name).ok_or("pipe not found")?;
    if queue.len() >= 64 {
        return Err("pipe buffer full");
    }
    queue.push_back(String::from(msg));
    Ok(())
}

pub fn recv(name: &str) -> Result<Option<String>, &'static str> {
    let mut pipes = PIPES.lock();
    let queue = pipes.get_mut(name).ok_or("pipe not found")?;
    Ok(queue.pop_front())
}

pub fn list() -> Vec<(String, usize)> {
    let pipes = PIPES.lock();
    pipes
        .iter()
        .map(|(k, v)| (k.clone(), v.len()))
        .collect()
}
