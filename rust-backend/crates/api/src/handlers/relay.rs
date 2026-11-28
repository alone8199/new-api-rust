//! 中继入口：`/v1/**` 全部转发到 [`RelayService`]。
//!
//! ## 为什么只有一个泛化 handler
//!
//! 原项目为每个端点写一份 handler（`ChatCompletions`、`Completions`、`Embeddings`…），
//! 30 多个文件里 90% 是重复的「解析 → 查渠道 → 转发 → 结算」。这里用一条通用链路 +
//! 协议适配层（`nac_channel::adapter`）替代：**新增端点只需在路由表加一行**。

use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use nac_channel::types::RelayContext;
use nac_core::error::{AppError, ErrorCode};
use nac_observability::{names, METRICS};
use serde_json::json;
use uuid::Uuid;

use crate::extract::RelayAuth;
use crate::respond::RelayError;
use crate::state::AppState;

/// 逐跳（hop-by-hop）请求头，不能透传给上游。
const HOP_BY_HOP: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "host",
    "content-length",
];

/// 不透传的客户端头：鉴权头由渠道配置重新生成，避免把用户 Key 泄漏给上游。
const STRIP_CLIENT: &[&str] = &[
    "authorization",
    "x-api-key",
    "cookie",
    "accept-encoding", // 由 reqwest 自己协商，手动透传会拿到未解压的 gzip
];

fn should_forward(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    !HOP_BY_HOP.contains(&n.as_str()) && !STRIP_CLIENT.contains(&n.as_str())
}

/// 从 `X-Forwarded-For` / `X-Real-IP` 取客户端 IP，缺失时回落到对端地址。
fn client_ip(headers: &HeaderMap) -> String {
    if let Some(v) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        // 取最左一个（最初的客户端）
        if let Some(first) = v.split(',').next() {
            let t = first.trim();
            if !t.is_empty() {
                return t.to_string();
            }
        }
    }
    if let Some(v) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
        if !v.trim().is_empty() {
            return v.trim().to_string();
        }
    }
    "0.0.0.0".to_string()
}

/// 从请求体提取 `model` / `stream` / `max_tokens`。
///
/// 绝大多数端点是 JSON，但 `audio/transcriptions` 用 multipart，这里退化到
/// 「在原始字节里找 `name="model"` 段」，避免为一个端点单独引 multipart 依赖。
fn sniff_params(body: &Bytes) -> (String, bool, Option<i64>) {
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) {
        let model = v
            .get("model")
            .and_then(|m| m.as_str())
            .unwrap_or_default()
            .to_string();
        let stream = v.get("stream").and_then(|s| s.as_bool()).unwrap_or(false);
        let max_tokens = v
            .get("max_tokens")
            .or_else(|| v.get("max_completion_tokens"))
            .and_then(|m| m.as_i64());
        if !model.is_empty() || v.get("stream").is_some() {
            return (model, stream, max_tokens);
        }
    }
    // multipart / form-urlencoded 兜底
    let text = String::from_utf8_lossy(body);
    let model = extract_field(&text, "model").unwrap_or_default();
    (model, false, None)
}

/// 在 `name="field"\r\n\r\n<value>` 或 `field=<value>&` 中取值。
fn extract_field(text: &str, field: &str) -> Option<String> {
    // multipart
    let marker = format!("name=\"{field}\"");
    if let Some(pos) = text.find(&marker) {
        let rest = &text[pos + marker.len()..];
        // 跳过头部剩余部分直到空行
        let value = match rest.find("\r\n\r\n") {
            Some(i) => &rest[i + 4..],
            None => match rest.find("\n\n") {
                Some(i) => &rest[i + 2..],
                None => return None,
            },
        };
        let end = value.find("\r\n--").or_else(|| value.find("\n--")).unwrap_or(value.len());
        let v = value[..end].trim();
        if !v.is_empty() {
            return Some(v.to_string());
        }
    }
    // x-www-form-urlencoded
    for pair in text.split('&') {
        if let Some(v) = pair.strip_prefix(&format!("{field}=")) {
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

/// 通用转发入口。所有 `/v1/**` POST 端点共用。
pub async fn relay_entry(
    State(state): State<Arc<AppState>>,
    auth: RelayAuth,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, RelayError> {
    let (model, stream, max_tokens) = sniff_params(&body);
    if model.is_empty() {
        return Err(RelayError(
            AppError::new(ErrorCode::InvalidRequest, "请求缺少 model 字段")
                .with_status(StatusCode::BAD_REQUEST),
        ));
    }

    // 令牌允许的分组优先于用户分组
    let group = if auth.token.group.is_empty() {
        auth.user.group.clone()
    } else {
        auth.token.group.clone()
    };

    let request_id = headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let mut fwd = HeaderMap::new();
    for (k, v) in headers.iter() {
        if should_forward(k.as_str()) {
            fwd.insert(k.clone(), v.clone());
        }
    }

    let ctx = RelayContext {
        path: uri.path().to_string(),
        method,
        body,
        headers: fwd,
        model: model.clone(),
        group,
        stream,
        request_id: request_id.clone(),
        client_ip: client_ip(&headers),
        max_tokens,
    };

    let started = std::time::Instant::now();
    let out = state.relay.relay(ctx, &auth.token, &auth.user).await;

    let out = match out {
        Ok(o) => o,
        Err(e) => {
            METRICS
                .counter(
                    names::RELAY_REQUESTS,
                    &[("model", &model), ("result", e.code.as_str()), ("stream", bool_str(stream))],
                )
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return Err(RelayError(e));
        }
    };

    METRICS
        .counter(
            names::RELAY_REQUESTS,
            &[("model", &model), ("result", "ok"), ("stream", bool_str(stream))],
        )
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    METRICS.observe_secs(
        names::RELAY_UPSTREAM_DURATION,
        &[("model", &model)],
        started.elapsed().as_secs_f64(),
        nac_observability::metrics::RELAY_BUCKETS,
    );

    Ok(match out {
        nac_relay::RelayOutput::Json { status, body, content_type } => {
            let mut resp = Response::new(Body::from(body));
            *resp.status_mut() =
                StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            set_header(&mut resp, "content-type", &content_type);
            set_header(&mut resp, "x-request-id", &request_id);
            resp
        }
        nac_relay::RelayOutput::Stream { stream, status, content_type } => {
            let mut resp = Response::new(Body::from_stream(stream));
            *resp.status_mut() =
                StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            set_header(&mut resp, "content-type", &content_type);
            set_header(&mut resp, "cache-control", "no-cache");
            set_header(&mut resp, "x-accel-buffering", "no");
            set_header(&mut resp, "x-request-id", &request_id);
            resp
        }
    })
}

fn bool_str(b: bool) -> &'static str {
    if b {
        "true"
    } else {
        "false"
    }
}

fn set_header(resp: &mut Response, name: &'static str, value: &str) {
    if let Ok(v) = http::HeaderValue::from_str(value) {
        resp.headers_mut().insert(name, v);
    }
}

/// `GET /v1/models`：按令牌可用范围返回模型清单（OpenAI 兼容格式）。
pub async fn list_relay_models(
    State(state): State<Arc<AppState>>,
    auth: RelayAuth,
) -> Response {
    let group = if auth.token.group.is_empty() {
        auth.user.group.clone()
    } else {
        auth.token.group.clone()
    };
    let mut names = state.selector.index().models_of_group(&group);
    // 令牌限制了模型范围时取交集
    if auth.token.model_limits_enabled != 0 {
        let allowed: Vec<&str> = auth
            .token
            .model_limits
            .split(',')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        names.retain(|m| allowed.iter().any(|a| *a == m));
    }
    let data: Vec<_> = names
        .iter()
        .map(|m| {
            json!({
                "id": m,
                "object": "model",
                "created": state.started_at,
                "owned_by": "new-api",
            })
        })
        .collect();
    axum::Json(json!({ "object": "list", "data": data })).into_response()
}

/// `GET /v1/models/:model`：单个模型元信息。
pub async fn relay_model(
    State(state): State<Arc<AppState>>,
    auth: RelayAuth,
    axum::extract::Path(model): axum::extract::Path<String>,
) -> Result<Response, RelayError> {
    let group = if auth.token.group.is_empty() {
        auth.user.group.clone()
    } else {
        auth.token.group.clone()
    };
    if state.billing.prices().model(&model).is_none() && !state.selector.has_route(&group, &model) {
        return Err(RelayError(AppError::new(
            ErrorCode::ModelNotFound,
            format!("模型 {model} 不存在"),
        )));
    }
    Ok(axum::Json(json!({
        "id": model,
        "object": "model",
        "created": state.started_at,
        "owned_by": "new-api",
    }))
    .into_response())
}
