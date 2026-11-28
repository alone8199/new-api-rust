//! `nac-core`：领域模型、错误码体系、常量与通用类型。
//!
//! 本 crate 是依赖图的叶子节点——它**不依赖任何其它内部 crate**，
//! 也不依赖 sqlx / axum / reqwest，因此可被任意层安全引用，保证依赖无环。

pub mod constant;
pub mod dto;
pub mod error;
pub mod model;
pub mod types;

pub use error::{ApiError, AppError, ErrorCode, Result};
