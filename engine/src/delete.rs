//! 唯一的删除出口。所有清理都走 `clean`，全工程只有这个文件会删除或移动用户的文件。
//!
//! 顺序固定：重新校验路径 → 核对身份 → 查占用 → 重跑检查 → 先写回执 → 执行 → 补全回执。
use crate::guard;
use crate::items::{self, Identity, Item, Origin};
use crate::measure;
use crate::rules::Action;
use crate::store::{Ctx, TrashTo};
use crate::sys::{self, Fd, Kind};
use serde::{Deserialize, Serialize};
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Condvar, Mutex};

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// 已写回执，还没执行完。程序中断后靠它找回现场
    Started,
    Freed,
    InTrash,
    Moved,
    PutBack,
    Emptied,
    Skipped,
    Failed,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub action: Action,
    pub action_label: String,
    pub occ: u64,
    pub free: u64,
    pub files: u64,
    pub back: String,
    pub why: String,
    pub state: State,
    #[serde(default)]
    pub note: String,
    /// 废纸篓里的位置，或删除中的临时名字
    #[serde(default)]
    pub now_at: Option<PathBuf>,
    #[serde(default)]
    pub ino: u64,
    #[serde(default)]
    pub dev: i32,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Receipt {
    pub id: String,
    pub at: i64,
    pub by: String,
    pub entries: Vec<Entry>,
    /// 已经释放的（预计值，按克隆分组估算）
    pub freed: u64,
    /// 在废纸篓里，清空后才释放
    pub in_trash: u64,
    pub avail_before: u64,
    pub avail_after: u64,
    pub secs: f64,
}

impl Receipt {
    fn sum(&mut self) {
        let f = |s: &[State]| self.entries.iter().filter(|e| s.contains(&e.state)).map(|e| e.free).sum::<u64>();
        (self.freed, self.in_trash) = (f(&[State::Freed, State::Emptied]), f(&[State::InTrash]));
    }
    fn save(&self, ctx: &Ctx) -> Result<(), String> {
        ctx.save(&format!("receipts/{}.json", self.id), self)
    }
}

pub fn receipts(ctx: &Ctx) -> Vec<Receipt> {
    let mut v: Vec<Receipt> = std::fs::read_dir(ctx.file("receipts")).into_iter().flatten().flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".json") && !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()).collect();
    v.sort_by(|a, b| b.id.cmp(&a.id));
    v
}

fn find(ctx: &Ctx, id: &str) -> Result<Receipt, String> {
    receipts(ctx).into_iter().find(|r| r.id == id).ok_or_else(|| "找不到这条清理记录".into())
}

/// 删除进度：(已删文件数, 当前项编号)
pub type OnStep<'a> = &'a (dyn Fn(&str, &str, u64, u64) + Sync);

/// 删前最后一次核对。任何一条查不清楚都返回原因并跳过。
pub fn precheck(ctx: &Ctx, it: &Item) -> Result<(), String> {
    if let Some(b) = &it.block {
        return Err(b.clone());
    }
    let owner_cmd = matches!(it.action, Action::PnpmStorePrune | Action::DockerBuilderPrune);
    if !owner_cmd {
        check(ctx, it)?;
        let old = it.idn.ok_or("扫描时没有记下它的身份")?;
        let now = items::identity(&it.path).map_err(|e| format!("读不到：{e}"))?;
        same(&old, &now)?;
    }
    let procs = guard::processes()?;
    if let Some(a) = it.running.iter().find(|a| procs.has(a)) {
        return Err(format!("{a} 正在运行"));
    }
    if !owner_cmd {
        if let Some(f) = guard::in_use(&it.path, false)? {
            return Err(format!("有程序正在使用 {}", Path::new(&f).file_name().unwrap_or_default().to_string_lossy()));
        }
    }
    if matches!(it.action, Action::Delete) && it.stage == 2 && !it.checks.is_empty() {
        if let Some(c) = guard::dev_process_in(it.path.parent().unwrap_or(&it.path))? {
            return Err(format!("{c} 正在这个项目里运行"));
        }
    }
    for c in &it.checks {
        match c.as_str() {
            "tracked" => if guard::tracked(&ctx.home, &it.path)? { return Err("里面有被 Git 跟踪的文件".into()); },
            "worktree" => {
                let w = guard::worktree(&it.path)?;
                if !w.is_linked || w.uncommitted > 0 || w.unpushed > 0 {
                    return Err("有没提交或没推送的改动".into());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn check(ctx: &Ctx, it: &Item) -> Result<(), String> {
    // 测试模式绝不能碰测试目录以外的东西，包括「应用程序」文件夹里的真实应用
    if ctx.is_sandbox() && !it.path.starts_with(&ctx.home) {
        return Err("测试模式不处理测试目录以外的内容".into());
    }
    match it.origin {
        Origin::Scan => guard::check_path(&ctx.home, &it.path).map(|_| ()),
        Origin::App if it.action == Action::Trash => guard::check_app(&ctx.home, &it.path),
        Origin::App => Err("卸载只能移到废纸篓".into()),
    }
}

fn same(old: &Identity, now: &Identity) -> Result<(), String> {
    if old.dev != now.dev || old.ino != now.ino {
        return Err("扫描之后被换成了别的内容".into());
    }
    if old.entries != now.entries || old.mtime != now.mtime {
        return Err("扫描之后内容变了，请重新扫描".into());
    }
    Ok(())
}

/// 执行清理。items 必须来自本次扫描，不接受外部传来的路径。
pub fn clean(ctx: &Ctx, items: &[Item], by: &str, on: OnStep) -> Result<Receipt, String> {
    let t0 = std::time::Instant::now();
    let at = sys::now();
    let avail = |c: &Ctx| sys::volume(&c.home).map(|v| v.1).unwrap_or(0);
    // 按整组估算，避免把和别处共用的数据块算成释放量
    let total = measure::freeable(items.iter().filter(|i| i.free > 0 || !matches!(i.action, Action::PnpmStorePrune | Action::DockerBuilderPrune)).map(|i| &i.m));
    let mut r = Receipt { id: format!("{at}-{:04x}", std::process::id() as u16 ^ (t0.elapsed().subsec_nanos() as u16) ^ (receipts(ctx).len() as u16) << 8), at, by: by.into(), avail_before: avail(ctx), ..Default::default() };
    let mut ok: Vec<(usize, usize)> = vec![];
    // 子项排在上级前面：先清工作树里的依赖，再移除工作树
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(items[i].path.components().count()));
    for i in order {
        let it = &items[i];
        let st = sys::lstat(&it.path).ok();
        let mut e = Entry { id: it.id.clone(), name: if it.name == it.group_name { it.name.clone() } else { format!("{} · {}", it.group_name, it.name) }, path: it.path.clone(), action: it.action, action_label: it.action_label.clone(), occ: it.occ, free: it.free, files: it.files, back: it.back.clone(), why: it.why.clone(), state: State::Started, note: String::new(), now_at: None, ino: st.map(|s| s.st_ino).unwrap_or(0), dev: st.map(|s| s.st_dev).unwrap_or(0) };
        match precheck(ctx, it) {
            Ok(()) => ok.push((i, r.entries.len())),
            Err(why) => {
                e.state = State::Skipped;
                e.note = why;
            }
        }
        r.entries.push(e);
    }
    r.save(ctx)?; // 回执写不进去就不删
    for (i, k) in ok {
        let it = &items[i];
        // 前面的项可能花了几分钟，动手前再核对一次
        let nested = items.iter().any(|o| o.path != it.path && o.path.starts_with(&it.path));
        let again = if nested { check(ctx, it) } else { precheck(ctx, it) };
        let res = again.map_err(|e| (State::Skipped, e)).and_then(|_| act(ctx, it, &mut r, k, on).map_err(|e| (State::Failed, e)));
        let e = &mut r.entries[k];
        match res {
            Ok(note) => e.note = note,
            Err((s, why)) => {
                e.state = s;
                e.note = why;
            }
        }
        let (id, st) = (e.id.clone(), serde_json::to_value(&e.state).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default());
        r.sum();
        r.save(ctx)?;
        on(&id, &st, it.files, it.files);
    }
    r.sum();
    // 几项合起来能释放的比各自相加多（整组克隆都在选中范围里）时，用整组的数字
    if r.entries.iter().all(|e| matches!(e.state, State::Freed)) && total > r.freed {
        r.freed = total;
    }
    r.avail_after = avail(ctx);
    r.secs = t0.elapsed().as_secs_f64();
    r.save(ctx)?;
    Ok(r)
}

fn act(ctx: &Ctx, it: &Item, r: &mut Receipt, k: usize, on: OnStep) -> Result<String, String> {
    let step = |n: u64| on(&it.id, "working", n, it.files);
    match it.action {
        Action::Delete => {
            let tmp = stash_name(&it.path, &r.id)?;
            r.entries[k].now_at = Some(tmp.clone());
            r.save(ctx)?;
            let left = remove(&it.path, Some(&tmp), r.entries[k].dev, r.entries[k].ino, &step)?;
            if left > 0 {
                return Err(format!("有 {left} 个文件删不掉，剩下的在 {}", tmp.display()));
            }
            r.entries[k].state = State::Freed;
            r.entries[k].now_at = None;
            Ok(String::new())
        }
        Action::Trash => {
            let to = to_trash(ctx, &it.path)?;
            r.entries[k].state = State::InTrash;
            r.entries[k].now_at = Some(to);
            Ok(String::new())
        }
        Action::Move => Err("清理不会移动文件".into()),
        _ => {
            let note = owner_command(ctx, it)?;
            r.entries[k].state = State::Freed;
            Ok(note)
        }
    }
}

fn stash_name(p: &Path, rid: &str) -> Result<PathBuf, String> {
    let n = p.file_name().and_then(|n| n.to_str()).ok_or("名字不合法")?;
    Ok(p.with_file_name(format!(".{}.tengpan-{rid}", n.trim_start_matches('.'))))
}

fn c(s: &std::ffi::OsStr) -> Result<CString, String> {
    use std::os::unix::ffi::OsStrExt;
    CString::new(s.as_bytes()).map_err(|_| "名字里有空字符".into())
}

/// 删除一个目录或文件。先在上级目录的句柄上核对身份并改名，再从句柄往下删，不跟随符号链接，不跨卷。
/// 返回没删掉的数量。
fn remove(p: &Path, stash: Option<&Path>, dev: i32, ino: u64, step: &(dyn Fn(u64) + Sync)) -> Result<u64, String> {
    let parent = sys::open_dir(p.parent().ok_or("没有上级目录")?).map_err(|e| format!("打不开上级目录：{e}"))?;
    let mut name = c(p.file_name().ok_or("没有名字")?)?;
    let st = sys::lstat_at(parent.0, &name).map_err(|e| format!("读不到：{e}"))?;
    if st.st_dev != dev || st.st_ino != ino || sys::is_link(&st) {
        return Err("动手前发现它已经不是扫描时的那一个".into());
    }
    if let Some(s) = stash {
        let n2 = c(s.file_name().ok_or("没有名字")?)?;
        sys::rename_at(parent.0, &name, &n2).map_err(|e| format!("改不了名：{e}"))?;
        let st2 = sys::lstat_at(parent.0, &n2).map_err(|e| e.to_string())?;
        if st2.st_ino != ino || st2.st_dev != dev {
            let _ = sys::rename_at(parent.0, &n2, &name);
            return Err("动手的瞬间它被换掉了，已放回原样".into());
        }
        name = n2;
    }
    if !sys::is_dir(&st) {
        sys::unlink_at(parent.0, &name, false).map_err(|e| format!("删不掉：{e}"))?;
        step(1);
        return Ok(0);
    }
    Ok(remove_tree(parent, name, dev, step))
}

struct DirJob {
    name: CString,
    parent: Option<Arc<DirJob>>,
    root: Option<Fd>,
    fd: std::sync::OnceLock<Fd>,
    pending: AtomicUsize,
    bad: std::sync::atomic::AtomicBool,
}

impl DirJob {
    fn pfd(&self) -> i32 {
        self.parent.as_ref().and_then(|p| p.fd.get().map(|f| f.0)).or(self.root.as_ref().map(|f| f.0)).unwrap_or(-1)
    }
}

fn remove_tree(root: Fd, name: CString, dev: i32, step: &(dyn Fn(u64) + Sync)) -> u64 {
    let top = Arc::new(DirJob { name, parent: None, root: Some(root), fd: Default::default(), pending: AtomicUsize::new(1), bad: false.into() });
    let q = Mutex::new((vec![top.clone()], 0usize));
    let cv = Condvar::new();
    let (failed, count, told) = (AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0));
    let finish = |mut d: Arc<DirJob>| {
        // 自己和所有子目录都清空后，从上级句柄上移除空目录
        while d.pending.fetch_sub(1, AcqRel) == 1 {
            if d.bad.load(Relaxed) || sys::unlink_at(d.pfd(), &d.name, true).is_err() {
                if !d.bad.swap(true, Relaxed) {
                    failed.fetch_add(1, Relaxed);
                }
                if let Some(p) = &d.parent {
                    p.bad.store(true, Relaxed);
                }
            }
            match d.parent.clone() {
                Some(p) => d = p,
                None => break,
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                let mut buf = vec![];
                loop {
                    let d = {
                        let mut g = q.lock().unwrap();
                        loop {
                            if let Some(d) = g.0.pop() {
                                g.1 += 1;
                                break d;
                            }
                            if g.1 == 0 {
                                cv.notify_all();
                                return;
                            }
                            g = cv.wait(g).unwrap();
                        }
                    };
                    let mut kids = vec![];
                    let opened = sys::open_dir_at(d.pfd(), &d.name).and_then(|f| Ok((sys::fstat(f.0)?.st_dev, f)));
                    match opened {
                        Ok((v, f)) if v == dev => {
                            let mut names: Vec<(CString, bool)> = vec![];
                            if sys::read_dir_bulk(f.0, false, &mut buf, |e| {
                                if let Ok(n) = CString::new(e.name) {
                                    names.push((n, e.kind == Kind::Dir));
                                }
                            }).is_err() {
                                d.bad.store(true, Relaxed);
                                failed.fetch_add(1, Relaxed);
                            }
                            for (n, dir) in names {
                                if dir {
                                    kids.push(n);
                                } else if sys::unlink_at(f.0, &n, false).is_err() {
                                    d.bad.store(true, Relaxed);
                                    failed.fetch_add(1, Relaxed);
                                } else {
                                    let k = count.fetch_add(1, Relaxed) + 1;
                                    if k / 500 > told.load(Relaxed) {
                                        told.store(k / 500, Relaxed);
                                        step(k);
                                    }
                                }
                            }
                            let _ = d.fd.set(f);
                        }
                        _ => {
                            d.bad.store(true, Relaxed);
                            failed.fetch_add(1, Relaxed);
                        }
                    }
                    d.pending.fetch_add(kids.len(), AcqRel);
                    let jobs: Vec<Arc<DirJob>> = kids.into_iter().map(|n| Arc::new(DirJob { name: n, parent: Some(d.clone()), root: None, fd: Default::default(), pending: AtomicUsize::new(1), bad: false.into() })).collect();
                    finish(d);
                    let mut g = q.lock().unwrap();
                    g.0.extend(jobs);
                    g.1 -= 1;
                    cv.notify_all();
                }
            });
        }
    });
    step(count.load(Relaxed));
    failed.load(Relaxed)
}

fn to_trash(ctx: &Ctx, p: &Path) -> Result<PathBuf, String> {
    match &ctx.trash {
        TrashTo::Dir(d) => {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            let n = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            for i in 0..1000 {
                let to = d.join(if i == 0 { n.clone() } else { format!("{n} {i}") });
                match sys::rename_excl(p, &to) {
                    Ok(()) => return Ok(to),
                    Err(e) if e.raw_os_error() == Some(libc::EEXIST) => continue,
                    Err(e) => return Err(format!("移不进废纸篓：{e}")),
                }
            }
            Err("废纸篓里同名的太多".into())
        }
        TrashTo::System => {
            use objc2_foundation::{NSFileManager, NSString, NSURL};
            objc2::rc::autoreleasepool(|_| {
                let url = NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()));
                let mut out = None;
                NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, Some(&mut out)).map_err(|e| format!("移不进废纸篓：{}", e.localizedDescription()))?;
                out.and_then(|u| u.path()).map(|s| PathBuf::from(s.to_string())).ok_or_else(|| "已移到废纸篓，但系统没有告诉放在哪里".to_string())
            })
        }
    }
}

fn tool(ctx: &Ctx, name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/local/go/bin", "/usr/bin"].iter().map(PathBuf::from).collect();
    dirs.extend([ctx.home.join("Library/pnpm"), ctx.home.join(".local/bin"), ctx.home.join("go/bin"), ctx.home.join(".docker/bin")]);
    if name == "go" {
        let mut sdks: Vec<PathBuf> = std::fs::read_dir(ctx.home.join("sdk")).into_iter().flatten().flatten().map(|e| e.path().join("bin")).collect();
        sdks.sort();
        dirs.extend(sdks.into_iter().rev());
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

/// 内置命令。每一条都写死在这里，规则和模型都不能提供命令行。
fn owner_command(ctx: &Ctx, it: &Item) -> Result<String, String> {
    let need = |n: &str| tool(ctx, n).ok_or_else(|| format!("找不到 {n}，没有执行"));
    let home = ctx.home.to_string_lossy().into_owned();
    let run = |bin: &Path, args: &[&str], cwd: Option<&Path>, secs: u64| -> Result<String, String> {
        let path = format!("{}:/usr/bin:/bin:/opt/homebrew/bin:/usr/local/bin", bin.parent().unwrap_or(Path::new("/usr/bin")).display());
        match sys::run(bin, args, cwd, &[("HOME", &home), ("PATH", &path), ("GOTOOLCHAIN", "local"), ("LC_ALL", "C")], secs) {
            Ok((true, o, _)) => Ok(o),
            Ok((false, _, e)) => Err(e.lines().next().unwrap_or("命令出错").to_string()),
            Err(e) => Err(e.to_string()),
        }
    };
    match it.action {
        Action::GoCleanCache | Action::GoCleanModcache => {
            let go = need("go")?;
            let (var, flag) = if it.action == Action::GoCleanCache { ("GOCACHE", "-cache") } else { ("GOMODCACHE", "-modcache") };
            // 命令作用的位置必须正好是用户看到的那一个
            let at = run(&go, &["env", var], None, 20)?;
            if std::fs::canonicalize(at.trim()).ok() != std::fs::canonicalize(&it.path).ok() {
                return Err(format!("go 使用的缓存在 {}，和列出的位置不同，没有执行", at.trim()));
            }
            run(&go, &["clean", flag], None, 900).map(|_| String::new())
        }
        Action::PnpmStorePrune => run(&need("pnpm")?, &["store", "prune"], Some(&ctx.home), 600).map(|o| o.lines().last().unwrap_or("").to_string()),
        // -f 只是跳过命令行里的询问；用户已经在界面上确认过。只清构建缓存，不碰镜像、容器和数据卷
        Action::DockerBuilderPrune => run(&need("docker")?, &["builder", "prune", "-f"], None, 600).map(|o| o.lines().last().unwrap_or("").to_string()),
        Action::GitWorktreeRemove => {
            // 不带 --force：有改动时 git 自己会拒绝
            let common = run(Path::new("/usr/bin/git"), &["rev-parse", "--path-format=absolute", "--git-common-dir"], Some(&it.path), 20)?;
            let main = Path::new(common.trim()).parent().ok_or("找不到主仓库")?.to_path_buf();
            let p = it.path.to_string_lossy().into_owned();
            run(Path::new("/usr/bin/git"), &["worktree", "remove", "--", &p], Some(&main), 600).map(|_| "分支还在，可以重新检出".into())
        }
        Action::Delete | Action::Trash | Action::Move => Err("没有这个命令".into()),
    }
}

/// 文件整理：把文件移到新位置，不覆盖同名文件，写回执以便放回。
pub fn organize(ctx: &Ctx, moves: &[(PathBuf, PathBuf)]) -> Result<Receipt, String> {
    let at = sys::now();
    let mut r = Receipt { id: format!("{at}-m{:03x}", receipts(ctx).len() & 0xfff), at, by: "文件整理".into(), ..Default::default() };
    for (from, to) in moves {
        let st = sys::lstat(from).ok();
        r.entries.push(Entry { id: format!("move:{}", r.entries.len()), name: from.file_name().unwrap_or_default().to_string_lossy().into_owned(), path: from.clone(), action: Action::Move, action_label: "移动".into(), occ: st.map(|s| s.st_blocks as u64 * 512).unwrap_or(0), free: 0, files: 1, back: "放回原处".into(), why: "文件整理".into(), state: State::Started, note: String::new(), now_at: Some(to.clone()), ino: st.map(|s| s.st_ino).unwrap_or(0), dev: st.map(|s| s.st_dev).unwrap_or(0) });
    }
    r.save(ctx)?;
    for e in r.entries.iter_mut() {
        let to = e.now_at.clone().unwrap_or_default();
        let res = guard::check_path(&ctx.home, &e.path).and_then(|_| {
            if !to.starts_with(e.path.parent().unwrap_or(Path::new("/nope"))) { return Err("只能移到同一个文件夹的分类里".into()); }
            std::fs::create_dir_all(to.parent().ok_or("没有上级目录")?).map_err(|e| e.to_string())?;
            sys::rename_excl(&e.path, &to).map_err(|x| if x.raw_os_error() == Some(libc::EEXIST) { "已有同名文件，没有覆盖".to_string() } else { x.to_string() })
        });
        match res {
            Ok(()) => e.state = State::Moved,
            Err(x) => { e.state = State::Skipped; e.note = x; e.now_at = None; }
        }
    }
    r.save(ctx)?;
    Ok(r)
}

/// 把还在废纸篓里的放回原处。原位置已有同名内容时不覆盖。
pub fn put_back(ctx: &Ctx, id: &str) -> Result<Receipt, String> {
    let mut r = find(ctx, id)?;
    for e in r.entries.iter_mut().filter(|e| matches!(e.state, State::InTrash | State::Moved)) {
        let Some(at) = &e.now_at else { continue };
        let res = check_ours(at, e.dev, e.ino).and_then(|_| {
            if let Some(d) = e.path.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            sys::rename_excl(at, &e.path).map_err(|x| if x.raw_os_error() == Some(libc::EEXIST) { "原位置已经有新的内容，没有覆盖".to_string() } else { x.to_string() })
        });
        match res {
            Ok(()) => {
                e.state = State::PutBack;
                e.now_at = None;
                e.note.clear();
            }
            Err(x) => e.note = format!("放不回：{x}"),
        }
    }
    r.sum();
    r.save(ctx)?;
    Ok(r)
}

fn check_ours(p: &Path, dev: i32, ino: u64) -> Result<(), String> {
    let st = sys::lstat(p).map_err(|_| "它已经不在那里了".to_string())?;
    if st.st_ino != ino || st.st_dev != dev { Err("那里的已经不是同一个".into()) } else { Ok(()) }
}

/// 只清空这条记录放进废纸篓的那几项，不动用户自己扔进去的东西。
pub fn empty(ctx: &Ctx, id: &str, on: OnStep) -> Result<Receipt, String> {
    let mut r = find(ctx, id)?;
    for k in 0..r.entries.len() {
        let e = r.entries[k].clone();
        if e.state != State::InTrash {
            continue;
        }
        let Some(at) = e.now_at.clone() else { continue };
        let ok = at.components().any(|c| matches!(c.as_os_str().to_str(), Some(".Trash") | Some(".Trashes")));
        let res = if !ok { Err("位置不在废纸篓里".into()) } else {
            check_ours(&at, e.dev, e.ino).and_then(|_| remove(&at, None, e.dev, e.ino, &|n| on(&e.id, "working", n, e.files)))
        };
        let e = &mut r.entries[k];
        match res {
            Ok(0) => {
                e.state = State::Emptied;
                e.now_at = None;
                e.note.clear();
            }
            Ok(n) => e.note = format!("还有 {n} 个文件删不掉"),
            Err(x) => e.note = x,
        }
        on(&e.id.clone(), "emptied", e.files, e.files);
    }
    r.sum();
    r.save(ctx)?;
    Ok(r)
}

/// 启动时检查上次中断留下的现场：没删完的继续删完，其余标成失败。
pub fn recover(ctx: &Ctx) -> Vec<String> {
    let mut out = vec![];
    for mut r in receipts(ctx) {
        let mut hit = false;
        for e in r.entries.iter_mut().filter(|e| e.state == State::Started) {
            hit = true;
            match &e.now_at {
                Some(at) if check_ours(at, e.dev, e.ino).is_ok() && at.to_string_lossy().contains(".tengpan-") => match remove(at, None, e.dev, e.ino, &|_| {}) {
                    Ok(0) => {
                        e.state = State::Freed;
                        e.note = "上次中断，这次启动时清完了".into();
                        e.now_at = None;
                    }
                    _ => { e.state = State::Failed; e.note = "上次中断，剩下的没删掉".into(); }
                },
                _ => { e.state = State::Failed; e.note = "上次中断，这一项没有执行".into(); }
            }
            out.push(format!("{}：{}", e.name, e.note));
        }
        if hit {
            r.sum();
            let _ = r.save(ctx);
        }
    }
    out
}

pub fn raise_fd_limit() {
    unsafe {
        let mut l: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut l) == 0 {
            l.rlim_cur = l.rlim_max.min(10240);
            libc::setrlimit(libc::RLIMIT_NOFILE, &l);
        }
    }
}

