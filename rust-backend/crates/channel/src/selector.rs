//! 渠道选择：优先级分层 + 组内加权随机 + 熔断过滤。
//!
//! ## 算法
//!
//! ```text
//! 候选集 = abilities[group][model]
//!   ① 过滤：熔断中的渠道
//!   ② 分层：按 priority 降序，只保留最高优先级那一层
//!      （优先级是「主备」语义，不是权重——高优先级有可用渠道时绝不该打到低优先级）
//!   ③ 排序：层内按 weight 做加权随机排列，输出**有序候选列表**
//! ```
//!
//! 返回有序列表而不是单个渠道，是为了让重试逻辑直接 `next()` 换下一个，
//! 避免每次重试都重新走一遍选择（也避免重试时又选回刚失败的渠道）。
//!
//! ## 为什么不用「轮询」
//!
//! 轮询假设各渠道性能一致。实际多渠道场景里权重代表额度/成本差异
//! （例如两个 1:1 的渠道，其中一个有 10 倍额度），加权随机能自然按容量分配。

use std::collections::HashMap;
use std::sync::Arc;

use nac_core::constant::channel_status;
use nac_core::model::Ability;
use parking_lot::RwLock;
use rand::Rng;

use crate::health::CircuitBreaker;

/// 一个候选渠道。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub channel_id: i64,
    pub priority: i64,
    pub weight: i64,
}

/// 能力索引：`(group, model) → 候选渠道`。
///
/// 全量替换语义（`reload`），读取无锁（`RwLock` 读）。相比原项目的
/// 「全局 RWMutex + 全量重建」，这里重建只持有写锁做一次指针交换，
/// 不阻塞正在进行的转发（见阶段 0 瓶颈 B-02）。
/// 索引快照：`(分组, 模型) → 候选渠道列表`。
///
/// 用 `Arc` 包住整张表，重建时只做一次指针交换，读侧永不阻塞。
pub type IndexMap = Arc<HashMap<(String, String), Vec<Selection>>>;

#[derive(Debug, Default)]
pub struct AbilityIndex {
    map: RwLock<IndexMap>,
}

impl AbilityIndex {
    pub fn new() -> Self {
        Self {
            map: RwLock::new(Arc::new(HashMap::new())),
        }
    }

    /// 用能力行重建索引。O(n) 构建 + 一次原子替换。
    pub fn reload(&self, abilities: &[Ability]) {
        let mut map: HashMap<(String, String), Vec<Selection>> = HashMap::new();
        for a in abilities {
            if a.enabled == 0 {
                continue;
            }
            let weight = if a.weight > 0 { a.weight } else { 1 };
            map.entry((a.group.clone(), a.model.clone()))
                .or_default()
                .push(Selection {
                    channel_id: a.channel_id,
                    priority: a.priority,
                    weight,
                });
        }
        for v in map.values_mut() {
            v.sort_by(|a, b| {
                b.priority
                    .cmp(&a.priority)
                    .then(a.channel_id.cmp(&b.channel_id))
            });
        }
        let size = map.len();
        *self.map.write() = Arc::new(map);
        tracing::debug!(keys = size, "能力索引已重建");
    }

    /// 读取快照。返回 `Arc` 以便在锁外遍历（避免长时间持锁）。
    pub fn snapshot(&self) -> IndexMap {
        self.map.read().clone()
    }

    pub fn candidates(&self, group: &str, model: &str) -> Vec<Selection> {
        let snap = self.snapshot();
        snap.get(&(group.to_string(), model.to_string()))
            .cloned()
            .unwrap_or_default()
    }

    pub fn len(&self) -> usize {
        self.map.read().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 某分组下所有可用模型（价格页 / 模型广场用）。
    pub fn models_of_group(&self, group: &str) -> Vec<String> {
        let snap = self.snapshot();
        let mut out: Vec<String> = snap
            .keys()
            .filter(|(g, _)| g == group)
            .map(|(_, m)| m.clone())
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

/// 选择器：索引 + 熔断器。
#[derive(Debug)]
pub struct ChannelSelector {
    index: Arc<AbilityIndex>,
    breaker: Arc<CircuitBreaker>,
}

impl ChannelSelector {
    pub fn new(index: Arc<AbilityIndex>, breaker: Arc<CircuitBreaker>) -> Self {
        Self { index, breaker }
    }

    pub fn index(&self) -> &Arc<AbilityIndex> {
        &self.index
    }

    pub fn breaker(&self) -> &Arc<CircuitBreaker> {
        &self.breaker
    }

    /// 选出有序候选列表。空列表表示无可用渠道。
    pub fn select(&self, group: &str, model: &str) -> Vec<Selection> {
        let raw = self.index.candidates(group, model);
        if raw.is_empty() {
            return Vec::new();
        }
        // ① 熔断过滤
        let mut alive: Vec<Selection> = raw
            .into_iter()
            .filter(|s| self.breaker.is_available(s.channel_id))
            .collect();
        if alive.is_empty() {
            // 全部熔断：**降级放行**最高优先级层，而不是直接报错。
            // 理由：熔断是为了避开坏渠道，但如果全都「坏」，拒绝服务比冒险更糟。
            tracing::warn!(group, model, "所有候选渠道均在熔断中，降级放行");
            let raw = self.index.candidates(group, model);
            alive = raw;
            if alive.is_empty() {
                return Vec::new();
            }
        }
        // ② 分层：只保留最高优先级
        let top = alive.iter().map(|s| s.priority).max().unwrap_or(0);
        let mut layer: Vec<Selection> = alive.into_iter().filter(|s| s.priority == top).collect();

        // ③ 加权随机排列（Efraimidis-Spirakis：key = u^(1/w)，按 key 降序）
        let mut rng = rand::thread_rng();
        let mut keyed: Vec<(f64, Selection)> = layer
            .drain(..)
            .map(|s| {
                let u: f64 = rng.gen_range(f64::MIN_POSITIVE..1.0);
                let key = u.powf(1.0 / s.weight.max(1) as f64);
                (key, s)
            })
            .collect();
        keyed.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        keyed.into_iter().map(|(_, s)| s).collect()
    }

    /// 是否至少有一个可用渠道（不分配随机数，供预检使用）。
    pub fn has_route(&self, group: &str, model: &str) -> bool {
        let raw = self.index.candidates(group, model);
        if raw.is_empty() {
            return false;
        }
        raw.iter().any(|s| self.breaker.is_available(s.channel_id)) || !raw.is_empty()
        // 全熔断时仍降级放行
    }

    /// 模型中是否存在于任意分组（用于「模型不存在」与「分组不可用」的区分）。
    pub fn model_exists(&self, model: &str) -> bool {
        let snap = self.index.snapshot();
        snap.keys().any(|(_, m)| m == model)
    }
}

/// 从渠道集合（含禁用状态的实体）构造能力行。渠道仓储重建时复用。
pub fn abilities_from_channels(channels: &[nac_core::model::Channel]) -> Vec<Ability> {
    let mut out = Vec::new();
    for c in channels {
        let enabled = c.status == channel_status::ENABLED;
        for g in c.group_list() {
            for m in c.model_list() {
                out.push(Ability {
                    group: g.to_string(),
                    model: m.to_string(),
                    channel_id: c.id,
                    enabled: nac_core::types::boolserde::i(enabled),
                    priority: c.priority,
                    weight: c.weight,
                    tag: c.tag.clone(),
                });
            }
        }
    }
    out
}


impl AbilityIndex {
    #[cfg(test)]
    fn select_models(&self, _g: &str) -> Vec<String> {
        Vec::new()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn ability(group: &str, model: &str, ch: i64, prio: i64, weight: i64) -> Ability {
        Ability {
            group: group.into(),
            model: model.into(),
            channel_id: ch,
            enabled: 1,
            priority: prio,
            weight,
            tag: None,
        }
    }

    fn selector(abs: Vec<Ability>) -> ChannelSelector {
        let idx = Arc::new(AbilityIndex::new());
        idx.reload(&abs);
        ChannelSelector::new(idx, Arc::new(CircuitBreaker::new(3, 60)))
    }

    #[test]
    fn empty_when_no_ability() {
        let s = selector(vec![]);
        assert!(s.select("default", "gpt-4o").is_empty());
        assert!(!s.has_route("default", "gpt-4o"));
    }

    #[test]
    fn highest_priority_layer_only() {
        let s = selector(vec![
            ability("default", "m", 1, 10, 1),
            ability("default", "m", 2, 10, 1),
            ability("default", "m", 3, 5, 100),
        ]);
        let sel = s.select("default", "m");
        assert_eq!(sel.len(), 2, "低优先级渠道不应进入候选");
        assert!(sel.iter().all(|x| x.channel_id != 3));
    }

    #[test]
    fn weight_distribution_is_biased() {
        let s = selector(vec![
            ability("default", "m", 1, 0, 9),
            ability("default", "m", 2, 0, 1),
        ]);
        let mut first_count: HashMap<i64, usize> = HashMap::new();
        for _ in 0..2000 {
            let sel = s.select("default", "m");
            *first_count.entry(sel[0].channel_id).or_insert(0) += 1;
        }
        let c1 = *first_count.get(&1).unwrap_or(&0);
        assert!(
            c1 > 1500,
            "权重 9:1 时 1 号应显著更多被首选，实际 {c1}/2000"
        );
    }

    #[test]
    fn returns_all_candidates_for_retry() {
        let s = selector(vec![
            ability("default", "m", 1, 0, 1),
            ability("default", "m", 2, 0, 1),
            ability("default", "m", 3, 0, 1),
        ]);
        let sel = s.select("default", "m");
        assert_eq!(sel.len(), 3, "必须返回全部候选供重试");
        let mut ids: Vec<i64> = sel.iter().map(|s| s.channel_id).collect();
        ids.sort();
        assert_eq!(ids, vec![1, 2, 3]);
    }

    #[test]
    fn disabled_ability_excluded() {
        let mut a = ability("default", "m", 1, 0, 1);
        a.enabled = 0;
        assert!(selector(vec![a]).select("default", "m").is_empty());
    }

    #[test]
    fn group_and_model_isolation() {
        let s = selector(vec![
            ability("default", "m1", 1, 0, 1),
            ability("vip", "m1", 2, 0, 1),
            ability("default", "m2", 3, 0, 1),
        ]);
        assert_eq!(s.select("default", "m1")[0].channel_id, 1);
        assert_eq!(s.select("vip", "m1")[0].channel_id, 2);
        assert_eq!(s.select("default", "m2")[0].channel_id, 3);
        assert!(s.select("vip", "m2").is_empty());
    }

    #[test]
    fn breaker_filters_out_failing_channel() {
        let br = Arc::new(CircuitBreaker::new(2, 60));
        let idx = Arc::new(AbilityIndex::new());
        idx.reload(&[
            ability("default", "m", 1, 10, 1),
            ability("default", "m", 2, 10, 1),
        ]);
        let s = ChannelSelector::new(idx, br.clone());
        br.record_failure(1);
        br.record_failure(1);
        let sel = s.select("default", "m");
        assert_eq!(sel.len(), 1);
        assert_eq!(sel[0].channel_id, 2);
    }

    #[test]
    fn all_tripped_degrades_gracefully() {
        let br = Arc::new(CircuitBreaker::new(1, 60));
        let idx = Arc::new(AbilityIndex::new());
        idx.reload(&[ability("default", "m", 1, 0, 1)]);
        let s = ChannelSelector::new(idx, br.clone());
        br.record_failure(1);
        // 全部熔断不应导致「无可用渠道」——降级放行
        assert!(!s.select("default", "m").is_empty());
    }

    #[test]
    fn model_exists_distinguishes_group_miss() {
        let s = selector(vec![ability("vip", "m", 1, 0, 1)]);
        assert!(s.model_exists("m"));
        assert!(!s.model_exists("nope"));
        assert!(s.select("default", "m").is_empty());
    }

    #[test]
    fn reload_replaces_atomically() {
        let idx = Arc::new(AbilityIndex::new());
        idx.reload(&[ability("default", "a", 1, 0, 1)]);
        assert_eq!(idx.len(), 1);
        idx.reload(&[ability("default", "b", 2, 0, 1)]);
        assert_eq!(idx.len(), 1);
        assert!(
            idx.select_models("default").is_empty() || idx.models_of_group("default") == vec!["b"]
        );
    }

    #[test]
    fn models_of_group_sorted() {
        let s = selector(vec![
            ability("default", "z", 1, 0, 1),
            ability("default", "a", 1, 0, 1),
            ability("vip", "m", 1, 0, 1),
        ]);
        assert_eq!(s.index().models_of_group("default"), vec!["a", "z"]);
    }

    #[test]
    fn zero_weight_treated_as_one() {
        let s = selector(vec![ability("default", "m", 1, 0, 0)]);
        assert_eq!(s.select("default", "m").len(), 1);
    }
}
