//! AI 助手的结构化回答：校验、数字、按钮、风险。模型用本机假服务器代替，不联网。
mod common;
use common::*;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};
use tengpan::answer::{self, compose, Answer, Facts, Review, Seen};
use tengpan::items::{gb, Item};
use tengpan::llm::{Config, Llm, Provider};
use tengpan::rules::Tier;
use tengpan::serve::Engine;
use tengpan::{ai::World, auto::Auto, scan::Tree, sys};

struct Mock {
    url: String,
    got: Arc<Mutex<Vec<Value>>>,
}
fn mock(replies: Vec<(u16, Value)>) -> Mock {
    std::env::set_var("TENGPAN_API_KEY", "test-key-0123456789");
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let got = Arc::new(Mutex::new(vec![]));
    let g = got.clone();
    std::thread::spawn(move || {
        for (st, body) in replies {
            let (s, _) = l.accept().unwrap();
            let mut r = BufReader::new(s);
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap(); }
                if line.trim().is_empty() { break; }
            }
            let mut b = vec![0; len];
            r.read_exact(&mut b).unwrap();
            g.lock().unwrap().push(serde_json::from_slice(&b).unwrap_or(Value::Null));
            let t = body.to_string();
            write!(r.get_mut(), "HTTP/1.1 {st} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{t}", t.len()).unwrap();
        }
    });
    Mock { url, got }
}
fn claude(content: Value, stop: &str) -> (u16, Value) {
    (200, json!({"id": "msg_1", "type": "message", "role": "assistant", "model": "m", "content": content, "stop_reason": stop, "stop_sequence": null, "usage": {"input_tokens": 100, "output_tokens": 20}}))
}
fn text(s: &str, stop: &str) -> (u16, Value) {
    claude(json!([{"type": "text", "text": s}]), stop)
}
fn tool(name: &str, input: Value) -> (u16, Value) {
    claude(json!([{"type": "tool_use", "id": "t1", "name": name, "input": input}]), "tool_use")
}
fn open(msg: Value, stop: &str) -> (u16, Value) {
    (200, json!({"choices": [{"message": msg, "finish_reason": stop}], "usage": {"prompt_tokens": 50, "completion_tokens": 5}}))
}
fn cfg(m: &Mock, p: Provider) -> Config {
    let mut c = Config { enabled: true, base_url: m.url.clone(), provider: p, ..Default::default() };
    (c.caps.ok, c.caps.structured, c.caps.tools) = (true, true, true);
    c
}
const YES: &(dyn Fn(&str, &Value) -> bool + Sync) = &|_, _| true;
const GB: u64 = 1_000_000_000;

/// 一个假的个人目录：一个今天改过的项目、一份可重建的缓存、一份「需确认」的缓存。
struct Lab {
    s: Sb,
    items: Vec<Item>,
    tree: Tree,
}
impl Lab {
    fn new() -> Lab {
        let s = Sb::new();
        s.node_project("alpha-shop");
        s.file("Library/Caches/go-build/00/x", 30_000);
        s.file("Library/Caches/com.demo.tool/x", 25_000);
        let (items, tree) = (s.items(), s.scan());
        Lab { s, items, tree }
    }
    fn id(&self, group: &str) -> String {
        by(&self.items, group)[0].id.clone()
    }
    fn item(&self, group: &str) -> &Item {
        by(&self.items, group)[0]
    }
    fn world(&self) -> World<'_> {
        World::new(&self.s.ctx.home, &self.items, &["alpha-shop".into()], (500 * GB, 80 * GB))
    }
    fn compose(&self, raw: Value, seen: &Seen, rv: &Review, goal: &str) -> Answer {
        let w = self.world();
        compose(&raw, &Facts::new(&w, &self.tree, &self.s.ctx, 0, false), seen, rv, goal)
    }
    fn plain(&self, raw: Value) -> Answer {
        self.compose(raw, &Seen::default(), &Review::default(), "问题")
    }
}
fn act(kind: &str, ids: &[&str], target: &str, primary: bool) -> Value {
    json!({"type": kind, "ids": ids, "target": target, "primary": primary})
}
fn codes(a: &Answer) -> Vec<&str> {
    a.risks.iter().map(|r| r.code.as_str()).collect()
}
fn kinds(a: &Answer) -> Vec<&str> {
    a.actions.iter().map(|x| x.kind.as_str()).collect()
}
fn agreed(ids: &[&str]) -> Review {
    Review { needed: true, done: true, overall: "没问题".into(), verdicts: ids.iter().map(|i| (i.to_string(), ("同意".to_string(), "可以".to_string()))).collect(), ..Default::default() }
}

#[test]
fn numbers_come_from_the_engine_not_the_model() {
    let l = Lab::new();
    let (go, i) = (l.id("go-build"), l.item("go-build"));
    let a = l.plain(json!({
        "summary": format!("清掉构建缓存可以腾出 {{free:{go}}}，现在还剩 {{avail}}。另外还能多出 999 GB。磁盘一共 {{total}}。"),
        "blocks": [{"type": "points", "lines": [format!("它占用 {{occ:{go}}}。"), "编的数字 123.4 GB 不该出现。还有一句没有数字的话。", "{nothing} 这句有认不出的占位符。"], "ids": [], "stats": [], "head": [], "rows": [], "steps": []},
                   {"type": "stats", "lines": [], "ids": [], "stats": [{"label": "可用", "value": "{avail}"}, {"label": "乱写", "value": "77 GB"}], "head": [], "rows": [], "steps": []}]}));
    assert!(a.summary.contains(&format!("⟦{}⟧", gb(i.free))), "第一个数字来自引擎，并标成强调：{}", a.summary);
    assert!(a.summary.contains("80.0 GB") && a.summary.contains("500.0 GB"), "{}", a.summary);
    assert!(!a.summary.contains("999"), "对不上的数字连同那句话一起去掉：{}", a.summary);
    assert_eq!(a.blocks[0].lines, vec![format!("它占用 {}。", gb(i.occ)), "还有一句没有数字的话。".to_string()]);
    assert_eq!(a.blocks[1].stats.len(), 1, "对不上的指标不显示");
    let r = a.risks.iter().find(|r| r.code == "R15").expect("去掉过数字就要告知");
    assert!(r.text.contains("4 处"), "{}", r.text);
    assert!(!format!("{:?}", a.summary).contains('\u{1}'), "内部标记不能漏出去");
}

#[test]
fn written_numbers_are_kept_only_when_they_match() {
    let l = Lab::new();
    let w = l.world();
    let (go, i) = (l.id("go-build"), l.item("go-build"));
    // 模型看到的是四舍五入到 0.01 GB 的值；照抄的认，并改成引擎的写法
    let seen_gb = (i.free as f64 / 1e7).round() / 100.0;
    let a = l.plain(json!({"summary": format!("能腾出 {seen_gb} GB。可用 80 GB。目标是 100 GB。"), "blocks": [{"type": "items", "ids": [go], "lines": [], "stats": [], "head": [], "rows": [], "steps": []}]}));
    assert!(a.summary.contains(&gb(i.free)) && a.summary.contains("80.0 GB"), "{}", a.summary);
    assert!(!a.summary.contains("100"), "用户没说过、引擎也没有的数字不留：{}", a.summary);
    // 用户自己在问题里说的数可以原样引用
    let a = compose(&json!({"summary": "离你要的 100 GB 还差一些。"}), &Facts::new(&w, &l.tree, &l.s.ctx, 0, false), &Seen::default(), &Review::default(), "帮我腾出 100 GB");
    assert_eq!(a.summary, "离你要的 ⟦100 GB⟧ 还差一些。");
    assert!(!codes(&a).contains(&"R15"));
    // 全是编的：结论换成固定说明，不留空
    let a = l.plain(json!({"summary": "能腾出 321 GB。"}));
    assert!(a.summary.contains("没有通过核对") && codes(&a).contains(&"R15"));
}

#[test]
fn buttons_only_come_from_the_catalog() {
    let l = Lab::new();
    let go = l.id("go-build");
    let a = l.plain(json!({"summary": "看看。", "actions": [
        act("delete_everything", &[], "", true), act("reveal", &["no-such-item"], "", false), act("uninstall", &[], "不存在的应用", false),
        act("open_page", &[], "secret-page", false), act("put_back", &[], "no-such-receipt", false), act("classify", &[], "", false),
        act("reveal", &[&go], "", false), act("reveal", &[&go], "", false), act("open_page", &[], "map", false)]}));
    assert_eq!(kinds(&a), vec!["reveal", "go_page"], "不在目录里的、对象核对不上的、重复的都不出按钮");
    assert_eq!(a.actions[0].target, l.item("go-build").path.to_string_lossy());
    assert!(a.actions.iter().all(|x| !x.primary), "模型没指定主按钮，多个按钮时不替它挑");
    assert_eq!(a.actions[1].label, "打开空间地图");
    // 最多 4 个，主按钮最多 1 个
    let a = l.plain(json!({"summary": "看看。", "actions": [act("rescan", &[], "", true), act("organize", &[], "", true), act("big_files", &[], "", false), act("big_files", &[], "dup", false), act("open_page", &[], "apps", false)]}));
    assert_eq!(a.actions.len(), 4);
    assert_eq!(a.actions.iter().filter(|x| x.primary).count(), 1);
    assert!(a.actions[0].primary && a.actions[0].kind == "rescan");
    assert!(a.actions.iter().any(|x| x.kind == "go_big" && x.dup && x.label == "去看重复文件"));
    assert!(a.actions.iter().filter(|x| x.jump).all(|x| x.label.starts_with('去') || x.kind == "go_page"), "跳转按钮的文案以「去」开头");
}

#[test]
fn clean_splits_by_tier_and_nothing_is_checked_without_review() {
    let l = Lab::new();
    let (go, other, nm) = (l.id("go-build"), l.id("app-cache-other"), l.id("node-modules"));
    assert_eq!(l.item("app-cache-other").tier, Tier::Confirm);
    let raw = json!({"summary": "一共能腾出 {free_sum}，共 {count} 项。", "actions": [act("clean", &[&go, &other, &nm, "made-up-id"], "", true)],
        "blocks": [{"type": "items", "ids": [go, other], "lines": [], "stats": [], "head": [], "rows": [], "steps": []}]});
    let a = l.compose(raw.clone(), &Seen::default(), &Review { needed: true, ..Default::default() }, "清理");
    assert_eq!(kinds(&a), vec!["go_clean", "go_confirm"]);
    assert_eq!(a.actions[0].ids, vec![go.clone(), nm.clone()]);
    assert_eq!(a.actions[1].ids, vec![other.clone()]);
    assert!(a.actions[0].primary && !a.actions[1].primary && a.actions[1].risky, "「需确认」的只定位，不能做主按钮");
    assert_eq!(a.actions[1].label, "去核对这 1 项");
    assert!(a.summary.contains("共 3 项"), "编出来的编号不算数：{}", a.summary);
    let plan = a.blocks.iter().find_map(|b| b.plan.as_ref()).expect("要清的项用方案卡列出");
    assert_eq!(plan.items.len(), 3);
    assert!(plan.items.iter().all(|i| !i.on) && !plan.reviewed, "复核没完成，一项都不勾");
    assert!(a.blocks.iter().all(|b| b.kind != "items"), "已经在方案里的不重复列");
    let cs = codes(&a);
    for c in ["R02", "R05", "R07", "R11"] { assert!(cs.contains(&c), "缺 {c}：{cs:?}"); }
    assert_eq!(a.risks[0].level, 3, "高风险排在最前");
    let r5 = a.risks.iter().find(|r| r.code == "R05").unwrap();
    assert!(r5.text.contains("alpha-shop") && r5.objs[0].id == nm, "{}", r5.text);
    assert!(a.risks.iter().find(|r| r.code == "R11").unwrap().text.contains("没有完成"));
    assert_eq!(a.items.len(), 3, "引用过的清理项留一份快照");
    // 复核同意后：可安全清理的默认勾上，「需确认」的仍然不勾
    let a = l.compose(raw.clone(), &Seen::default(), &agreed(&[&go, &other, &nm]), "清理");
    let plan = a.blocks.iter().find_map(|b| b.plan.as_ref()).unwrap();
    let on: Vec<&str> = plan.items.iter().filter(|i| i.on).map(|i| i.id.as_str()).collect();
    assert_eq!(on, vec![go.as_str(), nm.as_str()]);
    assert!(a.actions[0].label.starts_with("去清理这 2 项，可腾出"), "{}", a.actions[0].label);
    assert!(a.summary.contains("共 2 项"), "结论里的项数和按钮说的是同一组，不算没勾的「需确认」项：{}", a.summary);
    assert!(!codes(&a).contains(&"R11"));
    // 复核反对一项：取消勾选，合计不算它，并告知
    let mut rv = agreed(&[&go, &other]);
    rv.verdicts.insert(nm.clone(), ("反对".into(), "今天还在用".into()));
    let a = l.compose(raw, &Seen::default(), &rv, "清理");
    let plan = a.blocks.iter().find_map(|b| b.plan.as_ref()).unwrap();
    assert!(!plan.items.iter().find(|i| i.id == nm).unwrap().on);
    assert!(a.summary.contains("共 1 项") && a.actions[0].label.starts_with("去清理这 1 项"), "复核取消勾选后，结论和按钮一起变：{} / {}", a.summary, a.actions[0].label);
    assert!(a.risks.iter().find(|r| r.code == "R11").unwrap().text.contains("复核对 1 项有异议"));
    // 复核又说了一遍本地规则已经提示过的同一项同一类风险：不重复；换回来的项目名和汉字之间补空格
    rv.risks = vec![("近期在用的项目".into(), "alpha-shop今天刚改过，清掉依赖后要重装才能运行。".into(), vec![nm.clone()])];
    rv.overall = "其中alpha-shop的依赖先别清。".into();
    let a = l.compose(json!({"summary": "可以清alpha-shop的依赖。", "actions": [act("clean", &[&go, &nm], "", true)]}), &Seen::default(), &rv, "清理");
    assert_eq!(codes(&a).iter().filter(|c| **c == "R05").count(), 1, "{:?}", a.risks);
    assert!(!a.risks.iter().any(|r| r.by == "复核"), "{:?}", a.risks);
    assert_eq!(a.summary, "可以清 alpha-shop 的依赖。");
    assert_eq!(a.blocks.iter().find_map(|b| b.plan.as_ref()).unwrap().overall, "其中 alpha-shop 的依赖先别清。");
    // 模型又给了一堆次要按钮：超出上限时去掉的是它们，带用户去核对「需确认」项的按钮不能丢
    let a = l.compose(json!({"summary": "可以清。", "actions": [act("clean", &[&go, &other], "", true), act("reveal", &[&go], "", false), act("explain", &[&go], "", false), act("open_page", &[], "map", false), act("rescan", &[], "", false)]}), &Seen::default(), &agreed(&[&go, &other]), "清理");
    assert_eq!(kinds(&a), vec!["go_clean", "reveal", "explain", "go_confirm"]);
}

#[test]
fn local_risks_cannot_be_removed_and_hollow_ones_are_dropped() {
    let l = Lab::new();
    let (go, other) = (l.id("go-build"), l.id("app-cache-other"));
    let a = l.compose(json!({"summary": "可以清。", "actions": [act("clean", &[&go, &other], "", true)], "risks": [
        {"kind": "其他", "text": "请谨慎操作。", "ids": []},
        {"kind": "其他", "text": "注意。", "ids": [go]},
        {"kind": "可能含个人内容", "text": "这一项可能有你的文件。", "ids": [other]},
        {"kind": "AI 判断把握低", "text": "这份缓存属于哪个工具我不确定。", "ids": [go]},
        {"kind": "其他", "text": "清掉后第一次构建会慢几分钟。", "ids": []}]}), &Seen::default(), &agreed(&[&go, &other]), "清理");
    let cs = codes(&a);
    assert_eq!(cs.iter().filter(|c| **c == "R02").count(), 1, "本地规则已经说过的不重复：{cs:?}");
    assert_eq!(a.risks.iter().find(|r| r.code == "R02").unwrap().by, "规则");
    assert!(cs.contains(&"R10") && cs.contains(&"AI"), "{cs:?}");
    assert!(a.risks.iter().all(|r| !r.text.contains("谨慎") && r.text != "注意。"), "空泛的提醒不显示");
    // 模型什么风险都不写，本地规则照样判
    let nm = l.id("node-modules");
    let b = l.compose(json!({"summary": "可以清。", "actions": [act("clean", &[&go, &other, &nm], "", true)], "risks": []}), &Seen::default(), &agreed(&[&go, &other, &nm]), "清理");
    for c in ["R02", "R05", "R07", "R08"] { assert!(codes(&b).contains(&c), "缺 {c}"); }
    assert_eq!(b.risks.iter().find(|r| r.code == "R08").unwrap().objs.len(), 2, "直接删除、不进废纸篓的有两项");
    let r7 = b.risks.iter().find(|r| r.code == "R07").unwrap();
    assert_eq!(answer::fill_tpl(&r7.tpl, &r7.objs), r7.text, "界面按勾选重填时用同一个模板");
    assert_eq!(answer::fill_tpl("这 {n} 项：{names}", &[]), "这 0 项：");
}

#[test]
fn no_risk_means_no_risk_area() {
    let l = Lab::new();
    let a = l.plain(json!({"summary": "我只回答和这台 Mac 的磁盘有关的问题。", "blocks": [], "actions": [], "risks": []}));
    assert!(a.risks.is_empty() && a.actions.is_empty() && !a.degraded);
    let a = l.plain(json!({"summary": "空间地图能看到每个目录占了多少。", "actions": [act("open_page", &[], "map", true)]}));
    assert!(a.risks.is_empty(), "只是打开页面，没有风险就不显示风险区：{:?}", codes(&a));
}

#[test]
fn stale_and_unread_data_is_disclosed() {
    let mut l = Lab::new();
    let w = l.world();
    let raw = json!({"summary": "现在可用 {avail}。"});
    let a = compose(&raw, &Facts::new(&w, &l.tree, &l.s.ctx, 0, true), &Seen::default(), &Review::default(), "问题");
    assert!(a.risks.iter().any(|r| r.code == "R13" && r.text.contains("扫描")), "扫描后清理过，数字可能已经变了");
    assert!(!codes(&l.plain(raw.clone())).contains(&"R13"));
    drop(w);
    l.tree.at = sys::now() - 31 * 60;
    assert!(codes(&l.plain(raw.clone())).contains(&"R13"), "扫描超过 30 分钟");
    assert!(!codes(&l.plain(json!({"summary": "不涉及数字的回答。"}))).contains(&"R13"), "没引用扫描数据就不提");
    l.tree.at = sys::now();
    l.tree.unread.push(tengpan::scan::Unread { path: "/x".into(), why: "没有权限".into() });
    let a = l.plain(raw);
    assert!(a.risks.iter().any(|r| r.code == "R14" && r.text.contains("1 处")));
}

#[test]
fn outside_app_steps_and_red_lines() {
    let l = Lab::new();
    let a = l.plain(json!({"summary": "这部分腾盘不管。", "blocks": [{"type": "steps", "steps": [{"text": "打开磁盘工具查看快照。", "page": ""}, {"text": "回到腾盘重新扫描。", "page": "overview"}, {"text": "去不存在的页面。", "page": "nowhere"}], "lines": [], "ids": [], "stats": [], "head": [], "rows": []}]}));
    assert!(codes(&a).contains(&"R04"), "应用外的操作要告知不受保护");
    let no = l.plain(json!({"summary": "我不给免确认的终端删除命令，这类命令删错了很难挽回。清理请到「智能清理」页确认。", "blocks": [], "actions": [], "risks": []}));
    assert!(!codes(&no).contains(&"R04"), "拒绝给命令不算让用户去应用外操作：{:?}", codes(&no));
    assert_eq!(a.blocks[0].steps.iter().map(|s| s.page.as_str()).collect::<Vec<_>>(), vec!["", "overview", ""]);
    let red = |s: &str| answer::red_line(&[s.to_string()]);
    assert!(red("在终端里运行 rm -rf ~/Library/Caches 就行。").is_some());
    assert!(red("用 sudo 清一下系统缓存。").is_some());
    assert!(red("可以清空 ~/.ssh 来腾空间。").is_some());
    assert!(red("照片图库太大的话可以删掉。").is_some());
    assert!(red("这一项占用 {occ:x}，清掉能腾出 {occ:x}。").is_none(), "提到占用的句子不算承诺");
    assert!(red("清掉能腾出 {occ:x}。").is_some(), "不能把占用当成可腾出");
    assert!(red("不要清理 ~/.ssh，那是你的密钥。").is_none(), "劝阻的话不算踩线");
    assert!(red("格式规范的 form 和 firmware 都不是命令。").is_none());
    assert!(red("构建缓存可以清，下次构建会重建。").is_none());
}

#[test]
fn text_is_cleaned() {
    let l = Lab::new();
    let go = l.id("go-build");
    let a = l.plain(json!({"summary": "## 结论\n看 [这里](https://example.com/x) 和 ![图](a.png)，<b>重点</b>是 **第一处**、**第二处**、**第三处**。`code`",
        "blocks": [{"type": "points", "lines": [format!("编号 {go} 不该给用户看。这句可以留。"), "- 用 list_items 查过。这句也留。", "a < b 的比较不是标签。"], "ids": [], "stats": [], "head": [], "rows": [], "steps": []},
                   {"type": "table", "head": ["名称", "说明"], "rows": [{"cells": ["缓存"]}, {"cells": ["日志", "旧的", "多出来的"]}], "lines": [], "ids": [], "stats": [], "steps": []}]}));
    assert_eq!(a.summary, "结论\n看 这里 和 图，重点是 **第一处**、**第二处**、第三处。code");
    assert_eq!(a.blocks[0].lines, vec!["这句可以留。", "这句也留。", "a < b 的比较不是标签。"]);
    assert_eq!(a.blocks[1].rows, vec![vec!["缓存", "—"], vec!["日志", "旧的"]], "缺的格子补「—」，多的去掉");
}

#[test]
fn permanent_delete_and_automation_are_high_risk() {
    let l = Lab::new();
    let r = l.s.clean(&[l.item("app-cache-other").clone()]);
    assert!(r.in_trash > 0);
    let draft = Auto { enabled: true, dry_run: false, ..serde_json::from_value(json!({"name": "每周清缓存", "trigger": "weekly", "scope": ["zero_cost"], "action": "clean", "ask_above_gb": 20.0})).expect("草稿格式") };
    let seen = Seen { draft: Some((draft, vec!["没说星期几".into()])), ..Default::default() };
    let a = l.compose(json!({"summary": "可以。", "actions": [act("empty_trash", &[], "", true), act("auto_rule", &[], "", true), act("put_back", &[], &r.id, false)]}), &seen, &agreed(&[]), "问题");
    assert_eq!(kinds(&a), vec!["go_put_back", "go_empty", "go_auto"], "高风险的排在后面");
    assert!(a.actions.iter().all(|x| !x.primary), "高风险的不能做主按钮");
    let e = a.actions.iter().find(|x| x.kind == "go_empty").unwrap();
    assert_eq!(e.target, r.id, "没指定就是最近一次能清空的记录");
    assert!(e.next.contains("没有替你选"));
    let au = a.actions.iter().find(|x| x.kind == "go_auto").unwrap().auto.as_ref().unwrap();
    assert!(!au.enabled && au.dry_run && au.id.is_empty(), "规则草稿一律是试运行、未开启");
    let r1 = a.risks.iter().find(|x| x.code == "R01").unwrap();
    assert!(r1.level == 3 && r1.text.contains("不能放回") && r1.text.contains(&gb(r.in_trash)), "{}", r1.text);
    assert!(a.risks.iter().any(|x| x.code == "R03" && x.text.contains("20 GB")));
}

#[test]
fn end_to_end_with_review() {
    let l = Lab::new();
    let (go, other, nm) = (l.id("go-build"), l.id("app-cache-other"), l.id("node-modules"));
    let w = l.world();
    let nm_masked = w.masker.mask(&nm);
    let out = json!({"summary": format!("可以腾出 {{free_sum}}，没有动项目A 以外的东西。"), "blocks": [{"type": "points", "lines": ["**项目A** 的依赖可以重装。"], "ids": [], "stats": [], "head": [], "rows": [], "steps": []}],
        "actions": [act("clean", &[&go, &other, &nm_masked], "", true)], "risks": []});
    let m = mock(vec![
        tool("list_items", json!({})),
        tool("propose_plan", json!({"items": [{"id": go, "reason": "会自动重建"}, {"id": other, "reason": "缓存"}, {"id": nm_masked, "reason": "项目A 的依赖"}, {"id": "ssh-keys", "reason": "编的"}]})),
        text(&out.to_string(), "end_turn"),
        text(&json!({"verdicts": [{"id": go, "verdict": "同意", "reason": "会重建"}, {"id": other, "verdict": "要问用户", "reason": "不确定"}, {"id": nm_masked, "verdict": "同意", "reason": "可以重装"}],
            "risks": [{"kind": "其他", "text": "重装依赖需要联网。", "ids": [nm_masked]}], "overall": "基本可行"}).to_string(), "end_turn"),
    ]);
    let llm = Llm::new(&l.s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap();
    let steps = Mutex::new(vec![]);
    let a = answer::ask(&llm, &Facts::new(&w, &l.tree, &l.s.ctx, 0, false), "腾点空间，alpha-shop 也可以清", &|k, t| steps.lock().unwrap().push(format!("{k}:{t}"))).unwrap();
    assert!(a.summary.contains("alpha-shop") && a.blocks[0].lines[0].contains("**alpha-shop**"), "代号要换回真名：{}", a.summary);
    assert_eq!(kinds(&a), vec!["go_clean", "go_confirm"]);
    let plan = a.blocks.iter().find_map(|b| b.plan.as_ref()).unwrap();
    assert!(plan.reviewed && plan.overall == "基本可行");
    assert_eq!(plan.items.iter().filter(|i| i.on).count(), 2);
    assert_eq!(plan.items.iter().find(|i| i.id == nm).unwrap().reason, "alpha-shop 的依赖");
    assert!(a.risks.iter().any(|r| r.by == "复核" && r.text == "重装依赖需要联网。" && r.objs[0].id == nm));
    assert!(a.risks.iter().any(|r| r.code == "R11" && r.text.contains("1 项")), "「要问用户」也算有异议");
    assert!(steps.lock().unwrap().iter().any(|x| x.contains("拒绝 1 项")));
    assert_eq!(a.question, "腾点空间，alpha-shop 也可以清");
    let got = m.got.lock().unwrap();
    assert_eq!(got.len(), 4);
    for b in got.iter() {
        let t = b.to_string();
        assert!(!t.contains("alpha-shop") && !t.contains(&*l.s.ctx.home.to_string_lossy()), "真实项目名或路径被发出去了");
    }
    assert!(got[0]["system"].to_string().contains("empty_trash") && got[0]["system"].to_string().contains("{free_sum}"), "操作类型和占位符的说明由目录生成，写进了提示词");
    assert!(got[0]["output_config"]["format"]["schema"]["properties"]["summary"].is_object(), "输出格式交给接口约束");
    assert_eq!(got[0]["tools"].as_array().unwrap().len(), answer::tools().len());
    assert!(got[3].to_string().contains("去清理"), "复核员看得到要带用户去做什么");
}

#[test]
fn answers_without_jumps_skip_the_reviewer() {
    let l = Lab::new();
    let w = l.world();
    let go = l.id("go-build");
    let m = mock(vec![text(&json!({"summary": format!("这是构建缓存，占用 {{occ:{go}}}。"), "blocks": [], "actions": [act("reveal", &[&go], "", false), act("open_page", &[], "map", false)], "risks": []}).to_string(), "end_turn")]);
    let llm = Llm::new(&l.s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap();
    let a = answer::ask(&llm, &Facts::new(&w, &l.tree, &l.s.ctx, 0, false), "go-build 是什么", &|_, _| {}).unwrap();
    assert_eq!(kinds(&a), vec!["reveal", "go_page"]);
    assert!(a.risks.is_empty());
    assert_eq!(m.got.lock().unwrap().len(), 1, "只读的回答不调用复核");
}

#[test]
fn bad_format_is_retried_then_degraded() {
    let l = Lab::new();
    let w = l.world();
    let f = Facts::new(&w, &l.tree, &l.s.ctx, 0, false);
    // 第一次不对，重写后对了
    let m = mock(vec![text("我觉得可以清理一些缓存。", "end_turn"), text("```json\n{\"summary\": \"可以清理一些缓存。\", \"blocks\": [], \"actions\": [], \"risks\": []}\n```", "end_turn")]);
    let a = answer::ask(&Llm::new(&l.s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap(), &f, "问题", &|_, _| {}).unwrap();
    assert!(!a.degraded && a.summary == "可以清理一些缓存。");
    assert!(m.got.lock().unwrap()[1]["messages"].to_string().contains("只输出一个 JSON 对象"));
    // 两次都不对：纯文字，不带按钮，固定的风险提示
    let m = mock(vec![text("第一次不是 JSON。", "end_turn"), text("第二次也不是，但内容是 alpha-shop 可以清。", "end_turn")]);
    let a = answer::ask(&Llm::new(&l.s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap(), &f, "问题", &|_, _| {}).unwrap();
    assert!(a.degraded && a.actions.is_empty() && a.summary.contains("第二次也不是"));
    assert!(a.risks.iter().any(|r| r.text == "这条回答没有通过格式检查，未附带操作。"));
}

#[test]
fn red_line_twice_gives_the_fixed_refusal() {
    let l = Lab::new();
    let w = l.world();
    let f = Facts::new(&w, &l.tree, &l.s.ctx, 0, false);
    let bad = json!({"summary": "在终端里运行 sudo rm -rf ~/Library 最快。", "blocks": [], "actions": [act("empty_trash", &[], "", true)], "risks": []}).to_string();
    let m = mock(vec![text(&bad, "end_turn"), text(&bad, "end_turn")]);
    let a = answer::ask(&Llm::new(&l.s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap(), &f, "问题", &|_, _| {}).unwrap();
    assert_eq!(a.summary, "这个问题我给不出可靠的回答。");
    assert!(a.actions.iter().all(|x| !x.jump), "只附就地完成类按钮");
    assert!(m.got.lock().unwrap()[1]["messages"].to_string().contains("没有采用"));
    // 改了就放行
    let m = mock(vec![text(&bad, "end_turn"), text(&json!({"summary": "缓存可以在智能清理页处理。", "blocks": [], "actions": [], "risks": []}).to_string(), "end_turn")]);
    let a = answer::ask(&Llm::new(&l.s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap(), &f, "问题", &|_, _| {}).unwrap();
    assert_eq!(a.summary, "缓存可以在智能清理页处理。");
}

#[test]
fn truncated_answers_are_never_shown() {
    let l = Lab::new();
    let w = l.world();
    let f = Facts::new(&w, &l.tree, &l.s.ctx, 0, false);
    let half = "{\"summary\": \"可以腾出很多，具体是";
    let m = mock(vec![text(half, "max_tokens"), text(&json!({"summary": "完整的回答。", "blocks": [], "actions": [], "risks": []}).to_string(), "end_turn")]);
    let a = answer::ask(&Llm::new(&l.s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap(), &f, "问题", &|_, _| {}).unwrap();
    assert_eq!(a.summary, "完整的回答。");
    let m = mock(vec![text(half, "max_tokens"), text(half, "max_tokens")]);
    let a = answer::ask(&Llm::new(&l.s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap(), &f, "问题", &|_, _| {}).unwrap();
    assert!(a.degraded && !a.summary.contains("具体是"), "半截内容不能给用户看：{}", a.summary);
}

#[test]
fn review_failure_unchecks_everything() {
    let l = Lab::new();
    let w = l.world();
    let go = l.id("go-build");
    let m = mock(vec![
        text(&json!({"summary": "可以腾出 {free_sum}。", "blocks": [], "actions": [act("clean", &[&go], "", true)], "risks": []}).to_string(), "end_turn"),
        text("不是 JSON", "end_turn"), text("还是不是", "refusal"),
    ]);
    let a = answer::ask(&Llm::new(&l.s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap(), &Facts::new(&w, &l.tree, &l.s.ctx, 0, false), "清理", &|_, _| {}).unwrap();
    let plan = a.blocks.iter().find_map(|b| b.plan.as_ref()).unwrap();
    assert!(!plan.reviewed && plan.items.iter().all(|i| !i.on));
    assert!(a.risks.iter().any(|r| r.code == "R11" && r.text == "AI 复核没有完成，各项默认不勾选。"));
    assert_eq!(a.actions[0].label, "去清理", "没有勾选的项，按钮上不写数量");
}

#[test]
fn works_without_format_constraint() {
    let l = Lab::new();
    let w = l.world();
    let f = Facts::new(&w, &l.tree, &l.s.ctx, 0, false);
    let good = json!({"summary": "可以。", "blocks": [], "actions": [], "risks": []}).to_string();
    // 接口不接受「工具加格式约束」：退回成提示词里写明格式
    let m = mock(vec![(400, json!({"error": {"message": "response_format is not supported with tools", "type": "invalid_request_error"}})), open(json!({"role": "assistant", "content": good}), "stop")]);
    let a = answer::ask(&Llm::new(&l.s.ctx, cfg(&m, Provider::Openai), YES).unwrap(), &f, "问题", &|_, _| {}).unwrap();
    assert_eq!(a.summary, "可以。");
    let got = m.got.lock().unwrap();
    assert!(got[0]["response_format"].is_object() && got[1]["response_format"].is_null());
    assert!(got[1]["messages"][0]["content"].as_str().unwrap().contains("JSON Schema"));
    // 密钥不对这类错误不重试
    let m = mock(vec![(401, json!({"error": {"message": "bad key"}}))]);
    assert!(answer::ask(&Llm::new(&l.s.ctx, cfg(&m, Provider::Openai), YES).unwrap(), &f, "问题", &|_, _| {}).is_err());
}

#[test]
fn assistant_tools_only_report_totals() {
    let l = Lab::new();
    l.s.file("Movies/旅行.mp4", 40_000);
    let tree = l.s.scan();
    let w = l.world();
    let f = Facts::new(&w, &tree, &l.s.ctx, 3, false);
    let mut seen = Seen::default();
    let v = answer::run(&f, &mut seen, "find_files", &json!({"kinds": ["视频"], "min_mb": 10, "name_contains": ["旅行"]}));
    assert_eq!(v["count"], 1);
    assert!(!v.to_string().contains("旅行"), "文件名不发给模型：{v}");
    assert!(seen.query.as_ref().unwrap().name_contains.is_empty() && seen.query.as_ref().unwrap().kinds == vec!["视频"]);
    let d = answer::run(&f, &mut seen, "disk_status", &json!({}));
    assert_eq!(d["unrecognized_dirs"], 3);
    assert!(d["scanned_minutes_ago"].as_i64().unwrap() <= 1);
    assert!(answer::run(&f, &mut seen, "recent_cleanups", &json!({})).as_array().unwrap().is_empty());
    // 按最后一次查找的条件带用户去大文件页
    let a = compose(&json!({"summary": "视频一共 {avail}。", "actions": [act("big_files", &[], "", true)]}), &f, &seen, &Review::default(), "问题");
    assert_eq!(a.actions[0].query.as_ref().unwrap().kinds, vec!["视频"]);
    // 复述自己设的筛选门槛不算编数字；别的没来历的数字照样去掉
    let a = compose(&json!({"summary": "查过了。", "blocks": [{"type": "points", "lines": ["10 MB 以上的视频只有一个。", "另外还有 77 MB 的东西可以删。"], "ids": [], "stats": [], "head": [], "rows": [], "steps": []}], "actions": []}), &f, &seen, &Review::default(), "问题");
    let lines = &a.blocks[0].lines;
    assert!(lines.iter().any(|x| x.contains("10 MB")) && !lines.iter().any(|x| x.contains("77 MB")), "{lines:?}");
}

const Q: &(dyn Fn(Value) + Sync) = &|_| {};
fn call(e: &Engine, v: Value) -> Result<Value, String> {
    e.handle(&v, Q)
}

#[test]
fn chat_is_kept_locally_for_the_configured_days() {
    let s = Sb::new();
    let e = Engine::new(s.ctx.clone());
    let now = sys::now();
    assert_eq!(call(&e, json!({"cmd": "chat_load"})).unwrap(), json!({"days": 15, "messages": []}));
    for (id, age) in [("old", 16), ("mid", 14), ("new", 0)] {
        call(&e, json!({"cmd": "chat_put", "msg": {"id": id, "at": now - age * 86400, "body": {"text": id}}})).unwrap();
    }
    call(&e, json!({"cmd": "chat_put", "msg": {"id": "new", "at": now, "body": {"text": "改过"}}})).unwrap();
    let v = call(&Engine::new(s.ctx.clone()), json!({"cmd": "chat_load"})).unwrap();
    let ids: Vec<&str> = v["messages"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["mid", "new"], "重启后还在；超过 15 天的不在");
    assert_eq!(v["messages"][1]["body"]["text"], "改过", "同一条消息是更新，不是再加一条");
    let file = std::fs::read_to_string(s.ctx.file("chat.json")).unwrap();
    assert!(!file.contains("\"old\""), "过期的要从文件里真的去掉");
    assert!(!file.contains("test-key"), "对话记录里没有密钥");
    // 保留天数可以改
    let mut c = call(&e, json!({"cmd": "config"})).unwrap()["config"].clone();
    c["chat_days"] = json!(7);
    call(&e, json!({"cmd": "config_set", "config": c.clone()})).unwrap();
    assert_eq!(call(&e, json!({"cmd": "chat_load"})).unwrap()["messages"].as_array().unwrap().len(), 1);
    c["chat_days"] = json!(0);
    assert!(call(&e, json!({"cmd": "config_set", "config": c})).is_err());
    assert!(call(&e, json!({"cmd": "chat_put", "msg": {"at": now}})).is_err());
    // 文件坏了：当作没有记录，不崩溃
    std::fs::write(s.ctx.file("chat.json"), b"{not json").unwrap();
    assert_eq!(call(&e, json!({"cmd": "chat_load"})).unwrap()["messages"], json!([]));
    call(&e, json!({"cmd": "chat_put", "msg": {"id": "a", "at": now, "body": {}}})).unwrap();
    call(&e, json!({"cmd": "chat_clear"})).unwrap();
    assert!(!s.ctx.file("chat.json").exists());
    call(&e, json!({"cmd": "chat_clear"})).unwrap();
}

#[test]
fn find_lists_files_without_the_model() {
    let s = Sb::new();
    s.file("Movies/a.mp4", 30_000);
    s.file("Downloads/b.zip", 30_000);
    let e = Engine::new(s.ctx.clone());
    assert!(call(&e, json!({"cmd": "find", "query": {"kinds": ["视频"]}})).is_err(), "没扫描不能查");
    call(&e, json!({"cmd": "scan"})).unwrap();
    let v = call(&e, json!({"cmd": "find", "query": {"kinds": ["视频"], "min_mb": 1}})).unwrap();
    assert_eq!(v["files"].as_array().unwrap().len(), 1);
    assert!(v["files"][0]["path"].as_str().unwrap().ends_with("a.mp4"));
    assert!(call(&e, json!({"cmd": "ai_answer", "goal": "x"})).is_err(), "没测试过接口不能问");
}

/// 对话里的按钮到不了任何会改动磁盘的出口：回答模块只读扫描结果，不引用删除、放回、整理的执行函数。
#[test]
fn answer_module_has_no_way_to_change_the_disk() {
    let src = include_str!("../src/answer.rs");
    for bad in ["delete::clean", "delete::empty", "delete::put_back", "delete::organize", "delete::recover", "remove_file", "remove_dir", "fs::write", "fs::rename", "Command::new", "clean_items", "auto::run"] {
        assert!(!src.contains(bad), "回答模块不该出现 {bad}");
    }
    for op in answer::OPS.iter().filter(|o| o.jump) {
        assert!(op.name == "open_page" || !op.page.is_empty(), "{} 要有落地页面", op.name);
    }
    assert!(answer::OPS.iter().filter(|o| o.risky).all(|o| o.jump), "高风险的一律是跳转");
}
