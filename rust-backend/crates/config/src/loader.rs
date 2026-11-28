//! 配置加载：默认值 → TOML → 环境变量。

use std::path::Path;

use thiserror::Error;

use crate::{Config, Secret};

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("配置文件读取失败 {path}: {source}")]
    Read {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("配置文件解析失败 {path}: {source}")]
    Parse {
        path: String,
        #[source]
        source: toml::de::Error,
    },
    #[error("环境变量 {name} 取值非法：{value}")]
    Env { name: String, value: String },
}

/// 从环境变量读字符串；空串视为未设置（便于 Helm chart 留空）。
fn env_str(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn env_parse<T: std::str::FromStr>(name: &str) -> Result<Option<T>, ConfigError> {
    match env_str(name) {
        None => Ok(None),
        Some(v) => v.parse::<T>().map(Some).map_err(|_| ConfigError::Env {
            name: name.to_string(),
            value: v,
        }),
    }
}

fn env_bool(name: &str) -> Option<bool> {
    env_str(name).map(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

/// 加载配置。优先级：环境变量 > TOML > 内置默认值。
///
/// 配置文件路径由 `NAC_CONFIG` 或 `CONFIG_FILE` 指定，未指定且文件不存在时全部使用默认值，
/// 保证「零配置即可启动」（SQLite 本地库）。
pub fn load() -> Result<Config, ConfigError> {
    let mut cfg = Config::default();

    // ---- 1. TOML ----
    if let Some(path) = env_str("NAC_CONFIG").or_else(|| env_str("CONFIG_FILE")) {
        if Path::new(&path).exists() {
            let text = std::fs::read_to_string(&path).map_err(|e| ConfigError::Read {
                path: path.clone(),
                source: e,
            })?;
            cfg = toml::from_str(&text).map_err(|e| ConfigError::Parse {
                path: path.clone(),
                source: e,
            })?;
        }
    }

    // ---- 2. 服务器 ----
    if let Some(v) = env_str("HOST") {
        cfg.server.host = v;
    }
    if let Some(v) = env_parse::<u16>("PORT")? {
        cfg.server.port = v;
    }
    if let Some(v) = env_parse::<u64>("REQUEST_TIMEOUT")? {
        cfg.server.request_timeout_secs = v;
    }
    if let Some(v) = env_parse::<usize>("MAX_BODY_BYTES")? {
        cfg.server.max_body_bytes = v;
    }

    // ---- 3. 数据库 ----
    if let Some(v) = env_str("SQL_DSN").or_else(|| env_str("DATABASE_URL")) {
        cfg.database.dsn = v;
    }
    if let Some(v) = env_parse::<u32>("SQL_MAX_CONNECTIONS")? {
        cfg.database.max_connections = v;
    }
    if let Some(v) = env_parse::<u32>("SQL_MIN_CONNECTIONS")? {
        cfg.database.min_connections = v;
    }
    if let Some(v) = env_bool("BATCH_UPDATE_ENABLED") {
        cfg.database.log_batch_enabled = v;
    }
    if let Some(v) = env_parse::<usize>("BATCH_UPDATE_SIZE")? {
        cfg.database.log_batch_size = v;
    }
    if let Some(v) = env_parse::<u64>("BATCH_UPDATE_INTERVAL")? {
        // 原项目该变量单位为秒，此处保持兼容
        cfg.database.log_batch_interval_ms = v.saturating_mul(1000).max(100);
    }

    // ---- 4. 日志 ----
    if let Some(v) = env_str("LOG_LEVEL") {
        cfg.log.level = v.to_ascii_lowercase();
    }
    if let Some(v) = env_str("LOG_FORMAT") {
        cfg.log.format = v.to_ascii_lowercase();
    }
    if let Some(v) = env_bool("LOG_REDACT_SECRETS") {
        cfg.log.redact_secrets = v;
    }

    // ---- 5. 安全 ----
    if let Some(v) = env_str("SESSION_SECRET") {
        cfg.security.session_secret = Secret::new(v);
    }
    if let Some(v) = env_str("CRYPTO_KEY") {
        cfg.security.crypto_key = Secret::new(v);
    }
    if let Some(v) = env_parse::<i64>("SESSION_TTL")? {
        cfg.security.session_ttl_secs = v;
    }
    if let Some(v) = env_bool("COOKIE_SECURE") {
        cfg.security.cookie_secure = v;
    }
    if cfg.security.session_secret.is_empty() {
        // 单实例开箱可用；多实例必须显式配置，否则 JWT 互不认签——启动日志会 warn。
        cfg.security.session_secret =
            Secret::new(nac_core::types::sha256_hex(uuid_seed().as_bytes()));
    }

    // ---- 6. Redis ----
    if let Some(v) = env_str("REDIS_CONN_STRING") {
        cfg.redis.url = v;
    }

    // ---- 7. 中继 ----
    if let Some(v) = env_parse::<u64>("RELAY_TIMEOUT")? {
        cfg.relay.request_timeout_secs = v;
    }
    if let Some(v) = env_parse::<u64>("RELAY_CONNECT_TIMEOUT")? {
        cfg.relay.connect_timeout_secs = v;
    }
    if let Some(v) = env_parse::<u32>("RELAY_MAX_RETRIES")? {
        cfg.relay.max_retries = v;
    }
    if let Some(v) = env_parse::<usize>("RELAY_POOL_IDLE_PER_HOST")? {
        cfg.relay.pool_max_idle_per_host = v;
    }
    if let Some(v) = env_bool("RELAY_ZERO_COPY") {
        cfg.relay.zero_copy = v;
    }

    // ---- 8. 限流 ----
    if let Some(v) = env_parse::<u32>("GLOBAL_API_RATE_LIMIT")? {
        cfg.rate_limit.default_rpm = v;
    }
    if let Some(v) = env_parse::<u32>("IP_RATE_LIMIT")? {
        cfg.rate_limit.ip_rpm = v;
    }

    // ---- 9. 插件 ----
    if let Some(v) = env_bool("PLUGIN_ENABLED") {
        cfg.plugin.enabled = v;
    }
    if let Some(v) = env_str("PLUGIN_DIR") {
        cfg.plugin.dir = v;
    }
    if let Some(v) = env_parse::<usize>("PLUGIN_JS_MEMORY_LIMIT_MB")? {
        cfg.plugin.js_memory_limit_mb = v;
    }
    if let Some(v) = env_parse::<u64>("PLUGIN_JS_TIMEOUT_MS")? {
        cfg.plugin.js_timeout_ms = v;
    }
    if let Some(v) = env_bool("PLUGIN_ALLOW_NATIVE") {
        cfg.plugin.allow_native = v;
    }

    // ---- 10. 计费 ----
    if let Some(v) = env_parse::<f64>("QUOTA_PER_UNIT")? {
        if v > 0.0 {
            cfg.billing.quota_per_unit = v;
        }
    }

    Ok(cfg)
}

fn uuid_seed() -> String {
    format!("{}{}", uuid::Uuid::new_v4(), std::process::id())
}

impl Config {
    /// 启动期自检：把危险/矛盾配置显式暴露为告警，而不是静默运行。
    pub fn sanity_warnings(&self) -> Vec<String> {
        let mut w = Vec::new();
        if self.security.session_secret.is_empty() {
            w.push("SESSION_SECRET 未配置，已生成临时密钥：多实例部署将互不认签".into());
        }
        if self.database.kind() == crate::DbKind::Sqlite && self.database.max_connections > 8 {
            w.push(
                "SQLite 建议 max_connections ≤ 8，当前值过高会加剧写锁竞争（见阶段0 瓶颈 B-03）"
                    .into(),
            );
        }
        if self.plugin.allow_native {
            w.push("PLUGIN_ALLOW_NATIVE 已开启：原生插件不受沙箱保护，请确认签名校验已就绪".into());
        }
        if self.server.cors_origins.iter().any(|o| o == "*") && self.security.cookie_secure {
            w.push("CORS 为 * 且启用 Secure Cookie，浏览器将拒绝携带凭证".into());
        }
        w
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_startable() {
        let c = Config::default();
        assert!(!c.server.host.is_empty());
        assert!(c.database.dsn.starts_with("sqlite://"));
        assert_eq!(c.plugin.js_timeout_ms, 200);
        assert!(!c.redis_enabled());
    }

    #[test]
    fn env_bool_variants() {
        std::env::set_var("NAC_TEST_BOOL", "YES");
        assert_eq!(env_bool("NAC_TEST_BOOL"), Some(true));
        std::env::set_var("NAC_TEST_BOOL", "0");
        assert_eq!(env_bool("NAC_TEST_BOOL"), Some(false));
        std::env::remove_var("NAC_TEST_BOOL");
        assert_eq!(env_bool("NAC_TEST_BOOL"), None);
    }

    #[test]
    fn empty_env_is_treated_as_unset() {
        std::env::set_var("NAC_TEST_EMPTY", "   ");
        assert_eq!(env_str("NAC_TEST_EMPTY"), None);
        std::env::remove_var("NAC_TEST_EMPTY");
    }

    #[test]
    fn sqlite_pool_warning() {
        let mut c = Config::default();
        c.database.max_connections = 32;
        assert!(c.sanity_warnings().iter().any(|w| w.contains("SQLite")));
    }
}
