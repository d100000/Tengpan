//! 服务协议、自动化、找大户、文件整理、MCP。
mod common;
use common::*;
use serde_json::{json, Value};
use tengpan::{auto::*, find, rules::Tier, serve::{mcp_handle, Engine}};

const Q: &(dyn Fn(Value) + Sync) = &|_| {};
fn call(e: &Engine, v: Value) -> Result<Value, String> {
    e.handle(&v, Q)
}

#[test]
fn full_cycle_over_protocol() {
    let s = Sb::new();
    s.node_project("shop");
    s.file("Library/Caches/com.demo.tool/x", 500);
    let e = Engine::new(s.ctx.clone());
    assert!(call(&e, json!({"cmd": "clean", "ids": ["x"]})).is_err(), "没扫描不能清");
    let o = call(&e, json!({"cmd": "scan"})).unwrap();
    let ids: Vec<Value> = o["items"].as_array().unwrap().iter().map(|i| i["id"].clone()).collect();
    assert_eq!(ids.len(), 2);
    let est = call(&e, json!({"cmd": "estimate", "ids": ids})).unwrap();
    assert!(est["now"].as_u64().unwrap() > 0 && est["later"].as_u64().unwrap() >= 500 * 1024);
    assert!(call(&e, json!({"cmd": "clean", "ids": ["/etc/passwd"]})).is_err(), "只认编号，不认路径");
    let ev = std::sync::Mutex::new(0);
    let r = e.handle(&json!({"cmd": "clean", "ids": ids}), &|_| *ev.lock().unwrap() += 1).unwrap();
    assert!(*ev.lock().unwrap() >= 2);
    assert!(r["freed"].as_u64().unwrap() > 0 && r["in_trash"].as_u64().unwrap() > 0);
    assert!(call(&e, json!({"cmd": "clean", "ids": ids})).is_err(), "清过的不能再清一次");
    assert!(call(&e, json!({"cmd": "map"})).is_ok(), "清理后空间地图仍然可用");
    let id = r["id"].as_str().unwrap();
    assert_eq!(call(&e, json!({"cmd": "put_back", "receipt": id})).unwrap()["in_trash"], 0);
    assert!(s.p("Library/Caches/com.demo.tool/x").exists() && !s.p("shop/node_modules").exists());
}

#[test]
fn saved_advice_comes_back_after_restart() {
    let s = Sb::new();
    s.file("Library/Caches/com.demo.tool/x", 500);
    let e = Engine::new(s.ctx.clone());
    assert!(call(&e, json!({"cmd": "ai_advice"})).unwrap().is_null(), "没分析过");
    let o = call(&e, json!({"cmd": "scan"})).unwrap();
    let i = &o["items"][0];
    let saved = json!({"at": 1000, "summary": "总体", "first": "", "keep": "", "habit": "", "skipped": [], "items": [{"id": i["id"], "verdict": "可以清", "reason": "r", "occ": i["occ"], "idle_days": i["idle_days"], "warn": i["warn"], "blocked": false}]});
    s.ctx.save("advice.json", &saved).unwrap();
    // 新开一个引擎等于重启；AI 没有启用也能看到
    let e = Engine::new(s.ctx.clone());
    assert!(call(&e, json!({"cmd": "ai_advice"})).is_err(), "没扫描就没法核对");
    call(&e, json!({"cmd": "scan"})).unwrap();
    let a = call(&e, json!({"cmd": "ai_advice"})).unwrap();
    assert_eq!((a["at"].as_i64(), a["summary"].as_str(), a["items"][0]["verdict"].as_str()), (Some(1000), Some("总体"), Some("要你确认")), "规则拿不准的，带回来也不能放行");
    // 清掉之后不再列出
    call(&e, json!({"cmd": "clean", "ids": [i["id"]]})).unwrap();
    assert!(call(&e, json!({"cmd": "ai_advice"})).unwrap().is_null());
    // 文件坏了当作没分析过，不影响使用
    std::fs::write(s.ctx.file("advice.json"), "{坏").unwrap();
    assert!(call(&e, json!({"cmd": "ai_advice"})).unwrap().is_null());
}

fn rule(sc: Vec<Scope>) -> Auto {
    Auto { id: "a".into(), name: "n".into(), trigger: Trigger::Weekly, weekday: 5, hour: 20, free_below_gb: 0.0, scope: sc, action: Do::Clean, ask_above_gb: 10.0, never_touch: vec![], enabled: true, dry_run: false, last_run: 0, last_result: String::new() }
}

#[test]
fn automation_respects_limits() {
    let s = Sb::new();
    s.node_project("active");
    s.node_project("keepme");
    s.file("Library/Caches/go-build/a", 100);
    s.file("Library/Caches/com.demo.tool/x", 100);
    let mut v = s.items();
    for i in v.iter_mut() {
        if i.name.contains("keepme") { i.idle_days = Some(30); }
    }
    let ids = |a: &Auto, v: &[tengpan::items::Item]| decide(a, v, 5_000_000_000).ids.len();
    assert_eq!(ids(&rule(vec![Scope::ZeroCost]), &v), 1);
    assert_eq!(ids(&rule(vec![Scope::Rebuildable]), &v), 1, "7 天内动过的项目不碰");
    let mut a = rule(vec![Scope::Rebuildable]);
    a.never_touch = vec!["KeepMe".into()];
    assert_eq!(ids(&a, &v), 0);
    assert!(v.iter().any(|i| i.tier == Tier::Confirm), "「需确认」的永远不进自动化");
    let mut a = rule(vec![Scope::ZeroCost]);
    a.free_below_gb = 3.0;
    assert!(!decide(&a, &v, 5_000_000_000).due, "空间没低于阈值不动");
    a.free_below_gb = 0.0;
    a.ask_above_gb = 0.0;
    assert!(decide(&a, &v, 1).ask);
    // 超过硬上限时一定要问，规则改不动
    for i in v.iter_mut().filter(|i| i.group == "go-build") { i.m.private = MAX_BYTES + 1; }
    a.ask_above_gb = 9999.0;
    assert!(decide(&a, &v, 1).ask);
}

#[test]
fn automation_schedule() {
    let a = rule(vec![Scope::ZeroCost]);
    let now = 10_000_000;
    assert!(time_due(&a, now, 5, 21) && !time_due(&a, now, 5, 19) && !time_due(&a, now, 4, 21));
    assert!(!time_due(&Auto { last_run: now - 3600, ..a.clone() }, now, 5, 21), "同一天不重复");
    assert!(!time_due(&Auto { trigger: Trigger::Manual, ..a }, now, 5, 21));
}

#[test]
fn new_automation_must_dry_run_first() {
    let s = Sb::new();
    s.file("Library/Caches/go-build/a", 100);
    let e = Engine::new(s.ctx.clone());
    call(&e, json!({"cmd": "scan"})).unwrap();
    let mut a = json!(rule(vec![Scope::ZeroCost]));
    a["id"] = json!("");
    let mut a = call(&e, json!({"cmd": "auto_save", "auto": a})).unwrap();
    assert_eq!(a["dry_run"], true);
    a["dry_run"] = json!(false);
    assert!(call(&e, json!({"cmd": "auto_save", "auto": a})).is_err());
    let r = call(&e, json!({"cmd": "auto_run", "auto_id": a["id"], "confirmed": true})).unwrap();
    assert!(r["result"].as_str().unwrap().starts_with("试运行") && s.p("Library/Caches/go-build/a").exists());
}

#[test]
fn duplicates_need_identical_content() {
    let s = Sb::new();
    let a = s.file("docs/a.mp4", 3000);
    std::fs::copy(&a, s.p("docs/b.mp4")).unwrap();
    let mut b = std::fs::read(&a).unwrap();
    b[1_500_000] ^= 1; // 大小和头尾都一样，只有中间不同
    std::fs::write(s.p("docs/c.mp4"), b).unwrap();
    std::fs::hard_link(&a, s.p("docs/d.mp4")).unwrap();
    let t = s.scan();
    let d = find::dups(&t, &s.ctx.home, &Default::default());
    assert_eq!((d.len(), d[0].files.len()), (1, 2), "只有内容完全相同才算，硬链接不算");
}

#[test]
fn cannot_trash_every_copy_or_unlisted_paths() {
    let s = Sb::new();
    let a = s.file("docs/a.mp4", 3000);
    std::fs::write(s.p("docs/b.mp4"), std::fs::read(&a).unwrap()).unwrap();
    let e = Engine::new(s.ctx.clone());
    call(&e, json!({"cmd": "scan"})).unwrap();
    let d = call(&e, json!({"cmd": "dups"})).unwrap();
    let ps: Vec<Value> = d[0]["files"].as_array().unwrap().iter().map(|f| f["path"].clone()).collect();
    assert!(call(&e, json!({"cmd": "trash_picked", "paths": ps, "groups": [ps]})).unwrap_err().contains("至少要留一份"));
    assert!(call(&e, json!({"cmd": "trash_picked", "paths": [s.p("docs")]})).is_err(), "没列出过的路径不收");
    let r = call(&e, json!({"cmd": "trash_picked", "paths": [ps[1]], "groups": [ps]})).unwrap();
    assert_eq!(r["entries"][0]["state"], "in_trash");
    assert!(std::path::Path::new(ps[0].as_str().unwrap()).exists());
}

#[test]
fn organize_moves_and_restores() {
    let s = Sb::new();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 86400);
    for n in ["Downloads/a.pdf", "Downloads/b.zip", "Downloads/today.pdf", "Downloads/x.crdownload"] {
        let p = s.file(n, 4);
        if !n.contains("today") { std::fs::File::options().write(true).open(p).unwrap().set_modified(old).unwrap(); }
    }
    s.text("Downloads/压缩包/b.zip", "原来就有的");
    let e = Engine::new(s.ctx.clone());
    let m = call(&e, json!({"cmd": "organize"})).unwrap();
    let ps: Vec<Value> = m.as_array().unwrap().iter().map(|x| x["from"].clone()).collect();
    assert_eq!(ps.len(), 2, "今天动过的和没下完的不碰");
    let r = call(&e, json!({"cmd": "organize_apply", "paths": ps})).unwrap();
    assert!(s.p("Downloads/文档/a.pdf").exists());
    assert!(s.p("Downloads/b.zip").exists(), "目标已有同名文件时不覆盖");
    call(&e, json!({"cmd": "put_back", "receipt": r["id"]})).unwrap();
    assert!(s.p("Downloads/a.pdf").exists());
}

#[test]
fn uninstall_only_accepts_apps_and_exact_leftovers() {
    use tengpan::guard::{bundle_id_ok, check_app};
    let s = Sb::new();
    s.text("Applications/Demo.app/Contents/Info.plist", "x");
    s.text("Library/Preferences/com.demo.app.plist", "x");
    s.text("Library/Application Support/Demo/x", "x");
    let ok = |p: &str| check_app(&s.ctx.home, &s.p(p)).is_ok();
    assert!(ok("Applications/Demo.app") && ok("Library/Preferences/com.demo.app.plist"));
    assert!(!ok("Library/Application Support/Demo"), "只按编号精确匹配，不按名字猜");
    assert!(!ok("Applications/Demo.app/Contents") && !ok("Library/Preferences"));
    assert!(!bundle_id_ok("com.apple.finder") && !bundle_id_ok("demo") && !bundle_id_ok("a..b") && !bundle_id_ok("../x.y.z/"));
}

#[test]
fn sandbox_never_touches_real_apps() {
    let s = Sb::new();
    s.text("Applications/Demo.app/Contents/Info.plist", "x");
    let e = Engine::new(s.ctx.clone());
    call(&e, json!({"cmd": "scan"})).unwrap();
    let v = call(&e, json!({"cmd": "apps"})).unwrap();
    let ps: Vec<&str> = v.as_array().unwrap().iter().map(|a| a["path"].as_str().unwrap()).collect();
    assert_eq!(ps, [s.p("Applications/Demo.app").to_str().unwrap()]);
    // 就算绕过列表直接交给删除入口，也会被拒绝（路径是编的，不指向真实应用）
    let mut it = tengpan::items::picked(&s.p("Applications/Demo.app"), "uninstall", "应用卸载", tengpan::items::Origin::App).unwrap();
    it.path = "/Applications/Tengpan-No-Such-App.app".into();
    let r = s.clean(&[it]);
    assert_eq!(r.entries[0].state, tengpan::delete::State::Skipped);
    assert!(r.entries[0].note.contains("测试模式"), "{}", r.entries[0].note);
}

#[test]
fn places_that_raise_system_prompts_are_skipped() {
    use tengpan::serve::skipped;
    let h = std::path::Path::new("/Users/x");
    let s = skipped(h, false, false);
    for p in ["Music", "Movies/TV", "Pictures", "Library/Containers", "Library/Mail", "Desktop", "Documents", "Downloads"] { assert!(s.contains_key(&h.join(p)), "{p}"); }
    let s = skipped(h, false, true);
    assert!(!s.contains_key(&h.join("Downloads")) && s.contains_key(&h.join("Music")), "用户允许后只多读桌面、文稿和下载");
    assert!(skipped(h, true, false).is_empty(), "有完全磁盘访问时全部读取");
}

#[test]
fn mcp_is_read_only() {
    let s = Sb::new();
    s.file("Library/Caches/go-build/a", 30_000);
    let e = Engine::new(s.ctx.clone());
    let ls = mcp_handle(&e, &json!({"method": "tools/list"})).unwrap();
    let names: Vec<&str> = ls["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["list_items", "disk_status", "project_activity", "running_apps", "propose_plan"]);
    let c = |n: &str, a: Value| mcp_handle(&e, &json!({"method": "tools/call", "params": {"name": n, "arguments": a}}));
    let v = c("list_items", json!({})).unwrap();
    let items: Value = serde_json::from_str(v["content"][0]["text"].as_str().unwrap()).unwrap();
    c("propose_plan", json!({"items": [{"id": items[0]["id"], "reason": "x"}]})).unwrap();
    assert!(s.p("Library/Caches/go-build/a").exists());
    assert!(c("clean", json!({})).is_err());
    assert_eq!(c("list_items", json!({"tier": "全部"})).unwrap()["isError"], true);
}

fn du(p: &std::path::Path) -> u64 {
    let o = std::process::Command::new("/usr/bin/du").args(["-skx"]).arg(p).output().unwrap();
    String::from_utf8_lossy(&o.stdout).split_whitespace().next().unwrap().parse::<u64>().unwrap() * 1024
}

#[test]
fn sizes_match_system_du() {
    let s = Sb::new();
    s.node_project("shop");
    let a = s.file("Library/Caches/com.demo.tool/x", 700);
    // 硬链接只算一次，稀疏文件只算真正写了的
    std::fs::hard_link(&a, s.p("Library/Caches/com.demo.tool/y")).unwrap();
    std::fs::File::create(s.p("Library/Caches/com.demo.tool/sparse")).unwrap().set_len(1 << 30).unwrap();
    std::os::unix::fs::symlink("/System", s.p("Library/Caches/com.demo.tool/link")).unwrap();
    let e = Engine::new(s.ctx.clone());
    let o = call(&e, json!({"cmd": "scan"})).unwrap();
    let its = o["items"].as_array().unwrap();
    assert_eq!(its.len(), 2);
    for i in its {
        let (got, real) = (i["occ"].as_u64().unwrap(), du(std::path::Path::new(i["path"].as_str().unwrap())));
        assert!(got.abs_diff(real) <= 4096, "{}：{got} 和 du 的 {real} 对不上", i["path"]);
    }
    for n in call(&e, json!({"cmd": "map"})).unwrap()["nodes"].as_array().unwrap() {
        let p = n["path"].as_str().unwrap_or("");
        if p.is_empty() || p.ends_with("/Library") { continue } // 应用自己的数据目录在扫描后才写入
        assert!(n["size"].as_u64().unwrap().abs_diff(du(std::path::Path::new(p))) <= 4096, "{p}");
    }
}

#[test]
fn blocked_items_are_not_counted_and_nesting_is_explained() {
    let s = Sb::new();
    s.node_project("shop");
    let d = s.p("shop");
    s.text("shop/.gitignore", "node_modules\n.claude\n");
    git(&d, &["init"]);
    git(&d, &["add", "."]);
    git(&d, &["commit", "-m", "a"]);
    git(&d, &["worktree", "add", "-b", "wt", ".claude/worktrees/wt"]);
    s.file("shop/.claude/worktrees/wt/node_modules/big/index.js", 25_000);
    let e = Engine::new(s.ctx.clone());
    let o = call(&e, json!({"cmd": "scan"})).unwrap();
    let w = |o: &Value| o["items"].as_array().unwrap().iter().find(|i| i["group"] == "worktree").cloned().unwrap();
    assert!(w(&o)["free_note"].as_str().unwrap_or("").contains("单独列出"), "{}", w(&o));
    let sum = |o: &Value, t: &str| o["items"].as_array().unwrap().iter().filter(|i| i["tier"] == t && i["block"].is_null()).map(|i| i["occ"].as_u64().unwrap()).sum::<u64>();
    s.text("shop/.claude/worktrees/wt/new.txt", "还没提交");
    let o = call(&e, json!({"cmd": "scan"})).unwrap();
    assert!(!w(&o)["block"].is_null(), "有未提交的改动要拦下");
    assert_eq!(o["tiers"]["confirm"], sum(&o, "confirm"), "不能清的不算进合计");
    assert_eq!(o["tiers"]["zero"].as_u64().unwrap() + o["tiers"]["rebuild"].as_u64().unwrap(), sum(&o, "safe"));
}

#[test]
fn volume_numbers_match_df() {
    let (total, avail, used) = tengpan::sys::volume(std::path::Path::new("/")).unwrap();
    let own = tengpan::sys::volume_own_used(std::path::Path::new("/System/Volumes/Data")).unwrap();
    let o = std::process::Command::new("/bin/df").args(["-k", "/System/Volumes/Data"]).output().unwrap();
    let t = String::from_utf8_lossy(&o.stdout).into_owned();
    let f: Vec<u64> = t.lines().nth(1).unwrap().split_whitespace().skip(1).take(3).map(|x| x.parse::<u64>().unwrap() * 1024).collect();
    let near = |a: u64, b: u64| a.abs_diff(b) < 500_000_000; // 两次读取之间磁盘会有少量变化
    assert!(near(total, f[0]) && near(own, f[1]) && near(avail, f[2]), "{total} {own} {avail} 对 {f:?}");
    assert!(own <= used);
}
