//! 规则库：读取、静态检查、在扫描结果里匹配。规则里没有命令行，只有内置动作的编号。
use crate::scan::{Tree, NONE};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Safe,
    Confirm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum Action {
    #[serde(rename = "delete")]
    Delete,
    #[serde(rename = "trash")]
    Trash,
    #[serde(rename = "go.clean_cache")]
    GoCleanCache,
    #[serde(rename = "go.clean_modcache")]
    GoCleanModcache,
    #[serde(rename = "pnpm.store_prune")]
    PnpmStorePrune,
    #[serde(rename = "docker.builder_prune")]
    DockerBuilderPrune,
    #[serde(rename = "git.worktree_remove")]
    GitWorktreeRemove,
    /// 只用于「文件整理」的回执，规则里不能写
    #[serde(rename = "move")]
    Move,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct DirMatch {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub parent_has: Vec<String>,
    #[serde(default)]
    pub self_has: Vec<String>,
    #[serde(default)]
    pub under: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileMatch {
    pub ext: Vec<String>,
    pub under: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub category: String,
    pub tier: Tier,
    #[serde(default)]
    pub stage: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, rename = "match", skip_serializing_if = "Option::is_none")]
    pub dir: Option<DirMatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<FileMatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub special: Option<String>,
    pub action: Action,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub running: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub owner_from_path: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_names: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_days: Option<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_newest: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<String>,
    pub why: String,
    pub back: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub learned: bool,
}

pub const CATEGORIES: [&str; 9] = ["dev", "vm", "sys", "cache", "ai", "app", "media", "src", "own"];
const DEFAULT: &str = include_str!("../rules/default.yaml");

pub fn defaults() -> Vec<Rule> {
    parse(DEFAULT).expect("内置规则有误")
}

pub fn parse(text: &str) -> Result<Vec<Rule>, String> {
    if text.trim().is_empty() {
        return Ok(vec![]);
    }
    let rs: Vec<Rule> = serde_yaml_ng::from_str(text).map_err(|e| format!("规则格式不对：{e}"))?;
    for r in &rs {
        lint(r)?;
    }
    Ok(rs)
}

/// 入库前的静态检查。通配符加顶层目录是同行出过事故的写法，一律拒收。
pub fn lint(r: &Rule) -> Result<(), String> {
    let bad = |m: &str| Err(format!("规则「{}」：{m}", r.id));
    if r.id.is_empty() || !r.id.chars().all(|c| c.is_alphanumeric() || "-_.".contains(c)) {
        return bad("编号只能用字母、数字和连字符");
    }
    if !CATEGORIES.contains(&r.category.as_str()) {
        return bad("没有这个用途分类");
    }
    if r.action == Action::Move {
        return bad("规则不能使用这个动作");
    }
    if r.paths.is_empty() && r.dir.is_none() && r.files.is_none() && r.special.is_none() {
        return bad("没有写匹配条件");
    }
    if r.tier == Tier::Safe && !(1..=2).contains(&r.stage) {
        return bad("「可安全清理」的规则要写 stage 1 或 2");
    }
    for p in &r.paths {
        let Some(rel) = p.strip_prefix("~/") else { return bad("路径必须以 ~/ 开头") };
        let cs: Vec<&str> = rel.split('/').collect();
        if cs.iter().any(|c| c.is_empty() || *c == ".." || *c == "." || c.contains("**")) {
            return bad("路径里有空段、.. 或 **");
        }
        if p.chars().any(|c| c.is_control()) {
            return bad("路径里有控制字符");
        }
        // 通配符前面至少要有两级固定目录
        if let Some(i) = cs.iter().position(|c| c.contains('*')) {
            if i < 2 {
                return bad("通配符太靠前，会匹配到整个个人目录");
            }
        }
        if cs.len() == 1 && !cs[0].starts_with('.') {
            return bad("不能指向个人目录下的顶层文件夹");
        }
        if r.action != Action::DockerBuilderPrune && crate::guard::protected_rel(rel.trim_end_matches("/*")) == Some(crate::guard::Why::Tree) {
            return bad("指向了受保护的位置");
        }
    }
    if let Some(f) = &r.files {
        if !f.under.starts_with("~/") || f.under.contains('*') || f.ext.is_empty() {
            return bad("文件规则要写明 ~/ 下的目录和扩展名");
        }
    }
    if let Some(d) = &r.dir {
        for m in d.parent_has.iter().chain(&d.self_has) {
            if mark(m) == 0 {
                return bad(&format!("不认识的标志 {m}"));
            }
        }
        if d.name.as_deref().unwrap_or("*") == "*" && d.self_has.is_empty() && d.under.is_none() {
            return bad("目录规则太宽");
        }
    }
    Ok(())
}

fn mark(n: &str) -> u32 {
    use crate::scan::mark::*;
    match n {
        "PACKAGE_JSON" => PACKAGE_JSON, "CARGO_TOML" => CARGO_TOML, "CACHEDIR_TAG" => CACHEDIR_TAG, "GIT" => GIT, "PYVENV" => PYVENV,
        "REQUIREMENTS" => REQUIREMENTS, "PYPROJECT" => PYPROJECT, "GRADLE" => GRADLE, "GRADLE_KTS" => GRADLE_KTS, "POM" => POM,
        "PODFILE" => PODFILE, "PACKAGE_SWIFT" => PACKAGE_SWIFT, _ => 0,
    }
}

pub fn wild(pat: &str, s: &str) -> bool {
    match pat.split_once('*') {
        None => pat == s,
        Some((a, rest)) => s.strip_prefix(a).is_some_and(|t| {
            if rest.is_empty() { return true; }
            (0..=t.len()).filter(|i| t.is_char_boundary(*i)).any(|i| wild(rest, &t[i..]))
        }),
    }
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub rule: usize,
    pub path: PathBuf,
    pub node: Option<u32>,
    pub occ: u64,
    pub newest: i64,
    pub is_dir: bool,
}

/// 名字本身就是构建产物的目录：里面不再当成项目根（同行在这里误删过）。
const ARTIFACT: [&str; 10] = ["node_modules", "target", ".next", ".build", "Pods", "DerivedData", ".venv", "venv", "site-packages", "vendor"];

pub fn find(tree: &Tree, rules: &[Rule], home: &Path, now: i64) -> Vec<Hit> {
    let mut hits: Vec<Hit> = vec![];
    let mut taken = std::collections::HashSet::new();
    let mut add = |hits: &mut Vec<Hit>, rule: usize, id: u32| {
        let r = &rules[rule];
        let n = &tree.nodes[id as usize];
        if r.not_names.iter().any(|x| wild(x, &n.name)) || r.idle_days.is_some_and(|d| now - n.newest < d * 86400) {
            return;
        }
        if n.total > 0 && taken.insert(id) {
            hits.push(Hit { rule, path: tree.path(id), node: Some(id), occ: n.total, newest: n.newest, is_dir: true });
        }
    };
    // 1. 固定路径。规则按顺序优先，靠前的更具体
    for (ri, r) in rules.iter().enumerate() {
        for p in &r.paths {
            let Some(h) = tree.find(home) else { continue };
            let mut cur = vec![h];
            for c in p.trim_start_matches("~/").split('/') {
                cur = cur.iter().flat_map(|&i| tree.nodes[i as usize].kids.iter().copied()).filter(|&k| wild(c, &tree.nodes[k as usize].name)).collect();
            }
            if r.keep_newest && cur.len() > 0 {
                cur.sort_by_key(|&k| tree.nodes[k as usize].newest);
                cur.pop();
            }
            for k in cur {
                add(&mut hits, ri, k);
            }
        }
    }
    // 2. 按目录特征。命中的目录不再往里走
    let h = tree.find(home).unwrap_or(NONE);
    let mut st: Vec<(u32, bool)> = if h == NONE { vec![] } else { vec![(h, false)] };
    while let Some((id, in_artifact)) = st.pop() {
        for &k in &tree.nodes[id as usize].kids {
            let n = &tree.nodes[k as usize];
            // 应用包、个人目录下的隐藏目录（~/.vscode、~/.claude 之类）里的 node_modules 是工具自己的一部分
            if n.name.ends_with(".app") || (id == h && (n.name.starts_with('.') || matches!(&*n.name, "Library" | "sdk" | "go" | "Applications"))) {
                continue;
            }
            let hit = rules.iter().position(|r| r.dir.as_ref().is_some_and(|d| {
                let nm = d.name.as_deref().unwrap_or("*");
                let pm = tree.nodes[id as usize].marks;
                (nm == "*" || nm == &*n.name)
                    && !(in_artifact && nm != "*")
                    && (d.parent_has.is_empty() || d.parent_has.iter().any(|m| pm & mark(m) != 0))
                    && d.self_has.iter().all(|m| n.marks & mark(m) != 0)
                    && d.under.as_ref().is_none_or(|u| tree.path(id).ends_with(u))
            }));
            let is_wt = hit.is_some_and(|h| rules[h].action == Action::GitWorktreeRemove);
            if let Some(h) = hit {
                add(&mut hits, h, k);
                if !is_wt {
                    continue;
                }
            }
            // 项目里的隐藏目录多是工具的产物或状态，只进入放工作树的 .claude/worktrees
            if (n.name.starts_with('.') && &*n.name != ".claude") || (&*tree.nodes[id as usize].name == ".claude" && &*n.name != "worktrees") {
                continue;
            }
            st.push((k, in_artifact || ARTIFACT.contains(&&*n.name)));
        }
    }
    // 3. 按文件
    for (ri, r) in rules.iter().enumerate() {
        let Some(f) = &r.files else { continue };
        let base = home.join(f.under.trim_start_matches("~/"));
        for b in &tree.big {
            let ext = b.name.rsplit('.').next().unwrap_or("").to_lowercase();
            if f.ext.contains(&ext) {
                let p = tree.path(b.dir).join(&*b.name);
                if p.starts_with(&base) {
                    hits.push(Hit { rule: ri, path: p, node: None, occ: b.alloc, newest: b.mtime, is_dir: false });
                }
            }
        }
    }
    special(tree, rules, home, &mut hits);
    // 同一位置只留一项；上层已经命中的，里面的文件和目录不再单列（工作树里的依赖目录例外，要能单独清）
    hits.sort_by(|a, b| a.path.cmp(&b.path));
    // 「其他应用缓存」里有更具体的命中时，让位给具体的那几项
    let paths: Vec<PathBuf> = hits.iter().map(|h| h.path.clone()).collect();
    let mut i = 0;
    hits.retain(|h| {
        i += 1;
        !(rules[h.rule].paths.iter().any(|p| p == "~/Library/Caches/*") && paths.get(i).is_some_and(|n| n != &h.path && n.starts_with(&h.path)))
    });
    let mut out: Vec<Hit> = vec![];
    let mut cover: Vec<(PathBuf, bool)> = vec![];
    for h in hits {
        while cover.last().is_some_and(|(p, _)| !h.path.starts_with(p)) {
            cover.pop();
        }
        if cover.iter().any(|(p, wt)| !*wt && h.path.starts_with(p)) {
            continue;
        }
        cover.push((h.path.clone(), rules[h.rule].action == Action::GitWorktreeRemove));
        out.push(h);
    }
    out
}

const MEDIA: [&str; 14] = ["mp4", "mov", "mkv", "avi", "webm", "wav", "mp3", "m4a", "aac", "flac", "prores", "mxf", "m4v", "gif"];
const ARCHIVE: [&str; 6] = ["zip", "tar", "tgz", "gz", "7z", "rar"];

fn special(tree: &Tree, rules: &[Rule], home: &Path, hits: &mut Vec<Hit>) {
    if let Some(ri) = rules.iter().position(|r| r.special.as_deref() == Some("media_output")) {
        // 每个叫 build/out/output/render 的目录里，媒体文件占一半以上就算成品
        let mut sum: std::collections::HashMap<u32, u64> = Default::default();
        for b in &tree.big {
            let ext = b.name.rsplit('.').next().unwrap_or("").to_lowercase();
            if !MEDIA.contains(&ext.as_str()) {
                continue;
            }
            let mut id = b.dir;
            let mut top = None;
            while id != NONE {
                let n = &tree.nodes[id as usize];
                if matches!(&*n.name, "build" | "out" | "output" | "render" | "renders" | "dist") {
                    top = Some(id);
                }
                if matches!(&*n.name, "node_modules" | "Library") {
                    top = None;
                    break;
                }
                id = n.parent;
            }
            if let Some(t) = top {
                *sum.entry(t).or_default() += b.alloc;
            }
        }
        for (id, m) in sum {
            let n = &tree.nodes[id as usize];
            let p = tree.path(id);
            if m * 2 > n.total && n.total > 50_000_000 && p.starts_with(home) {
                hits.push(Hit { rule: ri, path: p, node: Some(id), occ: n.total, newest: n.newest, is_dir: true });
            }
        }
    }
    if let Some(ri) = rules.iter().position(|r| r.special.as_deref() == Some("extracted_archive")) {
        for b in &tree.big {
            let Some((stem, ext)) = b.name.rsplit_once('.') else { continue };
            if !ARCHIVE.contains(&ext.to_lowercase().as_str()) {
                continue;
            }
            let stem = stem.strip_suffix(".tar").unwrap_or(stem);
            let p = tree.path(b.dir);
            if !p.starts_with(home) || p.components().any(|c| matches!(c.as_os_str().to_str(), Some("Library") | Some("node_modules") | Some(".cargo") | Some(".git"))) {
                continue;
            }
            // 解压出来的文件夹不应该比压缩包小很多
            if tree.child(b.dir, stem).is_some_and(|d| tree.nodes[d as usize].total * 10 >= b.alloc * 7) {
                hits.push(Hit { rule: ri, path: p.join(&*b.name), node: None, occ: b.alloc, newest: b.mtime, is_dir: false });
            }
        }
    }
}
