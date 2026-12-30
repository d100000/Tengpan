//! 自动化：AI 只负责写规则，判断和执行都在本机。上限写死在这里，规则改不动。
use crate::items::Item;
use crate::measure;
use crate::rules::Tier;
use serde::{Deserialize, Serialize};

/// 自动运行只处理「可安全清理」；一次最多这么多，超出就改成先问。
pub const MAX_BYTES: u64 = 40_000_000_000;
pub const MAX_ITEMS: usize = 100;
/// 这么多天内动过的项目，自动运行不碰
pub const ACTIVE_DAYS: i64 = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Weekly,
    Daily,
    LowSpace,
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Do {
    Clean,
    Report,
    Remind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// 零代价缓存
    ZeroCost,
    /// 可重建的构建产物和依赖
    Rebuildable,
    /// 安装包和更新残留
    Installers,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Auto {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub trigger: Trigger,
    /// 1 = 周一 … 7 = 周日，只对每周有用
    #[serde(default)]
    pub weekday: u8,
    #[serde(default)]
    pub hour: u8,
    /// 可用空间低于多少 GB 才动，0 表示不看
    #[serde(default)]
    pub free_below_gb: f64,
    pub scope: Vec<Scope>,
    pub action: Do,
    /// 预计腾出超过多少 GB 先问，0 表示每次都问
    #[serde(default)]
    pub ask_above_gb: f64,
    /// 名字里含有这些的不碰
    #[serde(default)]
    pub never_touch: Vec<String>,
    #[serde(default)]
    pub enabled: bool,
    /// 第一次只试运行，看过结果再正式启用
    #[serde(default = "yes")]
    pub dry_run: bool,
    #[serde(default)]
    pub last_run: i64,
    #[serde(default)]
    pub last_result: String,
}
fn yes() -> bool {
    true
}

impl Auto {
    pub fn check(&self) -> Result<(), String> {
        if self.name.trim().is_empty() || self.scope.is_empty() {
            return Err("规则缺少名字或清理范围".into());
        }
        if self.hour > 23 || (self.trigger == Trigger::Weekly && !(1..=7).contains(&self.weekday)) {
            return Err("时间不对".into());
        }
        if self.trigger == Trigger::LowSpace && self.free_below_gb <= 0.0 {
            return Err("要写明空间低于多少时触发".into());
        }
        if !self.ask_above_gb.is_finite() || !self.free_below_gb.is_finite() || self.ask_above_gb < 0.0 || self.free_below_gb < 0.0 {
            return Err("数字不对".into());
        }
        Ok(())
    }
}

#[derive(Serialize, Debug)]
pub struct Decision {
    /// 条件是否满足
    pub due: bool,
    pub ids: Vec<String>,
    pub free: u64,
    pub ask: bool,
    pub why: String,
}

/// 时间上是否该运行。(星期 1–7, 小时) 由调用方按本地时间给出；同一天不重复运行。
pub fn time_due(a: &Auto, now: i64, weekday: u8, hour: u8) -> bool {
    let gap = now - a.last_run;
    match a.trigger {
        Trigger::Manual => false,
        Trigger::Weekly => weekday == a.weekday && hour >= a.hour && gap > 86400,
        Trigger::Daily => hour >= a.hour && gap > 72000,
        Trigger::LowSpace => gap > 21600,
    }
}

pub fn decide(a: &Auto, items: &[Item], avail: u64) -> Decision {
    let gb = avail as f64 / 1e9;
    if a.free_below_gb > 0.0 && gb >= a.free_below_gb {
        return Decision { due: false, ids: vec![], free: 0, ask: false, why: format!("可用 {gb:.1} GB，没有低于 {:.0} GB", a.free_below_gb) };
    }
    let pick: Vec<&Item> = items.iter().filter(|i| {
        i.tier == Tier::Safe && i.block.is_none() && i.warn.is_empty()
            && a.scope.iter().any(|s| match s {
                Scope::ZeroCost => i.stage == 1,
                Scope::Rebuildable => i.stage == 2 && i.idle_days.is_none_or(|d| d >= ACTIVE_DAYS),
                Scope::Installers => matches!(i.group.as_str(), "installers" | "app-updates"),
            })
            && !a.never_touch.iter().filter(|n| !n.trim().is_empty()).any(|n| {
                let n = n.to_lowercase();
                i.path.to_string_lossy().to_lowercase().contains(&n) || i.name.to_lowercase().contains(&n)
            })
    }).collect();
    let free = measure::freeable(pick.iter().map(|i| &i.m));
    let over = free > MAX_BYTES || pick.len() > MAX_ITEMS;
    let ask = over || a.ask_above_gb == 0.0 || free as f64 / 1e9 > a.ask_above_gb;
    Decision { due: !pick.is_empty(), ids: pick.iter().map(|i| i.id.clone()).collect(), free, ask, why: if over { "超过一次自动清理的上限，要你确认".into() } else if ask { "超过你设的数，先问你".into() } else { String::new() } }
}
