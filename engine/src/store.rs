//! 本机数据：配置、回执、自学规则、自动化、扫描历史。密钥不在这里，只进钥匙串。
use serde::{de::DeserializeOwned, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Ctx {
    pub home: PathBuf,
    pub data: PathBuf,
    pub trash: TrashTo,
}

#[derive(Clone)]
pub enum TrashTo {
    System,
    /// 测试和沙盒用：放进指定目录，不碰真正的废纸篓
    Dir(PathBuf),
}

impl Ctx {
    /// 默认处理真实的个人目录；设置 TENGPAN_ROOT 后整个引擎只认那个目录。
    pub fn from_env() -> Ctx {
        match std::env::var_os("TENGPAN_ROOT").map(PathBuf::from) {
            Some(r) => Ctx::sandbox(&r),
            None => {
                let home = crate::sys::home();
                let data = home.join("Library/Application Support/Tengpan");
                Ctx { home, data, trash: TrashTo::System }
            }
        }
    }
    pub fn sandbox(root: &Path) -> Ctx {
        let home = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        Ctx { data: home.join("Library/Application Support/Tengpan"), trash: TrashTo::Dir(home.join(".Trash")), home }
    }
    pub fn is_sandbox(&self) -> bool {
        matches!(self.trash, TrashTo::Dir(_))
    }
    pub fn file(&self, name: &str) -> PathBuf {
        self.data.join(name)
    }
    pub fn load<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        std::fs::read(self.file(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    /// 先写临时文件并落盘再改名，断电也不会留下半个文件。
    pub fn save<T: Serialize>(&self, name: &str, v: &T) -> Result<(), String> {
        self.write(name, &serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?)
    }
    pub fn write(&self, name: &str, b: &[u8]) -> Result<(), String> {
        use std::os::unix::fs::OpenOptionsExt;
        let f = self.file(name);
        let dir = f.parent().ok_or("没有上级目录")?;
        std::fs::create_dir_all(dir).map_err(|e| format!("建不了数据目录：{e}"))?;
        let tmp = dir.join(format!(".{}.{}.tmp", f.file_name().unwrap_or_default().to_string_lossy(), std::process::id()));
        let go = || -> std::io::Result<()> {
            let mut o = std::fs::OpenOptions::new().create(true).write(true).truncate(true).mode(0o600).open(&tmp)?;
            o.write_all(b)?;
            o.sync_all()?;
            std::fs::rename(&tmp, &f)
        };
        go().map_err(|e| format!("写不进 {}：{e}", f.display()))
    }
}
