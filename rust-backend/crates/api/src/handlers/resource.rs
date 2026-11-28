//! 用户侧 handler：令牌、日志、钱包、模型与分组。

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::Json;
use nac_core::constant::token_status;
use nac_core::error::{AppError, ErrorCode};
use nac_core::model::Token;
use nac_core::types::{generate_redemption_key, now_ts, PageReq};
use serde::Deserialize;
use serde_json::json;

use crate::respond::{ok, ok_msg, ApiError, ApiResult};
use crate::state::{AppState, AuthUser};
use crate::views::{LogView, TokenView};

/// 通用分页 + 关键字查询参数。兼容原项目的 `p` 与新的 `page`。
#[derive(Debug, Deserialize, Default)]
pub struct ListQuery {
    pub p: Option<u32>,
    pub page: Option<u32>,
    pub page_size: Option<u32>,
    #[serde(default)]
    pub keyword: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub status: Option<i32>,
    #[serde(default)]
    pub r#type: Option<i32>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub start_ts: Option<i64>,
    #[serde(default)]
    pub end_ts: Option<i64>,
    #[serde(default)]
    pub channel_id: Option<i64>,
    #[serde(default)]
    pub token_id: Option<i64>,
    #[serde(default)]
    pub user_id: Option<i64>,
    #[serde(default)]
    pub request_id: Option<String>,
    /// 审计日志的动作过滤（如 `channel.update`）。复用 `ListQuery` 是因为
    /// 其余分页字段完全一致，单独造一个 Query 结构只会让路由层多一个类型。
    #[serde(default)]
    pub action: Option<String>,
}

impl ListQuery {
    pub fn page_req(&self) -> PageReq {
        PageReq::new(
            self.page.or(self.p).unwrap_or(1),
            self.page_size.unwrap_or(20),
        )
    }
    pub fn kw(&self) -> String {
        self.keyword.clone().unwrap_or_default()
    }
}

// ============================ 令牌 ============================

/// `GET /api/token/`
pub async fn list_tokens(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    let (rows, total) = state
        .store
        .list_tokens_by_user(auth.user.id, q.page_req(), &q.kw())
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({
        "items": rows.iter().map(|t| TokenView::from_token(t, false)).collect::<Vec<_>>(),
        "total": total,
    })))
}

#[derive(Debug, Deserialize)]
pub struct CreateTokenReq {
    pub name: String,
    #[serde(default)]
    pub remain_quota: i64,
    #[serde(default)]
    pub unlimited_quota: bool,
    /// -1 表示永不过期。
    #[serde(default = "default_expired")]
    pub expired_time: i64,
    #[serde(default)]
    pub model_limits: String,
    #[serde(default)]
    pub model_limits_enabled: bool,
    #[serde(default)]
    pub allow_ips: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub cross_group_retry: bool,
}

fn default_expired() -> i64 {
    -1
}

/// `POST /api/token/`
pub async fn create_token(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(req): Json<CreateTokenReq>,
) -> ApiResult<Response> {
    let name = req.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(ApiError(AppError::validation("令牌名称长度需在 1-64 之间")));
    }
    // 普通用户令牌额度不能超过自己余额（管理员与无限额度除外）
    if !req.unlimited_quota && req.remain_quota > auth.user.quota && !auth.is_admin() {
        return Err(ApiError(AppError::validation("令牌额度不能超过账户余额")));
    }
    let t = Token {
        user_id: auth.user.id,
        key: nac_core::types::generate_token_key(),
        status: token_status::ENABLED,
        name,
        created_time: now_ts(),
        expired_time: req.expired_time,
        remain_quota: req.remain_quota,
        unlimited_quota: nac_core::types::boolserde::i(req.unlimited_quota),
        model_limits_enabled: nac_core::types::boolserde::i(req.model_limits_enabled),
        model_limits: req.model_limits,
        allow_ips: if req.allow_ips.trim().is_empty() {
            None
        } else {
            Some(req.allow_ips)
        },
        group: req.group,
        cross_group_retry: nac_core::types::boolserde::i(req.cross_group_retry),
        ..Default::default()
    };
    let id = state.store.create_token(&t).await.map_err(ApiError)?;
    let created = state
        .store
        .find_token_by_id(id)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| ApiError(AppError::internal("创建后读取令牌失败")))?;
    // 明文只在此处返回一次
    Ok(ok_msg(TokenView::from_token(&created, true), "创建成功，请立即保存密钥"))
}

#[derive(Debug, Deserialize)]
pub struct UpdateTokenReq {
    pub id: i64,
    pub name: Option<String>,
    pub status: Option<i32>,
    pub expired_time: Option<i64>,
    pub remain_quota: Option<i64>,
    pub unlimited_quota: Option<bool>,
    pub model_limits: Option<String>,
    pub model_limits_enabled: Option<bool>,
    pub allow_ips: Option<String>,
    pub group: Option<String>,
    pub cross_group_retry: Option<bool>,
}

/// `PUT /api/token/`
pub async fn update_token(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(req): Json<UpdateTokenReq>,
) -> ApiResult<Response> {
    let mut t = state
        .store
        .find_token_by_id(req.id)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| ApiError(AppError::not_found("令牌不存在")))?;
    if t.user_id != auth.user.id && !auth.is_admin() {
        return Err(ApiError(AppError::forbidden("无权操作该令牌")));
    }
    if let Some(v) = req.name {
        t.name = v.trim().to_string();
    }
    if let Some(v) = req.status {
        t.status = v;
    }
    if let Some(v) = req.expired_time {
        t.expired_time = v;
    }
    if let Some(v) = req.remain_quota {
        t.remain_quota = v;
    }
    if let Some(v) = req.unlimited_quota {
        t.unlimited_quota = nac_core::types::boolserde::i(v);
    }
    if let Some(v) = req.model_limits {
        t.model_limits = v;
    }
    if let Some(v) = req.model_limits_enabled {
        t.model_limits_enabled = nac_core::types::boolserde::i(v);
    }
    if let Some(v) = req.allow_ips {
        t.allow_ips = if v.trim().is_empty() { None } else { Some(v) };
    }
    if let Some(v) = req.group {
        t.group = v;
    }
    if let Some(v) = req.cross_group_retry {
        t.cross_group_retry = nac_core::types::boolserde::i(v);
    }
    state.store.update_token(&t).await.map_err(ApiError)?;
    Ok(ok(TokenView::from_token(&t, false)))
}

/// `DELETE /api/token/{id}`
pub async fn delete_token(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let scope = if auth.is_admin() { None } else { Some(auth.user.id) };
    let n = state.store.delete_token(id, scope).await.map_err(ApiError)?;
    if n == 0 {
        return Err(ApiError(AppError::not_found("令牌不存在或无权操作")));
    }
    Ok(crate::respond::done("已删除"))
}

/// `POST /api/token/batch` —— 批量删除。
pub async fn batch_delete_tokens(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(req): Json<serde_json::Value>,
) -> ApiResult<Response> {
    let ids: Vec<i64> = req
        .get("ids")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default();
    if ids.is_empty() {
        return Err(ApiError(AppError::validation("ids 不能为空")));
    }
    let scope = if auth.is_admin() { None } else { Some(auth.user.id) };
    let n = state
        .store
        .batch_delete_tokens(&ids, scope)
        .await
        .map_err(ApiError)?;
    Ok(ok_msg(json!({ "deleted": n }), format!("已删除 {n} 个令牌")))
}

// ============================ 日志 ============================

fn build_log_filter(q: &ListQuery, user_scope: Option<i64>) -> nac_storage::LogFilter {
    nac_storage::LogFilter {
        start_ts: q.start_ts.unwrap_or(0),
        end_ts: q.end_ts.unwrap_or(0),
        user_id: user_scope.or(q.user_id),
        token_id: q.token_id,
        channel_id: q.channel_id,
        log_type: q.r#type,
        model: q.model.clone().unwrap_or_default(),
        keyword: q.kw(),
        request_id: q.request_id.clone().unwrap_or_default(),
    }
}

/// `GET /api/log/self`
pub async fn list_own_logs(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    let f = build_log_filter(&q, Some(auth.user.id));
    let (rows, total) = state
        .store
        .query_logs(q.page_req(), &f)
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({
        "items": rows.iter().map(LogView::from_log).collect::<Vec<_>>(),
        "total": total,
        "page": q.page_req().page,
        "page_size": q.page_req().page_size,
    })))
}

/// `GET /api/log/self/stat` —— 个人用量统计。
pub async fn own_log_stat(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    let f = build_log_filter(&q, Some(auth.user.id));
    let sum = state.store.log_summary(&f).await.map_err(ApiError)?;
    let by_model = state.store.log_by_model(&f).await.map_err(ApiError)?;
    Ok(ok(json!({
        "total_requests": sum.total,
        "total_quota": sum.quota,
        "prompt_tokens": sum.prompt_tokens,
        "completion_tokens": sum.completion_tokens,
        "avg_use_time": sum.avg_use_time,
        "by_model": by_model.iter().map(|(m, c, q)| json!({"model": m, "count": c, "quota": q})).collect::<Vec<_>>(),
    })))
}

/// `GET /api/log/` —— 管理员全站日志。
pub async fn list_all_logs(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    auth.permissions(&state)
        .require(nac_auth::Permission::LogRead)
        .map_err(ApiError)?;
    let f = build_log_filter(&q, None);
    let (rows, total) = state
        .store
        .query_logs(q.page_req(), &f)
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({
        "items": rows.iter().map(LogView::from_log).collect::<Vec<_>>(),
        "total": total,
        "page": q.page_req().page,
        "page_size": q.page_req().page_size,
    })))
}

/// `GET /api/log/{id}`
pub async fn log_detail(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let l = state
        .store
        .find_log_by_id(id)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| ApiError(AppError::not_found("日志不存在")))?;
    if l.user_id != auth.user.id && !auth.is_admin() {
        return Err(ApiError(AppError::forbidden("无权查看该日志")));
    }
    Ok(ok(LogView::from_log(&l)))
}

// ============================ 钱包 ============================

#[derive(Debug, Deserialize)]
pub struct RedeemReq {
    pub key: String,
}

/// `POST /api/user/topup` —— 兑换码核销。
pub async fn redeem(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(req): Json<RedeemReq>,
) -> ApiResult<Response> {
    let key = req.key.trim();
    if key.is_empty() {
        return Err(ApiError(AppError::validation("请输入兑换码")));
    }
    let quota = state
        .store
        .redeem(key, auth.user.id)
        .await
        .map_err(ApiError)?;
    let user = state
        .store
        .find_user_by_id(auth.user.id)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| ApiError(AppError::not_found("用户不存在")))?;
    state
        .store
        .audit(nac_core::model::AuditLog {
            actor_id: auth.user.id,
            actor_name: auth.user.username.clone(),
            action: "wallet.redeem".into(),
            target_type: "redemption".into(),
            target_id: key.to_string(),
            detail: json!({ "quota": quota }).to_string(),
            success: nac_core::types::boolserde::i(true),
            ..Default::default()
        })
        .await;
    Ok(ok_msg(
        json!({ "quota": quota, "balance": user.quota }),
        format!("兑换成功，到账 {quota} 额度"),
    ))
}

/// `GET /api/user/topup/records`
pub async fn topup_records(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    let (rows, total) = state
        .store
        .list_topups(q.page_req(), Some(auth.user.id), q.status)
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({ "items": rows, "total": total })))
}

/// `POST /api/user/topup/request` —— 创建充值订单（在线支付接入前的下单入口）。
pub async fn create_topup(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(req): Json<serde_json::Value>,
) -> ApiResult<Response> {
    let amount = req.get("amount").and_then(|v| v.as_f64()).unwrap_or(0.0);
    if amount <= 0.0 {
        return Err(ApiError(AppError::validation("充值金额必须大于 0")));
    }
    let provider = req
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("manual")
        .to_string();
    let trade_no = format!("NAC{}", generate_redemption_key().replace('-', ""));
    let quota = nac_core::types::usd_to_quota(amount, state.billing.quota_per_unit());
    let id = state
        .store
        .create_topup(&nac_core::model::TopUp {
            user_id: auth.user.id,
            amount: quota,
            money: amount,
            trade_no: trade_no.clone(),
            payment_method: provider,
            create_time: now_ts(),
            ..Default::default()
        })
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({
        "id": id,
        "trade_no": trade_no,
        "amount": quota,
        "money": amount,
        "status": nac_core::constant::topup_status::PENDING,
    })))
}

// ============================ 模型 / 分组 ============================

/// `GET /api/models` —— 公开的价格页数据。
pub async fn list_models(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    let models = state.store.list_models(&q.kw()).await.map_err(ApiError)?;
    let groups = state.store.list_groups().await.map_err(ApiError)?;
    let out: Vec<serde_json::Value> = models
        .iter()
        .map(|m| {
            let (prompt_usd, completion_usd) = state
                .billing
                .prices()
                .usd_per_million(&m.model_name)
                .unwrap_or((0.0, 0.0));
            json!({
                "model_name": m.model_name,
                "ratio": m.ratio,
                "completion_ratio": m.completion_ratio,
                "by_times": nac_core::types::boolserde::b(m.by_times),
                "price_per_time": m.price_per_time,
                "prompt_usd_per_million": prompt_usd,
                "completion_usd_per_million": completion_usd,
                "groups": m.groups,
                "description": m.description,
                "status": m.status,
            })
        })
        .collect();
    Ok(ok(json!({
        "items": out,
        "groups": groups,
        "quota_per_unit": state.billing.quota_per_unit(),
    })))
}

/// `GET /api/user/groups` —— 当前用户可用分组。
pub async fn available_groups(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> ApiResult<Response> {
    let all = state.store.list_groups().await.map_err(ApiError)?;
    let names: Vec<String> = all
        .iter()
        .filter(|g| {
            auth.is_admin() || g.models.trim().is_empty() || g.group_name == auth.user.group
        })
        .map(|g| g.group_name.clone())
        .collect();
    // 返回**裸数组**：前端 `getGroups()` 的返回类型就是 `ApiResponse<string[]>`，
    // 拿到对象会在 `.filter()` / `.map()` 上抛「不是函数」。当前分组由
    // `/api/user/self` 里的 `group` 字段提供，不需要在这里重复。
    Ok(ok(names))
}

/// `GET /api/status` —— 前端启动引导（是否已初始化、站点配置）。
///
/// 键名以原项目为准（`SystemName`/`Logo`/`Footer` 是大写开头），小写形式作为
/// 兜底：旧库或手工改过的库两种写法都可能存在，读错一个键就会让站点名变成默认值。
pub async fn site_status(State(state): State<Arc<AppState>>) -> ApiResult<Response> {
    let user_count = state.store.user_count().await.map_err(ApiError)?;

    async fn pick(state: &AppState, keys: &[&str], default: &str) -> String {
        for k in keys {
            if let Ok(Some(v)) = state.store.get_option(k).await {
                if !v.is_empty() {
                    return v;
                }
            }
        }
        default.to_string()
    }

    async fn flag(state: &AppState, keys: &[&str], default: bool) -> bool {
        for k in keys {
            if let Ok(Some(_)) = state.store.get_option(k).await {
                return state.store.get_option_bool(k, default).await;
            }
        }
        default
    }

    let site_name = pick(&state, &["SystemName", "site_name"], "New API").await;
    let logo = pick(&state, &["Logo", "logo"], "").await;
    let footer = pick(&state, &["Footer", "footer"], "").await;
    let notice = pick(&state, &["notice"], "").await;

    let register_enabled = flag(&state, &["register_enabled"], true).await;
    let email_verification_enabled = flag(&state, &["email_verification_enabled"], false).await;
    let password_login_enabled = flag(&state, &["password_login_enabled"], true).await;
    let topup_enabled = flag(&state, &["topup_enabled"], false).await;
    let redemption_enabled = flag(&state, &["redemption_enabled"], true).await;

    // 结构化公告：前端概览页按 type 渲染不同底色，需要逐条而不是一段文本。
    // 条数上限 20 与前端 `slice(0, 20)` 一致，避免推了却显示不出来的困惑。
    let announcements = crate::handlers::ops::load_announcements(&state).await;
    let announcement_count = announcements.len();
    let announcements_enabled = flag(
        &state,
        &["console_setting.announcements_enabled", "announcements_enabled"],
        true,
    )
    .await;

    Ok(ok(json!({
        "initialized": user_count > 0,
        "user_count": user_count,
        "site_name": site_name,
        "logo": logo,
        "footer": footer,
        "notice": notice,
        "register_enabled": register_enabled,
        "email_verification_enabled": email_verification_enabled,
        "password_login_enabled": password_login_enabled,
        "topup_enabled": topup_enabled,
        "redemption_enabled": redemption_enabled,
        "announcement_count": announcement_count,
        "announcements_enabled": announcements_enabled,
        "announcements": announcements.into_iter().take(20).collect::<Vec<_>>(),
        "version": env!("CARGO_PKG_VERSION"),
        "server_time": now_ts(),
        "quota_per_unit": state.billing.quota_per_unit(),
        "uptime_secs": now_ts() - state.started_at,
        "plugin_count": state.plugins.plugin_count(),
    })))
}

/// 错误码枚举，供前端 i18n 展示（避免把中文硬编码进界面）。
pub async fn error_codes() -> Response {
    let codes = [
        "invalid_request_error",
        "invalid_api_key",
        "insufficient_quota",
        "model_not_found",
        "rate_limit_exceeded",
        "token_expired",
        "token_quota_exhausted",
        "no_available_channel",
        "forbidden",
        "not_found",
        "conflict",
        "validation_failed",
    ];
    ok(json!({ "codes": codes }))
}

/// 供路由注册时统一 404 使用。
pub fn not_found() -> ApiError {
    ApiError(AppError::new(ErrorCode::NotFound, "接口不存在"))
}
