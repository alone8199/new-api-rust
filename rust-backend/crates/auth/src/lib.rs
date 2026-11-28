//! `nac-auth`：口令哈希、JWT 会话、细粒度权限。
//!
//! 兼容性要点：原项目用 **bcrypt** 存密码，新实现默认 `argon2id`，但校验时
//! 自动识别哈希前缀——老用户首次登录即可通过，且校验成功后由上层触发就地升级
//! （见 `needs_rehash`）。

pub mod jwt;
pub mod password;
pub mod permission;
pub mod session;

pub use jwt::{Claims, JwtManager};
pub use password::{hash_password, needs_rehash, validate_strength, verify_password};
pub use session::{
    hash_refresh_token, new_refresh_token, new_sid, ACCESS_TOKEN_TTL_SECS,
    REFRESH_TTL_REMEMBER_SECS, REFRESH_TTL_SESSION_SECS,
};

/// crate 内统一结果类型。
pub type Result<T, E = nac_core::error::AppError> = std::result::Result<T, E>;
pub use permission::{Permission, PermissionSet};
