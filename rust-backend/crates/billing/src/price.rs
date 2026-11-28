//! 价格表：模型倍率与分组倍率的内存视图。
//!
//! 由 `api` 层在启动时与设置变更后调用 `reload` 灌入，转发路径只做无锁读
//! （`RwLock` 读 + `HashMap` 查找，纳秒级）。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use nac_core::constant::DEFAULT_QUOTA_PER_UNIT;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

/// 单个模型的计价参数。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelPrice {
    pub model: String,
    /// 提示倍率。
    pub ratio: f64,
    /// 补全倍率（completion / prompt 的价格倍数）。
    pub completion_ratio: f64,
    /// 是否按次计费。
    pub by_times: bool,
    /// 按次计费单价（美元/次）。
    pub price_per_time: f64,
}

impl Default for ModelPrice {
    fn default() -> Self {
        Self {
            model: String::new(),
            ratio: 1.0,
            completion_ratio: 1.0,
            by_times: false,
            price_per_time: 0.0,
        }
    }
}

impl ModelPrice {
    pub fn by_tokens(model: &str, ratio: f64, completion_ratio: f64) -> Self {
        Self {
            model: model.to_string(),
            ratio,
            completion_ratio,
            by_times: false,
            price_per_time: 0.0,
        }
    }

    pub fn by_times(model: &str, price_per_time: f64) -> Self {
        Self {
            model: model.to_string(),
            ratio: 1.0,
            completion_ratio: 1.0,
            by_times: true,
            price_per_time,
        }
    }
}

/// 价格表。未登记的模型走**保守兜底**：倍率 1.0（不因缺配置而免费或天价）。
///
/// `quota_per_unit`（每美元多少 quota）用原子量存放，允许管理端改设置后**不重建
/// `Arc<PriceTable>`** 就地生效——否则每次改一个数字都要重建整个计费引擎。
#[derive(Debug)]
pub struct PriceTable {
    /// `f64` 的 bit 表示。用 `AtomicU64` 而非 `RwLock<f64>`，避免读路径进锁。
    quota_per_unit: AtomicU64,
    models: RwLock<HashMap<String, ModelPrice>>,
    groups: RwLock<HashMap<String, f64>>,
}

impl Default for PriceTable {
    fn default() -> Self {
        Self::new(DEFAULT_QUOTA_PER_UNIT)
    }
}

impl PriceTable {
    pub fn new(quota_per_unit: f64) -> Self {
        Self {
            quota_per_unit: AtomicU64::new(Self::sanitize_unit(quota_per_unit).to_bits()),
            models: RwLock::new(HashMap::new()),
            groups: RwLock::new(HashMap::new()),
        }
    }

    fn sanitize_unit(v: f64) -> f64 {
        if v.is_finite() && v > 0.0 {
            v
        } else {
            DEFAULT_QUOTA_PER_UNIT
        }
    }

    pub fn quota_per_unit(&self) -> f64 {
        f64::from_bits(self.quota_per_unit.load(Ordering::Relaxed))
    }

    pub fn set_quota_per_unit(&self, v: f64) {
        if v.is_finite() && v > 0.0 {
            self.quota_per_unit.store(v.to_bits(), Ordering::Relaxed);
        }
    }

    pub fn reload_models(&self, items: Vec<ModelPrice>) {
        let mut w = self.models.write();
        w.clear();
        for it in items {
            w.insert(it.model.clone(), it);
        }
        tracing::debug!(count = w.len(), "价格表已刷新");
    }

    pub fn reload_groups(&self, items: Vec<(String, f64)>) {
        let mut w = self.groups.write();
        w.clear();
        for (name, ratio) in items {
            w.insert(name, if ratio > 0.0 { ratio } else { 1.0 });
        }
    }

    pub fn upsert_model(&self, p: ModelPrice) {
        self.models.write().insert(p.model.clone(), p);
    }

    pub fn model(&self, name: &str) -> Option<ModelPrice> {
        self.models.read().get(name).cloned()
    }

    /// 分组倍率。未配置时回落 1.0，而不是报错——未知分组不应阻断转发。
    pub fn group_ratio(&self, group: &str) -> f64 {
        let r = self.groups.read().get(group).copied().unwrap_or(1.0);
        if r > 0.0 {
            r
        } else {
            1.0
        }
    }

    pub fn model_count(&self) -> usize {
        self.models.read().len()
    }

    pub fn group_count(&self) -> usize {
        self.groups.read().len()
    }

    /// 展示用价格（美元 / 1M tokens），供价格页使用。
    pub fn usd_per_million(&self, model: &str) -> Option<(f64, f64)> {
        let p = self.model(model)?;
        if p.by_times {
            return Some((p.price_per_time, p.price_per_time));
        }
        // ratio 单位是 quota/token，换算成 $/1M tokens
        let unit = self.quota_per_unit();
        let prompt = p.ratio * 1_000_000.0 / unit;
        let completion = p.ratio * p.completion_ratio * 1_000_000.0 / unit;
        Some((prompt, completion))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_model_falls_back_to_ratio_one() {
        let t = PriceTable::new(500_000.0);
        assert!(t.model("nope").is_none());
        assert_eq!(t.group_ratio("unknown"), 1.0);
    }

    #[test]
    fn reload_replaces_atomically() {
        let t = PriceTable::new(500_000.0);
        t.reload_models(vec![ModelPrice::by_tokens("a", 2.0, 3.0)]);
        assert_eq!(t.model_count(), 1);
        t.reload_models(vec![ModelPrice::by_tokens("b", 1.0, 1.0)]);
        assert_eq!(t.model_count(), 1);
        assert!(t.model("a").is_none(), "重载应为全量替换");
        assert!(t.model("b").is_some());
    }

    #[test]
    fn group_ratio_guards_non_positive() {
        let t = PriceTable::new(500_000.0);
        t.reload_groups(vec![("bad".into(), 0.0), ("vip".into(), 0.8)]);
        assert_eq!(t.group_ratio("bad"), 1.0, "0 倍率会让计费归零，必须兜底");
        assert_eq!(t.group_ratio("vip"), 0.8);
    }

    #[test]
    fn usd_per_million_conversion() {
        let t = PriceTable::new(500_000.0);
        // ratio 1.25、completion 4 → $2.5 / $10 per 1M
        t.upsert_model(ModelPrice::by_tokens("gpt-4o", 1.25, 4.0));
        let (p, c) = t.usd_per_million("gpt-4o").unwrap();
        assert!((p - 2.5).abs() < 1e-6, "prompt={p}");
        assert!((c - 10.0).abs() < 1e-6, "completion={c}");
    }
}
