//! 请求提取器：会话鉴权、中继令牌鉴权、管理员守卫。

use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use nac_auth::jwt::TokenKind;
use nac_core::error::{AppError, ErrorCode};

use crate::respond::ApiError;
use crate::state::{AppState, AuthUser};

/// 从 `Authorization: Bearer` 或 `session` Cookie 取原始凭证。
///
/// **Authorization 必须先过形状检查**：某些网关（如本应用的托管预览）
/// 会把该头整体覆写成它自己的会话令牌——表现为「登录成功但所有鉴权
/// 接口一律『无效的凭证』」。只认我们签发的形状（JWT 以 `eyJ` 开头、
/// API 令牌以 `sk-` 开头），对不上的值回退 Cookie；两者皆缺时把原值
/// 交出去，让后续校验给出明确错误而不是「凭证缺失」。
fn raw_credential(parts: &Parts) -> Option<(String, &'static str)> {
    let mut bearer: Option<String> = None;
    if let Some(v) = parts.headers.get(http::header::AUTHORIZATION) {
        if let Ok(s) = v.to_str() {
            if let Some(t) = s.strip_prefix("Bearer ") {
                let t = t.trim();
                if !t.is_empty() {
                    bearer = Some(t.to_string());
                }
            }
        }
    }
    if let Some(t) = &bearer {
        if t.starts_with("sk-") || t.starts_with("eyJ") {
            return Some((t.clone(), "bearer"));
        }
    }
    // Cookie: session=xxx
    if let Some(v) = parts.headers.get(http::header::COOKIE) {
        if let Ok(s) = v.to_str() {
            for kv in s.split(';') {
                if let Some(rest) = kv.trim().strip_prefix("session=") {
                    if !rest.is_empty() {
                        return Some((rest.to_string(), "cookie"));
                    }
                }
            }
        }
    }
    bearer.map(|t| (t, "bearer"))
}

impl FromRequestParts<Arc<AppState>> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let (cred, _via) = raw_credential(parts)
            .ok_or_else(|| AppError::unauthorized("未登录或凭证缺失"))?;

        // sk- 开头视为 API 令牌（用户把完整 Key 当管理凭证用的情况）；
        // 其余按 JWT 解析。
        if cred.starts_with("sk-") {
            let (token, user) = state
                .relay
                .authenticate(&cred)
                .await
                .map_err(ApiError)?;
            return Ok(AuthUser {
                user: Arc::new(user),
                token: Some(Arc::new(token)),
                via: "token",
            });
        }

        let claims = state
            .jwt
            .verify(&cred)
            .map_err(ApiError)?;
        let kind = if claims.kind == TokenKind::Access.as_str() {
            "access"
        } else {
            "session"
        };
        let user = state
            .store
            .find_user_by_id(claims.sub)
            .await
            .map_err(ApiError)?
            .ok_or_else(|| AppError::unauthorized("用户不存在"))?;
        if !user.is_enabled() {
            return Err(ApiError(AppError::forbidden("账号已被封禁")));
        }
        // auth_version 不一致说明改过密码或已被强制下线
        if claims.ver != user.auth_version {
            return Err(ApiError(AppError::unauthorized(
                "登录状态已失效，请重新登录",
            )));
        }
        Ok(AuthUser { user: Arc::new(user), token: None, via: kind })
    }
}

/// 要求管理员角色。细粒度权限由 handler 内 `permissions.require()` 再校验。
pub struct AdminUser(pub AuthUser);

impl FromRequestParts<Arc<AppState>> for AdminUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let u = AuthUser::from_request_parts(parts, state).await?;
        if !u.is_admin() {
            return Err(ApiError(AppError::new(
                ErrorCode::Forbidden,
                "需要管理员权限",
            )));
        }
        Ok(AdminUser(u))
    }
}

/// 中继鉴权结果。
pub struct RelayAuth {
    pub token: nac_core::model::Token,
    pub user: nac_core::model::User,
}

impl FromRequestParts<Arc<AppState>> for RelayAuth {
    type Rejection = crate::respond::RelayError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        use crate::respond::RelayError;
        let (cred, _) = raw_credential(parts).ok_or_else(|| {
            RelayError(
                AppError::new(ErrorCode::InvalidApiKey, "缺少 API Key")
                    .with_status(http::StatusCode::UNAUTHORIZED),
            )
        })?;
        // 中继只接受 sk- 令牌；JWT 用于管理面
        if !cred.starts_with("sk-") {
            return Err(RelayError(
                AppError::new(ErrorCode::InvalidApiKey, "API Key 格式不正确")
                    .with_status(http::StatusCode::UNAUTHORIZED),
            ));
        }
        let (token, user) = state.relay.authenticate(&cred).await.map_err(RelayError)?;
        Ok(RelayAuth { token, user })
    }
}
