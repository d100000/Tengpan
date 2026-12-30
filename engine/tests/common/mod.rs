//! 每个测试都在自己的临时目录里造一个假的个人目录，不碰真实磁盘内容和真正的废纸篓。
#![allow(dead_code)]
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use tengpan::{delete, items, items::Item, rules, scan, store::Ctx, sys};

pub struct Sb {
    pub _t: tempfile::TempDir,
    pub ctx: Ctx,
}
impl Sb {
    pub fn new() -> Sb {
        let t = tempfile::Builder::new().prefix("tengpan-test-").tempdir().unwrap();
        let ctx = Ctx::sandbox(t.path());
        Sb { _t: t, ctx }
    }
    pub fn p(&self, r: &str) -> PathBuf {
        self.ctx.home.join(r)
    }
    pub fn file(&self, r: &str, kb: usize) -> PathBuf {
        let p = self.p(r);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        // 内容各不相同，避免被文件系统压缩或共享
        let b: Vec<u8> = (0..kb * 1024).map(|i| (i as u32).wrapping_mul(2654435761).wrapping_add(r.len() as u32) as u8).collect();
        std::fs::write(&p, b).unwrap();
        p
    }
    pub fn text(&self, r: &str, s: &str) -> PathBuf {
        let p = self.p(r);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, s).unwrap();
        p
    }
    pub fn scan(&self) -> scan::Tree {
        scan::scan(&scan::Options { roots: vec![self.ctx.home.clone()], skip: Default::default(), threads: 4, background: false }, &Default::default())
    }
    pub fn items(&self) -> Vec<Item> {
        self.items_with(&rules::defaults())
    }
    pub fn items_with(&self, rs: &[rules::Rule]) -> Vec<Item> {
        let t = self.scan();
        let hits = rules::find(&t, rs, &self.ctx.home, sys::now());
        items::build(&t, rs, hits, &self.ctx.home, 0, &items::Progress { cancel: &AtomicBool::new(false), step: &|_, _, _| {} })
    }
    pub fn clean(&self, v: &[Item]) -> delete::Receipt {
        delete::clean(&self.ctx, v, "test", &|_, _, _, _| {}).unwrap()
    }
    pub fn node_project(&self, r: &str) {
        self.text(&format!("{r}/package.json"), "{}");
        self.text(&format!("{r}/src/index.js"), "x");
        for i in 0..20 {
            self.file(&format!("{r}/node_modules/pkg{i}/lib/index.js"), 8);
        }
    }
}
pub fn git(d: &Path, a: &[&str]) {
    let o = Command::new("/usr/bin/git").args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main", "-c", "protocol.file.allow=always"]).args(a).current_dir(d).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
    assert!(o.status.success(), "git {a:?}: {}", String::from_utf8_lossy(&o.stderr));
}
pub fn by<'a>(v: &'a [Item], group: &str) -> Vec<&'a Item> {
    v.iter().filter(|i| i.group == group).collect()
}
