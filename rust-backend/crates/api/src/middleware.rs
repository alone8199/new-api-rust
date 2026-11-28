//! 横切关注点：请求 ID、访问日志、HTTP 指标。
//!
//! 不用 `tower_http::trace::TraceLayer` 的原因：它无法把「归一化路由」写进日志与指标
//! （`/api/user/12345` 与 `/api/user/67890` 必须聚成同一个 series），也无法在中继
//! 流式响应上正确停止计时。这里自己写一层，约 80 行。

use std::sync::atomic::Ordering;
use std::time::Instant;

use axum::extract::{MatchedPath, Request};
use axum::middleware::Next;
use axum::response::Response;
use nac_observability::{names, METRICS};

pub const REQUEST_ID_HEADER: &str = "x-request-id";

/// 生成或透传请求 ID，并在响应头回写。
pub async fn request_id(mut req: Request, next: Next) -> Response {
    let incoming = req
        .headers()
        .get(REQUEST_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.len() <= 64);

    let id = incoming.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    req.extensions_mut().insert(RequestId(id.clone()));

    let mut resp = next.run(req).await;
    if let Ok(v) = http::HeaderValue::from_str(&id) {
        resp.headers_mut().insert(REQUEST_ID_HEADER, v);
    }
    resp
}

#[derive(Debug, Clone)]
pub struct RequestId(pub String);

/// 访问日志 + HTTP 指标。
///
/// 刻意**不**取 `State`：中间件的 `State` 提取发生在路由匹配之前，拿不到
/// `Router::with_state` 注入的那份，`State` 提取器会永久 pending（表现为请求挂住、
/// 客户端 0 字节超时）。这里本来也用不到 AppState，直接省掉。
pub async fn access_log(req: Request, next: Next) -> Response {
    let path = req
        .extensions()
        .get::<MatchedPath>()
        .map(|m| m.as_str().to_string())
        // 未匹配到路由（404）时用固定串，避免被扫描器刷出高基数
        .unwrap_or_else(|| "unmatched".to_string());
    let method = req.method().clone();
    let request_id = req
        .extensions()
        .get::<RequestId>()
        .map(|r| r.0.clone())
        .unwrap_or_default();

    METRICS
        .gauge(names::HTTP_INFLIGHT, &[])
        .fetch_add(1, Ordering::Relaxed);
    let started = Instant::now();
    let resp = next.run(req).await;
    let secs = started.elapsed().as_secs_f64();
    METRICS
        .gauge(names::HTTP_INFLIGHT, &[])
        .fetch_sub(1, Ordering::Relaxed);

    let status = resp.status().as_u16();
    let status_class = format!("{}xx", status / 100);

    METRICS
        .counter(
            names::HTTP_REQUESTS,
            &[
                ("method", method.as_str()),
                ("route", &path),
                ("status", &status_class),
            ],
        )
        .fetch_add(1, Ordering::Relaxed);
    METRICS.histogram(
        names::HTTP_DURATION,
        &[("method", method.as_str()), ("route", &path)],
        nac_observability::metrics::HTTP_BUCKETS,
    ).observe(secs);

    // 4xx 是客户端问题，用 debug 免刷屏；5xx 必须 warn 以上
    if status >= 500 {
        tracing::warn!(%method, route = %path, status, ms = (secs * 1000.0) as u64, request_id = %request_id, "请求失败");
    } else {
        tracing::debug!(%method, route = %path, status, ms = (secs * 1000.0) as u64, request_id = %request_id, "请求完成");
    }
    resp
}

/// 把请求 ID 从扩展里取出（handler 需要时用）。
pub fn current_request_id(parts: &http::request::Parts) -> String {
    parts
        .extensions
        .get::<RequestId>()
        .map(|r| r.0.clone())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
}
