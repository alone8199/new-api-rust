//! 可观测性：结构化日志初始化 + 无第三方依赖的 Prometheus 指标注册表。
//!
//! 为什么不用 `prometheus` crate：本项目指标维度全部是低基数枚举（route 已归一化、
//! channel_id 为整数），自研注册表约 300 行即可覆盖，且避免多引入一棵依赖树
//! 与全局 `lazy_static` 单例带来的测试隔离问题（每个测试可自建 `Metrics`）。

pub mod log;
pub mod metrics;

pub use log::{init_tracing, redact_header, redact_url};
pub use metrics::{Histogram, Metrics, Timer};

use once_cell::sync::Lazy;

/// 全局指标实例。测试中可直接构造私有 `Metrics` 以避免串扰。
pub static METRICS: Lazy<Metrics> = Lazy::new(Metrics::new);

/// 常用指标名，集中定义避免拼写漂移（面板与告警规则依赖这些字符串）。
pub mod names {
    pub const HTTP_REQUESTS: &str = "nac_http_requests_total";
    pub const HTTP_DURATION: &str = "nac_http_request_duration_seconds";
    pub const HTTP_INFLIGHT: &str = "nac_http_inflight";
    pub const RELAY_REQUESTS: &str = "nac_relay_requests_total";
    pub const RELAY_UPSTREAM_DURATION: &str = "nac_relay_upstream_duration_seconds";
    pub const RELAY_TTFT: &str = "nac_relay_ttft_seconds";
    pub const RELAY_TOKENS: &str = "nac_relay_tokens_total";
    pub const QUOTA_CONSUMED: &str = "nac_quota_consumed_total";
    pub const CHANNEL_HEALTH: &str = "nac_channel_health";
    pub const CACHE_HITS: &str = "nac_cache_hits_total";
    pub const PLUGIN_HOOK_DURATION: &str = "nac_plugin_hook_duration_seconds";
    pub const PLUGIN_ERRORS: &str = "nac_plugin_errors_total";
    pub const DB_POOL: &str = "nac_db_pool_connections";
}
