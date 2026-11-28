//! `nac-relay`：OpenAI 兼容转发、SSE 流式、重试与接算。
//!
//! 数据流：
//! ```text
//! 客户端 ──> RelayService::relay
//!              ├─ 插件 Hook: request.body_rewrite
//!              ├─ 预扣额度（余额不足立即拒绝，不打上游）
//!              ├─ ChannelSelector::select（优先级 + 加权随机 + 熔断过滤）
//!              ├─ adapter::build_upstream_request（协议适配）
//!              ├─ 插件 Hook: request.forward_before
//!              ├─ UpstreamClient::send
//!              ├─ 失败 → 熔断记账 → 下一个候选
//!              └─ 成功 → 非流式：协议转换 + usage 提取 + 结算
//!                       流式：零拷贝转发 + 旁路 tap + 流结束结算
//! ```

pub mod client;
pub mod convert;
pub mod service;
pub mod sse;

pub use client::{is_retryable_status, StreamTap, UpstreamClient, UpstreamResponse};
pub use service::{ChannelCache, RelayOutput, RelayService};
pub use sse::{extract_usage, SseEvent, SseParser};
