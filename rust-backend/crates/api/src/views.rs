//! 对外 DTO。实体不含敏感字段的直接映射，含敏感字段的一律经此处脱敏。
//!
//! 为什么不给实体加 `#[serde(skip)]`：存储层需要完整序列化（缓存），
//! 用独立 DTO 能让「哪些字段能出网」这件事在一个文件里一目了然。

use nac_auth::PermissionSet;
use nac_core::model::{Channel, Log, Token, User};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct UserView {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub role: i32,
    pub status: i32,
    pub email: String,
    pub quota: i64,
    pub used_quota: i64,
    pub request_count: i32,
    pub group: String,
    pub aff_code: String,
    pub aff_count: i32,
    pub aff_quota: i64,
    pub inviter_id: i64,
    pub created_at: i64,
    pub last_login_at: i64,
    /// 细粒度权限点；前端据此渲染菜单与按钮。
    pub permissions: Vec<&'static str>,
    /// 是否绑定了密码（纯 OAuth 账号为 false）。
    pub has_password: bool,
}

impl UserView {
    pub fn from_user(u: &User) -> Self {
        let perms = PermissionSet::from_user(u.role, &u.admin_permissions);
        Self {
            id: u.id,
            username: u.username.clone(),
            display_name: u.display().to_string(),
            role: u.role,
            status: u.status,
            email: u.email.clone(),
            quota: u.quota,
            used_quota: u.used_quota,
            request_count: u.request_count,
            group: u.group.clone(),
            aff_code: u.aff_code.clone(),
            aff_count: u.aff_count,
            aff_quota: u.aff_quota,
            inviter_id: u.inviter_id,
            created_at: u.created_at,
            last_login_at: u.last_login_at,
            permissions: perms.to_vec(),
            has_password: !u.password.is_empty(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct TokenView {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    /// 掩码后的 Key。仅创建时返回一次明文。
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_key: Option<String>,
    pub status: i32,
    pub created_time: i64,
    pub accessed_time: i64,
    pub expired_time: i64,
    pub remain_quota: i64,
    pub unlimited_quota: bool,
    pub used_quota: i64,
    pub group: String,
    pub model_limits: String,
    pub model_limits_enabled: bool,
    pub allow_ips: String,
    pub cross_group_retry: bool,
    pub auto_groups: String,
}

impl TokenView {
    /// `reveal=true` 仅在「刚创建」的响应里使用。
    pub fn from_token(t: &Token, reveal: bool) -> Self {
        Self {
            id: t.id,
            user_id: t.user_id,
            name: t.name.clone(),
            key: nac_core::types::mask_secret(&t.key),
            full_key: if reveal { Some(t.key.clone()) } else { None },
            status: t.status,
            created_time: t.created_time,
            accessed_time: t.accessed_time,
            expired_time: t.expired_time,
            remain_quota: t.remain_quota,
            unlimited_quota: nac_core::types::boolserde::b(t.unlimited_quota),
            used_quota: t.used_quota,
            group: t.group.clone(),
            model_limits: t.model_limits.clone(),
            model_limits_enabled: nac_core::types::boolserde::b(t.model_limits_enabled),
            allow_ips: t.allow_ips.clone().unwrap_or_default(),
            cross_group_retry: nac_core::types::boolserde::b(t.cross_group_retry),
            auto_groups: t.auto_groups.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ChannelView {
    pub id: i64,
    pub r#type: i32,
    pub type_name: String,
    pub name: String,
    /// 掩码后的 Key。管理端编辑时不回传明文，留空表示「不修改」。
    pub key_masked: String,
    pub key_count: usize,
    pub status: i32,
    pub weight: i64,
    pub priority: i64,
    pub base_url: String,
    pub models: String,
    pub group: String,
    pub model_mapping: String,
    pub tag: String,
    pub balance: f64,
    pub used_quota: i64,
    pub response_time: i64,
    pub test_time: i64,
    pub auto_ban: i32,
    pub remark: String,
}

impl ChannelView {
    pub fn from_channel(c: &Channel) -> Self {
        Self {
            id: c.id,
            r#type: c.r#type,
            type_name: nac_core::constant::channel_type::name(c.r#type).to_string(),
            name: c.name.clone(),
            key_masked: nac_core::types::mask_secret(c.key_at(0).unwrap_or("")),
            key_count: c.key_count(),
            status: c.status,
            weight: c.weight,
            priority: c.priority,
            base_url: c.base_url.clone().unwrap_or_default(),
            models: c.models.clone(),
            group: c.group.clone(),
            model_mapping: c.model_mapping.clone(),
            tag: c.tag.clone().unwrap_or_default(),
            balance: c.balance,
            used_quota: c.used_quota,
            response_time: c.response_time,
            test_time: c.test_time,
            auto_ban: c.auto_ban,
            remark: c.remark.clone().unwrap_or_default(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct LogView {
    pub id: i64,
    pub user_id: i64,
    pub created_at: i64,
    pub r#type: i32,
    pub content: String,
    pub username: String,
    pub token_name: String,
    pub model_name: String,
    pub quota: i64,
    pub prompt_tokens: i32,
    pub completion_tokens: i32,
    pub use_time: f64,
    pub is_stream: bool,
    pub channel_id: i64,
    pub channel_name: String,
    pub token_id: i64,
    pub group: String,
    pub ip: String,
    pub request_id: String,
    pub other: String,
}

impl LogView {
    pub fn from_log(l: &Log) -> Self {
        Self {
            id: l.id,
            user_id: l.user_id,
            created_at: l.created_at,
            r#type: l.r#type,
            content: l.content.clone(),
            username: l.username.clone(),
            token_name: l.token_name.clone(),
            model_name: l.model_name.clone(),
            quota: l.quota,
            prompt_tokens: l.prompt_tokens,
            completion_tokens: l.completion_tokens,
            use_time: l.use_time,
            is_stream: nac_core::types::boolserde::b(l.is_stream),
            channel_id: l.channel_id,
            channel_name: l.channel_name.clone(),
            token_id: l.token_id,
            group: l.group.clone(),
            ip: l.ip.clone(),
            request_id: l.request_id.clone(),
            other: l.other.clone(),
        }
    }
}
