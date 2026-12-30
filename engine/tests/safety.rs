//! 安全边界：每一条对应方案第 8、9 节的一条承诺。
mod common;
use common::*;
use std::os::unix::fs::symlink;
use tengpan::{delete::{self, State}, guard, items, rules, sys};

#[test]
fn protected_paths_are_refused() {
    let s = Sb::new();
    for p in [".ssh/id_x", ".SSH/id_x", ".aws/credentials", "Library/Keychains/a.db", "Library/Containers/a/b", "Library/Application Support/Google/Chrome/Default", ".config/gh/hosts.yml", "Library/Mobile Documents/a", "proj/.git/objects", "Pictures/x.photoslibrary/a", "Applications/A.app/x"] {
        s.text(p, "x");
        assert!(guard::check_path(&s.ctx.home, &s.p(p)).is_err(), "{p} 应当被拒绝");
    }
    for p in ["Documents", "Downloads", "Library", "Library/Caches", ".claude", ".config", ".cargo"] {
        std::fs::create_dir_all(s.p(p)).unwrap();
        assert!(guard::check_path(&s.ctx.home, &s.p(p)).is_err(), "{p} 本身应当被拒绝");
    }
    s.text("Library/Caches/foo/a", "x");
    assert!(guard::check_path(&s.ctx.home, &s.p("Library/Caches/foo")).is_ok());
}

#[test]
fn weird_paths_are_refused() {
    let s = Sb::new();
    s.text("a/b/c", "x");
    let h = &s.ctx.home;
    for p in ["".into(), "relative/x".into(), "/".into(), "/Users".into(), "/etc/hosts".into(), format!("{}/a/../../x", h.display()), format!("{}/a//b", h.display()), format!("{}/a/./b", h.display()), format!("{}/a/b\n", h.display()), h.display().to_string()] {
        assert!(guard::check_path(h, std::path::Path::new(&p)).is_err(), "{p:?} 应当被拒绝");
    }
}

#[test]
fn symlinks_cannot_escape() {
    let s = Sb::new();
    s.text(".ssh/id", "secret");
    std::fs::create_dir_all(s.p("work")).unwrap();
    symlink(s.p(".ssh"), s.p("work/cache")).unwrap();
    assert!(guard::check_path(&s.ctx.home, &s.p("work/cache")).is_err());
    // 中间一级是链接时，按真实位置再查一次
    s.text(".ssh/sub/a", "x");
    assert!(guard::check_path(&s.ctx.home, &s.p("work/cache/sub")).is_err());
}

#[test]
fn delete_does_not_follow_links_inside() {
    let s = Sb::new();
    s.node_project("proj");
    let keep = s.text("precious/keep.txt", "keep");
    symlink(s.p("precious"), s.p("proj/node_modules/link")).unwrap();
    let v = s.items();
    let r = s.clean(&[by(&v, "node-modules")[0].clone()]);
    assert_eq!(r.entries[0].state, State::Freed, "{}", r.entries[0].note);
    assert!(!s.p("proj/node_modules").exists());
    assert_eq!(std::fs::read_to_string(keep).unwrap(), "keep");
    assert!(s.p("proj/package.json").exists() && s.p("proj/src/index.js").exists());
    // 不留下临时改名的目录
    assert_eq!(std::fs::read_dir(s.p("proj")).unwrap().count(), 2);
}

#[test]
fn swapped_target_is_skipped() {
    let s = Sb::new();
    s.node_project("proj");
    let it = by(&s.items(), "node-modules")[0].clone();
    // 扫描之后，目录被换成同名的另一个
    std::fs::rename(s.p("proj/node_modules"), s.p("proj/old")).unwrap();
    s.text("proj/node_modules/mine.txt", "不要删我");
    let r = s.clean(&[it]);
    assert_eq!(r.entries[0].state, State::Skipped);
    assert!(s.p("proj/node_modules/mine.txt").exists());
}

#[test]
fn swapped_for_symlink_is_skipped() {
    let s = Sb::new();
    s.node_project("proj");
    let it = by(&s.items(), "node-modules")[0].clone();
    s.text("precious/a", "x");
    std::fs::rename(s.p("proj/node_modules"), s.p("proj/old")).unwrap();
    symlink(s.p("precious"), s.p("proj/node_modules")).unwrap();
    assert_eq!(s.clean(&[it]).entries[0].state, State::Skipped);
    assert!(s.p("precious/a").exists());
}

#[test]
fn changed_after_scan_is_skipped() {
    let s = Sb::new();
    s.node_project("proj");
    let it = by(&s.items(), "node-modules")[0].clone();
    s.text("proj/node_modules/new-file", "x");
    let r = s.clean(&[it]);
    assert_eq!(r.entries[0].state, State::Skipped);
    assert!(r.entries[0].note.contains("内容变了"));
}

#[test]
fn file_in_use_is_skipped() {
    let s = Sb::new();
    s.node_project("proj");
    let it = by(&s.items(), "node-modules")[0].clone();
    let _open = std::fs::File::open(s.p("proj/node_modules/pkg0/lib/index.js")).unwrap();
    guard::open_files(true).unwrap();
    assert!(guard::in_use(&s.p("proj/node_modules"), false).unwrap().is_some());
    let r = s.clean(&[it]);
    assert_eq!(r.entries[0].state, State::Skipped, "{}", r.entries[0].note);
    drop(_open);
    guard::open_files(true).unwrap();
}

#[test]
fn tracked_files_block() {
    let s = Sb::new();
    s.node_project("proj");
    git(&s.p("proj"), &["init", "-q"]);
    git(&s.p("proj"), &["add", "-f", "node_modules/pkg0"]);
    let v = s.items();
    assert!(by(&v, "node-modules")[0].block.as_deref().unwrap().contains("Git"));
    assert_eq!(s.clean(&[by(&v, "node-modules")[0].clone()]).entries[0].state, State::Skipped);
    assert!(s.p("proj/node_modules/pkg0").exists());
}

#[test]
fn build_dir_with_secrets_needs_confirmation() {
    let s = Sb::new();
    s.text("r/Cargo.toml", "");
    s.text("r/target/CACHEDIR.TAG", "");
    s.file("r/target/debug/a.o", 64);
    s.text("r/target/deploy/program-keypair.json", "[1]");
    let v = s.items();
    let i = by(&v, "rust-target")[0];
    assert_eq!((i.tier, i.action), (rules::Tier::Confirm, rules::Action::Trash));
}

#[test]
fn target_without_marker_is_not_listed() {
    let s = Sb::new();
    s.file("novel/target/chapter1.txt", 64); // 用户自己取名叫 target 的目录
    s.text("half/Cargo.toml", "");
    s.file("half/target/x", 64); // 没有 CACHEDIR.TAG
    s.file("tool/node_modules/x", 64); // 旁边没有 package.json
    assert!(s.items().is_empty());
}

#[test]
fn tool_owned_dependencies_are_not_listed() {
    let s = Sb::new();
    s.node_project(".vscode/extensions/foo");
    s.node_project("Library/Application Support/Some/app");
    s.node_project("Apps/My.app/Contents/Resources/app");
    s.node_project("proj/.desktop-build/out");
    s.node_project("proj/vendor/x"); // vendor 里不再当项目根
    assert!(by(&s.items(), "node-modules").is_empty());
}

fn repo_with_worktree(s: &Sb) {
    std::fs::create_dir_all(s.p("remote")).unwrap();
    git(&s.p("remote"), &["init", "-q", "--bare"]);
    s.text("repo/a.txt", "a");
    s.text("repo/.gitignore", "node_modules\n.env\n.claude\n");
    let r = s.p("repo");
    git(&r, &["init", "-q"]);
    git(&r, &["add", "."]);
    git(&r, &["commit", "-qm", "a"]);
    git(&r, &["remote", "add", "origin", s.p("remote").to_str().unwrap()]);
    git(&r, &["push", "-q", "origin", "main"]);
    git(&r, &["worktree", "add", "-q", "-b", "wt", ".claude/worktrees/wt"]);
}

#[test]
fn worktree_with_work_is_blocked_and_clean_one_is_removed() {
    let s = Sb::new();
    repo_with_worktree(&s);
    let w = s.p("repo/.claude/worktrees/wt");
    std::fs::write(w.join("new.txt"), "未提交").unwrap();
    assert!(by(&s.items(), "worktree")[0].block.as_deref().unwrap().contains("未提交"));
    git(&w, &["add", "."]);
    git(&w, &["commit", "-qm", "b"]);
    assert!(by(&s.items(), "worktree")[0].block.as_deref().unwrap().contains("未推送"));
    git(&w, &["push", "-q", "origin", "wt"]);
    std::fs::write(w.join(".env"), "K=1").unwrap();
    let it = by(&s.items(), "worktree")[0].clone();
    assert!(it.block.is_none(), "{:?}", it.block);
    assert!(it.warn.iter().any(|x| x.contains(".env")));
    std::fs::remove_file(w.join(".env")).unwrap();
    let it = by(&s.items(), "worktree")[0].clone();
    let r = s.clean(&[it]);
    assert_eq!(r.entries[0].state, State::Freed, "{}", r.entries[0].note);
    assert!(!w.exists() && s.p("repo/a.txt").exists());
}

#[test]
fn receipt_must_be_writable_before_deleting() {
    use std::os::unix::fs::PermissionsExt;
    let s = Sb::new();
    s.node_project("proj");
    let it = by(&s.items(), "node-modules")[0].clone();
    std::fs::create_dir_all(&s.ctx.data).unwrap();
    std::fs::set_permissions(&s.ctx.data, std::fs::Permissions::from_mode(0o500)).unwrap();
    let r = delete::clean(&s.ctx, &[it], "test", &|_, _, _, _| {});
    std::fs::set_permissions(&s.ctx.data, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(r.is_err());
    assert!(s.p("proj/node_modules/pkg0").exists());
}

#[test]
fn immutable_files_are_reported_not_forced() {
    let s = Sb::new();
    s.node_project("proj");
    let f = s.p("proj/node_modules/pkg3/lib/index.js");
    let it = by(&s.items(), "node-modules")[0].clone();
    let set = |p: &std::path::Path, v: u32| unsafe { libc_chflags(p, v) };
    set(&f, 0x2);
    let r = s.clean(&[it]);
    let e = &r.entries[0];
    assert_eq!(e.state, State::Failed);
    let left = e.now_at.as_ref().unwrap().join("pkg3/lib/index.js");
    assert!(left.exists());
    set(&left, 0);
}
unsafe fn libc_chflags(p: &std::path::Path, v: u32) {
    extern "C" { fn chflags(p: *const std::ffi::c_char, f: u32) -> i32; }
    assert_eq!(chflags(sys::cstr(p).unwrap().as_ptr(), v), 0);
}

#[test]
fn trash_put_back_and_empty() {
    let s = Sb::new();
    s.file("Library/Caches/com.demo.app/blob", 256);
    s.file("Library/Caches/com.demo.two/blob", 128);
    s.file(".Trash/用户自己扔的.txt", 4);
    let v = s.items();
    let g: Vec<_> = by(&v, "app-cache-other").into_iter().cloned().collect();
    assert_eq!(g.len(), 2);
    let r = s.clean(&g);
    assert!(r.entries.iter().all(|e| e.state == State::InTrash), "{:?}", r.entries);
    assert_eq!(r.freed, 0);
    assert!(r.in_trash >= 384 * 1024);
    let r2 = delete::put_back(&s.ctx, &r.id).unwrap();
    assert!(r2.entries.iter().all(|e| e.state == State::PutBack) && r2.in_trash == 0);
    assert!(s.p("Library/Caches/com.demo.app/blob").exists());
    let v = s.items();
    let g: Vec<_> = by(&v, "app-cache-other").into_iter().cloned().collect();
    let r = s.clean(&g);
    let r = delete::empty(&s.ctx, &r.id, &|_, _, _, _| {}).unwrap();
    assert!(r.entries.iter().all(|e| e.state == State::Emptied) && r.freed >= 384 * 1024);
    // 只清空自己放进去的
    assert!(s.p(".Trash/用户自己扔的.txt").exists());
    assert_eq!(std::fs::read_dir(s.p(".Trash")).unwrap().count(), 1);
}

#[test]
fn put_back_never_overwrites() {
    let s = Sb::new();
    s.file("Library/Caches/com.demo.app/blob", 64);
    let r = s.clean(&[by(&s.items(), "app-cache-other")[0].clone()]);
    s.text("Library/Caches/com.demo.app/new", "新的");
    let r = delete::put_back(&s.ctx, &r.id).unwrap();
    assert_eq!(r.entries[0].state, State::InTrash);
    assert!(r.entries[0].note.contains("没有覆盖"));
    assert!(s.p("Library/Caches/com.demo.app/new").exists());
}

#[test]
fn interrupted_run_is_recovered() {
    let s = Sb::new();
    s.node_project("proj");
    let it = by(&s.items(), "node-modules")[0].clone();
    // 模拟：改名之后、删除途中断电
    let tmp = s.p("proj/.node_modules.tengpan-9-0001");
    std::fs::rename(s.p("proj/node_modules"), &tmp).unwrap();
    let st = sys::lstat(&tmp).unwrap();
    let e = delete::Entry { id: it.id.clone(), name: "x".into(), path: it.path.clone(), action: it.action, action_label: String::new(), occ: 1, free: 1, files: 1, back: String::new(), why: String::new(), state: State::Started, note: String::new(), now_at: Some(tmp.clone()), ino: st.st_ino, dev: st.st_dev };
    let r = delete::Receipt { id: "9-0001".into(), entries: vec![e], ..Default::default() };
    s.ctx.save("receipts/9-0001.json", &r).unwrap();
    assert_eq!(delete::recover(&s.ctx).len(), 1);
    assert!(!tmp.exists());
    assert_eq!(delete::receipts(&s.ctx)[0].entries[0].state, State::Freed);
}

#[test]
fn identity_changes_with_content() {
    let s = Sb::new();
    s.text("d/a", "1");
    let a = items::identity(&s.p("d")).unwrap();
    s.text("d/b", "1");
    assert_ne!(a, items::identity(&s.p("d")).unwrap());
}
