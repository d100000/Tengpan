//! 第二遍扫描：只对候选项读独占大小和克隆编号，算「删掉到底能腾出多少」。
use crate::sys::{self, Kind, SF_DATALESS};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};

#[derive(Default, Clone)]
pub struct Measure {
    pub occ: u64,
    /// 独占部分：删掉立刻释放
    pub private: u64,
    pub files: u64,
    pub newest: i64,
    /// 克隆编号 → (本项里的文件数, 整组的文件数, 共享的字节数)
    pub clones: HashMap<u64, (u32, u32, u64)>,
    /// 硬链接：文件编号 → (本项里的链接数, 总链接数, 大小)
    pub links: HashMap<u64, (u32, u32, u64)>,
    pub secrets: Vec<String>,
    pub nested_git: bool,
    pub errors: u32,
}

impl Measure {
    fn add(&mut self, e: &sys::Entry) {
        self.files += 1;
        self.newest = self.newest.max(e.mtime);
        if e.flags & SF_DATALESS != 0 {
            return;
        }
        if e.nlink > 1 {
            let l = self.links.entry(e.ino).or_insert((0, e.nlink, e.alloc));
            l.0 += 1;
            if l.0 == 1 {
                self.occ += e.alloc;
            }
            return;
        }
        self.occ += e.alloc;
        let p = e.private.unwrap_or(e.alloc).min(e.alloc);
        self.private += p;
        if p < e.alloc && e.clone_id != 0 {
            let c = self.clones.entry(e.clone_id).or_insert((0, e.clone_ref, 0));
            c.0 += 1;
            c.1 = c.1.max(e.clone_ref);
            c.2 = c.2.max(e.alloc - p);
        }
    }
    fn merge(&mut self, o: Measure) {
        self.files += o.files;
        self.newest = self.newest.max(o.newest);
        self.private += o.private;
        self.occ += o.occ;
        self.errors += o.errors;
        self.nested_git |= o.nested_git;
        self.secrets.extend(o.secrets);
        self.secrets.truncate(5);
        for (k, v) in o.clones {
            let c = self.clones.entry(k).or_insert((0, v.1, 0));
            c.0 += v.0;
            c.1 = c.1.max(v.1);
            c.2 = c.2.max(v.2);
        }
        for (k, v) in o.links {
            let l = self.links.entry(k).or_insert((0, v.1, v.2));
            if l.0 > 0 {
                self.occ -= v.2; // 同一个文件在两个线程里各记了一次
            }
            l.0 += v.0;
        }
    }
}

/// 一组选中项合起来预计能释放多少：独占部分，加上整组克隆、全部硬链接都在范围内的部分。
pub fn freeable<'a>(ms: impl IntoIterator<Item = &'a Measure>) -> u64 {
    let ms: Vec<&Measure> = ms.into_iter().collect();
    let mut free: u64 = ms.iter().map(|m| m.private).sum();
    let done = |it: &mut dyn Iterator<Item = (u32, u32, u64)>| -> u64 {
        let (mut n, mut total, mut size) = (0, 0, 0);
        for (a, b, c) in it {
            n += a;
            total = total.max(b);
            size = size.max(c);
        }
        if total > 0 && n >= total { size } else { 0 }
    };
    if let [m] = ms[..] {
        free += m.clones.values().chain(m.links.values()).map(|v| done(&mut std::iter::once(*v))).sum::<u64>();
        return free;
    }
    for pick in [|m: &Measure| &m.clones as *const _, |m: &Measure| &m.links as *const _] as [fn(&Measure) -> *const HashMap<u64, (u32, u32, u64)>; 2] {
        let mut all: HashMap<u64, (u32, u32, u64)> = HashMap::new();
        for m in &ms {
            // 指针来自 ms 里仍然有效的引用
            for (k, v) in unsafe { &*pick(m) } {
                let c = all.entry(*k).or_insert((0, 0, 0));
                c.0 += v.0;
                c.1 = c.1.max(v.1);
                c.2 = c.2.max(v.2);
            }
        }
        free += all.values().map(|v| done(&mut std::iter::once(*v))).sum::<u64>();
    }
    free
}

/// 量一个目录或文件。skip 里的子目录不计入（例如工作树里另外列出的依赖目录）。
pub fn measure(p: &Path, skip: &HashSet<PathBuf>, threads: usize, cancel: &AtomicBool) -> std::io::Result<Measure> {
    let st = sys::lstat(p)?;
    if !sys::is_dir(&st) {
        let fd = sys::open_dir(p.parent().unwrap_or(Path::new("/")))?;
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut m = Measure::default();
        sys::read_dir_bulk(fd.0, true, &mut vec![], |e| {
            if e.name == name.as_bytes() && e.kind == Kind::File {
                m.add(&e);
            }
        })?;
        return Ok(m);
    }
    let dev = st.st_dev;
    let stack = Mutex::new(vec![p.to_path_buf()]);
    let cv = Condvar::new();
    let active = AtomicUsize::new(0);
    let total = Mutex::new(Measure::default());
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            s.spawn(|| {
                sys::setup_scan_thread(false);
                let mut buf = vec![];
                let mut m = Measure::default();
                loop {
                    let d = {
                        let mut st = stack.lock().unwrap();
                        loop {
                            if cancel.load(Relaxed) { break None; }
                            if let Some(d) = st.pop() { active.fetch_add(1, Relaxed); break Some(d); }
                            if active.load(Relaxed) == 0 { break None; }
                            st = cv.wait(st).unwrap();
                        }
                    };
                    let Some(d) = d else { cv.notify_all(); break };
                    let mut subs = vec![];
                    match sys::open_dir(&d) {
                        Ok(fd) => {
                            let r = sys::read_dir_bulk(fd.0, true, &mut buf, |e| match e.kind {
                                Kind::Dir if e.dev == dev && e.flags & SF_DATALESS == 0 => {
                                    if e.name == b".git" { m.nested_git = true; }
                                    let c = d.join(&*String::from_utf8_lossy(e.name));
                                    if !skip.contains(&c) { subs.push(c); }
                                }
                                Kind::File => {
                                    if m.secrets.len() < 5 {
                                        let n = String::from_utf8_lossy(e.name);
                                        if crate::guard::precious(&n) { m.secrets.push(n.into_owned()); }
                                    }
                                    m.add(&e);
                                }
                                _ => {}
                            });
                            if r.is_err() { m.errors += 1; }
                        }
                        Err(_) => m.errors += 1,
                    }
                    let mut st = stack.lock().unwrap();
                    active.fetch_sub(1, Relaxed);
                    st.append(&mut subs);
                    drop(st);
                    cv.notify_all();
                }
                total.lock().unwrap().merge(m);
            });
        }
    });
    Ok(total.into_inner().unwrap())
}
