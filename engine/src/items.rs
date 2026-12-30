//! 把规则命中的位置变成界面上的一项：占用、可腾出、依据、拿回来的方法、拦截原因。
use crate::guard::{self, Procs};
use crate::measure::{self, Measure};
use crate::rules::{Action, Hit, Rule, Tier};
use crate::scan::{mark, Tree};
use crate::sys;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

/// 扫描时记下的身份。删除那一刻要重新核对，对不上就跳过。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Identity {
    pub dev: i32,
    pub ino: u64,
    pub mtime: i64,
    pub entries: u64,
}

pub fn identity(p: &Path) -> std::io::Result<Identity> {
    let st = sys::lstat(p)?;
    let entries = if sys::is_dir(&st) {
        let mut n = 0;
        sys::read_dir_bulk(sys::open_dir(p)?.0, false, &mut vec![], |_| n += 1)?;
        n
    } else {
        st.st_size as u64
    };
    Ok(Identity { dev: st.st_dev, ino: st.st_ino, mtime: st.st_mtime, entries })
}

/// 这一项从哪来，决定删除前用哪套路径检查。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Origin {
    Scan,
    /// 应用卸载：/Applications 下的应用包和它按编号精确匹配的残留
    App,
}

#[derive(Clone, Serialize)]
pub struct Item {
    pub id: String,
    pub group: String,
    pub group_name: String,
    pub name: String,
    pub path: PathBuf,
    pub category: String,
    pub tier: Tier,
    pub stage: u8,
    pub action: Action,
    pub action_label: String,
    /// 清理后立即释放（否则要等清空废纸篓）
    pub immediate: bool,
    pub occ: u64,
    /// 连同单独列出的子项一起的占用
    pub occ_full: u64,
    pub free: u64,
    pub files: u64,
    pub why: String,
    pub back: String,
    pub free_note: Option<String>,
    pub project: Option<String>,
    pub idle_days: Option<i64>,
    /// 不能清理的原因。有内容时不能勾选
    pub block: Option<String>,
    pub warn: Vec<String>,
    pub running: Vec<String>,
    pub is_dir: bool,
    pub learned: bool,
    #[serde(skip)]
    pub idn: Option<Identity>,
    #[serde(skip)]
    pub m: Measure,
    #[serde(skip)]
    pub checks: Vec<String>,
    #[serde(skip)]
    pub origin: Origin,
}

/// 用户在大文件、重复文件或卸载页里亲手挑的一项，一律进废纸篓。
pub fn picked(path: &Path, group: &str, group_name: &str, origin: Origin) -> Result<Item, String> {
    let m = measure::measure(path, &HashSet::new(), 4, &AtomicBool::new(false)).map_err(|e| e.to_string())?;
    let is_dir = sys::is_dir(&sys::lstat(path).map_err(|e| e.to_string())?);
    Ok(Item {
        id: format!("{group}:{:x}", xxhash_rust::xxh3::xxh3_64(path.to_string_lossy().as_bytes())),
        group: group.into(), group_name: group_name.into(), name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        path: path.into(), category: "own".into(), tier: Tier::Confirm, stage: 0, action: Action::Trash, action_label: action_label(Action::Trash).into(),
        immediate: false, occ: m.occ, occ_full: m.occ, free: measure::freeable([&m]), files: m.files, why: "你挑选的".into(), back: "从废纸篓放回".into(),
        free_note: None, project: None, idle_days: None, block: None, warn: vec![], running: vec![], is_dir, learned: false, idn: identity(path).ok(), m, checks: vec![], origin,
    })
}

pub fn action_label(a: Action) -> &'static str {
    match a {
        Action::Delete => "直接删除，可重建",
        Action::Trash => "移到废纸篓",
        Action::GoCleanCache => "go clean -cache",
        Action::GoCleanModcache => "go clean -modcache",
        Action::PnpmStorePrune => "pnpm store prune",
        Action::DockerBuilderPrune => "docker builder prune",
        Action::GitWorktreeRemove => "git worktree remove",
        Action::Move => "移动",
    }
}

/// 源码最近一次改动：跳过依赖、构建产物、.git 和工作树。
pub fn source_newest(tree: &Tree, id: u32) -> i64 {
    let mut newest = 0;
    let mut st = vec![id];
    while let Some(i) = st.pop() {
        for &k in &tree.nodes[i as usize].kids {
            let n = &tree.nodes[k as usize];
            if !matches!(&*n.name, "node_modules" | "target" | ".git" | "dist" | "build" | ".next" | ".venv" | "venv" | ".build" | "worktrees" | "Pods" | "__pycache__" | ".cache") {
                st.push(k);
            }
        }
        newest = newest.max(tree.nodes[i as usize].own_newest);
    }
    newest
}

pub const SKIP_TOP: [&str; 14] = ["Library", ".Trash", ".cargo", ".rustup", ".npm", ".bun", "go", "sdk", ".cache", ".local", ".vscode", ".cursor", "Applications", ".claude"];

/// 项目根：离它最近的 Git 仓库；没有仓库时取带项目标志文件的最外层目录。
pub fn projects(tree: &Tree, home: &Path) -> Vec<(u32, PathBuf)> {
    use mark::*;
    let marks = GIT | PACKAGE_JSON | CARGO_TOML | PYPROJECT | GO_MOD | POM | GRADLE | GRADLE_KTS | PACKAGE_SWIFT | REQUIREMENTS;
    let Some(h) = tree.find(home) else { return vec![] };
    let mut out = vec![];
    let mut st: Vec<(u32, u32)> = tree.nodes[h as usize].kids.iter().filter(|&&k| {
        let n = &*tree.nodes[k as usize].name;
        !SKIP_TOP.contains(&n) && !n.starts_with('.')
    }).map(|&k| (k, 1)).collect();
    while let Some((i, d)) = st.pop() {
        let n = &tree.nodes[i as usize];
        if n.marks & marks != 0 {
            out.push((i, tree.path(i)));
            continue;
        }
        if d < 5 && &*n.name != "node_modules" {
            st.extend(n.kids.iter().map(|&k| (k, d + 1)));
        }
    }
    out.sort_by(|a, b| tree.nodes[b.0 as usize].total.cmp(&tree.nodes[a.0 as usize].total));
    out
}

pub struct Progress<'a> {
    pub cancel: &'a AtomicBool,
    pub step: &'a (dyn Fn(usize, usize, &str) + Sync),
}

pub fn build(tree: &Tree, rules: &[Rule], hits: Vec<Hit>, home: &Path, min: u64, pg: &Progress) -> Vec<Item> {
    let now = sys::now();
    let projs = projects(tree, home);
    let procs = guard::processes();
    let hits: Vec<Hit> = hits.into_iter().filter(|h| h.occ >= min || rules[h.rule].learned).collect();
    let paths: HashSet<PathBuf> = hits.iter().map(|h| h.path.clone()).collect();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let out = Mutex::new(vec![]);
    let active: Mutex<HashMap<PathBuf, i64>> = Mutex::new(HashMap::new());
    // 大目录先量，几个线程各量一项，每项内部再并行
    let mut order: Vec<usize> = (0..hits.len()).collect();
    order.sort_by(|&a, &b| hits[b].occ.cmp(&hits[a].occ));
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| loop {
                let k = next.fetch_add(1, Relaxed);
                if k >= order.len() || pg.cancel.load(Relaxed) {
                    return;
                }
                let h = &hits[order[k]];
                if let Some(it) = one(tree, &rules[h.rule], h, home, &paths, &projs, &procs, &active, now, pg.cancel) {
                    out.lock().unwrap().push(it);
                }
                let d = done.fetch_add(1, Relaxed) + 1;
                (pg.step)(d, order.len(), &h.path.to_string_lossy());
            });
        }
    });
    let mut v = out.into_inner().unwrap();
    v.sort_by(|a: &Item, b: &Item| b.occ.cmp(&a.occ).then(a.id.cmp(&b.id)));
    v
}

#[allow(clippy::too_many_arguments)]
fn one(tree: &Tree, r: &Rule, h: &Hit, home: &Path, paths: &HashSet<PathBuf>, projs: &[(u32, PathBuf)], procs: &Result<Procs, String>, active: &Mutex<HashMap<PathBuf, i64>>, now: i64, cancel: &AtomicBool) -> Option<Item> {
    let nested: HashSet<PathBuf> = paths.iter().filter(|p| **p != h.path && p.starts_with(&h.path)).cloned().collect();
    let m = measure::measure(&h.path, &nested, 4, cancel).ok()?;
    let mut block = None;
    let mut warn = vec![];
    let mut tier = r.tier;
    let mut action = r.action;
    if matches!(action, Action::Delete | Action::Trash | Action::GitWorktreeRemove | Action::GoCleanCache | Action::GoCleanModcache) {
        if let Err(e) = guard::check_path(home, &h.path) {
            block = Some(e);
        }
    }
    let proj = projs.iter().filter(|(_, p)| h.path.starts_with(p)).max_by_key(|(_, p)| p.as_os_str().len());
    // 工作树按自己的改动算闲置天数，不沿用主项目的
    let wt = h.path.ancestors().find(|a| a.parent().is_some_and(|p| p.ends_with(".claude/worktrees"))).and_then(|w| tree.find(w).map(|id| (id, w.to_path_buf())));
    let idle = wt.as_ref().or(proj).map(|(id, p)| {
        let t = *active.lock().unwrap().entry(p.clone()).or_insert_with(|| source_newest(tree, *id).max(guard::last_commit(p).unwrap_or(0)));
        (now - t).max(0) / 86400
    });
    for c in &r.checks {
        match c.as_str() {
            "tracked" => match guard::tracked(home, &h.path) {
                Ok(true) => block = Some("里面有被 Git 跟踪的文件".into()),
                Ok(false) => {}
                Err(e) => block = Some(format!("读不到 Git 状态：{e}")),
            },
            "secrets" if !m.secrets.is_empty() || m.nested_git => {
                tier = Tier::Confirm;
                action = Action::Trash;
                warn.push(if m.nested_git { "里面有 Git 仓库，已改为需确认".into() } else { format!("里面有 {}，已改为需确认", m.secrets.join("、")) });
            }
            "worktree" => match guard::worktree(&h.path) {
                Ok(w) if !w.is_linked => block = Some("不是 Git 工作树".into()),
                Ok(w) if w.uncommitted > 0 => block = Some(format!("有 {} 处未提交的改动", w.uncommitted)),
                Ok(w) if w.unpushed > 0 => block = Some(format!("有 {} 个未推送的提交", w.unpushed)),
                Ok(w) => {
                    if !w.precious.is_empty() { warn.push(format!("里面有 {}，移除后拿不回来", w.precious[..w.precious.len().min(3)].join("、"))); }
                    if w.stashes > 0 { warn.push(format!("这个仓库有 {} 条储藏（stash），不受影响", w.stashes)); }
                }
                Err(e) => block = Some(format!("读不到 Git 状态：{e}")),
            },
            _ => {}
        }
    }
    let mut running = r.running.clone();
    let name = h.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match procs {
        Ok(p) => {
            if r.owner_from_path {
                // 名单里的应用名和目录对得上的才算属主，别的应用开着不影响
                running = running.into_iter().filter(|a| h.path.to_string_lossy().contains(a.split(' ').next_back().unwrap_or(a)) || a.contains(&name)).collect();
                if let Some(o) = p.owner_of(&name) {
                    if !running.contains(&o) { running.push(o); }
                }
            }
            let on: Vec<&String> = running.iter().filter(|a| p.has(a)).collect();
            if !on.is_empty() && block.is_none() {
                block = Some(format!("{} 正在运行", on[0]));
            }
        }
        Err(e) => block = Some(e.clone()),
    }
    if block.is_none() && r.dir.is_some() && r.stage == 2 {
        match h.path.parent().map(guard::dev_process_in) {
            Some(Ok(Some(c))) => block = Some(format!("{c} 正在这个项目里运行")),
            Some(Err(e)) => block = Some(e),
            _ => {}
        }
    }
    let (mut free, mut note) = (measure::freeable([&m]), None);
    match action {
        Action::PnpmStorePrune | Action::DockerBuilderPrune => {
            free = 0;
            note = Some("清掉多少由工具自己决定，清理后才知道".into());
        }
        _ if free * 10 < m.occ * 9 && m.occ - free > 20_000_000 => {
            note = Some(format!("其余 {} 和别处共用数据块，单删这一项不会释放", gb(m.occ - free)));
        }
        _ => {}
    }
    let inside = h.occ.saturating_sub(m.occ);
    if inside > 20_000_000 && !nested.is_empty() {
        let t = format!("整个文件夹有 {}，里面的 {} 已经单独列出；清理这一项会连同它们一起删掉", gb(h.occ), gb(inside));
        note = Some(note.map(|n| format!("{n}。{t}")).unwrap_or(t));
    }
    let rel = |p: &Path, base: &Path| p.strip_prefix(base).map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
    let label = match (&proj, &r.dir) {
        (Some((_, p)), Some(_)) => {
            let pn = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let inner = h.path.parent().map(|q| rel(q, p)).unwrap_or_default();
            if r.action == Action::GitWorktreeRemove { format!("{pn} · {name}") }
            else if let Some(w) = inner.split("worktrees/").nth(1) { format!("{pn} · 工作树 {}", w) }
            else if inner.is_empty() { pn } else { format!("{pn} · {inner}") }
        }
        _ => if r.paths.len() == 1 && !r.paths[0].contains('*') { r.name.clone() } else { h.path.strip_prefix(home).map(|x| x.to_string_lossy().trim_start_matches("Library/Caches/").to_string()).unwrap_or(name) },
    };
    Some(Item {
        id: format!("{}:{:x}", r.id, xxhash_rust::xxh3::xxh3_64(h.path.to_string_lossy().as_bytes())),
        group: r.id.clone(), group_name: r.name.clone(), name: label, category: r.category.clone(), tier, stage: if tier == Tier::Safe { r.stage } else { 0 },
        action, action_label: action_label(action).into(), immediate: action != Action::Trash,
        occ: m.occ, occ_full: h.occ.max(m.occ), free, files: m.files, why: r.why.clone(), back: r.back.clone(), free_note: note,
        project: proj.map(|(_, p)| p.file_name().unwrap_or_default().to_string_lossy().into_owned()), idle_days: idle,
        block, warn, running, is_dir: h.is_dir, learned: r.learned, idn: identity(&h.path).ok(), checks: r.checks.clone(), origin: Origin::Scan,
        path: h.path.clone(), m,
    })
}

pub fn gb(b: u64) -> String {
    if b >= 100_000_000 { format!("{:.1} GB", b as f64 / 1e9) } else if b >= 1_000_000 { format!("{:.0} MB", b as f64 / 1e6) } else { format!("{:.0} KB", b as f64 / 1e3) }
}
