//! 界面和引擎之间的通信：每行一个 JSON。请求 {"id","cmd",…}，回应 {"id","ok","data"|"error"}，途中事件 {"id","ev",…}。
//! 清理只接受本次扫描里的编号，不接受路径。
use crate::ai::{self, Snap, Unknown, World};
use crate::answer::{self, Facts};
use crate::auto::{self, Auto};
use crate::delete::{self, Receipt};
use crate::find::{self, FileRow};
use crate::items::{self, Item, Origin};
use crate::llm::{self, Config, Llm};
use crate::rules::{self, Rule, Tier};
use crate::scan::{self, Options, Tree};
use crate::store::Ctx;
use crate::{guard, measure, sys};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, RwLock};

pub type Out = Arc<dyn Fn(Value) + std::marker::Send + Sync>;

#[derive(Default)]
pub struct Scanned {
    pub tree: Arc<Tree>,
    pub items: Vec<Item>,
    pub projects: Vec<String>,
    pub unknown: Vec<Unknown>,
    /// 大文件、重复文件、应用页给出过的路径；用户只能从这里面挑
    pub offered: Mutex<HashMap<String, Origin>>,
    /// 扫描之后清理、放回或移动过：AI 回答里的数字要提示可能过期
    pub stale: AtomicBool,
}

pub struct Engine {
    pub ctx: Ctx,
    pub st: RwLock<Option<Arc<Scanned>>>,
    pub pg: Mutex<Arc<scan::Progress>>,
    /// 同一时间只允许一个清理
    pub busy: Mutex<()>,
    asks: Mutex<HashMap<u64, Sender<bool>>>,
    next: std::sync::atomic::AtomicU64,
}

type R = Result<Value, String>;

fn s<'a>(q: &'a Value, k: &str) -> Result<&'a str, String> {
    q[k].as_str().ok_or_else(|| format!("缺少 {k}"))
}
fn list(q: &Value, k: &str) -> Vec<String> {
    q[k].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
}

/// 会弹系统授权框、或属于其他应用的位置。没有「完全磁盘访问」时不进去，如实列为没读到。
const GATED: [&str; 17] = ["Library/Containers", "Library/Group Containers", "Library/Mobile Documents", "Library/CloudStorage", "Library/Photos", "Library/Mail", "Library/Messages", "Library/Safari", "Library/Calendars", "Library/Application Support/AddressBook", "Library/Application Support/MobileSync", "Library/Application Support/com.apple.TCC", ".Trash", "Pictures", "Music", "Movies/TV", "Library/Application Support/CallHistoryDB"];
const PERSONAL: [&str; 3] = ["Desktop", "Documents", "Downloads"];

pub fn has_fda(home: &Path) -> bool {
    std::fs::File::open(home.join("Library/Application Support/com.apple.TCC/TCC.db")).is_ok()
}

/// 扫描时不进去的位置和原因。进去会让系统弹授权框，框没人答时扫描会一直停在那里。
pub fn skipped(home: &Path, fda: bool, personal: bool) -> HashMap<PathBuf, String> {
    let mut skip = HashMap::new();
    if !fda {
        skip.extend(GATED.iter().map(|g| (home.join(g), "需要「完全磁盘访问权限」".to_string())));
        if !personal {
            skip.extend(PERSONAL.iter().map(|g| (home.join(g), "还没有允许读取".to_string())));
        }
    }
    skip
}

impl Engine {
    pub fn new(ctx: Ctx) -> Engine {
        Engine { ctx, st: RwLock::new(None), pg: Mutex::new(Default::default()), busy: Mutex::new(()), asks: Default::default(), next: 1.into() }
    }

    fn scanned(&self) -> Result<Arc<Scanned>, String> {
        self.st.read().unwrap().clone().ok_or_else(|| "还没有扫描".into())
    }

    pub fn all_rules(&self) -> Vec<Rule> {
        // 学来的规则排在前面，比「其他应用缓存」这类兜底规则更具体
        let mut v = self.user_rules();
        v.extend(rules::defaults());
        v
    }
    fn user_rules(&self) -> Vec<Rule> {
        std::fs::read_to_string(self.ctx.file("rules.yaml")).ok().and_then(|t| rules::parse(&t).ok()).unwrap_or_default().into_iter().filter(|r| r.learned && r.tier == Tier::Confirm).collect()
    }
    fn save_rules(&self, v: &[Rule]) -> Result<(), String> {
        self.ctx.write("rules.yaml", serde_yaml_ng::to_string(v).map_err(|e| e.to_string())?.as_bytes())
    }

    pub fn scan(&self, personal: bool, background: bool, on: &(dyn Fn(Value) + Sync)) -> R {
        let pg = Arc::new(scan::Progress::default());
        *self.pg.lock().unwrap() = pg.clone();
        let home = &self.ctx.home;
        let fda = has_fda(home);
        let mut skip: HashMap<PathBuf, String> = HashMap::new();
        if !self.ctx.is_sandbox() {
            skip = skipped(home, fda, personal);
            skip.retain(|p, _| p.exists());
        }
        let mut roots = vec![home.clone()];
        if !self.ctx.is_sandbox() {
            roots.extend(["/Applications", "/opt/homebrew", "/Library"].iter().map(PathBuf::from).filter(|p| p.is_dir()));
        }
        let (total, avail, used) = sys::volume(home).map_err(|e| e.to_string())?;
        let opt = Options { roots, skip, threads: if background { 2 } else { 8 }, background };
        let done = AtomicBool::new(false);
        let tree = std::thread::scope(|sc| {
            sc.spawn(|| while !done.load(Relaxed) {
                on(json!({"ev": "progress", "phase": "scan", "bytes": pg.bytes.load(Relaxed), "of": used, "entries": pg.entries.load(Relaxed), "path": pg.current.lock().map(|c| c.clone()).unwrap_or_default()}));
                std::thread::sleep(std::time::Duration::from_millis(80));
            });
            let t = scan::scan(&opt, &pg);
            done.store(true, Relaxed);
            t
        });
        let rs = self.all_rules();
        let hits = rules::find(&tree, &rs, home, sys::now());
        let min = if self.ctx.is_sandbox() { 0 } else { 20_000_000 };
        let its = items::build(&tree, &rs, hits, home, min, &items::Progress { cancel: &pg.cancel, step: &|d, n, p| on(json!({"ev": "progress", "phase": "measure", "done": d, "of": n, "path": p})) });
        let projs = items::projects(&tree, home);
        let known: Vec<String> = rs.iter().flat_map(|r| r.paths.clone()).collect();
        let unknown = ai::unknown(&tree, &its, home, &known);
        let sc = Scanned { unknown, projects: projs.iter().filter_map(|p| Some(p.1.file_name()?.to_string_lossy().into_owned())).collect(), items: its, tree: Arc::new(tree), offered: Default::default(), stale: AtomicBool::new(false) };
        let v = self.overview(&sc, &projs, (total, avail, used));
        *self.st.write().unwrap() = Some(Arc::new(sc));
        Ok(v)
    }

    fn overview(&self, sc: &Scanned, projs: &[(u32, PathBuf)], (total, avail, used): (u64, u64, u64)) -> Value {
        let (t, home) = (&sc.tree, &self.ctx.home);
        let size = |p: &Path| t.find(p).map(|i| t.nodes[i as usize].total).unwrap_or(0);
        let mut cats: BTreeMap<String, u64> = BTreeMap::new();
        let mut groups: BTreeMap<String, u64> = BTreeMap::new();
        for i in &sc.items {
            *cats.entry(i.category.clone()).or_default() += i.occ;
            *groups.entry(i.group_name.clone()).or_default() += i.occ;
        }
        let listed_in = |p: &Path| sc.items.iter().filter(|i| i.path.starts_with(p)).map(|i| i.occ).sum::<u64>();
        let src: u64 = projs.iter().map(|(i, p)| t.nodes[*i as usize].total.saturating_sub(listed_in(p))).sum();
        let app = size(Path::new("/Applications"));
        let homet = size(home);
        let listed: u64 = sc.items.iter().map(|i| i.occ).sum();
        let own = homet.saturating_sub(listed + src);
        cats.insert("src".into(), src);
        cats.insert("app".into(), app);
        cats.insert("own".into(), own);
        if !self.ctx.is_sandbox() {
            // 系统卷、启动和恢复分区是 macOS 自己的；数据卷里剩下的是系统数据和没有权限读的位置
            let rest = used.saturating_sub(homet + app);
            let os = used.saturating_sub(sys::volume_own_used(Path::new("/System/Volumes/Data")).unwrap_or(used)).min(rest);
            cats.insert("sys".into(), os);
            cats.insert("rest".into(), rest - os);
        }
        let mut tier = [0u64; 3];
        for i in sc.items.iter().filter(|i| i.block.is_none()) { tier[if i.tier == Tier::Safe { (i.stage as usize).saturating_sub(1).min(1) } else { 2 }] += i.occ; }
        let free = |f: &dyn Fn(&Item) -> bool| measure::freeable(sc.items.iter().filter(|i| f(i) && i.block.is_none() && i.free > 0).map(|i| &i.m));
        let snap = Snap { at: sys::now(), avail, cats: cats.clone(), groups };
        let mut hist: Vec<Snap> = self.ctx.load("history.json");
        let change = hist.iter().rev().find(|h| snap.at - h.at > 43200).map(|h| ai::diff(h, &snap));
        if !t.stopped {
            // 同一天只留最后一次
            if hist.last().is_some_and(|h| snap.at - h.at < 43200 && hist.len() > 1) { hist.pop(); }
            hist.push(snap);
            let n = hist.len().saturating_sub(60);
            hist.drain(..n);
            let _ = self.ctx.save("history.json", &hist);
        }
        let projects: Vec<Value> = projs.iter().take(80).map(|(i, p)| {
            let its: Vec<&Item> = sc.items.iter().filter(|x| x.path.starts_with(p) && x.tier == Tier::Safe).collect();
            let act = items::source_newest(t, *i).max(guard::last_commit(p).unwrap_or(0));
            json!({"name": p.file_name().map(|n| n.to_string_lossy()), "path": p, "size": t.nodes[*i as usize].total, "idle_days": (sys::now() - act).max(0) / 86400, "items": its.iter().map(|x| &x.id).collect::<Vec<_>>(), "free": measure::freeable(its.iter().filter(|x| x.block.is_none()).map(|x| &x.m)), "occ": its.iter().map(|x| x.occ).sum::<u64>()})
        }).collect();
        json!({
            "total": total, "avail": avail, "used": used, "cats": cats, "at": t.at, "secs": t.secs, "entries": t.entries, "stopped": t.stopped,
            "tiers": {"zero": tier[0], "rebuild": tier[1], "confirm": tier[2]},
            "free": {"zero": free(&|i| i.tier == Tier::Safe && i.stage == 1), "rebuild": free(&|i| i.tier == Tier::Safe && i.stage == 2), "safe": free(&|i| i.tier == Tier::Safe), "confirm": free(&|i| i.tier == Tier::Confirm)},
            "unread": t.unread, "fda": has_fda(home), "items": sc.items, "projects": projects, "change": change,
            "unknown": sc.unknown.iter().map(|u| json!({"path": u.path, "size": u.size, "names": u.names})).collect::<Vec<_>>(),
            "in_trash": delete::receipts(&self.ctx).iter().map(|r| r.in_trash).sum::<u64>(),
        })
    }

    fn pick(&self, ids: &[String]) -> Result<Vec<Item>, String> {
        let sc = self.scanned()?;
        let v: Vec<Item> = ids.iter().filter_map(|id| sc.items.iter().find(|i| &i.id == id)).cloned().collect();
        if v.len() != ids.len() || v.is_empty() { Err("有的项目不在这次扫描里，请重新扫描".into()) } else { Ok(v) }
    }

    pub fn clean_items(&self, v: &[Item], by: &str, on: &(dyn Fn(Value) + Sync)) -> Result<Receipt, String> {
        let _g = self.busy.try_lock().map_err(|_| "正在执行另一次清理")?;
        let r = delete::clean(&self.ctx, v, by, &|id, st, n, of| on(json!({"ev": "item", "item": id, "state": st, "files": n, "of": of})))?;
        // 清掉的从这次扫描里去掉，界面不会再列出来
        let gone: Vec<&str> = r.entries.iter().filter(|e| matches!(e.state, delete::State::Freed | delete::State::InTrash)).map(|e| e.id.as_str()).collect();
        let mut g = self.st.write().unwrap();
        if let Some(sc) = g.take() {
            let items = sc.items.iter().filter(|i| !gone.contains(&i.id.as_str())).cloned().collect();
            *g = Some(Arc::new(Scanned { tree: sc.tree.clone(), items, projects: sc.projects.clone(), unknown: sc.unknown.clone(), offered: Mutex::new(sc.offered.lock().unwrap().clone()), stale: AtomicBool::new(true) }));
        }
        Ok(r)
    }

    fn with_ai<T>(&self, on: &(dyn Fn(Value) + Sync), f: impl FnOnce(&Llm, &World, &Scanned) -> Result<T, String>) -> Result<T, String> {
        let sc = self.scanned()?;
        let gate = |label: &str, body: &Value| {
            let n = self.next.fetch_add(1, Relaxed);
            let (tx, rx) = channel();
            self.asks.lock().unwrap().insert(n, tx);
            on(json!({"ev": "ai_preview", "ask": n, "label": label, "body": serde_json::to_string_pretty(body).unwrap_or_default()}));
            rx.recv_timeout(std::time::Duration::from_secs(600)).unwrap_or(false)
        };
        let l = Llm::new(&self.ctx, Config::load(&self.ctx), &gate)?;
        let (total, avail, _) = sys::volume(&self.ctx.home).map_err(|e| e.to_string())?;
        let w = World::new(&self.ctx.home, &sc.items, &sc.projects, (total, avail));
        f(&l, &w, &sc)
    }
    /// 一个位置要发给模型的元数据，和规则库里对应的清理项。受保护的位置不给
    fn unknown_at<'a>(&self, sc: &'a Scanned, p: &Path) -> Result<(Unknown, Option<&'a Item>), String> {
        let id = sc.tree.find(p).ok_or("这次扫描里没有这个位置")?;
        let rel = p.strip_prefix(&self.ctx.home).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
        if guard::protected_rel(&rel) == Some(guard::Why::Tree) { return Err("受保护的位置，不会把它的信息发出去".into()); }
        let n = &sc.tree.nodes[id as usize];
        let mut names: Vec<String> = n.kids.iter().map(|&k| sc.tree.nodes[k as usize].name.to_string()).collect();
        names.truncate(14);
        Ok((Unknown { path: p.to_path_buf(), size: n.total, newest: n.newest, entries: n.kids.len(), names }, sc.items.iter().find(|i| p.starts_with(&i.path))))
    }
    fn with_world<T>(&self, f: impl FnOnce(&World) -> T) -> Result<T, String> {
        let sc = self.scanned()?;
        let (total, avail, _) = sys::volume(&self.ctx.home).map_err(|e| e.to_string())?;
        Ok(f(&World::new(&self.ctx.home, &sc.items, &sc.projects, (total, avail))))
    }

    /// 磁盘被改动过，这次扫描的数字不再保证是最新的
    fn touched(&self) {
        if let Ok(sc) = self.scanned() { sc.stale.store(true, Relaxed); }
    }
    /// AI 助手的对话记录：只存在本机，超过保留天数的在读写时清掉。文件坏了就当作没有记录
    fn chat(&self) -> Vec<Value> {
        let keep = sys::now() - Config::load(&self.ctx).chat_days.clamp(1, 365) as i64 * 86400;
        self.ctx.load::<Vec<Value>>("chat.json").into_iter().filter(|m| m["id"].is_string() && m["at"].as_i64().is_some_and(|t| t >= keep)).collect()
    }

    fn offer(&self, sc: &Scanned, paths: impl Iterator<Item = String>, o: Origin) {
        sc.offered.lock().unwrap().extend(paths.map(|p| (p, o)));
    }

    pub fn handle(&self, q: &Value, on: &(dyn Fn(Value) + Sync)) -> R {
        let ctx = &self.ctx;
        let ok = |v: &dyn erased::S| v.v();
        match s(q, "cmd")? {
            "hello" => {
                let (total, avail, used) = sys::volume(&ctx.home).map_err(|e| e.to_string())?;
                Ok(json!({"home": ctx.home, "data": ctx.data, "sandbox": ctx.is_sandbox(), "total": total, "avail": avail, "used": used, "fda": has_fda(&ctx.home), "recovered": delete::recover(ctx), "has_key": llm::key::get(ctx).is_some(), "config": Config::load(ctx)}))
            }
            "volume" => sys::volume(&ctx.home).map(|(t, a, u)| json!({"total": t, "avail": a, "used": u})).map_err(|e| e.to_string()),
            "scan" => self.scan(q["personal"].as_bool().unwrap_or(false), q["background"].as_bool().unwrap_or(false), on),
            "cancel" => { self.pg.lock().unwrap().cancel.store(true, Relaxed); Ok(Value::Null) }
            "estimate" => {
                let ids = list(q, "ids");
                if ids.is_empty() { return Ok(json!({"free": 0, "occ": 0, "now": 0, "later": 0, "avail": sys::volume(&ctx.home).map(|v| v.1).unwrap_or(0)})); }
                let v = self.pick(&ids)?;
                let f = |k: bool| measure::freeable(v.iter().filter(|i| i.immediate == k && i.free > 0).map(|i| &i.m));
                let all = measure::freeable(v.iter().filter(|i| i.free > 0).map(|i| &i.m));
                Ok(json!({"free": all, "occ": v.iter().map(|i| i.occ).sum::<u64>(), "now": f(true), "later": all.saturating_sub(f(true)), "avail": sys::volume(&ctx.home).map(|v| v.1).unwrap_or(0)}))
            }
            // 动手前的预演：把每一项会不会被拦下先告诉用户
            "check" => Ok(json!(self.pick(&list(q, "ids"))?.iter().map(|i| json!({"id": i.id, "why": delete::precheck(ctx, i).err()})).collect::<Vec<_>>())),
            "clean" => ok(&self.clean_items(&self.pick(&list(q, "ids"))?, q["by"].as_str().unwrap_or("你"), on)?),
            "receipts" => ok(&delete::receipts(ctx)),
            "put_back" => { self.touched(); ok(&delete::put_back(ctx, s(q, "receipt")?)?) }
            "empty" => {
                let _g = self.busy.try_lock().map_err(|_| "正在执行另一次清理")?;
                ok(&delete::empty(ctx, s(q, "receipt")?, &|id, st, n, of| on(json!({"ev": "item", "item": id, "state": st, "files": n, "of": of})))?)
            }
            "map" => {
                let sc = self.scanned()?;
                let p = q["path"].as_str().filter(|p| !p.is_empty()).map(PathBuf::from).unwrap_or_else(|| ctx.home.clone());
                let (total, nodes) = find::map(&sc.tree, &p).ok_or("这次扫描里没有这个位置，请重新扫描")?;
                let mut v = json!(nodes);
                // 着色用：每块属于哪一类、能不能清
                for (n, o) in nodes.iter().zip(v.as_array_mut().unwrap()) {
                    let np = Path::new(&n.path);
                    let it = if n.path.is_empty() { None } else { sc.items.iter().find(|i| np.starts_with(&i.path)).or_else(|| sc.items.iter().filter(|i| i.path.starts_with(np)).max_by_key(|i| i.occ).filter(|i| i.occ * 2 > n.size)) };
                    o["tier"] = json!(it.map(|i| match i.tier { Tier::Safe if i.stage == 1 => "zero", Tier::Safe => "rebuild", _ => "confirm" }));
                    o["cat"] = json!(it.map(|i| i.category.clone()));
                    o["item"] = json!(it.filter(|i| i.path == np).map(|i| &i.id));
                    let inside: Vec<&Item> = if n.path.is_empty() { vec![] } else { sc.items.iter().filter(|i| i.path.starts_with(np)).collect() };
                    o["free"] = json!(measure::freeable(inside.iter().filter(|i| i.free > 0).map(|i| &i.m)));
                }
                Ok(json!({"path": p, "total": total, "nodes": v}))
            }
            "big" => {
                let sc = self.scanned()?;
                let v = find::big(&sc.tree, &ctx.home, 200);
                self.offer(&sc, v.iter().map(|f| f.path.clone()), Origin::Scan);
                ok(&v)
            }
            "dups" => {
                let sc = self.scanned()?;
                let pg = Arc::new(scan::Progress::default());
                *self.pg.lock().unwrap() = pg.clone();
                let v = find::dups(&sc.tree, &ctx.home, &pg);
                self.offer(&sc, v.iter().flat_map(|g| g.files.iter().map(|f| f.path.clone())), Origin::Scan);
                ok(&v)
            }
            "apps" => {
                let sc = self.scanned()?;
                let v = find::apps(&sc.tree, &ctx.home, !ctx.is_sandbox());
                self.offer(&sc, v.iter().filter(|a| !a.apple && !a.running).flat_map(|a| a.leftovers.iter().map(|l| l.0.clone()).chain([a.path.clone()])), Origin::App);
                ok(&v)
            }
            "trash_picked" => {
                let sc = self.scanned()?;
                let of = sc.offered.lock().unwrap().clone();
                let mut v = vec![];
                for p in list(q, "paths") {
                    let o = *of.get(&p).ok_or_else(|| format!("{p} 不在刚才列出的内容里"))?;
                    v.push(items::picked(Path::new(&p), if o == Origin::App { "uninstall" } else { "picked" }, if o == Origin::App { "应用卸载" } else { "挑选的文件" }, o)?);
                }
                drop(sc);
                if v.is_empty() { return Err("没有选中内容".into()); }
                // 一组重复文件不允许全部删掉
                for g in q["groups"].as_array().into_iter().flatten() {
                    let g: Vec<&str> = g.as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
                    if g.len() > 1 && g.iter().all(|p| v.iter().any(|i| i.path == Path::new(p))) { return Err("每组重复文件至少要留一份".into()); }
                }
                ok(&self.clean_items(&v, q["by"].as_str().unwrap_or("你"), on)?)
            }
            "organize" => ok(&find::organize(&ctx.home)),
            "organize_apply" => {
                let want = list(q, "paths");
                // 目的地由引擎重新算，不接受界面传来的
                let mv: Vec<(PathBuf, PathBuf)> = find::organize(&ctx.home).into_iter().filter(|m| want.iter().any(|w| Path::new(w) == m.from)).map(|m| (m.from, m.to)).collect();
                if mv.is_empty() { return Err("没有可以移动的文件".into()); }
                self.touched();
                ok(&delete::organize(ctx, &mv)?)
            }
            "rules" => Ok(json!({"learned": self.user_rules(), "builtin": rules::defaults(), "file": ctx.file("rules.yaml")})),
            "learn" => {
                let sc = self.scanned()?;
                let p = PathBuf::from(s(q, "path")?);
                if !sc.unknown.iter().any(|u| p.starts_with(&u.path)) { return Err("只能给刚才列出的目录写规则".into()); }
                let r = ai::learn(&ctx.home, &p, q["why"].as_str().unwrap_or("你确认过可以清理"))?;
                let mut v = self.user_rules();
                v.retain(|x| x.id != r.id);
                v.push(r.clone());
                self.save_rules(&v)?;
                ok(&r)
            }
            "forget" => {
                let mut v = self.user_rules();
                v.retain(|x| x.id != q["rule"]);
                self.save_rules(&v).map(|_| Value::Null)
            }
            "autos" => ok(&ctx.load::<Vec<Auto>>("automations.json")),
            "auto_save" => {
                let mut a: Auto = serde_json::from_value(q["auto"].clone()).map_err(|e| format!("规则格式不对：{e}"))?;
                a.check()?;
                let mut v: Vec<Auto> = ctx.load("automations.json");
                if a.id.is_empty() {
                    a.id = format!("a{}-{}", sys::now(), v.len());
                    // 新规则必须先试运行
                    a.dry_run = true;
                }
                match v.iter_mut().find(|x| x.id == a.id) {
                    Some(x) => {
                        // 没有试运行过，不能直接转正
                        if x.dry_run && !a.dry_run && x.last_run == 0 { return Err("先试运行一次，看过结果再正式启用".into()); }
                        *x = a.clone();
                    }
                    None => v.push(a.clone()),
                }
                ctx.save("automations.json", &v)?;
                ok(&a)
            }
            "auto_delete" => {
                let mut v: Vec<Auto> = ctx.load("automations.json");
                v.retain(|x| x.id != q["auto_id"]);
                ctx.save("automations.json", &v).map(|_| Value::Null)
            }
            "auto_due" => {
                let (wd, h) = local(sys::now());
                ok(&ctx.load::<Vec<Auto>>("automations.json").into_iter().filter(|a| a.enabled && auto::time_due(a, sys::now(), wd, h)).map(|a| a.id).collect::<Vec<_>>())
            }
            "auto_run" => self.auto_run(s(q, "auto_id")?, q["confirmed"].as_bool().unwrap_or(false), on),
            "config" => Ok(json!({"config": Config::load(ctx), "has_key": llm::key::get(ctx).is_some(), "key_saved": llm::key::saved(ctx).is_some(), "usage": llm::usage(ctx)})),
            "config_set" => {
                let mut c: Config = serde_json::from_value(q["config"].clone()).map_err(|e| format!("设置格式不对：{e}"))?;
                c.check()?;
                let old = Config::load(ctx);
                c.caps = if old.same_api(&c) { old.caps } else { Default::default() };
                ctx.save("config.json", &c)?;
                ok(&c)
            }
            "key_set" => llm::key::set(ctx, s(q, "key")?).map(|_| Value::Null),
            "key_clear" => llm::key::clear(ctx).map(|_| Value::Null),
            "key_keep" => llm::key::keep(ctx).map(|_| Value::Null),
            "ai_test" => {
                let c = Config::load(ctx);
                if !c.enabled { return Err("AI 是关着的，先打开再测试".into()); }
                let caps = llm::probe(ctx, &c, &|s| on(json!({"ev": "test_step", "step": s})))?;
                // 测试要十几秒，期间设置可能被改过，不能用旧的盖回去
                let mut now = Config::load(ctx);
                if !now.same_api(&c) { return Err("测试期间改了接口设置，请重新测试".into()); }
                now.caps = caps;
                ctx.save("config.json", &now)?;
                ok(&now.caps)
            }
            "ai_models" => {
                let c: Config = serde_json::from_value(q["config"].clone()).map_err(|e| format!("设置格式不对：{e}"))?;
                if !c.enabled { return Err("AI 是关着的，先打开再获取".into()); }
                llm::models(ctx, &c).map_err(|e| e.text().to_string()).and_then(|v| ok(&v))
            }
            "ai_plan" => {
                if !Config::load(ctx).caps.tools { return Err("先在「设置 → AI 模型」里测试接口；规划需要模型支持工具调用".into()); }
                let goal = s(q, "goal")?.to_string();
                self.with_ai(on, |l, w, _| ai::plan(l, w, &goal, &|k, t| on(json!({"ev": "ai_step", "kind": k, "text": t})))).and_then(|p| ok(&p))
            }
            // AI 助手的结构化回答。只读扫描结果、出文字和按钮；这里没有任何删除的出口
            "ai_answer" => {
                let say = |k: &str, t: &str| on(json!({"ev": "ai_step", "kind": k, "text": t}));
                match q["kind"].as_str().unwrap_or("ask") {
                    "ask" => {
                        if !Config::load(ctx).caps.tools { return Err("先在「设置 → AI 模型」里测试接口；规划需要模型支持工具调用".into()); }
                        let goal = s(q, "goal")?.to_string();
                        self.with_ai(on, |l, w, sc| answer::ask(l, &Facts::new(w, &sc.tree, ctx, sc.unknown.len(), sc.stale.load(Relaxed)), &goal, &say)).and_then(|a| ok(&a))
                    }
                    "classify" => self.with_ai(on, |l, w, sc| {
                        let v = ai::classify(l, w, &sc.unknown)?;
                        Ok(answer::classified(&Facts::new(w, &sc.tree, ctx, sc.unknown.len(), sc.stale.load(Relaxed)), &v, "规则库不认识的目录是什么？"))
                    }).and_then(|a| ok(&a)),
                    "explain" => {
                        let p = PathBuf::from(s(q, "path")?);
                        self.with_ai(on, |l, w, sc| {
                            let (u, known) = self.unknown_at(sc, &p)?;
                            let rule = known.map(|i| format!("规则库认为这是「{}」：{}", i.group_name, i.why));
                            let t = ai::explain(l, w, &u, rule.as_deref())?;
                            let name = p.to_string_lossy().replacen(&*ctx.home.to_string_lossy(), "~", 1);
                            Ok(answer::explained(&Facts::new(w, &sc.tree, ctx, sc.unknown.len(), sc.stale.load(Relaxed)), &p, u.size, &t, known, &format!("「{name}」是什么？")))
                        }).and_then(|a| ok(&a))
                    }
                    k => Err(format!("不认识的回答类型 {k}")),
                }
            }
            // 按条件列文件，不经过模型。「去看大文件」带着 AI 回答里的条件来
            "find" => {
                let sc = self.scanned()?;
                let mut qy: find::Query = serde_json::from_value(q["query"].clone()).map_err(|e| format!("查找条件不对：{e}"))?;
                qy.name_contains.clear();
                let v: Vec<FileRow> = find::query(&sc.tree, &ctx.home, &qy);
                self.offer(&sc, v.iter().map(|f| f.path.clone()), Origin::Scan);
                Ok(json!({"query": qy, "files": v}))
            }
            "chat_load" => {
                let v = self.chat();
                // 过期的不只是不显示，要从文件里真的去掉
                if ctx.file("chat.json").exists() && ctx.load::<Vec<Value>>("chat.json").len() != v.len() { ctx.save("chat.json", &v)?; }
                Ok(json!({"days": Config::load(ctx).chat_days, "messages": v}))
            }
            "chat_put" => {
                let m = &q["msg"];
                let id = m["id"].as_str().ok_or("消息缺少编号")?;
                if m["at"].as_i64().is_none() { return Err("消息缺少时间".into()); }
                let mut v = self.chat();
                match v.iter_mut().find(|x| x["id"] == id) { Some(x) => *x = m.clone(), None => v.push(m.clone()) }
                let n = v.len().saturating_sub(400);
                ctx.save("chat.json", &v[n..].to_vec()).map(|_| Value::Null)
            }
            "chat_clear" => match std::fs::remove_file(ctx.file("chat.json")) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()), _ => Ok(Value::Null) },
            "ai_analyze" => {
                let a = self.with_ai(on, |l, w, _| ai::analyze(l, w))?;
                // 存不下也不能丢掉已经花钱得到的结果，照样给出来，只是说明没存上
                if let Err(e) = ctx.save(ai::Analysis::FILE, &a) { on(json!({"ev": "note", "text": format!("分析结果没能保存，重启后要重新分析：{e}")})); }
                self.with_world(|w| a.now(w)).and_then(|a| ok(&a))
            }
            // 上次的分析，按现在的扫描结果核对过；不联网，没配 AI 也能看
            "ai_advice" => match ctx.load::<Option<ai::Analysis>>(ai::Analysis::FILE) {
                Some(a) => self.with_world(|w| a.now(w)).and_then(|a| if a.items.is_empty() { Ok(Value::Null) } else { ok(&a) }),
                None => Ok(Value::Null),
            },
            "ai_classify" => self.with_ai(on, |l, w, sc| ai::classify(l, w, &sc.unknown)),
            "ai_explain" => {
                let p = PathBuf::from(s(q, "path")?);
                self.with_ai(on, |l, w, sc| {
                    let (u, known) = self.unknown_at(sc, &p)?;
                    let rule = known.map(|i| format!("规则库认为这是「{}」：{}", i.group_name, i.why));
                    ai::explain(l, w, &u, rule.as_deref())
                }).map(|t| json!(t))
            }
            "ai_rule" => { let a = s(q, "text")?.to_string(); self.with_ai(on, |l, w, _| ai::draft_rule(l, w, &a)).map(|(a, u)| json!({"auto": a, "unclear": u})) }
            "ai_find" => {
                let a = s(q, "text")?.to_string();
                self.with_ai(on, |l, _, sc| {
                    let qy = ai::draft_query(l, &a)?;
                    let v: Vec<FileRow> = find::query(&sc.tree, &ctx.home, &qy);
                    self.offer(sc, v.iter().map(|f| f.path.clone()), Origin::Scan);
                    Ok(json!({"query": qy, "files": v}))
                })
            }
            "ai_change" => { let d = q["change"].clone(); self.with_ai(on, |l, w, _| ai::explain_change(l, w, &d)).map(|t| json!(t)) }
            "ai_reply" => {
                if let Some(tx) = q["ask"].as_u64().and_then(|n| self.asks.lock().unwrap().remove(&n)) { let _ = tx.send(q["send"].as_bool().unwrap_or(false)); }
                Ok(Value::Null)
            }
            "ai_log" => {
                let t = std::fs::read_to_string(ctx.file("ai-log.jsonl")).unwrap_or_default();
                Ok(Value::Array(t.lines().rev().take(100).filter_map(|l| serde_json::from_str(l).ok()).collect()))
            }
            "ai_log_clear" => match std::fs::remove_file(ctx.file("ai-log.jsonl")) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()), _ => Ok(Value::Null) },
            c => Err(format!("不认识的命令 {c}")),
        }
    }

    fn auto_run(&self, id: &str, confirmed: bool, on: &(dyn Fn(Value) + Sync)) -> R {
        let mut v: Vec<Auto> = self.ctx.load("automations.json");
        let a = v.iter_mut().find(|a| a.id == id).ok_or("找不到这条规则")?;
        let sc = self.scanned()?;
        let avail = sys::volume(&self.ctx.home).map_err(|e| e.to_string())?.1;
        let d = auto::decide(a, &sc.items, avail);
        drop(sc);
        let mut receipt = Value::Null;
        let clean = a.action == auto::Do::Clean && d.due && !a.dry_run && (!d.ask || confirmed);
        a.last_result = if !d.due { if d.why.is_empty() { "没有符合条件的内容".into() } else { d.why.clone() } }
            else if a.dry_run { format!("试运行：会清 {} 项，约 {}", d.ids.len(), items::gb(d.free)) }
            else if a.action != auto::Do::Clean { format!("有 {} 项可以清，约 {}", d.ids.len(), items::gb(d.free)) }
            else if !clean { format!("等你确认：{} 项，约 {}", d.ids.len(), items::gb(d.free)) }
            else {
                let r = self.clean_items(&self.pick(&d.ids)?, &format!("自动化 · {}", a.name), on)?;
                let t = format!("已释放 {}", items::gb(r.freed));
                receipt = json!(r);
                t
            };
        a.last_run = sys::now();
        let (res, dry) = (a.last_result.clone(), a.dry_run);
        self.ctx.save("automations.json", &v)?;
        Ok(json!({"decision": d, "result": res, "dry_run": dry, "receipt": receipt, "needs_confirm": d.due && !dry && d.ask && !confirmed}))
    }
}

fn local(t: i64) -> (u8, u8) {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    (if tm.tm_wday == 0 { 7 } else { tm.tm_wday as u8 }, tm.tm_hour as u8)
}

mod erased {
    pub trait S {
        fn v(&self) -> Result<serde_json::Value, String>;
    }
    impl<T: serde::Serialize> S for T {
        fn v(&self) -> Result<serde_json::Value, String> {
            serde_json::to_value(self).map_err(|e| e.to_string())
        }
    }
}

/// 从标准输入读请求，直到界面退出（输入关闭）。
pub fn serve(ctx: Ctx) {
    use std::io::{BufRead, Write};
    let out: Out = Arc::new(|v: Value| {
        let mut o = std::io::stdout().lock();
        let _ = writeln!(o, "{v}");
        let _ = o.flush();
    });
    let e = Arc::new(Engine::new(ctx));
    for l in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(q) = serde_json::from_str::<Value>(&l) else { continue };
        let (e, out) = (e.clone(), out.clone());
        std::thread::spawn(move || {
            let id = q["id"].clone();
            let on = |mut v: Value| { v["id"] = id.clone(); out(v) };
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| e.handle(&q, &on))).unwrap_or_else(|_| Err("引擎内部出错，这一步没有完成".into()));
            out(match r { Ok(d) => json!({"id": id, "ok": true, "data": d}), Err(x) => json!({"id": id, "ok": false, "error": x}) });
        });
    }
    // 界面退出时如果正在清理，等它收尾，不留半截
    drop(e.busy.lock());
}

/// MCP 服务：给编码助手用。只有只读工具和 propose_plan，没有清理命令。
pub fn mcp(ctx: Ctx) {
    use std::io::{BufRead, Write};
    let e = Engine::new(ctx);
    for l in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(q) = serde_json::from_str::<Value>(&l) else { continue };
        if q.get("id").is_none() { continue; }
        let r = mcp_handle(&e, &q);
        let mut o = std::io::stdout().lock();
        let _ = writeln!(o, "{}", match r { Ok(v) => json!({"jsonrpc": "2.0", "id": q["id"], "result": v}), Err((c, m)) => json!({"jsonrpc": "2.0", "id": q["id"], "error": {"code": c, "message": m}}) });
        let _ = o.flush();
    }
}

pub fn mcp_handle(e: &Engine, q: &Value) -> Result<Value, (i32, String)> {
    match q["method"].as_str().unwrap_or("") {
        "initialize" => Ok(json!({"protocolVersion": q["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"), "capabilities": {"tools": {}}, "serverInfo": {"name": "tengpan", "version": env!("CARGO_PKG_VERSION")}, "instructions": "查看这台 Mac 上哪些内容可以清理。propose_plan 只做校验，不会删除；清理要用户在腾盘里确认。"})),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": ai::tools().iter().map(|t| json!({"name": t.name, "description": t.desc, "inputSchema": t.schema, "annotations": {"readOnlyHint": true, "destructiveHint": false}})).collect::<Vec<_>>()})),
        "tools/call" => {
            let n = q["params"]["name"].as_str().unwrap_or("").to_string();
            let ts = ai::tools();
            let t = ts.iter().find(|t| t.name == n).ok_or((-32602, "没有这个工具".to_string()))?;
            let a = if q["params"]["arguments"].is_object() { q["params"]["arguments"].clone() } else { json!({}) };
            let run = || -> Result<Value, String> {
                llm::conform(&t.schema, &a, "")?;
                if e.st.read().unwrap().is_none() { e.scan(false, false, &|_| {})?; }
                let sc = e.scanned()?;
                let (total, avail, _) = sys::volume(&e.ctx.home).map_err(|e| e.to_string())?;
                Ok(ai::run_tool(&World::new(&e.ctx.home, &sc.items, &sc.projects, (total, avail)), &n, &a))
            };
            Ok(match run() { Ok(v) => json!({"content": [{"type": "text", "text": v.to_string()}], "isError": false}), Err(x) => json!({"content": [{"type": "text", "text": x}], "isError": true}) })
        }
        _ => Err((-32601, "不支持的方法".into())),
    }
}
