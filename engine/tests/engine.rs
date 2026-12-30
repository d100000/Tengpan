//! 扫描、可腾出估算、规则库。
mod common;
use common::*;
use std::collections::HashSet;
use std::sync::atomic::AtomicBool;
use tengpan::{measure, rules::{self, Tier}, sys};

fn m(p: &std::path::Path) -> measure::Measure {
    measure::measure(p, &HashSet::new(), 3, &AtomicBool::new(false)).unwrap()
}

#[test]
fn totals_match_and_hardlinks_count_once() {
    let s = Sb::new();
    let a = s.file("d/x/a", 1000);
    std::fs::create_dir_all(s.p("d/y")).unwrap();
    std::fs::hard_link(&a, s.p("d/y/b")).unwrap();
    s.file("d/z/c", 500);
    let t = s.scan();
    let n = &t.nodes[t.find(&s.p("d")).unwrap() as usize];
    assert_eq!(n.total, 1500 * 1024);
    assert_eq!(n.files, 3);
    assert_eq!(m(&s.p("d")).occ, 1500 * 1024);
}

#[test]
fn clones_free_nothing_alone_but_everything_together() {
    let s = Sb::new();
    let a = s.file("a/big", 4096);
    std::fs::create_dir_all(s.p("b")).unwrap();
    sys::clone_file(&a, &s.p("b/big")).unwrap();
    let (x, y) = (m(&s.p("a")), m(&s.p("b")));
    assert_eq!(x.occ, 4096 * 1024);
    assert!(measure::freeable([&x]) < 64 * 1024, "单删一份不会释放：{}", measure::freeable([&x]));
    assert!(measure::freeable([&x, &y]) >= 4096 * 1024, "两份一起删才释放：{}", measure::freeable([&x, &y]));
}

#[test]
fn hardlink_freed_only_when_all_links_selected() {
    let s = Sb::new();
    let a = s.file("a/f", 1024);
    std::fs::create_dir_all(s.p("b")).unwrap();
    std::fs::hard_link(&a, s.p("b/f")).unwrap();
    let (x, y) = (m(&s.p("a")), m(&s.p("b")));
    assert_eq!(measure::freeable([&x]), 0);
    assert_eq!(measure::freeable([&x, &y]), 1024 * 1024);
}

#[test]
fn unreadable_dirs_are_reported() {
    use std::os::unix::fs::PermissionsExt;
    let s = Sb::new();
    s.file("locked/a", 4);
    std::fs::set_permissions(s.p("locked"), std::fs::Permissions::from_mode(0)).unwrap();
    let t = s.scan();
    std::fs::set_permissions(s.p("locked"), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(t.unread.iter().any(|u| u.path.ends_with("locked") && u.why == "没有权限"));
}

#[test]
fn sparse_file_counts_real_blocks() {
    let s = Sb::new();
    let f = std::fs::File::create(s.p("disk.img")).unwrap();
    f.set_len(1 << 30).unwrap();
    let t = s.scan();
    assert!(t.nodes[0].total < 10_000_000, "稀疏文件不能按标称大小算：{}", t.nodes[0].total);
}

#[test]
fn default_rules_are_valid() {
    let rs = rules::defaults();
    assert!(rs.len() >= 30);
    let ids: HashSet<_> = rs.iter().map(|r| &r.id).collect();
    assert_eq!(ids.len(), rs.len());
}

#[test]
fn dangerous_rules_are_rejected() {
    let y = |body: &str| format!("- {{id: x, name: x, category: cache, tier: safe, stage: 1, why: x, back: x, {body}}}");
    for b in ["paths: [\"~/*\"], action: delete", "paths: [\"~/Library/*\"], action: delete", "paths: [\"~/Documents\"], action: delete", "paths: [\"~/.ssh\"], action: delete", "paths: [\"~/a/../b\"], action: delete", "paths: [\"/etc/x\"], action: delete", "paths: [\"~/a/**\"], action: delete", "paths: [\"~/Library/Keychains/x\"], action: trash", "match: {name: \"*\"}, action: delete", "action: delete", "paths: [\"~/x/y\"], action: \"rm -rf ~\"", "paths: [\"~/x/y\"], action: delete, command: \"rm\""] {
        assert!(rules::parse(&y(b)).is_err(), "应当拒收：{b}");
    }
    assert!(rules::parse(&y("paths: [\"~/x/y\"], action: delete")).is_ok());
}

#[test]
fn specific_cache_rule_wins_over_generic() {
    let s = Sb::new();
    s.file("Library/Caches/Google/Chrome/Default/x", 64);
    s.file("Library/Caches/com.apple.foo/x", 64);
    s.file("Library/Caches/go-build/00/x", 64);
    let v = s.items();
    let g: Vec<_> = v.iter().map(|i| i.group.as_str()).collect();
    assert!(g.contains(&"browser-cache") && g.contains(&"go-build"));
    assert!(!g.contains(&"app-cache-other"), "{g:?}");
}

#[test]
fn nested_node_modules_is_one_item() {
    let s = Sb::new();
    s.node_project("p");
    s.node_project("p/node_modules/dep");
    s.node_project("p/packages/a");
    let v = s.items();
    assert_eq!(by(&v, "node-modules").len(), 2);
    assert!(v.iter().all(|i| i.tier == Tier::Safe && i.stage == 2));
}

#[test]
fn wildcard() {
    assert!(rules::wild("*.ShipIt", "com.a.ShipIt") && rules::wild("*", "x") && rules::wild("a*c", "abc"));
    assert!(!rules::wild("*.ShipIt", "ShipIt2") && !rules::wild("a", "ab") && rules::wild("*缓存", "应用缓存"));
}
