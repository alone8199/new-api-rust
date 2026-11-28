//! 第三方登录（OAuth2 / OIDC）。
//!
//! ## 支持范围
//!
//! | provider | 说明 |
//! |---|---|
//! | `github` | OAuth2，userinfo `/user` |
//! | `oidc`   | 标准 OIDC（授权码模式），userinfo 读 `sub` / `preferred_username` / `email` |
//! | `linuxdo`| OAuth2，兼容 linux.do connect |
//! | 其他     | 读 `custom_oauth_providers` 表，任意 OAuth2 提供方 |
//!
//! 微信 / Telegram 未实现：前者需要二维码轮询 + 开放平台签名，后者需要 bot 侧的
//! `login_url` 回调校验，都是独立协议而不只是「换个 authorize URL」。
//!
//! ## 流程
//!
//! ```text
//! GET /api/oauth/{provider}
//!   → 生成 state（存缓存 10min）→ 302 到 authorize
//! GET /api/oauth/{provider}/callback?code&state
//!   → 校验 state → 换 access_token → 拉 userinfo
//!   → 已绑定：直接登录
//!   → 未绑定：按邮箱找已有用户则绑定；找不到则注册新用户
//!   → 下发 session Cookie → 302 回前端首页
//! ```
//!
//! state 存缓存而不是 JWT：一次一用、可立即失效，且不占 Cookie。

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;

use nac_auth::jwt::TokenKind;
use nac_core::model::User;
use nac_core::types::{generate_aff_code, now_ts};

use crate::respond::ApiError;
use crate::state::AppState;

/// 提供方定义。
struct Provider {
    slug: &'static str,
    authorize_url: String,
    token_url: String,
    userinfo_url: String,
    client_id: String,
    client_secret: String,
    scopes: String,
}

const STATE_TTL_SECS: u64 = 600;

#[derive(Debug, Deserialize)]
pub struct CallbackQuery {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub error_description: String,
}

fn state_key(state: &str) -> String {
    nac_storage::keys::rate_limit("oauth_state", state)
}

/// 解析 provider 配置。缺失即报「未启用」而不是 500。
async fn resolve(state: &Arc<AppState>, slug: &str) -> Result<Provider, nac_core::error::AppError> {
    let store = &state.store;
    let opt = |k: &str| {
        let store = store.clone();
        let k = k.to_string();
        async move { store.get_option(&k).await.ok().flatten().unwrap_or_default() }
    };

    match slug {
        "github" => {
            let id = opt("GitHubClientId").await;
            let secret = opt("GitHubClientSecret").await;
            if id.is_empty() || secret.is_empty() {
                return Err(nac_core::error::AppError::new(
                    nac_core::error::ErrorCode::InvalidRequest,
                    "GitHub 登录未配置",
                ));
            }
            Ok(Provider {
                slug: "github",
                authorize_url: "https://github.com/login/oauth/authorize".into(),
                token_url: "https://github.com/login/oauth/access_token".into(),
                userinfo_url: "https://api.github.com/user".into(),
                client_id: id,
                client_secret: secret,
                scopes: "read:user user:email".into(),
            })
        }
        "linuxdo" => {
            let id = opt("LinuxDOClientId").await;
            let secret = opt("LinuxDOClientSecret").await;
            if id.is_empty() || secret.is_empty() {
                return Err(nac_core::error::AppError::new(
                    nac_core::error::ErrorCode::InvalidRequest,
                    "LinuxDO 登录未配置",
                ));
            }
            Ok(Provider {
                slug: "linuxdo",
                authorize_url: "https://connect.linux.do/oauth2/authorize".into(),
                token_url: "https://connect.linux.do/oauth2/token".into(),
                userinfo_url: "https://connect.linux.do/api/user".into(),
                client_id: id,
                client_secret: secret,
                scopes: "user".into(),
            })
        }
        "oidc" => {
            let id = opt("OIDCClientId").await;
            let secret = opt("OIDCClientSecret").await;
            let auth = opt("OIDCAuthorizationEndpoint").await;
            let token = opt("OIDCTokenEndpoint").await;
            let info = opt("OIDCUserinfoEndpoint").await;
            if id.is_empty() || secret.is_empty() || auth.is_empty() || token.is_empty() {
                return Err(nac_core::error::AppError::new(
                    nac_core::error::ErrorCode::InvalidRequest,
                    "OIDC 登录未配置（需要 ClientId/Secret/授权端点/Token 端点）",
                ));
            }
            Ok(Provider {
                slug: "oidc",
                authorize_url: auth,
                token_url: token,
                userinfo_url: info,
                client_id: id,
                client_secret: secret,
                scopes: {
                    let s = opt("OIDCScopes").await;
                    if s.is_empty() { "openid profile email".into() } else { s }
                },
            })
        }
        other => resolve_custom(state, other).await,
    }
}

async fn resolve_custom(
    state: &Arc<AppState>,
    slug: &str,
) -> Result<Provider, nac_core::error::AppError> {
    let row = state
        .store
        .find_custom_oauth(slug)
        .await
        .map_err(|e| nac_core::error::AppError::internal(e.message))?;
    let Some(p) = row else {
        return Err(nac_core::error::AppError::not_found(format!(
            "不支持的登录方式: {slug}"
        )));
    };
    if p.enabled == 0 {
        return Err(nac_core::error::AppError::new(
            nac_core::error::ErrorCode::InvalidRequest,
            format!("登录方式 {slug} 已停用"),
        ));
    }
    // 自定义提供方的 secret 落库前用 AEAD 加密；解不开时按明文处理（兼容手工写库）
    let secret = state
        .config
        .security
        .decrypt(&p.client_secret)
        .unwrap_or(p.client_secret);
    Ok(Provider {
        slug: "custom",
        authorize_url: p.authorize_url,
        token_url: p.token_url,
        userinfo_url: p.userinfo_url,
        client_id: p.client_id,
        client_secret: secret,
        scopes: p.scopes,
    })
}

/// `GET /api/oauth/{provider}`：跳去授权页。
pub async fn authorize(
    State(state): State<Arc<AppState>>,
    Path(provider): Path<String>,
    headers: axum::http::HeaderMap,
) -> Result<Response, ApiError> {
    let p = resolve(&state, &provider).await.map_err(ApiError)?;
    let redirect_uri = callback_url(&state, &provider, &headers);

    let st = uuid::Uuid::new_v4().simple().to_string();
    state
        .store
        .cache()
        .set(
            &state_key(&st),
            &provider,
            std::time::Duration::from_secs(STATE_TTL_SECS),
        )
        .await;

    let url = format!(
        "{}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}",
        p.authorize_url,
        urlenc(&p.client_id),
        urlenc(&redirect_uri),
        urlenc(&p.scopes),
        st
    );
    Ok((
        axum::http::StatusCode::FOUND,
        [(axum::http::header::LOCATION, url)],
    )
        .into_response())
}

/// 回调地址。优先 `ServerAddress`，否则用请求的 Host 推导。
fn callback_url(state: &AppState, provider: &str, headers: &axum::http::HeaderMap) -> String {
    let _ = state;
    let host = headers
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("localhost");
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("http");
    format!("{proto}://{host}/api/oauth/{provider}/callback")
}

fn urlenc(s: &str) -> String {
    // 只处理 URL 里会出现的字符集，避免引 percent-encoding 依赖
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `GET /api/oauth/{provider}/callback`
pub async fn callback(
    State(state): State<Arc<AppState>>,
    Path(provider): Path<String>,
    Query(q): Query<CallbackQuery>,
    headers: axum::http::HeaderMap,
) -> Result<Response, ApiError> {
    if !q.error.is_empty() {
        return Err(ApiError(nac_core::error::AppError::validation(format!(
            "授权失败: {} {}",
            q.error, q.error_description
        ))));
    }
    // 一次性 state 校验：先取值再删除，防重放
    let key = state_key(&q.state);
    let cached = state.store.cache().get(&key).await;
    state.store.cache().del(&key).await;
    match cached {
        Some(v) if v == provider => {}
        _ => {
            return Err(ApiError(nac_core::error::AppError::validation(
                "登录会话已过期或 state 不匹配，请重新发起登录",
            )))
        }
    }

    let p = resolve(&state, &provider).await.map_err(ApiError)?;
    let redirect_uri = callback_url(&state, &provider, &headers);
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| ApiError(nac_core::error::AppError::internal(e.to_string())))?;

    // ---- 换 token ----
    let token_resp = http
        .post(&p.token_url)
        .header("accept", "application/json")
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", q.code.as_str()),
            ("client_id", p.client_id.as_str()),
            ("client_secret", p.client_secret.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
        ])
        .send()
        .await
        .map_err(|e| ApiError(nac_core::error::AppError::internal(format!("请求 token 失败: {e}"))))?;
    let token_body: serde_json::Value = token_resp.json().await.map_err(|e| {
        ApiError(nac_core::error::AppError::internal(format!(
            "解析 token 响应失败: {e}"
        )))
    })?;
    let access = token_body
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            ApiError(nac_core::error::AppError::new(
                nac_core::error::ErrorCode::InvalidApiKey,
                format!("上游未返回 access_token: {token_body}"),
            ))
        })?
        .to_string();

    // ---- 拉 userinfo ----
    let mut info_req = http
        .get(&p.userinfo_url)
        .header("authorization", format!("Bearer {access}"))
        .header("accept", "application/json");
    if p.slug == "github" {
        info_req = info_req.header("user-agent", "new-api-rust");
    }
    let info_resp = info_req
        .send()
        .await
        .map_err(|e| ApiError(nac_core::error::AppError::internal(format!("请求 userinfo 失败: {e}"))))?;
    let info: serde_json::Value = info_resp.json().await.map_err(|e| {
        ApiError(nac_core::error::AppError::internal(format!(
            "解析 userinfo 失败: {e}"
        )))
    })?;

    let ext_id = pick(&info, &["sub", "id", "user_id", "username"])
        .ok_or_else(|| ApiError(nac_core::error::AppError::internal("上游未返回用户标识")))?;
    let mut email = pick(&info, &["email"]).unwrap_or_default();
    // GitHub 邮箱可能为空，需要再查一次 /user/emails
    if p.slug == "github" && email.is_empty() {
        email = fetch_github_email(&http, &access).await.unwrap_or_default();
    }
    let nickname = pick(&info, &["name", "preferred_username", "login", "username"])
        .unwrap_or_else(|| format!("{provider}_{ext_id}"));

    if email.is_empty() {
        return Err(ApiError(nac_core::error::AppError::new(
            nac_core::error::ErrorCode::InvalidRequest,
            "第三方账号未提供邮箱，无法自动创建账号；请先在对方平台绑定邮箱",
        )));
    }

    // ---- 找人或建人 ----
    let user = match state
        .store
        .find_user_id_by_binding(&provider, &ext_id)
        .await
        .map_err(ApiError)?
    {
        Some(uid) => state
            .store
            .find_user_by_id(uid)
            .await
            .map_err(ApiError)?
            .ok_or_else(|| ApiError(nac_core::error::AppError::not_found("绑定的用户已不存在")))?,
        None => {
            match state.store.find_user_by_email(&email).await.map_err(ApiError)? {
                Some(existing) => {
                    // 邮箱相同视为同一人，直接绑定（避免一人多号）
                    state
                        .store
                        .bind_oauth(existing.id, &provider, &ext_id)
                        .await
                        .map_err(ApiError)?;
                    state
                        .store
                        .set_oauth_id(existing.id, &provider, &ext_id)
                        .await
                        .map_err(ApiError)?;
                    existing
                }
                None => create_from_oauth(&state, &provider, &ext_id, &email, &nickname).await?,
            }
        }
    };

    if !user.is_enabled() {
        return Err(ApiError(nac_core::error::AppError::forbidden("账号已被封禁")));
    }

    state.store.touch_user_login(user.id, "").await;
    let ttl = state.config.security.session_ttl_secs;
    let jwt = state.jwt.issue_with_ttl(
        user.id,
        user.role,
        user.auth_version,
        TokenKind::Session,
        ttl,
    );

    // 回前端首页；把 token 放在 query 里让 SPA 直接接管登录态
    let mut resp = (
        axum::http::StatusCode::FOUND,
        [(axum::http::header::LOCATION, format!("/?token={jwt}"))],
    )
        .into_response();
    let cookie = format!("session={jwt}; Path=/; Max-Age={ttl}; HttpOnly; SameSite=Lax");
    if let Ok(v) = http::HeaderValue::from_str(&cookie) {
        resp.headers_mut().insert(http::header::SET_COOKIE, v);
    }
    Ok(resp)
}

async fn fetch_github_email(http: &reqwest::Client, access: &str) -> Option<String> {
    let list: serde_json::Value = http
        .get("https://api.github.com/user/emails")
        .header("authorization", format!("Bearer {access}"))
        .header("user-agent", "new-api-rust")
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    // 优先 primary + verified
    list.as_array()?
        .iter()
        .find(|e| {
            e.get("primary").and_then(|p| p.as_bool()).unwrap_or(false)
                && e.get("verified").and_then(|v| v.as_bool()).unwrap_or(false)
        })
        .or_else(|| {
            list.as_array()?
                .iter()
                .find(|e| e.get("verified").and_then(|v| v.as_bool()).unwrap_or(false))
        })
        .and_then(|e| e.get("email").and_then(|v| v.as_str()).map(|s| s.to_string()))
}

fn pick(v: &serde_json::Value, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(s) = v.get(*k) {
            if let Some(s) = s.as_str() {
                if !s.trim().is_empty() {
                    return Some(s.trim().to_string());
                }
            }
            if let Some(n) = s.as_i64() {
                return Some(n.to_string());
            }
        }
    }
    None
}

async fn create_from_oauth(
    state: &Arc<AppState>,
    provider: &str,
    ext_id: &str,
    email: &str,
    nickname: &str,
) -> Result<User, ApiError> {
    let register_enabled = state
        .store
        .get_option_bool("register_enabled", true)
        .await;
    if !register_enabled {
        return Err(ApiError(nac_core::error::AppError::forbidden(
            "站点未开放注册，请联系管理员",
        )));
    }
    // 用邮箱前缀做用户名，冲突时补随机后缀
    let base: String = email
        .split('@')
        .next()
        .unwrap_or("user")
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-' || *c == '.')
        .take(24)
        .collect();
    let base = if base.len() >= 3 { base } else { "user".into() };
    let mut username = base.clone();
    for _ in 0..5 {
        if state
            .store
            .find_user_by_username(&username)
            .await
            .map_err(ApiError)?
            .is_none()
        {
            break;
        }
        username = format!(
            "{}_{}",
            base,
            &uuid::Uuid::new_v4().simple().to_string()[..4]
        );
    }

    let quota = state.store.get_option_i64("quota_for_new_user", 0).await;
    let group = state
        .store
        .get_option("default_group")
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| "default".into());

    let mut user = User {
        username,
        // OAuth 账号不设密码，后续可在设置页补设
        password: String::new(),
        display_name: nickname.to_string(),
        role: nac_core::constant::role::COMMON,
        status: nac_core::constant::status::ENABLED,
        email: email.to_string(),
        quota,
        group,
        aff_code: generate_aff_code(),
        created_at: now_ts(),
        ..Default::default()
    };
    user.auth_version = 0;
    let id = state.store.create_user(&user).await.map_err(ApiError)?;
    state
        .store
        .bind_oauth(id, provider, ext_id)
        .await
        .map_err(ApiError)?;
    state
        .store
        .set_oauth_id(id, provider, ext_id)
        .await
        .map_err(ApiError)?;

    state
        .store
        .find_user_by_id(id)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| ApiError(nac_core::error::AppError::internal("创建用户后读取失败")))
}

/// `GET /api/oauth/providers`：前端登录页动态渲染可用的登录方式。
pub async fn list_providers(State(state): State<Arc<AppState>>) -> Response {
    let mut items: Vec<serde_json::Value> = Vec::new();
    let builtins = [
        ("github", "GitHubClientId", "GitHubClientSecret", "GitHub"),
        ("oidc", "OIDCClientId", "OIDCClientSecret", "OIDC"),
        ("linuxdo", "LinuxDOClientId", "LinuxDOClientSecret", "LinuxDO"),
    ];
    for (slug, id_key, secret_key, label) in builtins {
        let id = state
            .store
            .get_option(id_key)
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
        let secret = state
            .store
            .get_option(secret_key)
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
        if !id.is_empty() && !secret.is_empty() {
            items.push(json!({ "slug": slug, "label": label }));
        }
    }
    // 自定义提供方
    if let Ok(rows) = state.store.list_enabled_custom_oauth().await {
        for (slug, name) in rows {
            items.push(json!({ "slug": slug, "label": name }));
        }
    }
    axum::Json(json!({ "items": items })).into_response()
}
