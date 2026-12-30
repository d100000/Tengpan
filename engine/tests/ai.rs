//! AI 层：用本机假服务器代替模型，不联网。
mod common;
use common::*;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};
use tengpan::{ai::{self, Masker, World}, llm::{self, Config, Llm, Provider, Send}, rules};

/// 按顺序吐出准备好的回复，并记下收到的请求。
struct Mock {
    url: String,
    got: Arc<Mutex<Vec<(String, Value)>>>,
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
            let (mut head, mut len) = (String::new(), 0usize);
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap(); }
                if line.trim().is_empty() { break; }
                head += &line;
            }
            let mut b = vec![0; len];
            r.read_exact(&mut b).unwrap();
            g.lock().unwrap().push((head, serde_json::from_slice(&b).unwrap_or(Value::Null)));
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
fn open(msg: Value, stop: &str) -> (u16, Value) {
    (200, json!({"choices": [{"message": msg, "finish_reason": stop}], "usage": {"prompt_tokens": 50, "completion_tokens": 5}}))
}
fn cfg(m: &Mock, p: Provider) -> Config {
    let mut c = Config { enabled: true, base_url: m.url.clone(), provider: p, ..Default::default() };
    (c.caps.ok, c.caps.structured, c.caps.tools) = (true, true, true);
    c
}
const YES: &(dyn Fn(&str, &Value) -> bool + Sync) = &|_, _| true;

#[test]
fn mask_hides_names_and_restores_them() {
    let m = Masker::new(std::path::Path::new("/Users/zhangsan"), &["secret-app".into(), "secret".into(), "ppt".into()], &["fix-login".into()]);
    let t = m.mask("/Users/zhangsan/work/secret-app/.claude/worktrees/fix-login 和 secret/target、a.pptx、ppt/x zhangsan");
    for bad in ["zhangsan", "secret", "fix-login"] { assert!(!t.contains(bad), "{t}"); }
    assert!(t.contains("a.pptx"), "短名字不能误伤别的词：{t}");
    assert!(m.unmask(&t).contains("work/secret-app/.claude/worktrees/fix-login"));
}

#[test]
fn many_projects_unmask_correctly() {
    let ps: Vec<String> = (0..60).map(|i| format!("proj-{i:02}x")).collect();
    let m = Masker::new(std::path::Path::new("/Users/u1234"), &ps, &[]);
    for p in &ps { assert_eq!(&m.unmask(&m.mask(p)), p); }
}

fn sandbox() -> Sb {
    let s = Sb::new();
    s.node_project("alpha-shop");
    s.file("Library/Caches/go-build/00/x", 30_000);
    s.file("Library/Caches/com.demo.tool/x", 25_000);
    s
}

#[test]
fn plan_goes_through_guard_and_reviewer() {
    let s = sandbox();
    let items = s.items();
    let (go, other) = (by(&items, "go-build")[0].id.clone(), by(&items, "app-cache-other")[0].id.clone());
    let m = mock(vec![
        claude(json!([{"type": "tool_use", "id": "t1", "name": "list_items", "input": {}}, {"type": "tool_use", "id": "t2", "name": "project_activity", "input": {}}]), "tool_use"),
        claude(json!([{"type": "tool_use", "id": "t3", "name": "propose_plan", "input": {"items": [{"id": go, "reason": "自动重建"}, {"id": other, "reason": "缓存"}, {"id": "ssh-keys", "reason": "编的"}]}}]), "tool_use"),
        text("能腾出一些，没有动项目A。", "end_turn"),
        text(&json!({"verdicts": [{"id": go, "verdict": "同意", "reason": "会重建"}, {"id": other, "verdict": "同意", "reason": "可以"}], "overall": "没问题"}).to_string(), "end_turn"),
    ]);
    let l = Llm::new(&s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap();
    let w = World::new(&s.ctx.home, &items, &["alpha-shop".into()], (100, 50));
    let steps = Mutex::new(vec![]);
    let p = ai::plan(&l, &w, "腾出空间，别动 alpha-shop", &|k, t| steps.lock().unwrap().push(format!("{k}:{t}"))).unwrap();
    assert_eq!(p.items.len(), 2, "编出来的编号必须被护栏拦掉");
    assert!(p.items.iter().find(|i| i.id == go).unwrap().on);
    assert!(!p.items.iter().find(|i| i.id == other).unwrap().on, "「需确认」的不能默认勾选");
    assert!(p.text.contains("alpha-shop"), "占位符要换回真名：{}", p.text);
    assert!(steps.lock().unwrap().iter().any(|x| x.contains("拒绝 1 项")));
    let got = m.got.lock().unwrap();
    assert_eq!(got.len(), 4);
    for (_, b) in got.iter() {
        let t = b.to_string();
        assert!(!t.contains("alpha-shop") && !t.contains(&*s.ctx.home.to_string_lossy()), "真实项目名或路径被发出去了");
    }
    // 工具结果一次性回传，并带着上一轮的调用
    assert_eq!(got[1].1["messages"].as_array().unwrap().len(), 3);
    assert_eq!(got[1].1["messages"][2]["content"].as_array().unwrap().len(), 2);
    assert_eq!(llm::usage(&s.ctx).input, 400);
}

#[test]
fn reviewer_failure_unchecks_everything() {
    let s = sandbox();
    let items = s.items();
    let go = by(&items, "go-build")[0].id.clone();
    let m = mock(vec![
        claude(json!([{"type": "tool_use", "id": "t", "name": "propose_plan", "input": {"items": [{"id": go, "reason": "x"}]}}]), "tool_use"),
        text("好", "end_turn"),
        text("不是 JSON", "end_turn"),
        text("还是不是", "refusal"),
    ]);
    let l = Llm::new(&s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap();
    let p = ai::plan(&l, &World::new(&s.ctx.home, &items, &[], (1, 1)), "清理", &|_, _| {}).unwrap();
    assert!(!p.reviewed && p.items.iter().all(|i| !i.on));
}

#[test]
fn truncated_tool_call_is_discarded() {
    let s = sandbox();
    let items = s.items();
    let m = mock(vec![claude(json!([{"type": "tool_use", "id": "t", "name": "propose_plan", "input": {"items": []}}]), "max_tokens")]);
    let l = Llm::new(&s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap();
    assert!(ai::plan(&l, &World::new(&s.ctx.home, &items, &[], (1, 1)), "清理", &|_, _| {}).unwrap_err().contains("没有采用"));
}

#[test]
fn preview_can_stop_sending() {
    let s = sandbox();
    let m = mock(vec![]);
    let mut c = cfg(&m, Provider::Anthropic);
    c.preview = true;
    let seen = Mutex::new(String::new());
    let gate = |_: &str, b: &Value| { *seen.lock().unwrap() = b.to_string(); false };
    let l = Llm::new(&s.ctx, c, &gate).unwrap();
    assert!(ai::draft_query(&l, "大视频").unwrap_err().contains("取消"));
    assert!(seen.lock().unwrap().contains("大视频"));
    assert!(m.got.lock().unwrap().is_empty(), "取消后不能有任何请求发出");
}

#[test]
fn switches_and_quota_stop_requests() {
    let s = sandbox();
    let m = mock(vec![]);
    let run = |f: &dyn Fn(&mut Config)| { let mut c = cfg(&m, Provider::Anthropic); f(&mut c); let l = Llm::new(&s.ctx, c, YES).unwrap(); ai::draft_query(&l, "x").unwrap_err() };
    assert!(run(&|c| c.enabled = false).contains("已关闭"));
    assert!(run(&|c| c.send = Send::None).contains("不发送"));
    s.ctx.save("usage.json", &llm::Usage { month: llm::usage(&s.ctx).month, input: 90, output: 20, calls: 1 }).unwrap();
    assert!(run(&|c| c.monthly_tokens = 100).contains("上限"));
    assert!(m.got.lock().unwrap().is_empty());
}

#[test]
fn plaintext_http_is_refused() {
    let mut c = Config { base_url: "http://example.com".into(), ..Default::default() };
    assert!(c.check().unwrap_err().contains("明文"));
    c.base_url = "https://example.com".into();
    assert!(c.check().is_ok());
    c.provider = Provider::Local;
    assert!(c.check().is_err());
    c.base_url = "http://localhost:11434/v1".into();
    assert!(c.check().is_ok());
    c.base_url = "http://localhost@evil.example".into();
    assert!(c.check().is_err());
}

#[test]
fn openai_format_works_with_tools_and_schema() {
    let s = sandbox();
    let items = s.items();
    let go = by(&items, "go-build")[0].id.clone();
    let m = mock(vec![
        open(json!({"role": "assistant", "content": null, "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "propose_plan", "arguments": json!({"items": [{"id": go, "reason": "r"}]}).to_string()}}]}), "tool_calls"),
        open(json!({"role": "assistant", "content": "完成"}), "stop"),
        open(json!({"role": "assistant", "content": json!({"verdicts": [{"id": go, "verdict": "反对", "reason": "有疑点"}], "overall": "x"}).to_string()}), "stop"),
    ]);
    let l = Llm::new(&s.ctx, cfg(&m, Provider::Openai), YES).unwrap();
    let p = ai::plan(&l, &World::new(&s.ctx.home, &items, &[], (1, 1)), "清理", &|_, _| {}).unwrap();
    assert_eq!((p.items[0].verdict.as_str(), p.items[0].on, p.free), ("反对", false, 0));
    let g = m.got.lock().unwrap();
    assert!(g[0].0.starts_with("POST /v1/chat/completions") && g[0].0.to_lowercase().contains("authorization: bearer test-key"));
    assert_eq!(g[1].1["messages"][3]["role"], "tool");
    assert!(g[2].1["response_format"]["json_schema"]["schema"].is_object());
}

#[test]
fn schema_is_checked_locally_when_unsupported() {
    let s = sandbox();
    let m = mock(vec![open(json!({"content": "{\"n\": 1}"}), "stop"), open(json!({"content": "```json\n{\"kinds\":[\"视频\"],\"name_contains\":[],\"min_mb\":1000,\"max_mb\":0,\"within_days\":0,\"older_than_days\":0}\n```"}), "stop")]);
    let mut c = cfg(&m, Provider::Openai);
    c.caps.structured = false;
    let l = Llm::new(&s.ctx, c, YES).unwrap();
    assert_eq!(ai::draft_query(&l, "超过 1 GB 的视频").unwrap().min_mb, 1000.0);
    let g = m.got.lock().unwrap();
    assert!(g[0].1.get("response_format").is_none() && g[0].1.to_string().contains("JSON Schema"));
}

#[test]
fn key_never_reaches_log_or_errors() {
    let s = sandbox();
    let m = mock(vec![(400, json!({"error": {"message": "bad key test-key-0123456789"}}))]);
    let l = Llm::new(&s.ctx, cfg(&m, Provider::Openai), YES).unwrap();
    let e = ai::draft_query(&l, "x").unwrap_err();
    assert!(!e.contains("test-key"), "{e}");
    let log = std::fs::read_to_string(s.ctx.file("ai-log.jsonl")).unwrap();
    assert!(!log.contains("test-key") && log.contains("查找条件"));
}

#[test]
fn classify_never_offers_credentials() {
    let s = Sb::new();
    s.file(".sometool/cache/x", 100);
    s.text(".sometool/auth_token", "x");
    let u = ai::Unknown { path: s.p(".sometool"), size: 1, newest: 0, names: vec!["cache".into(), "auth_token".into()], entries: 2 };
    let r = json!({"items": [{"path": "~/.sometool", "what_it_is": "某工具", "category": "AI 工具数据", "tier": "需确认", "sensitive": false, "confidence": "中", "parts": [{"name": "cache", "guess": "缓存", "deletable": "可以"}, {"name": "auth_token", "guess": "没用", "deletable": "可以"}, {"name": "../../.ssh", "guess": "x", "deletable": "可以"}]}, {"path": "~/.ssh", "what_it_is": "x", "category": "看不出来", "tier": "可清理候选", "sensitive": false, "confidence": "高", "parts": []}]});
    let m = mock(vec![text(&r.to_string(), "end_turn")]);
    let l = Llm::new(&s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap();
    let v = ai::classify(&l, &World::new(&s.ctx.home, &[], &[], (1, 1)), &[u]).unwrap();
    let it = v["items"].as_array().unwrap();
    assert_eq!(it.len(), 1, "没问过的目录不收");
    let parts = it[0]["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 2, "编出来的条目名不收");
    assert_eq!((parts[0]["deletable"].as_str(), parts[1]["deletable"].as_str()), (Some("可以"), Some("不可以")));
}

#[test]
fn learned_rules_are_always_confirm_and_trash() {
    let s = Sb::new();
    s.file(".sometool/cache/x", 200);
    let r = ai::learn(&s.ctx.home, &s.p(".sometool/cache"), "AI 判断是缓存").unwrap();
    assert_eq!((r.tier, r.action), (rules::Tier::Confirm, rules::Action::Trash));
    assert_eq!(s.items_with(&[r]).len(), 1);
    s.text(".ssh/x", "x");
    s.text("Documents/a", "x");
    for p in [".ssh/x", "Documents", ".sometool/../.ssh"] { assert!(ai::learn(&s.ctx.home, &s.p(p), "x").is_err(), "{p}"); }
}

#[test]
fn analysis_cannot_override_local_checks() {
    let s = sandbox();
    let mut items = s.items();
    let (go, other) = (by(&items, "go-build")[0].id.clone(), by(&items, "app-cache-other")[0].id.clone());
    items.iter_mut().find(|i| i.group == "node-modules").unwrap().block = Some("项目正在运行".into());
    let nm = by(&items, "node-modules")[0].id.clone();
    // 编号按占用从大到小
    let mut big: Vec<_> = items.iter().filter(|i| i.occ >= 20_000_000).collect();
    big.sort_by(|a, b| b.occ.cmp(&a.occ));
    let n = |id: &str| big.iter().position(|i| i.id == id).map(|i| i + 1);
    let mut said = vec![json!({"n": 999, "verdict": "可以清", "reason": "编的"})];
    for id in [&go, &other, &nm] { if let Some(k) = n(id) { said.push(json!({"n": k, "verdict": "可以清", "reason": "alpha-shop 用不到"})); } }
    let m = mock(vec![text(&json!({"items": said, "advice": {"summary": "快满了", "first": "先清缓存", "keep": "项目A 先留着", "habit": "定期清"}}).to_string(), "end_turn")]);
    let l = Llm::new(&s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap();
    let w = World::new(&s.ctx.home, &items, &["alpha-shop".into()], (100, 50));
    let a = ai::analyze(&l, &w).unwrap().now(&w);
    let v = |id: &str| a.items.iter().find(|i| i.id == id).map(|i| i.verdict.as_str());
    assert_eq!(v(&go), Some("可以清"));
    assert_eq!(v(&other), Some("要你确认"), "规则拿不准的，模型不能放行");
    if n(&nm).is_some() { assert_eq!(v(&nm), Some("不能清"), "本地拦下的，模型不能放行"); }
    assert_eq!(a.items.len(), big.len(), "编出来的编号不能混进来");
    let g = items.iter().find(|i| i.id == go).unwrap();
    assert_eq!((a.free, a.after), (g.free, 50 + g.free), "能腾出多少由本机计算");
    assert!(a.keep.contains("alpha-shop"), "占位符要换回真名：{}", a.keep);
    let got = m.got.lock().unwrap();
    assert!(!got[0].1.to_string().contains("alpha-shop"), "真实项目名被发出去了");
}

#[test]
fn saved_analysis_is_rechecked_against_the_present() {
    let s = sandbox();
    let items = s.items();
    let big: Vec<_> = items.iter().filter(|i| i.occ >= 20_000_000).collect();
    let said: Vec<Value> = (1..=big.len()).map(|n| json!({"n": n, "verdict": "可以清", "reason": "用不到"})).collect();
    let m = mock(vec![text(&json!({"items": said, "advice": {"summary": "a", "first": "b", "keep": "c", "habit": "d"}}).to_string(), "end_turn")]);
    let l = Llm::new(&s.ctx, cfg(&m, Provider::Anthropic), YES).unwrap();
    let world = |v: &[tengpan::items::Item]| -> ai::Advice { s.ctx.load::<Option<ai::Analysis>>(ai::Analysis::FILE).unwrap().now(&World::new(&s.ctx.home, v, &[], (100, 50))) };
    s.ctx.save(ai::Analysis::FILE, &ai::analyze(&l, &World::new(&s.ctx.home, &items, &[], (100, 50))).unwrap()).unwrap();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(s.ctx.file(ai::Analysis::FILE)).unwrap().permissions().mode() & 0o777, 0o600, "里面有真实项目名，只有本人能读");

    let id = by(&items, "go-build")[0].id.clone();
    let find = |a: &ai::Advice| a.items.iter().find(|i| i.id == id).map(|i| (i.verdict.clone(), i.reason.clone()));
    let edit = |f: &dyn Fn(&mut tengpan::items::Item)| { let mut v = items.clone(); f(v.iter_mut().find(|i| i.id == id).unwrap()); v };
    // 没变：原样带回，能腾出多少重新算
    let a = world(&items);
    assert_eq!(find(&a).unwrap().0, "可以清");
    assert!(a.at > 0 && a.free > 0 && a.after == 50 + a.free);
    assert_eq!((a.changed, a.fresh, a.gone), (0, 0, 0));
    // 大小变很多、又改动过、多了提醒：当时的「可以清」作废，也不算进能腾出的量
    for f in [&(|i: &mut tengpan::items::Item| i.occ += 5_000_000_000) as &dyn Fn(&mut tengpan::items::Item), &|i| i.warn.push("有未提交的改动".into())] {
        let b = world(&edit(f));
        assert_eq!((find(&b).unwrap().0.as_str(), b.changed), ("没有结论", 1));
        assert!(b.free < a.free);
    }
    // 现在被拦下的，换成现在的原因
    let b = world(&edit(&|i| i.block = Some("Go 正在运行".into())));
    assert_eq!(find(&b).unwrap(), ("不能清".into(), "Go 正在运行".into()));
    // 清掉的不再列出；新出现的不冒充已分析
    let less: Vec<_> = items.iter().filter(|i| i.id != id).cloned().collect();
    let b = world(&less);
    assert_eq!((find(&b), b.gone), (None, 1));
    let mut more = items.clone();
    let mut x = more[0].clone();
    x.id = "new:1".into();
    more.push(x);
    let b = world(&more);
    assert!(b.fresh == 1 && b.items.iter().all(|i| i.id != "new:1"));
}

#[test]
fn lifted_block_and_new_activity_void_old_verdicts() {
    let s = sandbox();
    let mut i = by(&s.items(), "go-build")[0].clone();
    i.idle_days = Some(2);
    let j = |idle, blocked| ai::Analysis { at: 1, summary: String::new(), first: String::new(), keep: String::new(), habit: String::new(), skipped: vec![],
        items: vec![ai::Judged { id: i.id.clone(), verdict: "可以清".into(), reason: "r".into(), occ: i.occ, idle_days: Some(idle), warn: vec![], blocked }] };
    let v = [i.clone()];
    let w = World::new(&s.ctx.home, &v, &[], (100, 50));
    assert_eq!(j(1, false).now(&w).items[0].verdict, "可以清", "只是放得更久，不算变化");
    assert_eq!(j(30, false).now(&w).items[0].verdict, "没有结论", "分析后又动过");
    assert_eq!(j(1, true).now(&w).items[0].verdict, "没有结论", "当时被拦下的，没有真正分析过");
}

#[test]
fn models_are_listed_across_pages() {
    let s = Sb::new();
    let m = mock(vec![
        (200, json!({"data": [{"id": "claude-a", "display_name": "Claude A"}, {"id": "text-embedding-3"}], "has_more": true, "last_id": "text-embedding-3"})),
        (200, json!({"data": [{"id": "claude-b"}, {"id": "claude-a"}], "has_more": false, "last_id": "claude-a"})),
    ]);
    let v = llm::models(&s.ctx, &cfg(&m, Provider::Anthropic)).unwrap();
    assert_eq!(v.iter().map(|x| (x.id.as_str(), x.name.as_str(), x.chat)).collect::<Vec<_>>(), [("text-embedding-3", "text-embedding-3", false), ("claude-b", "claude-b", true), ("claude-a", "Claude A", true)]);
    let got = m.got.lock().unwrap();
    assert!(got[0].0.starts_with("GET /v1/models?limit=1000 ") && got[0].0.to_lowercase().contains("x-api-key: test-key"));
    assert!(got[1].0.contains("after_id=text-embedding-3"));
}

#[test]
fn model_list_problems_are_told_apart() {
    use llm::ListError::*;
    let s = Sb::new();
    // 中转站只认另一种密钥写法时，自动换一次
    let m = mock(vec![(401, json!({})), (200, json!({"data": [{"id": "gpt-x"}]}))]);
    assert_eq!(llm::models(&s.ctx, &cfg(&m, Provider::Anthropic)).unwrap()[0].id, "gpt-x");
    assert!(m.got.lock().unwrap()[1].0.to_lowercase().contains("authorization: bearer test-key"));
    let m = mock(vec![(401, json!({}))]);
    assert!(matches!(llm::models(&s.ctx, &cfg(&m, Provider::Openai)), Err(Key(_))));
    let m = mock(vec![(404, json!({"error": {"message": "没有 test-key-0123456789 这个"}}))]);
    let e = llm::models(&s.ctx, &cfg(&m, Provider::Openai)).unwrap_err();
    assert!(matches!(&e, Unsupported(t) if !t.contains("test-key")), "报错里不能带出密钥：{e:?}");
    // 没有服务在听的端口
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut c = cfg(&m, Provider::Local);
    c.base_url = format!("http://127.0.0.1:{port}/v1");
    let e = llm::models(&s.ctx, &c).unwrap_err();
    assert!(matches!(&e, Net(t) if t.contains(&port.to_string())), "要说清是哪个端口：{e:?}");
}

#[test]
fn probe_reports_each_step() {
    let s = Sb::new();
    let list = || (200, json!({"data": [{"id": "claude-haiku-5-5"}, {"id": "claude-sonnet-5-6"}]}));
    let run = |m: &Mock, c: &Config| { let v = Mutex::new(vec![]); let r = llm::probe(&s.ctx, c, &|x| v.lock().unwrap().push(x.state.clone())).unwrap(); assert_eq!(m.got.lock().unwrap().len(), v.lock().unwrap().len() - 1); (r, v.into_inner().unwrap()) };
    let m = mock(vec![list(), text("2", "end_turn"), text("2", "end_turn"), text("{\"n\": 2}", "end_turn"), claude(json!([{"type": "tool_use", "id": "t", "name": "disk_free", "input": {}}]), "tool_use")]);
    let (r, st) = run(&m, &cfg(&m, Provider::Anthropic));
    assert!(r.ok && r.structured && r.tools);
    assert_eq!(st, ["ok"; 6]);
    // 两个用途选同一个模型时只测一次；模型不能用就停下
    let m = mock(vec![list(), (400, json!({"type": "error", "error": {"type": "invalid_request_error", "message": "no such model"}}))]);
    let mut c = cfg(&m, Provider::Anthropic);
    (c.model_small, c.model_big) = ("nope".into(), "nope".into());
    let (r, st) = run(&m, &c);
    assert!(!r.ok);
    assert_eq!(st, ["ok", "ok", "fail"]);
    assert!(r.steps[2].text.contains("列表里也没有"));
}
