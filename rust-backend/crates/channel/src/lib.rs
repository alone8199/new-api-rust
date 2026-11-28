//! `nac-channel`：渠道适配器、能力索引、路由选择与熔断。

pub mod adapter;
pub mod health;
pub mod selector;
pub mod types;

pub use adapter::{build_upstream_request, Adapter};
pub use health::{ChannelHealth, CircuitBreaker};
pub use selector::{AbilityIndex, ChannelSelector, Selection};
pub use types::Protocol;
pub use types::{RelayContext, UpstreamRequest, Usage};
