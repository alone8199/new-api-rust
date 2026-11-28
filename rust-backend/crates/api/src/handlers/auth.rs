//! 认证相关 handler：登录、注册、登出、刷新、自助信息、改密。
//!
//! ## 会话协议（与原版前端契约一致）
//!
//! 登录成功后返回 **AuthBundle**：
//!
//! ```json
//! { "access_token": "...", "token_type": "Bearer", "access_expires_at": 1700000000,
//!   "user": {...}, "session": { "sid": "...", "current": true, ... } }
//! ```
//!
//! 前端把它存进内存（不落 localStorage，避免 XSS 直接拿到 token），
//! access token 过期前 60 秒调 `POST /api/user/auth/refresh` 换新的。
//! refresh 凭证走 HttpOnly Cookie，JS 读不到。
//!
//! 字段名不能改：前端 `isAuthBundle()` 是逐字段 `typeof` 校验的，
//! 少一个 `login_method` 或把它写成 camelCase，整个登录态都会被判为无效。

use std::sync::Arc;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use nac_auth::{
    hash_refresh_token, jwt::TokenKind, new_refresh_token, new_sid, password,
    ACCESS_TOKEN_TTL_SECS, REFRESH_TTL_REMEMBER_SECS, REFRESH_TTL_SESSION_SECS,
};
use nac_core::error::{AppError, ErrorCode};
use nac_core::model::{User, UserSession};
use nac_core::types::{generate_aff_code, now_ts};
use serde::Deserialize;
use serde_json::json;

use crate::respond::{ok, ApiError, ApiResult};
use crate::state::{AppState, AuthUser};
use crate::views::UserView;

/// refresh 凭证的 Cookie 名。`Path=/api` 让它不会被静态资源请求带上。
const REFRESH_COOKIE: &str = "nac_refresh";
/// 旧版会话 Cookie（直接存 JWT）。保留是为了让已登录的浏览器不被打断，
/// 以及 `/api/user/logout` 能顺手清掉它。
const LEGACY_SESSION_COOKIE: &str = "session";

#[derive(Debug, Deserialize)]
pub struct LoginReq {
    pub username: String,
    pub password: String,
    /// 为 true 时 refresh 凭证有效期 30 天，否则 1 天。
    #[serde(default)]
    pub remember: bool,
}

/// `POST /api/user/login`
pub async fn login(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<LoginReq>,
) -> ApiResult<Response> {
    let username = req.username.trim();
    if username.is_empty() || req.password.is_empty() {
        return Err(ApiError(AppError::validation("用户名和密码不能为空")));
    }

    // 登录失败限流：同一用户名 5 分钟内最多 10 次失败
    let lock_key = nac_storage::keys::rate_limit("login", username);
    let attempts = state
        .store
        .cache()
        .get(&lock_key)
        .await
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    if attempts >= 10 {
        return Err(ApiError(
            AppError::new(ErrorCode::TooManyRequests, "登录尝试过于频繁，请 5 分钟后再试")
                .with_retry_after(300),
        ));
    }

    let user = state
        .store
        .find_user_by_username(username)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| {
            // 不区分「用户不存在」与「密码错误」，避免账号枚举
            AppError::new(ErrorCode::InvalidApiKey, "用户名或密码错误")
        })?;

    if !password::verify_password(&user.password, &req.password) {
        let _ = state
            .store
            .cache()
            .incr_by(&lock_key, 1, std::time::Duration::from_secs(300))
            .await;
        return Err(ApiError(AppError::new(
            ErrorCode::InvalidApiKey,
            "用户名或密码错误",
        )));
    }
    if !user.is_enabled() {
        return Err(ApiError(AppError::forbidden("账号已被封禁，请联系管理员")));
    }
    let _ = state.store.cache().del(&lock_key).await;

    // 存量 bcrypt 哈希就地升级为 argon2id（登录时知晓明文，是唯一时机）
    if password::needs_rehash(&user.password) {
        if let Ok(new_hash) = password::hash_password(&req.password) {
            let _ = state.store.update_user_password(user.id, &new_hash).await;
        }
    }

    state.store.touch_user_login(user.id, &client_ip(&headers)).await;

    let ttl = if req.remember {
        REFRESH_TTL_REMEMBER_SECS
    } else {
        REFRESH_TTL_SESSION_SECS
    };
    establish_session(&state, &headers, &user, ttl, "password").await
}

/// `POST /api/user/auth/refresh`
///
/// 用 HttpOnly Cookie 里的 refresh 凭证换一个新的 access token。
///
/// 只滑动有效期、**不轮换凭证值**：轮换要处理「两个标签页同时刷新」的竞态
/// （前端为此定义了 `AUTH_REFRESH_RACE`），而凭证本身是 256 位随机数 +
/// HttpOnly + `Path=/api`，泄露面已经很小，撤销有 `revoked` 兜底。
pub async fn refresh(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let Some(raw) = cookie_value(&headers, REFRESH_COOKIE) else {
        return Err(ApiError(AppError::new(
            ErrorCode::Unauthorized,
            "缺少刷新凭证",
        )));
    };
    let hash = hash_refresh_token(&raw);
    let Some(session) = state.store.find_session_by_hash(&hash).await.map_err(ApiError)? else {
        return Err(ApiError(AppError::new(
            ErrorCode::Unauthorized,
            "刷新凭证无效",
        )));
    };
    let now = now_ts();
    if !session.is_valid(now) {
        return Err(ApiError(AppError::new(
            ErrorCode::Unauthorized,
            "会话已过期",
        )));
    }

    // 前端带上它当前认为的 sid；不一致说明另一个标签页换了账号。
    // 若直接发新 bundle，用户会看到「页面还停在旧账号的数据上」。
    if let Some(expected) = header_str(&headers, "x-auth-session") {
        if !expected.is_empty() && expected != session.sid {
            return Err(ApiError(
                AppError::new(ErrorCode::Conflict, "会话已变更").with_code("AUTH_SESSION_MISMATCH"),
            ));
        }
    }

    let user = state
        .store
        .find_user_by_id(session.user_id)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| AppError::new(ErrorCode::Unauthorized, "用户不存在"))?;
    if !user.is_enabled() {
        let _ = state.store.revoke_session(&session.sid).await;
        return Err(ApiError(AppError::new(
            ErrorCode::Unauthorized,
            "账号已被封禁",
        )));
    }

    let ttl = session.expires_at - now;
    let _ = state.store.touch_session(&session.sid).await;

    let bundle = auth_bundle(&state, &user, &session);
    // `Authorization` 头可能被网关剥掉（见 access_cookie），把新的
    // access token 同步写进 Cookie，让后续请求始终有兜底通道。
    let access_ttl = bundle["access_expires_at"].as_i64().unwrap_or(now) - now;
    let access = bundle["access_token"].as_str().unwrap_or_default().to_string();
    let flags = cookie_flags(&headers);
    let mut resp = ok(bundle);
    set_cookies(
        &mut resp,
        &[
            refresh_cookie(&raw, ttl.max(60), flags),
            access_cookie(&access, access_ttl.max(60), flags),
        ],
    );
    Ok(resp)
}

#[derive(Debug, Deserialize)]
pub struct RegisterReq {
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub verification_code: String,
    #[serde(default)]
    pub aff_code: String,
}

/// `POST /api/user/register`
pub async fn register(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<RegisterReq>,
) -> ApiResult<Response> {
    let username = req.username.trim();
    if username.len() < 3 || username.len() > 32 {
        return Err(ApiError(AppError::validation("用户名长度需在 3-32 之间")));
    }
    if !username
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '.')
    {
        return Err(ApiError(AppError::validation(
            "用户名只能包含字母、数字、下划线、短横线与点",
        )));
    }
    password::validate_strength(&req.password).map_err(|m| ApiError(AppError::validation(m)))?;

    let register_enabled = state
        .store
        .get_option_bool("register_enabled", true)
        .await;
    if !register_enabled {
        return Err(ApiError(AppError::forbidden("当前未开放注册")));
    }

    // 邮箱验证码开关：开启时校验验证码（阶段 3 与 SMTP 打通后接入真实发送）
    let email_verify = state
        .store
        .get_option_bool("email_verification_enabled", false)
        .await;
    if email_verify && req.verification_code.trim().is_empty() {
        return Err(ApiError(AppError::validation("请输入邮箱验证码")));
    }

    let inviter = if req.aff_code.trim().is_empty() {
        None
    } else {
        state
            .store
            .find_user_by_aff_code(req.aff_code.trim())
            .await
            .map_err(ApiError)?
    };
    if !req.aff_code.trim().is_empty() && inviter.is_none() {
        return Err(ApiError(AppError::validation("邀请码无效")));
    }

    let quota = state.store.get_option_i64("quota_for_new_user", 0).await;
    let default_group = state
        .store
        .get_option("default_group")
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| "default".into());

    let user = User {
        username: username.to_string(),
        password: password::hash_password(&req.password).map_err(ApiError)?,
        display_name: username.to_string(),
        role: nac_core::constant::role::COMMON,
        status: nac_core::constant::status::ENABLED,
        email: req.email.trim().to_string(),
        quota,
        group: default_group,
        aff_code: generate_aff_code(),
        inviter_id: inviter.as_ref().map(|u| u.id).unwrap_or(0),
        created_at: now_ts(),
        ..Default::default()
    };
    let id = state
        .store
        .create_user(&user)
        .await
        .map_err(ApiError)?;

    // 邀请返利：按设置比例给邀请人加额度
    if let Some(inv) = inviter {
        let ratio = state
            .store
            .get_option_f64("aff_reward_ratio", 0.0)
            .await;
        let reward = (quota as f64 * ratio) as i64;
        if reward > 0 {
            let _ = state.store.reward_inviter(inv.id, reward).await;
        }
    }

    let created = state
        .store
        .find_user_by_id(id)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| ApiError(AppError::internal("注册后读取用户失败")))?;
    // 注册即登录：新用户不该再被扔回登录页输一遍刚设的密码。
    establish_session(
        &state,
        &headers,
        &created,
        REFRESH_TTL_SESSION_SECS,
        "password",
    )
    .await
}

/// `POST /api/user/logout`
///
/// 撤销**当前**会话并清 Cookie。access token 是自包含的，光清 Cookie 不够 ——
/// 会话被标记 `revoked` 后，带着旧 refresh 凭证也换不出新 token 了。
/// 「退出所有设备」是另一个接口（`revoke_all_sessions`）。
pub async fn logout(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Some(raw) = cookie_value(&headers, REFRESH_COOKIE) {
        let hash = hash_refresh_token(&raw);
        if let Ok(Some(session)) = state.store.find_session_by_hash(&hash).await {
            let _ = state.store.revoke_session(&session.sid).await;
        }
    }
    let mut resp = ok(json!({}));
    let flags = cookie_flags(&headers);
    set_cookies(
        &mut resp,
        &[clear_refresh_cookie(), clear_legacy_cookie_with(flags)],
    );
    resp
}

/// `GET /api/user/self`
pub async fn self_info(auth: AuthUser) -> Response {
    ok(UserView::from_user(&auth.user))
}

#[derive(Debug, Deserialize)]
pub struct UpdateSelfReq {
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub setting: Option<serde_json::Value>,
}

/// `PUT /api/user/self`
pub async fn update_self(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(req): Json<UpdateSelfReq>,
) -> ApiResult<Response> {
    let mut u = (*auth.user).clone();
    if let Some(d) = req.display_name {
        let d = d.trim().to_string();
        if d.chars().count() > 64 {
            return Err(ApiError(AppError::validation("昵称过长")));
        }
        u.display_name = d;
    }
    if let Some(e) = req.email {
        let e = e.trim().to_string();
        if !e.is_empty() && !e.contains('@') {
            return Err(ApiError(AppError::validation("邮箱格式不正确")));
        }
        if !e.is_empty() {
            if let Some(existing) = state.store.find_user_by_email(&e).await.map_err(ApiError)? {
                if existing.id != u.id {
                    return Err(ApiError(AppError::conflict("邮箱已被占用")));
                }
            }
        }
        u.email = e;
    }
    if let Some(s) = req.setting {
        u.setting = s.to_string();
    }
    state.store.update_user(&u).await.map_err(ApiError)?;
    Ok(ok(UserView::from_user(&u)))
}

#[derive(Debug, Deserialize)]
pub struct ChangePasswordReq {
    pub old_password: String,
    pub new_password: String,
}

/// `PUT /api/user/password`
pub async fn change_password(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    auth: AuthUser,
    Json(req): Json<ChangePasswordReq>,
) -> ApiResult<Response> {
    if !auth.user.password.is_empty()
        && !password::verify_password(&auth.user.password, &req.old_password)
    {
        return Err(ApiError(AppError::new(
            ErrorCode::InvalidApiKey,
            "原密码不正确",
        )));
    }
    password::validate_strength(&req.new_password)
        .map_err(|m| ApiError(AppError::validation(m)))?;
    let hash = password::hash_password(&req.new_password).map_err(ApiError)?;
    // 改密后 auth_version 自增，所有旧会话立即失效
    state
        .store
        .update_user_password(auth.user.id, &hash)
        .await
        .map_err(ApiError)?;
    let fresh = state
        .store
        .find_user_by_id(auth.user.id)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| ApiError(AppError::not_found("用户不存在")))?;

    // 改密会自增 auth_version 让所有旧 token 失效，当前设备也不例外。
    // 所以这里立刻建一个新会话，否则用户改完密码就被踢回登录页。
    let _ = state.store.revoke_all_sessions(fresh.id).await;
    establish_session(
        &state,
        &headers,
        &fresh,
        REFRESH_TTL_REMEMBER_SECS,
        "password",
    )
    .await
}

/// 签发系统访问令牌（用于脚本/CI 调管理 API）。
pub async fn issue_access_token(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(req): Json<serde_json::Value>,
) -> ApiResult<Response> {
    let days = req
        .get("expires_in_days")
        .and_then(|v| v.as_i64())
        .unwrap_or(90)
        .clamp(1, 3650);
    let jwt = state.jwt.issue_with_ttl(
        auth.user.id,
        auth.user.role,
        auth.user.auth_version,
        TokenKind::Access,
        days * 86_400,
    );
    Ok(ok(json!({ "token": jwt, "expires_in_days": days })))
}

// ---------------------------------------------------------------- 会话工具

/// 建立会话并返回带 Cookie 的 AuthBundle 响应。
///
/// 登录、注册、改密、OAuth 回调都走这里 —— 四条路径的会话语义必须一致，
/// 否则会出现「注册后能进后台但 15 分钟就掉线」这类只在某条路径上复现的问题。
async fn establish_session(
    state: &AppState,
    headers: &HeaderMap,
    user: &User,
    ttl: i64,
    method: &str,
) -> ApiResult<Response> {
    let now = now_ts();
    let sid = new_sid();
    let (refresh_token, refresh_hash) = new_refresh_token();
    let session = UserSession {
        id: 0,
        sid,
        user_id: user.id,
        token_hash: refresh_hash,
        login_method: method.into(),
        ip: client_ip(headers),
        user_agent: user_agent(headers),
        created_at: now,
        last_active_at: now,
        expires_at: now + ttl,
        revoked: 0,
    };
    state.store.create_session(&session).await.map_err(ApiError)?;

    let bundle = auth_bundle(state, user, &session);
    let access_ttl = bundle["access_expires_at"].as_i64().unwrap_or(now) - now;
    let access = bundle["access_token"].as_str().unwrap_or_default().to_string();
    let flags = cookie_flags(headers);
    let mut resp = ok(bundle);
    set_cookies(
        &mut resp,
        &[
            refresh_cookie(&refresh_token, ttl, flags),
            // HTTPS（含反代）下同时下发 access token 的 Cookie 兜底，
            // 详见 access_cookie 注释。
            access_cookie(&access, access_ttl.max(60), flags),
        ],
    );
    Ok(resp)
}

/// 组装前端要求的 AuthBundle。
///
/// access token 的有效期取「15 分钟」与「会话剩余寿命」的较小值：
/// 会话 3 分钟后到期时，签一个 15 分钟的 token 会让它在会话已失效后仍可用。
fn auth_bundle(state: &AppState, user: &User, s: &UserSession) -> serde_json::Value {
    let now = now_ts();
    let access_ttl = ACCESS_TOKEN_TTL_SECS.min((s.expires_at - now).max(60));
    let access = state.jwt.issue_session(
        user.id,
        user.role,
        user.auth_version,
        &s.sid,
        access_ttl,
    );
    json!({
        "access_token": access,
        "token_type": "Bearer",
        "access_expires_at": now + access_ttl,
        "user": UserView::from_user(user),
        "session": {
            "sid": s.sid,
            "current": true,
            "login_method": s.login_method,
            "ip": s.ip,
            "user_agent": s.user_agent,
            "created_at": s.created_at,
            "last_active_at": s.last_active_at,
            "expires_at": s.expires_at,
        }
    })
}

/// Cookie 的 SameSite/Secure 策略按**实际入口协议**决定。
///
/// HTTPS（含经反代的 `X-Forwarded-Proto`）必须用 `None + Secure`：
/// 嵌入式预览面板（iframe）里的页面属于第三方上下文，`Lax` Cookie
/// 会被浏览器拦截，凭证永远存不下来，表现为登录后无限刷新循环。
/// 纯 HTTP 开发环境只能 `Lax`——浏览器拒收不带 `Secure` 的 `None`。
fn cookie_flags(headers: &HeaderMap) -> &'static str {
    let https = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|v| v.trim().eq_ignore_ascii_case("https"))
        .unwrap_or(false);
    if https {
        "; SameSite=None; Secure"
    } else {
        "; SameSite=Lax"
    }
}

fn refresh_cookie(token: &str, ttl: i64, flags: &str) -> String {
    // `Path=/api` 而不是 `/`：静态资源与页面请求不会带上它，泄露面更小。
    format!("{REFRESH_COOKIE}={token}; Path=/api; Max-Age={ttl}; HttpOnly{flags}")
}

/// access token 的 Cookie 兜底。
///
/// 某些网关/代理会剥掉 `Authorization` 头（对外隐藏上游凭证），
/// 表现为「登录成功但所有需要鉴权的接口一律 401」。提取器
/// `raw_credential` 同时认 `session` Cookie，登录/刷新时把
/// access token 同步写进 Cookie 即可绕开该限制。Max-Age 与
/// token 生命周期一致：token 过期即 cookie 消失，由 refresh 续期。
fn access_cookie(token: &str, ttl: i64, flags: &str) -> String {
    format!("{LEGACY_SESSION_COOKIE}={token}; Path=/; Max-Age={ttl}; HttpOnly{flags}")
}

/// 清除 `session` Cookie 时 SameSite 必须与写入时一致吗？不需要——
/// 浏览器按 `name + Path` 匹配删除；但写入端在 HTTPS 下是 `None + Secure`，
/// 清除串同样带上以防个别实现按属性匹配。
fn clear_legacy_cookie_with(flags: &str) -> String {
    format!("{LEGACY_SESSION_COOKIE}=; Path=/; Max-Age=0; HttpOnly{flags}")
}

fn clear_legacy_cookie() -> String {
    clear_legacy_cookie_with("; SameSite=Lax")
}

fn clear_refresh_cookie() -> String {
    format!("{REFRESH_COOKIE}=; Path=/api; Max-Age=0; HttpOnly; SameSite=Lax")
}

/// 一次写入多个 `Set-Cookie`。
///
/// 不能用 `insert` —— 它按名字去重，而多个 Cookie 的名字都是 `set-cookie`，
/// 后面的会把前面的顶掉，表现是「清了旧的但新的没设上」。
fn set_cookies(resp: &mut Response, cookies: &[String]) {
    for c in cookies {
        if let Ok(v) = http::HeaderValue::from_str(c) {
            resp.headers_mut().append(http::header::SET_COOKIE, v);
        }
    }
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(http::header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let part = part.trim();
        if let Some(rest) = part.strip_prefix(name) {
            if let Some(v) = rest.strip_prefix('=') {
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

fn header_str(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get(name)?.to_str().ok().map(|s| s.to_string())
}

/// 取客户端 IP。只信任 `X-Forwarded-For` 的第一段 —— 部署在反向代理后面时
/// 这是唯一能拿到真实来源的途径；直接暴露公网时应由代理负责覆盖该头。
fn client_ip(headers: &HeaderMap) -> String {
    if let Some(xff) = header_str(headers, "x-forwarded-for") {
        if let Some(first) = xff.split(',').next() {
            let ip = first.trim();
            if !ip.is_empty() {
                return ip.chars().take(64).collect();
            }
        }
    }
    header_str(headers, "x-real-ip")
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(64).collect())
        .unwrap_or_else(|| "127.0.0.1".into())
}

fn user_agent(headers: &HeaderMap) -> String {
    header_str(headers, "user-agent")
        .unwrap_or_default()
        .chars()
        .take(512)
        .collect()
}

/// 供路由使用的重定向响应（OAuth 回调等场景占位）。
pub fn redirect(location: &str) -> Response {
    (
        StatusCode::FOUND,
        [(http::header::LOCATION, location)],
    )
        .into_response()
}
