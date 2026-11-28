//! `nac-storage`：连接池、迁移、缓存与仓储。
//!
//! 依赖方向：`core` ← `config` ← `storage`，本 crate **不依赖** auth/billing/relay/api，
//! 保证存储层可被任意上层复用而不产生环。

pub mod cache;
pub mod db;
pub mod repo;
pub mod schema;

pub use cache::{build as build_cache, keys, Cache, MemoryCache, RedisCache};
pub use db::{Database, PoolStats};
pub use repo::admin::SystemStats;
pub use repo::log::{consume_log, LogFilter, LogSink, LogSummary};
pub use repo::Store;
