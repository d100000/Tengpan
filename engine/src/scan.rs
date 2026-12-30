//! 第一遍扫描：只读遍历，得到目录树、大文件清单和没读到的位置。
use crate::sys::{self, Kind, SF_DATALESS};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};

pub const NONE: u32 = u32::MAX;
pub const BIG: u64 = 1_000_000;

macro_rules! marks { ($($n:ident = $f:literal),* $(,)?) => {
    #[allow(non_snake_case)] pub mod mark { $(pub const $n: u32 = 1 << (super::MarkIx::$n as u32);)* }
    #[allow(non_camel_case_types)] #[repr(u32)] pub enum MarkIx { $($n),* }
    pub fn mark_of(name: &[u8]) -> u32 { match name { $(x if x == $f.as_bytes() => mark::$n,)* _ => 0 } }
}}
marks! {
    PACKAGE_JSON = "package.json", CARGO_TOML = "Cargo.toml", CACHEDIR_TAG = "CACHEDIR.TAG", GIT = ".git",
    PYVENV = "pyvenv.cfg", REQUIREMENTS = "requirements.txt", PYPROJECT = "pyproject.toml", SETUP_PY = "setup.py",
    POM = "pom.xml", GRADLE = "build.gradle", GRADLE_KTS = "build.gradle.kts", GO_MOD = "go.mod", NEXT_JS = "next.config.js",
    NEXT_MJS = "next.config.mjs", NEXT_TS = "next.config.ts", PODFILE = "Podfile", DOT_ENV = ".env", PACKAGE_SWIFT = "Package.swift",
    PIPFILE = "Pipfile", UV_LOCK = "uv.lock",
}

pub struct Node {
    pub name: Box<str>,
    pub parent: u32,
    pub own: u64,
    pub total: u64,
    pub files: u64,
    /// 目录里（含子目录）最近一次文件改动
    pub newest: i64,
    /// 只看目录自己的直接文件
    pub own_newest: i64,
    pub marks: u32,
    pub kids: Vec<u32>,
}

#[derive(Clone)]
pub struct BigFile {
    pub dir: u32,
    pub name: Box<str>,
    pub alloc: u64,
    pub size: u64,
    pub mtime: i64,
    pub ino: u64,
    pub nlink: u32,
}

#[derive(Clone, Serialize)]
pub struct Unread {
    pub path: String,
    pub why: String,
}

#[derive(Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    pub roots: Vec<u32>,
    pub big: Vec<BigFile>,
    pub unread: Vec<Unread>,
    pub entries: u64,
    pub secs: f64,
    pub stopped: bool,
    pub at: i64,
}

impl Tree {
    pub fn path(&self, mut id: u32) -> PathBuf {
        let mut parts = vec![];
        while id != NONE {
            let n = &self.nodes[id as usize];
            parts.push(&*n.name);
            id = n.parent;
        }
        let mut p = PathBuf::new();
        for s in parts.iter().rev() {
            p.push(s);
        }
        p
    }
    pub fn find(&self, p: &Path) -> Option<u32> {
        let (r, mut id) = self.roots.iter().filter_map(|&r| {
            let rp = Path::new(&*self.nodes[r as usize].name);
            p.starts_with(rp).then_some((rp, r))
        }).max_by_key(|(rp, _)| rp.as_os_str().len())?;
        for c in p.strip_prefix(r).ok()?.components() {
            let c = c.as_os_str().to_str()?;
            id = *self.nodes[id as usize].kids.iter().find(|&&k| &*self.nodes[k as usize].name == c)?;
        }
        Some(id)
    }
    pub fn child(&self, id: u32, name: &str) -> Option<u32> {
        self.nodes[id as usize].kids.iter().copied().find(|&k| &*self.nodes[k as usize].name == name)
    }
}

pub struct Progress {
    pub bytes: AtomicU64,
    pub entries: AtomicU64,
    pub cancel: AtomicBool,
    pub current: Mutex<String>,
}
impl Default for Progress {
    fn default() -> Self {
        Progress { bytes: AtomicU64::new(0), entries: AtomicU64::new(0), cancel: AtomicBool::new(false), current: Mutex::new(String::new()) }
    }
}

pub struct Options {
    pub roots: Vec<PathBuf>,
    /// 不进入的目录和原因，例如没有权限会弹系统授权框的位置
    pub skip: HashMap<PathBuf, String>,
    pub threads: usize,
    pub background: bool,
}

struct Job {
    path: PathBuf,
    id: u32,
    dev: i32,
}

pub fn scan(opt: &Options, pg: &Progress) -> Tree {
    let t0 = std::time::Instant::now();
    let nodes: Mutex<Vec<Node>> = Mutex::new(Vec::with_capacity(1 << 16));
    let big = Mutex::new(vec![]);
    let unread = Mutex::new(vec![]);
    let seen: Vec<Mutex<HashSet<(i32, u64)>>> = (0..32).map(|_| Mutex::new(HashSet::new())).collect();
    let stack: Mutex<Vec<Job>> = Mutex::new(vec![]);
    let cv = Condvar::new();
    let active = AtomicUsize::new(0);
    let mut roots = vec![];
    for r in &opt.roots {
        let Ok(st) = sys::lstat(r) else { continue };
        if !sys::is_dir(&st) {
            continue;
        }
        let mut ns = nodes.lock().unwrap();
        let id = ns.len() as u32;
        ns.push(new_node(&r.to_string_lossy(), NONE));
        roots.push(id);
        stack.lock().unwrap().push(Job { path: r.clone(), id, dev: st.st_dev });
    }
    std::thread::scope(|s| {
        for _ in 0..opt.threads.max(1) {
            s.spawn(|| {
                sys::setup_scan_thread(opt.background);
                let mut buf = vec![];
                loop {
                    let job = {
                        let mut st = stack.lock().unwrap();
                        loop {
                            if pg.cancel.load(Relaxed) {
                                cv.notify_all();
                                return;
                            }
                            if let Some(j) = st.pop() {
                                active.fetch_add(1, Relaxed);
                                break j;
                            }
                            if active.load(Relaxed) == 0 {
                                cv.notify_all();
                                return;
                            }
                            st = cv.wait(st).unwrap();
                        }
                    };
                    visit(&job, opt, pg, &nodes, &big, &unread, &seen, &stack, &cv, &mut buf);
                    let _g = stack.lock().unwrap();
                    active.fetch_sub(1, Relaxed);
                    cv.notify_all();
                }
            });
        }
    });
    let mut nodes = nodes.into_inner().unwrap();
    // 子目录的编号总比父目录大，倒着累加一遍就得到合计
    for i in (0..nodes.len()).rev() {
        nodes[i].total += nodes[i].own;
        let (t, f, m, p) = (nodes[i].total, nodes[i].files, nodes[i].newest, nodes[i].parent);
        if p != NONE {
            let q = &mut nodes[p as usize];
            q.total += t;
            q.files += f;
            q.newest = q.newest.max(m);
            q.kids.push(i as u32);
        }
    }
    let mut big: Vec<BigFile> = big.into_inner().unwrap();
    big.sort_by(|a, b| b.alloc.cmp(&a.alloc));
    let mut unread: Vec<Unread> = unread.into_inner().unwrap();
    unread.sort_by(|a, b| a.path.cmp(&b.path));
    Tree { nodes, roots, big, unread, entries: pg.entries.load(Relaxed), secs: t0.elapsed().as_secs_f64(), stopped: pg.cancel.load(Relaxed), at: sys::now() }
}

fn new_node(name: &str, parent: u32) -> Node {
    Node { name: name.into(), parent, own: 0, total: 0, files: 0, newest: 0, own_newest: 0, marks: 0, kids: vec![] }
}

#[allow(clippy::too_many_arguments)]
fn visit(job: &Job, opt: &Options, pg: &Progress, nodes: &Mutex<Vec<Node>>, big: &Mutex<Vec<BigFile>>, unread: &Mutex<Vec<Unread>>, seen: &[Mutex<HashSet<(i32, u64)>>], stack: &Mutex<Vec<Job>>, cv: &Condvar, buf: &mut Vec<u8>) {
    let miss = |why: String| unread.lock().unwrap().push(Unread { path: job.path.to_string_lossy().into_owned(), why });
    if let Some(why) = opt.skip.get(&job.path) {
        return miss(why.clone());
    }
    let fd = match sys::open_dir(&job.path) {
        Ok(f) => f,
        Err(e) if e.raw_os_error() == Some(libc::ENOENT) => return,
        Err(e) => return miss(if matches!(e.raw_os_error(), Some(libc::EPERM) | Some(libc::EACCES)) { "没有权限".into() } else { e.to_string() }),
    };
    let (mut own, mut files, mut newest, mut marks, mut n) = (0u64, 0u64, 0i64, 0u32, 0u64);
    let mut dirs: Vec<Box<str>> = vec![];
    let mut bigs: Vec<BigFile> = vec![];
    let r = sys::read_dir_bulk(fd.0, false, buf, |e| {
        n += 1;
        marks |= mark_of(e.name);
        match e.kind {
            Kind::Dir => {
                // 不跨卷；仅在云端的目录不进入，避免触发下载
                if e.dev == job.dev && e.flags & SF_DATALESS == 0 {
                    dirs.push(String::from_utf8_lossy(e.name).into());
                }
            }
            Kind::File => {
                files += 1;
                newest = newest.max(e.mtime);
                if e.nlink > 1 && !seen[(e.ino % 32) as usize].lock().unwrap().insert((e.dev, e.ino)) {
                    return;
                }
                own += e.alloc;
                if e.alloc >= BIG {
                    bigs.push(BigFile { dir: job.id, name: String::from_utf8_lossy(e.name).into(), alloc: e.alloc, size: e.size, mtime: e.mtime, ino: e.ino, nlink: e.nlink });
                }
            }
            _ => {}
        }
    });
    if let Err(e) = r {
        miss(e.to_string());
    }
    pg.entries.fetch_add(n, Relaxed);
    pg.bytes.fetch_add(own, Relaxed);
    if n > 200 {
        if let Ok(mut c) = pg.current.try_lock() {
            *c = job.path.to_string_lossy().into_owned();
        }
    }
    let first;
    {
        let mut ns = nodes.lock().unwrap();
        let me = &mut ns[job.id as usize];
        me.own = own;
        me.files = files;
        me.newest = newest;
        me.own_newest = newest;
        me.marks = marks;
        first = ns.len() as u32;
        for d in &dirs {
            ns.push(new_node(d, job.id));
        }
    }
    if !bigs.is_empty() {
        big.lock().unwrap().append(&mut bigs);
    }
    if !dirs.is_empty() {
        let mut st = stack.lock().unwrap();
        for (i, d) in dirs.iter().enumerate() {
            st.push(Job { path: job.path.join(&**d), id: first + i as u32, dev: job.dev });
        }
        cv.notify_all();
    }
}
