//! 计费引擎：预扣与结算。

use nac_core::types::{now_ts, usd_to_quota};
use serde::{Deserialize, Serialize};

use crate::price::PriceTable;

/// 一次请求的计费结果。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Bill {
    /// 最终扣费额度（整数 quota）。
    pub quota: i64,
    /// 提示部分贡献的额度（按 token 计费时有意义）。
    pub prompt_quota: i64,
    /// 补全部分贡献的额度。
    pub completion_quota: i64,
    /// 实际参与计费的提示 token（已扣除缓存优惠部分）。
    pub billable_prompt_tokens: i64,
    pub completion_tokens: i64,
    pub model_ratio: f64,
    pub completion_ratio: f64,
    pub group_ratio: f64,
    pub is_by_times: bool,
    /// 命中的缓存 token 数（用于账单展示与审计）。
    pub cached_tokens: i64,
}

impl Bill {
    pub fn total_tokens(&self) -> i64 {
        self.billable_prompt_tokens + self.completion_tokens
    }
}

/// 预扣结果。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PreConsume {
    /// 预扣额度。
    pub quota: i64,
    /// 预估的总 token（用于结算时对比偏差）。
    pub estimated_tokens: i64,
    pub created_at: i64,
}

/// 计费参数。
#[derive(Debug, Clone, Copy)]
pub struct BillingConfig {
    /// 缓存命中的 token 折扣系数（0.25 表示只收 25%）。
    pub cache_discount_ratio: f64,
    /// 预扣比例（0.5 表示先扣预估费用的 50%）。
    pub pre_consume_ratio: f64,
}

impl Default for BillingConfig {
    fn default() -> Self {
        Self {
            cache_discount_ratio: 0.25,
            pre_consume_ratio: 0.5,
        }
    }
}

/// 计费引擎。持有价格表引用，无内部可变状态，可跨任务共享。
pub struct BillingEngine {
    prices: std::sync::Arc<PriceTable>,
    cfg: BillingConfig,
}

impl BillingEngine {
    pub fn new(prices: std::sync::Arc<PriceTable>, cfg: BillingConfig) -> Self {
        Self { prices, cfg }
    }

    pub fn prices(&self) -> &std::sync::Arc<PriceTable> {
        &self.prices
    }

    /// 按 token 结算。
    ///
    /// 精度处理：`prompt` 与 `completion` 两个分量**各自** `round()` 后相加。
    ///
    /// 不合并成一次取整的原因：账单页要分别展示「输入费用 / 输出费用」，
    /// 若只在末尾取整，两个分量之和会与总额差 1 quota，对账时会被当成 bug 追。
    /// 单项误差 ≤ 0.5，总额误差 ≤ 1（相对单价的量级可忽略）。
    pub fn calculate(
        &self,
        model: &str,
        group: &str,
        prompt_tokens: i64,
        completion_tokens: i64,
        cached_tokens: i64,
    ) -> Bill {
        let group_ratio = self.prices.group_ratio(group);
        let price = self.prices.model(model).unwrap_or_default();

        if price.by_times {
            let quota = usd_to_quota(
                price.price_per_time * group_ratio,
                self.prices.quota_per_unit(),
            );
            return Bill {
                quota,
                prompt_quota: quota,
                completion_quota: 0,
                billable_prompt_tokens: 0,
                completion_tokens: 0,
                model_ratio: price.ratio,
                completion_ratio: price.completion_ratio,
                group_ratio,
                is_by_times: true,
                cached_tokens: 0,
            };
        }

        // 缓存命中的 token 按折扣计入，其余按原价
        let cached = cached_tokens.clamp(0, prompt_tokens.max(0));
        let uncached = (prompt_tokens - cached).max(0);
        let billable_prompt =
            uncached as f64 + cached as f64 * self.cfg.cache_discount_ratio.clamp(0.0, 1.0);

        let ratio = price.ratio * group_ratio;
        let prompt_quota_f = billable_prompt * ratio;
        let completion_quota_f = completion_tokens.max(0) as f64 * price.completion_ratio * ratio;

        let prompt_quota = prompt_quota_f.round() as i64;
        let completion_quota = completion_quota_f.round() as i64;

        Bill {
            quota: prompt_quota + completion_quota,
            prompt_quota,
            completion_quota,
            billable_prompt_tokens: billable_prompt.round() as i64,
            completion_tokens: completion_tokens.max(0),
            model_ratio: price.ratio,
            completion_ratio: price.completion_ratio,
            group_ratio,
            is_by_times: false,
            cached_tokens: cached,
        }
    }

    /// 按次计费（图片/视频/MJ 等）。
    pub fn calculate_by_times(&self, model: &str, group: &str, times: i64) -> Bill {
        let group_ratio = self.prices.group_ratio(group);
        let price = self.prices.model(model).unwrap_or_default();
        let unit = if price.by_times {
            price.price_per_time
        } else {
            // 未标为按次但调用方按次计费：用 ratio 折算一次请求（保守）
            price.ratio
        };
        let quota = usd_to_quota(
            unit * group_ratio * times.max(1) as f64,
            self.prices.quota_per_unit(),
        );
        Bill {
            quota,
            prompt_quota: quota,
            completion_quota: 0,
            billable_prompt_tokens: 0,
            completion_tokens: 0,
            model_ratio: price.ratio,
            completion_ratio: price.completion_ratio,
            group_ratio,
            is_by_times: true,
            cached_tokens: 0,
        }
    }

    /// 预扣。用「提示 + 预估补全」估算，再乘预扣比例。
    ///
    /// 预扣的意义是把「余额检查」提前到请求上游之前——否则用户余额 0 也能白嫖
    /// 一次完整生成，事后再扣只会扣成负数。
    pub fn pre_consume(
        &self,
        model: &str,
        group: &str,
        prompt_tokens: i64,
        max_completion_tokens: i64,
    ) -> PreConsume {
        let price = self.prices.model(model).unwrap_or_default();
        if price.by_times {
            let bill = self.calculate_by_times(model, group, 1);
            return PreConsume {
                quota: bill.quota,
                estimated_tokens: 0,
                created_at: now_ts(),
            };
        }
        let estimated = prompt_tokens.max(0) + max_completion_tokens.max(0);
        let group_ratio = self.prices.group_ratio(group);
        let ratio = price.ratio * group_ratio;
        // 预估金额：提示按原价，补全按 completion_ratio
        let est = (prompt_tokens.max(0) as f64
            + max_completion_tokens.max(0) as f64 * price.completion_ratio)
            * ratio;
        let quota = (est * self.cfg.pre_consume_ratio.clamp(0.0, 1.0)).round() as i64;
        PreConsume {
            quota,
            estimated_tokens: estimated,
            created_at: now_ts(),
        }
    }

    /// 预估补全 token 上界：`max_tokens` 优先，否则按提示长度 × 倍数保守估。
    ///
    /// 目的不是精确，而是让预扣金额不至于严重偏低（否则等于没预扣）。
    pub fn estimate_max_completion(prompt_tokens: i64, max_tokens: Option<i64>) -> i64 {
        const DEFAULT_CAP: i64 = 4096;
        match max_tokens {
            Some(m) if m > 0 => m,
            _ => (prompt_tokens * 2).clamp(256, DEFAULT_CAP),
        }
    }

    /// 结算差额：实际费用 - 已预扣。正数需补扣，负数需退还。
    pub fn settle_delta(bill: &Bill, pre_consumed: i64) -> i64 {
        bill.quota - pre_consumed
    }

    pub fn quota_per_unit(&self) -> f64 {
        self.prices.quota_per_unit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::price::ModelPrice;
    use std::sync::Arc;

    fn engine() -> BillingEngine {
        let t = Arc::new(PriceTable::new(500_000.0));
        t.reload_models(vec![
            ModelPrice::by_tokens("gpt-4o", 1.25, 4.0),
            ModelPrice::by_tokens("cheap", 0.1, 2.0),
            ModelPrice::by_times("dall-e-3", 0.04),
        ]);
        t.reload_groups(vec![
            ("default".into(), 1.0),
            ("vip".into(), 0.8),
            ("premium".into(), 2.0),
        ]);
        BillingEngine::new(t, BillingConfig::default())
    }

    #[test]
    fn token_billing_matches_reference_formula() {
        let e = engine();
        // (1000 + 500*4) * 1.25 * 1.0 = 3750
        let b = e.calculate("gpt-4o", "default", 1000, 500, 0);
        assert_eq!(b.quota, 3750);
        assert_eq!(b.prompt_quota, 1250);
        assert_eq!(b.completion_quota, 2500);
        assert!(!b.is_by_times);
    }

    #[test]
    fn group_ratio_applies() {
        let e = engine();
        let vip = e.calculate("gpt-4o", "vip", 1000, 500, 0);
        assert_eq!(vip.quota, 3000); // 3750 * 0.8
        let prem = e.calculate("gpt-4o", "premium", 1000, 500, 0);
        assert_eq!(prem.quota, 7500); // 3750 * 2.0
    }

    #[test]
    fn cached_tokens_discounted() {
        let e = engine();
        // 1000 prompt 中 800 命中缓存：800*0.25 + 200 = 400 有效 prompt
        let b = e.calculate("gpt-4o", "default", 1000, 0, 800);
        assert_eq!(b.cached_tokens, 800);
        assert_eq!(b.billable_prompt_tokens, 400);
        assert_eq!(b.prompt_quota, 500); // 400 * 1.25
    }

    #[test]
    fn cached_exceeding_prompt_is_clamped() {
        let e = engine();
        let b = e.calculate("gpt-4o", "default", 100, 100, 999);
        assert_eq!(b.cached_tokens, 100, "缓存 token 不能超过提示 token");
        assert!(b.quota > 0);
    }

    #[test]
    fn zero_tokens_is_free() {
        let e = engine();
        assert_eq!(e.calculate("gpt-4o", "default", 0, 0, 0).quota, 0);
    }

    #[test]
    fn unknown_model_uses_default_ratio() {
        let e = engine();
        // 默认 ModelPrice ratio=1.0, completion=1.0
        let b = e.calculate("mystery", "default", 1000, 1000, 0);
        assert_eq!(b.quota, 2000);
    }

    #[test]
    fn by_times_billing() {
        let e = engine();
        let b = e.calculate("dall-e-3", "default", 0, 0, 0);
        assert!(b.is_by_times);
        assert_eq!(b.quota, 20_000); // 0.04 * 500000
        let b2 = e.calculate_by_times("dall-e-3", "vip", 2);
        assert_eq!(b2.quota, 32_000); // 0.04*0.8*2*500000
    }

    #[test]
    fn pre_consume_is_fraction_of_estimate() {
        let e = engine();
        let p = e.pre_consume("gpt-4o", "default", 1000, 500);
        // est = (1000 + 500*4)*1.25 = 3750；预扣 50% = 1875
        assert_eq!(p.quota, 1875);
        assert_eq!(p.estimated_tokens, 1500);
    }

    #[test]
    fn pre_consume_by_times_charges_full_price() {
        let e = engine();
        let p = e.pre_consume("dall-e-3", "default", 0, 0);
        assert_eq!(p.quota, 20_000, "按次计费应全额预扣");
    }

    #[test]
    fn settle_delta_both_directions() {
        let e = engine();
        let bill = e.calculate("gpt-4o", "default", 1000, 500, 0);
        assert_eq!(BillingEngine::settle_delta(&bill, 1000), 2750); // 需补扣
        assert_eq!(BillingEngine::settle_delta(&bill, 5000), -1250); // 需退还
    }

    #[test]
    fn estimate_max_completion_prefers_explicit() {
        assert_eq!(BillingEngine::estimate_max_completion(10, Some(100)), 100);
        assert_eq!(BillingEngine::estimate_max_completion(10, None), 256); // 下限
        assert_eq!(BillingEngine::estimate_max_completion(10_000, None), 4096); // 上限
    }

    #[test]
    fn rounding_only_at_the_end() {
        let e = engine();
        // 1 token: 1 * 1.25 = 1.25 → 1
        assert_eq!(e.calculate("gpt-4o", "default", 1, 0, 0).quota, 1);
        // 40 tokens: 50 → 50（不能被逐 token 取整成 40）
        assert_eq!(e.calculate("gpt-4o", "default", 40, 0, 0).quota, 50);
    }
}
