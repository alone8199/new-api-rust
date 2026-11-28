//! 渠道熔断器。
//!
//! 语义对齐原项目「自动禁用」但更保守：
//! - 原项目：连续失败达阈值 → 直接把渠道 `status` 改成 `AUTO_DISABLED`，需要人恢复；
//! - 这里：连续失败达阈值 → **熔断一段时间**（默认 60s），到期自动半开放行。
//!
//! 好处是上游抖动后能自愈，坏渠道也不会被永久踢出（避免「误杀后无人处理」）。
//! 需要硬禁用的场景由管理面显式操作或运维告警处理。

use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};

use dashmap::DashMap;
use nac_core::types::now_ts;

#[derive(Debug)]
struct BreakerState {
    failures: AtomicU32,
    /// 熔断开始时间戳；0 表示未熔断。
    opened_at: AtomicI64,
    /// 累计失败数（不清零，用于展示与告警）。
    total_failures: AtomicU32,
    last_error: parking_lot::RwLock<String>,
}

impl Default for BreakerState {
    fn default() -> Self {
        Self {
            failures: AtomicU32::new(0),
            opened_at: AtomicI64::new(0),
            total_failures: AtomicU32::new(0),
            last_error: parking_lot::RwLock::new(String::new()),
        }
    }
}

/// 熔断器。按渠道 ID 隔离。
#[derive(Debug)]
pub struct CircuitBreaker {
    states: DashMap<i64, BreakerState>,
    /// 连续失败多少次后熔断。
    threshold: u32,
    /// 熔断持续秒数。
    cooldown_secs: i64,
    /// 是否启用（配置可关，便于排障时全部放行）。
    enabled: bool,
}

impl CircuitBreaker {
    pub fn new(threshold: u32, cooldown_secs: u64) -> Self {
        Self {
            states: DashMap::new(),
            threshold: threshold.max(1),
            cooldown_secs: cooldown_secs as i64,
            enabled: true,
        }
    }

    pub fn disabled() -> Self {
        Self {
            states: DashMap::new(),
            threshold: u32::MAX,
            cooldown_secs: 0,
            enabled: false,
        }
    }

    /// 渠道当前是否可用。
    ///
    /// 冷却到期后返回 true（半开），但**不重置计数**——下一次失败会立即重新熔断。
    /// 只有成功一次（`record_success`）才真正清零。
    pub fn is_available(&self, channel_id: i64) -> bool {
        if !self.enabled {
            return true;
        }
        let Some(st) = self.states.get(&channel_id) else {
            return true;
        };
        let opened = st.opened_at.load(Ordering::Acquire);
        if opened == 0 {
            return true;
        }
        if now_ts() - opened >= self.cooldown_secs {
            return true; // 半开
        }
        false
    }

    /// 记录一次成功：清零连续失败与熔断状态。
    pub fn record_success(&self, channel_id: i64) {
        if !self.enabled {
            return;
        }
        if let Some(st) = self.states.get(&channel_id) {
            st.failures.store(0, Ordering::Release);
            st.opened_at.store(0, Ordering::Release);
        }
    }

    /// 记录一次失败。返回是否**本次触发了熔断**（用于日志与告警）。
    pub fn record_failure(&self, channel_id: i64) -> bool {
        if !self.enabled {
            return false;
        }
        let st = self.states.entry(channel_id).or_default();
        st.total_failures.fetch_add(1, Ordering::Relaxed);
        let n = st.failures.fetch_add(1, Ordering::AcqRel) + 1;
        if n >= self.threshold {
            let was_open = st.opened_at.load(Ordering::Acquire) != 0;
            st.opened_at.store(now_ts(), Ordering::Release);
            if !was_open {
                tracing::warn!(channel_id, failures = n, "渠道已熔断");
                return true;
            }
        }
        false
    }

    pub fn record_error(&self, channel_id: i64, err: &str) {
        if let Some(st) = self.states.get(&channel_id) {
            *st.last_error.write() = err.chars().take(300).collect();
        } else {
            let st = self.states.entry(channel_id).or_default();
            *st.last_error.write() = err.chars().take(300).collect();
        }
    }

    /// 管理面展示用快照。
    pub fn snapshot(&self, channel_id: i64) -> Option<ChannelHealth> {
        let (consecutive, total, opened, last_error) = {
            let st = self.states.get(&channel_id)?;
            let f = st.failures.load(Ordering::Acquire);
            let t = st.total_failures.load(Ordering::Relaxed);
            let o = st.opened_at.load(Ordering::Acquire);
            let e = st.last_error.read().clone();
            (f, t, o, e)
        };
        let remaining = if opened == 0 {
            0
        } else {
            (self.cooldown_secs - (now_ts() - opened)).max(0)
        };
        Some(ChannelHealth {
            channel_id,
            consecutive_failures: consecutive,
            total_failures: total,
            open: opened != 0 && now_ts() - opened < self.cooldown_secs,
            remaining_cooldown_secs: remaining,
            last_error,
        })
    }

    pub fn all_health(&self) -> Vec<ChannelHealth> {
        self.states
            .iter()
            .filter_map(|e| self.snapshot(*e.key()))
            .collect()
    }

    /// 手动重置（管理员「恢复渠道」）。
    pub fn reset(&self, channel_id: i64) {
        if let Some(st) = self.states.get(&channel_id) {
            st.failures.store(0, Ordering::Release);
            st.opened_at.store(0, Ordering::Release);
        }
    }

    pub fn open_count(&self) -> usize {
        self.states
            .iter()
            .filter(|e| {
                let o = e.opened_at.load(Ordering::Acquire);
                o != 0 && now_ts() - o < self.cooldown_secs
            })
            .count()
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ChannelHealth {
    pub channel_id: i64,
    pub consecutive_failures: u32,
    pub total_failures: u32,
    pub open: bool,
    pub remaining_cooldown_secs: i64,
    pub last_error: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_by_default() {
        let b = CircuitBreaker::new(3, 60);
        assert!(b.is_available(1));
        assert_eq!(b.open_count(), 0);
    }

    #[test]
    fn opens_after_threshold() {
        let b = CircuitBreaker::new(3, 60);
        assert!(!b.record_failure(1));
        assert!(!b.record_failure(1));
        assert!(b.record_failure(1), "第三次失败应触发熔断");
        assert!(!b.is_available(1));
        assert_eq!(b.open_count(), 1);
    }

    #[test]
    fn success_resets_counter() {
        let b = CircuitBreaker::new(2, 60);
        b.record_failure(1);
        b.record_success(1);
        assert!(
            !b.record_failure(1),
            "成功一次后计数应清零，单次失败不该熔断"
        );
        assert!(b.is_available(1));
    }

    #[test]
    fn cooldown_expires_to_half_open() {
        let b = CircuitBreaker::new(1, 1);
        b.record_failure(1);
        assert!(!b.is_available(1));
        // 直接把 opened_at 拨到过去，模拟冷却结束
        if let Some(st) = b.states.get(&1) {
            st.opened_at.store(now_ts() - 5, Ordering::Release);
        }
        assert!(b.is_available(1), "冷却结束应半开放行");
    }

    #[test]
    fn half_open_failure_reopens_immediately() {
        let b = CircuitBreaker::new(1, 1);
        b.record_failure(1);
        if let Some(st) = b.states.get(&1) {
            st.opened_at.store(now_ts() - 5, Ordering::Release);
        }
        assert!(b.is_available(1));
        b.record_failure(1);
        assert!(!b.is_available(1), "半开状态再次失败应立即重新熔断");
    }

    #[test]
    fn channels_are_isolated() {
        let b = CircuitBreaker::new(1, 60);
        b.record_failure(1);
        assert!(!b.is_available(1));
        assert!(b.is_available(2));
    }

    #[test]
    fn disabled_breaker_always_available() {
        let b = CircuitBreaker::disabled();
        for _ in 0..10 {
            b.record_failure(1);
        }
        assert!(b.is_available(1));
    }

    #[test]
    fn snapshot_reports_state() {
        let b = CircuitBreaker::new(1, 60);
        b.record_error(1, "upstream 502");
        b.record_failure(1);
        let h = b.snapshot(1).unwrap();
        assert!(h.open);
        assert_eq!(h.consecutive_failures, 1);
        assert_eq!(h.last_error, "upstream 502");
        assert!(h.remaining_cooldown_secs > 0);
    }

    #[test]
    fn manual_reset() {
        let b = CircuitBreaker::new(1, 60);
        b.record_failure(1);
        assert!(!b.is_available(1));
        b.reset(1);
        assert!(b.is_available(1));
    }

    #[test]
    fn concurrent_failures_are_counted() {
        use std::sync::Arc;
        let b = Arc::new(CircuitBreaker::new(1_000_000, 60));
        let mut hs = Vec::new();
        for _ in 0..8 {
            let b2 = b.clone();
            hs.push(std::thread::spawn(move || {
                for _ in 0..500 {
                    b2.record_failure(7);
                }
            }));
        }
        for h in hs {
            h.join().unwrap();
        }
        let s = b.snapshot(7).unwrap();
        assert_eq!(s.total_failures, 4000);
    }
}
