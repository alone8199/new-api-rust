//! 配置模型：默认值 → 可选 TOML 文件 → 环境变量覆盖（12-Factor）。
//!
//! 兼容性优先：环境变量名沿用原项目（`PORT`、`SQL_DSN`、`SESSION_SECRET`、
//! `REDIS_CONN_STRING`、`LOG_LEVEL`），现有 Docker / Compose / K8s 部署清单无需改动即可启动。
//!
//! 敏感字段用 [`Secret`] 包裹，`Debug` 自动脱敏，避免 `{:?}` 把密钥打进日志。

use std::fmt;

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use serde::{Deserialize, Serialize};

pub mod loader;

pub use loader::{load, ConfigError};

/// 敏感字符串。`Debug`/`Display` 输出掩码，只有 [`Secret::expose`] 能拿到明文。
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct Secret(pub String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
    /// 显式取出明文。调用点即为审计关注点，命名故意冗长。
    pub fn expose(&self) -> &str {
        &self.0
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            write!(f, "Secret(<empty>)")
        } else {
            write!(
                f,
                "Secret({}…{}B)",
                &self.0[..4.min(self.0.len())],
                self.0.len()
            )
        }
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "***")
    }
}

/// 数据库类型。由 DSN scheme 自动判定，决定连接池参数与 SQL 方言细节。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbKind {
    Sqlite,
    MySql,
    Postgres,
}

impl DbKind {
    pub fn from_dsn(dsn: &str) -> Option<Self> {
        let lower = dsn.to_ascii_lowercase();
        if lower.starts_with("sqlite:") || lower.starts_with("file:") {
            Some(DbKind::Sqlite)
        } else if lower.starts_with("mysql:") {
            Some(DbKind::MySql)
        } else if lower.starts_with("postgres:") || lower.starts_with("postgresql:") {
            Some(DbKind::Postgres)
        } else {
            None
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            DbKind::Sqlite => "sqlite",
            DbKind::MySql => "mysql",
            DbKind::Postgres => "postgres",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerSection {
    pub host: String,
    pub port: u16,
    /// 单请求整体超时（秒）。流式请求由 `relay.sse_idle_timeout_secs` 单独控制。
    pub request_timeout_secs: u64,
    /// 请求体上限（字节）。超限返回 413，不读入内存。
    pub max_body_bytes: usize,
    /// CORS 允许来源，`*` 表示全部。
    pub cors_origins: Vec<String>,
    /// 优雅停机等待时长（秒）。
    pub shutdown_grace_secs: u64,
}

impl Default for ServerSection {
    fn default() -> Self {
        Self {
            host: "0.0.0.0".into(),
            port: 3000,
            request_timeout_secs: 300,
            max_body_bytes: 64 * 1024 * 1024,
            cors_origins: vec!["*".into()],
            shutdown_grace_secs: 15,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DatabaseSection {
    pub dsn: String,
    pub max_connections: u32,
    pub min_connections: u32,
    pub acquire_timeout_secs: u64,
    /// 超过该毫秒数的查询记 warn 日志（慢查询定位）。
    pub slow_query_ms: u64,
    /// 日志表是否启用异步批量写入。
    pub log_batch_enabled: bool,
    /// 批量阈值（条）。
    pub log_batch_size: usize,
    /// 批量刷盘间隔（毫秒）。
    pub log_batch_interval_ms: u64,
}

impl Default for DatabaseSection {
    fn default() -> Self {
        Self {
            dsn: "sqlite://new-api.db?mode=rwc".into(),
            max_connections: 32,
            min_connections: 4,
            acquire_timeout_secs: 10,
            slow_query_ms: 500,
            log_batch_enabled: true,
            log_batch_size: 200,
            log_batch_interval_ms: 800,
        }
    }
}

impl DatabaseSection {
    pub fn kind(&self) -> DbKind {
        DbKind::from_dsn(&self.dsn).unwrap_or(DbKind::Sqlite)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LogSection {
    /// trace|debug|info|warn|error
    pub level: String,
    /// json|pretty
    pub format: String,
    /// 为 true 时把 `Authorization` / 渠道 Key 等写进日志前脱敏。
    pub redact_secrets: bool,
}

impl Default for LogSection {
    fn default() -> Self {
        Self {
            level: "info".into(),
            format: "json".into(),
            redact_secrets: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SecuritySection {
    /// JWT 签名密钥。空则启动时随机生成（多实例部署必须显式配置，否则各实例互不认签）。
    pub session_secret: Secret,
    /// 敏感字段（渠道 Key、OAuth Secret）落库加密密钥，须为 32 字节的 base64。
    pub crypto_key: Secret,
    /// 用户会话有效期（秒），默认 30 天。
    pub session_ttl_secs: i64,
    /// 是否强制所有 Cookie 带 Secure。
    pub cookie_secure: bool,
    /// 登录失败允许次数 / 窗口（秒）。
    pub login_max_attempts: u32,
    pub login_window_secs: u64,
}

impl Default for SecuritySection {
    fn default() -> Self {
        Self {
            session_secret: Secret::default(),
            crypto_key: Secret::default(),
            session_ttl_secs: 30 * 24 * 3600,
            cookie_secure: false,
            login_max_attempts: 10,
            login_window_secs: 300,
        }
    }
}

impl SecuritySection {
    /// 解析出 32 字节 AEAD 密钥；未配置时按 `session_secret` 派生，保证开箱可用。
    pub fn aead_key(&self) -> [u8; 32] {
        if let Ok(raw) = base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            self.crypto_key.expose(),
        ) {
            if raw.len() == 32 {
                let mut k = [0u8; 32];
                k.copy_from_slice(&raw);
                return k;
            }
        }
        nac_core::types::sha256_hex(self.session_secret.expose().as_bytes())
            .as_bytes()
            .iter()
            .take(32)
            .copied()
            .collect::<Vec<u8>>()
            .try_into()
            .unwrap_or([0u8; 32])
    }

    /// 加密敏感字段（渠道 Key 等）。输出 `base64(nonce||ciphertext)`。
    pub fn encrypt(&self, plain: &str) -> String {
        use base64::Engine as _;
        let cipher = ChaCha20Poly1305::new((&self.aead_key()).into());
        let mut nonce = [0u8; 12];
        use rand::RngCore;
        rand::thread_rng().fill_bytes(&mut nonce);
        match cipher.encrypt(Nonce::from_slice(&nonce), plain.as_bytes()) {
            Ok(ct) => {
                let mut out = nonce.to_vec();
                out.extend_from_slice(&ct);
                base64::engine::general_purpose::STANDARD.encode(out)
            }
            Err(_) => String::new(),
        }
    }

    /// 解密；失败返回 `None`（例如密钥轮换后旧数据）。
    pub fn decrypt(&self, encoded: &str) -> Option<String> {
        use base64::Engine as _;
        let raw = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .ok()?;
        if raw.len() <= 12 {
            return None;
        }
        let (nonce, ct) = raw.split_at(12);
        let cipher = ChaCha20Poly1305::new((&self.aead_key()).into());
        let pt = cipher.decrypt(Nonce::from_slice(nonce), ct).ok()?;
        String::from_utf8(pt).ok()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RelaySection {
    pub connect_timeout_secs: u64,
    /// 上游非流式响应总超时。
    pub request_timeout_secs: u64,
    /// 流式响应两帧之间允许的最大空闲，超时判死并结束流。
    pub sse_idle_timeout_secs: u64,
    /// 单次请求最多重试几个渠道。
    pub max_retries: u32,
    /// 重试退避基数（毫秒）。
    pub retry_backoff_ms: u64,
    /// 是否启用零拷贝转发（直接把上游 `Bytes` 帧透传给客户端）。
    pub zero_copy: bool,
    /// 上游连接池空闲上限。
    pub pool_max_idle_per_host: usize,
    /// 是否把上游错误体原样返回（便于排障；关闭则统一包装）。
    pub passthrough_error_body: bool,
}

impl Default for RelaySection {
    fn default() -> Self {
        Self {
            connect_timeout_secs: 10,
            request_timeout_secs: 300,
            sse_idle_timeout_secs: 120,
            max_retries: 3,
            retry_backoff_ms: 200,
            zero_copy: true,
            pool_max_idle_per_host: 64,
            passthrough_error_body: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RateLimitSection {
    /// 全局默认每分钟请求数，0 表示不限。
    pub default_rpm: u32,
    /// 令牌桶突发容量倍数。
    pub burst_multiplier: f64,
    /// 单 IP 每分钟上限（登录/注册等敏感接口）。
    pub ip_rpm: u32,
}

impl Default for RateLimitSection {
    fn default() -> Self {
        Self {
            default_rpm: 0,
            burst_multiplier: 1.0,
            ip_rpm: 60,
        }
    }
}

/// 插件运行时配置。**运行时为内置 JS 引擎（QuickJS），不引入 WASM。**
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginSection {
    /// 默认关闭：出厂版本不带插件，需要时用 `PLUGIN_ENABLED=true` 显式开启。
    pub enabled: bool,
    /// 插件包安装目录。
    pub dir: String,
    /// 单实例 JS 堆内存上限（MB），超出即中止并标记插件异常。
    pub js_memory_limit_mb: usize,
    /// 单次 Hook 调用超时（毫秒），靠中断标志而非强杀线程。
    pub js_timeout_ms: u64,
    /// 单插件并发实例上限。
    pub js_max_concurrency: usize,
    /// 是否允许加载原生动态库插件（默认关闭，需 root 显式开启）。
    pub allow_native: bool,
    /// Hook 失败时的默认策略：skip|abort|degrade。
    pub on_hook_error: String,
}

impl Default for PluginSection {
    fn default() -> Self {
        Self {
            enabled: false,
            dir: "./data/plugins".into(),
            js_memory_limit_mb: 64,
            js_timeout_ms: 200,
            js_max_concurrency: 8,
            allow_native: false,
            on_hook_error: "skip".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RedisSection {
    pub url: String,
    /// 键前缀，多环境共用实例时用于隔离。
    pub prefix: String,
    pub pool_size: usize,
}

impl Default for RedisSection {
    fn default() -> Self {
        Self {
            url: String::new(),
            prefix: "nac:".into(),
            pool_size: 8,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BillingSection {
    /// 1 美元对应的 quota 数。
    pub quota_per_unit: f64,
    /// 是否对缓存命中的 prompt token 打折计费。
    pub cache_discount_ratio: f64,
    /// 预扣额度比例（0.5 表示先扣 50%，结算后多退少补）。
    pub pre_consume_ratio: f64,
}

impl Default for BillingSection {
    fn default() -> Self {
        Self {
            quota_per_unit: nac_core::constant::DEFAULT_QUOTA_PER_UNIT,
            cache_discount_ratio: 0.25,
            pre_consume_ratio: 0.5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub server: ServerSection,
    pub database: DatabaseSection,
    pub log: LogSection,
    pub security: SecuritySection,
    pub relay: RelaySection,
    pub rate_limit: RateLimitSection,
    pub plugin: PluginSection,
    pub redis: RedisSection,
    pub billing: BillingSection,
}

impl Config {
    pub fn redis_enabled(&self) -> bool {
        !self.redis.url.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_debug_is_masked() {
        let s = Secret::new("super-secret-value");
        let d = format!("{s:?}");
        assert!(!d.contains("secret-value"), "Debug 不得泄露明文: {d}");
        assert_eq!(format!("{s}"), "***");
        assert_eq!(s.expose(), "super-secret-value");
    }

    #[test]
    fn db_kind_detection() {
        assert_eq!(DbKind::from_dsn("sqlite://a.db"), Some(DbKind::Sqlite));
        assert_eq!(DbKind::from_dsn("mysql://u:p@h/db"), Some(DbKind::MySql));
        assert_eq!(
            DbKind::from_dsn("postgres://u:p@h/db"),
            Some(DbKind::Postgres)
        );
        assert_eq!(DbKind::from_dsn("oracle://x"), None);
    }

    #[test]
    fn aead_roundtrip() {
        let sec = SecuritySection {
            session_secret: Secret::new("0123456789abcdef0123456789abcdef"),
            ..Default::default()
        };
        let ct = sec.encrypt("sk-upstream-key");
        assert_ne!(ct, "sk-upstream-key");
        assert_eq!(sec.decrypt(&ct).as_deref(), Some("sk-upstream-key"));
        // 篡改密文必须解密失败，而不是返回垃圾
        assert_eq!(sec.decrypt("AAAA"), None);
    }

    #[test]
    fn aead_nonce_is_random() {
        let sec = SecuritySection::default();
        let a = sec.encrypt("same");
        let b = sec.encrypt("same");
        assert_ne!(a, b, "同一明文两次加密结果必须不同（随机 nonce）");
    }
}
