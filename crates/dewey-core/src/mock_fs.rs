//! In-memory file system for tests. Records every write, can mark paths as permission-denied,
//! and panics on any write outside the library root, which turns "originals are read-only"
//! into a test.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use crate::fs::{DirEntry, FileMeta, FileSystem};
use crate::time::parse_date;
use crate::types::FileId;

const DEFAULT_TIME: i64 = 1_704_067_200; // 2024-01-01 UTC
const DEFAULT_FILE_SIZE: u64 = 1_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Write {
    Symlink { target: PathBuf, link: PathBuf },
    RemoveLink(PathBuf),
    RemoveDir(PathBuf),
    CreateDir(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Dir,
    File,
    Link(PathBuf),
}

#[derive(Debug, Clone)]
struct Node {
    kind: Kind,
    ino: u128,
    created: i64,
    modified: i64,
    size: u64,
    cloud: bool,
}

#[derive(Debug, Default)]
struct State {
    nodes: BTreeMap<PathBuf, Node>,
    denied: Vec<PathBuf>,
    writes: Vec<Write>,
    /// Every directory read, in order, so tests can prove what a scan touched.
    reads: Vec<PathBuf>,
    next_ino: u128,
}

impl State {
    fn alloc(&mut self, kind: Kind, size: u64, cloud: bool) -> Node {
        self.next_ino += 1;
        Node {
            kind,
            ino: self.next_ino,
            created: DEFAULT_TIME,
            modified: DEFAULT_TIME,
            size,
            cloud,
        }
    }

    fn is_denied(&self, path: &Path) -> bool {
        self.denied.iter().any(|d| path.starts_with(d))
    }
}

pub struct MockFs {
    state: Mutex<State>,
    guard_root: Option<PathBuf>,
}

pub struct MockFsBuilder {
    home: PathBuf,
    state: State,
    guard_root: Option<PathBuf>,
    last: Option<PathBuf>,
}

impl MockFs {
    pub fn builder() -> MockFsBuilder {
        MockFsBuilder {
            home: PathBuf::from("/home/user"),
            state: State { next_ino: 100, ..State::default() },
            guard_root: None,
            last: None,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn guard(&self, path: &Path) {
        if let Some(root) = &self.guard_root {
            assert!(
                path.starts_with(root),
                "Dewey tried to write outside the library root: {}",
                path.display()
            );
        }
    }

    /// Test helper: the writes recorded so far, in order.
    pub fn writes(&self) -> Vec<Write> {
        self.lock().writes.clone()
    }

    /// Test helper: creates a file at runtime, with a new identity, as if it were just saved.
    pub fn add_file(&self, path: impl AsRef<Path>) {
        self.add(path.as_ref(), Kind::File, DEFAULT_FILE_SIZE);
    }

    /// Test helper: creates a folder at runtime.
    pub fn add_dir(&self, path: impl AsRef<Path>) {
        self.add(path.as_ref(), Kind::Dir, 0);
    }

    /// Test helper: the directories read so far.
    pub fn read_dirs(&self) -> Vec<PathBuf> {
        self.lock().reads.clone()
    }

    /// Test helper: clears the record of reads and writes.
    pub fn reset_log(&self) {
        let mut st = self.lock();
        st.reads.clear();
        st.writes.clear();
    }

    fn add(&self, path: &Path, kind: Kind, size: u64) {
        let mut st = self.lock();
        for anc in path.ancestors().skip(1) {
            if anc.parent().is_none() {
                break;
            }
            if !st.nodes.contains_key(anc) {
                let node = st.alloc(Kind::Dir, 0, false);
                st.nodes.insert(anc.to_path_buf(), node);
            }
        }
        let node = st.alloc(kind, size, false);
        st.nodes.insert(path.to_path_buf(), node);
    }

    /// Test helper: marks a path as permission-denied from now on.
    pub fn deny(&self, path: impl AsRef<Path>) {
        self.lock().denied.push(path.as_ref().to_path_buf());
    }

    /// Test helper: deletes a path and everything under it.
    pub fn delete(&self, path: impl AsRef<Path>) {
        let path = path.as_ref();
        let mut st = self.lock();
        st.nodes.retain(|k, _| !k.starts_with(path));
    }

    /// Test helper: moves a path and everything under it, keeping each node's identity.
    pub fn move_to(&self, from: impl AsRef<Path>, to: impl AsRef<Path>) {
        let (from, to) = (from.as_ref(), to.as_ref());
        let mut st = self.lock();
        let moved: Vec<(PathBuf, Node)> = st
            .nodes
            .iter()
            .filter(|(k, _)| k.starts_with(from))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (k, _) in &moved {
            st.nodes.remove(k);
        }
        for (k, v) in moved {
            let rel = k.strip_prefix(from).unwrap();
            st.nodes.insert(to.join(rel), v);
        }
    }

    /// Test helper: whether a path is a symlink.
    pub fn is_link(&self, path: impl AsRef<Path>) -> bool {
        matches!(
            self.lock().nodes.get(path.as_ref()),
            Some(Node { kind: Kind::Link(_), .. })
        )
    }

    /// Test helper: what a symlink points at.
    pub fn link_target(&self, path: impl AsRef<Path>) -> Option<PathBuf> {
        match self.lock().nodes.get(path.as_ref()) {
            Some(Node { kind: Kind::Link(t), .. }) => Some(t.clone()),
            _ => None,
        }
    }

    /// Test helper: every symlink path, sorted.
    pub fn all_links(&self) -> Vec<PathBuf> {
        self.lock()
            .nodes
            .iter()
            .filter(|(_, n)| matches!(n.kind, Kind::Link(_)))
            .map(|(k, _)| k.clone())
            .collect()
    }
}

impl MockFsBuilder {
    pub fn home(mut self, path: &str) -> Self {
        self.home = PathBuf::from(path);
        let home = self.home.clone();
        self.insert(&home, Kind::Dir, 0, false);
        self
    }

    /// Where the library lives. Any write outside it panics.
    pub fn library_root(mut self, path: &str) -> Self {
        self.guard_root = Some(self.resolve(path));
        self
    }

    pub fn dir(mut self, path: &str) -> Self {
        let p = self.resolve(path);
        self.insert(&p, Kind::Dir, 0, false);
        self
    }

    pub fn file(mut self, path: &str) -> Self {
        let p = self.resolve(path);
        self.insert(&p, Kind::File, DEFAULT_FILE_SIZE, false);
        self
    }

    /// A file that exists only as a cloud placeholder.
    pub fn cloud_only(mut self, path: &str) -> Self {
        let p = self.resolve(path);
        self.insert(&p, Kind::File, DEFAULT_FILE_SIZE, true);
        self
    }

    /// Adds a child to the most recent `dir()`. Names `.git` and `node_modules` become folders;
    /// anything else becomes a file.
    pub fn with(mut self, name: &str) -> Self {
        let parent = self.last.clone().expect("with() needs a preceding dir()");
        let child = parent.join(name);
        let kind = if name == ".git" || name == "node_modules" {
            Kind::Dir
        } else {
            Kind::File
        };
        self.insert(&child, kind, DEFAULT_FILE_SIZE, false);
        self.last = Some(parent);
        self
    }

    /// Sets the creation date of the most recent entry, as `YYYY-MM-DD`.
    pub fn created(mut self, date: &str) -> Self {
        let ts = parse_date(date).expect("created() needs YYYY-MM-DD");
        let last = self.last.clone().expect("created() needs a preceding entry");
        if let Some(node) = self.state.nodes.get_mut(&last) {
            node.created = ts;
            node.modified = ts;
        }
        self
    }

    pub fn denied(mut self, path: &str) -> Self {
        let p = self.resolve(path);
        self.state.denied.push(p);
        self
    }

    pub fn build(self) -> MockFs {
        MockFs {
            state: Mutex::new(self.state),
            guard_root: self.guard_root,
        }
    }

    fn resolve(&self, path: &str) -> PathBuf {
        if path.starts_with('/') {
            PathBuf::from(path)
        } else {
            self.home.join(path)
        }
    }

    fn insert(&mut self, path: &Path, kind: Kind, size: u64, cloud: bool) {
        for anc in path.ancestors().skip(1) {
            if anc.parent().is_none() {
                break;
            }
            if !self.state.nodes.contains_key(anc) {
                let node = self.state.alloc(Kind::Dir, 0, false);
                self.state.nodes.insert(anc.to_path_buf(), node);
            }
        }
        let node = self.state.alloc(kind, size, cloud);
        self.state.nodes.insert(path.to_path_buf(), node);
        self.last = Some(path.to_path_buf());
    }
}

impl FileSystem for MockFs {
    fn read_dir(&self, path: &Path) -> io::Result<Vec<DirEntry>> {
        let mut st = self.lock();
        st.reads.push(path.to_path_buf());
        if st.is_denied(path) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        match st.nodes.get(path) {
            Some(Node { kind: Kind::Dir, .. }) => {}
            Some(_) => return Err(io::Error::new(io::ErrorKind::NotADirectory, "not a directory")),
            None => return Err(io::Error::from(io::ErrorKind::NotFound)),
        }
        Ok(st
            .nodes
            .keys()
            .filter(|k| k.parent() == Some(path))
            .map(|k| DirEntry {
                name: k.file_name().unwrap().to_string_lossy().into_owned(),
                path: k.clone(),
            })
            .collect())
    }

    fn metadata(&self, path: &Path) -> io::Result<FileMeta> {
        let st = self.lock();
        if st.is_denied(path) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        let node = st
            .nodes
            .get(path)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        Ok(FileMeta {
            id: FileId {
                volume_id: 1,
                file_id: node.ino,
                created: node.created,
            },
            size: node.size,
            modified: node.modified,
            is_dir: node.kind == Kind::Dir,
            is_symlink: matches!(node.kind, Kind::Link(_)),
            is_cloud_only: node.cloud,
        })
    }

    fn exists(&self, path: &Path) -> bool {
        let st = self.lock();
        let mut cur = path.to_path_buf();
        for _ in 0..8 {
            if st.is_denied(&cur) {
                return false;
            }
            match st.nodes.get(&cur) {
                None => return false,
                Some(Node { kind: Kind::Link(t), .. }) => cur = t.clone(),
                Some(_) => return true,
            }
        }
        false
    }

    fn read_link(&self, path: &Path) -> io::Result<PathBuf> {
        match self.lock().nodes.get(path) {
            Some(Node { kind: Kind::Link(t), .. }) => Ok(t.clone()),
            Some(_) => Err(io::Error::from(io::ErrorKind::InvalidInput)),
            None => Err(io::Error::from(io::ErrorKind::NotFound)),
        }
    }

    fn create_symlink(&self, target: &Path, link: &Path) -> io::Result<()> {
        self.guard(link);
        let mut st = self.lock();
        if st.nodes.contains_key(link) {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        match link.parent().and_then(|p| st.nodes.get(p)) {
            Some(Node { kind: Kind::Dir, .. }) => {}
            _ => return Err(io::Error::from(io::ErrorKind::NotFound)),
        }
        let node = st.alloc(Kind::Link(target.to_path_buf()), 0, false);
        st.nodes.insert(link.to_path_buf(), node);
        st.writes.push(Write::Symlink {
            target: target.to_path_buf(),
            link: link.to_path_buf(),
        });
        Ok(())
    }

    fn remove_link(&self, link: &Path) -> io::Result<()> {
        self.guard(link);
        let mut st = self.lock();
        match st.nodes.get(link) {
            Some(Node { kind: Kind::Link(_), .. }) => {
                st.nodes.remove(link);
                st.writes.push(Write::RemoveLink(link.to_path_buf()));
                Ok(())
            }
            Some(_) => Err(io::Error::new(io::ErrorKind::InvalidInput, "not a symlink")),
            None => Err(io::Error::from(io::ErrorKind::NotFound)),
        }
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        self.guard(path);
        let mut st = self.lock();
        if st.nodes.keys().any(|k| k != path && k.starts_with(path)) {
            return Err(io::Error::from(io::ErrorKind::DirectoryNotEmpty));
        }
        match st.nodes.get(path) {
            Some(Node { kind: Kind::Dir, .. }) => {
                st.nodes.remove(path);
                st.writes.push(Write::RemoveDir(path.to_path_buf()));
                Ok(())
            }
            Some(_) => Err(io::Error::new(io::ErrorKind::NotADirectory, "not a directory")),
            None => Err(io::Error::from(io::ErrorKind::NotFound)),
        }
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.guard(path);
        let mut st = self.lock();
        let chain: Vec<PathBuf> = path
            .ancestors()
            .take_while(|p| p.parent().is_some())
            .map(Path::to_path_buf)
            .collect();
        let mut created = false;
        for p in chain.into_iter().rev() {
            match st.nodes.get(&p) {
                Some(Node { kind: Kind::Dir, .. }) => {}
                Some(_) => return Err(io::Error::new(io::ErrorKind::NotADirectory, "not a directory")),
                None => {
                    let node = st.alloc(Kind::Dir, 0, false);
                    st.nodes.insert(p, node);
                    created = true;
                }
            }
        }
        if created {
            st.writes.push(Write::CreateDir(path.to_path_buf()));
        }
        Ok(())
    }
}
