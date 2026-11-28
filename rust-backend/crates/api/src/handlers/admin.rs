//! 管理面 handler：渠道、用户、设置、看板、审计、兑换码、订单。

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use nac_auth::Permission;
use nac_core::constant::{channel_status, redemption_status};
use nac_core::error::{AppError, ErrorCode};
use nac_core::model::{Channel, Redemption};
use nac_core::types::{generate_redemption_key, now_ts, usd_to_quota};
use serde::Deserialize;
use serde_json::json;

use crate::handlers::resource::ListQuery;
use crate::respond::{ok, ok_msg, ApiError, ApiResult};
use crate::extract::AdminUser;
use crate::state::AppState;
use crate::views::{ChannelView, UserView};

// ============================ 渠道 ============================

/// `GET /api/channel/`
pub async fn list_channels(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::ChannelRead)
        .map_err(ApiError)?;
    let (rows, total) = state
        .store
        .list_channels(
            q.page_req(),
            &q.kw(),
            q.r#type,
            q.status,
            &q.group.clone().unwrap_or_default(),
        )
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({
        "items": rows.iter().map(ChannelView::from_channel).collect::<Vec<_>>(),
        "total": total,
        "page": q.page_req().page,
        "page_size": q.page_req().page_size,
    })))
}

#[derive(Debug, Deserialize)]
pub struct ChannelReq {
    #[serde(default)]
    pub id: Option<i64>,
    pub name: String,
    pub r#type: i32,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub models: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub model_mapping: String,
    #[serde(default)]
    pub weight: i64,
    #[serde(default)]
    pub priority: i64,
    #[serde(default)]
    pub status: Option<i32>,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub remark: String,
    #[serde(default)]
    pub auto_ban: Option<i32>,
    #[serde(default)]
    pub param_override: String,
    #[serde(default)]
    pub header_override: String,
}

/// `POST /api/channel/`
pub async fn create_channel(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(req): Json<ChannelReq>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::ChannelWrite)
        .map_err(ApiError)?;
    if req.name.trim().is_empty() {
        return Err(ApiError(AppError::validation("渠道名称不能为空")));
    }
    if req.key.trim().is_empty() {
        return Err(ApiError(AppError::validation("渠道密钥不能为空")));
    }
    if req.models.trim().is_empty() {
        return Err(ApiError(AppError::validation("请至少配置一个模型")));
    }
    let c = Channel {
        r#type: req.r#type,
        key: req.key.trim().to_string(),
        status: req.status.unwrap_or(channel_status::ENABLED),
        name: req.name.trim().to_string(),
        weight: req.weight,
        priority: req.priority,
        created_time: now_ts(),
        base_url: non_empty(req.base_url),
        models: normalize_csv(&req.models),
        group: if req.group.trim().is_empty() {
            "default".into()
        } else {
            normalize_csv(&req.group)
        },
        model_mapping: non_empty(req.model_mapping).unwrap_or_else(|| "{}".into()),
        auto_ban: req.auto_ban.unwrap_or(1),
        tag: non_empty(req.tag),
        remark: non_empty(req.remark),
        param_override: non_empty(req.param_override).unwrap_or_default(),
        header_override: non_empty(req.header_override).unwrap_or_default(),
        ..Default::default()
    };
    let id = state.store.create_channel(&c).await.map_err(ApiError)?;
    refresh_routing(&state).await;
    audit(&state, &admin, "channel.create", "channel", &id.to_string(), true, "").await;
    Ok(ok_msg(json!({ "id": id }), "渠道已创建"))
}

/// `PUT /api/channel/`
pub async fn update_channel(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(req): Json<ChannelReq>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::ChannelWrite)
        .map_err(ApiError)?;
    let id = req
        .id
        .ok_or_else(|| ApiError(AppError::validation("缺少渠道 id")))?;
    let mut c = state
        .store
        .find_channel_by_id(id)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| ApiError(AppError::not_found("渠道不存在")))?;
    c.name = req.name.trim().to_string();
    c.r#type = req.r#type;
    // 空 key 表示「不修改」，避免前端拿不到明文而把密钥清空
    if !req.key.trim().is_empty() {
        c.key = req.key.trim().to_string();
    }
    c.base_url = non_empty(req.base_url);
    c.models = normalize_csv(&req.models);
    c.group = normalize_csv(&req.group);
    c.model_mapping = non_empty(req.model_mapping).unwrap_or_else(|| "{}".into());
    c.weight = req.weight;
    c.priority = req.priority;
    if let Some(s) = req.status {
        c.status = s;
    }
    c.tag = non_empty(req.tag);
    c.remark = non_empty(req.remark);
    if let Some(a) = req.auto_ban {
        c.auto_ban = a;
    }
    c.param_override = non_empty(req.param_override).unwrap_or_default();
    c.header_override = non_empty(req.header_override).unwrap_or_default();
    state.store.update_channel(&c).await.map_err(ApiError)?;
    refresh_routing(&state).await;
    audit(&state, &admin, "channel.update", "channel", &id.to_string(), true, "").await;
    Ok(crate::respond::done("渠道已更新"))
}

/// `DELETE /api/channel/{id}`
pub async fn delete_channel(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::ChannelDelete)
        .map_err(ApiError)?;
    let c = state
        .store
        .find_channel_by_id(id)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| ApiError(AppError::not_found("渠道不存在")))?;
    state.store.delete_channel(id).await.map_err(ApiError)?;
    state.channels.remove(id);
    refresh_routing(&state).await;
    audit(
        &state,
        &admin,
        "channel.delete",
        "channel",
        &id.to_string(),
        true,
        &format!("删除渠道 {}", c.name),
    )
    .await;
    Ok(crate::respond::done("渠道已删除"))
}

#[derive(Debug, Deserialize)]
pub struct StatusReq {
    pub id: i64,
    pub status: i32,
}

/// `POST /api/channel/status`
pub async fn set_channel_status(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(req): Json<StatusReq>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::ChannelWrite)
        .map_err(ApiError)?;
    state
        .store
        .set_channel_status(req.id, req.status)
        .await
        .map_err(ApiError)?;
    state.selector.breaker().reset(req.id);
    refresh_routing(&state).await;
    audit(&state, &admin, "channel.status", "channel", &req.id.to_string(), true, "").await;
    Ok(crate::respond::done("状态已更新"))
}

/// `GET /api/channel/test/{id}` —— 连通性测试。
pub async fn test_channel(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::ChannelTest)
        .map_err(ApiError)?;
    let c = state
        .store
        .find_channel_by_id(id)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| ApiError(AppError::not_found("渠道不存在")))?;

    let model = c
        .test_model
        .clone()
        .filter(|s| !s.is_empty())
        .or_else(|| c.model_list().first().map(|s| s.to_string()))
        .ok_or_else(|| ApiError(AppError::validation("渠道未配置模型，无法测试")))?;

    let payload = json!({
        "model": model,
        "messages": [{ "role": "user", "content": "hi" }],
        "max_tokens": 1,
        "stream": false
    });
    let ctx = nac_channel::RelayContext {
        path: "/v1/chat/completions".into(),
        method: http::Method::POST,
        body: bytes::Bytes::from(payload.to_string()),
        headers: http::HeaderMap::new(),
        model: model.clone(),
        group: c.group_list().first().unwrap_or(&"default").to_string(),
        stream: false,
        request_id: format!("test-{}", now_ts()),
        client_ip: "127.0.0.1".into(),
        max_tokens: Some(1),
    };
    let started = std::time::Instant::now();
    let req = nac_channel::build_upstream_request(&c, &ctx, 0).map_err(ApiError)?;
    let result = state.relay.client.send(&req, false).await;
    let elapsed = started.elapsed().as_millis() as i64;

    match result {
        Ok(resp) => {
            let status = resp.status().as_u16();
            if (200..300).contains(&status) {
                state
                    .store
                    .update_channel_health(id, elapsed, None)
                    .await
                    .ok();
                state.selector.breaker().record_success(id);
                Ok(ok(json!({
                    "success": true,
                    "response_time_ms": elapsed,
                    "model": model,
                    "status": status,
                })))
            } else {
                let body = resp.text().await.unwrap_or_default();
                state.selector.breaker().record_failure(id);
                state
                    .selector
                    .breaker()
                    .record_error(id, &body.chars().take(200).collect::<String>());
                Ok(ok(json!({
                    "success": false,
                    "response_time_ms": elapsed,
                    "status": status,
                    "message": body.chars().take(400).collect::<String>(),
                })))
            }
        }
        Err(e) => {
            state.selector.breaker().record_failure(id);
            state.selector.breaker().record_error(id, &e.message);
            Ok(ok(json!({
                "success": false,
                "response_time_ms": elapsed,
                "message": e.message,
            })))
        }
    }
}

/// `GET /api/channel/health` —— 熔断状态总览。
pub async fn channel_health(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::ChannelRead)
        .map_err(ApiError)?;
    let health = state.selector.breaker().all_health();
    Ok(ok(json!({
        "open_count": state.selector.breaker().open_count(),
        "items": health,
    })))
}

/// 「创建渠道」表单里探测上游模型用的请求体。
///
/// 表单可能还没保存，所以配置以请求体为准；也允许只给 `channel_id`，
/// 此时从已保存的渠道里取地址与密钥（详情页的「刷新模型」按钮走这条）。
#[derive(Debug, Deserialize)]
pub struct FetchModelsReq {
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(rename = "type", default)]
    pub kind: Option<i32>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub channel_id: Option<i64>,
}

/// 把用户填的地址规整成可拼接的基址：去尾部斜杠，空则按官方站点兜底。
fn normalize_base(base: &str) -> String {
    base.trim().trim_end_matches('/').to_string()
}

/// 按渠道类型决定「列出模型」的端点与鉴权方式。
///
/// 只覆盖协议差异明显、且确实有独立模型清单接口的三类；其余（含所有
/// OpenAI 兼容中转）统一走 `/v1/models`。原版为 60 多种类型各自写了适配器，
/// 其中绝大多数只是 base_url 与鉴权头的差别，这里用同一套规则收拢。
fn models_probe(base: &str, kind: i32, key: &str) -> (String, Vec<(String, String)>) {
    use nac_core::constant::channel_type as ct;
    let base = normalize_base(base);
    match kind {
        ct::OLLAMA => (format!("{base}/api/tags"), Vec::new()),
        ct::GEMINI => (
            // Gemini 的 key 走查询串，且模型名带 `models/` 前缀
            format!("{base}/v1beta/models?key={key}"),
            Vec::new(),
        ),
        ct::ANTHROPIC => (
            format!("{base}/v1/models"),
            vec![
                ("x-api-key".into(), key.to_string()),
                ("anthropic-version".into(), "2023-06-01".into()),
            ],
        ),
        _ => {
            // base 已经带了版本段就不再重复拼 /v1
            let url = if base.ends_with("/v1") || base.ends_with("/v1beta") {
                format!("{base}/models")
            } else {
                format!("{base}/v1/models")
            };
            let mut headers = Vec::new();
            if !key.is_empty() {
                headers.push(("Authorization".into(), format!("Bearer {key}")));
            }
            (url, headers)
        }
    }
}

/// 从各家响应里抠出模型名：OpenAI 系是 `data[].id`，Gemini / Ollama 用 `name`。
fn parse_model_list(kind: i32, body: &serde_json::Value) -> Vec<String> {
    use nac_core::constant::channel_type as ct;
    let mut out = Vec::new();
    if kind == ct::OLLAMA {
        if let Some(items) = body.get("models").and_then(|v| v.as_array()) {
            out = items
                .iter()
                .filter_map(|m| m.get("name").and_then(|v| v.as_str()))
                .map(str::to_string)
                .collect();
        }
        return out;
    }
    let arr = body
        .get("data")
        .or_else(|| body.get("models"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for item in arr {
        let name = item
            .get("id")
            .or_else(|| item.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        // Gemini 返回 `models/gemini-1.5-pro`，前端按裸名匹配，去掉前缀
        out.push(name.strip_prefix("models/").unwrap_or(name).to_string());
    }
    out.sort();
    out.dedup();
    out
}

/// 真正发一次上游请求。返回 `(success, message, models)`。
async fn probe_models(
    base: &str,
    kind: i32,
    key: &str,
) -> (bool, String, Vec<String>) {
    if base.trim().is_empty() {
        return (false, "请先填写 API 地址".into(), Vec::new());
    }
    let (url, headers) = models_probe(base, kind, key);
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("new-api-rust/1")
        .build()
    {
        Ok(c) => c,
        Err(e) => return (false, format!("HTTP 客户端初始化失败: {e}"), Vec::new()),
    };
    let mut req = client.get(&url);
    for (k, v) in &headers {
        req = req.header(k.as_str(), v.as_str());
    }
    match req.send().await {
        Ok(resp) => {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                // 把上游原文带回前端：地址填错 / key 过期是最常见原因，
                // 让用户直接看到 401 的原文比「获取失败」有用得多。
                return (
                    false,
                    format!(
                        "上游返回 {}: {}",
                        status.as_u16(),
                        text.chars().take(300).collect::<String>()
                    ),
                    Vec::new(),
                );
            }
            let body: serde_json::Value = match serde_json::from_str(&text) {
                Ok(v) => v,
                Err(_) => {
                    return (
                        false,
                        format!("上游响应不是 JSON: {}", text.chars().take(200).collect::<String>()),
                        Vec::new(),
                    )
                }
            };
            let models = parse_model_list(kind, &body);
            if models.is_empty() {
                (false, "上游没有返回任何模型".into(), Vec::new())
            } else {
                (true, String::new(), models)
            }
        }
        Err(e) => (false, format!("请求上游失败: {e}"), Vec::new()),
    }
}

/// `POST /api/channel/fetch_models` —— 按表单里尚未保存的配置探测上游模型。
///
/// 失败也返回 200 + `success: false`：前端把这个接口当「表单校验动作」，
/// 展示的是 message，而不是弹全局网络错误。
pub async fn fetch_models(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(req): Json<FetchModelsReq>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::ChannelRead)
        .map_err(ApiError)?;
    let (base, kind, key) = resolve_probe_config(&state, req).await?;
    let (success, message, models) = probe_models(&base, kind, &key).await;
    Ok(probe_response(success, message, models))
}

/// 模型探测的响应体是**扁平**的 `{success, message, data}`。
///
/// 不能用 `ok()` 包装：它会把业务字段再套一层 `{success:true, data:{...}}`，
/// 前端读 `response.success` / `response.data` 就永远拿到「成功 + 无模型」。
/// 这类「形状错一层」的 bug 不会报错，只会让功能静默失效。
fn probe_response(success: bool, message: String, models: Vec<String>) -> Response {
    (StatusCode::OK, Json(json!({
        "success": success,
        "message": message,
        "data": models,
    }))).into_response()
}

/// `GET /api/channel/fetch_models/{id}` —— 已保存渠道的模型探测。
pub async fn fetch_models_saved(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::ChannelRead)
        .map_err(ApiError)?;
    let c = state
        .store
        .find_channel_by_id(id)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| ApiError(AppError::not_found("渠道不存在")))?;
    // 多 Key 渠道用第一个 key 探测即可
    let key = c.key.split(['\n', ',']).next().unwrap_or_default().to_string();
    let base = c.base_url.clone().unwrap_or_default();
    let (success, message, models) = probe_models(&base, c.r#type, &key).await;
    Ok(probe_response(success, message, models))
}

/// 合并「请求体 + 已保存渠道」两处配置，请求体优先。
async fn resolve_probe_config(
    state: &Arc<AppState>,
    req: FetchModelsReq,
) -> ApiResult<(String, i32, String)> {
    if let Some(id) = req.channel_id {
        if let Some(c) = state
            .store
            .find_channel_by_id(id)
            .await
            .map_err(ApiError)?
        {
            let base = req
                .base_url
                .filter(|s| !s.trim().is_empty())
                .or(c.base_url.clone())
                .unwrap_or_default();
            let kind = req.kind.unwrap_or(c.r#type);
            let key = req
                .key
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    c.key.split(['\n', ',']).next().unwrap_or_default().to_string()
                });
            return Ok((base, kind, key));
        }
    }
    Ok((
        req.base_url.unwrap_or_default(),
        req.kind.unwrap_or(nac_core::constant::channel_type::OPENAI),
        req.key.unwrap_or_default(),
    ))
}

// ============================ 用户 ============================

/// `GET /api/user/` —— 管理员用户列表。
pub async fn list_users(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::UserRead)
        .map_err(ApiError)?;
    let (rows, total) = state
        .store
        .list_users(q.page_req(), &q.kw(), &q.group.clone().unwrap_or_default(), q.status)
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({
        "items": rows.iter().map(UserView::from_user).collect::<Vec<_>>(),
        "total": total,
    })))
}

#[derive(Debug, Deserialize)]
pub struct UpdateUserReq {
    pub id: i64,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub role: Option<i32>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub remark: Option<String>,
    #[serde(default)]
    pub admin_permissions: Option<Vec<String>>,
}

/// `PUT /api/user/`
pub async fn update_user(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(req): Json<UpdateUserReq>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::UserWrite)
        .map_err(ApiError)?;
    let mut u = state
        .store
        .find_user_by_id(req.id)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| ApiError(AppError::not_found("用户不存在")))?;
    // 只有根用户能改角色与授权；管理员不能提权
    if let Some(r) = req.role {
        if !admin.0.is_root() {
            return Err(ApiError(AppError::forbidden("只有根用户能调整角色")));
        }
        if r > admin.0.user.role {
            return Err(ApiError(AppError::forbidden("不能授予高于自己的角色")));
        }
        u.role = r;
    }
    if let Some(p) = req.admin_permissions {
        if !admin.0.is_root() {
            return Err(ApiError(AppError::forbidden("只有根用户能调整权限点")));
        }
        u.admin_permissions = serde_json::to_string(&p).unwrap_or_else(|_| "[]".into());
    }
    if let Some(v) = req.display_name {
        u.display_name = v.trim().to_string();
    }
    if let Some(v) = req.email {
        u.email = v.trim().to_string();
    }
    if let Some(v) = req.group {
        u.group = v;
    }
    if let Some(v) = req.remark {
        u.remark = v;
    }
    state.store.update_user(&u).await.map_err(ApiError)?;
    audit(&state, &admin, "user.update", "user", &req.id.to_string(), true, "").await;
    Ok(ok(UserView::from_user(&u)))
}

#[derive(Debug, Deserialize)]
pub struct UserStatusReq {
    pub id: i64,
    pub status: i32,
}

/// `POST /api/user/status`
pub async fn set_user_status(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(req): Json<UserStatusReq>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::UserWrite)
        .map_err(ApiError)?;
    if req.id == admin.0.user.id {
        return Err(ApiError(AppError::validation("不能封禁自己")));
    }
    state
        .store
        .set_user_status(req.id, req.status)
        .await
        .map_err(ApiError)?;
    audit(&state, &admin, "user.status", "user", &req.id.to_string(), true, "").await;
    Ok(crate::respond::done("用户状态已更新"))
}

#[derive(Debug, Deserialize)]
pub struct QuotaReq {
    pub id: i64,
    /// 正数为增加，负数为扣减。
    pub delta: i64,
}

/// `POST /api/user/quota`
pub async fn adjust_quota(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(req): Json<QuotaReq>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::UserQuota)
        .map_err(ApiError)?;
    let ok_flag = state
        .store
        .add_user_quota(req.id, req.delta)
        .await
        .map_err(ApiError)?;
    if !ok_flag {
        return Err(ApiError(AppError::validation("扣减后余额不能为负")));
    }
    audit(
        &state,
        &admin,
        "user.quota",
        "user",
        &req.id.to_string(),
        true,
        &format!("调整额度 {}", req.delta),
    )
    .await;
    let u = state.store.find_user_by_id(req.id).await.map_err(ApiError)?;
    Ok(ok(json!({ "quota": u.map(|x| x.quota).unwrap_or(0) })))
}

/// `DELETE /api/user/{id}`
pub async fn delete_user(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::UserDelete)
        .map_err(ApiError)?;
    if id == admin.0.user.id {
        return Err(ApiError(AppError::validation("不能删除自己")));
    }
    state.store.soft_delete_user(id).await.map_err(ApiError)?;
    audit(&state, &admin, "user.delete", "user", &id.to_string(), true, "").await;
    Ok(crate::respond::done("用户已删除"))
}

// ============================ 系统设置 ============================

/// `GET /api/option/`
pub async fn get_options(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::OptionRead)
        .map_err(ApiError)?;
    let items = if let Some(prefix) = q.keyword.as_deref().filter(|s| !s.is_empty()) {
        state
            .store
            .options_with_prefix(prefix)
            .await
            .map_err(ApiError)?
    } else {
        state.store.all_options().await.map_err(ApiError)?
    };
    // 返回**数组**而不是 map：前端 `getOptionValue()` 对返回值直接
    // `options.forEach(...)`，给对象会抛「forEach is not a function」，
    // 整个系统设置页与订阅页都会进错误边界。
    Ok(ok(items
        .into_iter()
        .map(|o| json!({ "key": o.key, "value": o.value }))
        .collect::<Vec<_>>()))
}

/// `PUT /api/option/` —— 保存设置。
///
/// 请求体为 `{"key": "value", ...}`；值为字符串或任意 JSON（内部统一存字符串）。
pub async fn set_options(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(body): Json<serde_json::Value>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::OptionWrite)
        .map_err(ApiError)?;
    let obj = body
        .as_object()
        .ok_or_else(|| ApiError(AppError::validation("请求体必须是对象")))?;
    let mut items = Vec::with_capacity(obj.len());
    for (k, v) in obj {
        if k.trim().is_empty() {
            continue;
        }
        let val = match v {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        items.push(nac_core::model::OptionItem { key: k.clone(), value: val });
    }
    if items.is_empty() {
        return Err(ApiError(AppError::validation("没有需要保存的设置项")));
    }
    state.store.set_options(&items).await.map_err(ApiError)?;
    // 设置可能影响价格，立即刷新
    super::settings::reload_runtime_settings(&state).await;
    audit(
        &state,
        &admin,
        "option.update",
        "option",
        "",
        true,
        &format!("更新 {} 项", items.len()),
    )
    .await;
    Ok(crate::respond::done("设置已保存"))
}

// ============================ 看板 ============================

/// `GET /api/data/` —— 管理看板统计。
pub async fn dashboard(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::SystemRead)
        .map_err(ApiError)?;
    let stats = state.store.system_stats().await.map_err(ApiError)?;
    let days = q.page_size.unwrap_or(7).clamp(1, 90) as i64;
    let start = now_ts() - days * 86_400;
    let filter = nac_storage::LogFilter::with_range(start, 0);
    let timeseries = state
        .store
        .log_timeseries(&filter, 86_400)
        .await
        .map_err(ApiError)?;
    let by_model = state.store.log_by_model(&filter).await.map_err(ApiError)?;
    let top_users = state.store.top_users(start, 10).await.map_err(ApiError)?;
    let growth = state.store.user_growth(days).await.map_err(ApiError)?;
    let (enabled_ch, manual_ch, auto_ch) = state
        .store
        .channel_health_stats()
        .await
        .map_err(ApiError)?;

    Ok(ok(json!({
        "stats": stats,
        "channel_health": {
            "enabled": enabled_ch,
            "manual_disabled": manual_ch,
            "auto_disabled": auto_ch,
            "breaker_open": state.selector.breaker().open_count(),
        },
        "timeseries": timeseries.iter().map(|(ts, count, quota)| json!({"ts": ts, "requests": count, "quota": quota})).collect::<Vec<_>>(),
        "by_model": by_model.iter().map(|(m, c, q)| json!({"model": m, "requests": c, "quota": q})).collect::<Vec<_>>(),
        "top_users": top_users.iter().map(|(u, q)| json!({"username": u, "quota": q})).collect::<Vec<_>>(),
        "user_growth": growth.iter().map(|(ts, n)| json!({"ts": ts, "new_users": n})).collect::<Vec<_>>(),
    })))
}

// ============================ 兑换码 ============================

/// `GET /api/redemption/`
pub async fn list_redemptions(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::RedemptionRead)
        .map_err(ApiError)?;
    let (rows, total) = state
        .store
        .list_redemptions(q.page_req(), &q.kw(), q.status)
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({ "items": rows, "total": total })))
}

#[derive(Debug, Deserialize)]
pub struct GenerateRedemptionReq {
    pub count: u32,
    /// 单个兑换码额度。
    pub quota: i64,
    #[serde(default)]
    pub name: String,
    /// -1 表示永不过期。
    #[serde(default = "never_expire")]
    pub expired_time: i64,
}

fn never_expire() -> i64 {
    -1
}

/// `POST /api/redemption/`
pub async fn create_redemptions(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(req): Json<GenerateRedemptionReq>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::RedemptionWrite)
        .map_err(ApiError)?;
    if req.count == 0 || req.count > 1000 {
        return Err(ApiError(AppError::validation("单次生成数量需在 1-1000 之间")));
    }
    if req.quota <= 0 {
        return Err(ApiError(AppError::validation("额度必须大于 0")));
    }
    let items: Vec<Redemption> = (0..req.count)
        .map(|_| Redemption {
            user_id: admin.0.user.id,
            key: generate_redemption_key(),
            status: redemption_status::UNUSED,
            name: req.name.clone(),
            quota: req.quota,
            created_time: now_ts(),
            expired_time: req.expired_time,
            ..Default::default()
        })
        .collect();
    state
        .store
        .create_redemptions(&items)
        .await
        .map_err(ApiError)?;
    audit(
        &state,
        &admin,
        "redemption.create",
        "redemption",
        "",
        true,
        &format!("生成 {} 张，单张 {}", req.count, req.quota),
    )
    .await;
    Ok(ok_msg(
        json!({ "keys": items.iter().map(|r| r.key.clone()).collect::<Vec<_>>() }),
        format!("已生成 {} 张兑换码", req.count),
    ))
}

/// `POST /api/redemption/void`
pub async fn void_redemptions(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(body): Json<serde_json::Value>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::RedemptionWrite)
        .map_err(ApiError)?;
    let ids: Vec<i64> = body
        .get("ids")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default();
    if ids.is_empty() {
        return Err(ApiError(AppError::validation("ids 不能为空")));
    }
    let n = state
        .store
        .void_redemptions(&ids)
        .await
        .map_err(ApiError)?;
    Ok(ok_msg(json!({ "voided": n }), format!("已作废 {n} 张")))
}

// ============================ 订单 ============================

/// `GET /api/user/topup/list` —— 管理员订单列表。
pub async fn list_topups(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::TopupRead)
        .map_err(ApiError)?;
    let (rows, total) = state
        .store
        .list_topups(q.page_req(), q.user_id, q.status)
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({ "items": rows, "total": total })))
}

/// `POST /api/user/topup/complete` —— 人工确认到账（线下支付场景）。
pub async fn complete_topup(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(body): Json<serde_json::Value>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::TopupWrite)
        .map_err(ApiError)?;
    let trade_no = body
        .get("trade_no")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError(AppError::validation("缺少 trade_no")))?;
    let amount = state
        .store
        .complete_topup(trade_no)
        .await
        .map_err(ApiError)?;
    let msg = if amount == 0 {
        "订单已是完成状态（幂等）".to_string()
    } else {
        format!("已到账 {amount} 额度")
    };
    audit(&state, &admin, "topup.complete", "topup", trade_no, true, &msg).await;
    Ok(ok_msg(json!({ "credited": amount }), msg))
}

// ============================ 模型 / 分组 ============================

#[derive(Debug, Deserialize)]
pub struct UpsertModelReq {
    pub model_name: String,
    #[serde(default)]
    pub ratio: f64,
    #[serde(default = "one")]
    pub completion_ratio: f64,
    #[serde(default)]
    pub by_times: bool,
    #[serde(default)]
    pub price_per_time: f64,
    #[serde(default)]
    pub groups: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "enabled_status")]
    pub status: i32,
}

fn one() -> f64 {
    1.0
}
fn enabled_status() -> i32 {
    1
}

/// `PUT /api/model/`
pub async fn upsert_model(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(req): Json<UpsertModelReq>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::ModelWrite)
        .map_err(ApiError)?;
    if req.model_name.trim().is_empty() {
        return Err(ApiError(AppError::validation("模型名不能为空")));
    }
    if req.ratio < 0.0 || req.completion_ratio < 0.0 {
        return Err(ApiError(AppError::validation("倍率不能为负")));
    }
    state
        .store
        .upsert_model(&nac_core::model::ModelMeta {
            model_name: req.model_name.trim().to_string(),
            ratio: req.ratio,
            completion_ratio: req.completion_ratio,
            by_times: nac_core::types::boolserde::i(req.by_times),
            price_per_time: req.price_per_time,
            groups: req.groups,
            description: req.description,
            status: req.status,
            ..Default::default()
        })
        .await
        .map_err(ApiError)?;
    super::settings::reload_runtime_settings(&state).await;
    Ok(crate::respond::done("模型已保存"))
}

/// `DELETE /api/model/{name}`
pub async fn delete_model(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Path(name): Path<String>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::ModelWrite)
        .map_err(ApiError)?;
    let n = state.store.delete_model(&name).await.map_err(ApiError)?;
    if n == 0 {
        return Err(ApiError(AppError::not_found("模型不存在")));
    }
    super::settings::reload_runtime_settings(&state).await;
    Ok(crate::respond::done("模型已删除"))
}

/// `GET /api/group/`
pub async fn list_groups(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::GroupRead)
        .map_err(ApiError)?;
    let groups = state.store.list_groups().await.map_err(ApiError)?;
    Ok(ok(json!({ "items": groups })))
}

#[derive(Debug, Deserialize)]
pub struct UpsertGroupReq {
    pub group_name: String,
    #[serde(default = "one")]
    pub ratio: f64,
    #[serde(default)]
    pub models: String,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub sort: i32,
    #[serde(default)]
    pub description: String,
}

/// `PUT /api/group/`
pub async fn upsert_group(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(req): Json<UpsertGroupReq>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::GroupWrite)
        .map_err(ApiError)?;
    state
        .store
        .upsert_group(&nac_core::model::GroupRatio {
            group_name: req.group_name.trim().to_string(),
            ratio: req.ratio,
            models: req.models,
            is_default: nac_core::types::boolserde::i(req.is_default),
            sort: req.sort,
            description: req.description,
            ..Default::default()
        })
        .await
        .map_err(ApiError)?;
    super::settings::reload_runtime_settings(&state).await;
    Ok(crate::respond::done("分组已保存"))
}

/// `DELETE /api/group/{name}`
pub async fn delete_group(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Path(name): Path<String>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::GroupWrite)
        .map_err(ApiError)?;
    state.store.delete_group(&name).await.map_err(ApiError)?;
    Ok(crate::respond::done("分组已删除"))
}

// ============================ 审计 ============================

/// `GET /api/audit/`
pub async fn list_audit(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::AuditRead)
        .map_err(ApiError)?;
    let (rows, total) = state
        .store
        .list_audit_logs(
            q.page_req(),
            &q.kw(),
            &q.action.clone().or_else(|| q.model.clone()).unwrap_or_default(),
            q.start_ts.unwrap_or(0),
            q.end_ts.unwrap_or(0),
        )
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({ "items": rows, "total": total })))
}

// ============================ 工具 ============================

fn non_empty(s: String) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

/// 规范化逗号分隔列表：去空格、去空项、去重（保持顺序）。
fn normalize_csv(s: &str) -> String {
    let mut seen = std::collections::HashSet::new();
    s.split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty() && seen.insert(x.to_string()))
        .collect::<Vec<_>>()
        .join(",")
}

/// 渠道变更后刷新「能力索引 + 渠道缓存」，否则新渠道要等 TTL 才生效。
async fn refresh_routing(state: &Arc<AppState>) {
    match state.store.load_enabled_channels().await {
        Ok(list) => state.channels.reload(list),
        Err(e) => tracing::warn!(error = %e, "刷新渠道缓存失败"),
    }
    match state.store.load_abilities().await {
        Ok(abs) => state.selector.index().reload(&abs),
        Err(e) => tracing::warn!(error = %e, "刷新能力索引失败"),
    }
}

async fn audit(
    state: &Arc<AppState>,
    admin: &AdminUser,
    action: &str,
    target_type: &str,
    target_id: &str,
    success: bool,
    detail: &str,
) {
    state
        .store
        .audit(nac_core::model::AuditLog {
            created_at: now_ts(),
            actor_id: admin.0.user.id,
            actor_name: admin.0.user.username.clone(),
            action: action.to_string(),
            target_type: target_type.to_string(),
            target_id: target_id.to_string(),
            detail: detail.to_string(),
            success: nac_core::types::boolserde::i(success),
            ..Default::default()
        })
        .await;
}

/// 供测试与其他模块使用。
pub fn quota_from_usd(usd: f64, per_unit: f64) -> i64 {
    usd_to_quota(usd, per_unit)
}

#[allow(dead_code)]
fn unused(_: ErrorCode, _: i32) {}
