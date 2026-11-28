//! 领域实体，与数据库表一一对应（表名由 `#[sqlx(rename)]` 或仓储层 SQL 指定）。
//!
//! 设计要点：
//! 1. **时间戳统一 `i64`（Unix 秒）**，与 API JSON 一致，避免每层转换；
//! 2. 金额/额度统一 `i64`（quota），倍率统一 `f64`，与原项目字段类型完全对齐；
//! 3. JSON 列（`setting`、`model_mapping`、`other`）在实体里保留为 `String`，
//!    由上层按需 `serde_json::from_str`——这样迁移旧库时不会因脏数据导致整行解析失败。

use serde::{Deserialize, Serialize};

use crate::constant::{channel_status, status, token_status};

// ============================ 用户 ============================

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, Default)]
pub struct User {
    pub id: i64,
    pub username: String,
    /// `argon2id` / `bcrypt` 哈希。空串表示纯 OAuth 账号。
    pub password: String,
    pub display_name: String,
    pub role: i32,
    pub status: i32,
    pub email: String,
    pub quota: i64,
    pub used_quota: i64,
    pub request_count: i32,
    #[sqlx(rename = "group_name")]
    pub group: String,
    pub aff_code: String,
    pub aff_count: i32,
    pub aff_quota: i64,
    pub aff_history_quota: i64,
    pub inviter_id: i64,
    pub github_id: String,
    pub oidc_id: String,
    pub wechat_id: String,
    pub telegram_id: String,
    pub linux_do_id: String,
    pub access_token: Option<String>,
    /// JSON：用户个性化设置（通知、语言、主题等）。
    pub setting: String,
    pub remark: String,
    pub created_at: i64,
    pub last_login_at: i64,
    /// 改密/封禁后自增，使旧 JWT 立即失效（无需维护黑名单）。
    pub auth_version: i32,
    /// JSON 数组：细粒度管理员权限点，空表示按角色默认。
    pub admin_permissions: String,
}

impl User {
    pub fn is_admin(&self) -> bool {
        self.role >= crate::constant::role::ADMIN
    }
    pub fn is_root(&self) -> bool {
        self.role >= crate::constant::role::ROOT
    }
    pub fn is_enabled(&self) -> bool {
        self.status == status::ENABLED
    }
    /// 对外展示的显示名：`display_name` 优先，回落用户名。
    pub fn display(&self) -> &str {
        if self.display_name.is_empty() {
            &self.username
        } else {
            &self.display_name
        }
    }
}

// ============================ 令牌 ============================

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, Default)]
pub struct Token {
    pub id: i64,
    pub user_id: i64,
    /// 明文 Key（`sk-xxx`）。查询走 `key` 唯一索引，命中后有内存缓存。
    #[sqlx(rename = "token_key")]
    pub key: String,
    pub status: i32,
    pub name: String,
    pub created_time: i64,
    pub accessed_time: i64,
    /// `-1` 表示永不过期。
    pub expired_time: i64,
    pub remain_quota: i64,
    #[serde(with = "crate::types::boolserde")]
    pub unlimited_quota: i64,
    #[serde(with = "crate::types::boolserde")]
    pub model_limits_enabled: i64,
    /// 逗号分隔的模型名白名单。
    pub model_limits: String,
    /// 换行分隔的 IP 白名单，支持 CIDR。
    pub allow_ips: Option<String>,
    pub used_quota: i64,
    #[sqlx(rename = "group_name")]
    pub group: String,
    #[serde(with = "crate::types::boolserde")]
    pub cross_group_retry: i64,
    /// JSON 数组：自动分组候选（当 `group` 为 `auto` 时使用）。
    pub auto_groups: String,
    #[serde(with = "crate::types::boolserde")]
    pub allow_user_quota_query: i64,
}

impl Token {
    pub fn is_enabled(&self) -> bool {
        self.status == token_status::ENABLED
    }

    /// 是否已过期。`expired_time = -1` 永不过期。
    pub fn is_expired(&self, now: i64) -> bool {
        self.expired_time != -1 && self.expired_time < now
    }

    /// 剩余额度是否已耗尽。
    pub fn is_exhausted(&self) -> bool {
        !crate::types::boolserde::b(self.unlimited_quota) && self.remain_quota <= 0
    }

    /// 模型是否被允许。`model_limits_enabled=false` 时全部放行。
    pub fn allows_model(&self, model: &str) -> bool {
        if self.model_limits_enabled == 0 {
            return true;
        }
        self.model_limits
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .any(|m| m == model)
    }
}

// ============================ 渠道 ============================

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, Default)]
pub struct Channel {
    pub id: i64,
    #[sqlx(rename = "type")]
    pub r#type: i32,
    /// 多 Key 用换行分隔；也支持 `key1,key2` 形式。
    #[sqlx(rename = "channel_key")]
    pub key: String,
    pub openai_organization: Option<String>,
    pub test_model: Option<String>,
    pub status: i32,
    pub name: String,
    pub weight: i64,
    pub created_time: i64,
    pub test_time: i64,
    pub response_time: i64,
    pub base_url: Option<String>,
    /// JSON：渠道扩展参数（region、proxy、version 等）。
    pub other: String,
    pub balance: f64,
    pub balance_updated_time: i64,
    /// 逗号分隔的模型清单。
    pub models: String,
    /// 逗号分隔的可用分组。
    #[sqlx(rename = "group_name")]
    pub group: String,
    pub used_quota: i64,
    /// JSON：模型名重定向 `{"gpt-4":"gpt-4o"}`。
    pub model_mapping: String,
    /// JSON：上游状态码映射。
    pub status_code_mapping: String,
    pub priority: i64,
    pub auto_ban: i32,
    pub other_info: String,
    pub tag: Option<String>,
    /// JSON：渠道级设置（限速、超时、倍率覆盖等）。
    pub setting: String,
    /// JSON：请求参数覆盖。
    pub param_override: String,
    /// JSON：请求头覆盖。
    pub header_override: String,
    pub remark: Option<String>,
}

impl Channel {
    pub fn is_enabled(&self) -> bool {
        self.status == channel_status::ENABLED
    }

    pub fn model_list(&self) -> Vec<&str> {
        self.models
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn group_list(&self) -> Vec<&str> {
        self.group
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn supports_group(&self, g: &str) -> bool {
        self.group_list().contains(&g)
    }

    /// 解析模型重定向；解析失败返回空表而不是报错（脏数据不应阻断转发）。
    pub fn model_redirect(&self, model: &str) -> Option<String> {
        if self.model_mapping.is_empty() || self.model_mapping == "{}" {
            return None;
        }
        let m: std::collections::HashMap<String, String> =
            serde_json::from_str(&self.model_mapping).ok()?;
        m.get(model).cloned()
    }

    /// 取第 `idx` 个 key（多 Key 轮询）。
    pub fn key_at(&self, idx: usize) -> Option<&str> {
        let keys: Vec<&str> = self
            .key
            .split('\n')
            .flat_map(|l| l.split(','))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if keys.is_empty() {
            None
        } else {
            Some(keys[idx % keys.len()])
        }
    }

    pub fn key_count(&self) -> usize {
        self.key
            .split('\n')
            .flat_map(|l| l.split(','))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .count()
    }
}

/// 渠道能力索引。一次查询预加载全站可用「分组 × 模型 → 渠道」映射，
/// 避免每个请求都回表（原项目 `abilities` 表的设计目的）。
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, Default)]
pub struct Ability {
    #[sqlx(rename = "group_name")]
    pub group: String,
    pub model: String,
    pub channel_id: i64,
    #[serde(with = "crate::types::boolserde")]
    pub enabled: i64,
    pub priority: i64,
    pub weight: i64,
    pub tag: Option<String>,
}

// ============================ 日志 ============================

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, Default)]
pub struct Log {
    pub id: i64,
    pub user_id: i64,
    pub created_at: i64,
    #[sqlx(rename = "type")]
    pub r#type: i32,
    pub content: String,
    pub username: String,
    pub token_name: String,
    pub model_name: String,
    pub quota: i64,
    pub prompt_tokens: i32,
    pub completion_tokens: i32,
    /// 耗时，单位秒（与原项目一致，为 float 存储）。
    pub use_time: f64,
    #[serde(with = "crate::types::boolserde")]
    pub is_stream: i64,
    pub channel_id: i64,
    pub channel_name: String,
    pub token_id: i64,
    #[sqlx(rename = "group_name")]
    pub group: String,
    pub ip: String,
    pub request_id: String,
    pub upstream_request_id: String,
    /// JSON：扩展字段（缓存命中 token、插件注入字段等）。
    pub other: String,
}

// ============================ 兑换码 ============================

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, Default)]
pub struct Redemption {
    pub id: i64,
    pub user_id: i64,
    #[sqlx(rename = "redemption_key")]
    pub key: String,
    pub status: i32,
    pub name: String,
    pub quota: i64,
    pub created_time: i64,
    pub redeemed_time: i64,
    pub count: i32,
    pub used_user_id: i64,
    pub expired_time: i64,
}

// ============================ 充值订单 ============================

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, Default)]
pub struct TopUp {
    pub id: i64,
    pub user_id: i64,
    /// 到账额度（quota）。
    pub amount: i64,
    /// 实付金额（美元）。
    pub money: f64,
    pub trade_no: String,
    pub payment_method: String,
    pub payment_provider: String,
    pub create_time: i64,
    pub complete_time: i64,
    pub status: i32,
}

// ============================ 系统设置 ============================

/// `options` 表：key-value 配置，值为 JSON 字符串。
///
/// 原项目把全部系统设置放在这张表里（39 个设置分区、数百个键）。
/// 保留这个结构是为了让旧库可以直接迁移，且前端「设置」页无需改动数据源。
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, Default)]
pub struct OptionItem {
    #[sqlx(rename = "option_key")]
    pub key: String,
    #[sqlx(rename = "option_value")]
    pub value: String,
}

// ============================ 模型元数据 ============================

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, Default)]
pub struct ModelMeta {
    pub id: i64,
    pub model_name: String,
    /// 提示倍率。
    pub ratio: f64,
    /// 补全倍率。
    pub completion_ratio: f64,
    /// 是否按次计费。
    #[serde(with = "crate::types::boolserde")]
    pub by_times: i64,
    /// 按次计费时的单价（美元/次）。
    pub price_per_time: f64,
    /// 逗号分隔的可用分组；空表示全部分组。
    #[sqlx(rename = "group_names")]
    pub groups: String,
    pub description: String,
    pub vendor_id: i64,
    pub status: i32,
    pub created_time: i64,
}

// ============================ 分组 ============================

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, Default)]
pub struct GroupRatio {
    pub id: i64,
    pub group_name: String,
    /// 分组倍率（1.0 = 不额外加价）。
    pub ratio: f64,
    /// 逗号分隔的可用模型；空表示全部。
    pub models: String,
    #[serde(with = "crate::types::boolserde")]
    pub is_default: i64,
    pub sort: i32,
    pub description: String,
}

// ============================ 审计日志 ============================

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, Default)]
pub struct AuditLog {
    pub id: i64,
    pub created_at: i64,
    pub actor_id: i64,
    pub actor_name: String,
    pub action: String,
    pub target_type: String,
    pub target_id: String,
    /// JSON：变更前后快照（敏感字段已脱敏）。
    pub detail: String,
    pub ip: String,
    #[serde(with = "crate::types::boolserde")]
    pub success: i64,
    pub error: String,
}

// ============================ 会话 ============================

/// 一次登录产生的会话。
///
/// 与 JWT 的分工：JWT 是**无状态**的短期凭证（15 分钟，带 `sid`），会话是
/// **有状态**的记录（谁在哪个 IP/UA 上登录、什么时候活跃、是否被踢下线）。
/// 只有会话能撤销 —— 用户改密码、管理员封号、「退出所有设备」都靠 `revoked`。
///
/// `token_hash` 是 refresh 凭证的 SHA-256，明文只在签发那一刻存在于
/// Set-Cookie 里。数据库泄露不等于会话可被冒用。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UserSession {
    pub id: i64,
    /// 对外标识。前端用它做多标签页同步、刷新时校验会话归属。
    pub sid: String,
    pub user_id: i64,
    pub token_hash: String,
    /// `password` / `oauth:<provider>` / `token`。
    pub login_method: String,
    pub ip: String,
    pub user_agent: String,
    pub created_at: i64,
    pub last_active_at: i64,
    pub expires_at: i64,
    pub revoked: i64,
}

impl UserSession {
    pub fn is_valid(&self, now: i64) -> bool {
        self.revoked == 0 && self.expires_at > now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token() -> Token {
        Token {
            model_limits_enabled: 1,
            model_limits: "gpt-4o, claude-3-5-sonnet".into(),
            expired_time: -1,
            unlimited_quota: 0,
            remain_quota: 100,
            ..Default::default()
        }
    }

    #[test]
    fn token_model_whitelist() {
        let t = token();
        assert!(t.allows_model("gpt-4o"));
        assert!(t.allows_model("claude-3-5-sonnet"));
        assert!(!t.allows_model("gpt-3.5"));
    }

    #[test]
    fn token_disabled_whitelist_allows_all() {
        let mut t = token();
        t.model_limits_enabled = 0;
        assert!(t.allows_model("anything"));
    }

    #[test]
    fn token_expiry() {
        let mut t = token();
        assert!(!t.is_expired(9_999_999_999));
        t.expired_time = 1000;
        assert!(t.is_expired(2000));
        assert!(!t.is_expired(500));
    }

    #[test]
    fn token_exhausted() {
        let mut t = token();
        assert!(!t.is_exhausted());
        t.remain_quota = 0;
        assert!(t.is_exhausted());
        t.unlimited_quota = 1;
        assert!(!t.is_exhausted());
    }

    #[test]
    fn channel_parsing() {
        let c = Channel {
            key: "k1\nk2,k3".into(),
            models: "gpt-4o, gpt-4o-mini".into(),
            group: "default,vip".into(),
            model_mapping: r#"{"gpt-4":"gpt-4o"}"#.into(),
            ..Default::default()
        };
        assert_eq!(c.key_count(), 3);
        assert_eq!(c.key_at(0), Some("k1"));
        assert_eq!(c.key_at(4), Some("k2")); // 轮询回绕
        assert_eq!(c.model_list(), vec!["gpt-4o", "gpt-4o-mini"]);
        assert!(c.supports_group("vip"));
        assert!(!c.supports_group("svip"));
        assert_eq!(c.model_redirect("gpt-4"), Some("gpt-4o".into()));
        assert_eq!(c.model_redirect("gpt-4o"), None);
    }

    #[test]
    fn channel_dirty_json_does_not_panic() {
        let c = Channel {
            model_mapping: "not-json".into(),
            ..Default::default()
        };
        assert_eq!(c.model_redirect("x"), None);
    }

    #[test]
    fn user_helpers() {
        let u = User {
            role: 100,
            status: 1,
            username: "root".into(),
            ..Default::default()
        };
        assert!(u.is_root() && u.is_admin() && u.is_enabled());
        assert_eq!(u.display(), "root");
    }
}
