//! `nac-billing`：模型价格表、倍率计算、预扣与结算。
//!
//! ## 计费口径（必须与原项目一致，否则用户看到的账单会变）
//!
//! ```text
//! 按 token：quota = (prompt + completion × completion_ratio) × model_ratio × group_ratio
//! 按次：    quota = price_per_time × quota_per_unit × group_ratio
//! ```
//!
//! 其中 `model_ratio` 的单位是「每 1 token 折算的 quota 倍数」：默认
//! `quota_per_unit = 500_000`（1 美元 = 50 万 quota），故 `ratio = 1.25`
//! 等价于 $2.5 / 1M tokens。
//!
//! ## 为什么金额用 i64
//!
//! quota 是整数累加字段，浮点累加会有 0.0001 级别的漂移，一年下来账单对不上。
//! 计算过程用 f64（倍率本身是小数），**最终一次取整**才落库。

pub mod engine;
pub mod price;

pub use engine::{Bill, BillingEngine, PreConsume};
pub use price::{ModelPrice, PriceTable};
