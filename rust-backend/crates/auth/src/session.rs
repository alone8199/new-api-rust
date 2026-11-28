//! 会话凭证：`sid`、refresh 凭证的生成与哈希。
//!
//! 设计要点：**access token 无状态、refresh 凭证有状态**。
//!
//! - access token 是 JWT，15 分钟，服务端不查库 —— 中继链路的每个请求都要验它，
//!   不能引入一次额外的数据库往返。
//! - refresh 凭证是随机 32 字节，只以 SHA-256 落库。它只在 `POST /api/user/auth/refresh`
//!   时被交换，频率是「每 15 分钟一次」而不是「每请求一次」，所以查库不心疼。
//!
//! 两者都带 `sid`：access token 的 `sid` 让服务端在**不查库**的情况下仍能
//! 判断「这个 token 属于哪个会话」，从而在被踢下线时（`auth_version` 自增）
//! 让所有旧 token 一起失效。

use base64::Engine as _;
use sha2::{Digest, Sha256};

/// access token 有效期。15 分钟是「泄露后窗口足够短」与「刷新次数足够少」的折中，
/// 前端会在过期前 60 秒主动刷新，用户无感。
pub const ACCESS_TOKEN_TTL_SECS: i64 = 900;

/// refresh 凭证有效期。`remember` 为真时 30 天，否则 1 天（关掉浏览器即失效）。
pub const REFRESH_TTL_REMEMBER_SECS: i64 = 30 * 24 * 3600;
pub const REFRESH_TTL_SESSION_SECS: i64 = 24 * 3600;

/// 生成会话标识。用 UUIDv4 而不是自增 id：`sid` 会出现在响应体与
/// `X-Auth-Session` 头里，用自增 id 会泄露「系统里有多少次登录」。
pub fn new_sid() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// 生成 refresh 凭证，返回（明文, 哈希）。
///
/// 明文只出现在 `Set-Cookie` 里，之后任何地方都不该再见到它。
pub fn new_refresh_token() -> (String, String) {
    let raw: [u8; 32] = rand::random();
    let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw);
    let hash = hash_refresh_token(&token);
    (token, hash)
}

/// 对 refresh 凭证做 SHA-256。
///
/// 这里用裸 SHA-256 而不是 argon2：凭证本身就是 256 位随机数，不存在字典攻击面，
/// 慢哈希只会让每次刷新多花 50ms。口令才需要 argon2。
pub fn hash_refresh_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex(&h.finalize())
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sid_is_unique_and_url_safe() {
        let a = new_sid();
        let b = new_sid();
        assert_ne!(a, b);
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn refresh_token_hash_is_stable_and_not_reversible() {
        let (token, hash) = new_refresh_token();
        assert_eq!(hash_refresh_token(&token), hash);
        assert_eq!(hash.len(), 64);
        assert!(!hash.contains(&token));
    }

    #[test]
    fn refresh_tokens_differ() {
        let (a, _) = new_refresh_token();
        let (b, _) = new_refresh_token();
        assert_ne!(a, b);
    }
}
