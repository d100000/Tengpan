//! 找大户：空间地图、大文件、重复文件、应用、文件整理。全部只读，动手仍走 `delete`。
use crate::guard;
use crate::scan::{BigFile, Progress, Tree};
use crate::sys;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

#[derive(Serialize)]
pub struct MapNode {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub newest: i64,
    pub dir: bool,
    /// 最占地方的几个下级，用来画嵌套的小块
    pub kids: Vec<(String, u64)>,
    pub more: bool,
}

/// 一层目录的方块。占比太小的合并成「其他」。
pub fn map(tree: &Tree, p: &Path) -> Option<(u64, Vec<MapNode>)> {
    let id = tree.find(p)?;
    let n = &tree.nodes[id as usize];
    let mut v: Vec<MapNode> = n.kids.iter().map(|&k| {
        let c = &tree.nodes[k as usize];
        let mut kk: Vec<(String, u64)> = c.kids.iter().map(|&x| (tree.nodes[x as usize].name.to_string(), tree.nodes[x as usize].total)).collect();
        kk.sort_by(|a, b| b.1.cmp(&a.1));
        kk.truncate(6);
        MapNode { name: c.name.to_string(), path: p.join(&*c.name).to_string_lossy().into_owned(), size: c.total, newest: c.newest, dir: true, more: !c.kids.is_empty(), kids: kk }
    }).collect();
    let mut left = n.own;
    for b in tree.big.iter().filter(|b| b.dir == id).take(40) {
        left = left.saturating_sub(b.alloc);
        v.push(MapNode { name: b.name.to_string(), path: p.join(&*b.name).to_string_lossy().into_owned(), size: b.alloc, newest: b.mtime, dir: false, kids: vec![], more: false });
    }
    v.sort_by(|a, b| b.size.cmp(&a.size));
    let cut = n.total / 500;
    let small: u64 = v.iter().filter(|x| x.size <= cut).map(|x| x.size).sum::<u64>() + left;
    v.retain(|x| x.size > cut);
    v.truncate(60);
    if small > 0 {
        v.push(MapNode { name: "其他零散内容".into(), path: String::new(), size: small, newest: 0, dir: false, kids: vec![], more: false });
    }
    Some((n.total, v))
}

#[derive(Serialize, Clone)]
pub struct FileRow {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub mtime: i64,
    pub kind: &'static str,
}

pub fn kind_of(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|x| x.1.to_lowercase()).as_deref().unwrap_or("") {
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "mxf" | "prores" => "视频",
        "mp3" | "wav" | "m4a" | "aac" | "flac" | "aiff" => "音频",
        "png" | "jpg" | "jpeg" | "heic" | "gif" | "webp" | "tiff" | "psd" | "svg" | "raw" | "dng" => "图片",
        "zip" | "tar" | "gz" | "tgz" | "7z" | "rar" | "xz" | "zst" | "bz2" => "压缩包",
        "dmg" | "pkg" | "iso" | "xip" | "exe" | "msi" | "apk" | "ipa" => "安装包",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "key" | "pages" | "numbers" | "md" | "txt" | "csv" | "epub" => "文档",
        "gguf" | "safetensors" | "onnx" | "bin" | "pt" => "模型与数据",
        _ => "其他",
    }
}

/// 用户自己的文件：不进资源库、依赖目录、版本库和应用包。
fn mine(home: &Path, p: &Path) -> bool {
    p.strip_prefix(home).is_ok_and(|r| {
        !r.starts_with("Library") && !r.components().any(|c| {
            let s = c.as_os_str().to_string_lossy();
            matches!(&*s, "node_modules" | "target" | ".git" | ".Trash" | "site-packages" | ".venv" | ".next" | ".build") || s.ends_with(".app") || s.ends_with(".photoslibrary")
        }) && !r.components().next().is_some_and(|c| c.as_os_str().to_string_lossy().starts_with('.') || matches!(c.as_os_str().to_str(), Some("go" | "sdk")))
    })
}

fn row(tree: &Tree, b: &BigFile) -> FileRow {
    FileRow { path: tree.path(b.dir).join(&*b.name).to_string_lossy().into_owned(), name: b.name.to_string(), size: b.alloc, mtime: b.mtime, kind: kind_of(&b.name) }
}

pub fn big(tree: &Tree, home: &Path, n: usize) -> Vec<FileRow> {
    tree.big.iter().filter(|b| b.alloc >= 50_000_000).map(|b| row(tree, b)).filter(|r| mine(home, Path::new(&r.path))).take(n).collect()
}

/// 自然语言查找转成的条件。在本机执行，文件列表不出本机。
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Query {
    #[serde(default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub name_contains: Vec<String>,
    #[serde(default)]
    pub min_mb: f64,
    #[serde(default)]
    pub max_mb: f64,
    /// 多少天以内改过，0 表示不限
    #[serde(default)]
    pub within_days: f64,
    /// 多少天以前改的，0 表示不限
    #[serde(default)]
    pub older_than_days: f64,
}

pub fn query(tree: &Tree, home: &Path, q: &Query) -> Vec<FileRow> {
    let now = sys::now();
    tree.big.iter().filter(|b| {
        let mb = b.alloc as f64 / 1e6;
        let days = (now - b.mtime) as f64 / 86400.0;
        let nm = b.name.to_lowercase();
        mb >= q.min_mb && (q.max_mb <= 0.0 || mb <= q.max_mb) && (q.within_days <= 0.0 || days <= q.within_days) && (q.older_than_days <= 0.0 || days >= q.older_than_days)
            && (q.kinds.is_empty() || q.kinds.iter().any(|k| k == kind_of(&b.name)))
            && (q.name_contains.is_empty() || q.name_contains.iter().any(|s| nm.contains(&s.to_lowercase())))
    }).map(|b| row(tree, b)).filter(|r| mine(home, Path::new(&r.path))).take(300).collect()
}

#[derive(Serialize)]
pub struct DupGroup {
    pub size: u64,
    pub files: Vec<FileRow>,
    /// 建议保留的那一份（最早的、路径最短的）
    pub keep: usize,
    /// 已经和保留的那份共用数据块，删掉不会释放
    pub shared: Vec<bool>,
}

/// 大小相同 → 头尾各 64 KB 相同 → 全文哈希相同，才算重复。
pub fn dups(tree: &Tree, home: &Path, pg: &Progress) -> Vec<DupGroup> {
    let mut by: HashMap<u64, Vec<&BigFile>> = HashMap::new();
    for b in &tree.big {
        by.entry(b.size).or_default().push(b);
    }
    let mut out = vec![];
    for (size, v) in by.into_iter().filter(|(_, v)| v.len() > 1) {
        let mut seen = std::collections::HashSet::new();
        let v: Vec<(&BigFile, PathBuf)> = v.into_iter().map(|b| (b, tree.path(b.dir).join(&*b.name))).filter(|(b, p)| mine(home, p) && seen.insert(b.ino)).collect();
        for g in split(v, |p| ends(p, size)) {
            if pg.cancel.load(Relaxed) {
                return out;
            }
            for g in split(g, |p| { pg.bytes.fetch_add(size, Relaxed); full(p) }) {
                let mut files: Vec<(FileRow, u64)> = g.iter().map(|(b, p)| (row(tree, b), clone_id(p))).collect();
                files.sort_by(|a, b| a.0.mtime.cmp(&b.0.mtime).then(a.0.path.len().cmp(&b.0.path.len())));
                let c0 = files[0].1;
                out.push(DupGroup { size, keep: 0, shared: files.iter().enumerate().map(|(i, f)| i > 0 && c0 != 0 && f.1 == c0).collect(), files: files.into_iter().map(|f| f.0).collect() });
            }
        }
    }
    out.sort_by(|a, b| (b.size * (b.files.len() as u64 - 1)).cmp(&(a.size * (a.files.len() as u64 - 1))));
    out
}

fn split<'a>(v: Vec<(&'a BigFile, PathBuf)>, h: impl Fn(&Path) -> Option<u128>) -> Vec<Vec<(&'a BigFile, PathBuf)>> {
    if v.len() < 2 {
        return vec![];
    }
    let mut m: HashMap<u128, Vec<_>> = HashMap::new();
    for x in v {
        if let Some(k) = h(&x.1) {
            m.entry(k).or_default().push(x);
        }
    }
    m.into_values().filter(|g| g.len() > 1).collect()
}

fn ends(p: &Path, size: u64) -> Option<u128> {
    use std::os::unix::fs::FileExt;
    let f = std::fs::File::open(p).ok()?;
    let mut b = vec![0u8; 131072];
    let n = f.read_at(&mut b[..65536], 0).ok()?;
    let m = f.read_at(&mut b[65536..], size.saturating_sub(65536)).ok()?;
    Some(xxhash_rust::xxh3::xxh3_128(&b[..65536 + m.max(n.saturating_sub(65536))]))
}

fn full(p: &Path) -> Option<u128> {
    use std::io::Read;
    let mut f = std::fs::File::open(p).ok()?;
    let mut h = xxhash_rust::xxh3::Xxh3::new();
    let mut b = vec![0u8; 1 << 20];
    loop {
        match f.read(&mut b).ok()? {
            0 => return Some(h.digest128()),
            n => h.update(&b[..n]),
        }
    }
}

fn clone_id(p: &Path) -> u64 {
    let (Some(d), Some(n)) = (p.parent(), p.file_name()) else { return 0 };
    let mut id = 0;
    if let Ok(fd) = sys::open_dir(d) {
        let _ = sys::read_dir_bulk(fd.0, true, &mut vec![], |e| {
            if e.name == n.to_string_lossy().as_bytes() {
                id = e.clone_id;
            }
        });
    }
    id
}

#[derive(Serialize, Clone)]
pub struct App {
    pub name: String,
    pub path: String,
    pub bundle_id: String,
    pub version: String,
    pub size: u64,
    pub last_used: Option<String>,
    pub running: bool,
    pub apple: bool,
    pub leftovers: Vec<(String, u64)>,
}

pub fn apps(tree: &Tree, home: &Path, system: bool) -> Vec<App> {
    let procs = guard::processes().ok();
    let list: Vec<PathBuf> = system.then(|| PathBuf::from("/Applications")).into_iter().chain([home.join("Applications")]).flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "app") && !p.is_symlink()).collect();
    let mut out = vec![];
    for ch in list.chunks(8) {
        std::thread::scope(|s| {
            let hs: Vec<_> = ch.iter().map(|p| s.spawn(|| app(tree, home, p, procs.as_ref()))).collect();
            out.extend(hs.into_iter().filter_map(|h| h.join().ok()));
        });
    }
    out.sort_by(|a, b| b.size.cmp(&a.size));
    out
}

fn app(tree: &Tree, home: &Path, p: &Path, procs: Option<&guard::Procs>) -> App {
    let plist = p.join("Contents/Info.plist").to_string_lossy().into_owned();
    let get = |k: &str| sys::run(Path::new("/usr/bin/plutil"), &["-extract", k, "raw", "-o", "-", &plist], None, &[], 5).ok().filter(|r| r.0).map(|r| r.1.trim().to_string()).unwrap_or_default();
    let id = get("CFBundleIdentifier");
    let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let used = sys::run(Path::new("/usr/bin/mdls"), &["-raw", "-name", "kMDItemLastUsedDate", &p.to_string_lossy()], None, &[], 5).ok().map(|r| r.1.trim().chars().take(10).collect::<String>()).filter(|s| s.starts_with("20"));
    let mut left = vec![];
    if guard::bundle_id_ok(&id) {
        for d in guard::LEFTOVER_DIRS {
            // 容器目录需要授权，没有权限时直接跳过，不去触发系统弹窗
            if d == "Library/Containers" && tree.find(&home.join(d)).is_none_or(|i| tree.nodes[i as usize].total == 0) {
                continue;
            }
            for f in [id.clone(), format!("{id}.plist"), format!("{id}.savedState"), format!("{id}.binarycookies")] {
                let q = home.join(d).join(&f);
                if let Ok(st) = sys::lstat(&q) {
                    let sz = tree.find(&q).map(|i| tree.nodes[i as usize].total).unwrap_or(st.st_blocks as u64 * 512);
                    left.push((q.to_string_lossy().into_owned(), sz));
                }
            }
        }
    }
    App { size: tree.find(p).map(|i| tree.nodes[i as usize].total).unwrap_or(0), running: procs.is_none_or(|x| x.has(&name) || x.0.iter().any(|c| c.starts_with(&*format!("{}/", p.display())))), apple: id.starts_with("com.apple."), version: get("CFBundleShortVersionString"), path: p.to_string_lossy().into_owned(), name, bundle_id: id, last_used: used, leftovers: left }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Move {
    pub from: PathBuf,
    pub to: PathBuf,
    pub kind: String,
    pub size: u64,
}

/// 文件整理的方案：只看下载和桌面最外层的文件，按类型归到同一个文件夹下的分类里。
pub fn organize(home: &Path) -> Vec<Move> {
    let now = sys::now();
    let mut out = vec![];
    for d in ["Downloads", "Desktop"] {
        let dir = home.join(d);
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let Ok(st) = sys::lstat(&e.path()) else { continue };
            // 今天刚动过的、隐藏的、没下载完的都不碰
            if n.starts_with('.') || st.st_mode & libc::S_IFMT != libc::S_IFREG || now - st.st_mtime < 86400 || [".crdownload", ".download", ".part"].iter().any(|x| n.ends_with(x)) {
                continue;
            }
            let k = kind_of(&n);
            if k != "其他" {
                out.push(Move { from: e.path(), to: dir.join(k).join(&n), kind: k.into(), size: st.st_blocks as u64 * 512 });
            }
        }
    }
    out.sort_by(|a, b| a.kind.cmp(&b.kind).then(b.size.cmp(&a.size)));
    out
}
