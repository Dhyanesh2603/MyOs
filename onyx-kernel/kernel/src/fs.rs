use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use conquer_once::spin::Lazy;
use spin::Mutex;

#[derive(Clone, Debug)]
pub enum FsNode {
    File(String),
    Dir(BTreeMap<String, FsNode>),
}

impl FsNode {
    pub fn is_dir(&self) -> bool {
        matches!(self, FsNode::Dir(_))
    }

    pub fn size(&self) -> usize {
        match self {
            FsNode::File(content) => content.len(),
            FsNode::Dir(entries) => entries.len(),
        }
    }
}

pub struct RamFs {
    root: FsNode,
    cwd: Vec<String>,
}

impl RamFs {
    fn new() -> Self {
        let mut fs = Self {
            root: FsNode::Dir(BTreeMap::new()),
            cwd: alloc::vec![String::from("home")],
        };

        let _ = fs.mkdir_abs("/etc");
        let _ = fs.mkdir_abs("/home");
        let _ = fs.mkdir_abs("/bin");
        let _ = fs.mkdir_abs("/tmp");

        let _ = fs.write_abs(
            "/etc/os-release",
            "NAME=\"Onyx Kernel\"\nVERSION=\"0.2.0\"\nARCH=\"x86_64\"\nMODE=\"Ring-0 #![no_std] Rust\"\n",
        );
        let _ = fs.write_abs(
            "/etc/motd",
            "Welcome to Onyx Kernel v0.2.0 (bare-metal x86_64).\nType 'help' for built-in commands or 'ktest' to run self-tests.\n",
        );
        let _ = fs.write_abs(
            "/home/readme.txt",
            "Onyx Kernel RamFS\n-----------------\nThis is a real in-memory hierarchical VFS backed by the\n2 MiB kernel heap allocator (linked_list_allocator).\n\nTry:\n  neofetch\n  ktest\n  lspci\n  syscall\n  ls /\n  cat /etc/os-release\n  write /tmp/hello.txt Hello from Ring 0!\n  hexdump /tmp/hello.txt\n",
        );

        fs
    }

    pub fn pwd(&self) -> String {
        if self.cwd.is_empty() {
            String::from("/")
        } else {
            let mut out = String::new();
            for part in &self.cwd {
                out.push('/');
                out.push_str(part);
            }
            out
        }
    }

    fn resolve_parts(&self, path: &str) -> Vec<String> {
        let mut parts = if path.starts_with('/') {
            Vec::new()
        } else {
            self.cwd.clone()
        };

        for segment in path.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                other => parts.push(other.to_string()),
            }
        }
        parts
    }

    fn get_node(&self, parts: &[String]) -> Option<&FsNode> {
        let mut current = &self.root;
        for part in parts {
            match current {
                FsNode::Dir(map) => current = map.get(part)?,
                FsNode::File(_) => return None,
            }
        }
        Some(current)
    }

    fn get_dir_mut(&mut self, parts: &[String]) -> Option<&mut BTreeMap<String, FsNode>> {
        let mut current = &mut self.root;
        for part in parts {
            match current {
                FsNode::Dir(map) => current = map.get_mut(part)?,
                FsNode::File(_) => return None,
            }
        }
        match current {
            FsNode::Dir(map) => Some(map),
            FsNode::File(_) => None,
        }
    }

    fn mkdir_abs(&mut self, path: &str) -> Result<(), &'static str> {
        let parts = self.resolve_parts(path);
        if parts.is_empty() {
            return Err("cannot create root directory");
        }
        let (name, parent) = parts.split_last().ok_or("invalid path")?;
        let dir = self.get_dir_mut(parent).ok_or("parent directory not found")?;
        if dir.contains_key(name) {
            return Err("already exists");
        }
        dir.insert(name.clone(), FsNode::Dir(BTreeMap::new()));
        Ok(())
    }

    fn write_abs(&mut self, path: &str, content: &str) -> Result<(), &'static str> {
        let parts = self.resolve_parts(path);
        if parts.is_empty() {
            return Err("invalid file path");
        }
        let (name, parent) = parts.split_last().ok_or("invalid path")?;
        let dir = self.get_dir_mut(parent).ok_or("parent directory not found")?;
        if let Some(FsNode::Dir(_)) = dir.get(name) {
            return Err("path is a directory");
        }
        dir.insert(name.clone(), FsNode::File(content.to_string()));
        Ok(())
    }

    pub fn cd(&mut self, path: &str) -> Result<String, &'static str> {
        let parts = self.resolve_parts(path);
        match self.get_node(&parts) {
            Some(FsNode::Dir(_)) => {
                self.cwd = parts;
                Ok(self.pwd())
            }
            Some(FsNode::File(_)) => Err("not a directory"),
            None => Err("no such file or directory"),
        }
    }

    pub fn ls(&self, path: Option<&str>) -> Result<Vec<(String, bool, usize)>, &'static str> {
        let parts = match path {
            Some(p) if !p.is_empty() => self.resolve_parts(p),
            _ => self.cwd.clone(),
        };
        match self.get_node(&parts) {
            Some(FsNode::Dir(map)) => {
                let mut entries = Vec::with_capacity(map.len());
                for (name, node) in map.iter() {
                    entries.push((name.clone(), node.is_dir(), node.size()));
                }
                Ok(entries)
            }
            Some(FsNode::File(content)) => {
                let name = parts.last().cloned().unwrap_or_else(|| String::from("file"));
                Ok(alloc::vec![(name, false, content.len())])
            }
            None => Err("no such file or directory"),
        }
    }

    pub fn cat(&self, path: &str) -> Result<String, &'static str> {
        let parts = self.resolve_parts(path);
        match self.get_node(&parts) {
            Some(FsNode::File(content)) => Ok(content.clone()),
            Some(FsNode::Dir(_)) => Err("is a directory"),
            None => Err("no such file or directory"),
        }
    }

    pub fn touch(&mut self, path: &str) -> Result<(), &'static str> {
        let parts = self.resolve_parts(path);
        if parts.is_empty() {
            return Err("invalid file path");
        }
        let (name, parent) = parts.split_last().ok_or("invalid path")?;
        let dir = self.get_dir_mut(parent).ok_or("parent directory not found")?;
        if dir.contains_key(name) {
            return Ok(());
        }
        dir.insert(name.clone(), FsNode::File(String::new()));
        Ok(())
    }

    pub fn mkdir(&mut self, path: &str) -> Result<(), &'static str> {
        self.mkdir_abs(path)
    }

    pub fn write_file(&mut self, path: &str, content: &str) -> Result<(), &'static str> {
        self.write_abs(path, content)
    }

    pub fn rm(&mut self, path: &str) -> Result<(), &'static str> {
        let parts = self.resolve_parts(path);
        if parts.is_empty() {
            return Err("cannot remove root directory");
        }
        let (name, parent) = parts.split_last().ok_or("invalid path")?;
        let dir = self.get_dir_mut(parent).ok_or("parent directory not found")?;
        match dir.get(name) {
            None => Err("no such file or directory"),
            Some(FsNode::Dir(sub)) if !sub.is_empty() => Err("directory not empty"),
            Some(_) => {
                dir.remove(name);
                Ok(())
            }
        }
    }
}

pub static VFS: Lazy<Mutex<RamFs>> = Lazy::new(|| Mutex::new(RamFs::new()));

pub fn init() {
    let _ = &*VFS;
}

pub fn pwd() -> String {
    VFS.lock().pwd()
}

pub fn cd(path: &str) -> Result<String, &'static str> {
    VFS.lock().cd(path)
}

pub fn ls(path: Option<&str>) -> Result<Vec<(String, bool, usize)>, &'static str> {
    VFS.lock().ls(path)
}

pub fn cat(path: &str) -> Result<String, &'static str> {
    VFS.lock().cat(path)
}

pub fn touch(path: &str) -> Result<(), &'static str> {
    VFS.lock().touch(path)
}

pub fn mkdir(path: &str) -> Result<(), &'static str> {
    VFS.lock().mkdir(path)
}

pub fn write_file(path: &str, content: &str) -> Result<(), &'static str> {
    VFS.lock().write_file(path, content)
}

pub fn rm(path: &str) -> Result<(), &'static str> {
    VFS.lock().rm(path)
}
