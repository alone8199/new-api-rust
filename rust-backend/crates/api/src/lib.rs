//! `nac-api`：HTTP 层。路由注册、鉴权提取器、请求/响应视图与全部 handler。
//!
//! 分层约定：
//! - **handler 不写 SQL**，只调 `nac-storage` 的仓储方法；
//! - **handler 不做计费算术**，只调 `nac-billing`；
//! - **handler 不拼上游请求**，只调 `nac-relay`。
//!
//! 这样每个 handler 都能在 30 行内读完，改动影响面可控。

pub mod extract;
pub mod handlers;
pub mod mail;
pub mod middleware;
pub mod respond;
pub mod routes;
pub mod state;
pub mod views;

pub use extract::{AdminUser, RelayAuth};
pub use respond::{ApiError, ApiResult, RelayError, RelayResult};
pub use routes::build_router;
pub use state::{AppState, AuthUser};
