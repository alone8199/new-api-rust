//! 日志初始化与脱敏。
//!
//! 默认 JSON 结构化输出（便于 Loki / ES 采集），`LOG_FORMAT=pretty` 切人类可读。
//! 脱敏是**默认开启**的：上游 Key、Authorization、Cookie 一旦进日志，等同密钥泄露。

use nac_config::LogSection;
use tracing_subscriber::filter::EnvFilter;
use tracing_subscriber::fmt;
use tracing_subscriber::prelude::*;

/// 初始化全局 tracing。重复调用是幂等的（第二次返回，不 panic）。
pub fn init_tracing(cfg: &LogSection) {
    let filter = EnvFilter::try_new(&cfg.level)
        .or_else(|_| EnvFilter::try_new("info"))
        .unwrap_or_else(|_| EnvFilter::new("info"));

    let json = cfg.format != "pretty";
    let registry = tracing_subscriber::registry().with(filter);

    if json {
        let layer = fmt::layer()
            .json()
            .with_current_span(true)
            .with_span_list(false)
            .with_target(true)
            .with_thread_ids(false);
        let _ = registry.with(layer).try_init();
    } else {
        let layer = fmt::layer().compact().with_target(true).with_ansi(true);
        let _ = registry.with(layer).try_init();
    }
}

/// 需要脱敏的请求/响应头（小写比较）。
const SENSITIVE_HEADERS: &[&str] = &[
    "authorization",
    "proxy-authorization",
    "x-api-key",
    "api-key",
    "x-goog-api-key",
    "cookie",
    "set-cookie",
    "x-auth-token",
    "openai-organization",
];

/// 头脱敏：敏感头只保留长度与前 4 位。
pub fn redact_header(name: &str, value: &str) -> String {
    if !SENSITIVE_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
        return value.to_string();
    }
    // Bearer sk-xxxx 形式：保留 scheme，其余打码
    if let Some(rest) = value.strip_prefix("Bearer ") {
        return format!("Bearer {}", nac_core::types::mask_secret(rest));
    }
    nac_core::types::mask_secret(value)
}

/// URL 脱敏：把 query 中的 `key` / `api_key` / `token` / `access_token` 参数替换为掩码。
pub fn redact_url(url: &str) -> String {
    let Some((path, query)) = url.split_once('?') else {
        return url.to_string();
    };
    let redacted: Vec<String> = query
        .split('&')
        .map(|kv| {
            let (k, v) = match kv.split_once('=') {
                Some((k, v)) => (k, v),
                None => return kv.to_string(),
            };
            const KEYS: &[&str] = &[
                "key",
                "api_key",
                "apikey",
                "token",
                "access_token",
                "secret",
            ];
            if KEYS.contains(&k.to_ascii_lowercase().as_str()) {
                format!("{k}={}", nac_core::types::mask_secret(v))
            } else {
                kv.to_string()
            }
        })
        .collect();
    format!("{path}?{}", redacted.join("&"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearer_token_is_masked() {
        let out = redact_header("Authorization", "Bearer sk-1234567890abcdefgh");
        assert!(out.starts_with("Bearer "));
        assert!(!out.contains("1234567890abcdefgh"));
    }

    #[test]
    fn safe_header_untouched() {
        assert_eq!(
            redact_header("Content-Type", "application/json"),
            "application/json"
        );
    }

    #[test]
    fn cookie_masked() {
        let out = redact_header("Cookie", "session=abcdefghijklmn");
        assert!(!out.contains("abcdefghijklmn"));
    }

    #[test]
    fn url_key_masked() {
        let out = redact_url("https://api.openai.com/v1/models?key=sk-secret-value&page=2");
        assert!(!out.contains("sk-secret-value"));
        assert!(out.contains("page=2"));
    }

    #[test]
    fn url_without_query_unchanged() {
        let u = "https://api.openai.com/v1/chat/completions";
        assert_eq!(redact_url(u), u);
    }
}
