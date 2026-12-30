//! 护栏：保护名单、路径校验、占用检查、Git 检查。查不清楚一律按「不能删」处理。
use crate::sys;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Why {
    /// 整棵目录树受保护
    Tree,
    /// 这个目录本身和它的上级受保护，里面的具体项目可以处理
    Exact,
}

/// 整棵受保护：密钥、浏览器资料、邮件、照片、云同步、密码管理器、其他应用的容器。
const TREES: &[&str] = &[
    ".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker", ".config/gcloud", ".config/gh", ".password-store", ".netrc", ".trash", ".rustup", "sdk", ".cargo/bin", ".bun/bin", "go/bin", ".local/bin",
    "library/keychains", "library/mobile documents", "library/cloudstorage", "library/mail", "library/messages", "library/safari",
    "library/calendars", "library/photos", "library/accounts", "library/cookies", "library/homekit", "library/passes",
    "library/preferences", "library/containers", "library/group containers", "library/application scripts",
    "library/application support/google/chrome", "library/application support/firefox", "library/application support/microsoft edge",
    "library/application support/bravesoftware", "library/application support/arc", "library/application support/1password",
    "library/application support/bitwarden", "library/application support/addressbook", "library/application support/com.apple.tcc",
    "library/application support/mobilesync", "library/application support/tengpan", "library/application support/knowledge",
];
/// 本身受保护，里面具体的子项按规则处理。
const EXACT: &[&str] = &[
    "desktop", "documents", "downloads", "movies", "music", "pictures", "public", "applications", "library", "library/caches",
    "library/application support", "library/logs", "library/developer", "library/developer/xcode", "library/developer/coresimulator",
    ".claude", ".codex", ".config", ".local", ".local/share", ".cache", ".cargo", ".npm", ".bun",
    "go", "go/pkg", ".colima", ".lima", "library/pnpm",
];

/// 照片图库、应用包、.git 里面的内容。缓存目录里的 com.example.app 是目录名，不是应用包。
fn bundle(r: &str) -> bool {
    let caches = r.starts_with("library/caches/");
    r.split('/').enumerate().any(|(i, c)| c.ends_with(".photoslibrary") || c == ".git" || (c.ends_with(".app") && !(caches && i == 2)))
}

/// rel 是相对个人目录的路径。大小写不敏感，因为默认的 APFS 卷不区分大小写。
pub fn protected_rel(rel: &str) -> Option<Why> {
    let r = rel.trim_matches('/').to_lowercase();
    if r.is_empty() {
        return Some(Why::Exact);
    }
    let within = |a: &str, b: &str| a == b || (a.len() > b.len() && a.starts_with(b) && a.as_bytes()[b.len()] == b'/');
    if TREES.iter().any(|t| within(&r, t)) || bundle(&r) {
        return Some(Why::Tree);
    }
    // 自己是保护目录，或者是某个保护目录的上级
    if EXACT.iter().chain(TREES).any(|t| within(t, &r)) {
        return Some(Why::Exact);
    }
    None
}

/// 校验一个要处理的路径，返回解析后的真实路径。解析后的复查只能否决，不能放行。
pub fn check_path(home: &Path, p: &Path) -> Result<PathBuf, String> {
    let s = p.to_str().ok_or("路径不是合法的 UTF-8")?;
    if s.is_empty() || !p.is_absolute() {
        return Err("路径为空或不是绝对路径".into());
    }
    if s.chars().any(|c| c.is_control()) {
        return Err("路径里有控制字符".into());
    }
    if p.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) || s.contains("/./") || s.contains("//") {
        return Err("路径里有 . 或 ..".into());
    }
    let one = |home: &Path, p: &Path| -> Result<(), String> {
        let rel = p.strip_prefix(home).map_err(|_| "不在你的个人目录里".to_string())?;
        if p.components().count() < 4 {
            return Err("层级太浅".into());
        }
        match protected_rel(&rel.to_string_lossy()) {
            Some(_) => Err("受保护的位置".into()),
            None => Ok(()),
        }
    };
    one(home, p)?;
    let st = sys::lstat(p).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "已经不在了".to_string() } else { format!("读不到：{e}") })?;
    if sys::is_link(&st) {
        return Err("这是一个符号链接".into());
    }
    let (real_home, real) = (std::fs::canonicalize(home).map_err(|e| e.to_string())?, std::fs::canonicalize(p).map_err(|e| e.to_string())?);
    one(&real_home, &real).map_err(|e| format!("真实位置在别处：{e}"))?;
    if sys::lstat(&real_home).map_err(|e| e.to_string())?.st_dev != st.st_dev {
        return Err("在另一个磁盘上，第一版不处理".into());
    }
    Ok(real)
}

pub struct Procs(pub Vec<String>);

/// 正在运行的程序。读不到返回 Err，调用方按「可能在用」处理。
pub fn processes() -> Result<Procs, String> {
    let (ok, out, _) = sys::run(Path::new("/bin/ps"), &["-axo", "comm="], None, &[], 5).map_err(|e| e.to_string())?;
    if !ok || out.is_empty() {
        return Err("读不到进程列表".into());
    }
    Ok(Procs(out.lines().map(|l| l.trim().to_string()).collect()))
}

impl Procs {
    /// 按应用名或程序名精确匹配，不做子串匹配。
    pub fn has(&self, name: &str) -> bool {
        let app = format!("/{name}.app/");
        self.0.iter().any(|c| c.rsplit('/').next() == Some(name) || c.contains(&app))
    }
    pub fn apps(&self) -> Vec<String> {
        let mut v: Vec<String> = self.0.iter().filter_map(|c| {
            let i = c.find(".app/")?;
            (c.starts_with("/Applications/") || c.starts_with("/Users/")).then(|| c[..i].rsplit('/').next().unwrap_or("").to_string())
        }).collect();
        v.sort();
        v.dedup();
        v
    }
    /// 缓存目录名（可能是反向域名，也可能是应用名）对应的应用是否在运行。
    pub fn owner_of(&self, dir: &str) -> Option<String> {
        let d = dir.to_lowercase();
        let last = d.rsplit('.').next().unwrap_or(&d).to_string();
        self.apps().into_iter().find(|a| {
            let a = a.to_lowercase();
            a == d || a == last || a.replace(' ', "") == last || a.split(' ').any(|w| w.len() > 3 && w == last)
        })
    }
}

static OPEN: Mutex<Option<(std::time::Instant, Result<Vec<String>, String>)>> = Mutex::new(None);

/// 当前用户打开着的文件。一次 lsof 供一批检查用，10 秒内复用。
pub fn open_files(fresh: bool) -> Result<Vec<String>, String> {
    let mut g = OPEN.lock().unwrap();
    if let Some((t, r)) = &*g {
        if !fresh && t.elapsed().as_secs() < 10 {
            return r.clone();
        }
    }
    let uid = unsafe { libc::getuid() }.to_string();
    let r = sys::run(Path::new("/usr/sbin/lsof"), &["-n", "-P", "-w", "-F", "n", "-u", &uid], None, &[], 20)
        .map_err(|e| format!("查不到哪些文件正在使用：{e}"))
        .and_then(|(_, o, _)| {
            let v: Vec<String> = o.lines().filter_map(|l| l.strip_prefix("n/")).map(|l| format!("/{l}")).collect();
            if v.is_empty() { Err("查不到哪些文件正在使用".into()) } else { Ok(v) }
        });
    *g = Some((std::time::Instant::now(), r.clone()));
    r
}

/// 有程序正在使用这个位置里的文件时，返回其中一个。
pub fn in_use(p: &Path, fresh: bool) -> Result<Option<String>, String> {
    let pre = format!("{}/", p.to_string_lossy());
    let me = p.to_string_lossy();
    Ok(open_files(fresh)?.into_iter().find(|f| f.starts_with(&pre) || *f == me))
}

static CWD: Mutex<Option<(std::time::Instant, Result<Vec<(String, PathBuf)>, String>)>> = Mutex::new(None);

/// 工作目录在 dir 里的开发进程（dev server、编译器）。它们可能随时读依赖和构建目录。
pub fn dev_process_in(dir: &Path) -> Result<Option<String>, String> {
    const DEV: [&str; 14] = ["node", "bun", "deno", "cargo", "rustc", "next-server", "python", "python3", "java", "ruby", "go", "swift-build", "vite", "esbuild"];
    let mut g = CWD.lock().unwrap();
    if g.as_ref().is_none_or(|(t, _)| t.elapsed().as_secs() >= 10) {
        let uid = unsafe { libc::getuid() }.to_string();
        let r = sys::run(Path::new("/usr/sbin/lsof"), &["-n", "-P", "-w", "-a", "-d", "cwd", "-F", "cn", "-u", &uid], None, &[], 20).map_err(|e| format!("查不到正在运行的开发进程：{e}")).map(|(_, o, _)| {
            let (mut v, mut c) = (vec![], String::new());
            for l in o.lines() {
                if let Some(x) = l.strip_prefix('c') { c = x.to_string(); }
                if let Some(x) = l.strip_prefix('n') { v.push((c.clone(), PathBuf::from(x))); }
            }
            v
        });
        *g = Some((std::time::Instant::now(), r));
    }
    let v = g.as_ref().unwrap().1.clone()?;
    Ok(v.into_iter().find(|(c, p)| p.starts_with(dir) && DEV.contains(&c.to_lowercase().as_str())).map(|(c, _)| c))
}

const GIT: &str = "/usr/bin/git";

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let (ok, o, e) = sys::run(Path::new(GIT), args, Some(dir), &[("GIT_OPTIONAL_LOCKS", "0"), ("LC_ALL", "C")], 15).map_err(|e| e.to_string())?;
    if ok { Ok(o) } else { Err(e.lines().next().unwrap_or("git 出错").to_string()) }
}

/// 最近的 Git 仓库根目录（含 .git 的目录），只在个人目录内找。
pub fn repo_of(home: &Path, p: &Path) -> Option<PathBuf> {
    p.ancestors().take_while(|a| a.starts_with(home) && *a != home).find(|a| a.join(".git").exists()).map(|a| a.to_path_buf())
}

/// 位置里有没有被 Git 跟踪的文件。
pub fn tracked(home: &Path, p: &Path) -> Result<bool, String> {
    let Some(parent) = p.parent() else { return Err("没有上级目录".into()) };
    if repo_of(home, parent).is_none() {
        return Ok(false);
    }
    let name = p.file_name().and_then(|n| n.to_str()).ok_or("名字不合法")?;
    Ok(!git(parent, &["ls-files", "-z", "--", name])?.is_empty())
}

#[derive(Default, Clone, Debug, serde::Serialize)]
pub struct WorktreeState {
    pub branch: String,
    pub uncommitted: usize,
    pub unpushed: usize,
    pub stashes: usize,
    /// 被忽略但重做不了的文件，例如 .env、本地数据库
    pub precious: Vec<String>,
    pub last_commit: i64,
    pub is_linked: bool,
}

pub fn precious(name: &str) -> bool {
    let n = name.rsplit('/').next().unwrap_or(name).to_lowercase();
    if n == "build.db" {
        return false; // SwiftPM 的构建状态
    }
    (n == ".env" || (n.starts_with(".env.") && !n.ends_with(".example") && !n.ends_with(".sample") && !n.ends_with(".template")))
        || n.ends_with(".pem") || n.ends_with(".p12") || n.ends_with(".key") || n.ends_with("-keypair.json") || n.starts_with("id_rsa") || n.starts_with("id_ed25519")
        || n.ends_with(".sqlite") || n.ends_with(".sqlite3") || n.ends_with(".db")
}

pub fn worktree(dir: &Path) -> Result<WorktreeState, String> {
    let st = git(dir, &["status", "--porcelain", "--ignored", "-z"])?;
    let mut w = WorktreeState { is_linked: dir.join(".git").is_file(), ..Default::default() };
    for l in st.split('\0').filter(|l| l.len() > 3) {
        if let Some(f) = l.strip_prefix("!! ") {
            if precious(f) {
                w.precious.push(f.to_string());
            }
        } else {
            w.uncommitted += 1;
        }
    }
    w.branch = git(dir, &["rev-parse", "--abbrev-ref", "HEAD"])?.trim().to_string();
    w.unpushed = git(dir, &["rev-list", "--count", "HEAD", "--not", "--remotes"])?.trim().parse().map_err(|_| "读不到未推送的提交".to_string())?;
    w.last_commit = git(dir, &["log", "-1", "--format=%ct"])?.trim().parse().unwrap_or(0);
    w.stashes = git(dir, &["stash", "list"])?.lines().count();
    Ok(w)
}

pub fn last_commit(dir: &Path) -> Option<i64> {
    git(dir, &["log", "-1", "--format=%ct"]).ok()?.trim().parse().ok()
}

/// 应用卸载专用的检查：只认「应用程序」文件夹里的第三方应用，和名字与应用编号完全一致的残留。
pub fn check_app(home: &Path, p: &Path) -> Result<(), String> {
    let st = sys::lstat(p).map_err(|_| "已经不在了".to_string())?;
    if sys::is_link(&st) {
        return Err("这是一个符号链接".into());
    }
    let (parent, name) = (p.parent().ok_or("没有上级目录")?, p.file_name().and_then(|n| n.to_str()).ok_or("名字不合法")?);
    if name.ends_with(".app") && (parent == Path::new("/Applications") || parent == home.join("Applications")) {
        return Ok(());
    }
    let rel = parent.strip_prefix(home).ok().and_then(|r| r.to_str()).ok_or("位置不对")?;
    let id = name.trim_end_matches(".plist").trim_end_matches(".savedState").trim_end_matches(".binarycookies");
    if LEFTOVER_DIRS.contains(&rel) && bundle_id_ok(id) { Ok(()) } else { Err("不是可以卸载的内容".into()) }
}

pub const LEFTOVER_DIRS: [&str; 8] = ["Library/Application Support", "Library/Caches", "Library/Preferences", "Library/Logs", "Library/Saved Application State", "Library/HTTPStorages", "Library/WebKit", "Library/Containers"];

pub fn bundle_id_ok(id: &str) -> bool {
    id.split('.').count() >= 3 && !id.to_lowercase().starts_with("com.apple.") && id.split('.').all(|c| !c.is_empty() && c.chars().all(|x| x.is_ascii_alphanumeric() || x == '-' || x == '_'))
}
