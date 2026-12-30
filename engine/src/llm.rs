//! 模型接入。用户在设置里选服务商、地址和模型；这里把两种接口格式统一成一套。
//! Claude 接口用官方 SDK；OpenAI 兼容接口和本机模型直接发 HTTP。
use crate::store::Ctx;
use crate::sys;
use anthropic::types::messages::{ContentBlock, EffortLevel, JsonOutputFormat, MessageCreateParams, MessageParam, OutputConfig, StopReason, Tool, ToolInputSchema};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Anthropic,
    Openai,
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Send {
    None,
    Meta,
    Config,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub enabled: bool,
    pub provider: Provider,
    pub base_url: String,
    pub model_small: String,
    pub model_big: String,
    pub send: Send,
    pub preview: bool,
    /// 每月用量上限（token），0 表示不限
    pub monthly_tokens: u64,
    /// AI 助手的对话记录在本机保留几天
    pub chat_days: u32,
    pub caps: Caps,
}
impl Default for Config {
    fn default() -> Self {
        Config { enabled: false, provider: Provider::Anthropic, base_url: "https://api.anthropic.com".into(), model_small: "claude-haiku-5-5".into(), model_big: "claude-sonnet-5-6".into(), send: Send::Meta, preview: false, monthly_tokens: 2_000_000, chat_days: 15, caps: Caps::default() }
    }
}

/// 「测试接口」探测到的能力，界面和流程按它调整。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Caps {
    pub tested_at: i64,
    pub ok: bool,
    pub structured: bool,
    pub tools: bool,
    pub steps: Vec<Step>,
}

/// 测试里的一步。state：ok 通过，warn 有影响但能用，fail 没通过
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    pub title: String,
    pub state: String,
    pub text: String,
    pub ms: u64,
}

impl Config {
    pub fn load(ctx: &Ctx) -> Config {
        ctx.load("config.json")
    }
    /// 换了服务商、地址或模型，之前的测试结果就不算数了
    pub fn same_api(&self, o: &Config) -> bool {
        (self.provider, &self.base_url, &self.model_small, &self.model_big) == (o.provider, &o.base_url, &o.model_small, &o.model_big)
    }
    pub fn check(&self) -> Result<(), String> {
        let u = self.base_url.trim();
        let host = host(u);
        let local = matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]") || host.ends_with(".local");
        if u.starts_with("http://") && !local {
            return Err("接口地址是 http://，密钥会以明文传输。请改成 https:// 开头".into());
        }
        if !(u.starts_with("https://") || u.starts_with("http://")) || host.is_empty() {
            return Err("接口地址要以 https:// 开头".into());
        }
        if self.provider == Provider::Local && !local {
            return Err("「本机模型」只能填本机地址，例如 http://localhost:11434/v1".into());
        }
        if self.model_small.trim().is_empty() || self.model_big.trim().is_empty() {
            return Err("两个模型名都要填".into());
        }
        if !(1..=365).contains(&self.chat_days) {
            return Err("对话记录的保留天数要在 1 到 365 之间".into());
        }
        Ok(())
    }
}

fn host(u: &str) -> String {
    let r = u.split_once("://").map(|x| x.1).unwrap_or("");
    let h = r.split(['/', '?', '#']).next().unwrap_or("");
    let h = h.rsplit('@').next().unwrap_or(h);
    if h.starts_with('[') { h.split(']').next().map(|x| format!("{x}]")).unwrap_or_default() } else { h.split(':').next().unwrap_or("").to_string() }
}

/// 密钥只存进 macOS 钥匙串。沙盒和测试里用环境变量，不碰钥匙串。
pub mod key {
    use super::*;
    const SERVICE: &str = "app.tengpan.api-key";
    pub fn get(ctx: &Ctx) -> Option<String> {
        // 设置里存的优先；环境变量只在没存时用，免得换了新密钥却还在用旧的
        saved(ctx).or_else(|| std::env::var("TENGPAN_API_KEY").ok()).filter(|k| !k.is_empty())
    }
    pub fn saved(ctx: &Ctx) -> Option<String> {
        // 沙盒默认不碰钥匙串。TENGPAN_SANDBOX_KEYCHAIN=1 时只读不写：用已经配好的真实模型在测试目录里实测
        if ctx.is_sandbox() && std::env::var("TENGPAN_SANDBOX_KEYCHAIN").as_deref() != Ok("1") { return None; }
        security_framework::passwords::get_generic_password(SERVICE, "default").ok().and_then(|b| String::from_utf8(b).ok())
    }
    /// 把这次启动临时带进来的密钥存进钥匙串：用户点一下就行，不用再找出密钥粘贴一遍
    pub fn keep(ctx: &Ctx) -> Result<(), String> {
        let k = std::env::var("TENGPAN_API_KEY").ok().filter(|k| !k.is_empty()).ok_or("这次启动没有带密钥，请粘贴密钥后保存")?;
        set(ctx, &k)
    }
    pub fn set(ctx: &Ctx, k: &str) -> Result<(), String> {
        if ctx.is_sandbox() { return Err("沙盒里不写钥匙串".into()); }
        let k = k.trim();
        if k.is_empty() || k.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("密钥格式不对".into());
        }
        security_framework::passwords::set_generic_password(SERVICE, "default", k.as_bytes()).map_err(|e| format!("写不进钥匙串：{e}"))
    }
    pub fn clear(ctx: &Ctx) -> Result<(), String> {
        if ctx.is_sandbox() { return Ok(()); }
        match security_framework::passwords::delete_generic_password(SERVICE, "default") {
            Err(e) if e.code() != -25300 => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

#[derive(Default, Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Usage {
    pub month: String,
    pub input: u64,
    pub output: u64,
    pub calls: u64,
}

fn month(t: i64) -> String {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!("{}-{:02}", tm.tm_year + 1900, tm.tm_mon + 1)
}

pub fn usage(ctx: &Ctx) -> Usage {
    let u: Usage = ctx.load("usage.json");
    let m = month(sys::now());
    if u.month == m { u } else { Usage { month: m, ..Default::default() } }
}

pub struct ToolDef {
    pub name: &'static str,
    pub desc: &'static str,
    pub schema: Value,
}

pub struct Call {
    pub id: String,
    pub name: String,
    pub input: Value,
}

pub struct Turn {
    pub text: String,
    pub calls: Vec<Call>,
    /// 正常结束或正常要求调用工具；截断、拒绝、格式约束失败都是 false，整条丢弃
    pub ok: bool,
    pub stop: String,
    pub input: u64,
    pub output: u64,
}

/// 发送前把内容交给用户看。返回 false 就不发。
pub type Gate<'a> = &'a (dyn Fn(&str, &Value) -> bool + Sync);

pub struct Llm<'a> {
    pub ctx: &'a Ctx,
    pub cfg: Config,
    key: String,
    gate: Gate<'a>,
    rt: tokio::runtime::Runtime,
    claude: Option<anthropic::Client>,
}

enum Hist {
    Claude(Box<MessageCreateParams>),
    Open(Vec<Value>, Vec<Value>),
}

pub struct Convo {
    hist: Hist,
    model: String,
    schema: Option<Value>,
    label: String,
}

const MAX_OUT: i64 = 8000;

impl<'a> Llm<'a> {
    pub fn new(ctx: &'a Ctx, cfg: Config, gate: Gate<'a>) -> Result<Llm<'a>, String> {
        cfg.check()?;
        let key = key::get(ctx).unwrap_or_default();
        if key.is_empty() && cfg.provider != Provider::Local {
            return Err("还没有填 API 密钥，请到「设置 → AI 模型」里填写".into());
        }
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().map_err(|e| e.to_string())?;
        let claude = if cfg.provider == Provider::Anthropic {
            let base = cfg.base_url.trim().trim_end_matches('/').trim_end_matches("/v1").to_string();
            Some(anthropic::Client::builder().api_key(key.clone()).base_url(base).timeout(Duration::from_secs(180)).max_retries(2).build().map_err(|e| format!("接口配置不对：{e}"))?)
        } else {
            None
        };
        Ok(Llm { ctx, cfg, key, gate, rt, claude })
    }

    /// 真正发业务内容前的总闸：总开关、发送范围、用量上限。
    pub fn allow(&self) -> Result<(), String> {
        if !self.cfg.enabled {
            return Err("AI 已关闭".into());
        }
        if self.cfg.send == Send::None {
            return Err("发送范围设成了「不发送」".into());
        }
        let u = usage(self.ctx);
        if self.cfg.monthly_tokens > 0 && u.input + u.output >= self.cfg.monthly_tokens {
            return Err("本月用量到上限了，已退回规则模式".into());
        }
        Ok(())
    }

    pub fn start(&self, label: &str, big: bool, system: &str, user: &str, tools: &[ToolDef], schema: Option<Value>) -> Result<Convo, String> {
        let model = if big { &self.cfg.model_big } else { &self.cfg.model_small }.trim().to_string();
        let hist = if self.cfg.provider == Provider::Anthropic {
            let mut p = MessageCreateParams::new(model.as_str(), [MessageParam::user(user)], MAX_OUT).system(system);
            // Haiku 4.5 等旧型号不接受 effort；5 系列两档都写明
            if !["claude-haiku-4", "claude-3", "claude-sonnet-4-5"].iter().any(|x| model.contains(x)) || schema.is_some() {
                let mut oc = OutputConfig::new();
                if !["claude-haiku-4", "claude-3", "claude-sonnet-4-5"].iter().any(|x| model.contains(x)) {
                    oc = oc.effort(if big { EffortLevel::Medium } else { EffortLevel::Low });
                }
                if let Some(s) = &schema {
                    oc = oc.format(JsonOutputFormat::new(s.clone()));
                }
                p = p.output_config(oc);
            }
            for t in tools {
                let s = ToolInputSchema::try_from(t.schema.clone()).map_err(|e| format!("工具定义有误：{e}"))?;
                p = p.add_tool(Tool::new(t.name, s).description(t.desc));
            }
            Hist::Claude(Box::new(p))
        } else {
            let sys_text = match &schema {
                // 不支持格式约束时，改用提示词要求，回来后本机按同一份定义校验
                Some(s) if !self.cfg.caps.structured => format!("{system}\n\n只输出一个 JSON 对象，不要任何其他文字。必须符合这份 JSON Schema：\n{s}"),
                _ => system.to_string(),
            };
            Hist::Open(
                vec![json!({"role": "system", "content": sys_text}), json!({"role": "user", "content": user})],
                tools.iter().map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.desc, "parameters": t.schema}})).collect(),
            )
        };
        Ok(Convo { hist, model, schema, label: label.into() })
    }

    /// 追加一句话再让模型答一次，用在「没有按格式输出，请重写」。
    pub fn nudge(&self, c: &mut Convo, text: &str) {
        match &mut c.hist {
            Hist::Claude(p) => **p = p.clone().add_message(MessageParam::user(text)),
            Hist::Open(ms, _) => ms.push(json!({"role": "user", "content": text})),
        }
    }

    /// 发一轮。results 是上一轮工具调用的结果 (编号, 内容)。
    pub fn step(&self, c: &mut Convo, results: Vec<(String, String)>) -> Result<Turn, String> {
        if !results.is_empty() {
            match &mut c.hist {
                Hist::Claude(p) => {
                    let blocks: Vec<Value> = results.into_iter().map(|(id, s)| json!({"type": "tool_result", "tool_use_id": id, "content": s})).collect();
                    let m = MessageParam::try_from(json!({"role": "user", "content": blocks})).map_err(|e| e.to_string())?;
                    **p = p.clone().add_message(m);
                }
                Hist::Open(ms, _) => ms.extend(results.into_iter().map(|(id, s)| json!({"role": "tool", "tool_call_id": id, "content": s}))),
            }
        }
        let body = match &c.hist {
            Hist::Claude(p) => serde_json::to_value(&**p).map_err(|e| e.to_string())?,
            Hist::Open(ms, tools) => {
                let mut b = json!({"model": c.model, "messages": ms, "max_tokens": MAX_OUT});
                if !tools.is_empty() { b["tools"] = json!(tools); }
                if let (Some(s), true) = (&c.schema, self.cfg.caps.structured) {
                    b["response_format"] = json!({"type": "json_schema", "json_schema": {"name": "out", "strict": true, "schema": s}});
                }
                b
            }
        };
        if self.cfg.preview && !(self.gate)(&c.label, &body) {
            return Err("你取消了这次发送".into());
        }
        let t0 = std::time::Instant::now();
        let r = match &mut c.hist {
            Hist::Claude(p) => self.claude_call(p),
            Hist::Open(ms, _) => self.open_call(&body, ms),
        };
        self.log(&c.label, &c.model, &body, &r, t0.elapsed().as_secs_f64());
        if let Ok(t) = &r {
            let mut u = usage(self.ctx);
            u.input += t.input;
            u.output += t.output;
            u.calls += 1;
            let _ = self.ctx.save("usage.json", &u);
        }
        r
    }

    fn claude_call(&self, p: &mut Box<MessageCreateParams>) -> Result<Turn, String> {
        let client = self.claude.as_ref().ok_or("接口没有配置好")?;
        let mut m = self.rt.block_on(async { client.messages().create(&**p).await }).map_err(|e| self.explain(match &e {
            anthropic::CallError::Api(a) => format!("接口返回错误：{a}"),
            anthropic::CallError::Timeout(_) => "接口超时没有回应".into(),
            anthropic::CallError::Connection(_) => "连不上接口地址".into(),
            o => o.to_string(),
        }))?;
        let u = &m.usage;
        let (i, o) = (u.input_tokens.max(0) as u64 + u.cache_read_input_tokens.unwrap_or(0).max(0) as u64 + u.cache_creation_input_tokens.unwrap_or(0).max(0) as u64, u.output_tokens.max(0) as u64);
        let ok = matches!(m.stop_reason, Some(StopReason::EndTurn) | Some(StopReason::ToolUse));
        let stop = m.stop_reason.as_ref().map(|s| s.as_str().to_string()).unwrap_or_else(|| "没有给出原因".into());
        let calls = if m.stop_reason == Some(StopReason::ToolUse) { m.tool_uses().map(|t| Call { id: t.id.clone(), name: t.name.clone(), input: serde_json::to_value(&t.input).unwrap_or(Value::Null) }).collect() } else { vec![] };
        let text = m.text().to_string();
        m.content.retain(|b| !matches!(b, ContentBlock::Text(t) if t.text.is_empty()));
        if ok && !m.content.is_empty() {
            **p = p.clone().add_message(m);
        }
        Ok(Turn { text, calls, ok, stop, input: i, output: o })
    }

    fn open_call(&self, body: &Value, ms: &mut Vec<Value>) -> Result<Turn, String> {
        let url = api_url(&self.cfg, "chat/completions");
        let (st, v): (u16, Value) = self.rt.block_on(async {
            let c = reqwest::Client::builder().timeout(Duration::from_secs(180)).redirect(reqwest::redirect::Policy::none()).user_agent("tengpan/0.1").build().map_err(|e| e.to_string())?;
            let mut r = c.post(&url).json(body);
            if !self.key.is_empty() { r = r.bearer_auth(&self.key); }
            let r = r.send().await.map_err(|e| if e.is_timeout() { "接口超时没有回应".to_string() } else { "连不上接口地址".to_string() })?;
            let st = r.status().as_u16();
            let t = r.text().await.map_err(|_| "回复没有收完".to_string())?;
            Ok::<_, String>((st, serde_json::from_str(&t).unwrap_or(Value::String(t.chars().take(300).collect()))))
        })?;
        if !(200..300).contains(&st) {
            return Err(self.explain(format!("接口返回 {st}：{}", v["error"]["message"].as_str().map(String::from).unwrap_or_else(|| v.to_string().chars().take(200).collect()))));
        }
        let ch = &v["choices"][0];
        let msg = &ch["message"];
        let stop = ch["finish_reason"].as_str().unwrap_or("没有给出原因").to_string();
        let mut bad = false;
        let calls: Vec<Call> = msg["tool_calls"].as_array().into_iter().flatten().filter_map(|t| {
            let input = match serde_json::from_str(t["function"]["arguments"].as_str().unwrap_or("{}")) { Ok(v) => v, Err(_) => { bad = true; return None; } };
            Some(Call { id: t["id"].as_str()?.into(), name: t["function"]["name"].as_str()?.into(), input })
        }).collect();
        let ok = !bad && (stop == "stop" || stop == "tool_calls") && msg["refusal"].as_str().is_none();
        if ok { ms.push(msg.clone()); }
        let n = |k: &str| v["usage"][k].as_u64().unwrap_or(0);
        Ok(Turn { text: msg["content"].as_str().unwrap_or("").into(), calls: if ok { calls } else { vec![] }, ok, stop, input: n("prompt_tokens"), output: n("completion_tokens") })
    }

    /// 错误信息里万一带回了密钥，抹掉再显示。
    fn explain(&self, s: String) -> String {
        let s = if self.key.len() > 8 { s.replace(&self.key, "［密钥］") } else { s };
        s.chars().take(300).collect()
    }

    fn log(&self, label: &str, model: &str, body: &Value, r: &Result<Turn, String>, secs: f64) {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let e = match r {
            Ok(t) => json!({"at": sys::now(), "label": label, "model": model, "secs": secs, "input": t.input, "output": t.output, "stop": t.stop, "sent": body, "got": t.text, "calls": t.calls.iter().map(|c| json!({"name": c.name, "input": c.input})).collect::<Vec<_>>()}),
            Err(x) => json!({"at": sys::now(), "label": label, "model": model, "secs": secs, "error": x, "sent": body}),
        };
        let _ = std::fs::create_dir_all(&self.ctx.data);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(self.ctx.file("ai-log.jsonl")) {
            let _ = writeln!(f, "{}", self.explain_long(e.to_string()));
        }
    }
    fn explain_long(&self, s: String) -> String {
        if self.key.len() > 8 { s.replace(&self.key, "［密钥］") } else { s }
    }

    /// 一次结构化请求。没有正常结束或格式不合规时重试一次，再不行就放弃，不使用其中任何内容。
    pub fn structured(&self, label: &str, big: bool, system: &str, user: &str, schema: Value) -> Result<Value, String> {
        let mut last = String::new();
        for _ in 0..2 {
            let mut c = self.start(label, big, system, user, &[], Some(schema.clone()))?;
            let t = self.step(&mut c, vec![])?;
            if !t.ok {
                last = match t.stop.as_str() { "refusal" => "模型拒绝回答".into(), "max_tokens" | "length" => "回答太长被截断".into(), s => format!("回答没有正常结束（{s}）") };
                continue;
            }
            let raw = t.text.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
            match serde_json::from_str::<Value>(raw) {
                Ok(v) => match conform(&schema, &v, "") {
                    Ok(()) => return Ok(v),
                    Err(e) => last = format!("回答格式不合要求：{e}"),
                },
                Err(_) => last = "回答不是合法的 JSON".into(),
            }
        }
        Err(last)
    }
}

/// 本机校验：类型、必填、枚举、不许多出字段。
pub fn conform(s: &Value, v: &Value, at: &str) -> Result<(), String> {
    let bad = |m: &str| Err(format!("{}{m}", if at.is_empty() { "最外层".into() } else { format!("{at} ") }));
    if let Some(e) = s["enum"].as_array() {
        if !e.contains(v) { return bad("不在允许的取值里"); }
    }
    match s["type"].as_str() {
        Some("object") => {
            let Some(o) = v.as_object() else { return bad("应当是对象") };
            for r in s["required"].as_array().into_iter().flatten().filter_map(|r| r.as_str()) {
                if !o.contains_key(r) { return bad(&format!("缺少 {r}")); }
            }
            for (k, x) in o {
                match s["properties"].get(k) {
                    Some(p) => conform(p, x, &format!("{at}/{k}"))?,
                    None if s["additionalProperties"] == json!(false) => return bad(&format!("多出 {k}")),
                    None => {}
                }
            }
        }
        Some("array") => {
            let Some(a) = v.as_array() else { return bad("应当是数组") };
            for (i, x) in a.iter().enumerate() { conform(&s["items"], x, &format!("{at}/{i}"))?; }
        }
        Some("string") if !v.is_string() => return bad("应当是文字"),
        Some("boolean") if !v.is_boolean() => return bad("应当是真假值"),
        Some("number") if !v.is_number() => return bad("应当是数字"),
        Some("integer") if !v.is_i64() && !v.is_u64() => return bad("应当是整数"),
        _ => {}
    }
    Ok(())
}

/// 地址可以带版本号也可以不带，两种都拼对。
fn api_url(cfg: &Config, path: &str) -> String {
    let b = cfg.base_url.trim().trim_end_matches('/');
    let b = if cfg.provider == Provider::Anthropic { b.trim_end_matches("/v1") } else { b };
    let versioned = b.rsplit('/').next().and_then(|s| s.strip_prefix('v')).is_some_and(|n| n.parse::<u8>().is_ok());
    if versioned { format!("{b}/{path}") } else { format!("{b}/v1/{path}") }
}

fn port(cfg: &Config) -> u16 {
    reqwest::Url::parse(cfg.base_url.trim()).ok().and_then(|u| u.port_or_known_default()).unwrap_or(443)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// 从名字看能不能对话。画图、语音、向量模型用不了，界面默认不列
    pub chat: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ListError {
    /// 地址或端口连不上
    Net(String),
    /// 连上了，密钥不对
    Key(String),
    /// 连上了，但接口不提供模型列表
    Unsupported(String),
}
impl ListError {
    pub fn text(&self) -> &str {
        match self { ListError::Net(s) | ListError::Key(s) | ListError::Unsupported(s) => s }
    }
}

fn why_unreachable(e: &reqwest::Error, cfg: &Config) -> String {
    let mut s = e.to_string();
    let mut x: Option<&dyn std::error::Error> = std::error::Error::source(e);
    while let Some(y) = x { s += &format!(" {y}"); x = y.source(); }
    let (s, h, p) = (s.to_lowercase(), host(cfg.base_url.trim()), port(cfg));
    if e.is_timeout() { format!("{h} 端口 {p} 超时没有回应") }
    else if s.contains("dns") || s.contains("lookup") || s.contains("resolve") { format!("找不到 {h}，请检查地址有没有写错") }
    else if s.contains("refused") { format!("{h} 端口 {p} 没有服务在听") }
    else if s.contains("certificate") || s.contains("ssl") || s.contains("tls") { format!("{h} 端口 {p} 的安全证书有问题") }
    else { format!("连不上 {h} 端口 {p}") }
}

/// 向接口要模型列表。只带密钥，不发任何本机信息，也不消耗 token。
pub fn models(ctx: &Ctx, cfg: &Config) -> Result<Vec<Model>, ListError> {
    const OTHER: [&str; 24] = ["embed", "whisper", "tts", "dall-e", "image", "moderation", "rerank", "audio", "realtime", "transcribe", "speech", "sora", "video", "flux", "midjourney", "mj_", "suno", "stable-diffusion", "sdxl", "kling", "bge-", "veo", "imagen", "ocr"];
    let mut c = cfg.clone();
    // 还没选模型时也要能列
    if c.model_small.trim().is_empty() { c.model_small = "-".into(); }
    if c.model_big.trim().is_empty() { c.model_big = "-".into(); }
    c.check().map_err(ListError::Net)?;
    let key = key::get(ctx).unwrap_or_default();
    if key.is_empty() && cfg.provider != Provider::Local { return Err(ListError::Key("还没有填 API 密钥".into())); }
    let clean = |s: String| -> String { (if key.len() > 8 { s.replace(&key, "［密钥］") } else { s }).chars().take(200).collect() };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| ListError::Net(e.to_string()))?;
    let url = api_url(cfg, "models");
    let claude = cfg.provider == Provider::Anthropic;
    rt.block_on(async {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).connect_timeout(Duration::from_secs(8)).redirect(reqwest::redirect::Policy::none()).user_agent("tengpan/0.1").build().map_err(|e| ListError::Net(e.to_string()))?;
        let mut out: Vec<Model> = vec![];
        let mut after: Option<String> = None;
        // 有的中转站列模型时只认另一种密钥写法，换一次再试
        let mut bearer = !claude;
        for _ in 0..20 {
            let u = match (&after, claude) { (Some(a), _) => format!("{url}?limit=1000&after_id={a}"), (None, true) => format!("{url}?limit=1000"), _ => url.clone() };
            let mut r = http.get(&u);
            if claude { r = r.header("anthropic-version", "2023-06-01"); }
            if !key.is_empty() { r = if bearer { r.bearer_auth(&key) } else { r.header("x-api-key", &key) }; }
            let r = r.send().await.map_err(|e| ListError::Net(why_unreachable(&e, cfg)))?;
            let st = r.status().as_u16();
            let t = r.text().await.map_err(|_| ListError::Net("回复没有收完".into()))?;
            if matches!(st, 401 | 403) {
                if !bearer && host(&cfg.base_url) != "api.anthropic.com" { bearer = true; continue; }
                return Err(ListError::Key(format!("密钥没有通过（{st}）")));
            }
            let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
            if !(200..300).contains(&st) {
                let m = v["error"]["message"].as_str().or(v["message"].as_str()).unwrap_or("").to_string();
                return Err(ListError::Unsupported(clean(format!("接口没有给出模型列表（{st}）{m}"))));
            }
            let Some(a) = v["data"].as_array().or(v["models"].as_array()) else {
                return Err(ListError::Unsupported(if t.trim_start().starts_with('<') { "这个地址返回的是网页，不是模型接口".into() } else { "接口没有给出模型列表".into() }));
            };
            for x in a {
                let Some(id) = x["id"].as_str().or(x["name"].as_str()).map(str::trim).filter(|s| !s.is_empty() && s.len() < 200) else { continue };
                if out.iter().any(|m| m.id == id) { continue; }
                let l = id.to_lowercase();
                out.push(Model { id: id.into(), name: x["display_name"].as_str().filter(|n| !n.is_empty()).unwrap_or(id).into(), chat: !OTHER.iter().any(|o| l.contains(o)) });
            }
            let next = v["last_id"].as_str().filter(|n| v["has_more"] == json!(true) && after.as_deref() != Some(n) && n.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:".contains(c)));
            match next { Some(n) => after = Some(n.into()), None => break }
        }
        if out.is_empty() { return Err(ListError::Unsupported("接口返回的模型列表是空的".into())); }
        out.sort_by(|a, b| b.id.cmp(&a.id));
        Ok(out)
    })
}

/// 分步测试接口：端口通不通、密钥对不对、选的模型能不能用、支不支持格式约束和工具调用。
/// 每做完一步就通过 on 报出来。前两步不消耗 token。
pub fn probe(ctx: &Ctx, cfg: &Config, on: &(dyn Fn(&Step) + Sync)) -> Result<Caps, String> {
    let mut cfg = cfg.clone();
    (cfg.preview, cfg.caps.structured) = (false, true);
    let l = Llm::new(ctx, cfg.clone(), &|_, _| true)?;
    let mut caps = Caps { tested_at: sys::now(), ..Default::default() };
    let add = |caps: &mut Caps, title: &str, state: &str, text: String, ms: u64| {
        let s = Step { title: title.into(), state: state.into(), text, ms };
        on(&s);
        caps.steps.push(s);
    };
    let t0 = std::time::Instant::now();
    let list = models(ctx, &cfg);
    let ms = t0.elapsed().as_millis() as u64;
    if let Err(ListError::Net(e)) = &list {
        add(&mut caps, "地址和端口", "fail", e.clone(), ms);
        return Ok(caps);
    }
    add(&mut caps, "地址和端口", "ok", format!("{} 端口 {} 连得上", host(cfg.base_url.trim()), port(&cfg)), ms);
    match &list {
        Ok(v) => add(&mut caps, "密钥和模型列表", "ok", format!("密钥有效，有 {} 个模型", v.len()), 0),
        // 有些接口不开放列表但能对话，所以只提醒，继续往下测
        Err(e) => add(&mut caps, "密钥和模型列表", "warn", format!("{}，继续直接测试模型", e.text()), 0),
    }
    let same = cfg.model_small.trim() == cfg.model_big.trim();
    let which: &[(bool, &str)] = if same { &[(true, "两个用途的模型")] } else { &[(false, "归类模型"), (true, "对话与规划模型")] };
    let mut good = true;
    for (big, who) in which {
        let t0 = std::time::Instant::now();
        let mut c = l.start("测试接口", *big, "按要求回答。", "1 加 1 等于几？只回答数字。", &[], None)?;
        let r = l.step(&mut c, vec![]);
        let ms = t0.elapsed().as_millis() as u64;
        let missing = list.as_ref().is_ok_and(|v| !v.iter().any(|m| m.id == c.model));
        let (st, text) = match r {
            Ok(t) if t.ok => ("ok", format!("{} 能用，计了 {} 个输入、{} 个输出 token", c.model, t.input, t.output)),
            Ok(t) => ("fail", format!("{} 没有正常回答（{}）", c.model, t.stop)),
            Err(e) => ("fail", format!("{} 不能用{}：{e}", c.model, if missing { "，接口的列表里也没有它" } else { "" })),
        };
        good &= st == "ok";
        add(&mut caps, who, st, text, ms);
    }
    if !good { return Ok(caps); }
    caps.ok = true;
    let sc = json!({"type": "object", "additionalProperties": false, "required": ["n"], "properties": {"n": {"type": "integer"}}});
    let t0 = std::time::Instant::now();
    let mut c = l.start("测试接口", true, "按要求输出 JSON。", "1 加 1 等于几？把结果放进 n。", &[], Some(sc.clone()))?;
    caps.structured = l.step(&mut c, vec![]).ok().filter(|t| t.ok).and_then(|t| serde_json::from_str::<Value>(&t.text).ok()).is_some_and(|v| conform(&sc, &v, "").is_ok());
    let (st, tx) = if caps.structured { ("ok", "支持") } else { ("warn", "不支持，改用提示词加本机校验") };
    add(&mut caps, "结构化输出", st, tx.into(), t0.elapsed().as_millis() as u64);
    let tool = ToolDef { name: "disk_free", desc: "返回磁盘可用空间", schema: json!({"type": "object", "additionalProperties": false, "properties": {}}) };
    let t0 = std::time::Instant::now();
    let mut c = l.start("测试接口", true, "需要数据时调用工具。", "磁盘还剩多少？", &[tool], None)?;
    caps.tools = l.step(&mut c, vec![]).ok().is_some_and(|t| t.calls.iter().any(|c| c.name == "disk_free"));
    let (st, tx) = if caps.tools { ("ok", "支持") } else { ("warn", "不支持，「AI 助手」不能做规划") };
    add(&mut caps, "工具调用", st, tx.into(), t0.elapsed().as_millis() as u64);
    Ok(caps)
}
