//! 口令哈希与校验。
//!
//! 新哈希一律 `argon2id`（OWASP 2024 推荐参数：m=19MiB, t=2, p=1）。
//! 为兼容旧库，校验同时支持 `$2a$`/`$2b$`/`$2y$` 的 bcrypt 哈希。

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};

/// 参数选择依据：19 MiB 内存、2 次迭代、1 并行度——在 1 核 2G 的容器上约 25ms，
/// 足以让离线爆破代价高企，又不至于让登录接口成为 CPU 瓶颈。
fn argon2id() -> Argon2<'static> {
    let params = Params::new(19456, 2, 1, None).expect("argon2 参数合法");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// 生成口令哈希。
pub fn hash_password(plain: &str) -> crate::Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    argon2id()
        .hash_password(plain.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| nac_core::error::AppError::internal(format!("哈希失败: {e}")))
}

/// 校验口令。任何格式错误都返回 `false`，不区分「哈希坏」与「密码错」——
/// 避免通过错误信息差异探测账号状态。
pub fn verify_password(hash: &str, plain: &str) -> bool {
    if hash.is_empty() {
        return false;
    }
    if hash.starts_with("$argon2") {
        return match PasswordHash::new(hash) {
            Ok(parsed) => Argon2::default()
                .verify_password(plain.as_bytes(), &parsed)
                .is_ok(),
            Err(_) => false,
        };
    }
    if hash.starts_with("$2a$") || hash.starts_with("$2b$") || hash.starts_with("$2y$") {
        return bcrypt::verify(plain, hash).unwrap_or(false);
    }
    // 未知算法：拒绝而不是放行
    false
}

/// 是否需要重新哈希（算法或参数升级）。
///
/// 调用时机：登录校验通过后，若返回 true 则用新算法重写该用户的密码列。
/// 这样存量 bcrypt 账号会在使用中逐步迁移到 argon2id，无需一次性刷库。
pub fn needs_rehash(hash: &str) -> bool {
    if hash.starts_with("$2") {
        return true; // bcrypt → argon2id
    }
    let Ok(parsed) = PasswordHash::new(hash) else { return true };
    if parsed.algorithm.as_str() != "argon2id" {
        return true;
    }
    // ParamsString 的规范形式如 "m=19456,t=2,p=1"，字符串比较即可判定参数是否过期
    parsed.params.to_string() != target_params()
}

/// 目标参数串（与 [`argon2id`] 实际构造保持一致）。
fn target_params() -> String {
    let p = Params::new(19456, 2, 1, None).expect("argon2 参数合法");
    format!("m={},t={},p={}", p.m_cost(), p.t_cost(), p.p_cost())
}

/// 口令强度检查。返回不通过的原因。
///
/// 规则：长度 ≥ 8、不全为同一字符、不包含在常见弱口令表中。
/// 不强制复杂度组合——NIST SP 800-63B 已不再推荐强制大小写数字符号混合。
pub fn validate_strength(plain: &str) -> Result<(), String> {
    if plain.chars().count() < 8 {
        return Err("密码长度至少 8 位".into());
    }
    if plain.chars().count() > 128 {
        return Err("密码长度不能超过 128 位".into());
    }
    if plain.chars().all(|c| c == plain.chars().next().unwrap()) {
        return Err("密码不能是单一重复字符".into());
    }
    const WEAK: &[&str] = &[
        "12345678",
        "123456789",
        "password",
        "password1",
        "qwertyui",
        "abc12345",
        "11111111",
        "iloveyou",
        "admin123",
        "letmein1",
    ];
    if WEAK.contains(&plain.to_ascii_lowercase().as_str()) {
        return Err("密码过于常见，请更换".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argon2_roundtrip() {
        let h = hash_password("correct horse battery").unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify_password(&h, "correct horse battery"));
        assert!(!verify_password(&h, "wrong"));
    }

    #[test]
    fn same_password_gets_different_hash() {
        let a = hash_password("same-password").unwrap();
        let b = hash_password("same-password").unwrap();
        assert_ne!(a, b, "必须使用随机 salt");
        assert!(verify_password(&a, "same-password"));
        assert!(verify_password(&b, "same-password"));
    }

    #[test]
    fn bcrypt_legacy_hash_verifies() {
        // 原项目存量哈希（cost=10）
        let legacy = bcrypt::hash("legacy-pass", 10).unwrap();
        assert!(legacy.starts_with("$2"));
        assert!(verify_password(&legacy, "legacy-pass"));
        assert!(!verify_password(&legacy, "nope"));
        assert!(needs_rehash(&legacy), "bcrypt 应标记为需升级");
    }

    #[test]
    fn empty_or_garbage_hash_fails_safely() {
        assert!(!verify_password("", "x"));
        assert!(!verify_password("plaintext", "plaintext"));
        assert!(!verify_password("$argon2id$broken", "x"));
    }

    #[test]
    fn strength_rules() {
        assert!(validate_strength("short").is_err());
        assert!(validate_strength("aaaaaaaaaa").is_err());
        assert!(validate_strength("password").is_err());
        assert!(validate_strength("Str0ng-Passphrase!").is_ok());
        assert!(validate_strength(&"x".repeat(200)).is_err());
    }
}
