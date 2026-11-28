//! JWT 会话。
//!
//! ## 设计取舍：为什么用 `auth_version` 而不是黑名单
//!
//! 改密 / 封禁 / 「登出全部设备」都需要让已签发的 token 立即失效。
//! 黑名单需要存储每个 jti 并在每次请求时查询（Redis 往返或本地 LRU），
//! 而无状态方案只需在 users 行上放一个自增的 `auth_version`：
//!
//! - 签发时把当前版本写入 claim；
//! - 校验时比对数据库（或缓存）中的版本；
//! - 版本不一致即拒绝。
//!
//! 代价是校验必须读一次用户（已缓存，命中率 > 99%），换来零黑名单存储与天然多实例一致。

use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use nac_core::error::{AppError, ErrorCode};
use serde::{Deserialize, Serialize};

/// JWT 载荷。字段名保持简短以减小 token 体积（每个请求都带）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    /// 用户 ID
    pub sub: i64,
    /// 角色
    pub role: i32,
    /// 签发时的 auth_version
    pub ver: i32,
    /// 过期时间（Unix 秒）
    pub exp: i64,
    /// 签发时间
    pub iat: i64,
    /// 令牌唯一 ID（用于日志关联与排障）
    pub jti: String,
    /// 类型：`session`（浏览器会话）或 `access`（系统访问令牌）
    #[serde(default = "default_kind")]
    pub kind: String,
    /// 所属会话。用于「退出该设备」精确定位，以及刷新时校验会话未被换掉。
    /// 老版本签发的 token 没有这个字段，`default` 保证仍可解析。
    #[serde(default)]
    pub sid: String,
}

fn default_kind() -> String {
    "session".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Session,
    Access,
}

impl TokenKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TokenKind::Session => "session",
            TokenKind::Access => "access",
        }
    }
}

/// JWT 签发与校验器。`Clone` 廉价（只含两个 key）。
#[derive(Clone)]
pub struct JwtManager {
    encoding: EncodingKey,
    decoding: DecodingKey,
    ttl_secs: i64,
}

impl std::fmt::Debug for JwtManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwtManager")
            .field("ttl_secs", &self.ttl_secs)
            .finish_non_exhaustive()
    }
}

impl JwtManager {
    pub fn new(secret: &str, ttl_secs: i64) -> Self {
        Self {
            encoding: EncodingKey::from_secret(secret.as_bytes()),
            decoding: DecodingKey::from_secret(secret.as_bytes()),
            ttl_secs: ttl_secs.max(60),
        }
    }

    /// 签发。`auth_version` 取自当前用户行。
    pub fn issue(&self, user_id: i64, role: i32, auth_version: i32, kind: TokenKind) -> String {
        let now = nac_core::types::now_ts();
        let claims = Claims {
            sub: user_id,
            role,
            ver: auth_version,
            exp: now + self.ttl_secs,
            iat: now,
            jti: uuid::Uuid::new_v4().to_string(),
            kind: kind.as_str().to_string(),
            sid: String::new(),
        };
        // HS256 + 固定 header 类型：不设置 kid，避免多密钥轮换时的解析歧义
        encode(&Header::new(Algorithm::HS256), &claims, &self.encoding).unwrap_or_default()
    }

    /// 签发指定有效期的令牌（系统访问令牌用长期有效期）。
    pub fn issue_with_ttl(
        &self,
        user_id: i64,
        role: i32,
        auth_version: i32,
        kind: TokenKind,
        ttl_secs: i64,
    ) -> String {
        let now = nac_core::types::now_ts();
        let claims = Claims {
            sub: user_id,
            role,
            ver: auth_version,
            exp: now + ttl_secs,
            iat: now,
            jti: uuid::Uuid::new_v4().to_string(),
            kind: kind.as_str().to_string(),
            sid: String::new(),
        };
        encode(&Header::new(Algorithm::HS256), &claims, &self.encoding).unwrap_or_default()
    }

    /// 签发会话 access token（带 `sid`）。
    ///
    /// 与 [`Self::issue`] 的区别只有 `sid`：浏览器登录走这条，系统访问令牌走旧的。
    /// 带 `sid` 之后，服务端即便不查库也能知道「这个 token 属于哪次登录」，
    /// 从而支持「只踢掉某一台设备」。
    pub fn issue_session(
        &self,
        user_id: i64,
        role: i32,
        auth_version: i32,
        sid: &str,
        ttl_secs: i64,
    ) -> String {
        let now = nac_core::types::now_ts();
        let claims = Claims {
            sub: user_id,
            role,
            ver: auth_version,
            exp: now + ttl_secs.max(60),
            iat: now,
            jti: uuid::Uuid::new_v4().to_string(),
            kind: TokenKind::Session.as_str().to_string(),
            sid: sid.to_string(),
        };
        encode(&Header::new(Algorithm::HS256), &claims, &self.encoding).unwrap_or_default()
    }

    /// 解析并校验签名与过期时间。
    ///
    /// **不校验 `auth_version`**——那需要查库，由调用方（api 中间件）完成。
    /// 这样本函数保持纯函数性质，便于单测。
    pub fn verify(&self, token: &str) -> Result<Claims, AppError> {
        let mut v = Validation::new(Algorithm::HS256);
        v.validate_exp = true;
        v.leeway = 5; // 容忍 5 秒时钟漂移
        decode::<Claims>(token, &self.decoding, &v)
            .map(|d| d.claims)
            .map_err(|e| {
                use jsonwebtoken::errors::ErrorKind;
                match e.kind() {
                    ErrorKind::ExpiredSignature => {
                        AppError::new(ErrorCode::TokenExpired, "登录已过期，请重新登录")
                            .with_status(http::StatusCode::UNAUTHORIZED)
                    }
                    _ => AppError::unauthorized("无效的凭证"),
                }
            })
    }

    pub fn ttl_secs(&self) -> i64 {
        self.ttl_secs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mgr() -> JwtManager {
        JwtManager::new("test-secret-key-at-least-32-bytes-long!", 3600)
    }

    #[test]
    fn issue_and_verify() {
        let m = mgr();
        let t = m.issue(42, 1, 3, TokenKind::Session);
        let c = m.verify(&t).unwrap();
        assert_eq!(c.sub, 42);
        assert_eq!(c.role, 1);
        assert_eq!(c.ver, 3);
        assert_eq!(c.kind, "session");
        assert!(!c.jti.is_empty());
    }

    #[test]
    fn wrong_secret_rejected() {
        let a = JwtManager::new("secret-a-32-bytes-long-padding-here", 3600);
        let b = JwtManager::new("secret-b-32-bytes-long-padding-here", 3600);
        let t = a.issue(1, 1, 0, TokenKind::Session);
        assert!(b.verify(&t).is_err());
    }

    #[test]
    fn tampered_token_rejected() {
        let m = mgr();
        let t = m.issue(1, 1, 0, TokenKind::Session);
        let mut parts: Vec<&str> = t.split('.').collect();
        // 篡改 payload（把 sub 改大）必须失败
        parts[1] = "eyJzdWIiOjk5OTk5OTk5LCJyb2xlIjoxMDAsInZlciI6MCwiZXhwIjo5OTk5OTk5OTk5LCJpYXQiOjAsImp0aSI6IngiLCJraW5kIjoic2Vzc2lvbiJ9";
        let forged = parts.join(".");
        assert!(m.verify(&forged).is_err());
    }

    #[test]
    fn expired_token_maps_to_token_expired() {
        let m = JwtManager::new("secret-32-bytes-long-padding-here!", 1);
        let t = m.issue_with_ttl(1, 1, 0, TokenKind::Session, -100);
        let err = m.verify(&t).unwrap_err();
        assert_eq!(err.code, ErrorCode::TokenExpired);
        assert_eq!(err.status, http::StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn access_token_kind_roundtrip() {
        let m = mgr();
        let t = m.issue_with_ttl(7, 10, 0, TokenKind::Access, 86400 * 30);
        let c = m.verify(&t).unwrap();
        assert_eq!(c.kind, "access");
        assert!(c.exp - c.iat >= 86400 * 29);
    }
}
